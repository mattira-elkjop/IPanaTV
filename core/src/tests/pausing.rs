//! Pausing and rewinding a made-up channel that runs ten times as fast as real ones.
use super::recording::{endless, provider, unbroken, until};
use crate::place;
use crate::recorder::{Order, Recorder};
use crate::rewind::{self, Rewind, Want};
use crate::stream::{self, PACKET};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};
use std::time::Duration;

/// Small files, so that there are many: a second of the test each.
const PART: u64 = 10_000 * PACKET as u64;

/// A player that comes to this address.
struct Player(TcpStream);

impl Player {
    fn open(url: &str) -> Self {
        let (host, path) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut s = TcpStream::connect(host).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        write!(s, "GET /{path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let (mut head, mut b) = (vec![], [0]);
        while !head.ends_with(b"\r\n\r\n") {
            assert_eq!(s.read(&mut b).unwrap(), 1, "no answer: {}", String::from_utf8_lossy(&head));
            head.push(b[0]);
        }
        Player(s)
    }
    /// So many packets of it.
    fn take(&mut self, packets: usize) -> Vec<u8> {
        let mut b = vec![0; packets * PACKET];
        self.0.read_exact(&mut b).unwrap();
        b
    }
}

fn first_moment(b: &[u8]) -> i64 {
    stream::moments(b).next().unwrap().1
}

fn files(folder: &Path) -> usize {
    std::fs::read_dir(folder).map_or(0, |d| d.count())
}

pub fn pausing_a_channel(dir: &Path) {
    let (open, most, all) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (o, m, a) = (open.clone(), most.clone(), all.clone());
    let (server, _) = provider(Box::new(move |path, _, s| {
        if path == "/strange" {
            let _ = s.write_all(super::recording::OK);
            let _ = s.write_all(&vec![7; 5_000_000]);
            return;
        }
        if path == "/nothing" {
            return;
        }
        a.fetch_add(1, Ordering::SeqCst);
        // This made-up provider only sees that one was closed when it sends more.
        std::thread::sleep(Duration::from_millis(100));
        m.fetch_max(o.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        endless(s);
        o.fetch_sub(1, Ordering::SeqCst);
    }));
    let (rewind, recorder) = (Rewind::the(), Recorder::the());
    let folder = rewind::folder(&dir.join("pause"), "x");
    let drive = |free: u64| *rewind::DRIVE.lock().unwrap() = Some((free, 20_000_000_000));
    drive(15_000_000_000);
    let want = |minutes: u32| Want { channel: "a/live/5".into(), url: format!("{server}/live"), folder: folder.clone(), minutes };

    // Nobody asks the provider before a player comes.
    rewind.begin_with(want(30), &recorder, false, PART).unwrap();
    let begin = rewind.live("a/live/5").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((all.load(Ordering::SeqCst), begin.from), (0, 0));
    let mut live = Player::open(&begin.url);
    assert!(unbroken(&live.take(20_000)));
    // More than is kept in memory, so its beginning is only in the files.
    until("so much", 20, || rewind.now("a/live/5", 0).unwrap().length > 60_000);
    let now = rewind.now("a/live/5", 0).unwrap();
    assert!(now.oldest == 0 && now.left <= 30 * 60_000 - 60_000 && now.left > 28 * 60_000 && now.lost.is_empty(), "{now:?}");
    let back = rewind.jump("a/live/5", now.length, 0).unwrap();
    let mut old = Player::open(&back.url);
    let begun = old.take(55_000);
    assert!(back.from < 1000 && first_moment(&begun) < 1000 && unbroken(&begun));

    // To any moment, and never back when it is to go ahead.
    let at = rewind.jump("a/live/5", 0, 30_000).unwrap();
    assert!((29_000..=30_100).contains(&at.from), "{at:?}");
    assert_eq!(rewind.begins(&at.url), Some(at.from));
    let shown = first_moment(&Player::open(&at.url).take(300));
    assert!((shown - at.from).abs() <= 600, "{shown} for {at:?}");
    assert!(rewind.jump("a/live/5", 30_050, 30_060).unwrap().from > 30_000);
    let last = rewind.jump("a/live/5", 0, i64::MAX).unwrap();
    assert!(rewind.now("a/live/5", 0).unwrap().length - last.from < 10_000);
    assert_eq!((most.load(Ordering::SeqCst), all.load(Ordering::SeqCst)), (1, 1), "one connection for all of that");

    // A recording takes the connection over, and what is kept goes on from there, and back again.
    let order = Order { account: "a".into(), channel: "a/live/5".into(), name: "One".into(), url: format!("{server}/live"), folder: dir.join("rec"), spare: dir.join("rec"), ..Default::default() };
    recorder.start(order, || ()).unwrap();
    until("the recording", 10, || recorder.running().is_some_and(|r| r.1.size > 3_000_000));
    let before = rewind.now("a/live/5", 60_000).unwrap().length;
    until("more of it", 10, || rewind.now("a/live/5", 60_000).unwrap().length > before + 5000);
    recorder.stop();
    assert!(recorder.await_end(Duration::from_secs(5)));
    let before = rewind.now("a/live/5", 60_000).unwrap().length;
    until("more after it", 10, || rewind.now("a/live/5", 60_000).unwrap().length > before + 5000);
    assert_eq!((most.load(Ordering::SeqCst), all.load(Ordering::SeqCst)), (1, 3), "never two at once");

    // Left: nothing stays, and what plays next waits until the connection is free.
    let next = recorder.for_player(&format!("{server}/film"));
    if next.contains("/after/") {
        let mut s = TcpStream::connect(next.strip_prefix("http://").unwrap().split('/').next().unwrap()).unwrap();
        write!(s, "GET /{} HTTP/1.1\r\n\r\n", next.splitn(4, '/').last().unwrap()).unwrap();
        let mut told = String::new();
        s.read_to_string(&mut told).unwrap();
        assert!(told.contains(&format!("Location: {server}/film")), "{told}");
    }
    assert!(!rewind.holds("a/live/5") && !rewind.is_connected());
    until("everything deleted", 5, || !folder.exists());
    until("the connection closed", 5, || open.load(Ordering::SeqCst) == 0);

    // What was watched goes when it is too old, and what was not stays.
    rewind.begin_with(want(0), &recorder, true, PART).unwrap();
    until("ten files", 20, || files(&folder) >= 10);
    let kept = rewind.now("a/live/5", 20_000).unwrap();
    until("the first gone", 5, || rewind.now("a/live/5", 20_000).unwrap().oldest > 5000);
    std::thread::sleep(Duration::from_millis(500));
    let then = rewind.now("a/live/5", 20_000).unwrap();
    assert!(then.oldest <= 15_000 && then.length > kept.length && then.left == 0, "{then:?}");
    // From a place that is gone it goes on with the first that is there.
    let first = rewind.jump("a/live/5", 20_000, 0).unwrap();
    assert!(first.from >= then.oldest && first.from <= then.oldest + 1000);
    until("all but the last gone", 5, || { let n = rewind.now("a/live/5", i64::MAX / 2); n.is_some() && files(&folder) <= 2 });
    rewind.end_now(Duration::from_secs(5));
    assert!(!folder.exists());

    // A drive that gets full: the time left tells so, and what was watched makes room for more.
    drive(2_100_000_000);
    assert!(rewind.begin(want(30), &recorder, true).unwrap_err().contains("2.0 GB must stay free"));
    drive(2_600_000_000);
    rewind.begin_with(want(30), &recorder, true, PART).unwrap();
    until("some", 10, || rewind.now("a/live/5", 0).is_some_and(|n| n.length > 20_000));
    assert!((60_000..20 * 60_000).contains(&rewind.now("a/live/5", 0).unwrap().left));
    drive(1_950_000_000);
    until("no more room", 8, || rewind.now("a/live/5", 0).unwrap().left == 0);
    assert_eq!(rewind.now("a/live/5", 0).unwrap().oldest, 0);
    until("room again", 8, || rewind.now("a/live/5", 20_000).unwrap().oldest > 5000);
    rewind.end_now(Duration::from_secs(5));
    drive(15_000_000_000);

    // Without a place it can still be watched.
    std::fs::write(dir.join("file"), "x").unwrap();
    rewind.begin_with(Want { folder: dir.join("file").join("in"), ..want(30) }, &recorder, false, PART).unwrap();
    let mut live = Player::open(&rewind.live("a/live/5").unwrap().url);
    assert!(unbroken(&live.take(110_000)));
    let now = rewind.now("a/live/5", 0).unwrap();
    assert!(!now.lost.is_empty() && now.left == 0 && now.oldest > 0, "{now:?}");
    rewind.end_now(Duration::from_secs(5));

    // A place in the network that is away for a while.
    let far = dir.join("far");
    place::tests::set(&far, true);
    rewind.begin_with(Want { folder: far.join("x"), ..want(30) }, &recorder, true, PART).unwrap();
    until("some", 10, || rewind.now("a/live/5", 0).is_some_and(|n| n.length > 10_000));
    place::tests::set(&far, false);
    std::thread::sleep(Duration::from_secs(4));
    place::tests::set(&far, true);
    until("more", 30, || rewind.now("a/live/5", 0).unwrap().length > 100_000);
    assert_eq!(rewind.now("a/live/5", 0).unwrap().lost, "");
    let mut old = Player::open(&rewind.jump("a/live/5", 100_000, 0).unwrap().url);
    assert!(unbroken(&old.take(90_000)));
    rewind.end_now(Duration::from_secs(5));
    assert_eq!(files(&far.join("x")), 0);

    // One that can't be kept is only tried once, and one that sends nothing ends for the player.
    let strange = Want { channel: "a/live/6".into(), url: format!("{server}/strange"), ..want(30) };
    rewind.begin(strange.clone(), &recorder, false).unwrap();
    let mut rest = vec![];
    Player::open(&rewind.live("a/live/6").unwrap().url).0.read_to_end(&mut rest).unwrap();
    until("the refusal", 5, || rewind.is_refused("a/live/6"));
    until("its end", 5, || !rewind.holds("a/live/6"));
    assert!(rest.is_empty() && rewind.begin(strange, &recorder, false).is_err());
    rewind.begin(Want { channel: "a/live/7".into(), url: format!("{server}/nothing"), ..want(30) }, &recorder, false).unwrap();
    for _ in 0..2 {
        Player::open(&rewind.live("a/live/7").unwrap().url).0.read_to_end(&mut rest).unwrap();
        assert!(rest.is_empty());
    }
    rewind.end_now(Duration::from_secs(5));

    // What a crash has left goes, and only that.
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["1700000000-1.ts", "1700000000-22.ts", "99999999999-1.ts", "mine.ts"] {
        std::fs::write(folder.join(name), "x").unwrap();
    }
    rewind::clean(folder.clone());
    until("the rest deleted", 5, || files(&folder) == 2);
    assert!(folder.join("mine.ts").exists());

    assert_eq!((rewind::left_free(2_000_000_000), rewind::left_free(500_000_000_000)), (1_000_000_000, 50_000_000_000));
}
