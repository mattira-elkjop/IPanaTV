use crate::accounts::{Account, Kind};
use crate::{data::{self, Section}, guide, intro, media::{self, Length}, order, net, shows, themes, store::{self, History, Picks, Watched}};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};

mod called;
mod newer;
mod opening;
mod pausing;
mod phone;
mod portal;
mod recording;
mod schedule;

const LIST: &str = "\u{feff}#EXTM3U x-tvg-url=\"http://h.test/guide.xml.gz,http://h.test/b.xml\"\r\n\
#EXTINF:-1 tvg-id=\"One.FI\" tvg-name=\"Sample, One\" tvg-logo=\"http://h.test/one.png\" group-title=\"News, 24h\",Sample, One: Päivä\r\nhttp://h.test:80/user/pass/77\r\n\
#EXTINF:-1 group-title=\"Movies\",Film (2024)\r\n#EXTVLCOPT:x=1\r\nHTTP://h.test/movie/user/pass/5.MKV?a=1\r\n\
#EXTINF:-1,Bad\r\nfile:///c:/x.exe\r\n#EXTINF:-1,Plain\r\nhttps://h.test/stream.m3u8\r\n";

#[test]
fn playlist() {
    let l = data::parse_playlist(LIST.into());
    assert_eq!(l.guide_link, "http://h.test/guide.xml.gz");
    let titles: Vec<_> = l.items().map(|i| (i.title, i.kind, l.groups[i.group].name.as_str())).collect();
    assert_eq!(titles, [("Sample, One: Päivä", "live", "News, 24h"), ("Film (2024)", "mkv", "Movies"), ("Plain", "live", "(no category)")]);
    assert_eq!((l.item(0).logo, l.item(1).logo, l.item(0).guide_id), ("http://h.test/one.png", "", "One.FI"));
    assert_eq!(data::filter(&l, Section::All, |_, _| true, "PÄIVÄ sample"), [0]);
    assert_eq!(data::filter(&l, Section::Movies, |g, _| g == 1, ""), [1]);
}

fn tv_guide(dir: &std::path::Path) {
    let long = "word ".repeat(900);
    let xml = format!(r#"<?xml version="1.0"?><!DOCTYPE tv SYSTEM "xmltv.dtd"><tv><channel id="one.fi"><display-name>One</display-name></channel>
<programme start="20261228120000 +0200" stop="20261228130000 +0200" channel="ONE.fi"><title lang="fi">Tom &amp; J&#228;rry</title><title>Second</title><sub-title>Part 2</sub-title><desc>A  cat &amp;
 a mouse</desc><desc>Other language</desc></programme>
<programme start="20261228090000 +0100" stop="20261228110000 +0100" channel="one.fi"><title><![CDATA[Early <b>]]></title><category>x</category></programme><programme start="bad" stop="" channel="a"/>
<programme start="20261228120000 +0200" stop="20261228130000 +0200" channel="two"><title>Tom &amp; J&#228;rry</title><desc>Part 2. A cat &amp; a mouse</desc></programme>
<programme start="20261228130000 +0200" stop="20261228140000 +0200" channel="two"><title>Long</title><desc>{long}</desc></programme>
<programme start="20261220130000 +0200" stop="20261220140000 +0200" channel="two"><title>Days ago</title></programme>"#);
    let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
    gz.write_all(xml.as_bytes()).unwrap();
    let file = dir.join("guide.dat");
    let t = 1798452000; // 2026-12-28 10:00 UTC
    for bytes in [xml.into_bytes(), gz.finish().unwrap()] {
        let built = guide::build(std::io::Cursor::new(bytes), &file, |_| t - 86_400).unwrap();
        // The same after it has been opened from the file.
        for g in [built, guide::open(&file).unwrap()] {
            let now = g.on_now("one.fi", t).unwrap();
            assert_eq!((now.title, now.start, now.stop), ("Tom & Järry", t, t + 3600));
            assert_eq!(guide::text_now(&g, now.text.unwrap()).unwrap(), "Part 2. A cat & a mouse");
            let early = g.on_now("One.FI", t - 3600).unwrap();
            assert_eq!((early.title, early.text), ("Early <b>", None));
            assert_eq!((g.upcoming("one.fi", t).count(), g.end), (1, t + 7200));
            assert_eq!(g.before("one.fi", t).unwrap().title, "Early <b>");
            assert_eq!((g.starting("two", t).unwrap().text, g.before("two", t).is_none()), (now.text, true), "the same text is kept once, and old programmes not at all");
            let long = guide::text_now(&g, g.starting("two", t + 3600).unwrap().text.unwrap()).unwrap();
            assert!(long.len() <= 1200 && long.ends_with("word…"), "{}", long.len());
        }
    }
    let good = std::fs::read(&file).unwrap();
    assert!(!good.windows(5).any(|w| w == b"mouse" || w == b"rry\0\0"), "what is stored is encrypted");
    // Cut off or changed anywhere, it is refused or read right, and never brings the app down.
    for n in (0..good.len()).step_by(97).chain(good.len() - 40..good.len()) {
        std::fs::write(&file, &good[..n]).unwrap();
        assert!(guide::open(&file).is_none());
        let mut bad = good.clone();
        bad[n] ^= 1;
        std::fs::write(&file, &bad).unwrap();
        if let Some(g) = guide::open(&file) {
            let text = g.on_now("one.fi", t).and_then(|p| guide::text_now(&g, p.text?));
            assert!(text.is_none_or(|t| t == "Part 2. A cat & a mouse"));
        }
    }
    // A guide without programmes leaves the earlier one alone.
    std::fs::write(&file, &good).unwrap();
    assert!(guide::build(std::io::Cursor::new("<tv></tv>"), &file, |_| 0).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), good);
    let _ = std::fs::remove_file(&file);
}

#[test]
fn links_names_and_keys() {
    let get = "http://h.test:80/get.php?username=u&password=p&type=m3u_plus&output=ts";
    assert_eq!(data::guide_link("", get), "http://h.test:80/xmltv.php?username=u&password=p");
    assert_eq!(data::guide_link("list", get), "list");
    assert_eq!(data::safe_file_name("A: B/C? ", "mkv"), "A_ B_C_.mkv");
    assert_eq!(data::safe_file_name("con", "mkv"), "video con.mkv");
    assert_eq!(data::key("a", "http://h.test/movie/user/pass/5.mkv"), "a/movie/5");
    assert_eq!(data::key("a", "http://other.test:8080/movie/new/login/5.mkv"), "a/movie/5");
    assert_eq!(data::key("a", "http://h.test/user/pass/77"), "a/live/77");
    assert!(!data::key("a", "https://h.test/a/secret.m3u8?token=secret").contains("secret"));
    assert_eq!((data::clock(3_723_000), data::clock(63_000)), ("1:02:03".into(), "1:03".into()));
}

#[test]
fn resume_rules() {
    let w = |live, position| Watched { live, position, length: 7_200_000, ..Default::default() };
    assert_eq!(w(false, 3_600_000).resume(), Some(3_595_000));
    assert_eq!(w(false, 10_000).resume(), None);
    assert_eq!(w(false, 7_000_000).resume(), None);
    assert_eq!(w(true, 3_600_000).resume(), None);
}

/// Serves `body`, cutting the first `drops` answers short. Without `ranges` it always sends everything.
fn server(body: Vec<u8>, drops: usize, ranges: bool) -> (String, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/movie/u/p/1.mkv", l.local_addr().unwrap());
    let count = Arc::new(AtomicUsize::new(0));
    let c = count.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut req = vec![];
            let mut b = [0; 1];
            while !req.ends_with(b"\r\n\r\n") && s.read(&mut b).unwrap() > 0 {
                req.push(b[0]);
            }
            let req = String::from_utf8(req).unwrap().to_lowercase();
            let from: usize = req.split("range: bytes=").nth(1).and_then(|r| r.split('-').next()).map_or(0, |n| n.parse().unwrap());
            let from = if ranges { from } else { 0 };
            let n = c.fetch_add(1, Ordering::SeqCst);
            let part = &body[from.min(body.len())..];
            let head = if from >= body.len() && ranges {
                format!("416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: 0", body.len())
            } else if from > 0 {
                format!("206 Partial Content\r\nContent-Range: bytes {from}-{}/{}\r\nContent-Length: {}", body.len() - 1, body.len(), part.len())
            } else {
                format!("200 OK\r\nContent-Length: {}", part.len())
            };
            let send = if n < drops { &part[..part.len() / 2] } else { part };
            let _ = s.write_all(format!("HTTP/1.1 {head}\r\nConnection: close\r\n\r\n").as_bytes()).and_then(|_| s.write_all(send));
        }
    });
    (url, count)
}

fn download(url: &str, path: &std::path::Path) -> net::State {
    let d = net::Download::start(url.into(), "k".into(), "t".into(), path.into(), || {});
    loop {
        match d.progress().state {
            net::State::Running => std::thread::sleep(std::time::Duration::from_millis(20)),
            s => return s,
        }
    }
}

#[test]
fn downloads_resume_and_stay_intact() {
    let body: Vec<u8> = (0..900_001u32).map(|n| (n * 7 % 251) as u8).collect();
    let dir = std::env::temp_dir().join(format!("iptv-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (n, (drops, ranges, partial)) in [(2, true, 0), (1, false, 0), (0, true, 1000), (0, true, 900_001), (0, false, 900_001)].into_iter().enumerate() {
        let (url, count) = server(body.clone(), drops, ranges);
        let path = dir.join(format!("{n}.mkv"));
        if partial > 0 {
            std::fs::write(&path, &body[..partial]).unwrap();
        }
        assert_eq!(download(&url, &path), net::State::Finished, "case {n}");
        assert!(std::fs::read(&path).unwrap() == body, "case {n}");
        assert_eq!(count.load(Ordering::SeqCst), drops + 1, "case {n}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

fn m3u(link: &str) -> Account {
    Account { id: "a".into(), link: link.into(), ..Default::default() }
}

fn xtream(server: &str) -> Account {
    let mut a = Account { id: "x".into(), kind: Kind::Xtream, link: server.into(), user: " someone ".into(), password: "p&ss/9".into(), ..Default::default() };
    a.check().unwrap();
    a
}

#[test]
fn accounts() {
    let a = xtream("h.test:8080/get.php?x=1");
    assert_eq!(a.playlist_link(), "http://h.test:8080/get.php?username=someone&password=p%26ss%2F9&type=m3u_plus&output=ts");
    assert_eq!(a.guide_links(""), ["http://h.test:8080/xmltv.php?username=someone&password=p%26ss%2F9"]);
    let mut m = m3u("http://h.test/list.m3u");
    m.guide = " http://a.test/1.xml  http://b.test/2.xml ".into();
    m.check().unwrap();
    assert_eq!(m.guide_links("http://c.test/3.xml"), ["http://a.test/1.xml", "http://b.test/2.xml", "http://c.test/3.xml"]);
    assert!(m3u("ftp://x").check().is_err());
    assert!(Account { kind: Kind::Xtream, link: "http://h.test".into(), ..Default::default() }.check().is_err());
}

/// A server without an M3U file, as some Xtream providers have.
fn xtream_server() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut b = [0; 4096];
            let n = s.read(&mut b).unwrap();
            let req = String::from_utf8_lossy(&b[..n]).into_owned();
            let action = req.split("action=").nth(1).and_then(|r| r.split(' ').next()).unwrap_or("");
            let body = match action {
                "get_live_categories" => r#"[{"category_id":"1","category_name":"News"}]"#,
                "get_live_streams" => r#"[{"num":1,"name":"One \"HD\"","stream_id":11,"category_id":1,"stream_icon":null,"epg_channel_id":"one.fi"}]"#,
                "get_vod_categories" => r#"[{"category_id":2,"category_name":"Films"}]"#,
                "get_vod_streams" => r#"[{"name":"Film","stream_id":"21","category_id":"2","stream_icon":"http://i.test/a.jpg","container_extension":"mkv"}]"#,
                _ => "",
            };
            let code = if body.is_empty() { "403 Forbidden" } else { "200 OK" };
            let _ = s.write_all(format!("HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
        }
    });
    url
}

/// In place of the system's safe for the key, where a test has to bring its own.
#[cfg(not(windows))]
pub fn keep_key() {
    use crate::secret::{Closed, Keeper, protect_with};
    struct Test;
    impl Keeper for Test {
        fn protect(&self, key: &[u8]) -> Option<Vec<u8>> {
            Some(key.iter().map(|b| b ^ 0x5A).chain(*b"safe").collect())
        }
        fn unprotect(&self, sealed: &[u8]) -> Result<Vec<u8>, Closed> {
            if SHUT.get() {
                return Err(Closed::ForNow);
            }
            Ok(sealed.strip_suffix(b"safe").ok_or(Closed::ForGood)?.iter().map(|b| b ^ 0x5A).collect())
        }
    }
    protect_with(Box::new(Test));
}
#[cfg(windows)]
pub fn keep_key() {}

#[cfg(not(windows))]
thread_local!(static SHUT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// Parts that need a data folder of their own, each in a process of its own so that they need not wait
/// for each other. They wait a lot, because they record in real time.
const APART: [&str; 9] = ["found_elsewhere", "passwords", "drive", "reminders", "guide", "records", "records_far_away", "plans", "pauses"];

#[test]
fn recordings_and_plans() {
    let all = APART.map(|part| (part, std::process::Command::new(std::env::current_exe().unwrap()).args(["tests::apart", "--exact", "--ignored", "--nocapture"]).env("IPANATV_PART", part)
        .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap()));
    // Read beside each other, or one that says a lot would stop.
    let all = all.map(|(part, child)| (part, std::thread::spawn(move || child.wait_with_output().unwrap())));
    for (part, done) in all {
        let done = done.join().unwrap();
        let said = String::from_utf8_lossy(&done.stdout).into_owned();
        assert!(done.status.success() && said.contains("1 passed"), "{part}: {said}\n{}", String::from_utf8_lossy(&done.stderr));
    }
}

#[test]
#[ignore = "recordings_and_plans starts it"]
fn apart() {
    let Ok(part) = std::env::var("IPANATV_PART") else { return };
    keep_key();
    let dir = std::env::temp_dir().join(format!("iptv-{part}-{}", std::process::id()));
    unsafe { std::env::set_var("IPANATV_DATA", &dir) };
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    match part.as_str() {
        "records" => {
            recording::recording_a_channel(&dir);
            recording::recording_in_pieces(&dir);
            recording::recording_on_a_tv(&dir);
        }
        "pauses" => pausing::pausing_a_channel(&dir),
        "records_far_away" => recording::recording_over_the_network(&dir),
        "plans" => {
            schedule::planned_for_real(&dir);
            schedule::planned_on_a_tv(&dir);
        }
        "found_elsewhere" => newer::recordings_of_other_devices(),
        "passwords" => newer::passwords_for_the_sync(),
        "reminders" => newer::reminders_without_the_app(),
        "guide" => newer::a_saved_guide_is_refreshed(),
        "drive" => a_drive_between_devices(),
        other => panic!("{other}"),
    }
    std::fs::remove_dir_all(dir).unwrap();
}

fn the_second_engine_is_counted(dir: &std::path::Path) {
    use crate::takeover::{End, begins, chosen, ended, takes_over, told};
    assert_eq!(told(), ["nothing played yet"]);
    begins();
    begins();
    assert_eq!(told()[0], "not needed in 2 plays");
    // A channel that is gone is no reason to keep it.
    takes_over(true, "no answer");
    ended(End::Failed, "");
    assert_eq!(told()[0], "not needed in 2 plays");
    assert!(told().iter().any(|l| l == "It could play 0, and not 1"));
    // One that plays when it is tried again is, and counts once.
    ended(End::Played, "1080p");
    ended(End::Played, "1080p");
    ended(End::Failed, "");
    assert_eq!(told()[0], "needed once in 2 plays");
    assert!(told().iter().any(|l| l == "It could play 1, and not 0") && told().last().unwrap().ends_with("VLC played it: 1080p"));
    chosen();
    assert!(told().iter().any(|l| l == "Chosen by you: once"));
    for _ in 0..30 {
        takes_over(false, "no sound");
    }
    let all = told();
    assert!(all.iter().any(|l| l == "Took over by itself: 31 times"));
    assert_eq!(all.iter().filter(|l| l.ends_with("no sound")).count(), 20);
    let bytes = std::fs::read(dir.join("takeovers")).unwrap();
    assert!(!bytes.windows(8).any(|w| w == b"no sound"));
}

#[test]
fn storage_is_encrypted() {
    keep_key();
    let dir = std::env::temp_dir().join(format!("iptv-store-{}", std::process::id()));
    // Only this test uses the data folder.
    unsafe { std::env::set_var("IPANATV_DATA", &dir) };
    // A test that was stopped may have left it, because process numbers come back.
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (url, _) = server(LIST.replace("pass", "SECRETPW").into_bytes(), 0, true);
    assert_eq!(net::fetch_playlist(&m3u(&url)).unwrap().len(), 3);
    assert_eq!(net::read_playlist(&m3u("")).unwrap().item(1).title, "Film (2024)");
    // A useless answer keeps the earlier copy.
    let (bad, _) = server(b"#EXTM3U\n".to_vec(), 0, true);
    assert!(net::fetch_playlist(&m3u(&bad)).is_err());
    assert_eq!(net::read_playlist(&m3u("")).unwrap().len(), 3);
    // A readable settings file is taken over and removed.
    std::fs::write(dir.join("settings.json"), "\u{feff}{\"accounts\":[{\"id\":\"a\",\"kind\":\"m3u\",\"link\":\"http://h.test/get.php?username=u&password=SECRETPW\"}],\"active\":\"a\"}").unwrap();
    assert!(store::Settings::load().accounts[0].link.ends_with("SECRETPW"));
    assert!(!dir.join("settings.json").exists());
    assert!(store::Settings::load().accounts[0].link.ends_with("SECRETPW") && store::Settings::load().images);
    for f in std::fs::read_dir(&dir).unwrap() {
        let bytes = std::fs::read(f.unwrap().path()).unwrap();
        assert!(!bytes.windows(8).any(|w| w == b"SECRETPW") && !bytes.windows(6).any(|w| w == b"h.test"));
    }
    let x = xtream(&xtream_server());
    let list = net::fetch_playlist(&x).unwrap();
    let got: Vec<_> = list.items().map(|i| (i.title, i.kind, list.groups[i.group].name.as_str(), data::key("x", i.url))).collect();
    assert_eq!(got, [("One  HD", "live", "News", "x/live/11".into()), ("Film", "mkv", "Films", "x/movie/21".into())]);
    assert!(list.item(1).url.ends_with("/movie/someone/p%26ss%2F9/21.mkv"));
    history_survives(&dir);
    tv_guide(&dir);
    saved_guides();
    the_second_engine_is_counted(&dir);
    crate::installer::tests::a_tv_gets_the_app(&dir);
    // It has a folder of its own, so it can go on beside the others.
    let beside = std::env::temp_dir().join(format!("ipanatv-samsung-{}", std::process::id()));
    let samsung = std::thread::spawn({ let d = beside.clone(); move || crate::samsung::tests::a_samsung_tv_gets_the_app(&d) });
    descriptions_from_the_provider();
    names_from_the_provider();
    a_library_goes_on_after_a_refresh();
    called::a_provider_hears_another_name();
    portal::portals(&dir);
    a_library_names_and_joins_series();
    a_tv_names_and_joins_series();
    a_tv_walks_through_the_lists();
    a_tv_searches_guides_and_goes_on();
    channels_as_the_user_wants_them();
    what_was_begun();
    favourites_in_order();
    events_are_followed();
    follows_between_devices(&dir);
    newer::episodes_put_right();
    newer::what_to_watch_next();
    newer::next_between_devices(&dir);
    newer::a_tv_key_goes_along(&dir);
    newer::each_part_has_locks_of_its_own();
    newer::nothing_leads_round_a_lock();
    newer::a_lock_follows_a_renamed_category();
    newer::locks_between_devices(&dir);
    newer::series_without_a_playlist_file();
    newer::ages_and_scores_are_asked_for();
    newer::what_a_touch_starts();
    newer::finnish_ages_are_asked_for();
    newer::found_covers_are_kept();
    newer::covers_and_ages_without_a_key();
    newer::the_tv_looks_for_missing_covers();
    newer::begins_with_the_last_channel();
    a_tv_with_a_pin_and_the_past();
    categories_have_their_place();
    devices_share_what_was_done(&dir);
    // Tampering is noticed.
    let file = m3u("").playlist_file();
    let mut b = std::fs::read(&file).unwrap();
    *b.last_mut().unwrap() ^= 1;
    std::fs::write(&file, b).unwrap();
    assert!(net::read_playlist(&m3u("")).is_err());
    std::fs::remove_dir_all(dir).unwrap();
    samsung.join().unwrap();
    let _ = std::fs::remove_dir_all(beside);
}

#[test]
fn login_stays_with_the_provider() {
    let own = m3u("http://h.test:80/get.php?username=someone&password=hidden99&type=m3u_plus");
    assert!(!own.leaks("http://h.test:8080/logo/someone/hidden99/1.png"));
    assert!(own.leaks("http://ads.test/1.png?u=someone"));
    assert!(own.leaks("http://h.test@ads.test/hidden99.png"));
    assert!(!own.leaks("https://images.test/poster.jpg"));
}

#[test]
fn versions_of_a_title() {
    let titles = ["FI: Film (2024)", "FI: Film (2024) 4K", "fi - film 2024 [HEVC 1080p]", "FI: Film 2 (2024)", "SE: Film (2024)", "FI: Film (2024)", "HD", "4K"];
    let text = titles.iter().enumerate().map(|(n, t)| format!("#EXTINF:-1,{t}\nhttp://h.test/movie/u/p/{}.mkv\n", if n == 5 { 0 } else { n })).collect::<String>();
    let channels = ["TV4 HD", "TV4 ᶠᴴᴰ", "TV4+ HD", "TV4"].iter().enumerate().map(|(n, t)| format!("#EXTINF:-1,{t}\nhttp://h.test/u/p/{n}\n")).collect::<String>();
    let l = data::parse_playlist(format!("#EXTM3U\n{text}{channels}"));
    assert_eq!(data::versions(&l, 0), [0, 1, 2]);
    assert_eq!(data::versions(&l, 3), [3]);
    // A title that is nothing but a quality has no copies.
    assert!(data::versions(&l, 6).is_empty());
    assert_eq!(data::versions(&l, 8), [8, 9, 11]);
    // What needs less than this one, the best of it first.
    let lighter = |n: usize| data::lighter(&l, "a", &data::key("a", l.item(n).url)).into_iter().map(|c| (c.0, c.1)).collect::<Vec<_>>();
    assert_eq!(lighter(9), [(data::key("a", l.item(8).url), "HD".to_string()), (data::key("a", l.item(11).url), "Standard".to_string())]);
    assert!(lighter(11).is_empty() && data::lighter(&l, "a", "a/none").is_empty());
    let mut order = ["F SD", "F 4K", "F", "F FHD", "F HD", "F 4K HEVC", "F ᶠᴴᴰ HEVC"];
    order.sort_by_key(|t| data::weight(t));
    assert_eq!(order, ["F SD", "F", "F HD", "F ᶠᴴᴰ HEVC", "F FHD", "F 4K HEVC", "F 4K"]);
    assert_eq!((data::quality("Film [HEVC 1080p]"), data::quality("Film")), ("HEVC 1080P".into(), String::new()));
}

#[test]
fn favourites_and_categories() {
    let mut p = Picks::default();
    ["a", "b", "c", "b"].iter().for_each(|k| p.toggle(k, "t"));
    let keys = |p: &Picks| p.favourites.iter().map(|f| f.key.clone()).collect::<Vec<_>>();
    assert_eq!(keys(&p), ["a", "c"]);
    p.toggle("d", "t");
    p.move_favourite("d", "a");
    assert_eq!(keys(&p), ["d", "a", "c"]);
    p.move_favourite("d", "a");
    assert_eq!(keys(&p), ["a", "d", "c"]);

    let all = ["A", "B", "C", "D"];
    let mut p = Picks::default();
    let shown = |p: &Picks, all: &[&'static str]| p.arrange(all.iter().copied()).into_iter().map(|n| all[n]).collect::<Vec<_>>();
    p.move_category(&all, 2, 0);
    assert_eq!((shown(&p, &all), p.order.len()), (vec!["C", "A", "B", "D"], 1));
    p.move_category(&shown(&p, &all), 0, 1);
    assert_eq!(shown(&p, &all), ["A", "C", "B", "D"]);
    p.move_category(&shown(&p, &all), 3, 2);
    assert_eq!(shown(&p, &all), ["A", "C", "D", "B"]);
    // Moved from an automatic order, everything stays as it was on screen but that one.
    let mut q = Picks { sorted: order::Order::Reversed, ..Default::default() };
    q.move_category(&["D", "C", "B", "A"], 3, 0);
    assert_eq!((q.sorted, shown(&q, &all)), (order::Order::Own, vec!["A", "D", "C", "B"]));
    let mut names = ["★ news 10", "news 2", "4k", "sports", "action"];
    names.sort_by_cached_key(|n| order::Order::key(n));
    assert_eq!(names, ["4k", "action", "news 2", "★ news 10", "sports"]);
    // A new category keeps its place among those that were never moved.
    assert_eq!(shown(&p, &["N", "A", "B", "C", "D"]), ["A", "C", "D", "N", "B"]);
}

#[test]
fn film_length() {
    let mut mkv = vec![0x1a, 0x45, 0xdf, 0xa3, 0x82, 0, 0]; // header with two bytes of content
    mkv.extend([0x18, 0x53, 0x80, 0x67, 0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]); // segment of unknown size
    mkv.extend([0xec, 0x83, 1, 2, 3]); // filler
    mkv.extend([0x15, 0x49, 0xa9, 0x66, 0x80 | 18, 0x2a, 0xd7, 0xb1, 0x83, 0x0f, 0x42, 0x40, 0x44, 0x89, 0x88]);
    mkv.extend(7_200_000f64.to_be_bytes());
    assert_eq!(media::length(&mkv), Length::Ms(7_200_000));
    for n in 0..mkv.len() {
        media::length(&mkv[..n]); // a partial file must not cause a crash
    }
    let part = |name: &[u8], content: &[u8]| [&(content.len() as u32 + 8).to_be_bytes()[..], name, content].concat();
    let mut head = vec![0; 12];
    head.extend(1000u32.to_be_bytes());
    head.extend(5_400_000u32.to_be_bytes());
    let (start, index) = (part(b"ftyp", b"isom0000"), part(b"moov", &part(b"mvhd", &head)));
    assert_eq!(media::length(&[start.clone(), index.clone()].concat()), Length::Ms(5_400_000));
    assert_eq!(media::length(&[start, part(b"mdat", &[0; 50]), index].concat()), Length::AtEnd);
}

#[test]
fn when_a_download_can_be_watched() {
    let (gb, hour) = (1_000_000_000u64, 3_600_000);
    // 12.2 GB in two hours needs 1.7 MB/s.
    assert_eq!(media::speed(media::needed(12_200_000_000, 2 * hour)), "1.7 MB/s");
    // Fast enough: only the first minute has to be there.
    let w = media::wait(0, 6 * gb, 5e6, 2 * hour, 0).unwrap();
    assert!((5.0..30.0).contains(&w), "{w}");
    // Too slow: the end of the download decides. Nothing runs out if it starts then.
    let w = media::wait(0, 12_200_000_000, 1e6, 2 * hour, 0).unwrap();
    assert!((w - (12_200.0 / 0.85 - 7200.0)).abs() < 1.0, "{w}");
    // Further into the film, more has to be there.
    assert!(media::wait(gb, 12 * gb, 1e6, 2 * hour, hour).unwrap() > media::wait(gb, 12 * gb, 1e6, 2 * hour, 0).unwrap());
    assert_eq!(media::wait(gb, gb, 0.0, 0, 0), Some(0.0));
    assert_eq!(media::wait(0, gb, 1e6, 0, 0), None);
    assert!(media::verdict(1e6, 12_200_000_000, 2 * hour).contains("Too slow"));
    assert!(media::verdict(5e6, 12_200_000_000, 2 * hour).contains("play well"));
}

#[test]
fn waits_that_count() {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let (mut at, mut position) = (0u64, 0i64);
    let now = |at: u64| start + Duration::from_millis(at);
    let mut flow = media::Flow::new(start);
    // Plays or waits for a while, looked at five times a second as in the app.
    let mut go = |flow: &mut media::Flow, seconds: u64, plays: bool| {
        for _ in 0..seconds * 5 {
            at += 200;
            position += if plays { 200 } else { 0 };
            flow.playing(now(at), position);
        }
        now(at)
    };
    // Waits after the start and after every jump are shown, but not counted.
    for _ in 0..6 {
        let t = go(&mut flow, 5, false);
        assert!(flow.waiting && flow.stops(t) == 0);
        let t = go(&mut flow, 4, true);
        assert!(!flow.waiting);
        flow.interrupted(t);
    }
    // One wait is one stop, however long, and short breaks after it count as well.
    go(&mut flow, 12, true);
    let t = go(&mut flow, 30, false);
    assert!(flow.waiting && flow.stops(t) == 1);
    go(&mut flow, 3, true);
    let t = go(&mut flow, 3, false);
    assert_eq!(flow.stops(t), 2);
    // A hiccup under two seconds is none.
    go(&mut flow, 20, true);
    let t = go(&mut flow, 1, false);
    assert!(!flow.waiting && flow.stops(t) == 2);
    // A jump does not hide the stops before it, but time does.
    flow.interrupted(t);
    assert_eq!((flow.stops(t), flow.stops(t + Duration::from_secs(700))), (2, 0));
}

#[test]
fn larger_buffers() {
    let s = |live_buffer, film_buffer| store::Settings { live_buffer, film_buffer, ..Default::default() };
    let new = store::Settings::default();
    assert!(new.live_buffer == 2.0 && store::LIVE_BUFFERS.contains(&new.live_buffer) && store::FILM_BUFFERS.contains(&new.film_buffer));
    assert_eq!((s(10.0, 10.0).larger_buffer(true, None), s(10.0, 30.0).larger_buffer(false, None)), (Some(20.0), Some(60.0)));
    assert_eq!((s(0.5, 10.0).larger_buffer(true, None), s(1.0, 10.0).larger_buffer(true, None)), (Some(1.0), Some(2.0)));
    assert_eq!((s(30.0, 60.0).larger_buffer(true, None), s(30.0, 60.0).larger_buffer(false, None)), (None, None));
    assert_eq!((s(2.0, 10.0).larger_buffer(true, Some(10.0)), s(2.0, 10.0).larger_buffer(true, Some(30.0))), (Some(20.0), None));
}

#[test]
fn help_for_a_channel_that_keeps_stopping() {
    use media::{Flow, Help};
    use std::time::{Duration, Instant};
    let start = Instant::now();
    /// A channel that plays and waits in turn, looked at five times a second. Every answer is noted,
    /// with the second that it came in.
    struct Tv(Instant, u64, i64, Flow, f32, Vec<(u64, Help)>);
    impl Tv {
        fn go(&mut self, seconds: u64, plays: bool) {
            for _ in 0..seconds * 5 {
                (self.1, self.2) = (self.1 + 200, self.2 + if plays { 200 } else { 0 });
                let now = self.0 + Duration::from_millis(self.1);
                self.3.playing(now, self.2);
                match self.3.help(now, self.4) {
                    Help::Nothing => continue,
                    Help::Larger(b) => {
                        self.4 = b;
                        self.3.interrupted(now);
                        self.5.push((self.1 / 1000, Help::Larger(b)));
                    }
                    Help::Lighter => if self.5.last().is_none_or(|l| l.1 != Help::Lighter) { self.5.push((self.1 / 1000, Help::Lighter)) },
                }
            }
        }
        fn turns(&mut self, n: usize, plays: u64, waits: u64) {
            for _ in 0..n {
                self.go(plays, true);
                self.go(waits, false);
            }
        }
    }
    let tv = |buffer| Tv(start, 0, 0, Flow::new(start), buffer, vec![]);
    // Two steps, each at the third stop since the one before, and then no more.
    let mut t = tv(2.0);
    t.turns(2, 40, 4);
    assert!(t.5.is_empty());
    t.turns(1, 40, 4);
    assert_eq!(t.5, [(130, Help::Larger(5.0))]);
    // The stops before it are done with.
    assert_eq!(t.3.stops(start + Duration::from_millis(t.1)), 0);
    t.turns(3, 40, 4);
    assert_eq!(t.5[1].1, Help::Larger(10.0));
    t.turns(3, 40, 4);
    assert!(t.5.len() == 3 && t.5[2].1 == Help::Lighter);
    // Media3 counts from the beginning after it has connected again, so those were broken connections.
    let mut t = tv(2.0);
    for _ in 0..6 {
        t.turns(1, 30, 9);
        t.2 = 0;
    }
    assert!(t.5.is_empty(), "{:?}", t.5);
    // Stops that are far apart are left alone, and so is one long wait.
    let mut t = tv(2.0);
    t.turns(8, 170, 4);
    t.go(200, false);
    assert!(t.5.is_empty());
    // A third of it does not arrive: a larger buffer would only be emptied again.
    let mut t = tv(2.0);
    t.turns(3, 12, 6);
    assert_eq!(t.5.iter().map(|h| h.1).collect::<Vec<_>>(), [Help::Lighter]);
    // Too small a step is skipped, and there is none beyond the largest.
    for (buffer, help) in [(0.5, Help::Larger(5.0)), (10.0, Help::Larger(20.0)), (30.0, Help::Lighter)] {
        let mut t = tv(buffer);
        t.turns(3, 40, 4);
        assert_eq!(t.5[0].1, help);
    }
    // Lost connections are another matter.
    let mut t = tv(2.0);
    for _ in 0..6 {
        t.turns(1, 40, 4);
        t.3.lost(start + Duration::from_millis(t.1));
    }
    assert!(t.5.is_empty() && t.3.stops(start + Duration::from_millis(t.1)) == 0);
    // VLC's position stands still although the buffer plays, and leaps: only what ran empty counts.
    let vlc = |empties: bool| {
        let (mut flow, mut at, mut got) = (Flow::new(start), 0u64, vec![]);
        for turn in 0..3u32 {
            for step in 0..200u64 {
                at += 200;
                // For the last five of forty seconds nothing arrives. If it ran empty, it goes on from there.
                let gone = if empties { 5_000 * turn as i64 } else { 0 };
                let position = (turn as u64 * 40_000 + step.min(174) * 200) as i64 - gone;
                flow.playing_vlc(start + Duration::from_millis(at), position, if empties { turn } else { 0 }, 5.0);
                assert!(!flow.waiting);
                got.push(flow.help(start + Duration::from_millis(at), 5.0));
            }
        }
        flow.playing_vlc(start + Duration::from_millis(at + 200), 120_000 - if empties { 15_000 } else { 0 }, if empties { 3 } else { 0 }, 5.0);
        got.push(flow.help(start + Duration::from_millis(at + 200), 5.0));
        got.retain(|h| *h != Help::Nothing);
        got
    };
    assert_eq!((vlc(false), vlc(true)), (vec![], vec![Help::Larger(10.0)]));
    // Neither do waits after a pause count.
    for _ in 0..6 {
        t.3.interrupted(start + Duration::from_millis(t.1));
        t.turns(1, 5, 4);
    }
    assert!(t.5.is_empty());
}

#[test]
fn subscriptions() {
    let status = |link: &str| m3u(link).status_link();
    let api = Some("http://h.test:80/player_api.php?username=a&password=b%2F1".to_string());
    assert_eq!(status("http://h.test:80/get.php?username=a&password=b%2F1&type=m3u_plus&output=ts"), api);
    assert_eq!(status("http://h.test:80/get.php?type=m3u&password=b%2F1&username=a"), api);
    assert_eq!(status("http://h.test:80/playlist/a/b%2F1/m3u_plus?output=hls"), api);
    for other in ["http://h.test/list.m3u", "http://h.test/get.php?username=a", "http://h.test/get.php?username=&password=", "http://h.test/playlist/list.m3u", "C:\\get.php?username=a&password=b"] {
        assert_eq!(status(other), None, "{other}");
    }
    assert_eq!(xtream("http://h.test").status_link().unwrap(), "http://h.test/player_api.php?username=someone&password=p%26ss%2F9");

    let read = |info: &str| net::read_expiry(format!("{{\"user_info\":{info}}}").as_bytes());
    assert_eq!(read(r#"{"auth":1,"exp_date":"1800000000"}"#), Some(1_800_000_000));
    assert_eq!(read(r#"{"exp_date":1800000000}"#), Some(1_800_000_000));
    assert_eq!((read(r#"{"auth":1,"exp_date":null}"#), read(r#"{"exp_date":""}"#)), (Some(0), Some(0)));
    // A refused login or another kind of answer is not a subscription without an end.
    for bad in [r#"{"auth":0,"exp_date":null}"#, r#"{"auth":"0"}"#, "{}", "[]", r#"{"exp_date":"soon"}"#] {
        assert_eq!(read(bad), None, "{bad}");
    }
    assert_eq!(net::read_expiry(b"<html>"), None);

    let day = 86_400;
    let soon = |end| crate::subscription(end, 1_800_000_000).1;
    assert!(!soon(0) && !soon(1_800_000_000 + 30 * day) && soon(1_800_000_000 + 3 * day) && soon(1_799_999_999));
}

#[test]
fn refreshing_in_time() {
    use std::time::Duration;
    let hours = |h: u64| Some(Duration::from_secs(h * 3600));
    let due = store::refresh_due;
    assert!(due(24, hours(25), false) && due(24, hours(25), true) && !due(24, hours(23), true));
    assert!(due(0, hours(0), true) && !due(0, hours(500), false));
    assert!(!due(store::BY_HAND, hours(9999), true));
    // A first refresh always happens.
    assert!(due(store::BY_HAND, None, true) && due(12, None, false));
}

fn film(key: &str, position: i64) -> Watched {
    Watched { key: key.into(), title: format!("Film {key}"), position, length: 7_200_000, ..Default::default() }
}

/// Part of the storage test, because only that one uses the data folder.
fn history_survives(dir: &std::path::Path) {
    let positions = || History::load().entries.iter().map(|e| e.position).collect::<Vec<_>>();
    let at = |copy: &str| dir.join(format!("history.{copy}"));
    let mut h = History::default();
    let mut save = |ms: i64| {
        h.record(film("a/movie/1", ms));
        assert!(h.save());
    };
    save(100_000);
    save(200_000);
    assert_eq!(positions(), [200_000]);
    // A damaged, an empty and a missing file: the one before it is used, and the damaged one is kept.
    save(300_000);
    for damage in [Some(&b"rubbish"[..]), Some(b""), None] {
        match damage {
            Some(d) => std::fs::write(at("dat"), d).unwrap(),
            None => drop(std::fs::remove_file(at("dat"))),
        }
        assert_eq!(positions(), [200_000], "{damage:?}");
    }
    assert!(at("damaged").exists());
    // Power lost between the two renames: the finished new file counts.
    save(400_000);
    std::fs::rename(at("dat"), at("new")).unwrap();
    assert_eq!(positions(), [400_000]);
    // The last two are both lost: the copy from when the app was opened is left.
    std::fs::remove_file(at("new")).unwrap();
    std::fs::write(at("last"), b"x").unwrap();
    assert_eq!(positions(), [400_000]);
    // The disk refuses to save: the user is told, and nothing is lost.
    save(500_000);
    std::fs::create_dir(at("new")).unwrap();
    assert!(!History::default().save());
    std::fs::remove_dir(at("new")).unwrap();
    assert_eq!(positions(), [500_000]);
    // What the user deletes is really gone.
    assert!(History::default().save_after_delete());
    assert!(positions().is_empty() && !at("last").exists());

    // The app is killed again and again while it saves.
    let mut best = 0;
    for n in 0..12 {
        let child = std::process::Command::new(std::env::current_exe().unwrap()).args(["--ignored", "--exact", "tests::saves_until_killed"]).env("IPANATV_DATA", dir).stdout(std::process::Stdio::null()).spawn().unwrap();
        let mut child = Killed(child);
        let from = std::time::Instant::now();
        while History::load().entries.first().map_or(0, |e| e.position) <= best && from.elapsed().as_secs() < 20 {
            std::thread::sleep(std::time::Duration::from_millis(20 + n * 7));
        }
        // Reading while it saves never finds nothing, nor calls a good file damaged.
        let _ = std::fs::remove_file(at("damaged"));
        for _ in 0..40 {
            assert_eq!(History::load().entries.len(), 300, "round {n}");
        }
        assert!(!at("damaged").exists(), "round {n}");
        child.0.kill().unwrap();
        child.0.wait().unwrap();
        let h = History::load();
        assert_eq!(h.entries.len(), 300, "round {n}");
        assert!(h.entries[0].position > best, "round {n}");
        best = h.entries[0].position;
    }
}

/// Does not outlive a test that fails.
struct Killed(std::process::Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

#[test]
#[ignore = "started by history_survives"]
fn saves_until_killed() {
    keep_key();
    let mut h = History::load();
    for n in 0..300 {
        if h.get(&format!("a/movie/{n}")).is_none() {
            h.record(film(&format!("a/movie/{n}"), 100_000));
        }
    }
    loop {
        let next = h.entries.iter().map(|e| e.position).max().unwrap() + 1;
        h.record(film("a/movie/7", next));
        let _ = h.save();
    }
}

#[test]
fn the_key_is_never_replaced_lightly() {
    keep_key();
    let dir = std::env::temp_dir().join(format!("iptv-key-{}", std::process::id()));
    let (file, copy) = (dir.join("key.dat"), dir.join("key.copy"));
    let key = crate::secret::load_key(&dir).unwrap();
    std::fs::write(&file, b"damaged").unwrap();
    assert_eq!(crate::secret::load_key(&dir).unwrap(), key);
    std::fs::remove_file(&file).unwrap();
    assert_eq!(crate::secret::load_key(&dir).unwrap(), key);
    // The copy is made for keys from before there was one, and damage to it is repaired.
    std::fs::write(&copy, b"damaged").unwrap();
    assert_eq!(crate::secret::load_key(&dir).unwrap(), key);
    assert_eq!(std::fs::read(&file).unwrap(), std::fs::read(&copy).unwrap());
    // Held by another program, or a safe that does not answer: no key for now, instead of a new one.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let hold = |f| std::fs::OpenOptions::new().read(true).share_mode(0).open(f).unwrap();
        let _held = (hold(&file), hold(&copy));
        assert!(crate::secret::load_key(&dir).is_none());
    }
    #[cfg(not(windows))]
    {
        SHUT.set(true);
        assert!(crate::secret::load_key(&dir).is_none());
        SHUT.set(false);
    }
    assert_eq!(crate::secret::load_key(&dir).unwrap(), key);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn watched_stays_watched() {
    let mut h = History::default();
    h.record(film("k", 7_100_000));
    // Opened again by mistake.
    h.record(film("k", 12_000));
    assert!(h.entries[0].done && h.entries.len() == 1);
    // A place is kept when the film is only started over for a moment, or its length is unknown for once.
    h.record(film("m", 3_600_000));
    h.record(film("m", 5_000));
    h.record(Watched { length: 0, ..film("m", 0) });
    assert_eq!((h.entries[0].position, h.entries[0].length), (3_600_000, 7_200_000));
    h.record(film("m", 90_000));
    assert_eq!(h.entries[0].position, 90_000);
    // History from version 1.0.0.
    let old: History = serde_json::from_str(r#"[{"key":"a/movie/1","title":"F","live":false,"position":5,"length":9,"last":1}]"#).unwrap();
    assert!(!old.entries[0].done);
}

#[test]
fn history_follows_renumbered_titles() {
    let list = |items: &[(&str, &str)]| data::parse_playlist(items.iter().fold("#EXTM3U\n".to_string(), |s, (t, u)| s + &format!("#EXTINF:-1,{t}\nhttp://h.test/movie/u/p/{u}.mkv\n")));
    let known = [("a/movie/1", "Film"), ("a/movie/2", "Other"), ("a/movie/3", "Gone")];
    let new = data::moved(&list(&[("Film", "91"), ("Film", "92"), ("Other", "2"), ("Other", "93")]), "a", known.into_iter());
    assert_eq!(new.into_iter().collect::<Vec<_>>(), [("a/movie/1".to_string(), "a/movie/91".to_string())]);
    assert!(data::moved(&list(&[]), "a", known.into_iter()).is_empty());
}

#[test]
fn sections() {
    use Section::*;
    let cases = [
        ("News HD", "http://h.test/u/p/1", Live),
        ("News", "http://h.test/live/u/p/2.ts", Live),
        ("Film (2024)", "http://h.test/movie/u/p/3.mkv", Movies),
        // The address counts more than the title, and an odd file type is no channel.
        ("S01E02 the film", "http://h.test/movie/u/p/4.wmv", Movies),
        ("Show", "http://h.test/series/u/p/5.webm", Series),
        ("Show S01E02", "http://h.test/files/a.mp4", Series),
        ("Show s1 e12 - Päivä", "http://h.test/files/b.mp4", Series),
        ("Show 2x05", "http://h.test/files/c.mp4", Series),
        ("Ocean's 11 1920x1080 É S E3 x", "http://h.test/files/d.mp4", Movies),
        ("Series 7 S01E02", "http://h.test/u/p/9", Live),
    ];
    let l = data::parse_playlist(cases.iter().fold("#EXTM3U\n".into(), |s, (t, u, _)| s + &format!("#EXTINF:-1 group-title=\"G\",{t}\n{u}\n")));
    for (i, (title, _, section)) in l.items().zip(cases) {
        assert_eq!((i.section, i.is_live()), (section, section == Live), "{title}");
    }
    // The four episodes are of one show.
    assert_eq!((l.groups[0].counts, l.shows.len()), ([3, 3, 1, 7], 1));
    assert_eq!(data::filter(&l, Series, |_, _| true, "show"), [4, 5, 6, 7]);
}

#[test]
fn episodes_in_titles() {
    for (title, name, season, number) in [
        ("Alex S02E01", "Alex", 2, 1),
        ("Alex - S01E06", "Alex", 1, 6),
        ("Hassel S01 E09", "Hassel", 1, 9),
        ("SE - Bron (2011) S03E10 - Slutet", "SE - Bron (2011)", 3, 10),
        ("Show 2x05", "Show", 2, 5),
        ("Päivä s1 e12", "Päivä", 1, 12),
        ("Show S01EP04", "Show", 1, 4),
        ("Show S01E01E02", "Show", 1, 1),
        ("Show Season 2 Episode 14", "Show", 2, 14),
        ("Serie Staffel 1 Folge 3", "Serie", 1, 3),
        ("Doku S2024E117", "Doku", 2024, 117),
        ("Show EP07", "Show", 1, 7),
        ("Show Episode 8", "Show", 1, 8),
        ("EP03 - Jakten", "", 1, 3),
        ("S01E02", "", 1, 2),
        // The letter O for a zero.
        ("Leif Och Billy SO1E06 SE", "Leif Och Billy", 1, 6),
        ("Leif Och Billy SO1E10 SE", "Leif Och Billy", 1, 10),
        ("Show SO2 EO7", "Show", 2, 7),
        ("Show S1OE1O", "Show", 10, 10),
        // Only a season.
        ("Morden I Sandhamn S01", "Morden I Sandhamn", 1, shows::WHOLE),
        ("Morden I Sandhamn S05 SE", "Morden I Sandhamn", 5, shows::WHOLE),
        ("Show Season 2", "Show", 2, shows::WHOLE),
    ] {
        let p = shows::place(title).unwrap_or_else(|| panic!("{title}"));
        assert_eq!((shows::name(title), p.season, p.number), (name, season, number), "{title}");
    }
    for title in ["Film (2024)", "Ocean's 11", "E3 2024", "1920x1080", "Se7en", "Apollo 13", "S.W.A.T.", "", "É", "Season", "Sole", "Solo 2", "So1o", "EO", "SOE", "Soe1"] {
        assert_eq!(shows::place(title), None, "{title}");
    }
    assert!(shows::nameless("EP03 - Jakten") && !shows::nameless("Film") && !shows::nameless("Alex S01E01"));
}

fn playlist_of(titles: &[(&str, &str, &str)]) -> data::Playlist {
    data::parse_playlist(titles.iter().fold("#EXTM3U\n".into(), |s, (g, t, u)| s + &format!("#EXTINF:-1 group-title=\"{g}\",{t}\nhttp://h.test/{u}\n")))
}

#[test]
fn shows_of_a_playlist() {
    // As in a real playlist: nameless ones in a row, seasons in any order, and one name written in two ways.
    let l = playlist_of(&[
        ("Nordic", "EP01 - 23 September 2009", "series/u/p/1.mkv"),
        ("Nordic", "EP02 - Gripanden", "series/u/p/2.mkv"),
        ("Nordic", "EP01 - Other", "series/u/p/3.mkv"),
        ("Nordic", "Alex S02E01", "series/u/p/4.mkv"),
        ("Nordic", "Alex S02E02", "series/u/p/5.mkv"),
        ("Nordic", "Alex - S01E02", "series/u/p/6.mkv"),
        ("Nordic", "Alex - S01E01", "series/u/p/7.mkv"),
        ("Nordic", "Alex S01E01 4K", "series/u/p/8.mkv"),
        ("English", "Alex S01E01", "series/u/p/9.mkv"),
        ("English", "Film", "movie/u/p/10.mkv"),
    ]);
    let shows: Vec<(&str, usize)> = l.shows.iter().map(|s| (s.name.as_str(), s.episodes.len())).collect();
    assert_eq!(shows, [("(no series name) 23 September 2009", 2), ("(no series name) Other", 1), ("Alex", 5), ("Alex", 1)]);
    assert_eq!((l.groups[0].counts, l.groups[1].counts), ([0, 0, 3, 3], [0, 1, 1, 2]));
    let alex = &l.shows[2];
    assert_eq!(alex.episodes.iter().map(|e| e.item).collect::<Vec<_>>(), [6, 7, 5, 3, 4]);
    assert_eq!((alex.seasons(), alex.size()), (vec![1, 2], "2 seasons, 5 episodes".to_string()));
    // The next episode is not a copy of this one, goes on in the next season, and ends with the last.
    assert_eq!((alex.after(6), alex.after(7), alex.after(5), alex.after(4)), (Some(5), Some(5), Some(3), None));
    assert_eq!((l.show_of(4), l.show_of(9)), (Some(2), None));
    // Every "EP01" would be a copy of every other one.
    assert_eq!((data::versions(&l, 0), data::versions(&l, 6).len()), (vec![0], 3));
    // One show in four ways of writing, as a real provider has it. The address keeps its codes.
    let leif = playlist_of(&[
        ("Nordic", "Leif Och Billy SO1E06 SE", "series/u/p/1.mkv"),
        ("Nordic", "Leif och Billy S02E01", "series/u/p/2.mkv"),
        ("Nordic", "Leif & Billy S01E01", "series/u/p/3.mkv"),
        ("Nordic", "Leif &amp; Billy S01E02", "series/u/p/4.mkv?a=1&amp;b=2"),
        ("Nordic", "Leif S01E01", "series/u/p/5.mkv"),
        ("Nordic", "Och Billy S01E01", "series/u/p/6.mkv"),
    ]);
    assert_eq!(leif.shows.iter().map(|s| (s.name.as_str(), s.episodes.len())).collect::<Vec<_>>(), [("Leif Och Billy", 4), ("Leif", 1), ("Och Billy", 1)]);
    assert_eq!((leif.item(3).title, leif.item(3).url), ("Leif & Billy S01E02", "http://h.test/series/u/p/4.mkv?a=1&amp;b=2"));
    assert_eq!(data::show_key("a", "N", "Leif & Billy"), data::show_key("a", "N", "LEIF OCH BILLY"));
    // A name without such words keeps the key that earlier versions gave it.
    assert_eq!(data::old_show_keys("a", "N", "Alex (2017)"), [data::show_key("a", "N", "Alex (2017)"), data::show_key("a", "N", "Alex (2017)")]);
    let gone = data::moved(&l, "a", [("a/series/77", "EP01 - Other"), ("a/series/78", "Alex S02E02")].into_iter());
    assert_eq!(gone.len(), 2);
    let twice = playlist_of(&[("A", "EP01", "series/u/p/1.mkv"), ("B", "EP01", "series/u/p/2.mkv")]);
    assert!(data::moved(&twice, "a", [("a/series/77", "EP01")].into_iter()).is_empty());
}

#[test]
fn sorting() {
    let l = playlist_of(&[("G", "beta (2001)", "movie/u/p/30.mkv"), ("G", "Alpha", "movie/u/p/10.mkv"), ("G", "|| Gamma (1999)", "movie/u/p/20.mkv")]);
    let sorted = |down, key: &dyn Fn(usize) -> Option<u64>| {
        let mut rows = vec![0, 1, 2];
        order::sort(&mut rows, down, |n| key(*n));
        rows
    };
    let name = |n| Some(l.place_by_name(n) as u64);
    assert_eq!((sorted(false, &name), sorted(true, &name)), (vec![1, 0, 2], vec![2, 0, 1]));
    let added = |n| order::number(l.item(n).url);
    assert_eq!((sorted(false, &added), sorted(true, &added)), (vec![1, 2, 0], vec![0, 2, 1]));
    // Titles without a year come last both ways.
    let year = |n| order::year(l.item(n).title).map(u64::from);
    assert_eq!((sorted(false, &year), sorted(true, &year)), (vec![2, 0, 1], vec![0, 2, 1]));
    assert_eq!((order::year("Blade Runner 2049 (2017) 4K"), order::year("Film 2024"), order::year("1917"), order::year("Film (1080)")), (Some(2017), Some(2024), None, None));
    assert_eq!((order::number("http://h.test/live/u/p/77.ts?x=1"), order::number("http://h.test/a/list.m3u")), (Some(77), None));
}

#[test]
fn finding_covers() {
    use crate::finder::{About, Want::*, read_tmdb, read_tvmaze};
    let film = |t: &str| About::film(t).map(|a| (a.name, a.year));
    let is = |n: &str, y| Some((n.to_string(), y));
    assert_eq!(film("SE - Sagan om ringen (2001) 4K"), is("Sagan om ringen", Some(2001)));
    assert_eq!(film("|EN| Film 2024 HEVC"), is("Film", Some(2024)));
    assert_eq!((film("1917"), film("Blade Runner 2049 (2017)")), (is("1917", None), is("Blade Runner 2049", Some(2017))));
    assert_eq!((film("4K"), About::show("(no series name) Jakten")), (None, None));
    let alex = About::show("Alex (2017)").unwrap();
    let maze = br#"[{"score":1,"show":{"name":"Alexander","premiered":"2017-01-01","image":{"medium":"https://i.test/0.jpg"}}},
        {"score":0.9,"show":{"name":"Alex","premiered":"1999-01-01","image":{"medium":"https://i.test/1.jpg"}}},
        {"score":0.8,"show":{"name":"ALEX","premiered":"2017-09-01","summary":"<p>A <b>doctor</b> &amp; her town.</p>","image":{"medium":"https://i.test/2.jpg"}}},
        {"score":0.7,"show":{"name":"Alex","premiered":null,"image":null}}]"#;
    assert_eq!(read_tvmaze(maze, &alex, Cover).as_deref(), Some("https://i.test/2.jpg"));
    assert_eq!(read_tvmaze(maze, &alex, Plot).as_deref(), Some("A doctor & her town."));
    assert_eq!((read_tvmaze(b"[]", &alex, Cover), read_tvmaze(b"<html>", &alex, Plot)), (None, None));
    let tmdb = r#"{"results":[{"title":"Else","original_title":"Other","release_date":"2001-12-10","poster_path":"/a.jpg"},
        {"title":"The Ring","original_title":"Ringen","release_date":"2002-01-10","poster_path":"/b.jpg","overview":"A ring."}]}"#;
    assert_eq!(read_tmdb(tmdb.as_bytes(), &About::film("Ringen (2001)").unwrap(), Cover).as_deref(), Some("https://image.tmdb.org/t/p/w342/b.jpg"));
    assert_eq!(read_tmdb(tmdb.as_bytes(), &About::film("Ringen (1995)").unwrap(), Cover), None);
    assert_eq!(read_tmdb(tmdb.as_bytes(), &About::film("Ringen (2001)").unwrap(), Plot).as_deref(), Some("A ring."));
    // The two services give different answers, so neither stands in for the other.
    assert!(alex.id("") != alex.id("k"));
}

#[test]
fn marking_as_watched() {
    let t = |k: &str| (k.to_string(), format!("Film {k}"));
    let mut h = History::default();
    h.record(film("half", 3_600_000));
    h.record(Watched { live: true, ..film("channel", 0) });
    h.mark(&[t("half"), t("new"), t("channel")], 50);
    let get = |h: &History, k: &str| h.get(k).cloned();
    let (half, new) = (get(&h, "half").unwrap(), get(&h, "new").unwrap());
    assert!(half.seen() && new.seen() && half.resume().is_none() && !half.marked() && new.marked());
    assert!(!get(&h, "channel").unwrap().seen());
    // Marked twice is the same as once, and the real history stays first.
    h.mark(&[t("new")], 60);
    assert_eq!(h.entries.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), ["channel", "half", "new"]);
    // Watching a marked one makes it part of the history, and it stays watched.
    h.record(film("new", 600_000));
    let new = get(&h, "new").unwrap();
    assert!(new.done && !new.marked() && new.resume().is_some());
    h.unmark(&[t("new"), t("other")]);
    assert!(get(&h, "new").is_none() && h.entries.len() == 2);
    // Survives being saved.
    let again: History = serde_json::from_slice(&serde_json::to_vec(&h).unwrap()).unwrap();
    assert!(again.get("half").unwrap().seen());
}

#[test]
fn how_far_each_season_is_watched() {
    let list = playlist_of(&["Alex S01E01", "Alex S01E02", "Alex S01E02 4K", "Alex S02E01", "Alex S10E01", "Alex S00E01"].map(|t| ("Nordic", t, "series/u/p/1.mkv")));
    let show = &list.shows[0];
    let seen = |n: usize| ["Alex S01E01", "Alex S01E02 4K", "Alex S02E01"].contains(&list.item(n).title).then_some(list.item(n).title != "Alex S02E01");
    let all: Vec<_> = shows::progress_by_season(show, seen, |_| false).into_iter().map(|(s, p)| (s, p.done, p.all)).collect();
    // Copies of an episode count once, and one that was only begun is not done.
    assert_eq!(all, [(0, 0, 1), (1, 2, 2), (2, 0, 1), (10, 0, 1)]);
    assert_eq!([0, 7].map(shows::season_name), ["Specials", "Season 7"]);
}

#[test]
fn going_on_in_a_series() {
    let titles: Vec<(String, String)> = (1..=2).flat_map(|s| (1..=3).map(move |e| (format!("Show S0{s}E0{e}"), format!("series/u/p/{s}{e}.mkv")))).collect();
    let l = playlist_of(&titles.iter().map(|(t, u)| ("G", t.as_str(), u.as_str())).collect::<Vec<_>>());
    let on = |last, seen: &[usize]| shows::go_on(&l.shows[0], last, |n| seen.contains(&n));
    assert_eq!((on(None, &[]), on(Some(1), &[0]), on(Some(1), &[0, 1])), (Some(0), Some(1), Some(2)));
    // Passes over what is already watched, also into the next season. After the last one comes what
    // was left out before it, and when nothing is left it stays there.
    assert_eq!((on(Some(0), &[0, 1, 2]), on(Some(5), &[5]), on(None, &[0, 1])), (Some(3), Some(0), Some(2)));
    assert_eq!((on(Some(5), &[0, 1, 3, 5]), on(Some(5), &[0, 1, 2, 3, 4, 5])), (Some(2), Some(5)));
}

#[test]
fn series_with_new_episodes() {
    use crate::store::Known;
    // The last one is a second copy of episode 1.
    let list = |episodes: &[usize]| {
        let titles: Vec<_> = episodes.iter().map(|e| (format!("Show S01E0{e}"), format!("series/u/p/{e}.mkv"))).chain([("Show S01E01 4K".into(), "series/u/p/90.mkv".into())]).collect();
        playlist_of(&titles.iter().map(|(t, u)| ("G", t.as_str(), u.as_str())).collect::<Vec<_>>())
    };
    let ids = |l: &data::Playlist| l.shows[0].episodes.iter().map(|e| shows::id(e, l.item(e.item as usize).title)).collect::<Vec<_>>();
    let text = |l: &data::Playlist, k: &Known, seen: &[&str], begun: &[&str]| {
        let is = |n: usize, of: &[&str]| of.iter().any(|s| l.item(n).url.ends_with(&format!("/{s}.mkv")));
        let p = shows::progress(&l.shows[0], |n| if is(n, seen) { Some(true) } else { is(n, begun).then_some(false) }, |e| k.new.contains(&shows::id(e, l.item(e.item as usize).title)));
        (p.text().unwrap_or_default(), p.caught_up())
    };
    let (old, new) = (list(&[1, 2, 3]), list(&[1, 2, 3, 4, 5]));
    let mut k = Known { episodes: ids(&old).into_iter().collect(), ..Default::default() };
    assert!(!k.meet(ids(&old).into_iter()) && k.unseen.is_empty());
    assert_eq!((text(&old, &k, &[], &["1"]).0, text(&old, &k, &["2"], &[]).0), ("".into(), "1 of 3 watched".into()));
    // One copy of an episode is enough.
    assert_eq!((text(&old, &k, &["1", "2", "3"], &[]).0, text(&old, &k, &["90", "2", "3"], &[]).0), ("Watched".into(), "Watched".into()));

    // Two more arrive. The user may have seen all of the earlier ones, or not.
    assert!(k.meet(ids(&new).into_iter()) && k.unseen.len() == 2 && k.new.len() == 2);
    assert_eq!(text(&new, &k, &["1", "2", "3"], &[]), ("2 new episodes".into(), true));
    assert_eq!(text(&new, &k, &["1", "2", "3", "4"], &[]), ("1 new episode".into(), true));
    assert_eq!(text(&new, &k, &["1", "2", "3"], &["4", "5"]), ("3 of 5 watched".into(), false));
    assert_eq!(text(&new, &k, &["1"], &[]), ("2 new, 1 of 5 watched".into(), false));
    assert_eq!(text(&new, &k, &["1", "2", "3", "4", "5"], &[]).0, "Watched");
    // An episode that is gone for a while is not new when it comes back.
    k.unseen.clear();
    assert!(!k.meet(ids(&list(&[1])).into_iter()) && !k.meet(ids(&new).into_iter()) && k.unseen.is_empty() && k.new.len() == 2);

    // Watching an old episode again does not make it a new one.
    let mut h = History::default();
    h.record(film("e", 7_100_000));
    h.record(film("e", 600_000));
    assert!(h.get("e").unwrap().ever_seen() && !h.get("e").unwrap().seen());
    // Favourites saved by an earlier version still open.
    let picks: Picks = serde_json::from_str(r#"{"favourites":[],"order":["A"],"hidden":[]}"#).unwrap();
    assert!(picks.order.len() == 1 && picks.series.is_empty());
}

#[test]
fn descriptions() {
    use crate::info::{self, number, read_film, read_list, read_series};
    assert_eq!((number("a/movie/5"), number("a/series/77"), number("a/link/00ff00ff00ff00ff"), number("a/show/12")), (Some(5), Some(77), None, Some(12)));
    let film = read_film(br#"{"info":{"plot":" Two\r\n words &amp; more ","genre":"Drama","releasedate":"2023-02-01","duration":"01:58:00","director":"A B","cast":["C","D"]},"movie_data":{}}"#).unwrap();
    assert_eq!((film.plot.as_str(), film.year.as_str(), film.length, film.cast.as_str()), ("Two words & more", "2023", 7080, "C, D"));
    // A film that the provider knows nothing about is an answer. A page with an error is not.
    let unknown = read_film(br#"{"info":[],"movie_data":{}}"#).unwrap();
    assert!(unknown.plot.is_empty() && unknown.age.is_empty() && unknown.tmdb == 0);
    assert_eq!((read_film(b"<html>"), read_film(b"{}"), read_series(b"{}")), (None, None, None));
    // An empty list is an answer: the provider has nothing to tell. Then others are asked, and also if
    // the provider does not answer, but that is not kept.
    for told in [read_film(b"[]"), read_series(b"[]"), Some(unknown.clone())] {
        assert_eq!(told.as_ref(), Some(&unknown));
        let found = info::complete(told.clone(), 1, || Some("From elsewhere".into())).unwrap();
        assert!(found.plot == "From elsewhere" && found.to_keep());
        assert_eq!(info::complete(told, 1, || None), Some(unknown.clone()));
    }
    assert_eq!(info::complete(Some(film.clone()), 1, || unreachable!()), Some(film.clone()));
    let found = info::complete(None, 1, || Some("From elsewhere".into())).unwrap();
    assert!(found.plot == "From elsewhere" && !found.to_keep());
    assert_eq!((info::complete(None, 1, || None), info::complete(None, 1, || Some(String::new()))), (None, None));
    let series = |episodes: &str| read_series(format!(r#"{{"info":{{"plot":"All"}},"episodes":{episodes}}}"#).as_bytes()).unwrap();
    let one = r#"[{"id":"5","title":"Alex - S01E02 - The Key","info":{"plot":"A key.","duration_secs":2820}},{"id":6,"title":"Alex - S01E03","info":{"plot":"All"}},{"id":7,"info":[]}]"#;
    for s in [series(&format!(r#"{{"1":{one}}}"#)), series(&format!("[{one}]"))] {
        let e = |n| s.episodes.get(&n).map(|e: &info::Episode| (e.name.as_str(), e.plot.as_str(), e.length));
        assert_eq!((e(5), e(6), e(7), e(8)), (Some(("The Key", "A key.", 2820)), Some(("", "", 0)), Some(("", "", 0)), None));
    }
    let list = read_list(br#"[{"name":"Leif &amp; Billy","series_id":7},{"name":"LEIF OCH BILLY","series_id":"8"},{"name":null,"series_id":9}]"#).unwrap();
    assert_eq!((list.len(), list[0].0 == list[1].0, list[1].1), (2, true, 8));
    for (title, name) in [("Alex S01E02", ""), ("Alex - S01 E02 - The Key", "The Key"), ("Alex 1x02: Two. Three", "Two. Three"), ("EP03 - Jakten", "Jakten"), ("Alex Season 1 Episode 2 (Key)", "Key"), ("Päivä S01E02 – Yö", "Yö"), ("Film", "Film")] {
        assert_eq!(shows::episode_name(title), name, "{title}");
    }
}

fn saved_guides() {
    let soon = |minutes: i64| chrono::DateTime::from_timestamp(chrono::Utc::now().timestamp() + minutes * 60, 0).unwrap().format("%Y%m%d%H%M%S +0000").to_string();
    let xml = |title: &str| format!(r#"<tv><programme start="{}" stop="{}" channel="one"><title>{title}</title><desc>About {title}</desc></programme></tv>"#, soon(-5), soon(30));
    let now = chrono::Utc::now().timestamp();
    let title = |g: Result<guide::Guide, String>| { let g = g.ok()?; let p = g.on_now("one", now)?; Some((p.title.to_string(), guide::text_now(&g, p.text?)?)) };
    let is = |t: &str| Some((t.to_string(), format!("About {t}")));
    let mut a = m3u("");
    a.id = "guides".into();
    // The form of earlier versions is taken over, with its age.
    let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
    gz.write_all(xml("Old").as_bytes()).unwrap();
    std::fs::write(a.old_guide_file(0), gz.finish().unwrap()).unwrap();
    let then = std::time::SystemTime::now() - std::time::Duration::from_secs(50_000);
    std::fs::OpenOptions::new().write(true).open(a.old_guide_file(0)).unwrap().set_modified(then).unwrap();
    assert_eq!(title(net::read_guides(&a)), is("Old"));
    assert!(!a.old_guide_file(0).exists() && std::fs::metadata(a.guide_file(0)).unwrap().modified().unwrap().elapsed().unwrap().as_secs() >= 49_990);
    // A guide that breaks off, or is none, does not replace it.
    for (body, drops) in [(xml("Half").into_bytes(), 1), (b"<html>".to_vec(), 0)] {
        let (url, _) = server(body, drops, false);
        assert_eq!(title(net::fetch_guides(&a, &[url])), is("Old"));
    }
    let (url, _) = server(xml("New").into_bytes(), 0, false);
    assert_eq!(title(net::fetch_guides(&a, &[url])), is("New"));
    assert_eq!(title(net::read_guides(&a)), is("New"));
    // A damaged one is removed, so that it is fetched again.
    std::fs::write(a.guide_file(0), b"IPanaTG1 but not really").unwrap();
    assert!(net::read_guides(&a).is_err() && !a.guide_file(0).exists());
}

/// The series that a playlist becomes, by name, with the numbers of their episodes.
fn sorted(l: &data::Playlist) -> Vec<(String, Vec<usize>)> {
    l.shows.iter().map(|s| (s.name.clone(), s.episodes.iter().map(|e| e.item as usize).collect())).collect()
}

#[test]
fn one_series_in_several_spellings() {
    // As a real provider has them.
    let one = |names: &[&str], shown: &str| {
        for turned in [false, true] {
            let mut titles: Vec<String> = names.iter().enumerate().map(|(n, t)| format!("{t} S01E0{}", n + 1)).collect();
            if turned { titles.reverse() }
            let urls: Vec<String> = (0..titles.len()).map(|n| format!("series/u/p/{n}.mkv")).collect();
            let l = playlist_of(&titles.iter().zip(&urls).map(|(t, u)| ("Nordic", t.as_str(), u.as_str())).collect::<Vec<_>>());
            assert_eq!(l.shows.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), [shown], "{titles:?}");
            assert_eq!((l.shows[0].episodes.len(), l.groups[0].counts), (names.len(), [0, 0, 1, 1]));
        }
    };
    one(&["Sommaren med Slakten", "Sommaren med släkten"], "Sommaren med släkten");
    one(&["Wahlgrens Varld", "Wahlgrens värld"], "Wahlgrens värld");
    one(&["Gasmamman", "Gåsmamman", "Ga\u{30a}smamman"], "Gåsmamman");
    one(&["Den Stora Halsoresan", "Den stora hälsoresan"], "Den stora hälsoresan");
    one(&["Spokjakt", "Spökjakt"], "Spökjakt");
    one(&["Bonde Soker Fru", "Bonde söker fru"], "Bonde söker fru");
    one(&["Robinson Granslandet", "Robinson: Gränslandet"], "Robinson: Gränslandet");
    one(&["Pørni", "Pørni - Pörni", "Porni"], "Pørni");
    one(&["Seriemordene paa Østerbro", "Seriemordene på Østerbro"], "Seriemordene på Østerbro");
    one(&["El Nino", "El niño"], "El niño");
    one(&["Tuerkisch fuer Anfaenger", "Türkisch für Anfänger", "Turkisch fur Anfanger"], "Türkisch für Anfänger");
    // These may be different ones, and only the user can tell.
    let apart = ["Heder", "Heder - Honour", "Beforeigners", "Fremvandrerne - Beforeigners", "Udda Veckor", "Odd weeks", "NCIS", "NCIS - Sydney", "Vaara", "Vara", "Alex", "Alex (2017)", "Война", "Воина"];
    let titles: Vec<(String, String)> = apart.iter().enumerate().map(|(n, t)| (format!("{t} S01E01"), format!("series/u/p/{n}.mkv"))).collect();
    let l = playlist_of(&titles.iter().map(|(t, u)| ("Nordic", t.as_str(), u.as_str())).collect::<Vec<_>>());
    assert_eq!(l.shows.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), apart);
    // A favourite is found again under the keys that 1.4.1 and 1.5.0 gave it.
    let old = data::old_show_keys("a", "Nordic", "Leif & Gåsmamman");
    assert!(old[0] != old[1] || shows::plain("Leif & Gåsmamman") == shows::same_before("Leif & Gåsmamman"));
    assert_eq!(data::old_show_keys("a", "N", "Leif och Billy")[1], data::show_key("a", "N", "Leif Billy"));
    // The keys as those versions really made them: a hash of the category and the name.
    assert_eq!(data::old_show_keys("a", "N", "Gåsmamman"), [format!("a/show/{:016x}", data::hash("N\ngåsmamman")), format!("a/show/{:016x}", data::hash("N\ngåsmamman"))]);

    // A season without an episode goes to the end of that season, and nobody has to watch it.
    let l = playlist_of(&[("N", "Morden I Sandhamn S01", "series/u/p/1.mkv"), ("N", "Morden I Sandhamn S01E01", "series/u/p/2.mkv"), ("N", "Morden I Sandhamn S02E01", "series/u/p/3.mkv"), ("N", "Morden I Sandhamn S02", "series/u/p/4.mkv")]);
    assert_eq!(sorted(&l), [("Morden I Sandhamn".to_string(), vec![1, 0, 2, 3])]);
    let show = &l.shows[0];
    assert_eq!((show.after(1), show.after(0), show.after(2)), (Some(2), Some(2), None));
    assert_eq!(shows::progress(show, |n| [1, 2].contains(&n).then_some(true), |_| false).text().as_deref(), Some("Watched"));
    assert_eq!((shows::id(&show.episodes[1], "T"), shows::id(&show.episodes[0], "T")), ("T".to_string(), "1x1".to_string()));
}

#[test]
fn names_and_joins_by_the_user() {
    use crate::names::{Names, Own, apply};
    let titles = [
        ("N", "EP01 - 23 September 2009", "series/u/p/1.mkv"),
        ("N", "EP02 - Gripanden", "series/u/p/2.mkv"),
        ("N", "Heder S01E01", "series/u/p/3.mkv"),
        ("N", "Heder - Honour S01E02", "series/u/p/4.mkv"),
        ("N", "Zeta S01E01", "series/u/p/5.mkv"),
        ("E", "Heder S01E01", "series/u/p/6.mkv"),
    ];
    let key = |n: &str| data::show_key("a", "N", n);
    let none = Names::default();
    let helikopter = Own { show: key("(no series name) 23 September 2009"), base: "(no series name) 23 September 2009".into(), name: "Helikopterrånet".into(), episodes: ["a/series/1".into(), "a/series/2".into()].into(), ..Default::default() };
    let honour = Own { show: key("Heder - Honour"), base: "Heder - Honour".into(), join: key("Heder"), ..Default::default() };
    let mut own = vec![helikopter.clone(), honour.clone()];
    let mut l = playlist_of(&titles);
    assert!(!apply(&mut l, "a", &none, &mut own));
    let is = |n: &str, e: &[usize]| (n.to_string(), e.to_vec());
    assert_eq!(sorted(&l), [is("Helikopterrånet", &[0, 1]), is("Heder", &[2, 3]), is("Zeta", &[4]), is("Heder", &[5])]);
    assert_eq!((l.show_of(3), l.groups[0].counts, l.shows[1].also.clone()), (Some(1), [0, 0, 3, 3], vec!["Heder - Honour".to_string()]));
    // Found by the new name too.
    assert_eq!(data::filter(&l, data::Section::Series, |_, _| true, "helikopter"), [0, 1]);
    assert_eq!((l.place_of_name("Helikopterrånet"), l.place_of_name("Aaa"), l.place_of_name("Ö")), (5, 0, 6));
    // Sorted again by the titles alone, as when it is undone.
    l.collect();
    assert_eq!((sorted(&l).len(), l.groups[0].counts, l.show_of(3)), (5, [0, 0, 4, 4], Some(2)));

    // A refresh: the first episode is gone, and others came. The name, the key and the join stay.
    let mut l = playlist_of(&[titles[2], titles[1], ("N", "EP03 - Jakten", "series/u/p/9.mkv"), titles[3], ("N", "Heder - Honour S01E03", "series/u/p/10.mkv")]);
    assert!(apply(&mut l, "a", &none, &mut own));
    assert_eq!(sorted(&l), [is("Heder", &[0, 3, 4]), is("Helikopterrånet", &[1, 2])]);
    assert_eq!((l.shows[1].base.as_str(), own[0].episodes.len()), ("(no series name) 23 September 2009", 3));
    // Saved and read again.
    let again: Vec<Own> = serde_json::from_slice(&serde_json::to_vec(&own).unwrap()).unwrap();
    assert_eq!(again, own);

    // The other half of a pair is gone: it stands alone, and the join waits.
    let mut l = playlist_of(&[titles[3], titles[4]]);
    apply(&mut l, "a", &none, &mut own);
    assert_eq!(sorted(&l), [is("Heder - Honour", &[0]), is("Zeta", &[1])]);
    // A circle does no harm, and loses nothing.
    let mut circle = vec![honour.clone(), Own { show: key("Heder"), base: "Heder".into(), join: key("Heder - Honour"), ..Default::default() }];
    let mut l = playlist_of(&titles);
    apply(&mut l, "a", &none, &mut circle);
    assert_eq!(l.shows.iter().map(|s| s.episodes.len()).sum::<usize>(), 6);
    // A chain ends at its last one.
    let mut chain = vec![honour, Own { show: key("Heder"), base: "Heder".into(), join: key("Zeta"), ..Default::default() }];
    let mut l = playlist_of(&titles);
    apply(&mut l, "a", &none, &mut chain);
    assert_eq!(sorted(&l)[1], is("Zeta", &[2, 4, 3]));

    // The provider's name: a name of its own, or that of a series that is there. The user's comes first.
    let mut names = Names::default();
    names.names = [(1, "Zeta".to_string()), (2, "Zeta".to_string())].into();
    let mut l = playlist_of(&titles);
    apply(&mut l, "a", &names, &mut []);
    assert_eq!(sorted(&l)[2], is("Zeta", &[0, 4, 1]));
    names.names.values_mut().for_each(|n| *n = "Helikopterrånet".into());
    let mut l = playlist_of(&titles);
    apply(&mut l, "a", &names, &mut []);
    assert_eq!(sorted(&l)[0], is("Helikopterrånet", &[0, 1]));
    let mut l = playlist_of(&titles);
    apply(&mut l, "a", &names, &mut [Own { name: "Mine".into(), ..helikopter }]);
    assert_eq!(sorted(&l)[0], is("Mine", &[0, 1]));

    // The playlist itself may have the name in another place.
    let l = data::parse_playlist("#EXTM3U\n#EXTINF:-1 tvg-name=\"Helikopterrånet S01E01\" group-title=\"N\",EP01 - 23 September 2009\nhttp://h.test/series/u/p/1.mkv\n#EXTINF:-1 tvg-name=\"EP01 - x\" group-title=\"N\",EP01 - x\nhttp://h.test/series/u/p/2.mkv\n".into());
    assert_eq!(sorted(&l), [is("Helikopterrånet", &[0]), is("(no series name) x", &[1])]);
}

/// Part of the storage test, because only that one uses the data folder and its key.
fn names_from_the_provider() {
    use crate::names::{Names, search};
    use std::sync::atomic::AtomicBool;
    let asked = Arc::new(std::sync::Mutex::new(vec![]));
    let log = asked.clone();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut b = [0; 4096];
            let n = s.read(&mut b).unwrap();
            let action = String::from_utf8_lossy(&b[..n]).split("action=").nth(1).and_then(|r| r.split(' ').next()).unwrap_or("").to_string();
            let body = match action.as_str() {
                "get_series_categories" => r#"[{"category_id":"1","category_name":"Nordic"},{"category_id":2,"category_name":"English"}]"#,
                "get_series" => r#"[{"name":"Alex (2017)","series_id":1,"category_id":"1"},{"name":"Other","series_id":2,"category_id":"2"},{"name":"Lost","series_id":3,"category_id":1},{"name":"Helikopterrånet","series_id":"4","category_id":"1"},{"name":"Later","series_id":5,"category_id":"1"}]"#,
                "get_series_info&series_id=3" => r#"{"info":{},"episodes":{"1":[{"id":"70"}]}}"#,
                "get_series_info&series_id=4" => r#"{"info":{},"episodes":[[{"id":"1"},{"id":2}]]}"#,
                "get_series_info&series_id=5" => r#"{"info":{},"episodes":[]}"#,
                _ => "",
            };
            log.lock().unwrap().push(action);
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
        }
    });
    let mut account = xtream(&server);
    account.id = format!("names{}", std::process::id());
    let known = [("Nordic".to_string(), ["alex".to_string()].into())].into();
    let take = || asked.lock().unwrap().drain(..).filter(|a| a.contains("info")).collect::<Vec<_>>();
    // Only series that the playlist seems to lack, of the right category, and no more once it is found.
    let names = search(&account, Names::default(), vec![("Nordic".into(), vec![1, 2])], &known, &AtomicBool::new(false));
    assert_eq!(names.names, [(1, "Helikopterrånet".to_string()), (2, "Helikopterrånet".to_string())].into());
    assert_eq!(take(), ["get_series_info&series_id=3", "get_series_info&series_id=4"]);
    // It is kept, encrypted, and nothing is asked twice.
    assert!(!std::fs::read(account.names_file()).unwrap().windows(4).any(|w| w == b"Heli"));
    let kept = Names::load(&account);
    assert_eq!(kept.names, names.names);
    let names = search(&account, kept, vec![("Nordic".into(), vec![99])], &known, &AtomicBool::new(false));
    assert_eq!((take(), names.missing.len(), names.names.len()), (vec!["get_series_info&series_id=5".to_string()], 1, 2));
    // Playback stops it, and what it has not asked is not called missing.
    let names = search(&account, Names::default(), vec![("Nordic".into(), vec![99])], &known, &AtomicBool::new(true));
    assert!(take().is_empty() && names == Names::default());
    account.delete_files();
    assert!(!account.names_file().exists());
}

fn descriptions_from_the_provider() {
    use crate::info::{Ask, Info, Infos, What};
    let asked = Arc::new(std::sync::Mutex::new(vec![]));
    let log = asked.clone();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut b = [0; 4096];
            let n = s.read(&mut b).unwrap();
            let req = String::from_utf8_lossy(&b[..n]).into_owned();
            let action = req.split("action=").nth(1).and_then(|r| r.split(' ').next()).unwrap_or("").to_string();
            let body = match action.as_str() {
                "get_vod_info&vod_id=5" => r#"{"info":{"plot":"A film."}}"#,
                "get_series" => r#"[{"name":"Alex","series_id":1},{"name":"Alex","series_id":2}]"#,
                "get_series_info&series_id=1" => r#"{"info":{"plot":"Wrong"},"episodes":{"1":[{"id":"70"}]}}"#,
                "get_series_info&series_id=2" => r#"{"info":{"plot":"Right"},"episodes":{"1":[{"id":"77"}]}}"#,
                _ => "",
            };
            log.lock().unwrap().push(action);
            let code = if body.is_empty() { "500 Error" } else { "200 OK" };
            let _ = s.write_all(format!("HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
        }
    });
    let mut account = xtream(&server);
    account.id = format!("info{}", std::process::id());
    let ask = |key: &str, what| Ask { key: format!("{}/{key}", account.id), what, about: None, looks: 0 };
    let wait = |infos: &mut Infos, a: &Ask, rest: bool, playing: bool| {
        let mut last = None;
        for _ in 0..80 {
            infos.update();
            last = infos.saved(&account, &a.key, || Some(a.clone())).or(last);
            if rest {
                infos.rest_on(&account, a.clone(), playing, None);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        last.map(|i: Arc<Info>| i.plot.clone())
    };
    let (film, bad, show) = (ask("movie/5", What::Film(5)), ask("movie/6", What::Film(6)), ask("show/1", What::Series("ALEX".into(), 77)));
    let mut infos = Infos::new(|| ());
    // Passing by asks nobody.
    assert_eq!((wait(&mut infos, &film, false, false), asked.lock().unwrap().len()), (None, 0));
    assert_eq!(wait(&mut infos, &film, true, false).as_deref(), Some("A film."));
    // The long list of series is not fetched while a stream needs the connection.
    assert_eq!((wait(&mut infos, &show, true, true), asked.lock().unwrap().len()), (None, 1));
    infos.clear();
    assert_eq!(wait(&mut infos, &show, true, false).as_deref(), Some("Right"));
    // A failure is tried once, not again and again.
    let before = asked.lock().unwrap().len();
    assert_eq!((wait(&mut infos, &bad, true, false), asked.lock().unwrap().len()), (None, before + 1));
    // Next time everything comes from the disk.
    let mut later = Infos::new(|| ());
    assert_eq!(wait(&mut later, &film, true, false).as_deref(), Some("A film."));
    assert_eq!(wait(&mut later, &show, true, false).as_deref(), Some("Right"));
    assert_eq!(asked.lock().unwrap().len(), before + 1);
}

#[test]
fn settings_of_earlier_versions() {
    // From 1.4.2, with a field that is gone. What is new gets its usual value.
    let old = r#"{"accounts":[{"id":"a","name":"Home","kind":"m3u","link":"http://example.com/list.m3u"}],"active":"a","volume":70,"covers":true,"side":0.5,"live_buffer":20,"sort":"name"}"#;
    let s: crate::store::Settings = serde_json::from_str(old).unwrap();
    assert_eq!((s.accounts.len(), s.active.as_str(), s.volume, s.live_buffer, s.side), (1, "a", 70, 20.0, 0.5));
    assert_eq!((s.background, s.accent), (crate::themes::THEMES[0].1, crate::themes::THEMES[0].2));
    assert!(!s.compact && !s.film_list && !s.guide_view && s.descriptions && !s.find_covers);
    // And there and back.
    let again: crate::store::Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert!(again == s);
}

/// Made-up sound: a level for every bit of 1024 samples at 48,000 per second.
fn loudness(seed: u64, seconds: f64) -> Vec<f32> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut level = 0.2f32;
    (0..(seconds * 1000.0 / BIT) as usize)
        .map(|n| {
            if n % 9 == 0 {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                level = 0.02 + (x % 1000) as f32 / 1100.0;
            }
            level
        })
        .collect()
}
const BIT: f64 = 1024.0 / 48.0;

fn record(parts: &[&[f32]], loud: f32) -> intro::Recorder {
    let mut r = intro::Recorder::default();
    parts.iter().flat_map(|p| p.iter()).enumerate().for_each(|(n, v)| r.add((n as f64 * BIT) as i64, v * loud));
    r
}

#[test]
fn intros_by_their_sound() {
    let song = loudness(1, 40.0);
    let first = record(&[&loudness(2, 30.0), &song, &loudness(3, 200.0)], 1.0).levels();
    let second = record(&[&loudness(4, 95.0), &song, &loudness(5, 150.0)], 0.6).levels();
    let s = intro::shared(&first, &second).unwrap();
    let near = |steps: usize, seconds: f64| (steps as f64 * 0.05 - seconds).abs() < 0.6;
    assert!(near(s.a, 30.0) && near(s.b, 95.0) && near(s.length, 40.0), "{s:?}");
    // Nothing in common, or the same episode twice.
    let other = record(&[&loudness(6, 250.0)], 1.0).levels();
    assert_eq!(intro::shared(&first, &other), None);
    let mut series = intro::Series::default();
    series.add("1", first.clone());
    assert!(!series.learn());
    series.add("1 in 4K", first.clone());
    assert!(!series.learn());
    series.add("2", other);
    assert!(!series.learn());
    series.add("3", second);
    assert!(series.learn());
    assert!(series.heard.is_empty() && series.intros.len() == 1);
    // It is kept as text, and comes back the same.
    let again: intro::Series = serde_json::from_str(&serde_json::to_string(&series).unwrap()).unwrap();
    assert!(again == series);
    // While the next one plays.
    let sample = again.intros[0].sample();
    let third = record(&[&loudness(7, 60.0), &song, &loudness(8, 60.0)], 0.8);
    let end = |at: i64| sample.left(&third, at).map(|left| at + left);
    assert!(end(75_000).is_some_and(|e| (e - 100_000).abs() < 600), "{:?}", end(75_000));
    assert!(end(95_000).is_some_and(|e| (e - 100_000).abs() < 600));
    assert_eq!((end(5_000), end(40_000), end(62_000), end(130_000)), (None, None, None, None));
    // A jump over a part of it leaves a gap, which is no sound.
    let mut gap = intro::Recorder::default();
    gap.add(1_000, 0.5);
    gap.add(700_000, 0.5);
    assert_eq!((gap.heard(), sample.left(&gap, 700_000), sample.left(&gap, i64::MAX)), (0, None, None));
    gap.add(i64::MAX, 0.5);
    gap.add(-5, 0.5);
    assert_eq!(intro::Recorder::again(&gap.levels()).levels(), gap.levels());
}

/// A library with a made-up playlist, without anything saved before.
fn library(text: &str) -> crate::library::Library {
    let mut lib = crate::library::Library { account: Account { id: "a".into(), ..Default::default() }, part: Section::All, ..Default::default() };
    lib.take(Some(data::parse_playlist(text.into())));
    lib.update_rows();
    lib
}

fn series(episodes: &[(u32, &str)]) -> String {
    let one = |(id, title): &(u32, &str)| format!("#EXTINF:-1 group-title=\"Shows\",{title}\nhttp://h.test/series/u/p/{id}.mkv\n");
    format!("#EXTM3U\n#EXTINF:-1 group-title=\"Films\",A Film (2020)\nhttp://h.test/movie/u/p/7.mkv\n{}", episodes.iter().map(one).collect::<String>())
}

fn a_library_goes_on_after_a_refresh() {
    use crate::library::{Row, View};
    let mut lib = library(&series(&[(1, "Alex S01E01"), (2, "Alex S01E02"), (3, "Alex S02E01")]));
    lib.settings.section = Section::Series;
    lib.update_rows();
    assert_eq!(lib.rows, [Row::Show(0)]);
    // Nothing watched: it begins with the first. Then with the one that was left, or the next.
    assert_eq!(lib.next_up(0).0, lib.find("a/series/1"));
    let watched = |key: &str, title: &str, position, last| crate::store::Watched { key: key.into(), title: title.into(), position, length: 1_000_000, last, ..Default::default() };
    lib.history.record(watched("a/series/1", "Alex S01E01", 400_000, 10));
    assert_eq!(lib.next_up(0).0, lib.find("a/series/1"));
    lib.history.record(watched("a/series/1", "Alex S01E01", 990_000, 20));
    assert_eq!(lib.next_up(0).0, lib.find("a/series/2"));
    let key = lib.key_of(Row::Show(0));
    lib.own_picks().toggle(&key, "Alex");
    lib.own_picks().toggle("a/movie/7", "A Film (2020)");

    // A category that the provider removes is not left open with nothing in it.
    let group = lib.playlist.groups.iter().find(|g| g.count(Section::Series) > 0).unwrap().name.clone();
    lib.view = View::Group(group.clone());
    lib.take(None);
    assert_eq!(lib.view, View::Group(group));
    lib.view = View::Group("Gone".into());
    lib.take(None);
    assert_eq!(lib.view, View::All);

    // The provider numbers everything anew, and adds an episode. The series is open meanwhile.
    lib.view = View::Show(0);
    let newer = series(&[(91, "Alex S01E01"), (92, "Alex S01E02"), (93, "Alex S02E01"), (94, "Alex S02E02")]).replace("/7.mkv", "/97.mkv");
    lib.take(Some(data::parse_playlist(newer)));
    lib.update_rows();
    assert_eq!(lib.view, View::Show(0));
    assert_eq!(lib.rows.iter().filter(|r| matches!(r, Row::Season(_))).count(), 2);
    assert!(lib.history.get("a/series/91").is_some_and(|e| e.seen()));
    assert_eq!(lib.next_up(0).0, lib.find("a/series/92"));
    assert_eq!(lib.favourites.len(), 2);
    assert!(lib.is_favourite(Row::Item(lib.find("a/movie/97").unwrap())));
    // Only the new one is new.
    assert_eq!((lib.news.as_slice(), lib.new_items()), ([0].as_slice(), vec![lib.find("a/series/94").unwrap()]));
    assert_eq!(lib.progress(0, &lib.opened_keys()), crate::shows::Progress { all: 4, done: 1, new: 1 });

    // A playlist without the series, as after a mistake of the provider, takes nothing away.
    lib.take(Some(data::parse_playlist(series(&[]))));
    assert_eq!(lib.view, View::All);
    assert!(lib.history.get("a/series/91").is_some() && lib.own_picks().favourites.len() == 2 && !lib.not_saved);
    // What was saved is all there when the app opens again.
    let mut again = crate::library::Library::open();
    again.account.id = "a".into();
    assert!(again.history.get("a/series/91").is_some() && again.own_picks().favourites.len() == 2);
}

fn a_library_names_and_joins_series() {
    use crate::library::{Row, Undo};
    let mut lib = library(&series(&[(1, "Alex S01E01"), (2, "Alex UK S02E01"), (3, "Berta S01E01")]));
    assert_eq!(lib.playlist.shows.len(), 3);
    let show = |lib: &crate::library::Library, name: &str| lib.playlist.shows.iter().position(|s| s.name == name);
    let [alex, other] = ["Alex", "Alex UK"].map(|n| lib.key_of(Row::Show(show(&lib, n).unwrap())));
    assert_eq!(lib.partners(show(&lib, "Alex").unwrap(), "").first().copied(), show(&lib, "Alex UK"));
    assert_eq!(lib.join_series(&other, &alex).as_deref(), Some("Alex"));
    lib.take(None);
    assert_eq!(lib.playlist.shows[show(&lib, "Alex").unwrap()].episodes.len(), 2);
    assert!(lib.name_series(&alex, "  Alexandra ") && !lib.name_series("nothing", "x"));
    lib.take(None);
    assert!(show(&lib, "Alexandra").is_some());
    assert!(lib.undo_naming(&alex, Undo::Name) && lib.undo_naming(&other, Undo::Join));
    lib.take(None);
    assert!(show(&lib, "Alex").is_some() && show(&lib, "Alex UK").is_some());
}

fn a_tv_names_and_joins_series() {
    use crate::library::Row;
    use crate::tv::{Place, Then, Tv};
    let mut tv = Tv::default();
    tv.lib = library(&series(&[(1, "Alex S01E01"), (2, "Alex UK S02E01"), (3, "Berta S01E01")]));
    tv.go(Place::Series);
    let row = |tv: &Tv, name: &str| tv.lib.rows.iter().position(|r| matches!(r, Row::Show(_)) && tv.lib.title_of(*r) == name).unwrap_or_else(|| panic!("no {name}"));
    let pick = |tv: &mut Tv, name: &str, row: usize| {
        let n = tv.menu().iter().position(|o| o.name.starts_with(name)).unwrap_or_else(|| panic!("no {name} in {:?}", tv.menu().iter().map(|o| &o.name).collect::<Vec<_>>()));
        tv.choose(n, row)
    };
    let names = |tv: &Tv| tv.lib.rows.iter().map(|r| tv.lib.title_of(*r).to_string()).collect::<Vec<_>>();
    // The likely one is offered first, right after the search.
    let uk = row(&tv, "Alex UK");
    tv.menu_of_row(uk);
    assert_eq!(pick(&mut tv, "Name and join", uk), Then::Menu);
    assert_eq!(tv.menu().len(), 2);
    assert_eq!(pick(&mut tv, "Join with", uk), Then::Menu);
    assert!(tv.menu()[1].name.starts_with("Alex  ·  ") && tv.menu().len() == 3, "{:?}", tv.menu());
    // Another one is found by typing.
    assert_eq!(pick(&mut tv, "Search by name", uk), Then::Ask);
    assert!(tv.answer("nobody", uk).is_err());
    assert_eq!(tv.answer("alex", uk), Ok(Then::Menu));
    let Then::Lists(at) = pick(&mut tv, "Alex", uk) else { panic!() };
    assert_eq!((names(&tv), tv.lib.title_of(tv.lib.rows[at])), (vec!["Alex".to_string(), "Berta".into()], "Alex"));
    assert!(tv.status()[1].contains("Joined as Alex"));
    // A name, with the one from before to begin with.
    tv.menu_of_row(at);
    pick(&mut tv, "Name and join", at);
    assert_eq!(pick(&mut tv, "Name this", at), Then::Ask);
    assert_eq!(tv.question().typed, "Alex");
    assert!(tv.answer("  ", at).is_err());
    let Ok(Then::Lists(at)) = tv.answer("Alexandra", at) else { panic!() };
    assert_eq!(tv.lib.title_of(tv.lib.rows[at]), "Alexandra");
    // Also from inside, which stays open.
    tv.press(at);
    let first = tv.lib.rows.iter().position(|r| matches!(r, Row::Item(_))).unwrap();
    tv.menu_of_row(first);
    pick(&mut tv, "Name and join", first);
    pick(&mut tv, "Back to the name “Alex”", first);
    assert!(matches!(tv.lib.view, crate::library::View::Show(_)));
    tv.leave_show();
    let at = row(&tv, "Alex");
    tv.menu_of_row(at);
    pick(&mut tv, "Name and join", at);
    pick(&mut tv, "Separate “Alex UK”", at);
    assert_eq!(names(&tv), ["Alex", "Alex UK", "Berta"]);
}

#[test]
fn every_colour_can_be_read() {
    const STEPS: [u8; 8] = [0, 51, 102, 119, 128, 153, 204, 255];
    let any = STEPS.iter().flat_map(|r| STEPS.iter().flat_map(move |g| STEPS.iter().map(move |b| [*r, *g, *b])));
    // Whoever changes nothing sees what was there before.
    let usual = themes::Colours::new(themes::THEMES[0].1, themes::THEMES[0].2, 0);
    assert_eq!((usual.line, usual.text, usual.muted), ([0x3A, 0x3B, 0x3F], [0xF3, 0xF3, 0xF4], [0x95, 0x96, 0x98]));
    let own = themes::THEMES.iter().map(|t| (t.1, t.2));
    for (background, accent) in any.flat_map(|b| themes::ACCENTS.into_iter().chain([b, [0; 3], [255, 0, 0], [0, 0, 255]]).map(move |a| (b, a))).chain(own) {
        for more in 1..3 {
            let look = themes::Colours::new(background, accent, more);
            let (grey, edge) = [(7.0, 1.8), (10.0, 3.0)][more as usize - 1];
            // Halfway between black and white nothing stands out more than black or white does.
            let most = |s: [u8; 3]| themes::contrast([0; 3], s).max(themes::contrast([255; 3], s)) - 0.1;
            for s in [look.bg, look.panel, look.raised] {
                assert!(themes::contrast(look.muted, s) >= if most(s) < grey { 4.5 } else { 4.5f32.max(grey.min(most(look.raised))) }, "{background:?} {more}");
                assert!(themes::contrast(look.line, s) >= edge && themes::contrast(look.alert, s) >= 4.5 && themes::contrast(look.accent_line, s) >= 4.5);
            }
            let plain = themes::Colours::new(background, accent, 0);
            assert!(themes::contrast(look.muted, look.bg) >= themes::contrast(plain.muted, plain.bg));
        }
        let look = themes::Colours::new(background, accent, 0);
        for surface in [look.bg, look.panel, look.raised] {
            for color in [look.text, look.muted, look.accent_line, look.alert] {
                let c = themes::contrast(color, surface);
                assert!(c >= 4.5, "{color:?} on {surface:?} has {c}, with {background:?} and {accent:?}");
            }
        }
        assert!(themes::contrast(look.ink, look.accent) >= 4.5, "{accent:?}");
        assert!(themes::contrast(look.on_picture(), [0x11, 0x11, 0x13]) >= 4.5, "{accent:?}");
    }
}

#[test]
fn a_playlist_that_is_entered_again() {
    let m3u = |link: &str| Account { link: link.into(), ..Account::new(Kind::M3u) };
    let xtream = |link: &str, user: &str, password: &str| Account { link: link.into(), user: user.into(), password: password.into(), ..Account::new(Kind::Xtream) };
    let a = m3u("http://h.test/get.php?username=me&password=one&type=m3u_plus");
    // Another password, another port, or the login instead of the link.
    assert!(a.same_as(&m3u("http://H.test/get.php?username=me&password=two&type=m3u")));
    assert!(a.same_as(&xtream("http://h.test", "me", "three")));
    assert!(!a.same_as(&xtream("http://h.test", "you", "one")) && !a.same_as(&xtream("http://g.test", "me", "one")));
    assert!(m3u("http://h.test/a.m3u").same_as(&m3u("http://h.test/a.m3u")) && !m3u("http://h.test/a.m3u").same_as(&m3u("http://h.test/b.m3u")));
}

fn a_tv_walks_through_the_lists() {
    use crate::tv::{Place, Then, Tv};
    // Whatever other tests have saved is not wanted here.
    for f in ["history", "picks", "settings"] {
        for copy in ["dat", "last", "opened", "new"] {
            let _ = std::fs::remove_file(store::file(&format!("{f}.{copy}")));
        }
    }
    let channels = |n: std::ops::Range<u32>| n.map(|n| format!("#EXTINF:-1 group-title=\"News {}\",Channel {n}\nhttp://h.test/live/u/p/{n}.ts\n", n % 2)).collect::<String>();
    let list = |more: &str| data::parse_playlist(series(&[(1, "Alex S01E01"), (2, "Alex S01E02"), (3, "Alex S02E01 The End")]) + &channels(10..14) + more);
    let account = Account { link: "http://h.test".into(), user: "u".into(), password: "p".into(), ..Account::new(Kind::Xtream) };
    let mut tv = Tv::default();
    assert!(tv.open().is_none());
    tv.use_account(account.clone(), list(""));
    let sides = |tv: &Tv| tv.side().into_iter().map(|s| format!("{} {}", s.name, s.note)).collect::<Vec<_>>();
    assert_eq!((tv.place(), tv.covers(), sides(&tv)), (Place::Live, false, vec!["All channels 4".into(), "News 0 2".into(), "News 1 2".into()]));
    assert_eq!(tv.choose_side(2), 0);
    assert_eq!((tv.line(0).unwrap().title, tv.lib.rows.len(), tv.side_at(0)), ("Channel 11".into(), 2, 2));
    // Channels one after the other, within the list.
    let one = tv.play(0, false).unwrap();
    let two = tv.step(&one.key, true).unwrap();
    assert_eq!((one.live, two.title.as_str(), tv.step(&two.key, true).is_none(), tv.step(&two.key, false)), (true, "Channel 13", true, Some(one)));

    // A series: all seasons in one list, and where to go on.
    tv.go(Place::Series);
    assert!(tv.covers());
    assert_eq!(tv.press(0), Some(Then::Opened(1)));
    assert_eq!((tv.show_name(), tv.headings(), sides(&tv)), (Some("Alex"), vec![0, 3], vec!["Season 1 2".into(), "Season 2 1".into()]));
    assert_eq!((tv.choose_side(1), tv.side_at(4), tv.side_at(2)), (4, 1, 0));
    assert_eq!((tv.line(4).unwrap().title, tv.line(1).unwrap().title), ("The End".into(), "Episode 1".into()));
    assert_eq!(tv.press(2), Some(Then::Play(2, false)));
    let p = tv.play(2, false).unwrap();
    tv.record(&p.key, &p.title, p.live, 600_000, 1_000_000);
    assert_eq!(tv.played(&p.key, 0), 2);
    assert_eq!(tv.line(2).unwrap().part, Some(0.595));
    // Further back in the list once more, and then on where it was left.
    assert_eq!(tv.leave_show(), Some(0));
    assert_eq!(tv.press(0), Some(Then::Opened(2)));
    assert_eq!((tv.play(2, false).unwrap().start, tv.play(2, true).unwrap().start), (595_000, 0));

    // The menu.
    let names = |tv: &mut Tv, row| tv.menu_of_row(row).iter().map(|o| o.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&mut tv, 2), ["☆  Favourite series", "Continue from 9:55", "Play from the beginning", "Add to Watch next", "Add to my categories", "Mark as watched", "Whole series and seasons", "Name and join", "Remove from history"]);
    let playing: Vec<_> = tv.menu_while_playing(2).iter().map(|o| o.name.clone()).collect();
    assert_eq!((playing, tv.choose(0, 2)), (vec!["Play from the beginning".into(), "☆  Favourite series".to_string(), "Add to my categories".into()], Then::Play(2, true)));
    names(&mut tv, 2);
    let before = tv.menu().iter().position(|o| o.name == "Whole series and seasons").unwrap();
    assert_eq!(tv.choose(before, 2), Then::Menu);
    assert!(tv.menu()[0].name.starts_with("This and all before"));
    assert_eq!(tv.choose(0, 2), Then::Lists(2));
    assert_eq!(sides(&tv), ["Season 1 Watched", "Season 2 1"]);
    assert_eq!(names(&mut tv, 0), [""; 0]);

    // A newer playlist while the menu is open: what it offered no longer counts, and the episode stays chosen.
    tv.menu_of_row(4);
    let key = tv.key_at(4);
    let row = tv.take(list("#EXTINF:-1 group-title=\"Shows\",Alex S01E03\nhttp://h.test/series/u/p/4.mkv\n"), &key);
    assert_eq!((row, tv.choose(0, row), tv.meant(4, &key), tv.meant(4, "gone")), (5, Then::Lists(5), 5, usize::MAX));
    assert!(tv.side()[0].news && tv.line(3).unwrap().new);
    tv.saw(0..6);
    assert!(!tv.side()[0].news);
    // What was begun is the first category of each part. News are marked there.
    tv.leave_show();
    assert_eq!(sides(&tv)[..2], ["Continue ", "All series 1"]);
    assert!(!tv.side()[0].news && !tv.covers() == tv.lib.settings.film_list);
    assert_eq!((tv.choose_side(0), tv.side_at(0), tv.place(), tv.covers(), tv.lib.rows.len()), (0, 0, Place::Series, true, 1));
    assert_eq!((tv.press(0).is_some(), tv.place(), tv.leave_show(), tv.side_at(0)), (true, Place::Series, Some(0), 0));
    favourites_of_a_part(&mut tv);

    // Categories can be moved, hidden and shown again.
    tv.go(Place::Live);
    tv.menu_of_side(2);
    assert_eq!(tv.menu()[0].name, "Move to the top");
    tv.choose(0, 0);
    assert_eq!(sides(&tv)[1], "News 1 2");
    let hide = |tv: &mut Tv, n, name: &str| {
        let at = tv.menu_of_side(n).iter().position(|o| o.name.starts_with(name)).unwrap();
        tv.choose(at, 0)
    };
    hide(&mut tv, 1, "Hide");
    assert_eq!(sides(&tv), ["All channels 2", "News 0 2"]);
    assert_eq!(hide(&mut tv, 0, "Show a hidden"), Then::Menu);
    tv.choose(0, 0);
    assert_eq!(sides(&tv).len(), 3);

    // Closed and opened again, and the same login entered with another password: all is still there.
    let mut tv = Tv::default();
    let old = tv.open().unwrap();
    let again = tv.known_as(Account { password: "new".into(), ..Account { id: "other".into(), ..account.clone() } });
    assert_eq!((old.id == account.id, again.id == account.id), (true, true));
    tv.use_account(again, list(""));
    assert_eq!((tv.lib.settings.accounts.len(), tv.lib.settings.accounts[0].password.as_str(), tv.next_account().is_none()), (1, "new", true));
    tv.go(Place::Series);
    tv.choose_side(1);
    assert_eq!(tv.lib.history.entries.iter().filter(|e| e.seen()).count(), 2);
    assert_eq!(tv.lib.rows.len(), 1);
    assert!(tv.may_load("http://pics.test/a.png") && !tv.may_load("file:///a.png"));
}

fn a_tv_searches_guides_and_goes_on() {
    use crate::library::View;
    use crate::tv::{Place, Then, Tv};
    for f in ["history", "picks", "settings"] {
        for copy in ["dat", "last", "opened", "new"] {
            let _ = std::fs::remove_file(store::file(&format!("{f}.{copy}")));
        }
    }
    let channels: String = (10..14).map(|n| format!("#EXTINF:-1 tvg-id=\"c{n}\" group-title=\"News {}\",Channel {n}\nhttp://h.test/live/u/p/{n}.ts\n", n % 2)).collect();
    let text = series(&[(1, "Alex S01E01"), (2, "Alex S01E02"), (3, "Alex S02E01 The End"), (4, "Alex S02E01 The End 4K")]) + &channels;
    // Without a login in the link nobody is asked about anything.
    let account = Account { link: "http://h.test/a.m3u".into(), ..Account::new(Kind::M3u) };
    let mut tv = Tv::default();
    assert!(tv.open().is_none());
    tv.use_account(account.clone(), data::parse_playlist(text.clone()));
    let titles = |tv: &mut Tv| (0..tv.lib.rows.len()).map(|r| tv.line(r).unwrap().title).collect::<Vec<_>>();

    // Search: nothing for nothing, then in everything, and in a part of it.
    tv.go(Place::Search);
    assert_eq!((tv.place(), tv.lib.rows.len(), tv.side().len()), (Place::Search, 0, 5));
    tv.search("a");
    // Everything says what each title is, also without a TV guide.
    let all = titles(&mut tv);
    assert_eq!((all.len(), tv.headings().into_iter().map(|r| all[r].as_str()).collect::<Vec<_>>()), (9, vec!["Channels", "Movies", "Series"]));
    tv.choose_side(3);
    assert_eq!((titles(&mut tv), tv.side_at(0)), (vec!["A Film (2020)".to_string()], 3));
    tv.choose_side(0);
    tv.search("alex the end");
    // The whole series opens, not only the episodes with these words, and back again.
    assert_eq!(tv.press(0), Some(Then::Opened(1)));
    assert_eq!((tv.lib.rows.len(), tv.place()), (6, Place::Search));
    assert_eq!((tv.leave_show(), titles(&mut tv)), (Some(0), vec!["Alex".to_string()]));
    assert!(tv.menu_of_side(1).iter().all(|o| o.name == "Sort the list"));
    // It is not where the app opens the next time.
    tv.lib.settings.save();
    let mut next = Tv::default();
    next.open();
    assert_eq!(next.lib.settings.section, Section::Live);

    // The TV guide, with the category that was open in the list.
    let t = crate::now() / 60 * 60;
    let time = |s: i64| chrono::DateTime::from_timestamp(s, 0).unwrap().format("%Y%m%d%H%M%S +0000").to_string();
    let show = |c: u32, from: i64, to: i64, name: &str| format!("<programme start=\"{}\" stop=\"{}\" channel=\"c{c}\"><title>{name}</title><desc>About {name}</desc></programme>", time(t + from), time(t + to));
    let xml = format!("<tv>{}{}{}</tv>", show(11, -1800, 1800, "One"), show(11, 1800, 3600, "Two"), show(12, -60, 60, "Other"));
    let file = store::file("guide-tv-test.dat");
    tv.take_guide(guide::build(std::io::Cursor::new(xml), &file, |_| 0).unwrap());
    tv.go(Place::Live);
    tv.choose_side(2);
    assert_eq!((tv.place(), tv.guides(), titles(&mut tv)), (Place::Live, true, vec!["Channel 11".to_string(), "Channel 13".into()]));
    let line = tv.line(0).unwrap();
    assert_eq!((line.text.as_deref(), line.part.is_some(), line.end.starts_with("until ")), (Some("One"), true, true));
    assert_eq!(tv.programmes(0, t, t + 7200), [("One".to_string(), t - 1800, t + 1800), ("Two".into(), t + 1800, t + 3600)]);
    assert_eq!((tv.programmes(1, t, t + 7200).len(), tv.programmes(99, t, t + 7200).len()), (0, 0));
    let about = |tv: &mut Tv, start: i64| {
        for _ in 0..200 {
            let a = tv.programme(0, start);
            if !a.waiting {
                return a;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("no answer")
    };
    let a = about(&mut tv, t + 1800);
    assert_eq!((a.title.as_str(), a.text.as_str(), a.part), ("Two", "About Two", None));
    let a = tv.about(0, false);
    assert!(a.title == "One" && a.facts.contains("Channel 11") && a.facts.contains("Two") && a.part.is_some(), "{a:?}");
    // The favourite channels are a category there, and the channels watched last if the user wants that.
    let all = tv.side().len();
    let (row, key) = (tv.lib.rows[0], tv.key_at(0));
    tv.lib.toggle_favourite(&key, "Channel 11");
    tv.lib.arrange();
    assert_eq!((tv.side().len(), tv.side()[0].name.as_str(), tv.side_at(0)), (all + 1, "Favourites", tv.side_at(0)));
    tv.choose_side(0);
    assert_eq!((tv.place(), tv.guides(), tv.side_at(0), titles(&mut tv)), (Place::Live, true, 0, vec!["Channel 11".to_string()]));
    let p = tv.play(0, false).unwrap();
    tv.record(&p.key, &p.title, true, 0, 0);
    assert!(!tv.lib.sortable());
    let recent = tv.settings().iter().position(|s| s.name.starts_with("Show recent channels")).unwrap();
    assert_eq!(tv.settings()[recent].value.as_deref(), Some("Off"));
    tv.change(recent);
    tv.go(Place::Live);
    assert_eq!((tv.side()[1].name.as_str(), tv.side()[2].name.as_str(), tv.side_at(0)), ("Recent channels", "All channels", 0));
    tv.choose_side(1);
    assert_eq!((tv.guides(), tv.side_at(0), titles(&mut tv)), (true, 1, vec!["Channel 11".to_string()]));
    // One that is still to come is not played but asked about.
    assert_eq!((tv.press_programme(0, t - 1800), tv.press_programme(0, t + 1800), tv.menu()[0].name.as_str()), (Then::Play(0, false), Then::Menu, "Remind me when it starts"));
    tv.change(recent);
    tv.lib.toggle_favourite(&key, "Channel 11");
    tv.lib.arrange();
    tv.go(Place::Live);
    assert!(tv.lib.rows.contains(&row) && tv.side().len() == all);
    tv.go(Place::Series);
    assert_eq!(tv.lib.view, View::All);

    // Programmes are found with everything else, or alone, but not among channels and films.
    tv.go(Place::Search);
    tv.choose_side(0);
    tv.search("o");
    assert_eq!(tv.lib.aired.len(), 0);
    tv.search("tw");
    assert_eq!((titles(&mut tv), tv.headings()), (vec!["Coming up".to_string(), "Channel 11".into()], vec![0]));
    let line = tv.line(1).unwrap();
    assert_eq!((line.text.as_deref(), line.sub.as_str(), line.part, line.end.contains(':')), (Some("Two"), "", None, true));
    let a = tv.about(1, true);
    assert_eq!((a.title.as_str(), a.facts.contains("Channel 11")), ("Two", true));
    // It does not play yet: OK asks what is meant.
    assert_eq!((tv.press(0), tv.press(1)), (None, Some(Then::Menu)));
    assert_eq!(tv.menu().iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["Remind me when it starts", "Record", "Watch the channel"]);
    assert_eq!(tv.menu_of_row(1)[0].name, "Remind me when it starts");
    for (n, found) in [(1, 0), (2, 2), (3, 0), (4, 0)] {
        tv.choose_side(n);
        assert_eq!((tv.lib.rows.len(), tv.side_at(0)), (found, n));
    }
    // A channel that was found twice: the arrows go on from the row that plays.
    tv.choose_side(0);
    let (xml, file) = (format!("<tv>{}{}{}</tv>", show(11, -60, 60, "nel"), show(12, -60, 60, "nel"), show(13, -60, 60, "nel")), store::file("guide-tv-test-2.dat"));
    let old = std::mem::replace(&mut tv.guide, guide::build(std::io::Cursor::new(xml), &file, |_| 0).unwrap());
    tv.search("nel");
    assert_eq!(tv.lib.rows.len(), 9);
    assert_eq!(tv.press(6), Some(Then::Play(6, false)));
    let p = tv.play(6, false).unwrap();
    let next = tv.step(&p.key, true).unwrap();
    assert_eq!((next.row, tv.step(&next.key, true).unwrap().row, tv.step(&tv.key_at(8), false).unwrap().row, tv.played(&next.key, 7)), (7, 8, 7, 7));
    tv.guide = old;
    tv.channels = Default::default();
    tv.go(Place::Series);

    // Channels: back to the one before.
    tv.go(Place::Live);
    assert!(tv.last_channel().is_none());
    let (a, b) = (tv.play(0, false).unwrap(), tv.play(1, false).unwrap());
    assert_eq!((tv.last_channel().unwrap().key, tv.last_channel().unwrap().key), (a.key.clone(), b.key));
    assert_eq!((a.next.as_str(), a.earlier, a.listen), ("", false, false));

    // Episodes, whatever the list shows. A copy of an episode is not the next one.
    let first = tv.lib.find(&data::key(&account.id, "http://h.test/series/u/p/1.mkv")).unwrap();
    let key = tv.lib.key_of(crate::library::Row::Item(first));
    let two = tv.beside(&key, true).unwrap();
    assert_eq!((two.title.as_str(), two.next.as_str(), two.earlier, two.listen, two.row), ("Alex S01E02", "Alex S02E01 The End", true, true, tv.lib.rows.len()));
    let end = tv.beside(&two.key, true).unwrap();
    assert_eq!((end.next.as_str(), tv.beside(&end.key, true).is_none()), ("", true));
    assert_eq!(tv.beside(&end.key, false).unwrap().key, two.key);
    assert!(tv.beside(&key, false).is_none());

    // An intro that two episodes share is offered in the third.
    let song = loudness(1, 40.0);
    let hear = |tv: &mut Tv, r: &[&[f32]], until: f64| {
        let all = r.iter().flat_map(|p| p.iter()).enumerate().map(|(n, v)| (n as f64 * BIT, *v)).take_while(|l| l.0 < until);
        let all: Vec<(i64, f32)> = all.map(|(t, v)| (t as i64, v)).collect();
        tv.heard(all.last().unwrap().0, false, all, &[])
    };
    tv.go(Place::Series);
    tv.press(0);
    let p = tv.play(1, true).unwrap();
    assert_eq!(hear(&mut tv, &[&loudness(2, 30.0), &song, &loudness(3, 200.0)], 1e9), None);
    tv.played(&p.key, 1);
    let p = tv.play(2, true).unwrap();
    assert_eq!(hear(&mut tv, &[&loudness(4, 95.0), &song, &loudness(5, 150.0)], 1e9), None);
    tv.played(&p.key, 2);
    let p = tv.play(4, true).unwrap();
    let found = (0..300).find_map(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        hear(&mut tv, &[&loudness(7, 60.0), &song, &loudness(8, 60.0)], 75_000.0)
    });
    assert!(found.is_some_and(|(to, new, name)| new && name == "Skip intro" && (to - 100_000).abs() < 600), "{found:?}");
    // Chapters say it at once. A jump away takes the offer back.
    assert_eq!(tv.heard(300_000, false, vec![], &[]), None);
    let chapters = [("Intro".to_string(), 10_000, 40_000)];
    assert_eq!((tv.heard(12_000, false, vec![], &chapters), tv.heard(39_000, false, vec![], &chapters)), (Some((40_000, true, "Skip intro")), None));
    tv.played(&p.key, 4);

    // Settings: two values turn over, more open a menu.
    let line = |tv: &Tv, name: &str| tv.settings().iter().position(|s| s.name == name).unwrap();
    let value = |tv: &Tv, n: usize| tv.settings()[n].value.clone().unwrap();
    let next = line(&tv, "Autoplay next episode");
    assert_eq!((value(&tv, next).as_str(), tv.change(next), value(&tv, next).as_str()), ("Off", Then::Settings, "On"));
    let ahead = line(&tv, "Buffer for live TV");
    assert_eq!((tv.change(ahead), tv.menu()[2].name.as_str()), (Then::Menu, "✓  2 s"));
    assert_eq!((tv.choose(3, 0), value(&tv, ahead).as_str()), (Then::Settings, "5 s"));
    // The order of the categories: automatic ones, and the user's own that lasts.
    tv.go(Place::Live);
    let names = |tv: &Tv| tv.side().into_iter().skip(1).map(|s| s.name).collect::<Vec<_>>();
    let order = |tv: &mut Tv, name: &str| {
        tv.menu_of_side(1);
        let n = tv.menu().iter().position(|o| o.name == "Sort the categories").unwrap();
        assert_eq!(tv.choose(n, 0), Then::Menu);
        let n = tv.menu().iter().position(|o| o.name.ends_with(name)).unwrap();
        tv.choose(n, 0);
    };
    let first = names(&tv);
    assert!(first.len() > 1, "{first:?}");
    order(&mut tv, "Z to A");
    let down = names(&tv);
    order(&mut tv, "A to Z");
    assert_eq!(names(&tv), down.iter().rev().cloned().collect::<Vec<_>>());
    assert_eq!((tv.carry(1, true), tv.carry(0, true), tv.carry(first.len(), true)), (2, 0, first.len()));
    let own = names(&tv);
    assert_ne!(own, down.iter().rev().cloned().collect::<Vec<_>>());
    order(&mut tv, "Playlist order");
    assert_eq!(names(&tv), first);
    order(&mut tv, "My own order");
    let mut again = Tv::default();
    again.open();
    again.take(data::parse_playlist(text.clone()), "");
    again.go(Place::Live);
    assert_eq!((names(&tv), names(&again)), (own.clone(), own));

    let size = line(&tv, "Text and button size");
    assert_eq!((tv.size(), tv.change(size), tv.menu()[2].name.as_str()), (0.8, Then::Menu, "✓  Usual, 80 %"));
    assert_eq!((tv.choose(0, 0), tv.size()), (Then::Settings, 0.6));
    tv.prefer(true, "");
    tv.prefer(false, "Finnish");
    let mut again = Tv::default();
    again.open();
    let s = &again.lib.settings;
    assert_eq!((s.next_episode, s.live_buffer, s.subtitle.as_deref(), s.audio.as_deref()), (true, 5.0, Some(""), Some("Finnish")));

    // Two playlists. Removing one takes what was watched in it along, and leaves the other's.
    tv.record(&p.key, &p.title, false, 60_000, 100_000);
    let other = Account { id: "second".into(), link: "http://o.test/b.m3u".into(), ..Account::new(Kind::M3u) };
    tv.use_account(other.clone(), data::parse_playlist(text.clone()));
    assert!(tv.programmes(0, t, t + 7200).is_empty());
    tv.go(Place::Series);
    tv.press(0);
    let q = tv.play(1, true).unwrap();
    tv.record(&q.key, &q.title, false, 60_000, 100_000);
    tv.removal();
    assert_eq!((tv.choose(0, 0), tv.lib.settings.accounts.len()), (Then::Settings, 2));
    tv.removal();
    assert_eq!((tv.choose(1, 0), tv.lib.settings.accounts.len()), (Then::Begin, 1));
    let left = tv.open().unwrap();
    assert_eq!((left.id == account.id, tv.lib.history.entries.iter().any(|e| e.key == p.key), tv.lib.history.entries.iter().any(|e| e.key == q.key)), (true, true, false));
    assert!(!other.intros_file().exists());
    let _ = std::fs::remove_file(file);
}

/// Nothing that other tests have saved.
fn afresh() {
    for f in ["history", "picks", "settings", "gone", "sync", "recordings", "plans"] {
        for copy in ["dat", "last", "opened", "new", "damaged"] {
            let _ = std::fs::remove_file(store::file(&format!("{f}.{copy}")));
        }
    }
}

#[test]
fn passwords_and_codes() {
    use crate::secret::{hide_code, is_code, is_shared, open_with, seal_with, stretch};
    // Published examples for PBKDF2 with HMAC-SHA-256, the same on every system.
    let hex = |k: [u8; 32]| k.iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(hex(stretch(b"password", b"salt", 1).unwrap()), "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b");
    assert_eq!(hex(stretch(b"password", b"salt", 4096).unwrap()), "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a");
    assert_ne!(stretch(&[b'x'; 65], b"salt", 2), stretch(&[b'x'; 64], b"salt", 2));
    let sealed = seal_with("a good password", b"what was watched").unwrap();
    assert_eq!(open_with("a good password", &sealed).unwrap(), b"what was watched");
    assert!(open_with("a good Password", &sealed).is_none() && !sealed.windows(4).any(|w| w == b"what"));
    // Cut off or changed anywhere it is refused, and never brings the app down.
    for n in 0..sealed.len() {
        // The rounds are left out: another number of them only takes long.
        if (33..37).contains(&n) {
            continue;
        }
        let mut bad = sealed.clone();
        bad[n] ^= 1;
        // A changed salt means another slow key, so one of them is enough.
        assert!((18..33).contains(&n) || open_with("a good password", &bad).is_none(), "{n}");
        assert!(!is_shared(&sealed[..n]) || n >= 65);
    }
    let code = hide_code("2580").unwrap();
    assert!(is_code("2580", &code) && !is_code("2581", &code) && !is_code("", &code) && !is_code("2580", "") && !is_code("2580", &code[..32]) && !is_code("2580", "ä"));
}

#[test]
fn short_names() {
    let all = [("FI: One | FHD", "One"), ("|SE| Sport 2 HD", "Sport 2"), ("SE - Kids", "Kids"), ("One", "One"), ("AB One", "AB One"), ("TV-One", "TV-One"), ("SWE: Film", "Film"), ("FHD", "FHD"), ("FI:", "FI:"), ("", ""), ("ÄÖ: Å", "ÄÖ: Å")];
    for (name, short) in all {
        assert_eq!(data::tidy_name(name), short, "{name}");
    }
}

#[test]
fn chapters_that_can_be_skipped() {
    use crate::skip::{Part, part_of};
    let hour = 3_600_000;
    assert_eq!(part_of("Recap", 0, 60_000, hour), Some(Part::Recap));
    assert_eq!(part_of("Previously On", 0, 60_000, hour), Some(Part::Recap));
    assert_eq!(part_of("End Credits", hour - 200_000, hour, hour), Some(Part::Credits));
    assert_eq!(part_of("Opening", 60_000, 150_000, hour), Some(Part::Intro));
    // Not by a chapter that is something else, too long, or in the wrong place.
    for (name, start, end) in [("Credits", 0, 60_000), ("Recap", hour - 60_000, hour), ("Chapter 1", 0, 60_000), ("End Credits", hour / 2 + 1, hour * 2), ("The Recap of Alex", 0, 60_000)] {
        assert_eq!(part_of(name, start, end, hour), None, "{name}");
    }
}

#[test]
fn programmes_of_the_past() {
    use crate::past::{self, Kept};
    let (from, stop, now) = (1_798_452_000, 1_798_455_600, 1_798_460_000); // 2026-12-28 10:00 UTC
    let list = data::parse_playlist("#EXTM3U\n\
#EXTINF:-1 catchup=\"default\" catchup-days=\"3\" catchup-source=\"http://h.test/a?from={utc}&to=${end}&for={duration:60}&ago={offset}&day={Y}-{m}-{d}&x={other}\",A\nhttp://h.test/live/u/p/1.ts\n\
#EXTINF:-1 catchup=\"append\" catchup-days=\"2\" catchup-source=\"?utc={utc}\",B\nhttp://h.test/live/u/p/2.ts\n\
#EXTINF:-1 catchup=\"shift\" catchup-days=\"2\",C\nhttp://h.test/live/u/p/3.ts?t=1\n\
#EXTINF:-1 catchup=\"flussonic\" catchup-days=\"2\",D\nhttp://h.test/d/index.m3u8?token=x\n\
#EXTINF:-1,E\nhttp://h.test/live/u/p/5.ts\n\
#EXTINF:-1,F\nhttp://h.test/live/u/p/6.ts\n".into());
    let account = Account { id: "a".into(), ..xtream("http://h.test:80") };
    let mut kept = Kept::default();
    kept.read(br#"[{"stream_id":5,"tv_archive":1,"tv_archive_duration":"4","epg_channel_id":"E.fi"},{"stream_id":"6","tv_archive":0,"tv_archive_duration":0},{"stream_id":null}]"#);
    assert_eq!((0..6).map(|n| past::days(&list, &account, &kept, n)).collect::<Vec<_>>(), [3, 2, 2, 2, 4, 0]);
    assert_eq!(kept.guides.get("e.fi"), Some(&4));
    let link = |n| past::link(&list, &account, &kept, n, from, stop, now).unwrap();
    assert_eq!(link(0).0, format!("http://h.test/a?from={from}&to={stop}&for=60&ago=8000&day=2026-12-28&x={{other}}"));
    assert_eq!(link(1).0, format!("http://h.test/live/u/p/2.ts?utc={from}"));
    assert_eq!(link(2).0, format!("http://h.test/live/u/p/3.ts?t=1&utc={from}&lutc={now}"));
    assert_eq!(link(3).0, format!("http://h.test/d/archive-{from}-3600.m3u8?token=x"));
    // By the server's clock, and from a whole minute.
    kept.clock = past::clock(br#"{"server_info":{"timestamp_now":1798452000,"time_now":"2026-12-28 12:00:03"}}"#).unwrap();
    assert_eq!(kept.clock, 7200);
    assert_eq!(past::link(&list, &account, &kept, 4, from + 610, stop, now).unwrap(), ("http://h.test:80/timeshift/someone/p%26ss%2F9/50/2026-12-28:12-10/5.ts".into(), from + 600));
    let key = past::key("a/live/5", from, stop).unwrap();
    assert_eq!(past::read_key(&key), Some(("a/live/5".into(), from, stop)));
    assert!([ "a/live/5", "a/past/5-4/live/1", "a/past/x/live/1", ""].iter().all(|k| past::read_key(k).is_none()));
}

/// A TV guide with these programmes: channel, start, stop and name.
fn guide_of(shows: &[(&str, i64, i64, &str)]) -> guide::Guide {
    let time = |s: i64| chrono::DateTime::from_timestamp(s, 0).unwrap().format("%Y%m%d%H%M%S +0000").to_string();
    let xml: String = shows.iter().map(|(c, from, to, name)| format!("<programme start=\"{}\" stop=\"{}\" channel=\"{c}\"><title>{name}</title></programme>", time(*from), time(*to))).collect();
    guide::build(std::io::Cursor::new(format!("<tv>{xml}</tv>")), &store::file("guide-small-test.dat"), |_| 0).unwrap()
}

/// Channels c10 to c13 in the categories News 0 and News 1, each with a name in the TV guide.
fn four_channels() -> String {
    "#EXTM3U\n".to_string() + &(10..14).map(|n| format!("#EXTINF:-1 tvg-id=\"c{n}\" group-title=\"News {}\",FI: Channel {n} HD\nhttp://h.test/live/u/p/{n}.ts\n", n % 2)).collect::<String>()
}

/// Continue has what was watched, the latest first, and each series once. One that was watched to its
/// end and goes on comes before all others.
fn what_was_begun() {
    use crate::library::{Library, Row, View};
    afresh();
    let film = "#EXTINF:-1 group-title=\"Films\",A Film (2020)\nhttp://h.test/movie/u/p/50.mkv\n";
    let text = |more: &[(u32, &str)]| series(&[&[(1, "Alex S01E01 The Start"), (2, "Alex S01E02"), (3, "Alex S02E01")], more, &[(8, "Bea S01E01"), (9, "Bea S01E02"), (12, "Alex S01E01 The Start 4K")]].concat()) + film + four_channels().trim_start_matches("#EXTM3U\n");
    let mut lib = library(&text(&[]));
    (lib.view, lib.begun) = (View::Continue, Section::All);
    let mut time = 1000;
    let mut watch = |lib: &mut Library, key: &str, position: i64| {
        time += 10;
        let live = key.starts_with("live");
        lib.record(Watched { key: format!("a/{key}"), title: key.into(), live, position, length: if live { 0 } else { 1_000_000 }, last: time, done: false });
        lib.update_rows();
    };
    let shown = |lib: &mut Library, part: Section| {
        lib.begun = part;
        lib.update_rows();
        let (opened, new) = (lib.opened_keys(), lib.new_items());
        (0..lib.rows.len()).map(|r| { let l = lib.line(r, || &opened, &new); format!("{}{}{}|{} {}", if l.new { "NEW " } else { "" }, if l.done { "DONE " } else { "" }, l.title, l.sub, l.text.as_deref().unwrap_or("")) }).collect::<Vec<_>>()
    };
    assert_eq!(shown(&mut lib, Section::All).len(), 0);
    // Only the last episode was watched: the rest of the series is still there to watch.
    watch(&mut lib, "series/3", 990_000);
    assert_eq!(shown(&mut lib, Section::All), ["Alex|S1 E1 Next: The Start"]);
    let alex = lib.rows[0];
    assert!(matches!(alex, Row::Show(_)));
    // The same after its first episode, and in the middle of the second.
    watch(&mut lib, "series/1", 1_000_000);
    assert_eq!(shown(&mut lib, Section::Series), ["Alex|S1 E2 Next episode"]);
    watch(&mut lib, "movie/50", 400_000);
    watch(&mut lib, "live/10", 0);
    watch(&mut lib, "live/11", 0);
    watch(&mut lib, "series/2", 500_000);
    assert_eq!(shown(&mut lib, Section::Series), ["Alex|S1 E2 Continue where you stopped"]);
    let opened = lib.opened_keys();
    assert!(lib.line(0, || &opened, &[]).part.is_some_and(|p| (0.4..0.6).contains(&p)));
    // Each kind by itself, the latest first, and channels only there.
    assert_eq!(shown(&mut lib, Section::All).iter().map(|l| l.split('|').next().unwrap()).collect::<Vec<_>>(), ["Alex", "movie/50"]);
    assert_eq!((shown(&mut lib, Section::Movies).len(), shown(&mut lib, Section::Live).iter().map(|l| l.split('|').next().unwrap().to_string()).collect::<Vec<_>>()), (1, vec!["FI: Channel 11 HD".to_string(), "FI: Channel 10 HD".into()]));
    assert_eq!(lib.history.entries.len(), 6);
    // A film that was watched to the end stays, with its mark. One that was only looked into does not come.
    watch(&mut lib, "movie/50", 990_000);
    assert!(shown(&mut lib, Section::Movies)[0].starts_with("DONE movie/50|"));
    watch(&mut lib, "movie/50", 5_000);
    lib.history.entries.iter_mut().filter(|e| e.key == "a/movie/50").for_each(|e| e.done = false);
    assert_eq!(shown(&mut lib, Section::Movies).len(), 0);
    watch(&mut lib, "movie/50", 400_000);
    // Episodes that the provider has no more stand there once for their series.
    lib.history.entries.extend(["Old S01E01", "Old S01E02"].iter().enumerate().map(|(n, t)| Watched { key: format!("a/series/{}", 70 + n), title: t.to_string(), live: false, position: 990_000, length: 1_000_000, last: 5, done: true }));
    assert!(shown(&mut lib, Section::Series)[1].starts_with("DONE Old S01E01|"));
    assert_eq!(lib.rows.len(), 2);
    lib.history.entries.retain(|e| !e.title.starts_with("Old"));
    // Away from Continue, with all that is known, until it is watched again.
    lib.begun = Section::All;
    lib.leave("a/movie/50");
    lib.leave(&lib.key_of(alex));
    assert_eq!((shown(&mut lib, Section::All).len(), lib.history.entries.len()), (0, 6));
    lib.own_picks().left.values_mut().for_each(|t| *t = 1091);
    watch(&mut lib, "series/2", 600_000);
    assert_eq!(shown(&mut lib, Section::All), ["Alex|S1 E2 Continue where you stopped"]);
    let badge = |lib: &Library, r: usize| { let opened = lib.opened_keys(); lib.line(r, || &opened, &[]).badge };
    assert_eq!(badge(&lib, 0), "1 left");
    // All watched: it stays, with its mark.
    watch(&mut lib, "series/2", 1_000_000);
    watch(&mut lib, "series/8", 300_000);
    let group = "Shows";
    assert_eq!(shown(&mut lib, Section::All), ["Bea|S1 E1 Continue where you stopped".to_string(), format!("DONE Alex| {group}")]);
    assert_eq!([badge(&lib, 0), badge(&lib, 1)], ["2 left", ""]);
    // Taken away, it stays away, until there is more of it.
    lib.leave(&lib.key_of(alex));
    lib.own_picks().left.values_mut().for_each(|t| *t = 9000);
    assert_eq!(shown(&mut lib, Section::All).len(), 1);
    // The provider adds an episode: it comes back, above what was watched later.
    lib.take(Some(data::parse_playlist(text(&[(4, "Alex S02E02 More")]))));
    assert_eq!(lib.news().len(), 1);
    assert_eq!(shown(&mut lib, Section::All), ["NEW Alex|S2 E2 Next: More", "Bea|S1 E1 Continue where you stopped"]);
    assert_eq!(badge(&lib, 0), "1 new episode");
    // Taken away with its new episode, it does not come back for the same one.
    let kept = lib.own_picks().series.values().map(|k| k.unseen.clone()).collect::<Vec<_>>();
    lib.leave(&lib.key_of(lib.rows[0]));
    assert_eq!((shown(&mut lib, Section::All).len(), lib.news().len()), (1, 0));
    for (known, unseen) in lib.own_picks().series.values_mut().zip(kept) {
        known.unseen = unseen;
    }
    lib.own_picks().left.retain(|k, _| !k.contains("/show/"));
    lib.update_rows();
    // Somebody has looked at its episodes, but watched nothing: it is still a suggestion.
    let Row::Show(n) = lib.rows[0] else { panic!() };
    let items: Vec<usize> = lib.playlist.shows[n].episodes.iter().map(|e| e.item as usize).collect();
    lib.saw(n, &items);
    assert_eq!(shown(&mut lib, Section::All), ["NEW Alex|S2 E2 Next: More", "Bea|S1 E1 Continue where you stopped"]);
    // Begun, it is one like the others again.
    watch(&mut lib, "series/4", 500_000);
    watch(&mut lib, "series/8", 310_000);
    assert_eq!(shown(&mut lib, Section::All), ["Bea|S1 E1 Continue where you stopped", "Alex|S2 E2 Continue: More"]);
    // Also when the series was never played here, but marked as watched.
    lib.history.entries.clear();
    let all: Vec<(String, String)> = [1, 2, 3, 4].map(|n| (format!("a/series/{n}"), "x".to_string())).into();
    lib.history.mark(&all, 2000);
    lib.take(Some(data::parse_playlist(text(&[(4, "Alex S02E02 More")]))));
    assert_eq!(shown(&mut lib, Section::All).len(), 0);
    lib.take(Some(data::parse_playlist(text(&[(4, "Alex S02E02 More"), (5, "Alex S02E03")]))));
    assert_eq!(shown(&mut lib, Section::All), ["NEW Alex|S2 E3 Next episode"]);
    // And when not all of it was marked: what is announced is there.
    lib.history.unmark(&[("a/series/1".into(), "x".into())]);
    assert_eq!((shown(&mut lib, Section::All).len(), lib.news().len(), badge(&lib, 0).as_str()), (1, 1, "1 new"));
    lib.history.mark(&[("a/series/1".into(), "x".into())], 2000);
    // What is marked by hand counts as much as what was played.
    watch(&mut lib, "series/9", 300_000);
    assert_eq!(shown(&mut lib, Section::All)[1], "Bea|S1 E2 Continue where you stopped");
    lib.history.mark(&[("a/series/8".into(), "x".into()), ("a/series/9".into(), "x".into())], 3000);
    assert_eq!(shown(&mut lib, Section::All)[1], format!("DONE Bea| {group}"));
    lib.history.unmark(&[("a/series/8".into(), "x".into())]);
    assert_eq!(shown(&mut lib, Section::All)[1], "Bea|S1 E1 Next episode");
    // Nothing of it while its category waits for the PIN.
    let all: Vec<String> = lib.playlist.groups.iter().map(|g| g.name.clone()).collect();
    lib.own_picks().locked.extend(all);
    lib.set_pin("2468");
    lib.lock();
    assert_eq!(shown(&mut lib, Section::All).len(), 0);
}

/// Favourites are a category of their part, above the others, with a star for the whole series.
fn favourites_of_a_part(tv: &mut crate::tv::Tv) {
    use crate::library::View;
    use crate::order::Loved;
    use crate::tv::Place;
    let names = |tv: &crate::tv::Tv| tv.side().into_iter().map(|s| s.name).collect::<Vec<_>>();
    tv.go(Place::Series);
    assert_eq!((names(tv)[0].as_str(), tv.starred(0)), ("Continue", Some(false)));
    // From inside the series, whichever episode is chosen.
    assert!(tv.press(0).is_some());
    tv.star(3);
    assert_eq!((tv.starred(1), tv.line(1).unwrap().star, tv.menu_of_row(1)[0].name.as_str()), (Some(true), None, "★  Favourite series"));
    tv.leave_show();
    assert_eq!((names(tv)[0].as_str(), names(tv)[1].as_str(), tv.side_at(0)), ("Favourites", "Continue", 2));
    assert_eq!((tv.choose_side(0), &tv.lib.view, tv.lib.part, tv.lib.rows.len(), tv.place(), tv.covers()), (0, &View::Favourites, Section::Series, 1, Place::Series, true));
    // Its order is one of its own, and not that of the other lists.
    let sort = tv.menu_of_side(0).iter().position(|o| o.name == "Sort the list").unwrap();
    tv.choose(sort, 0);
    assert_eq!(tv.menu().iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["✓  Added last", "Watched last", "A to Z", "My own order"]);
    tv.choose(3, 0);
    assert!(tv.lib.settings.loved == Loved::Own && tv.lib.can_move_favourites());
    // The last one is taken out: the list is empty, and the entry stays until another is opened.
    assert_eq!((tv.star(0), tv.lib.rows.len(), names(tv)[0].as_str(), tv.side_at(0)), (0, 0, "Favourites", 0));
    tv.choose_side(1);
    assert_eq!((&tv.lib.view, tv.side_at(0), names(tv)[0].as_str()), (&View::Continue, 0, "Continue"));
    tv.lib.settings.loved = Loved::Added;
    // Each place opens again where it was left, also after the app was closed.
    tv.go(Place::Live);
    tv.choose_side(2);
    let (view, key) = (tv.lib.view.clone(), tv.key_at(1));
    tv.rest(1, &key);
    tv.go(Place::Series);
    tv.choose_side(0);
    assert!(tv.press(0).is_some());
    tv.rest(1, "some episode");
    assert_eq!((tv.go(Place::Live), &tv.lib.view, tv.side_at(0)), (1, &view, 2));
    assert_eq!((tv.go(Place::Series), &tv.lib.view), (0, &View::Continue));
    tv.lib.private = true;
    tv.rest(0, "");
    tv.go(Place::Live);
    tv.choose_side(1);
    tv.rest(0, "");
    tv.lib.private = false;
    assert_eq!((tv.go(Place::Live), &tv.lib.view), (1, &view), "private mode left a trace");
    // The search is no place to come back to.
    tv.go(Place::Search);
    tv.rest(0, "");
    tv.go(Place::Live);
    let mut again = crate::tv::Tv::default();
    again.lib = crate::library::Library::open();
    again.lib.account = tv.lib.account.clone();
    assert_eq!(again.resume(), 0, "there is no playlist yet");
    again.lib.playlist = std::mem::take(&mut tv.lib.playlist);
    again.lib.arrange();
    assert_eq!((again.resume(), again.lib.view.clone(), again.resume()), (1, view.clone(), 0));
    // What is not there any more, or waits for the PIN, gives way to all titles.
    let View::Group(name) = view else { panic!() };
    again.lib.own_picks().hidden.insert(name);
    again.lib.arrange();
    assert_eq!((again.go(Place::Live), &again.lib.view), (0, &View::All));
    again.lib.own_picks().hidden.clear();
    again.lib.arrange();
    tv.lib.playlist = std::mem::take(&mut again.lib.playlist);
    tv.lib.places.clear();
    // Films have none of it.
    tv.go(Place::Movies);
    assert!(!names(tv).contains(&"Favourites".to_string()));
}

/// The order of the favourites, those with new episodes, and episodes that were favourites before.
fn events_are_followed() {
    use crate::library::{Row, View};
    use crate::store::Follow;
    use crate::tv::{Place, Then, Tv};
    afresh();
    let live = |n: u32, group: &str, t: &str| format!("#EXTINF:-1 group-title=\"{group}\",{t}\nhttp://h.test/live/u/p/{n}.ts\n");
    let always = "#EXTM3U\n".to_string() + &live(1, "News", "Sport News") + &live(2, "Events", "SPORT: Icehockey Top-League, Reds - Blues 18:30") + &live(3, "Events", "Sport: Tennis 18:30") + &live(4, "Other", "League Sport Studio");
    let film = "#EXTINF:-1 group-title=\"Films\",Sport League (2020)\nhttp://h.test/movie/u/p/9.mkv\n";
    let mut tv = Tv::default();
    tv.lib = library(&(always.clone() + film));
    let shown = |tv: &mut Tv| {
        tv.lib.arrange();
        (tv.lib.view, tv.lib.part) = (View::Favourites, Section::Live);
        tv.lib.update_rows();
        tv.lib.rows.iter().map(|r| tv.lib.key_of(*r).rsplit('/').next().unwrap().to_string()).collect::<Vec<_>>()
    };
    // Every word is needed, large or small and in any order, and only channels count.
    assert!(!tv.lib.has_favourites(Section::Live));
    tv.lib.follow(Follow::new(" league  SPORT sport", "")).unwrap();
    assert_eq!(shown(&mut tv), ["2", "4"]);
    assert!(tv.lib.has_favourites(Section::Live) && !tv.lib.has_favourites(Section::Movies));
    assert_eq!((tv.lib.favourites_in(Section::Live), tv.lib.favourites_in(Section::Movies)), (2, 0));
    // The same, one that says nothing, and one letter are refused.
    assert!(["sport league", "", " ", "a b"].iter().all(|w| tv.lib.follow(Follow::new(w, "")).is_err()));
    // Several find what any of them finds, each once. One can be for a single category.
    tv.lib.follow(Follow::new("sport", "Events")).unwrap();
    assert_eq!(shown(&mut tv), ["2", "3", "4"]);
    // The real favourites come first, and only they can be moved.
    tv.lib.toggle_favourite("a/live/4", "League Sport Studio");
    tv.lib.toggle_favourite("a/live/1", "Sport News");
    assert_eq!(shown(&mut tv), ["4", "1", "2", "3"]);
    assert_eq!([0, 1, 2, 3, 4].map(|r| tv.lib.can_move(r)), [true, true, false, false, false]);
    assert!(tv.lib.is_favourite(tv.lib.rows[0]) && !tv.lib.is_favourite(tv.lib.rows[2]));
    tv.lib.search = "tennis".into();
    assert_eq!(shown(&mut tv), ["3"]);
    tv.lib.search.clear();
    // A category that is named may be hidden. For all others hidden ones don't count.
    tv.lib.own_picks().hidden.insert("Events".into());
    assert_eq!(shown(&mut tv), ["4", "1", "2", "3"]);
    tv.lib.unfollow(&Follow::new("sport", "Events"));
    assert_eq!(shown(&mut tv), ["4", "1"]);
    tv.lib.own_picks().hidden.clear();
    // One that waits for the PIN shows nothing, whoever names it.
    tv.lib.follow(Follow::new("tennis", "Events")).unwrap();
    assert!(tv.lib.set_pin("2468"));
    tv.lib.toggle_lock("Events");
    tv.lib.lock();
    assert_eq!(shown(&mut tv), ["4", "1"]);
    assert!(tv.lib.unlock("2468"));
    assert_eq!(shown(&mut tv), ["4", "1", "2", "3"]);
    // It is saved. When the provider takes an event away it goes, and a new one comes by itself.
    tv.lib.picks = crate::store::AllPicks::load();
    let later = always.replace("Tennis 18:30", "Golf") + &live(5, "Events", "League: Greens - Reds (Sport 1)");
    // It is told only if the user wants that, and once.
    let more = |n: u32| data::parse_playlist(later.clone() + &(6..n).map(|n| live(n, "Events", &format!("Sport League extra{n}"))).collect::<String>());
    tv.lib.take(Some(more(7)));
    assert_eq!(tv.lib.take_events(), "");
    tv.lib.settings.tell_events = true;
    tv.take(more(8), "");
    assert_eq!(tv.status()[1], "New in what you follow: Sport League extra7. See Favourites under Live");
    tv.lib.take(Some(more(8)));
    assert_eq!(tv.lib.take_events(), "");
    tv.lib.settings.tell_events = false;
    let _ = std::fs::remove_file(tv.lib.account.events_file());
    tv.lib.take(Some(data::parse_playlist(later)));
    assert_eq!(shown(&mut tv), ["4", "1", "2", "5"]);
    // Nothing on now: the entry stays, so that the words can still be changed.
    [4, 1].iter().for_each(|n| tv.lib.toggle_favourite(&format!("a/live/{n}"), ""));
    tv.lib.take(Some(data::parse_playlist("#EXTM3U\n".to_string() + &live(8, "News", "Weather"))));
    assert!(shown(&mut tv).is_empty());
    tv.go(Place::Live);
    assert!(tv.side().iter().any(|s| s.name == "Favourites"));

    // With the remote control: words of the name are ticked, and nothing keeps its place but the first.
    tv.lib.own_picks().follows.clear();
    tv.lib.take(Some(data::parse_playlist(always)));
    tv.go(Place::Live);
    tv.choose_side(0);
    let row = tv.lib.rows.iter().position(|r| *r == Row::Item(1)).unwrap();
    let names = |tv: &Tv| tv.menu().iter().map(|o| o.name.clone()).collect::<Vec<_>>();
    let pick = |tv: &mut Tv, name: &str| {
        let n = tv.menu().iter().position(|o| o.name.starts_with(name)).unwrap_or_else(|| panic!("no {name}"));
        tv.choose(n, row)
    };
    tv.menu_of_row(row);
    assert_eq!(pick(&mut tv, "Follow events like this"), Then::Menu);
    assert_eq!(names(&tv), ["Choose words from the name", "+  SPORT", "+  Icehockey", "+  Top", "+  League", "+  Reds", "+  Blues", "✓  Only in Events", "Type the words…"]);
    pick(&mut tv, "+  League");
    pick(&mut tv, "+  Reds");
    pick(&mut tv, "+  SPORT");
    pick(&mut tv, "✓  Reds");
    assert_eq!((names(&tv)[0].as_str(), names(&tv).len()), ("Follow “league + sport” in Events  ·  1 now", 9));
    pick(&mut tv, "✓  Only in");
    assert_eq!(names(&tv)[0], "Follow “league + sport”  ·  2 now");
    assert!(matches!(pick(&mut tv, "Follow"), Then::Lists(_)));
    assert_eq!(tv.lib.follows(), [Follow::new("sport league", "")]);
    tv.menu_of_row(row);
    assert!(matches!(pick(&mut tv, "Stop following “league + sport”"), Then::Lists(_)));
    assert!(tv.lib.follows().is_empty());
    // Typed, from a category: it counts for that one.
    let events = tv.side().iter().position(|s| s.name == "Events").unwrap();
    tv.menu_of_side(events);
    assert_eq!(pick(&mut tv, "Follow events…"), Then::Ask);
    assert!(tv.answer("x", row).is_err() && tv.answer("Tennis", row).is_ok());
    assert_eq!(tv.lib.follows(), [Follow::new("tennis", "Events")]);
    tv.menu_of_side(0);
    pick(&mut tv, "What you follow (1)");
    assert_eq!(names(&tv), ["Stop following “tennis” in Events  ·  1 now"]);
    // And from the search, with the words that are there.
    tv.go(Place::Search);
    tv.search("sport league");
    let found = tv.lib.rows.iter().position(|r| *r == Row::Item(1)).unwrap();
    tv.menu_of_row(found);
    assert!(names(&tv).contains(&"Follow “league + sport”  ·  2 now".to_string()));
}

/// Also when a device with version 1.13.1 or older takes part, which knows nothing of it.
fn follows_between_devices(dir: &std::path::Path) {
    use crate::store::Follow;
    use crate::sync::{self, FILE, Place, Sync};
    afresh();
    let folder = dir.join("followed");
    std::fs::create_dir_all(&folder).unwrap();
    let (mut tv, mut pc) = (device("tv"), device("pc"));
    let (one, two) = (Follow::new("sport league", "Events"), Follow::new("tennis", ""));
    tv.follow(one.clone()).unwrap();
    pc.follow(two.clone()).unwrap();
    let (mut a, mut b) = (Sync::default(), Sync::default());
    a.turn_on(&mut tv, Place::Folder(folder.clone()), "a good password", false).unwrap();
    b.turn_on(&mut pc, Place::Folder(folder.clone()), "a good password", false).unwrap();
    synced(&mut a, &mut tv);
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    assert_eq!((tv.follows(), pc.follows()), (&[one.clone(), two.clone()][..], &[one.clone(), two.clone()][..]));
    // An older one writes the file without them. Nobody loses them, and they are put back.
    let file = folder.join(FILE);
    let older = sync::as_older(&std::fs::read(&file).unwrap(), "a good password");
    std::fs::write(&file, &older).unwrap();
    synced(&mut a, &mut tv);
    assert_eq!(tv.follows().len(), 2);
    assert!(sync::as_older(&std::fs::read(&file).unwrap(), "a good password").len() < std::fs::read(&file).unwrap().len(), "they are not put back");
    // What is no longer followed on one device is gone on the other too.
    pc.unfollow(&one);
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    assert_eq!((tv.follows(), pc.follows()), (&[two.clone()][..], &[two.clone()][..]));
    // And they are in a backup.
    let saved = sync::backup(&tv, "a good password", false).unwrap();
    tv.unfollow(&two);
    sync::restore(&mut tv, "a good password", &saved).unwrap();
    assert_eq!(tv.follows(), [two]);
}

fn favourites_in_order() {
    use crate::library::{Library, Row, View};
    use crate::order::Loved;
    afresh();
    let film = |n: u32, t: &str| format!("#EXTINF:-1 group-title=\"Films\",{t}\nhttp://h.test/movie/u/p/{n}.mkv\n");
    let text = |more: &[(u32, &str)]| series(&[&[(1, "Alex S01E01"), (2, "Bea S01E01"), (3, "Cy S01E01"), (4, "Cy S01E02")], more].concat()) + &film(50, "Zed (2020)") + &film(51, "Ann (2021)");
    let mut lib = library(&text(&[]));
    lib.settings.loved = Loved::Added;
    let show = |lib: &Library, name: &str| (0..lib.playlist.shows.len()).map(Row::Show).find(|r| lib.title_of(*r) == name).unwrap();
    let shown = |lib: &mut Library, part: Section| {
        (lib.view, lib.part) = (View::Favourites, part);
        lib.update_rows();
        lib.rows.iter().map(|r| lib.title_of(*r).to_string()).collect::<Vec<_>>()
    };
    // An episode and a series, as an earlier version saved them. Both mean the series.
    for (key, title) in [("a/series/1".to_string(), "Alex S01E01"), (lib.key_of(show(&lib, "Bea")), "Bea"), ("a/series/2".to_string(), "Bea S01E01"), ("a/movie/50".into(), "Zed (2020)")] {
        lib.own_picks().favourites.push(crate::store::Favourite { key, title: title.into(), added: 0 });
    }
    lib.arrange();
    assert_eq!(lib.own_picks().favourites.len(), 3);
    assert!(lib.is_favourite(show(&lib, "Alex")) && lib.is_favourite(Row::Item(lib.find("a/series/1").unwrap())));
    // Without a time the last in the list was added last, and those with one are later.
    assert_eq!(shown(&mut lib, Section::Series), ["Bea", "Alex"]);
    let cy = lib.key_of(show(&lib, "Cy"));
    lib.toggle_favourite(&cy, "Cy");
    lib.toggle_favourite("a/movie/51", "Ann (2021)");
    lib.own_picks().favourites.iter_mut().filter(|f| f.key == cy).for_each(|f| f.added = 7);
    assert_eq!((shown(&mut lib, Section::Series), shown(&mut lib, Section::Movies)), (vec!["Cy".into(), "Bea".into(), "Alex".to_string()], vec!["Ann (2021)".into(), "Zed (2020)".to_string()]));
    assert_eq!([Section::All, Section::Live, Section::Movies, Section::Series].map(|s| lib.favourites_in(s)), [5, 0, 2, 3]);
    lib.settings.loved = Loved::Name;
    assert_eq!(shown(&mut lib, Section::Series), ["Alex", "Bea", "Cy"]);
    lib.settings.loved = Loved::Watched;
    let watch = |lib: &mut Library, n: u32, last: i64| lib.record(Watched { key: format!("a/series/{n}"), title: "x".into(), live: false, position: 1_000_000, length: 1_000_000, last, done: true });
    watch(&mut lib, 1, 20);
    watch(&mut lib, 3, 10);
    assert_eq!(shown(&mut lib, Section::Series), ["Alex", "Cy", "Bea"]);
    // One that was watched to its end goes on: first in the orders by time, and only there. A
    // favourite that was never begun tells of its new episodes, too, but not under Continue.
    watch(&mut lib, 3, 30);
    watch(&mut lib, 4, 31);
    watch(&mut lib, 1, 40);
    assert_eq!(shown(&mut lib, Section::Series)[0], "Alex");
    lib.take(Some(data::parse_playlist(text(&[(5, "Cy S01E03"), (6, "Bea S01E02")]))));
    assert_eq!(shown(&mut lib, Section::Series), ["Cy", "Alex", "Bea"]);
    let opened = lib.opened_keys();
    assert_eq!([0, 1, 2].map(|r| { let l = lib.line(r, || &opened, &[]); (l.badge, l.new, l.done) }), [("1 new episode".into(), true, false), (String::new(), false, true), ("1 new".to_string(), false, false)]);
    assert!(lib.favourite_news());
    assert_eq!(lib.news().iter().map(|(n, _)| lib.title_of(Row::Show(*n))).collect::<Vec<_>>(), ["Cy"]);
    lib.settings.loved = Loved::Own;
    assert_eq!(shown(&mut lib, Section::Series), ["Alex", "Bea", "Cy"]);
    // Earlier versions find nothing in the file that they do not know, as long as no time is known.
    let file = serde_json::to_string(&lib.own_picks().favourites[0]).unwrap();
    assert!(!file.contains("added"), "{file}");
}

/// The search finds what is on and what comes, too: one row for each channel.
fn programmes_among_what_was_found(lib: &mut crate::library::Library, t: i64) {
    use crate::library::{Row, View, day};
    // Channels 10 and 12 are in News 0, 11 and 13 in News 1.
    let (hour, on) = (3600, "Channel 12 at home");
    let g = guide_of(&[("c10", t - 9000, t - 8000, on), ("c10", t + hour, t + 2 * hour, on), ("c10", t + 3 * hour, t + 4 * hour, on), ("c11", t - 600, t + 600, on), ("c13", t + 60, t + 600, on), ("c12", t - 600, t + 600, "News")]);
    let find = |lib: &mut crate::library::Library, text: &str, only: bool| {
        lib.search = text.into();
        lib.update_rows();
        lib.add_programmes(&g, t, only);
        (0..lib.rows.len()).map(|r| if lib.rows[r].is_heading() { lib.line(r, || unreachable!(), &[]).title } else { lib.playlist.item(lib.item_at(r).unwrap()).title.replace("FI: Channel ", "") }).collect::<Vec<_>>().join(", ")
    };
    // The channel of that name first, then what is on, and then the next time on each channel.
    assert_eq!(find(lib, "channel 12", false), "Channels, 12 HD, On now, 11 HD, Coming up, 13 HD, 10 HD");
    let line = |lib: &crate::library::Library, r: usize| { let l = lib.line(r, || unreachable!(), &[]); (l.title, l.sub, l.part.is_some()) };
    assert_eq!((line(lib, 3), line(lib, 6)), (("FI: Channel 11 HD".into(), on.into(), true), ("FI: Channel 10 HD".into(), on.into(), false)));
    // Each is as good as its channel, and only the headings are not counted.
    assert_eq!((lib.key_of(lib.rows[6]), lib.pick_at(6), lib.count(), lib.aired[2].start), ("a/live/10".into(), Some(Row::Item(0)), 4, t + hour));
    assert_eq!(find(lib, "at home", false), "On now, 11 HD, Coming up, 13 HD, 10 HD");
    assert_eq!(find(lib, "channel 12", true), "On now, 11 HD, Coming up, 13 HD, 10 HD");
    // Nothing for one letter or without a programme, and the list stays as it was.
    assert_eq!((find(lib, "h", false), find(lib, "channel 13", false), find(lib, "nothing", true)), ("10 HD, 11 HD, 12 HD, 13 HD".into(), "13 HD".into(), String::new()));
    // Only within the open category, and a favourite stands for the others with the same guide.
    lib.view = View::Group("News 1".into());
    assert_eq!(find(lib, "home", false), "On now, 11 HD, Coming up, 13 HD");
    lib.view = View::All;
    lib.choose_guide("a/live/12", Some("c10"));
    assert_eq!(find(lib, "home", false), "On now, 11 HD, Coming up, 13 HD, 10 HD");
    lib.toggle_favourite("a/live/12", "Channel 12");
    lib.arrange();
    assert_eq!(find(lib, "home", false), "On now, 11 HD, Coming up, 13 HD, 12 HD");
    lib.toggle_favourite("a/live/12", "Channel 12");
    lib.choose_guide("a/live/12", None);
    // Nothing from a hidden category.
    lib.own_picks().hidden.insert("News 1".into());
    lib.arrange();
    assert_eq!(find(lib, "home", false), "Coming up, 10 HD");
    lib.own_picks().hidden.clear();
    lib.arrange();
    assert_eq!(find(lib, "", false), "10 HD, 11 HD, 12 HD, 13 HD");
    let noon = chrono::NaiveDate::from_ymd_opt(2024, 5, 1).unwrap().and_hms_opt(12, 0, 0).unwrap().and_local_timezone(chrono::Local).unwrap().timestamp();
    let days = |n: i64| day(noon + n * 86_400, noon);
    assert_eq!([days(0), days(1), days(2), days(9)], ["12:00", "Tomorrow 12:00", "Fri 12:00", "Fri 10 May 12:00"]);
}

fn channels_as_the_user_wants_them() {
    use crate::library::{Library, Row, View};
    afresh();
    let mut lib = library(&four_channels());
    let key = |n: u32| format!("a/live/{n}");
    let t = crate::now() / 60 * 60;
    let g = guide_of(&[("c10", t - 600, t + 600, "Ten"), ("c10", t + 600, t + 1200, "Ten later"), ("c11", t - 600, t + 600, "Eleven"), ("other", t - 600, t + 600, "Other"), ("c10", t - 9000, t - 8000, "Ten of the past")]);
    let on = |lib: &Library, n: usize| lib.tune(&g, n).on_now(t).map(|p| (p.title.to_string(), p.start));
    assert_eq!((on(&lib, 0), on(&lib, 2)), (Some(("Ten".into(), t - 600)), None));
    // Times: a general rule, one for the category, and one for the channel. The closest one counts.
    lib.settings.guide_shift = 60;
    assert_eq!(on(&lib, 0), None);
    lib.set_shift(None, "News 0", Some(-30));
    assert_eq!((lib.tune(&g, 0).shift, lib.tune(&g, 1).shift, lib.tune(&g, 2).shift), (-1800, 3600, -1800));
    lib.set_shift(Some(&key(10)), "", Some(0));
    assert_eq!((on(&lib, 0), lib.tune(&g, 2).shift), (Some(("Ten".into(), t - 600)), -1800));
    lib.set_shift(Some(&key(10)), "", Some(5));
    assert_eq!((on(&lib, 0), lib.tune(&g, 0).starting(t - 300).unwrap().title), (Some(("Ten".into(), t - 300)), "Ten"));
    lib.set_shift(Some(&key(10)), "", None);
    lib.set_shift(None, "News 0", None);
    lib.settings.guide_shift = 0;
    // Another name in the guide.
    lib.choose_guide(&key(12), Some("other"));
    assert_eq!((on(&lib, 2).unwrap().0.as_str(), lib.guide_choice(&key(12))), ("Other", Some("other")));
    lib.choose_guide(&key(12), None);
    assert_eq!((on(&lib, 2), lib.guide_names(&g, 0, "oth"), lib.guide_names(&g, 0, "").len()), (None, vec!["other".to_string()], 3));
    // Looking for programmes: only channels that can be seen, and the past only where it is kept.
    let found = |lib: &Library, text: &str| lib.search_guide(&g, text, t, 50).into_iter().map(|f| f.title).collect::<Vec<_>>();
    assert_eq!((found(&lib, "ten"), found(&lib, "later TEN"), found(&lib, "nothing").len()), (vec!["Ten".to_string(), "Ten later".into()], vec!["Ten later".to_string()], 0));
    lib.kept.days.insert(10, 1);
    assert_eq!(found(&lib, "ten").last().unwrap(), "Ten of the past");
    lib.own_picks().hidden.insert("News 0".into());
    lib.arrange();
    assert_eq!(found(&lib, "ten").len(), 0);
    lib.own_picks().hidden.clear();
    lib.arrange();
    programmes_among_what_was_found(&mut lib, t);
    // Reminders are told once, the next one first, and not when they are old.
    lib.toggle_reminder(0, "Ten later", t + 600);
    lib.toggle_reminder(1, "Soon", t + 30);
    lib.toggle_reminder(1, "Old", t - 5000);
    lib.toggle_reminder(1, "Never", t + 40);
    lib.toggle_reminder(1, "Never", t + 40);
    assert_eq!((lib.reminds(&key(11), t + 30), lib.take_reminder(t).unwrap().title.as_str(), lib.take_reminder(t)), (true, "Soon", None));
    // Names, volume, own categories.
    assert_eq!(lib.name_of(0), "FI: Channel 10 HD");
    lib.settings.tidy_names = true;
    assert_eq!(lib.name_of(0), "Channel 10");
    // The history keeps the provider's name, by which it follows another number.
    lib.record(Watched { key: key(11), title: "Channel 11".into(), live: true, ..Default::default() });
    assert_eq!(lib.history.entries.remove(0).title, "FI: Channel 11 HD");
    lib.set_volume_of(&key(10), 130);
    assert_eq!((lib.volume_of(&key(10)), lib.volume_of(&key(11))), (130, 100));
    assert!(lib.add_folder("  My   own ", Section::Live) && !lib.add_folder("My own", Section::Live) && !lib.add_folder(" ", Section::Live));
    lib.toggle_in_folder("My own", &key(13), "FI: Channel 13 HD");
    lib.toggle_in_folder("My own", &key(10), "FI: Channel 10 HD");
    lib.view = View::Own("My own".into());
    lib.update_rows();
    assert_eq!(lib.rows, [Row::Item(3), Row::Item(0)], "in the order they were put in");
    assert!(lib.rename_folder("My own", "Mine") && lib.view == View::Own("Mine".into()) && lib.in_folder("Mine", &key(13)));
    // The provider gives other numbers: the category, still there after a start, follows.
    lib.take(Some(data::parse_playlist(four_channels().replace("/p/1", "/p/71"))));
    lib.update_rows();
    assert_eq!(lib.rows, [Row::Item(3), Row::Item(0)]);
    assert!(Library::open().picks.0["a"].folders[0].titles[0].key == "a/live/713");
    assert_eq!(lib.volume_of("a/live/710"), 130);
    lib.remove_folder("Mine");
    assert_eq!((lib.view.clone(), lib.folders().len()), (View::All, 0));

    // New categories: hidden only if the user wants that, and never the first time.
    let more = |n: u32| data::parse_playlist(four_channels() + &format!("#EXTINF:-1 group-title=\"More {n}\",M\nhttp://h.test/live/u/p/99.ts\n"));
    let hidden = |lib: &Library| lib.playlist.groups.iter().enumerate().filter(|g| lib.hides(g.0, Section::All)).map(|g| g.1.name.clone()).collect::<Vec<_>>();
    lib.take(Some(more(1)));
    assert!(hidden(&lib).is_empty());
    lib.settings.hide_new = true;
    lib.take(Some(more(2)));
    assert_eq!(hidden(&lib), ["More 2"]);
    lib.own_picks().hidden.clear();
    lib.take(Some(more(2)));
    assert!(hidden(&lib).is_empty(), "shown again by the user it stays");

    // Private mode writes nothing down, and is off when the app opens.
    lib.private = true;
    lib.record(film("a/movie/1", 100_000));
    assert!(lib.history.entries.is_empty() && !Library::open().private);
    lib.private = false;
    lib.record(film("a/movie/1", 100_000));
    assert_eq!(Library::open().history.entries.len(), 1);

    // Locked categories: in no list and no search until the PIN is entered.
    assert!(!lib.set_pin("12") && !lib.set_pin("abcd") && lib.set_pin("2580"));
    lib.toggle_favourite(&key(10), "FI: Channel 10 HD");
    lib.history.record(film(&key(10), 100_000));
    lib.toggle_lock("News 0");
    let count = |lib: &mut Library, view: View| {
        lib.view = view;
        lib.update_rows();
        lib.rows.len()
    };
    lib.begun = Section::All;
    let all = |lib: &mut Library| [View::All, View::Group("News 0".into()), View::Favourites, View::Continue].map(|v| count(lib, v));
    assert_eq!(all(&mut lib), [5, 2, 1, 2]);
    lib.lock();
    // The film that the provider has no more may have been in there, so it waits for the PIN too.
    assert_eq!(all(&mut lib), [3, 0, 0, 0]);
    assert_eq!((found(&lib, "ten").len(), lib.is_shut("News 0"), lib.is_shut("News 1")), (0, true, false));
    assert!(!lib.unlock("1234") && lib.unlock("2580"));
    assert_eq!(all(&mut lib), [5, 2, 1, 2]);
    lib.settings.lock_app = true;
    assert!(!lib.must_unlock());
    lib.lock();
    assert!(lib.must_unlock() && lib.set_pin("") && !lib.must_unlock());
    let _ = std::fs::remove_file(store::file("guide-small-test.dat"));
}

fn a_tv_with_a_pin_and_the_past() {
    use crate::past;
    use crate::tv::{Deed, Place, Then, Tv};
    afresh();
    let account = Account { link: "http://h.test".into(), user: "u".into(), password: "p".into(), ..Account::new(Kind::Xtream) };
    let mut tv = Tv::default();
    assert!(tv.open().is_none());
    tv.use_account(account.clone(), data::parse_playlist(four_channels()));
    tv.go(Place::Live);
    let pick = |tv: &mut Tv, name: &str, row: usize| {
        let at = tv.menu().iter().position(|o| o.name.trim_start_matches("✓  ").starts_with(name)).unwrap_or_else(|| panic!("no {name} in {:?}", tv.menu()));
        tv.choose(at, row)
    };
    let sides = |tv: &Tv| tv.side().into_iter().map(|s| format!("{} {}", s.name, s.note)).collect::<Vec<_>>();
    // An own category from the menu of a channel. It comes before the others, which can still be moved.
    tv.menu_of_row(1);
    assert_eq!((pick(&mut tv, "Add to my", 1), pick(&mut tv, "New category", 1)), (Then::Menu, Then::Ask));
    assert_eq!((tv.question().digits, tv.answer("Mine", 1)), (false, Ok(Then::Lists(1))));
    assert_eq!(sides(&tv), ["All channels 4", "Mine Yours", "News 0 2", "News 1 2"]);
    tv.choose_side(1);
    assert_eq!((tv.lib.rows.len(), tv.side_at(0), tv.line(0).unwrap().title.as_str()), (1, 1, "FI: Channel 11 HD"));
    assert_eq!((tv.carry(2, true), sides(&tv)[2].as_str()), (3, "News 1 2"));
    assert_eq!(tv.carry(2, false), 2, "not above the user's own");
    assert_eq!((tv.choose_side(3), tv.side_at(0), &tv.lib.view), (0, 3, &crate::library::View::Group("News 0".into())));
    // A lock asks for a PIN first, and then does what was meant.
    let first = tv.lib.rows[0];
    let key = tv.lib.key_of(first);
    if !tv.lib.is_favourite(first) {
        tv.lib.toggle_favourite(&key, "One");
        tv.lib.arrange();
    }
    let stars = tv.lib.favourites.len();
    // The favourite channels are an entry of their own, above the categories.
    tv.menu_of_side(4);
    assert_eq!(pick(&mut tv, "Lock with a PIN", 0), Then::Ask);
    assert!(tv.question().digits && tv.answer("1", 0).is_err() && tv.answer("2580", 0).is_ok());
    assert!(tv.lib.is_locked("News 0") && !tv.is_shut());
    tv.menu_of_side(4);
    pick(&mut tv, "Lock now", 0);
    assert_eq!((sides(&tv)[0].as_str(), sides(&tv)[3].as_str()), ("All channels 2", "News 0 "));
    assert_eq!([2, 3].map(|n| tv.side()[n].lock), [crate::library::Lock::None, crate::library::Lock::Closed]);
    tv.choose_side(3);
    assert_eq!((tv.is_shut(), tv.lib.rows.len()), (true, 0));
    assert_eq!(tv.lib.favourites.len(), stars - 1, "the count would tell of a locked favourite");
    assert!(tv.lib.picks.0[&tv.lib.account.id].has(&key), "and it is still a favourite");
    // Neither the menu nor the settings lead round it.
    tv.menu_of_side(3);
    assert_eq!(pick(&mut tv, "Remove PIN lock", 0), Then::Ask);
    assert!(tv.answer("1111", 0).is_err() && tv.lib.is_locked("News 0"));
    let line = |tv: &Tv, name: &str| tv.settings().iter().position(|s| s.name.starts_with(name)).unwrap();
    let pin = line(&tv, "PIN for");
    assert_eq!((tv.change(pin), tv.lib.has_pin()), (Then::Ask, true));
    let app = line(&tv, "Ask for PIN");
    assert_eq!(tv.change(app), Then::Ask);
    tv.ask_pin();
    assert_eq!((tv.answer("2580", 0), tv.lib.rows.len(), tv.is_shut()), (Ok(Then::Lists(0)), 2, false));
    let open = tv.side().into_iter().find(|s| s.name == "News 0").unwrap();
    assert_eq!((open.note.as_str(), open.lock), ("2", crate::library::Lock::Open));
    // Leaving the app shuts it, and the list that is shown loses its titles at once.
    tv.lib.view = crate::library::View::All;
    tv.lib.update_rows();
    let before = tv.lib.rows.len();
    tv.lock();
    assert_eq!((before - tv.lib.rows.len(), tv.lib.unlock("2580")), (2, true));
    tv.lib.view = crate::library::View::Group("News 0".into());
    tv.lib.update_rows();

    // A programme of the past: from the guide, with a place to go on that is found in the history.
    let t = crate::now() / 60 * 60;
    tv.take_guide(guide_of(&[("c10", t - 7200, t - 3600, "Earlier"), ("c10", t - 600, t + 600, "Now"), ("c10", t + 600, t + 900, "Later")]));
    assert!(tv.guides());
    assert_eq!(tv.press_programme(0, t - 7200), Then::Play(0, false), "the provider does not keep it");
    tv.lib.kept.days.insert(10, 2);
    assert_eq!((tv.press_programme(0, t - 600), tv.press_programme(0, t - 7200)), (Then::Play(0, false), Then::Ready));
    // The offer comes once, is there while the channel plays, and its row and facts tell of it.
    let begins = |offers: &[crate::tv::Offer]| offers.iter().filter(|o| o.name.contains("from the beginning")).count();
    assert_eq!((begins(tv.menu_of_programme(0, t - 600)), begins(tv.menu_while_playing(0)), begins(tv.menu_of_row(1))), (1, 1, 0));
    assert!(tv.line(0).unwrap().keeps && !tv.line(1).unwrap().keeps && tv.about(0, false).facts.contains("Catch-up, 2 days"));
    assert_eq!(tv.line(1).unwrap().number, "");
    tv.lib.settings.numbers = true;
    assert_eq!(tv.line(1).unwrap().number, "2");
    tv.lib.settings.numbers = false;
    // Refused twice, it is no longer offered, until one plays.
    let tried = |start: i64| past::key(&tv.lib.key_of(crate::library::Row::Item(0)), start, start + 60).unwrap();
    let (one, two) = (tried(t - 9000), tried(t - 8000));
    tv.lib.replayed(&one, false);
    tv.lib.replayed(&two, false);
    assert_eq!((tv.lib.keeps(0), begins(tv.menu_of_programme(0, t - 600))), (0, 0));
    tv.lib.replayed(&one, true);
    assert_eq!((tv.lib.keeps(0), tv.press_programme(0, t - 7200)), (2, Then::Ready));
    let p = tv.ready().unwrap();
    assert!(!p.live && p.url.contains("/timeshift/u/p/60/") && p.length == 3_600_000 && p.from == Some(0) && p.title.ends_with(": Earlier"), "{p:?}");
    let (url, from) = tv.replay_at(&p.key, 0, 1_830_000).unwrap();
    assert!(url.contains("/30/") && from == 1_800_000, "{url} {from}");
    // A jump past the live moment ends just before it.
    let on = tv.lib.replay(0, "Now", t - 600, t + 600, 1_100_000).unwrap();
    assert!((500_000..=660_000).contains(&on.from), "{}", on.from);
    // Whole minutes only: a small jump ahead goes to the next one, and one back to the one before.
    assert_eq!((tv.replay_at(&p.key, 1_810_000, 1_840_000).unwrap().1, tv.replay_at(&p.key, 1_830_000, 1_820_000).unwrap().1), (1_860_000, 1_800_000));
    tv.record(&p.key, &p.title, false, 1_830_000, p.length);
    tv.played(&p.key, 0);
    // Without any films it is among the channels, if those watched last are shown.
    tv.lib.settings.recent = true;
    tv.go(Place::Live);
    let recent = tv.side().iter().position(|s| s.name == "Recent channels").unwrap();
    tv.choose_side(recent);
    let row = tv.row_of(&p.key).unwrap();
    let again = tv.play(row, false).unwrap();
    assert_eq!((again.key.as_str(), again.start, again.from), (p.key.as_str(), 1_825_000, Some(1_800_000)));
    assert!(past::read_key(&again.key).is_some());
    // The menu of a programme to come reminds of it.
    tv.lib.settings.recent = false;
    tv.go(Place::Live);
    tv.choose_side(4);
    tv.menu_of_programme(0, t + 600);
    pick(&mut tv, "Remind me", 0);
    assert!(tv.programme(0, t + 600).facts.contains("You will be reminded"));
    // Searching the guide leads to what can be done about each.
    tv.menu_of_row(0);
    assert_eq!((pick(&mut tv, "Search the TV guide", 0), tv.answer("nothing at all", 0).is_err(), tv.answer("later", 0)), (Then::Ask, true, Ok(Then::Menu)));
    assert_eq!((tv.menu().len(), tv.choose(0, 0), tv.menu()[0].name.as_str()), (1, Then::Menu, "Cancel reminder"));
    assert_eq!((pick(&mut tv, "Watch the channel", 0), tv.ready().unwrap().live), (Then::Ready, true));
    // The guide's times, for one channel.
    tv.menu_of_row(0);
    assert_eq!((pick(&mut tv, "Fix wrong guide times", 0), tv.menu()[0].name.as_str()), (Then::Menu, "✓  Same as its category"));
    let hour = tv.menu().iter().position(|o| matches!(o.what, Deed::Shift(_, _, Some(60)))).unwrap();
    tv.choose(hour, 0);
    assert!(tv.programmes(0, t, t + 9000).contains(&("Now".into(), t + 3000, t + 4200)));
    // Numbers are places in the list.
    assert_eq!((tv.number(1).map(|n| n.0), tv.number(0), tv.number(9)), (Some(0), None, None));
    // The credits lead to the next episode, or to their end.
    tv.take(data::parse_playlist(series(&[(1, "Alex S01E01"), (2, "Alex S01E02")])), "");
    tv.go(Place::Series);
    tv.press(0);
    let end = [("Start".to_string(), 0, 900_000), ("End credits".to_string(), 900_000, 950_000), ("After".into(), 950_000, 1_000_000)];
    tv.play(0, true).unwrap();
    assert_eq!(tv.heard(910_000, false, vec![], &end), Some((-1, true, "Next episode")));
    tv.play(1, true).unwrap();
    assert_eq!(tv.heard(910_000, false, vec![], &end), Some((950_000, true, "Skip credits")));
    let _ = std::fs::remove_file(store::file("guide-small-test.dat"));
}

/// A device with a playlist under an id of its own.
fn device(id: &str) -> crate::library::Library {
    let account = Account { id: id.into(), name: "Home".into(), link: "http://h.test".into(), user: "u".into(), password: "p".into(), kind: Kind::Xtream, ..Default::default() };
    let mut lib = crate::library::Library { account: account.clone(), part: Section::All, ..Default::default() };
    lib.settings.accounts.push(account);
    lib.take(Some(data::parse_playlist(four_channels() + &series(&[(1, "Alex S01E01"), (2, "Alex S01E02")]).replace("#EXTM3U\n", ""))));
    lib
}

fn synced(sync: &mut crate::sync::Sync, lib: &mut crate::library::Library) {
    sync.start(lib, || ());
    for _ in 0..3000 {
        sync.take(lib);
        if !sync.busy() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no end");
}

fn at(lib: &mut crate::library::Library, rest: &str, position: i64, last: i64) {
    let key = format!("{}/{rest}", lib.account.id);
    lib.history.record(Watched { last, length: 1_000_000, ..film(&key, position) });
}

fn position(lib: &crate::library::Library, rest: &str) -> Option<i64> {
    lib.history.get(&format!("{}/{rest}", lib.account.id)).map(|e| e.position)
}

/// The provider has several addresses, or a device has the playlist as a file. Nothing tells then that
/// it is the same one, so the user does.
fn one_playlist_with_two_addresses(dir: &std::path::Path) {
    use crate::sync::{Place, Sync};
    let link = |l: &str| m3u(l).who();
    assert_eq!(link("http://a.test/get.php?username=me@x.fi&password=p"), link("https://A.test:8080/get.php?username=me%40x.fi&password=other"));
    assert_eq!((link("http://a.test/get.php?username=50%&password=p"), m3u("http://a.test/get.php?username=me&password=p").old_who()), (link("http://a.test/get.php?username=50%25&password=p"), None));

    let folder = dir.join("addresses");
    std::fs::create_dir_all(&folder).unwrap();
    let now = crate::now();
    let on = |lib: &mut crate::library::Library| {
        let mut s = Sync::default();
        s.turn_on(lib, Place::Folder(folder.clone()), "a good password", false).unwrap();
        s
    };
    for joined_by_tv in [true, false] {
        let _ = std::fs::remove_file(folder.join(crate::sync::FILE));
        let (mut tv, mut pc) = (device("tv"), device("pc"));
        (pc.account.link, pc.account.name) = ("http://other.test".into(), "Mine".into());
        pc.settings.accounts = vec![pc.account.clone()];
        let title = |lib: &crate::library::Library, n: usize| lib.playlist.items().nth(n).unwrap().title.to_string();
        let first = tv.playlist.items().position(|i| i.url.ends_with("/series/u/p/1.mkv")).unwrap();
        at(&mut tv, "series/1", 300_000, now - 400);
        tv.history.entries[0].title = title(&tv, first);
        at(&mut tv, "series/2", 100_000, now - 100);
        at(&mut pc, "series/1", 600_000, now - 300);
        at(&mut pc, "series/2", 50_000, now - 500);
        tv.own_picks().toggle("tv/live/10", "Ten");
        pc.own_picks().toggle("pc/live/11", "Eleven");
        let (mut a, mut b) = (on(&mut tv), on(&mut pc));
        synced(&mut a, &mut tv);
        assert!(a.status().contains("no other device"), "{}", a.status());
        synced(&mut b, &mut pc);
        synced(&mut a, &mut tv);
        // Nothing came, and it says why.
        assert_eq!((position(&tv, "series/1"), position(&pc, "series/1")), (Some(300_000), Some(600_000)));
        assert!(a.status().contains("a playlist needs your answer") && b.status().contains("a playlist needs your answer"), "{}", a.status());
        let strange = b.strangers(&pc).to_vec();
        assert_eq!((strange.len(), strange[0].name.as_str(), strange[0].watched, strange[0].known), (1, "Home", 2, 1));
        // Said on one of them, or on both at once.
        let who = a.strangers(&tv)[0].who.clone();
        if joined_by_tv {
            a.is_the_same(&mut tv, &who);
        } else {
            b.is_the_same(&mut pc, &strange[0].who);
            a.is_the_same(&mut tv, &who);
        }
        for _ in 0..2 {
            synced(&mut a, &mut tv);
            synced(&mut b, &mut pc);
        }
        for (s, lib) in [(&mut a, &mut tv), (&mut b, &mut pc)] {
            assert_eq!((position(lib, "series/1"), position(lib, "series/2")), (Some(600_000), Some(100_000)));
            assert_eq!(lib.picks.0[&lib.account.id].favourites.len(), 2);
            assert!(s.strangers(lib).is_empty() && s.status().contains("with 1 other device"), "{}", s.status());
        }
        assert_eq!((pc.settings.accounts[0].link.as_str(), tv.settings.accounts[0].link.as_str()), ("http://other.test", "http://h.test"));
        // From then on as ever, deletions too, and with logins each keeps its own address.
        a.set_logins(true);
        b.set_logins(true);
        tv.forget("tv/series/2");
        synced(&mut a, &mut tv);
        synced(&mut b, &mut pc);
        synced(&mut a, &mut tv);
        assert_eq!((position(&pc, "series/2"), pc.settings.accounts[0].link.as_str(), tv.settings.accounts[0].link.as_str()), (None, "http://other.test", "http://h.test"));
        assert_eq!((pc.settings.accounts.len(), tv.settings.accounts.len()), (1, 1));
        let quiet = std::fs::read(folder.join(crate::sync::FILE)).unwrap();
        synced(&mut b, &mut pc);
        synced(&mut a, &mut tv);
        assert!(std::fs::read(folder.join(crate::sync::FILE)).unwrap() == quiet);
        // The address of one device becomes that of the other: nothing of what is shared counts as taken away.
        let mut late = device("late");
        late.account.link = "http://third.test".into();
        late.settings.accounts = vec![late.account.clone()];
        late.own_picks().toggle("late/live/12", "Twelve");
        let mut c = on(&mut late);
        synced(&mut c, &mut late);
        late.account.link = "http://h.test".into();
        late.settings.accounts = vec![late.account.clone()];
        synced(&mut c, &mut late);
        synced(&mut a, &mut tv);
        assert_eq!((late.picks.0["late"].favourites.len(), tv.picks.0["tv"].favourites.len(), position(&late, "series/1")), (3, 3, Some(600_000)));
    }
}

#[test]
fn restore_points_grow_old() {
    use crate::drive::Earlier;
    let start = chrono::NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
    let mut all = vec![];
    for day in 0..400u64 {
        // Not every day something is watched.
        if day % 7 == 3 {
            continue;
        }
        let today = start + chrono::Days::new(day);
        all.insert(0, Earlier { id: day.to_string(), day: today.format("%Y-%m-%d").to_string() });
        crate::sync::tidy(&mut all);
        let ages: Vec<u64> = all.iter().map(|e| day - e.id.parse::<u64>().unwrap()).collect();
        assert!(all.len() <= 11 && ages.windows(2).all(|w| w[0] < w[1]), "{ages:?}");
        assert!(ages.len() >= (day as usize * 6 / 7).min(7));
        if day > 40 {
            assert!(ages.iter().any(|a| (14..=47).contains(a)), "{day}: {ages:?}");
        }
        if day > 105 {
            assert!(ages.iter().any(|a| (74..=107).contains(a)), "{day}: {ages:?}");
        }
    }
}

/// A mistake is shared like everything else, so there is something to go back to.
/// Logins that went along are gone from everywhere once the user decides against it on any device.
fn logins_taken_back(dir: &std::path::Path) {
    use crate::sync::{FILE, Place, Sync};
    let folder = dir.join("logins");
    std::fs::create_dir_all(&folder).unwrap();
    let (mut tv, mut pc, mut a, mut b) = (device("tv"), device("pc"), Sync::default(), Sync::default());
    a.turn_on(&mut tv, Place::Folder(folder.clone()), "a good password", true).unwrap();
    synced(&mut a, &mut tv);
    b.turn_on(&mut pc, Place::Folder(folder.clone()), "a good password", true).unwrap();
    at(&mut pc, "movie/7", 100_000, crate::now());
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    let point = a.earlier()[0].1.clone();
    // What a new device would get with it.
    let has = |file: &str| {
        let mut empty = crate::library::Library { part: Section::All, ..Default::default() };
        crate::sync::restore(&mut empty, "a good password", &std::fs::read(folder.join(file)).unwrap()).unwrap();
        !empty.settings.accounts.is_empty()
    };
    assert!(has(FILE) && has(&point) && a.logins() && b.logins());
    std::fs::write(folder.join("IPanaTV before 2020-01-01.backup"), b"from another password").unwrap();
    b.set_logins(false);
    synced(&mut b, &mut pc);
    assert_eq!((b.problem(), has(FILE), has(&point), b.earlier().len()), ("", false, false, 1));
    for _ in 0..2 {
        synced(&mut a, &mut tv);
        synced(&mut b, &mut pc);
        assert!(!has(FILE) && !has(&point) && !a.logins() && !b.logins());
    }
    // The playlists themselves stay, and the point can still be gone back to.
    assert_eq!((tv.settings.accounts.len(), pc.settings.accounts.len(), a.earlier().len()), (1, 1, 1));
    // It can be turned on again.
    a.set_logins(true);
    synced(&mut a, &mut tv);
    synced(&mut b, &mut pc);
    assert!(has(FILE) && a.logins() && !b.logins());
}

fn earlier_copies(dir: &std::path::Path) {
    use crate::sync::{FILE, Place, Sync};
    let folder = dir.join("earlier");
    std::fs::create_dir_all(&folder).unwrap();
    let now = crate::now();
    let (mut tv, mut pc, mut a, mut b) = (device("tv"), device("pc"), Sync::default(), Sync::default());
    at(&mut tv, "movie/7", 100_000, now - 500);
    at(&mut tv, "series/1", 200_000, now - 400);
    tv.own_picks().toggle("tv/live/10", "Ten");
    a.turn_on(&mut tv, Place::Folder(folder.clone()), "a good password", false).unwrap();
    synced(&mut a, &mut tv);
    assert!(a.earlier().is_empty(), "nothing was there before");
    // The user's own files stay, and of the app's the newest seven days.
    std::fs::write(folder.join("IPanaTV 2020-01-01.backup"), b"mine").unwrap();
    let old = |day: usize| folder.join(format!("IPanaTV before 2020-01-{day:02}.backup"));
    (1..=9).for_each(|d| std::fs::write(old(d), b"rubbish").unwrap());
    b.turn_on(&mut pc, Place::Folder(folder.clone()), "a good password", false).unwrap();
    synced(&mut b, &mut pc);
    let all = b.earlier();
    assert_eq!((all.len(), all[0].1.contains("before 20"), all[1].0.as_str(), all[6].0.as_str()), (7, true, "Before Thu 09 Jan", "Before Sat 04 Jan"));
    assert!(!old(3).exists() && old(4).exists() && folder.join("IPanaTV 2020-01-01.backup").exists());
    // Only the first change of a day makes one.
    let copy = std::fs::read(folder.join(&all[0].1)).unwrap();
    // Deleted by mistake, and gone everywhere.
    pc.forget("pc/movie/7");
    pc.toggle_favourite("pc/live/10", "Ten");
    at(&mut pc, "series/1", 700_000, now + 1);
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    assert_eq!((position(&tv, "movie/7"), tv.picks.0["tv"].favourites.len()), (None, 0));
    assert!(std::fs::read(folder.join(&all[0].1)).unwrap() == copy && a.earlier() == all);
    let back = |s: &mut Sync, lib: &mut crate::library::Library, id: &str, exact: bool| {
        s.go_back(lib, id, exact, || ());
        for _ in 0..3000 {
            s.take(lib);
            if let Some(told) = s.told() {
                return told;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("no end")
    };
    // A copy that can't be read changes nothing.
    assert!(back(&mut a, &mut tv, &all[1].1, false).starts_with("Nothing was changed"));
    assert!(position(&tv, "movie/7").is_none());
    assert!(back(&mut a, &mut tv, &all[0].1, false).contains("What was missing is restored"));
    for _ in 0..2 {
        synced(&mut a, &mut tv);
        synced(&mut b, &mut pc);
    }
    for lib in [&tv, &pc] {
        // What was watched since stays.
        assert_eq!((position(lib, "movie/7"), position(lib, "series/1"), lib.picks.0[&lib.account.id].favourites.len()), (Some(100_000), Some(700_000), 1));
    }
    assert!(back(&mut b, &mut pc, &all[0].1, false).starts_with("Nothing was missing"));
    assert!(folder.join(FILE).exists());

    // A child watches a film to its end, starts others and changes things: all of it can be undone.
    at(&mut pc, "movie/7", 990_000, now + 2);
    at(&mut pc, "series/2", 300_000, now + 3);
    pc.settings.skip_intro = !pc.settings.skip_intro;
    pc.own_picks().toggle("pc/live/11", "Eleven");
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    assert!(tv.history.get("tv/movie/7").unwrap().done && position(&tv, "series/2").is_some());
    let skip = tv.settings.skip_intro;
    // One that can't be read changes nothing here either, and keeps nothing.
    assert!(back(&mut a, &mut tv, &all[1].1, true).starts_with("Nothing was changed"));
    std::fs::read_dir(&folder).unwrap().flatten().filter(|f| f.file_name().len() > 35).for_each(|f| std::fs::remove_file(f.path()).unwrap());
    assert!(back(&mut a, &mut tv, &all[0].1, true).contains("restored to that day"));
    for _ in 0..2 {
        synced(&mut a, &mut tv);
        synced(&mut b, &mut pc);
    }
    for lib in [&tv, &pc] {
        let id = &lib.account.id;
        assert_eq!((position(lib, "movie/7"), position(lib, "series/1"), position(lib, "series/2")), (Some(100_000), Some(200_000), None));
        assert!(!lib.history.get(&format!("{id}/movie/7")).unwrap().done && lib.settings.skip_intro != skip && lib.picks.0[id].favourites.len() == 1);
    }
    // And that can be undone as well. Watched to the end since then stays so, as ever.
    let undo = b.earlier().into_iter().find(|e| e.0.contains(':')).unwrap();
    // They are named after the second.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert!(back(&mut b, &mut pc, &undo.1, true).contains("restored to that day"));
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    assert_eq!((tv.history.get("tv/movie/7").unwrap().done, position(&tv, "series/2"), b.earlier().iter().filter(|e| e.0.contains(':')).count()), (true, Some(300_000), 2), "{:?}", b.earlier());
    // What a device did while it was away, and nobody had seen, is not taken away by that.
    at(&mut pc, "live/13", 0, now + 4);
    let first = a.earlier().last().unwrap().1.clone();
    std::fs::write(folder.join(&first), &copy).unwrap();
    back(&mut a, &mut tv, &first, true);
    synced(&mut a, &mut tv);
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    assert!(position(&pc, "live/13").is_some() && position(&tv, "live/13").is_some() && position(&tv, "series/2").is_none());
}

/// A category of the user's own is only where it was made, and none of the earlier ones gets lost.
fn categories_have_their_place() {
    use crate::library::{Library, Row, View};
    use crate::store::{Favourite, Folder};
    afresh();
    let list = "#EXTM3U\n#EXTINF:-1 group-title=\"N\",One\nhttp://h.test/live/u/p/1.ts\n#EXTINF:-1 group-title=\"F\",A Film (2020)\nhttp://h.test/movie/u/p/2.mkv\n#EXTINF:-1 group-title=\"F\",B Film (2021)\nhttp://h.test/some/where/b.mkv\n#EXTINF:-1 group-title=\"S\",A Show S01E01\nhttp://h.test/series/u/p/4.mkv\n#EXTINF:-1 group-title=\"S\",A Show S01E02\nhttp://h.test/series/u/p/5.mkv\n";
    let mut lib = Library::default();
    lib.account.id = "a".into();
    lib.playlist = data::parse_playlist(list.into());
    let keys: Vec<String> = (0..lib.playlist.len()).map(|n| lib.key_of(Row::Item(n))).collect();
    let film = keys.iter().find(|k| k.contains("/link/")).unwrap().clone();
    let title = |key: &str| Favourite { key: key.into(), title: "T".into(), added: 0 };
    // As an earlier version has left them: with titles of all kinds, with one of an address that says
    // nothing, with one that the provider has no more, and with none.
    let old = |name: &str, keys: &[&str]| Folder { name: name.into(), titles: keys.iter().map(|k| title(k)).collect(), homes: vec![] };
    lib.own_picks().folders = vec![old("Mixed", &["a/live/1", &film, "a/series/4"]), old("Films", &[&film]), old("Gone", &["a/movie/99"]), old("Empty", &[])];
    lib.take(None);
    let names = |lib: &crate::library::Library, s| lib.folders_in(s).iter().map(|f| f.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&lib, Section::Live), ["Mixed", "Empty"]);
    assert_eq!(names(&lib, Section::Movies), ["Mixed", "Films", "Gone", "Empty"]);
    assert_eq!(names(&lib, Section::Series), ["Mixed", "Empty"]);
    assert_eq!((names(&lib, Section::All).len(), lib.folders()[0].titles.len()), (4, 3));

    // The first title gives the empty one its place, and it keeps that without titles.
    lib.toggle_in_folder("Empty", "a/series/4", "T");
    lib.toggle_in_folder("Empty", "a/series/4", "T");
    assert!(names(&lib, Section::Series).contains(&"Empty".into()) && !names(&lib, Section::Live).contains(&"Empty".into()));

    // The same name in another part is another category, for whoever looks at it.
    assert!(!lib.add_folder("Films", Section::Movies) && lib.add_folder("Films", Section::Series));
    lib.settings.section = Section::Series;
    lib.toggle_in_folder("Films", "a/series/5", "T");
    assert!(lib.rename_folder("Films", "Shows"));
    assert_eq!(names(&lib, Section::Series), ["Mixed", "Shows", "Empty"]);
    assert!(names(&lib, Section::Movies).contains(&"Films".into()) && lib.in_folder("Films", &film) && !lib.in_folder("Films", "a/series/5") && lib.in_folder("Shows", "a/series/5"));
    // Under a name that is there in another part already, both keep what they have.
    lib.view = View::Own("Shows".into());
    assert!(lib.rename_folder("Shows", "Gone") && lib.view == View::Own("Gone".into()));
    assert!(lib.in_folder("Gone", "a/movie/99") && lib.in_folder("Gone", "a/series/5"));
    lib.update_rows();
    assert_eq!(lib.rows, [Row::Item(keys.iter().position(|k| k == "a/series/5").unwrap())]);
    // Deleting one leaves the other alone.
    lib.remove_folder("Gone");
    lib.remove_folder("Mixed");
    assert!(!lib.has_folder("Gone", Section::Series) && lib.has_folder("Gone", Section::Movies) && lib.in_folder("Gone", "a/movie/99"));
    assert!(lib.in_folder("Mixed", "a/live/1") && lib.in_folder("Mixed", &film) && !lib.in_folder("Mixed", "a/series/4"));
    assert_eq!(names(&lib, Section::Series), ["Empty"]);
    // All of it is still so after a start.
    assert_eq!(Library::open().picks.0["a"].folders, lib.folders());
}

fn devices_share_what_was_done(dir: &std::path::Path) {
    use crate::sync::{self, FILE, Place, Sync};
    afresh();
    let folder = dir.join("shared");
    std::fs::create_dir_all(&folder).unwrap();
    let now = crate::now();
    let (mut tv, mut pc) = (device("tv"), device("pc"));
    at(&mut tv, "movie/7", 100_000, now - 500);
    at(&mut tv, "series/1", 300_000, now - 400);
    at(&mut pc, "series/1", 600_000, now - 300);
    at(&mut pc, "series/2", 200_000, now - 200);
    tv.own_picks().toggle("tv/live/10", "Ten");
    pc.own_picks().toggle("pc/live/11", "Eleven");
    pc.add_folder("Mine", Section::Live);
    pc.toggle_in_folder("Mine", "pc/live/12", "Twelve");
    pc.set_shift(Some("pc/live/12"), "", Some(60));
    let (mut a, mut b) = (Sync::default(), Sync::default());
    assert!(a.turn_on(&mut tv, Place::Folder(folder.clone()), "short", false).is_err());
    assert!(a.turn_on(&mut tv, Place::Folder(dir.join("nowhere")), "a good password", false).is_err());
    a.turn_on(&mut tv, Place::Folder(folder.clone()), "a good password", false).unwrap();
    b.turn_on(&mut pc, Place::Folder(folder.clone()), "a good password", false).unwrap();
    synced(&mut a, &mut tv);
    assert_eq!(a.problem(), "");
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    // Both have everything now, each under its own id, and the later position counts.
    for lib in [&tv, &pc] {
        assert_eq!(["movie/7", "series/1", "series/2"].map(|k| position(lib, k)), [Some(100_000), Some(600_000), Some(200_000)]);
        assert!(lib.history.entries.windows(2).all(|w| w[0].last >= w[1].last));
        let (id, p) = (&lib.account.id, &lib.picks.0[&lib.account.id]);
        assert_eq!(p.favourites.len(), 2);
        assert!(p.has(&format!("{id}/live/10")) && p.has(&format!("{id}/live/11")) && lib.in_folder("Mine", &format!("{id}/live/12")));
        assert_eq!(lib.shift_of(Some(&format!("{id}/live/12")), ""), Some(60));
    }
    // An empty category knows where it belongs, and goes from that part alone.
    pc.settings.section = Section::Series;
    pc.add_folder("Mine", Section::Series);
    pc.add_folder("Empty", Section::Movies);
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    let names = |lib: &crate::library::Library, s| lib.folders_in(s).iter().map(|f| f.name.clone()).collect::<Vec<_>>();
    assert_eq!([Section::Live, Section::Movies, Section::Series].map(|s| names(&tv, s)), [vec!["Mine"], vec!["Empty"], vec!["Mine"]]);
    for f in &mut pc.own_picks().folders {
        f.homes.retain(|h| *h != Section::Series);
    }
    pc.save_picks();
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    assert_eq!([Section::Live, Section::Movies, Section::Series].map(|s| names(&tv, s)), [vec!["Mine"], vec!["Empty"], vec![]]);
    assert!(tv.in_folder("Mine", "tv/live/12"));
    // Nothing readable is in the file.
    let bytes = std::fs::read(folder.join(FILE)).unwrap();
    assert!(!bytes.windows(4).any(|w| w == b"Alex" || w == b"live" || w == b"Mine"));
    // With nothing new nothing is written, so that devices don't keep each other busy.
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    let quiet = std::fs::read(folder.join(FILE)).unwrap();
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    assert!(std::fs::read(folder.join(FILE)).unwrap() == quiet);

    // Deleted on one device it goes on the other, also if that one was away meanwhile.
    tv.forget("tv/movie/7");
    tv.toggle_favourite("tv/live/11", "Eleven");
    tv.settings.skip_intro = !tv.settings.skip_intro;
    let intro = tv.settings.skip_intro;
    // How it looks belongs to each device.
    (pc.settings.background, pc.settings.accent) = ([1, 2, 3], [4, 5, 6]);
    (tv.settings.background, tv.settings.accent) = ([7, 8, 9], [10, 11, 12]);
    synced(&mut a, &mut tv);
    at(&mut pc, "live/13", 0, now);
    pc.settings.next_episode = true;
    synced(&mut b, &mut pc);
    assert_eq!((position(&pc, "movie/7"), pc.picks.0["pc"].favourites.len(), pc.settings.skip_intro), (None, 1, intro));
    assert_eq!((pc.settings.background, tv.settings.background, pc.settings.accent, tv.settings.accent), ([1, 2, 3], [7, 8, 9], [4, 5, 6], [10, 11, 12]));
    assert!(position(&pc, "live/13").is_some() && position(&tv, "movie/7").is_none());
    synced(&mut a, &mut tv);
    assert!(position(&tv, "live/13").is_some() && position(&tv, "movie/7").is_none());
    // Watched to the end on one device stays so.
    at(&mut tv, "series/1", 990_000, now + 1);
    synced(&mut a, &mut tv);
    synced(&mut b, &mut pc);
    assert!(pc.history.get("pc/series/1").unwrap().done);

    // The history is lost on a device, or its favourites or settings: all of it comes back, and nothing
    // of that reaches the other device.
    let (seen, own) = (tv.history.entries.len(), tv.picks.0["tv"].favourites.len());
    tv.history.entries.clear();
    tv.picks.0.clear();
    tv.settings = store::Settings { accounts: tv.settings.accounts.clone(), ..Default::default() };
    synced(&mut a, &mut tv);
    assert_eq!((tv.history.entries.len(), tv.picks.0["tv"].favourites.len(), tv.settings.next_episode, tv.settings.skip_intro), (seen, own, true, intro));
    synced(&mut b, &mut pc);
    assert_eq!((pc.history.entries.len(), pc.picks.0["pc"].favourites.len(), pc.settings.next_episode), (seen, own, true));
    // Taking the last favourite away is a choice, though.
    tv.toggle_favourite("tv/live/10", "Ten");
    synced(&mut a, &mut tv);
    synced(&mut b, &mut pc);
    assert_eq!((tv.picks.0["tv"].favourites.len(), pc.picks.0["pc"].favourites.len()), (0, 0));

    // A new device that knows nothing gets everything, and takes nothing away.
    let mut new = device("new");
    let mut c = Sync::default();
    c.turn_on(&mut new, Place::Folder(folder.clone()), "a good password", false).unwrap();
    synced(&mut c, &mut new);
    synced(&mut b, &mut pc);
    assert_eq!((new.history.entries.len(), pc.history.entries.len(), new.settings.next_episode), (seen, seen, true));
    // The shared file is gone, or another one replaced it: it is made again.
    std::fs::remove_file(folder.join(FILE)).unwrap();
    synced(&mut a, &mut tv);
    assert_eq!((a.problem(), folder.join(FILE).exists()), ("", true));
    // A copy that a cloud program made of two writers is read too, and one that nobody can read does no harm.
    // It was watched after it had been deleted elsewhere, and times count in seconds.
    std::thread::sleep(std::time::Duration::from_secs(3));
    let mut lone = device("lone");
    at(&mut lone, "movie/7", 555_000, crate::now());
    let other = dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let mut d = Sync::default();
    d.turn_on(&mut lone, Place::Folder(other.clone()), "a good password", false).unwrap();
    synced(&mut d, &mut lone);
    std::fs::copy(other.join(FILE), folder.join("IPanaTV (copy).sync")).unwrap();
    std::fs::write(folder.join("IPanaTV 2.sync"), b"rubbish").unwrap();
    synced(&mut a, &mut tv);
    assert_eq!((a.problem(), position(&tv, "movie/7")), ("", Some(555_000)));

    // Another password, or a damaged file: it says so, changes nothing and overwrites nothing.
    let before = std::fs::read(folder.join(FILE)).unwrap();
    let mut wrong = device("wrong");
    at(&mut wrong, "movie/7", 1, now);
    let mut e = Sync::default();
    e.turn_on(&mut wrong, Place::Folder(folder.clone()), "another password", false).unwrap();
    synced(&mut e, &mut wrong);
    assert!(e.problem().contains("password") && std::fs::read(folder.join(FILE)).unwrap() == before && wrong.history.entries.len() == 1);
    std::fs::write(folder.join(FILE), &before[..before.len() / 2]).unwrap();
    synced(&mut a, &mut tv);
    assert!(!a.problem().is_empty() && std::fs::read(folder.join(FILE)).unwrap().len() == before.len() / 2 && tv.history.entries.len() == seen + 1);
    // Forgotten passwords: a device begins anew with what it knows.
    a.begin_anew("quite another one").unwrap();
    synced(&mut a, &mut tv);
    synced(&mut b, &mut pc);
    assert!(a.problem().is_empty() && b.problem().contains("password"));
    b.turn_on(&mut pc, Place::Folder(folder.clone()), "quite another one", false).unwrap();
    synced(&mut b, &mut pc);
    assert_eq!((b.problem(), position(&pc, "movie/7")), ("", Some(555_000)));
    // What was done just before the end is shared too.
    at(&mut pc, "series/2", 777_000, now + 3);
    b.last_call(&mut pc, std::time::Duration::from_secs(20));
    synced(&mut a, &mut tv);
    assert_eq!(position(&tv, "series/2"), Some(777_000));

    // Playlists go along only if the user wants that, and one that was removed does not come back.
    let bare = || crate::library::Library { part: Section::All, ..Default::default() };
    let (mut empty, mut f) = (bare(), Sync::default());
    f.turn_on(&mut empty, Place::Folder(folder.clone()), "quite another one", true).unwrap();
    synced(&mut f, &mut empty);
    assert!(empty.settings.accounts.is_empty());
    a.set_logins(true);
    synced(&mut a, &mut tv);
    synced(&mut f, &mut empty);
    assert_eq!((empty.settings.accounts.len(), empty.settings.accounts[0].password.as_str()), (1, "p"));
    let id = empty.settings.accounts[0].id.clone();
    assert!(id != "tv" && empty.history.get(&format!("{id}/series/2")).is_some());
    // The settings are lost with the playlists in them: those come back.
    empty.settings = Default::default();
    synced(&mut f, &mut empty);
    assert_eq!(empty.settings.accounts.len(), 1);
    let id = empty.settings.accounts[0].id.clone();
    empty.remove_account(&id);
    synced(&mut f, &mut empty);
    synced(&mut f, &mut empty);
    assert!(empty.settings.accounts.is_empty() && tv.settings.accounts.len() == 1);
    a.set_logins(false);
    synced(&mut a, &mut tv);

    // A backup: it brings back what is missing, and leaves what was watched since.
    let saved = sync::backup(&tv, "for the backup", true).unwrap();
    assert!(sync::backup(&tv, "short", true).is_err() && !saved.windows(6).any(|w| w == b"h.test"));
    at(&mut tv, "series/2", 888_000, now + 50);
    at(&mut tv, "movie/7", 990_000, now + 51);
    tv.forget("tv/movie/7");
    at(&mut tv, "live/10", 0, now + 52);
    let (change, missing) = sync::restore(&mut tv, "for the backup", &saved).unwrap();
    assert!(change.lists && !change.accounts && missing.is_empty());
    assert_eq!((position(&tv, "series/2"), position(&tv, "movie/7"), position(&tv, "live/10")), (Some(888_000), Some(555_000), Some(0)));
    let mut empty = bare();
    let (change, _) = sync::restore(&mut empty, "for the backup", &saved).unwrap();
    assert!(change.accounts && empty.settings.accounts.len() == 1 && !empty.history.entries.is_empty());
    // Without logins it names the playlist that has to be added first.
    let bare_file = sync::backup(&tv, "for the backup", false).unwrap();
    let mut empty = bare();
    assert_eq!(sync::restore(&mut empty, "for the backup", &bare_file).unwrap().1, ["Home"]);
    for bad in [&b"rubbish"[..], b"", &saved[..saved.len() - 1]] {
        assert!(sync::restore(&mut empty, "for the backup", bad).is_err());
    }
    assert!(sync::restore(&mut empty, "not that one", &saved).is_err() && empty.history.entries.is_empty());
    one_playlist_with_two_addresses(dir);
    earlier_copies(dir);
    logins_taken_back(dir);
    // Off again: the file stays for the others.
    a.turn_off(&mut tv);
    assert!(!a.on() && !tv.sharing && folder.join(FILE).exists() && !tv.history.entries.is_empty());
}

/// A made-up Google with one user's files of the app: signing in, and files by their id.
fn google() -> (String, Arc<std::sync::Mutex<Vec<(String, Vec<u8>)>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let files = Arc::new(std::sync::Mutex::new(vec![]));
    let kept: Arc<std::sync::Mutex<Vec<(String, Vec<u8>)>>> = files.clone();
    std::thread::spawn(move || {
        let (mut asked, mut made) = (0, 0);
        for s in l.incoming() {
            let mut s = s.unwrap();
            let (mut head, mut b) = (vec![], [0; 1]);
            while !head.ends_with(b"\r\n\r\n") && s.read(&mut b).unwrap_or(0) > 0 {
                head.push(b[0]);
            }
            let head = String::from_utf8(head).unwrap();
            let length = head.to_lowercase().split("content-length: ").nth(1).and_then(|r| r.split('\r').next()?.parse().ok()).unwrap_or(0);
            let mut body = vec![0; length];
            s.read_exact(&mut body).unwrap();
            let text = String::from_utf8_lossy(&body).into_owned();
            let mut first = head.split(' ');
            let (method, path) = (first.next().unwrap(), first.next().unwrap());
            let signed = head.contains("Bearer for-now");
            let id = path.split('?').next().unwrap().rsplit('/').next().unwrap().to_string();
            let mut files = kept.lock().unwrap();
            let (code, answer): (u16, Vec<u8>) = match (method, path) {
                (_, "/device/code") if text.contains("client_id=test-id") && text.contains("drive.file") => (200, br#"{"device_code":"d","user_code":"ABCD-EFGH","verification_url":"https://www.google.com/device","expires_in":60,"interval":1}"#.to_vec()),
                (_, "/token") if text.contains("device_code=d") => {
                    asked += 1;
                    if asked < 2 { (428, br#"{"error":"authorization_pending"}"#.to_vec()) } else { (200, br#"{"access_token":"for-now","refresh_token":"lasting"}"#.to_vec()) }
                }
                (_, "/token") if text.contains("refresh_token=lasting") => (200, br#"{"access_token":"for-now"}"#.to_vec()),
                (_, "/token") => (400, br#"{"error":"invalid_grant"}"#.to_vec()),
                _ if !signed => (401, vec![]),
                ("GET", p) if p.contains("spaces=drive") && p.contains("appProperties") => (200, format!("{{\"files\":[{}]}}", files.iter().map(|f| format!("{{\"id\":\"{}\",\"appProperties\":{{\"day\":\"{}\"}}}}", f.0, f.0.strip_prefix("day").unwrap_or(""))).collect::<Vec<_>>().join(",")).into_bytes()),
                ("GET", _) => files.iter().find(|f| f.0 == id).map_or((404, vec![]), |f| (200, f.1.clone())),
                ("POST", _) if text.contains("\"appProperties\":{\"kind\":") => {
                    made += 1;
                    let mark = b"application/octet-stream\r\n\r\n";
                    let from = body.windows(mark.len()).position(|w| w == mark).unwrap() + mark.len();
                    let end = body.windows(6).rposition(|w| w == b"\r\n--ip").unwrap();
                    let id = text.split_once("\"day\":\"").map_or(format!("file{made}"), |(_, d)| format!("day{}", &d[..10]));
                    files.push((id, body[from..end].to_vec()));
                    (200, b"{}".to_vec())
                }
                ("PATCH", _) => files.iter_mut().find(|f| f.0 == id).map_or((404, vec![]), |f| {
                    f.1 = body.clone();
                    (200, b"{}".to_vec())
                }),
                ("DELETE", _) => {
                    files.retain(|f| f.0 != id);
                    (204, vec![])
                }
                _ => (400, vec![]),
            };
            let _ = s.write_all(format!("HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", answer.len()).as_bytes()).and_then(|_| s.write_all(&answer));
        }
    });
    (url, files)
}

fn a_drive_between_devices() {
    use crate::drive::{SIGN_IN, Step, tests::HOST};
    use crate::sync::{Place, Sync};
    afresh();
    let (host, files) = google();
    let _ = HOST.set(host);
    let now = crate::now();
    let sign_in = |s: &mut Sync| {
        s.sign_in(|| ());
        let mut code = String::new();
        for _ in 0..500 {
            // Looking whether it is open must not take its end away, or nobody asks for the password.
            assert!(s.is_signing() && s.is_signing());
            match s.signing() {
                Some(Step::Done(_)) => return code,
                Some(Step::Code { code: c, link, .. }) => {
                    assert_eq!(link, "https://www.google.com/device");
                    code = c;
                }
                Some(Step::Failed(e)) => panic!("{e}"),
                _ => {}
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("no sign-in")
    };
    let (mut tv, mut pc, mut a, mut b) = (device("tv"), device("pc"), Sync::default(), Sync::default());
    assert!(a.turn_on(&mut tv, Place::Drive, "a good password", false).is_err(), "not signed in");
    assert_eq!(sign_in(&mut a), "ABCD-EFGH");
    sign_in(&mut b);
    at(&mut tv, "movie/7", 100_000, now - 5);
    at(&mut pc, "series/1", 200_000, now - 4);
    a.turn_on(&mut tv, Place::Drive, "a good password", false).unwrap();
    b.turn_on(&mut pc, Place::Drive, "a good password", false).unwrap();
    synced(&mut a, &mut tv);
    assert_eq!((a.problem(), files.lock().unwrap().len()), ("", 1));
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    assert_eq!((position(&tv, "series/1"), position(&pc, "movie/7"), files.lock().unwrap().iter().filter(|f| f.0.starts_with("file")).count()), (Some(200_000), Some(100_000), 1));
    // On a TV the whole way, by its questions. No playlist goes along unless the user turns that on.
    let mut third = crate::tv::Tv::default();
    third.lib = device("third");
    third.ask_sync();
    assert!(third.answer("short", 0).is_err());
    assert_eq!(third.answer("a good password", 0), Ok(crate::tv::Then::SignIn));
    while !matches!(third.signing(), Some(Step::Done(_))) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(third.sync.on() && !third.sync.logins());
    synced(&mut third.sync, &mut third.lib);
    assert_eq!((third.sync.problem(), position(&third.lib, "series/1")), ("", Some(200_000)));
    // A phone may close the app while the user is on Google's page. The sign-in then goes on by itself.
    let mut fourth = crate::tv::Tv::default();
    fourth.lib = device("fourth");
    fourth.ask_sync();
    fourth.answer("a good password", 0).unwrap();
    while !matches!(fourth.signing(), Some(Step::Code { .. })) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(fourth);
    let mut fourth = crate::tv::Tv::default();
    fourth.open();
    assert!(fourth.is_resumed() && !fourth.sync.on());
    for _ in 0..500 {
        fourth.share(|| ());
        std::thread::sleep(std::time::Duration::from_millis(20));
        if fourth.sync.on() {
            break;
        }
    }
    assert!(fourth.sync.on() && !fourth.is_resumed());
    // Its first exchange goes on without it otherwise, and may write while the others do below.
    while fourth.sync.busy() {
        fourth.sync.take(&mut fourth.lib);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    fourth = Default::default();
    fourth.open();
    assert!(fourth.sync.on() && !fourth.is_resumed(), "it begins again");
    // One that was given up is forgotten.
    fourth.sync.sign_in(|| ());
    fourth.stop_signing();
    assert!(!Sync::load().is_signing());
    // Two devices that began at the same moment have made two files: one is left, with all of it.
    let copy = files.lock().unwrap()[0].1.clone();
    files.lock().unwrap().insert(0, ("early".into(), copy));
    at(&mut tv, "series/2", 300_000, now);
    synced(&mut a, &mut tv);
    synced(&mut b, &mut pc);
    assert_eq!((files.lock().unwrap().iter().filter(|f| !f.0.starts_with("day")).count(), position(&pc, "series/2")), (1, Some(300_000)));
    assert!(!files.lock().unwrap()[0].1.windows(4).any(|w| w == b"live"));
    // A device that has read before another one wrote, and writes after it, puts back a file without the newest.
    // The one that knows it brings it there again, though it has sent it once.
    let before = files.lock().unwrap()[0].1.clone();
    at(&mut tv, "series/3", 400_000, now + 1);
    synced(&mut a, &mut tv);
    files.lock().unwrap()[0].1 = before;
    synced(&mut b, &mut pc);
    assert_eq!(position(&pc, "series/3"), None);
    synced(&mut a, &mut tv);
    synced(&mut b, &mut pc);
    assert_eq!((position(&tv, "series/3"), position(&pc, "series/3")), (Some(400_000), Some(400_000)));
    // Logins that are taken back leave no changed file, of which Google would keep the old contents.
    b.set_logins(true);
    synced(&mut b, &mut pc);
    let ids = || files.lock().unwrap().iter().map(|f| f.0.clone()).collect::<Vec<_>>();
    let before = ids();
    b.set_logins(false);
    synced(&mut b, &mut pc);
    let after = ids();
    assert_eq!((b.problem(), after.len(), after.iter().any(|f| f.starts_with("file") && before.contains(f))), ("", before.len(), false));
    // Restore points in the Drive.
    let point = b.earlier()[0].1.clone();
    pc.forget("pc/series/2");
    b.go_back(&mut pc, &point, false, || ());
    for _ in 0..500 {
        b.take(&mut pc);
        if let Some(told) = b.told() {
            assert!(!told.starts_with("Nothing was changed"), "{told}");
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // A new device without a playlist gets everything from there.
    let look = |new: &mut crate::tv::Tv| {
        if new.get_shared() {
            while !matches!(new.signing(), Some(Step::Done(_))) {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        for _ in 0..500 {
            if let Some(found) = new.looked() {
                return found;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("nothing was told")
    };
    let empty = crate::tv::Tv::default;
    let mut new = empty();
    assert_eq!((look(&mut new), new.is_getting()), (Ok(()), true));
    assert_eq!((new.locks("a good password").len(), new.locks("another one").len()), (0, 1), "one is known in this process");
    assert!(new.answer("another one", 0).unwrap_err().starts_with("Wrong password") && !new.sync.on());
    // The logins were taken back before.
    assert_eq!(new.answer("a good password", 0), Err(crate::sync::NOT_ALONG.into()));
    assert!(!new.sync.on() && new.lib.settings.accounts.is_empty());
    // The user turns them on there, and answers once more.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    b.set_logins(true);
    synced(&mut b, &mut pc);
    assert_eq!(new.answer("a good password", 0), Ok(crate::tv::Then::Begin));
    let has = &new.lib.settings.accounts;
    assert_eq!((has.len(), has[0].user.as_str(), has[0].password.as_str()), (1, "u", "p"));
    assert!(new.sync.on() && new.sync.logins() && !new.is_getting());
    // It is saved, and the history comes along.
    new = Default::default();
    assert!(new.open().is_some() && new.sync.on());
    synced(&mut new.sync, &mut new.lib);
    assert_eq!((new.sync.problem(), position(&new.lib, "series/1")), ("", Some(200_000)));
    // Nothing is there, as with the wrong Google account: it says so, and lets the user choose another.
    let kept = std::mem::take(&mut *files.lock().unwrap());
    new = empty();
    assert!(look(&mut new).unwrap_err().starts_with("There is no IPanaTV sync") && !new.sync.signed_in() && !new.is_getting());
    assert!(files.lock().unwrap().is_empty(), "something was written");
    *files.lock().unwrap() = kept;
    // The app is closed while the user is on Google's page: the same page comes again.
    new = empty();
    assert!(new.get_shared());
    while !matches!(new.signing(), Some(Step::Code { .. })) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(new);
    new = Default::default();
    new.open();
    assert!(new.is_getting() && new.sync.is_signing() && !new.is_resumed());
    new.stop_signing();
    assert!(!new.is_getting() && !Sync::load().is_signing());
    b.turn_on(&mut pc, Place::Drive, "a good password", false).unwrap();
    // Opened again it is still on. Without access it says so, and nothing is lost.
    let mut again = Sync::load();
    assert!(again.on() && again.signed_in());
    a.turn_off(&mut tv);
    assert!(!a.signed_in() && !Sync::load().on());
    again = Sync::default();
    assert!(again.turn_on(&mut tv, Place::Drive, "a good password", false).is_err());
    assert!(!SIGN_IN.is_empty());
}

#[test]
fn details_of_a_stream() {
    let d = media::Details { video: "h264".into(), width: 1920, height: 1080, frames: 50.0, audio: "a52 ".into(), channels: 6, rate: 48_000 };
    assert_eq!(d.text(750_000.0), "1920 × 1080, 50 fps, H.264  ·  Dolby Digital 5.1  ·  6.0 Mbit/s");
    let d = media::Details { video: "video/hevc".into(), frames: 23.976, audio: "audio/new".into(), channels: 2, ..Default::default() };
    assert_eq!((d.text(0.0).as_str(), media::Details::default().text(0.0)), ("23.98 fps, HEVC  ·  NEW stereo", String::new()));
}

#[test]
fn new_events_are_told_once() {
    use crate::events::{Met, news};
    use crate::store::Follow;
    use crate::{now, when};
    let (reds, golf) = (Follow::new("reds", ""), Follow::new("golf", ""));
    let found = |all: &[(&str, &Follow)]| all.iter().map(|(n, f)| (n.to_string(), vec![(*f).clone()])).collect::<Vec<_>>();
    let (mut met, t) = (Met::default(), now());
    let at = |s: i64| when(t + s, "%Y-%m-%d %H:%M");
    let none: Vec<String> = vec![];
    // What is there when it is followed is no news, and neither is the same list again.
    let first = found(&[("Reds v Blues", &reds)]);
    assert_eq!((met.meet(&[reds.clone()], &first, t), met.meet(&[reds.clone()], &first, t + 60)), (none.clone(), none.clone()));
    let kept = met.clone();
    met.meet(&[reds.clone()], &first, t + 120);
    assert_eq!(met, kept, "it would be written each time for nothing");
    // The same channel under another name is a new event. One that is long over is not.
    let (next, over) = (format!("Reds v Greens {}", at(7200)), format!("Reds v Old {}", at(-9 * 3600)));
    assert_eq!(met.meet(&[reds.clone()], &found(&[(&next, &reds), (&over, &reds)]), t + 200), [next.clone()]);
    // It goes for a moment and comes back, and something else is followed too.
    assert_eq!(met.meet(&[reds.clone()], &[], t + 300), none);
    let both = [reds.clone(), golf.clone()];
    assert_eq!(met.meet(&both, &found(&[(&next, &reds), ("Golf Open", &golf)]), t + 400), none);
    assert_eq!(met.meet(&both, &found(&[("Golf Masters", &golf), ("Reds v Pinks", &reds)]), t + 500), ["Golf Masters", "Reds v Pinks"]);
    // Forgotten after two weeks.
    met.meet(&both, &[], t + 15 * 86_400);
    assert!(met.names.is_empty());
    let names = |n: usize| ["A", "B", "C", "D"][..n].iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!([0, 1, 2, 4].map(|n| news(&names(n))), ["", "New in what you follow: A", "2 new in what you follow: A, and B", "4 new in what you follow: A, B, and 2 more"]);
}

#[test]
fn catch_up_only_where_there_is_some() {
    use crate::past::{self, Kept};
    let list = data::parse_playlist("#EXTM3U\n\
#EXTINF:-1 catchup=\"xc\" catchup-days=\"7\",A\nhttp://h.test/live/u/p/1.ts\n\
#EXTINF:-1 timeshift=\"7\",B\nhttp://h.test/live/u/p/2.ts\n\
#EXTINF:-1 catchup=\"none\",C\nhttp://h.test/live/u/p/3.ts\n\
#EXTINF:-1 catchup=\"shift\" catchup-days=\"2\",D\nhttp://h.test/live/u/p/4.ts\n\
#EXTINF:-1 tvg-timeshift=\"2\",E\nhttp://h.test/live/u/p/5.ts\n\
#EXTINF:-1,F\nhttp://h.test/live/u/p/6.ts\n\
#EXTINF:-1,G\nhttp://h.test/live/u/p/7.ts\n".into());
    let login = Account { id: "a".into(), ..xtream("http://h.test:80") };
    let plain = Account { id: "a".into(), kind: crate::accounts::Kind::M3u, link: "http://h.test/list.m3u".into(), ..Default::default() };
    let days = |account: &Account, kept: &Kept| (0..7).map(|n| past::days(&list, account, kept, n)).collect::<Vec<_>>();
    // The playlist is believed only as long as the provider's own list is not there, and never
    // where there is no way to ask for a programme.
    let mut kept = Kept::default();
    assert_eq!(days(&login, &kept), [7, 7, 0, 2, 0, 0, 0]);
    assert_eq!(days(&plain, &kept), [0, 0, 0, 2, 0, 0, 0]);
    // Kept for 0 days is not kept.
    kept.read(br#"[{"stream_id":1,"tv_archive":1,"tv_archive_duration":3},{"stream_id":2,"tv_archive":0},{"stream_id":6,"tv_archive":1,"tv_archive_duration":"0"},{"stream_id":7,"tv_archive":"1"}]"#);
    assert_eq!(days(&login, &kept), [3, 0, 0, 2, 0, 0, 1]);

    // One programme that is refused can have other reasons, two of them tell something, for a week.
    let (channel, t, week) = ("a/live/1", 1_798_460_000, 7 * 86_400);
    kept.tried(channel, 100, false, t);
    kept.tried(channel, 100, false, t + 5);
    assert!(!kept.is_refused(channel, t + 5));
    kept.tried(channel, 200, false, t + 9);
    assert!(kept.is_refused(channel, t + 9) && !kept.is_refused(channel, t + 9 + week) && !kept.is_refused("a/live/2", t));
    assert!(kept.tried(channel, 100, true, t + 10) && !kept.is_refused(channel, t + 10));

    // Where one is, and how far it goes while it is still on.
    let day = |s: i64| crate::when(s, "%H:%M");
    let key = past::key(channel, t - 3600, t + 600).unwrap();
    let a = past::aired(&key, 600_000, t).unwrap();
    assert!(a.note.contains(&day(t - 3000)) && a.note.ends_with(", 50 min behind live"), "{}", a.note);
    assert_eq!((a.most, a.channel.as_str()), ((3600 - past::EDGE) * 1000, channel));
    let key = past::key(channel, t - 90_000, t - 86_400).unwrap();
    let a = past::aired(&key, 0, t).unwrap();
    assert!(a.most == 3_600_000 && !a.note.contains("behind") && a.note.contains(&crate::when(t - 90_000, "%A at %H:%M")), "{}", a.note);
    assert!(past::aired(channel, 0, t).is_none());
}

/// The quick way to read the line about a title gives the same as looking for each part on its own.
#[test]
fn unusual_lines_about_titles() {
    let list = |info: &str| data::parse_playlist(format!("#EXTM3U\n{info}\nhttp://example.com/live/1.ts\n"));
    for (info, title, id, logo, group) in [
        ("#EXTINF:-1 tvg-id=\"a.fi\" tvg-name=\"One, two\" tvg-logo=\"http://example.com/a.png\" group-title=\"News, all\",One, two", "One, two", "a.fi", "http://example.com/a.png", "News, all"),
        ("#EXTINF:-1 group-title=\" Films \" tvg-id=\"\",  Spaces  ", "Spaces", "", "", "Films"),
        ("#EXTINF:-1,Nothing else", "Nothing else", "", "", "(no category)"),
        ("#EXTINF:-1 tvg-id=\"x\" group-title=\"G\",The \"big\" one, again", "The \"big\" one, again", "x", "", "G"),
        ("#EXTINF:-1, tvg-id=\"late\" group-title=\"G\",Name", "tvg-id=\"late\" group-title=\"G\",Name", "late", "", "G"),
        ("#EXTINF:-1 tvg-id=\"first\" tvg-id=\"second\" group-title=\"Å & ö\",Ärla", "Ärla", "first", "", "Å & ö"),
        ("#EXTINF:-1 tvg-id=\"open group-title=\"G\",Name", "Name", "open group-title=", "", "G"),
    ] {
        let list = list(info);
        let i = list.item(0);
        assert_eq!((i.title, i.guide_id, i.logo, list.groups[i.group].name.as_str()), (title, id, logo, group), "{info}");
    }
}

/// Opening with the index must give exactly what reading the playlist gives, and a damaged one nothing.
#[test]
fn what_a_playlist_becomes() {
    let text = format!("#EXTM3U url-tvg=\"http://example.com/g.xml\"\n{}", [
        ("tvg-id=\"a\" tvg-logo=\"http://example.com/a.png\" group-title=\"News &amp; more\" catchup=\"append\" catchup-days=\"3\" catchup-source=\"?utc={utc}\"", "Ärla HD", "live/u/p/1.ts"),
        ("group-title=\"Films\"", "Made up (2011)", "movie/u/p/2.mkv"),
        ("group-title=\"Shows\"", "Harbour S01 E02", "series/u/p/3.mkv"),
        ("group-title=\"Shows\"", "Harbour S01E01", "series/u/p/4.mp4"),
        ("tvg-name=\"Lighthouse S02 E03\" group-title=\"Shows\"", "S02 E03", "series/u/p/5.mkv"),
        ("group-title=\"Shows\"", "Mill", "series/u/p/0.mp4#series=12,1700000000"),
        ("", "", "live/u/p/6.ts"),
    ].map(|(about, title, end)| format!("#EXTINF:-1 {about},{title}\nhttp://example.com/{end}\n")).concat());
    let list = data::parse_playlist(text.clone());
    let index = list.index(b"this file");
    let again = data::Playlist::by_index(text.clone(), b"this file", &index).ok().unwrap();
    assert_eq!(again.index(b"this file"), index);
    assert_eq!((again.len(), again.text(), again.shows.len()), (7, list.text(), 3));
    assert_eq!((again.item(0).title, again.past(0)), ("Ärla HD", Some((3, "append", "?utc={utc}"))));
    assert_eq!(again.groups[0].search, "news & more");
    assert_eq!(again.stubs, list.stubs);
    // Another file, another text, and every way to be damaged.
    assert!(data::Playlist::by_index(text.clone(), b"that file", &index).is_err());
    assert!(data::Playlist::by_index(format!("{text}\n"), b"this file", &index).is_err());
    for n in 0..index.len() {
        assert!(data::Playlist::by_index(text.clone(), b"this file", &index[..n]).is_err());
        let mut other = index.clone();
        other[n] ^= 0x41;
        let _ = data::Playlist::by_index(text.clone(), b"this file", &other).map(|l| (0..l.len()).for_each(|n| { let _ = (l.item(n).title.len(), l.show_of(n).map(|s| l.show_logo(s).len())); }));
    }
    // If this is another number now, `data::PARSED` has to be raised: TVs would go on with what they found before.
    assert_eq!(data::hash(&format!("{index:?}")), 4612948159922791922);
}
