//! Recordings of made-up channels.
use super::{afresh, keep_key};
use crate::recorder::{How, Order, Recorder};
use crate::stream::{self, PACKET, Stream};
use crate::store;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A packet with the time `ms`, and a whole picture shown at that time.
fn tick(ms: u64) -> Vec<u8> {
    let t = ms * 90 % (1 << 33);
    let mut p = vec![0x47, 0x41, 0x00, 0x30, 7, 0x50];
    p.extend_from_slice(&((t >> 1) as u32).to_be_bytes());
    p.extend_from_slice(&[((t & 1) as u8) << 7 | 0x7e, 0]);
    p.extend_from_slice(&[0, 0, 1, 0xe0, 0, 0, 0x80, 0x80, 5]);
    p.extend_from_slice(&[0x21 | ((t >> 30) as u8 & 7) << 1, (t >> 22) as u8, (((t >> 15) as u8) << 1) | 1, (t >> 7) as u8, ((t as u8) << 1) | 1]);
    p.resize(PACKET, 0xaa);
    p
}

/// A packet without a time, with a number to know it by.
fn plain(n: u32) -> Vec<u8> {
    let mut p = vec![0x47, 0x01, 0x00, 0x10];
    p.extend_from_slice(&n.to_be_bytes());
    p.resize(PACKET, 0xbb);
    p
}

/// From one time to another, with a tick each 100 ms and `n` packets between them.
pub fn channel(from: u64, to: u64, n: u32) -> Vec<u8> {
    (from / 100..to / 100).flat_map(|t| [tick(t * 100)].into_iter().chain((0..n).map(move |i| plain(t as u32 * 1000 + i)))).flatten().collect()
}

/// The ticks in what was written, and the times of the pictures.
fn times(b: &[u8]) -> Vec<(i64, i64)> {
    b.chunks_exact(PACKET)
        .filter(|p| p[3] & 0x20 != 0)
        .map(|p| {
            let t = (p[6] as i64) << 25 | (p[7] as i64) << 17 | (p[8] as i64) << 9 | (p[9] as i64) << 1 | (p[10] as i64) >> 7;
            let b = &p[21..26];
            let s = ((b[0] as i64 >> 1) & 7) << 30 | (b[1] as i64) << 22 | (b[2] as i64 >> 1) << 15 | (b[3] as i64) << 7 | b[4] as i64 >> 1;
            (t / 90 - 10_000, s / 90 - 10_000)
        })
        .collect()
}

#[test]
fn a_recording_has_an_even_clock() {
    // In odd pieces, with rubbish before it, and across the point where the clock begins anew.
    let wrap = (1u64 << 33) / 90 / 100 * 100;
    let mut came = b"no packets\x47".to_vec();
    came.extend(channel(wrap - 1000, wrap + 100, 3));
    let (mut s, mut out, mut begins) = (Stream::default(), vec![], vec![]);
    for c in came.chunks(301) {
        let before = out.len();
        let mut new = vec![];
        begins.extend(s.take(c, &mut new).into_iter().map(|b| b + before));
        out.extend(new);
    }
    assert_eq!(out.len(), 11 * 4 * PACKET);
    let t = times(&out);
    assert!(t.iter().enumerate().all(|(n, t)| (t.0 - n as i64 * 100).abs() <= 1 && (t.0 - t.1).abs() <= 1), "{t:?}");
    assert_eq!((begins.len(), begins[1]), (11, 4 * PACKET));
    assert!((s.length() - 1000).abs() <= 1 && (stream::length(&out).unwrap() - 1000).abs() <= 1);
    // What was cut off in the middle of a packet can still be measured from another place.
    assert!((stream::length(&out[50..]).unwrap() - 1000).abs() <= 1);

    // The connection is lost in the middle of a packet, and the provider sends the last second again.
    let mut s = Stream::default();
    let mut out = vec![];
    s.take(&channel(5000, 8000, 2)[..80 * PACKET + 40], &mut out);
    s.reconnected();
    s.take(&channel(6500, 9000, 2), &mut out);
    let t = times(&out);
    assert!(t.windows(2).all(|w| w[1].0 - w[0].0 == 100), "{t:?}");
    assert_eq!(s.length(), 3900);
    // Then its clock jumps far away, back and forth, and the recording's goes on.
    s.reconnected();
    s.take(&channel(900_000, 901_000, 2), &mut out);
    s.take(&channel(1000, 2000, 2), &mut out);
    let t = times(&out);
    assert!(t.windows(2).all(|w| (1..=100).contains(&(w[1].0 - w[0].0))), "{t:?}");
    assert!((5700..5900).contains(&s.length()), "{}", s.length());
    assert_eq!(stream::length(b"nothing"), None);
}

#[test]
fn a_jump_begins_with_a_whole_picture() {
    // One in ten seconds, as some channels have. The other ticks come with parts of pictures.
    let make = |marked: bool| -> Vec<u8> {
        (0..400u64).flat_map(|n| {
            let mut p = tick(10_000 + n * 100);
            if n % 100 != 0 || !marked {
                p[5] = 0x10;
            }
            if n % 100 == 0 && !marked {
                // Not marked, but the description of the picture is there.
                p[30..35].copy_from_slice(&[0, 0, 0, 1, 0x67]);
            }
            [p, plain(n as u32)]
        }).flatten().collect()
    };
    for all in [make(true), make(false)] {
        for piece in [6, 50, 5000] {
            let read = |at: u64| Some(all[at as usize..(at as usize + piece * PACKET).min(all.len())].to_vec());
            let find = |ms: i64| {
                let byte = stream::find_moment(ms, all.len() as u64, (piece * PACKET) as u64, read).unwrap();
                stream::picture_before(byte + PACKET as u64, (piece * PACKET) as u64, read)
            };
            for (ms, picture) in [(0, 0), (50, 0), (9_950, 0), (10_000, 100), (19_000, 100), (39_999, 300)] {
                assert_eq!(find(ms), Some(picture * 2 * PACKET as u64), "{ms} with {piece}");
            }
        }
    }
    // It begins between two pictures: then with the first, wherever it is looked for before that.
    let all = make(true)[60 * PACKET..].to_vec();
    for piece in [6, 50, 5000] {
        let read = |at: u64| Some(all[(at as usize).min(all.len())..(at as usize + piece * PACKET).min(all.len())].to_vec());
        assert!([1, 40, 140].iter().all(|n| stream::picture_before(n * PACKET as u64, (piece * PACKET) as u64, read) == Some(140 * PACKET as u64)));
    }
    // Only sound: there is none, and the moment itself does.
    let sound: Vec<u8> = (0..300).flat_map(plain).collect();
    assert_eq!(stream::picture_before(sound.len() as u64, 1880, |at| Some(sound[(at as usize).min(sound.len())..(at as usize + 1880).min(sound.len())].to_vec())), None);
}

type Answer = dyn Fn(&str, usize, &mut TcpStream) + Send + Sync;

/// A provider. It is told the path and how many have asked before.
pub fn provider(answer: Box<Answer>) -> (String, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", l.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(vec![]));
    let (log, answer) = (asked.clone(), Arc::new(answer));
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let (log, answer) = (log.clone(), answer.clone());
            std::thread::spawn(move || {
                let mut b = [0; 4096];
                let n = s.read(&mut b).unwrap_or(0);
                let path = String::from_utf8_lossy(&b[..n]).split(' ').nth(1).unwrap_or("").to_string();
                let before = { let mut l = log.lock().unwrap(); l.push(path.clone()); l.len() - 1 };
                answer(&path, before, &mut s);
            });
        }
    });
    (server, asked)
}

pub const OK: &[u8] = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n";

fn whole(s: &mut TcpStream, body: &[u8]) {
    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    let _ = s.write_all(body);
}

pub fn until(what: &str, most: u64, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(most);
    while !done() {
        assert!(Instant::now() < end, "{what} did not happen");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Asks the app's own door as a player does.
fn ask(address: &str, range: &str) -> (String, Vec<u8>) {
    let (host, path) = address.strip_prefix("http://").unwrap().split_once('/').unwrap();
    let mut s = TcpStream::connect(host).unwrap();
    write!(s, "GET /{path} HTTP/1.1\r\nHost: x\r\n{range}\r\n").unwrap();
    let mut all = vec![];
    s.read_to_end(&mut all).unwrap();
    let at = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (String::from_utf8_lossy(&all[..at]).into(), all[at + 4..].to_vec())
}

fn order(url: String, folder: &Path) -> Order {
    Order { account: "a".into(), channel: "a/live/5".into(), name: "One".into(), title: "News: today?".into(), url, until: 0, folder: folder.into(), spare: folder.with_extension("spare"), patient: false }
}

pub fn recording_a_channel(dir: &Path) {
    afresh();
    let folder = dir.join("rec");
    // The first connection breaks off, the next is refused, and the third one goes on, a bit further back.
    let (server, asked) = provider(Box::new(|_, before, s| match before {
        0 => {
            let _ = s.write_all(OK);
            let _ = s.write_all(&channel(50_000, 54_000, 5)[..200 * PACKET + 7]);
        }
        1 => drop(s.write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")),
        _ => {
            let _ = s.write_all(OK);
            let mut t = 52_000;
            while s.write_all(&channel(t, t + 100, 5)).is_ok() {
                t += 100;
                std::thread::sleep(Duration::from_millis(if t < 58_000 { 1 } else { 100 }));
            }
        }
    }));
    let r = Recorder::open();
    let secret = "/live/user/geheim/5.ts";
    assert_eq!(r.start_with(order(format!("{server}{secret}"), &folder), 100 * PACKET as u64, || {}).is_ok(), true);
    assert!(r.records("a/live/5") && !r.records("a/live/6") && r.needs_connection("a") && !r.needs_connection("b"));
    assert!(r.start(order(server.clone(), &folder), || {}).unwrap_err().contains("Another"));
    r.allow_both();
    assert!(!r.needs_connection("a"));
    until("a problem", 5, || !r.running().unwrap().1.problem.is_empty());
    until("the recording", 20, || r.running().unwrap().1.length > 7000);
    assert!(r.running().unwrap().1.problem.is_empty());
    assert_eq!(asked.lock().unwrap().len(), 3);

    // Whoever watches gets it from here, from a whole picture a few seconds back, and as it comes.
    let live = r.live_address("a/live/5").unwrap();
    assert!(r.live_address("a/live/6").is_none() && live.starts_with("http://127.0.0.1:"));
    let watching = std::thread::spawn(move || ask(&live, "").1);
    std::thread::sleep(Duration::from_millis(600));
    r.stop();
    assert!(r.await_end(Duration::from_secs(5)));
    let seen = watching.join().unwrap();
    let t = times(&seen);
    assert!(seen.len() % PACKET == 0 && t.windows(2).all(|w| w[1].0 - w[0].0 == 100) && seen[1] & 0x40 != 0, "{t:?}");
    let done = r.list().remove(0);
    assert!((2500..15_000).contains(&(done.length - t[0].0)) && t.last().unwrap().0 > 7000, "{} {t:?}", done.length);

    // The whole of it is in several files, one after another, and nothing is there twice or missing.
    assert!(done.how == How::Whole && done.parts.len() > 3 && done.there() && done.parts[0].starts_with("News_ today_"), "{done:?}");
    assert!(done.parts.iter().all(|p| std::fs::metadata(folder.join(p)).unwrap().len() <= 100 * PACKET as u64));
    let address = r.address(&done.key).unwrap();
    let (head, all) = ask(&address, "");
    assert!(head.contains("200 OK") && all.len() as u64 == done.size, "{head}");
    assert!(times(&all).iter().enumerate().all(|(n, t)| t.0 == n as i64 * 100), "{:?}", times(&all));
    assert_eq!(stream::length(&all), Some(done.length));
    // Every moment is found, for players that need the byte, also when only little is read at once.
    let ticks: Vec<(usize, i64)> = stream::moments(&all).collect();
    assert!(ticks.len() > 80 && r.bytes(&done.key) == done.size);
    for (byte, ms) in &ticks {
        assert_eq!(r.picture_at(&done.key, ms + 50), Some((*byte as u64, *ms)));
        for piece in [12, 40] {
            let read = |at: u64| Some(all[at as usize..(at as usize + piece * PACKET).min(all.len())].to_vec());
            assert_eq!(stream::find_moment(ms + 50, all.len() as u64, (piece * PACKET) as u64, read), Some(*byte as u64), "{ms}");
        }
    }
    assert_eq!((r.byte_at(&done.key, -5), r.byte_at("rec/none", 0)), (Some((0, 0)), None));
    let last = ticks.last().unwrap().0 as u64;
    assert_eq!(r.picture_at(&done.key, i64::MAX).unwrap().0, last);
    // A player that would miss it there gets it a little earlier, at a whole packet.
    let early = r.byte_at(&done.key, i64::MAX).unwrap().0;
    assert!(early < last && early % PACKET as u64 == 0);
    // A player that goes by parts of the whole keeps the size that it was told.
    let (now, size) = r.address_now(&done.key).unwrap();
    assert!(size == done.size && ask(&now, "").1 == all);
    let less = now.replace(&format!("-{size}."), &format!("-{}.", 150 * PACKET));
    let (head, part) = ask(&less, &format!("Range: bytes={}-\r\n", 90 * PACKET));
    assert!(head.contains(&format!("/{}\r", 150 * PACKET)) && part == all[90 * PACKET..150 * PACKET], "{head}");
    // Any place in it, also across two files, and nowhere else.
    for (from, to) in [(0, 9), (100 * PACKET - 50, 100 * PACKET + 50), (250 * PACKET, 420 * PACKET)] {
        let (head, part) = ask(&address, &format!("Range: bytes={from}-{to}\r\n"));
        assert!(head.contains("206 Partial") && head.contains(&format!("bytes {from}-{to}/{}", all.len())) && part == all[from..=to], "{head}");
    }
    assert_eq!(ask(&address, &format!("range: bytes={}-\r\n", all.len() - 188)).1, all[all.len() - 188..]);
    assert_eq!(ask(&address, "Range: bytes=-376\r\n").1, all[all.len() - 376..]);
    assert!(ask(&address, "Range: bytes=99999999-\r\n").0.contains("416"));
    let (host, rest) = address.strip_prefix("http://").unwrap().split_once('/').unwrap();
    for wrong in [format!("http://{host}/{}", rest.split_once('/').unwrap().1), format!("http://{host}/{}x", rest), format!("http://{host}/{}/../../x", rest.split('/').next().unwrap())] {
        assert!(ask(&wrong, "").0.contains("404"), "{wrong}");
    }
    assert!(r.take_news().unwrap().contains("Recorded: News") && r.take_news().is_none());

    // No login is kept with it, and the list is there again after a start.
    let list = store::load_recordings();
    assert!(!serde_json::to_string(&list).unwrap().contains("geheim"));
    assert_eq!(Recorder::open().list(), r.list());

    // The app or the device died in the middle of a packet: what is there can be watched.
    let (mut cut, last) = (list, folder.join(done.parts.last().unwrap()));
    (cut[0].how, cut[0].length, cut[0].size) = (How::Running, 0, 0);
    store::save_recordings(&cut);
    let n = std::fs::metadata(&last).unwrap().len();
    std::fs::OpenOptions::new().write(true).open(&last).unwrap().set_len(n - 100).unwrap();
    let again = Recorder::open();
    let r2 = again.list().remove(0);
    assert!(matches!(r2.how, How::Broken(_)) && (0..=100).contains(&(done.length - r2.length)) && r2.size == done.size - PACKET as u64, "{r2:?}");

    // The drive was taken out: it is still in the list. It is deleted with its files.
    std::fs::rename(&folder, dir.join("away")).unwrap();
    let out = Recorder::open();
    assert!(out.count() == 1 && !out.list()[0].there() && out.address(&r2.key).is_none());
    std::fs::rename(dir.join("away"), &folder).unwrap();
    std::fs::write(folder.join("mine.ts"), "x").unwrap();
    assert_eq!((again.delete(&r2.key), again.count(), store::load_recordings().len()), (Ok(()), 0, 0));
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
}

pub fn recording_in_pieces(dir: &Path) {
    afresh();
    let folder = dir.join("rec2");
    // The best of two pictures, in pieces, of which there is one more each time.
    let (server, asked) = provider(Box::new(|path, _, s| {
        static ASKED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        match path {
            "/a/5.m3u8?t=1" => whole(s, b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=100,RESOLUTION=1x1\nlow.m3u8\n#EXT-X-STREAM-INF:PROGRAM-ID=1,BANDWIDTH=900\nbest/x.m3u8?k=2\n"),
            "/a/best/x.m3u8?k=2" => {
                let n = ASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 10;
                let mut l = format!("#EXTM3U\r\n#EXT-X-TARGETDURATION:1\r\n#EXT-X-MEDIA-SEQUENCE:{n}\r\n");
                (n..n + 5).for_each(|i| l += &format!("#EXTINF:1.0,\r\n{}{i}.ts\r\n", if i % 2 == 0 { "/s/" } else { "../../s/" }));
                whole(s, l.as_bytes());
            }
            "/enc.m3u8" => whole(s, b"#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n1.ts\n"),
            "/page" => whole(s, &vec![b'<'; 3_000_000]),
            p => {
                let n: u64 = p.rsplit('/').next().unwrap().trim_end_matches(".ts").parse().unwrap_or(0);
                whole(s, &channel(n * 1000, n * 1000 + 1000, 5))
            }
        }
    }));
    let r = Recorder::open();
    r.start(Order { until: crate::now() + 4, ..order(format!("{server}/a/5.m3u8?t=1"), &folder) }, || {}).unwrap();
    assert!(r.await_end(Duration::from_secs(8)));
    let done = r.list().remove(0);
    let (_, all) = ask(&r.address(&done.key).unwrap(), "");
    // It begins at the live moment, ends by itself, and no piece came twice.
    assert!(done.how == How::Whole && done.length >= 3000 && times(&all).iter().enumerate().all(|(n, t)| t.0 == n as i64 * 100), "{done:?} {:?}", times(&all));
    let pieces: Vec<String> = asked.lock().unwrap().iter().filter(|a| a.starts_with("/s/") || a.contains("../s/")).cloned().collect();
    assert!(pieces[0].ends_with("s/12.ts") && pieces.iter().collect::<std::collections::BTreeSet<_>>().len() == pieces.len(), "{pieces:?}");
    r.take_news();
    // What can't be recorded is told, and leaves nothing behind.
    for (what, why) in [("enc.m3u8", "encrypted"), ("page", "form")] {
        r.start(order(format!("{server}/{what}"), &folder), || {}).unwrap();
        assert!(r.await_end(Duration::from_secs(5)));
        let news = r.take_news().unwrap();
        assert!(news.contains(why) && news.contains("not recorded"), "{news}");
    }
    assert_eq!((r.count(), std::fs::read_dir(&folder).unwrap().count()), (1, 1));
    // Another end while it runs.
    r.start(order(format!("{server}/a/5.m3u8?t=1"), &folder), || {}).unwrap();
    until("the recording", 5, || r.running().is_some_and(|s| s.1.length > 0));
    r.set_end(crate::now());
    assert!(r.await_end(Duration::from_secs(5)) && r.count() == 2);
    // A place that is no folder.
    std::fs::write(dir.join("file"), "").unwrap();
    assert!(r.start(order(server, &dir.join("file").join("x")), || {}).unwrap_err().contains("drive"));
}

pub fn recording_on_a_tv(dir: &Path) {
    use crate::accounts::Account;
    use crate::tv::{Deed, Place, Then, Tv};
    use crate::{data, library::{Row, View}, now};
    afresh();
    let folder = dir.join("rec3");
    let (server, asked) = provider(Box::new(|_, _, s| {
        let _ = s.write_all(OK);
        let mut t = 0;
        while s.write_all(&channel(t, t + 100, 5)).is_ok() {
            t += 100;
            std::thread::sleep(Duration::from_millis(5));
        }
    }));
    let list = format!("#EXTM3U\n#EXTINF:-1 tvg-id=\"one\" group-title=\"News\",One\n{server}/live/u/p/1.ts\n#EXTINF:-1 group-title=\"News\",Two\n{server}/live/u/p/2.ts\n#EXTINF:-1 group-title=\"Films\",A Film (2020)\n{server}/movie/u/p/3.mkv\n#EXTINF:-1 group-title=\"Films\",Today\n{server}/movie/u/p/4.mkv\n");
    let mut tv = Tv::default();
    tv.lib.recorder = Recorder::open();
    tv.places = vec![("This device".into(), folder.clone()), ("USB drive".into(), dir.join("rec4"))];
    tv.use_account(Account { id: "a".into(), link: "x".into(), ..Default::default() }, data::parse_playlist(list.clone()));
    let start = now() - 600;
    let stop = start + 1800;
    tv.take_guide(super::guide_of(&[("one", start, stop, "Today")]));
    let find = |tv: &Tv, name: &str| tv.menu().iter().position(|o| o.name.starts_with(name)).unwrap_or_else(|| panic!("no {name} in {:?}", tv.menu().iter().map(|o| &o.name).collect::<Vec<_>>()));
    let pick = |tv: &mut Tv, name: &str, row: usize| { let n = find(tv, name); tv.choose(n, row) };

    // Two plays, and One is to be recorded: that would end it, so it asks.
    let two = tv.play(1, false).unwrap();
    tv.menu_of_row(0);
    assert_eq!(pick(&mut tv, "Record", 0), Then::Menu);
    assert!(tv.menu()[0].name.starts_with("Until Today ends: ") && tv.menu()[0].name.ends_with(" and 5 min"), "{:?}", tv.menu()[0]);
    assert!(matches!(&tv.menu()[0].what, Deed::Record { until, title, .. } if *until == stop + 300 && title == "Today"));
    assert_eq!(pick(&mut tv, "Until I stop", 0), Then::Menu);
    assert!(tv.menu().len() == 2 && tv.begin_recording(|| ()) == false);
    assert_eq!(pick(&mut tv, "Record and stop", 0), Then::Record);
    tv.played(&two.key, 1);
    assert!(tv.begin_recording(|| ()) && tv.recording().unwrap().0 == "One: Today");
    until("the recording", 5, || tv.lib.recorder.running().unwrap().1.length > 40_000);
    assert!(tv.recording().unwrap().1.contains("MB") && !tv.due(true));

    // That channel is watched through the recording. Another one, or a film, asks first.
    let one = tv.play(0, false).unwrap();
    assert!(one.url.starts_with("http://127.0.0.1:") && one.url.ends_with("live.ts") && tv.source(&one.key, &one.url) == one.url);
    assert_eq!(tv.menu_while_playing(0).iter().find(|o| o.button() == "recording").unwrap().name, "Recording");
    assert_eq!(pick(&mut tv, "Recording", 0), Then::Menu);
    find(&tv, "Stop recording");
    find(&tv, "Record until");
    assert!(tv.step(&one.key, true).unwrap().url.is_empty() && tv.menu().len() == 3);
    assert_eq!(pick(&mut tv, "Keep recording", 0), Then::Lists(0));
    assert_eq!(asked.lock().unwrap().len(), 1);
    tv.play(1, false);
    assert_eq!(pick(&mut tv, "Try both", 0), Then::Play(1, false));
    assert!(tv.play(1, false).unwrap().url.starts_with(&server) && tv.lib.recorder.running().is_some());

    // It is in a list of its own, and can be watched from its beginning already.
    assert!(tv.has(Place::Recordings) && tv.place() == Place::Live && tv.side().iter().all(|s| !s.name.contains("ecordings")));
    tv.go(Place::Recordings);
    assert!(tv.place() == Place::Recordings && tv.side().len() == 1 && tv.side_at(0) == 0);
    assert!(tv.lib.view == View::Recordings && tv.lib.rows == [Row::Rec(0)] && !tv.guides() && tv.starred(0).is_none());
    let line = tv.line(0).unwrap();
    assert!(line.title == "Today" && line.end == "Recording now" && line.text.unwrap().starts_with("One"), "{:?}", line.title);
    assert!(tv.about(0, true).text.contains("This device"));
    let rec = tv.play(0, false).unwrap();
    assert!(rec.url.contains("/file/") && !rec.live && rec.length > 40_000 && ask(&rec.url, "Range: bytes=0-187\r\n").1.len() == 188);
    assert!(tv.grown(&rec.key, 1000) > 40_000 && tv.grown("a/live/1", 0) == 0);
    // Nobody has seen all of what is still being recorded.
    tv.record(&rec.key, &rec.title, false, rec.length, rec.length);
    assert!(!tv.lib.history.entries[0].finished());
    tv.played(&rec.key, 0);
    tv.menu_of_row(0);
    pick(&mut tv, "Stop recording", 0);
    assert!(tv.recording().is_none() && tv.status()[1].starts_with("Recorded: Today") && tv.status()[0] == "1 recording", "{:?}", tv.status());
    until("the end of the other", 3, || tv.source(&one.key, &one.url).starts_with(&server));

    // Half watched, it goes on from there under Recordings, and is nowhere else. That stays when the
    // playlist changes: it must not turn into the film of the same name.
    let length = tv.lib.recorder.length(&rec.key);
    assert_eq!(tv.lib.history.entries[0].length, length);
    tv.record(&rec.key, &rec.title, false, 35_000, length);
    tv.take(data::parse_playlist(list.clone()), "");
    assert_eq!(tv.lib.history.entries[0].key, rec.key);
    tv.go(crate::tv::Place::Movies);
    let at = tv.side().iter().position(|s| s.name == "Continue").unwrap();
    tv.choose_side(at);
    assert!(tv.row_of(&rec.key).is_none());
    for begun in [crate::data::Section::All, crate::data::Section::Live, crate::data::Section::Series] {
        (tv.lib.view, tv.lib.begun) = (crate::library::View::Continue, begun);
        tv.lib.update_rows();
        assert!(tv.row_of(&rec.key).is_none());
    }
    tv.go(crate::tv::Place::Live);
    assert!(tv.has(Place::Recordings) && tv.place() == Place::Live && tv.side().iter().all(|s| !s.name.contains("ecordings")));
    tv.go(Place::Recordings);
    assert!(tv.place() == Place::Recordings && tv.side().len() == 1 && tv.side_at(0) == 0);
    let row = tv.row_of(&rec.key).unwrap();
    assert!((30_000..50_000).contains(&tv.play(row, false).unwrap().start));
    // Other devices are not told of it.
    let mut b = crate::sync::Bundle::default();
    b.note(&tv.lib, false);
    assert!(!serde_json::to_string(&b).unwrap().contains("rec/"));

    // It is deleted with its file, and then nothing tells of it.
    tv.menu_of_row(row);
    assert_eq!(pick(&mut tv, "Delete the recording", row), Then::Menu);
    pick(&mut tv, "Delete permanently", row);
    assert!(tv.lib.history.get(&rec.key).is_none() && std::fs::read_dir(&folder).unwrap().count() == 0);
    tv.go(crate::tv::Place::Live);
    assert!(!tv.has(Place::Recordings) && tv.place() == Place::Live);

    // On the other drive. With two connections nothing is asked.
    let line = tv.settings().iter().position(|s| s.name == "Where to save recordings").unwrap();
    assert!(tv.settings()[line].value.as_ref().unwrap().contains("free, about"));
    assert_eq!(tv.change(line), Then::Menu);
    pick(&mut tv, "USB drive", 0);
    tv.expires((0, 2));
    tv.play(1, false);
    tv.menu_of_row(0);
    pick(&mut tv, "Record", 0);
    assert_eq!(pick(&mut tv, "For an hour", 0), Then::Record);
    assert!(tv.begin_recording(|| ()));
    until("the recording", 5, || tv.lib.recorder.running().unwrap().1.length > 0);
    assert!(tv.play(1, false).unwrap().url.starts_with(&server));
    tv.menu_of_row(1);
    pick(&mut tv, "Record", 1);
    assert_eq!(pick(&mut tv, "For an hour", 1), Then::Lists(1));
    assert!(tv.status()[1].contains("Only one recording"));
    tv.lib.recorder.stop();
    assert!(tv.lib.recorder.await_end(Duration::from_secs(5)) && std::fs::read_dir(dir.join("rec4")).unwrap().count() == 1);
    assert_eq!(crate::net::read_connections(br#"{"user_info":{"max_connections":"3"}}"#), 3);
    assert_eq!((crate::net::read_connections(b"{}"), crate::net::read_connections(b"x")), (0, 0));
}

/// A channel that never ends, ten times as fast as real ones: 100 ms of it each 10 ms, about 2 MB per second.
pub fn endless(s: &mut TcpStream) {
    let _ = s.write_all(OK);
    for t in 0..6000u64 {
        if s.write_all(&channel(t * 100, t * 100 + 100, 110)).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Whether each packet of the made-up channel is there once and in its order.
pub fn unbroken(b: &[u8]) -> bool {
    let numbers: Vec<u32> = b.chunks_exact(PACKET).filter(|p| p[4..].ends_with(&[0xbb]) && p[3] & 0x20 == 0).map(|p| u32::from_be_bytes(p[4..8].try_into().unwrap())).collect();
    let wrong: Vec<_> = numbers.windows(2).enumerate().filter(|(_, w)| w[1] != w[0] + 1 && w[1] != (w[0] / 1000 + 1) * 1000).map(|(n, w)| (n * PACKET, w)).collect();
    if !wrong.is_empty() || b.len() % PACKET != 0 {
        println!("{} bytes, wrong at {:?}", b.len(), &wrong[..wrong.len().min(5)]);
    }
    numbers.len() > 1000 && wrong.is_empty()
}

/// A folder in the network that goes away and comes back. `set` does that.
fn over_the_network(folder: &Path, dir: &Path, set: &dyn Fn(bool)) {
    let spare = dir.join("spare");
    let _ = std::fs::remove_dir_all(&spare);
    let here = || std::fs::read_dir(&spare).map_or(0, |d| d.count());
    let (server, asked) = provider(Box::new(|_, _, s| endless(s)));
    let r = Recorder::open();
    let order = || Order { spare: spare.clone(), ..order(format!("{server}/live/5.ts"), folder) };
    let size = || r.running().map_or(0, |s| s.1.size);
    let problem = || r.running().map_or(String::new(), |s| s.1.problem);
    let whole = |key: &str| ask(&r.address(key).unwrap(), "").1;

    // It is away at first, and comes: what was recorded meanwhile gets there too. The channel can be
    // watched all the time.
    set(false);
    let key = r.start(order(), || {}).unwrap();
    until("the trouble", 60, || problem().contains("for now"));
    until("a file here", 30, || here() == 1);
    let live = r.live_address("a/live/5").unwrap();
    let watching = std::thread::spawn(move || {
        let (host, path) = live.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut s = TcpStream::connect(host).unwrap();
        write!(s, "GET /{path} HTTP/1.1\r\n\r\n").unwrap();
        let mut all = vec![];
        s.read_to_end(&mut all).unwrap();
        let from = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        all.split_off(from)
    });
    assert!(r.bytes(&key) > 0 && unbroken(&whole(&key)));
    let before = size();
    set(true);
    until("the way back", 60, || problem().is_empty() && here() == 0);
    // Away once more in the middle, for longer than the memory lasts.
    set(false);
    until("the trouble", 60, || !problem().is_empty());
    let at = size();
    until("more", 40, || size() > at + 14_000_000 && here() == 1);
    // All of it can be read, wherever it is, except what only the folder has.
    set(true);
    until("the way back", 60, || problem().is_empty() && here() == 0);
    assert!(unbroken(&whole(&key)) && size() > before);
    r.stop();
    assert!(r.await_end(Duration::from_secs(30)));
    let done = r.get(&key).unwrap();
    assert!(done.how == How::Whole && done.parts.len() == 1 && done.size == r.bytes(&key) && done.there(), "{done:?}");
    let all = whole(&key);
    assert!(all.len() as u64 == done.size && unbroken(&all) && asked.lock().unwrap().len() == 1, "{} {done:?}", all.len());
    assert!(unbroken(&watching.join().unwrap()));
    assert_eq!(here(), 0);
    let (_, its) = r.picture_at(&key, done.length / 2).unwrap();
    assert!((its - done.length / 2).abs() < 200, "{its} of {}", done.length);
    assert!(r.take_news().unwrap().starts_with("Recorded"));

    // It goes away and stays away: the rest is on the device, and plays as one with what is there.
    let key = r.start(order(), || {}).unwrap();
    until("some of it", 30, || r.get(&key).is_some_and(|g| !g.parts.is_empty()) && size() > 6_000_000);
    set(false);
    until("the trouble", 60, || !problem().is_empty());
    let at = size();
    until("more", 10, || size() > at + 1_000_000);
    r.stop();
    assert!(r.await_end(Duration::from_secs(60)));
    let done = r.get(&key).unwrap();
    assert!(done.how == How::Whole && done.parts.len() == 2 && here() == 1 && r.take_news().unwrap().contains("on this device"), "{done:?}");
    set(true);
    let all = whole(&key);
    assert!(all.len() as u64 == done.size && unbroken(&all), "{} {done:?}", all.len());
    // The app died before it could write that down.
    let mut list = store::load_recordings();
    let one = list.iter_mut().find(|g| g.key == key).unwrap();
    (one.how, one.size, one.length) = (How::Running, 0, 0);
    store::save_recordings(&list);
    let again = Recorder::open();
    until("its size", 30, || again.get(&key).unwrap().size == done.size);
    assert!((again.get(&key).unwrap().length - done.length).abs() <= 200);
    // Both are deleted, wherever their files are.
    for g in again.list() {
        until("the way there", 40, || g.there());
        again.delete(&g.key).unwrap();
    }
    until("the end of the files", 20, || here() == 0);
    assert!(again.count() == 0 && again.take_news().is_none());
}

pub fn recording_over_the_network(dir: &Path) {
    afresh();
    let folder = dir.join("far").join("video");
    crate::place::tests::set(&folder, true);
    over_the_network(&folder, dir, &|there| crate::place::tests::set(&folder, there));
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
}

/// The same with a real file server, which needs one: IPANATV_SHARE is "device:port/share/folder user
/// password", and IPANATV_SHARE_SWITCH a program that is given "on" or "off".
#[test]
#[ignore = "needs a file server"]
fn a_real_share() {
    let text = std::env::var("IPANATV_SHARE").unwrap();
    let mut w = text.split(' ').map(str::to_string);
    let (folder, user, password) = (crate::share::tidy(&w.next().unwrap()).unwrap(), w.next().unwrap(), w.next().unwrap());
    let dir = std::env::temp_dir().join(format!("ipanatv-share-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(std::env::var_os("IPANATV_DATA").is_some(), "never in the real one");
    keep_key();
    let login = crate::share::Login { host: crate::share::host(&folder).unwrap(), user, password };
    let switch = |on: bool| assert!(std::process::Command::new(std::env::var("IPANATV_SHARE_SWITCH").unwrap()).arg(if on { "on" } else { "off" }).status().unwrap().success());
    switch(true);
    // A wrong password, and a share that is not there.
    crate::share::know(&[crate::share::Login { password: "wrong".into(), ..login.clone() }]);
    assert_eq!(crate::share::folders(&folder).unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
    crate::share::know(std::slice::from_ref(&login));
    println!("{:?}", crate::share::shares(&login).unwrap());
    assert!(crate::share::free(&folder).unwrap() > 0);
    // One that lets everybody in.
    if let Ok(open) = std::env::var("IPANATV_SHARE_OPEN") {
        let v = crate::share::Visit::begin(&open, "", "", true).unwrap();
        until("the open folder", 20, || v.found().is_some());
        assert_eq!(v.found(), Some(Ok(vec![])));
        crate::share::know(std::slice::from_ref(&login));
    }
    chosen_on_a_tv(&folder, &login, &dir);
    over_the_network(&folder, &dir, &switch);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The way to a folder in the network with the remote: a wrong password first, then down to the folder.
fn chosen_on_a_tv(folder: &Path, login: &crate::share::Login, dir: &Path) {
    // The last one may have left something.
    let folder = &folder.join(std::process::id().to_string());
    use crate::tv::{Then, Tv};
    let mut tv = Tv::default();
    tv.places = vec![("This device".into(), dir.join("here"))];
    let line = tv.settings().iter().position(|s| s.name == "Where to save recordings").unwrap();
    let find = |tv: &Tv, name: &str| tv.menu().iter().position(|o| o.name.starts_with(name)).unwrap_or_else(|| panic!("no {name} in {:?}", tv.menu().iter().map(|o| &o.name).collect::<Vec<_>>()));
    let wait = |tv: &mut Tv| { let t = Instant::now(); loop { if let Some(said) = tv.visited() { return said; } assert!(t.elapsed().as_secs() < 30); std::thread::sleep(Duration::from_millis(20)); } };
    assert_eq!(tv.change(line), Then::Menu);
    let n = find(&tv, "Network folder");
    assert_eq!(tv.choose(n, 0), Then::Ask);
    assert!(tv.question().fields.len() == 3 && tv.question().typed.is_empty());
    assert!(tv.answer("\n\n", 0).is_err());
    let typed = |password: &str| format!("{}\n{}\n{password}", login.host, login.user);
    assert_eq!(tv.answer(&typed("wrong"), 0), Ok(Then::Visit));
    let (said, next) = wait(&mut tv);
    assert!(next == Then::Ask && said.contains("password") && !said.contains("wrong") && tv.question().typed == typed("wrong"), "{said}");
    assert_eq!(tv.answer(&typed(&login.password), 0), Ok(Then::Visit));
    let parts: Vec<String> = folder.to_str().unwrap().trim_start_matches("smb://").split('/').skip(1).map(str::to_string).collect();
    crate::share::make_folder(folder).unwrap();
    for part in &parts {
        assert_eq!(wait(&mut tv).1, Then::Menu);
        let n = find(&tv, part);
        assert_eq!(tv.choose(n, 0), Then::Visit);
    }
    assert_eq!(wait(&mut tv).1, Then::Menu);
    assert!(tv.lib.settings.record_folder.is_empty());
    let n = find(&tv, "Save in a new folder");
    assert_eq!(tv.choose(n, 0), Then::Visit);
    assert_eq!(wait(&mut tv).1, Then::Settings);
    let own = folder.join("IPanaTV");
    assert!(tv.lib.settings.record_folder == own.to_str().unwrap() && tv.lib.settings.shares.len() == 1);
    assert!(crate::share::folders(&own).unwrap().is_empty());
    // It is still there after closing the app, and can be left and forgotten.
    let again = crate::store::Settings::load();
    assert!(again.shares == tv.lib.settings.shares && again.record_folder == tv.lib.settings.record_folder);
    until("the free room", 20, || tv.settings()[line].value.as_ref().unwrap().contains("free, about"));
    tv.change(line);
    let n = find(&tv, "This device");
    assert_eq!(tv.choose(n, 0), Then::Settings);
    assert!(tv.lib.settings.record_folder.is_empty() && !tv.lib.settings.share_folder.is_empty());
    tv.change(line);
    let n = find(&tv, "Remove the network folder");
    assert_eq!(tv.choose(n, 0), Then::Menu);
    let n = find(&tv, "Remove folder");
    assert_eq!(tv.choose(n, 0), Then::Settings);
    assert!(crate::store::Settings::load().shares.is_empty());
    crate::share::know(std::slice::from_ref(login));
}

#[test]
fn addresses_in_the_network() {
    use crate::share::{Login, host, name, tidy};
    for typed in ["nas/video/tv", " \\\\nas\\video\\tv\\ ", "smb://nas/video/tv/", "//nas/video//tv"] {
        let at = tidy(typed).unwrap_or_else(|| panic!("{typed}"));
        assert_eq!((at.to_str().unwrap(), host(&at).as_deref(), name(&at).as_str()), ("smb://nas/video/tv", Some("nas"), "video/tv on nas"), "{typed}");
    }
    assert!(tidy("  ").is_none() && tidy("smb://").is_none());
    // A login is never shown, not even by accident, and stays on the device.
    let login = Login { host: "nas".into(), user: "me".into(), password: "SECRETPW".into() };
    let mut lib = crate::library::Library::default();
    lib.settings.shares = vec![login];
    lib.settings.record_folder = "smb://nas/video".into();
    lib.settings.share_folder = "smb://nas/video".into();
    let mut b = crate::sync::Bundle::default();
    b.note(&lib, true);
    let all = serde_json::to_string(&b).unwrap();
    assert!(!all.contains("SECRETPW") && !all.contains("nas/video"));
}
