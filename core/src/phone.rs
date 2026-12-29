//! Typing on a phone what a TV asks for. The TV serves a small page to its own network, as long as the
//! question is on its screen, and shows a QR code with the address of it. The code also holds a key that
//! never goes over the network: browsers keep what stands behind the "#". What was typed is encrypted with
//! it, so others in the network can neither read it nor send something of their own.
use crate::secret;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// More than anyone types.
const MOST: usize = 64_000;
/// A page is asked for by a few connections at a time at most.
const GUESTS: u32 = 16;

/// What a field is for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Text,
    Link,
    Secret,
}

struct Inner {
    page: String,
    key: Vec<u8>,
    typed: Mutex<Option<Vec<String>>>,
    fields: usize,
    guests: AtomicU32,
    closed: AtomicBool,
}

/// The page is there until this is dropped.
pub struct Phone {
    inner: Arc<Inner>,
    port: u16,
    key: String,
}

impl Drop for Phone {
    fn drop(&mut self) {
        self.inner.closed.store(true, Ordering::Relaxed);
        // Wakes the one that waits for guests.
        let _ = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, self.port).into(), Duration::from_millis(200));
    }
}

fn plain(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Makes "example.com/page" in a text a link, so that a key can be fetched and pasted on the phone.
fn linked(text: &str) -> String {
    let word = |w: &str| {
        let bare = w.trim_end_matches(['.', ',', ':', ';', ')']);
        let host = bare.split('/').next().unwrap_or("");
        let is = bare.is_ascii() && [".com", ".org", ".net"].iter().any(|e| host.ends_with(e)) && !bare.contains('@');
        if is { format!("<a href=\"https://{0}\" target=\"_blank\" rel=\"noreferrer\">{0}</a>{1}", plain(bare), plain(&w[bare.len()..])) } else { plain(w) }
    };
    text.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

impl Phone {
    /// Opens the page. None if this device can't take guests.
    pub fn open(title: &str, text: &str, fields: &[(&str, Kind)]) -> Option<Phone> {
        let inputs = fields.iter().map(|(name, kind)| {
            // The keyboard must not make other words or capitals of it.
            let kind = match kind {
                Kind::Text => "type=\"text\"",
                Kind::Link => "type=\"text\" inputmode=\"url\"",
                Kind::Secret => "type=\"password\"",
            };
            format!("<label>{0}<input {kind} autocapitalize=\"off\" autocorrect=\"off\" spellcheck=\"false\" autocomplete=\"off\"></label>", plain(name))
        });
        let page = include_str!("phone.html").replace("{title}", &plain(title)).replace("{text}", &linked(text)).replace("{fields}", &inputs.collect::<String>());
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        let port = listener.local_addr().ok()?.port();
        let key = secret::word();
        let inner = Arc::new(Inner { page, key: bytes(&key)?, typed: Default::default(), fields: fields.len(), guests: Default::default(), closed: Default::default() });
        let all = inner.clone();
        std::thread::spawn(move || {
            for guest in listener.incoming() {
                if all.closed.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(guest) = guest else {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                };
                if all.guests.fetch_add(1, Ordering::Relaxed) >= GUESTS {
                    all.guests.fetch_sub(1, Ordering::Relaxed);
                    continue;
                }
                let all = all.clone();
                std::thread::spawn(move || {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| all.answer(guest)));
                    all.guests.fetch_sub(1, Ordering::Relaxed);
                });
            }
        });
        Some(Phone { inner, port, key })
    }

    /// What the QR code says. `address` is that of this device in its own network.
    pub fn link(&self, address: &str) -> String {
        format!("http://{address}:{}/#{}", self.port, self.key)
    }

    /// What was typed since the last call.
    pub fn take(&self) -> Option<Vec<String>> {
        self.inner.typed.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

impl Inner {
    fn answer(&self, mut guest: TcpStream) -> Option<()> {
        guest.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
        guest.set_write_timeout(Some(Duration::from_secs(5))).ok()?;
        let mut all = vec![];
        let mut part = [0u8; 4096];
        let end = loop {
            if let Some(n) = all.windows(4).position(|w| w == b"\r\n\r\n") {
                break n + 4;
            }
            let n = guest.read(&mut part).ok().filter(|n| *n > 0 && all.len() < 16_000)?;
            all.extend(&part[..n]);
        };
        let head = String::from_utf8_lossy(&all[..end]).into_owned();
        let mut first = head.split(' ');
        let (status, body) = match (first.next()?, first.next()?) {
            ("GET", "/") => ("200 OK", self.page.as_str()),
            ("POST", "/") => {
                let size = head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length"))?.1.trim().parse::<usize>().ok()).filter(|n| *n <= MOST)?;
                while all.len() < end + size {
                    let n = guest.read(&mut part).ok().filter(|n| *n > 0)?;
                    all.extend(&part[..n]);
                }
                match open(&self.key, &all[end..end + size]).filter(|t| t.len() == self.fields) {
                    Some(typed) => {
                        *self.typed.lock().unwrap_or_else(|e| e.into_inner()) = Some(typed);
                        ("200 OK", "")
                    }
                    None => ("403 Forbidden", ""),
                }
            }
            _ => ("404 Not Found", ""),
        };
        let head = format!("HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n", body.len());
        guest.write_all(head.as_bytes()).ok()?;
        guest.write_all(body.as_bytes()).ok()
    }
}

fn bytes(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) || !hex.is_ascii() {
        return None;
    }
    (0..hex.len()).step_by(2).map(|n| u8::from_str_radix(&hex[n..n + 2], 16).ok()).collect()
}

/// HMAC-SHA-256, which one round of PBKDF2 is, of this with 0, 0, 0, 1 behind it.
fn mac(key: &[u8], data: &[u8]) -> Option<[u8; 32]> {
    secret::stretch(key, data, 1)
}

/// Opens what the page has sent, in hex: 16 random bytes, the hidden text, and the seal of both. The text
/// is hidden with HMAC over a counter. Browsers offer no encryption of their own to such a page.
pub(crate) fn open(key: &[u8], sent: &[u8]) -> Option<Vec<String>> {
    let sent = bytes(std::str::from_utf8(sent).ok()?)?;
    let (body, seal) = sent.split_at_checked(sent.len().checked_sub(32)?)?;
    let (nonce, hidden) = body.split_at_checked(16)?;
    let right = mac(&mac(key, b"seal")?, body)?;
    if right.iter().zip(seal).fold(0, |all, (a, b)| all | (a ^ b)) != 0 {
        return None;
    }
    let hide = mac(key, b"hide")?;
    let mut text = hidden.to_vec();
    for (n, part) in text.chunks_mut(32).enumerate() {
        let stream = mac(&hide, &[nonce, &(n as u16).to_be_bytes()].concat())?;
        part.iter_mut().zip(stream).for_each(|(t, s)| *t ^= s);
    }
    serde_json::from_slice(&text).ok()
}
