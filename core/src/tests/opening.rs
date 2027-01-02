//! How long the opening takes with a playlist as large as they get and a user who has used the app for long.
//! Run it alone: cargo test --release -p ipanatv-core opening -- --ignored --nocapture
use super::*;
use crate::{data::key, laps, library::{Library, Row}, tv::Tv};

fn large() -> String {
    let mut t = String::from("#EXTM3U\n");
    let mut add = |g: String, n: String, e: String| t += &format!("#EXTINF:-1 tvg-id=\"\" tvg-logo=\"http://h.test/l/{}.png\" group-title=\"{g}\",{n}\nhttp://h.test:80{e}\n", e.len());
    (1..=16_000).for_each(|n| add(format!("Country {}", n / 80), format!("Channel {n} HD"), format!("/user/password/{n}")));
    (1..=90_000).for_each(|n| add(format!("Films {}", n / 600), format!("Made Up Film {n} ({})", 1960 + n % 66), format!("/movie/user/password/{}.mkv", 100_000 + n)));
    (1..=154_000).for_each(|n| add(format!("Shows {}", n / 2000), format!("Story {} S0{} E{}", n / 40, 1 + n % 40 / 10, 10 + n % 10), format!("/series/user/password/{}.mkv", 300_000 + n)));
    t
}

#[test]
#[ignore = "only tells how fast it is"]
fn opening() {
    keep_key();
    let dir = std::env::temp_dir().join(format!("iptv-opening-{}", std::process::id()));
    unsafe { std::env::set_var("IPANATV_DATA", &dir) };
    std::fs::create_dir_all(&dir).unwrap();
    let list = data::parse_playlist(large());
    let (url, _) = server(large().into_bytes(), 0, false);
    let mut a = Account::new(Kind::M3u);
    a.link = url;
    let from = std::time::Instant::now();
    net::fetch_playlist(&a).unwrap();
    println!("playlist fetched in {:?} ms [", from.elapsed());
    let mut tv = Tv::default();
    tv.lib = Library::open();
    tv.use_account(a.clone(), list);
    let time = crate::now();
    for n in 0..120 {
        let i = if n % 2 == 0 { 16_000 + n * 700 } else { 106_000 + n * 1200 };
        let item = tv.lib.playlist.item(i);
        let (key, title) = (key(&a.id, item.url), item.title.to_string());
        // Some have been taken off by the provider since.
        let gone = if n % 10 == 0 { ("9", " (gone)") } else { ("", "") };
        tv.lib.record(Watched { key: key + gone.0, title: title + gone.1, position: 600_000, length: 3_000_000, last: time - n as i64 * 3600, ..Default::default() });
    }
    for n in 0..30 {
        for row in [Row::Item(n * 300), Row::Item(16_000 + n * 2000), Row::Show(n * 100)] {
            let (key, title) = (tv.lib.key_of(row), tv.lib.title_of(row).to_string());
            tv.lib.picks.0.entry(a.id.clone()).or_default().toggle(&key, &title);
        }
    }
    tv.lib.picks.0.entry(a.id.clone()).or_default().toggle(&data::show_key(&a.id, "Shows 1", "Taken away"), "Taken away");
    tv.lib.remember_episodes();
    tv.lib.save_picks();
    for _ in 0..3 {
        let mut tv = Tv::default();
        let a = tv.open().unwrap();
        laps::begin();
        let from = std::time::Instant::now();
        let list = net::read_playlist(&a).unwrap();
        tv.take(list, "");
        println!("{:?} {:?} {}", from.elapsed(), laps::end(), tv.lib.favourites.len());
    }
    // The guide: as many programmes as large ones have, each with a description.
    let mut xml = String::from("<tv>");
    let stamp = |t: i64| chrono::DateTime::from_timestamp(t, 0).unwrap().format("%Y%m%d%H%M%S +0000").to_string();
    for c in 1..=4000 {
        for h in -12..84 {
            let (from, to) = (stamp(time + h * 3600), stamp(time + h * 3600 + 3600));
            xml += &format!("<programme channel=\"c{c}\" start=\"{from}\" stop=\"{to}\"><title>Programme {h} of {c}</title><desc>What number {h} of {c} is about, told in a sentence or two as long as they usually are.</desc></programme>");
        }
    }
    xml += "</tv>";
    let (link, _) = server(xml.into_bytes(), 0, false);
    let from = std::time::Instant::now();
    net::fetch_guides(&a, &[link]).unwrap();
    println!("guide fetched and built in {:?}, {} KB", from.elapsed(), std::fs::metadata(a.guide_file(0)).unwrap().len() / 1000);
    laps::begin();
    let guide = net::read_guides(&a).unwrap();
    println!("guide opened in {:?}", laps::end());
    let from = std::time::Instant::now();
    let at = guide.on_now("c2000", time).unwrap().text.unwrap();
    println!("one description in {:?}: {}", from.elapsed(), guide::text_now(&guide, at).unwrap().len());
    let _ = std::fs::remove_dir_all(dir);
}

/// A quick look must never pass over a title that a slow one finds: then it would be gone from the history.
#[test]
fn a_quick_look_misses_nothing() {
    let slow = |url: &str| {
        let path = url.split(['?', '#']).next().unwrap();
        let parts: Vec<&str> = path.split('/').skip(3).collect();
        let id = parts.last().map_or("", |f| f.split('.').next().unwrap());
        if parts.len() >= 3 && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
            return format!("a/{}/{id}", if parts.len() > 3 { parts[parts.len() - 4] } else { "live" });
        }
        format!("a/link/{:016x}", data::hash(url))
    };
    let urls: Vec<String> = ["/u/p/77", "/live/u/p/77.ts", "/movie/u/p/5.mkv?a=/9/8/7", "/x/movie/u/p/0005.mkv#b", "/u/77", "/77.ts", "", "/", "/u/p/", "/a.m3u8", "/u/p/12a.ts", "/series/u/p/123456789012345678901234567890.mkv", "/u/p/4096/index.m3u8", "//u/p/77", "/live/u/p/4173.ts", "?u/p/9", "/u/p/9?x"]
        .iter().map(|e| format!("http://h.test:80{e}")).chain(["77", "", "a/b", "u/p/77"].map(str::to_string)).collect();
    let list = data::parse_playlist(format!("#EXTM3U\n{}", urls.iter().map(|u| format!("#EXTINF:-1,Made up\n{u}\n")).collect::<String>()));
    assert!(list.len() > 15);
    for u in &urls {
        assert_eq!(key("a", u), slow(u), "{u}");
        let one = data::Sought::new([key("a", u).as_str()].into_iter());
        for n in 0..list.len() {
            let o = list.item(n).url;
            assert!(one.may_be(&list, n) || key("a", o) != key("a", u), "{u} {o}");
        }
    }
    let found = |k: &str| (0..list.len()).filter(|n| data::Sought::new([k].into_iter()).may_be(&list, *n)).count();
    assert_eq!((found("a/live/77"), found("a/movie/5"), found("a/show/5"), found("a/link/5")), (5, 2, 0, list.len()));
}
