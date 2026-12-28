use crate::accounts::{Account, Kind};
use crate::{data, net, store::{self, Watched}};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};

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
    assert_eq!(data::filter(&l, None, "PÄIVÄ sample"), [0]);
    assert_eq!(data::filter(&l, Some(1), ""), [1]);
}

#[test]
fn guide() {
    let xml = r#"<?xml version="1.0"?><!DOCTYPE tv SYSTEM "xmltv.dtd"><tv><channel id="one.fi"><display-name>One</display-name></channel>
<programme start="20261228120000 +0200" stop="20261228130000 +0200" channel="ONE.fi"><title lang="fi">Tom &amp; J&#228;rry</title><title>Second</title><desc>x</desc></programme>
<programme start="20261228090000 +0100" stop="20261228110000 +0100" channel="one.fi"><title><![CDATA[Early <b>]]></title></programme><programme start="bad" stop="" channel="a"/>"#;
    let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
    gz.write_all(xml.as_bytes()).unwrap();
    for g in [data::parse_guide(xml.as_bytes()).unwrap(), data::parse_guide(std::io::Cursor::new(gz.finish().unwrap())).unwrap()] {
        let t = 1798452000; // 2026-12-28 10:00 UTC
        assert_eq!(g.on_now("one.fi", t).unwrap().title, "Tom & Järry");
        assert_eq!(g.on_now("one.fi", t - 3600).unwrap().title, "Early <b>");
        assert_eq!((g.upcoming("one.fi", t).count(), g.end), (1, t + 3600));
    }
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
    assert_eq!(crate::vlc::file_link(std::path::Path::new("C:\\My Subs\\Pä #1.srt")), "file:///C:/My%20Subs/P%C3%A4%20%231.srt");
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

#[test]
fn storage_is_encrypted() {
    let dir = std::env::temp_dir().join(format!("iptv-store-{}", std::process::id()));
    // Only this test uses the data folder.
    unsafe { std::env::set_var("IPANATV_DATA", &dir) };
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
    // Tampering is noticed.
    let file = m3u("").playlist_file();
    let mut b = std::fs::read(&file).unwrap();
    *b.last_mut().unwrap() ^= 1;
    std::fs::write(&file, b).unwrap();
    assert!(net::read_playlist(&m3u("")).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn login_stays_with_the_provider() {
    let own = m3u("http://h.test:80/get.php?username=someone&password=hidden99&type=m3u_plus");
    assert!(!own.leaks("http://h.test:8080/logo/someone/hidden99/1.png"));
    assert!(own.leaks("http://ads.test/1.png?u=someone"));
    assert!(own.leaks("http://h.test@ads.test/hidden99.png"));
    assert!(!own.leaks("https://images.test/poster.jpg"));
}
