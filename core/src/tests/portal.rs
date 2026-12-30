//! A pretend portal: its films come in pages, its session ends, and its addresses are good for one use.
use super::recording::{provider, until};
use crate::accounts::{Account, Kind};
use crate::data::{Section, key};
use crate::{episodes, net, portal};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

const MAC: &str = "00:1A:79:12:34:56";

pub fn portals(dir: &Path) {
    let (tokens, used) = (Arc::new(AtomicU32::new(0)), Arc::new(Mutex::new(vec![])));
    let gone = Arc::new(AtomicU32::new(0));
    let (t, u, g) = (tokens.clone(), used.clone(), gone.clone());
    let (server, asked) = provider(Box::new(move |path, n, s| {
        let part = |name: &str| path.split(['?', '&']).find_map(|p| p.strip_prefix(name)).unwrap_or("").to_string();
        let mut say = |status: &str, body: &str| drop(write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()));
        if path.starts_with("/play/") {
            // Good once.
            let mut used = u.lock().unwrap();
            if used.contains(&path.to_string()) {
                return say("403 Forbidden", "");
            }
            used.push(path.to_string());
            return say("200 OK", &format!("video of {path}"));
        }
        // Only its second way is there.
        if !path.starts_with("/server/load.php") {
            return say("404 Not Found", "");
        }
        if gone.load(Ordering::Relaxed) == 1 && part("action=") != "handshake" {
            gone.store(0, Ordering::Relaxed);
            return say("200 OK", "Authorization failed.");
        }
        let kind = part("type=");
        let js = match (kind.as_str(), part("action=").as_str()) {
            (_, "handshake") => format!(r#"{{"token":"T{}"}}"#, t.fetch_add(1, Ordering::Relaxed)),
            ("itv", "get_genres") => r#"[{"id":"*","title":"All"},{"id":"1","title":"News"}]"#.into(),
            ("itv", "get_all_channels") => r#"{"data":[{"id":"7","name":"One \"HD\"","cmd":"ffrt http://localhost/ch/7_","tv_genre_id":"1","logo":"/l/7.png","xmltv_id":"one.tv"},{"id":8,"name":"Two","cmd":"ffmpeg http://h.test/for/ever","tv_genre_id":1,"xmltv_id":""}]}"#.into(),
            ("itv", "get_epg_info") => format!(r#"{{"data":{{"7":[{{"name":"News & more","descr":"<b>","start_timestamp":"{0}","stop_timestamp":{1}}}],"99":[]}}}}"#, crate::now(), crate::now() + 3600),
            ("vod", "get_categories") => r#"[{"id":"4","title":"Films"}]"#.into(),
            ("vod", "get_ordered_list") => {
                let p: usize = part("p=").parse().unwrap();
                let films: Vec<String> = ((p - 1) * 14..(p * 14).min(100)).map(|n| format!(r#"{{"id":"{}","name":"Film {n}","year":"2020-01-01","cmd":"/media/{n}.mpg","category_id":"4","series":[{}]}}"#, 100 + n, if n == 50 { "1,2" } else { "" })).collect();
                format!(r#"{{"total_items":"100","max_page_items":14,"data":[{}]}}"#, films.join(","))
            }
            ("series", "get_categories") => r#"[{"id":"5","title":"Shows"}]"#.into(),
            ("series", "get_ordered_list") if part("movie_id=").is_empty() => r#"{"total_items":1,"max_page_items":14,"data":[{"id":"31:31","name":"Harbour","category_id":"5","added":"2024-01-02 03:04:05"}]}"#.into(),
            ("series", "get_ordered_list") if part("movie_id=") == "31%3A31" => r#"{"data":[{"id":"31:2","name":"Season 2","cmd":"czI=","series":["1"]},{"id":"31:1","name":"Season 1","cmd":"czE=","series":[1,2]}]}"#.into(),
            (_, "create_link") if part("cmd=").contains("for") => "false".into(),
            (_, "create_link") => format!(r#"{{"cmd":"ffmpeg http://{}/play/{}-{}-{n}?stream=&x=1"}}"#, "HOST", part("cmd=").replace('%', "_"), part("series=")),
            ("account_info", _) => r#"{"mac":"x","phone":"December 31, 2026, 12:00 am"}"#.into(),
            _ => "[]".into(),
        };
        let host = format!("127.0.0.1:{}", s.local_addr().unwrap().port());
        let body = format!(r#"{{"js":{}}}"#, js.replace("HOST", &host));
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    }));
    let mut a = Account { id: "p".into(), kind: Kind::Portal, link: format!("{server}/c/index.html"), user: "00-1a-79-12-34-56 ".into(), ..Default::default() };
    a.check().unwrap();
    assert!(a.link == server && a.user == MAC && a.status_link().is_none());
    assert!(Account { user: "00:1A".into(), ..a.clone() }.check().is_err());
    // The same box at the same portal, however it was typed.
    assert!(a.same_as(&Account { link: format!("{server}/other"), ..a.clone() }) && !a.same_as(&Account { user: "00:1A:79:12:34:57".into(), ..a.clone() }));

    let list = net::fetch_playlist(&a).unwrap();
    let find = |title: &str| list.items().position(|i| i.title == title).unwrap_or_else(|| panic!("no {title}"));
    let count = |s: Section| list.items().filter(|i| i.section == s).count();
    // Two channels, 99 films, and two episodes among the films beside the one series.
    assert_eq!((count(Section::Live), count(Section::Movies), count(Section::Series)), (2, 99, 3));
    let (one, two, film, part) = (find("One  HD"), find("Two"), find("Film 99 (2020)"), find("Film 50 S01E02"));
    assert_eq!(list.item(one).logo, format!("{server}/l/7.png"));
    assert_eq!((key("p", list.item(one).url), key("p", list.item(film).url)), ("p/live/7".into(), "p/movie/199".into()));
    assert_eq!((list.item(one).guide_id, list.item(two).guide_id), ("one.tv", "portal.8"));
    // It is all there again from the disk, and nothing readable is on it.
    assert_eq!(net::read_playlist(&a).unwrap().len(), list.len());
    let saved = std::fs::read(dir.join("playlist-p.dat")).unwrap();
    assert!(!saved.windows(4).any(|w| w == b"Film" || w == b"1A79"));

    // Each time another address, and what was forgotten in it is put right.
    let url = list.item(one).url;
    let (first, second) = (portal::real(url).unwrap(), portal::real(url).unwrap());
    assert!(first != second && first.contains("stream=7&") && !portal::is(&first), "{first}");
    assert_eq!(portal::real(list.item(two).url).unwrap(), "http://h.test/for/ever");
    assert_eq!(portal::real("http://h.test/a.ts").unwrap(), "http://h.test/a.ts");
    assert!(portal::real(list.item(part).url).unwrap().contains("/play/_2Fmedia_2F50.mpg-2-"));
    // The session has ended meanwhile.
    let before = tokens.load(Ordering::Relaxed);
    g.store(1, Ordering::Relaxed);
    assert!(portal::real(list.item(film).url).unwrap().contains("99.mpg-0-"));
    assert_eq!(tokens.load(Ordering::Relaxed), before + 1);

    // A player asks at the device itself, and is sent on. Again, and it gets another one.
    let door = crate::recorder::Recorder::the().for_player(url);
    assert!(door.starts_with("http://127.0.0.1:") && !door.contains('#'));
    for _ in 0..2 {
        assert!(String::from_utf8(net::fetch_bytes(&door).unwrap()).unwrap().starts_with("video of /play/"));
    }
    assert_eq!(net::called_at(url).as_deref(), Some(portal::AGENT));
    // Recordings and downloads go there by themselves.
    let mut body = String::new();
    net::stream(url, std::time::Duration::from_secs(5)).unwrap().1.read_to_string(&mut body).unwrap();
    assert!(body.starts_with("video of"));
    let d = net::Download::start(list.item(film).url.into(), "k".into(), "t".into(), dir.join("portal.mp4"), || {});
    until("the download", 10, || d.progress().state != net::State::Running);
    assert!(d.progress().state == net::State::Finished && std::fs::read_to_string(dir.join("portal.mp4")).unwrap().starts_with("video of"));

    // Its series.
    assert!(episodes::fetch(&a, &[(31, 20240102030405)]));
    let list = net::read_playlist(&a).unwrap();
    let at = |t: &str| list.items().find(|i| i.title == t).unwrap_or_else(|| panic!("no {t}")).url;
    assert!(portal::real(at("Harbour S01E02")).unwrap().contains("/play/czE_3D-2-") && portal::real(at("Harbour S02E01")).unwrap().contains("/play/czI_3D-1-"));
    assert_eq!(list.shows.iter().find(|s| s.name == "Harbour").unwrap().episodes.len(), 3);

    assert_eq!(net::fetch_expiry(&a), Some((1798675200, 0)));
    let guide = String::from_utf8(portal::guide(&a).unwrap()).unwrap();
    assert!(guide.contains(r#" +0000" channel="one.tv"><title>News &amp; more</title><desc>&lt;b&gt;"#), "{guide}");
    assert_eq!(a.guide_links("").len(), 1);
    net::fetch_guides(&a, &a.guide_links("")).unwrap();
    assert!(asked.lock().unwrap().iter().filter(|p| p.contains("get_ordered_list") && p.contains("type=vod")).count() == 8);
    a.delete_files();
}
