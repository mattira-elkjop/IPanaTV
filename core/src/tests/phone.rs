use crate::phone::{Kind, Phone, open};
use std::io::{Read, Write};
use std::net::TcpStream;

fn ask(port: &str, request: &str) -> String {
    let mut s = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
    s.write_all(request.as_bytes()).unwrap();
    let mut all = String::new();
    s.read_to_string(&mut all).unwrap();
    all
}

#[test]
fn typing_on_a_phone() {
    // Made by the code of the page, with the key 000102…0f and the nonce 101112…1f.
    let key: Vec<u8> = (0..16).collect();
    let sent = "101112131415161718191a1b1c1d1e1f399f3cda8e13c5bed42ac4d2c3478fe615e91ab98c09c7da60268db5e34b910a6e7e5e76866e0d5435de92fe6806bbedf2ad7fe7fc2aeea2a9c51d5ed80f1a77859d4e57fa0a5fad060fab2833c2339506da75aee9e1125a794e33a3389af2b078d692416fffac718ed1384e2f87d03c06666a469543d2bce7cc708ddc43";
    assert_eq!(open(&key, sent.as_bytes()).unwrap(), ["http://example.com/get.php?a=1&b=ä€😀", "", "a \"longer\" one that needs a second block"]);
    // Neither another key nor a change opens it.
    assert_eq!(open(&[9; 16], sent.as_bytes()), None);
    let last = if sent.ends_with('0') { "1" } else { "0" };
    for wrong in [format!("{}{last}", &sent[..sent.len() - 1]), sent.replacen("10", "11", 1), sent[..60].into(), "zz".into(), "ä€".into(), String::new()] {
        assert_eq!(open(&key, wrong.as_bytes()), None, "{wrong}");
    }

    let phone = Phone::open("A <key>", "Get it at example.com/keys, then paste it.", &[("Key & more", Kind::Secret)]).unwrap();
    let link = phone.link("192.168.1.5");
    let (port, secret) = link.strip_prefix("http://192.168.1.5:").unwrap().split_once("/#").unwrap();
    assert_eq!(secret.len(), 32);
    let page = ask(port, "GET / HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("A &lt;key&gt;") && page.contains("Key &amp; more<input type=\"password\"") && page.contains("<a href=\"https://example.com/keys\"") && !page.contains(secret));
    assert!(ask(port, "GET /other HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"));
    // Sealed with another key, as anyone else in the network could.
    assert!(ask(port, &format!("POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n{sent}", sent.len())).starts_with("HTTP/1.1 403"));
    assert_eq!(phone.take(), None);
    let port = port.to_string();
    drop(phone);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(TcpStream::connect(format!("127.0.0.1:{port}")).is_err(), "the page ends with the question");
}
