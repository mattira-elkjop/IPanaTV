//! What the app calls itself: at the provider that wants it, and nowhere else.
use crate::accounts::{Account, Kind};
use crate::{data, net};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// A server that notes the User-Agent of each request.
fn server() -> (u16, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let (port, heard) = (l.local_addr().unwrap().port(), Arc::new(Mutex::new(vec![])));
    let log = heard.clone();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut b = [0; 4096];
            let n = s.read(&mut b).unwrap_or(0);
            let text = String::from_utf8_lossy(&b[..n]).to_string();
            log.lock().unwrap().push(text.lines().find_map(|l| l.to_lowercase().starts_with("user-agent:").then(|| l[11..].trim().to_string())).unwrap_or_default());
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
        }
    });
    (port, heard)
}

/// Not beside the others, because saving any settings changes what counts.
pub fn a_provider_hears_another_name() {
    let (port, heard) = server();
    let [own, streams] = ["127.0.0.1", "localhost"].map(|h| format!("http://{h}:{port}/x"));
    let ask = |url: &str| { net::fetch_small(url); heard.lock().unwrap().pop().unwrap() };
    let mut account = Account { id: "a".into(), kind: Kind::M3u, link: own.clone(), agent: " Some Box\r\nEvil: 1 ".into(), ..Default::default() };
    account.check().unwrap();
    assert_eq!(account.agent, "Some BoxEvil: 1");
    account.agent = "Some Box".into();
    net::call_itself(std::slice::from_ref(&account));
    assert_eq!([ask(&own), ask(&streams)], ["Some Box", "IPanaTV/1.0"]);
    // The streams can be somewhere else.
    let list = data::parse_playlist(format!("#EXTM3U\n#EXTINF:-1,One\n{streams}\n"));
    net::call_itself_in(&account, &list);
    assert_eq!(ask(&streams), "Some Box");
    assert!(net::called_at("https://api.example.org/x").is_none());
    for (_, name) in net::CALLED {
        let vlc = net::for_vlc(name);
        assert!(vlc.split(' ').count() == name.split(' ').count() && !vlc.contains(':') || name.contains(':') && vlc.contains("MAG200 stbapp ver 2 rev 250 Safari/533.3"), "{vlc}");
    }
    for (name, vlc) in [("Box/1/2 (a; b:c) x: y", "Box/1-2 (a; b:c) x y"), ("(only) Box", "Box"), ("Box (open", "Box open"), ("Box(1) /", "Box (1)"), (":", "")] {
        assert_eq!(net::for_vlc(name), vlc);
    }
    // It is saved with the playlist, and one without it is written as it was before.
    assert!(serde_json::to_string(&account).unwrap().contains("Some Box"));
    account.agent.clear();
    assert!(!serde_json::to_string(&account).unwrap().contains("agent"));
    net::call_itself(std::slice::from_ref(&account));
    net::call_itself_in(&account, &list);
    assert_eq!(ask(&own), "IPanaTV/1.0");
}
