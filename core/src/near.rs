//! Asks the home network which Android TVs wait for a connection ("wireless debugging"). They say so by themselves
//! when somebody asks (multicast DNS), and another port each time. Nothing goes further than the home network.
use crate::installer::{Course, name_of};
use std::net::{Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

const ASK: (Ipv4Addr, u16) = (Ipv4Addr::new(224, 0, 0, 251), 5353);
const CONNECTS: &str = "_adb-tls-connect._tcp.local";
const PAIRS: &str = "_adb-tls-pairing._tcp.local";
const PTR: u16 = 12;
const SRV: u16 = 33;

/// Where a TV listens: for devices that it knows, or for one that has the code on its screen.
#[derive(Clone, PartialEq, Debug)]
pub struct Door {
    pub ip: String,
    pub port: u16,
    pub pairs: bool,
}

/// A TV that was found, and what it takes to get in.
#[derive(Clone, PartialEq, Debug)]
pub struct Seen {
    pub ip: String,
    pub name: String,
    /// Where it waits for the code on its screen, or 0.
    pub pairing: u16,
}

/// The addresses of this device in home networks, the likeliest first. Nothing is sent for it. A computer often
/// has several: a VPN takes the way out, and virtual machines have networks of their own.
pub fn own() -> Vec<String> {
    let out = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect(("192.0.2.1", 9)).and_then(|()| s.local_addr())).map(|a| a.ip().to_string()).ok();
    let name = ["COMPUTERNAME", "HOSTNAME"].iter().find_map(|n| std::env::var(n).ok()).unwrap_or_default();
    let named = (name.as_str(), 0).to_socket_addrs().into_iter().flatten().map(|a| a.ip().to_string());
    likely(out.into_iter().chain(named.filter(|_| !name.is_empty())).collect())
}

fn likely(all: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for ip in all {
        if crate::installer::is_address(&ip) && !ip.starts_with("127.") && !ip.starts_with("169.254.") && !out.contains(&ip) {
            out.push(ip);
        }
    }
    // The first in a network is its router, and that is this computer only for its own virtual machines.
    out.sort_by_key(|ip| (ip.ends_with(".1"), !ip.starts_with("192.168.")));
    out.truncate(4);
    out
}

/// Looks in each of these networks, one after the other, until something is found.
pub fn in_each<T>(own: &[String], look: impl Fn(&str) -> Vec<T>) -> Vec<T> {
    own.iter().map(|o| look(o)).find(|found| !found.is_empty()).unwrap_or_default()
}

fn question(names: &[(&str, u16)]) -> Vec<u8> {
    let mut out = vec![0, 0, 0, 0, 0, names.len() as u8, 0, 0, 0, 0, 0, 0];
    for (name, kind) in names {
        for part in name.split('.') {
            out.push(part.len() as u8);
            out.extend(part.as_bytes());
        }
        out.push(0);
        out.extend(kind.to_be_bytes());
        // The answer may come straight here.
        out.extend([0x80, 1]);
    }
    out
}

/// A name in an answer, and where it ends. Parts of it may stand elsewhere.
fn name(all: &[u8], mut at: usize) -> Option<(String, usize)> {
    let (mut out, mut end) = (String::new(), None);
    // No name is as long as this, so one that goes in a circle ends.
    for _ in 0..40 {
        let n = *all.get(at)? as usize;
        if n >= 0xc0 {
            end = end.or(Some(at + 2));
            at = (n & 0x3f) << 8 | *all.get(at + 1)? as usize;
        } else if n == 0 {
            return Some((out, end.unwrap_or(at + 1)));
        } else {
            if !out.is_empty() {
                out.push('.');
            }
            out += &String::from_utf8_lossy(all.get(at + 1..at + 1 + n)?);
            at += 1 + n;
        }
    }
    None
}

/// The ports in an answer, each with whether it is for pairing, and the services whose port is not in it.
fn read(all: &[u8]) -> Option<(Vec<(u16, bool)>, Vec<String>)> {
    let n = |at: usize| Some(u16::from_be_bytes(all.get(at..at + 2)?.try_into().ok()?));
    if n(2)? & 0x8000 == 0 {
        return None;
    }
    let (mut at, mut ports, mut told, mut names) = (12, vec![], vec![], vec![]);
    for _ in 0..n(4)? {
        at = name(all, at)?.1 + 4;
    }
    for _ in 0..n(6)? as u32 + n(8)? as u32 + n(10)? as u32 {
        let (whose, next) = name(all, at)?;
        let (kind, size) = (n(next)?, n(next + 8)? as usize);
        let body = next + 10;
        at = body + size;
        let pairs = whose.ends_with(PAIRS);
        if !pairs && !whose.ends_with(CONNECTS) {
            continue;
        }
        match kind {
            SRV => {
                ports.push((n(body + 4)?, pairs));
                told.push(whose);
            }
            PTR => names.push(name(all, body)?.0),
            _ => {}
        }
    }
    names.retain(|n| !told.contains(n));
    Some((ports, names))
}

/// Everyone who answers within this time. `own` is this device's address in the network to ask.
pub fn doors(own: &str, wait: Duration, course: &Course) -> Vec<Door> {
    ask(own, SocketAddr::from(ASK), wait, course).unwrap_or_default()
}

fn ask(own: &str, to: SocketAddr, wait: Duration, course: &Course) -> Option<Vec<Door>> {
    let socket = UdpSocket::bind((own, 0)).ok()?;
    socket.set_read_timeout(Some(Duration::from_millis(200))).ok()?;
    let _ = socket.set_multicast_ttl_v4(1);
    let (begun, mut asked, mut out, mut buffer) = (Instant::now(), 0, vec![], [0; 9000]);
    while begun.elapsed() < wait && !course.stopped() {
        // Once more after a second, because such a question can get lost.
        if begun.elapsed().as_secs() >= asked && asked < 3 {
            asked += 1;
            let _ = socket.send_to(&question(&[(PAIRS, PTR), (CONNECTS, PTR)]), to);
        }
        let Ok((n, from)) = socket.recv_from(&mut buffer) else { continue };
        let Some((ports, names)) = read(&buffer[..n]) else { continue };
        for (port, pairs) in ports {
            let door = Door { ip: from.ip().to_string(), port, pairs };
            if port > 0 && door.ip != own && !out.contains(&door) {
                out.push(door);
            }
        }
        for name in names {
            let _ = socket.send_to(&question(&[(&name, SRV)]), to);
        }
    }
    Some(out)
}

/// Every Android TV in the home network that can be connected to.
pub fn find(own: &str, course: &Course) -> Vec<Seen> {
    std::thread::scope(|s| {
        let newer = s.spawn(|| doors(own, Duration::from_secs(5), course));
        let older = crate::installer::find(own, course);
        let newer = newer.join().unwrap_or_default();
        let mut out: Vec<Seen> = vec![];
        // One that waits for a code counts as that, whatever else it offers.
        for d in newer.iter().filter(|d| d.pairs).chain(newer.iter().filter(|d| !d.pairs)) {
            if !out.iter().any(|o| o.ip == d.ip) {
                out.push(Seen { ip: d.ip.clone(), name: name_of(&d.ip), pairing: if d.pairs { d.port } else { 0 } });
            }
        }
        for (ip, name) in older {
            if !out.iter().any(|o| o.ip == ip) {
                out.push(Seen { ip, name, pairing: 0 });
            }
        }
        out
    })
}

/// Where this TV listens now for devices that it knows, or 0 if it doesn't tell.
pub fn port_of(ip: &str, course: &Course) -> u16 {
    let Some(own) = crate::samsung::own_address(ip) else { return 0 };
    doors(&own, Duration::from_millis(2500), course).iter().find(|d| d.ip == ip && !d.pairs).map_or(0, |d| d.port)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(name: &[u8], kind: u16, body: &[u8]) -> Vec<u8> {
        [name, &kind.to_be_bytes(), &[0x80, 1, 0, 0, 0, 120], &(body.len() as u16).to_be_bytes(), body].concat()
    }

    fn written(name: &str) -> Vec<u8> {
        name.split('.').flat_map(|p| [&[p.len() as u8], p.as_bytes()].concat()).chain([0]).collect()
    }

    #[test]
    fn a_tv_tells_where_it_listens() {
        let tv = UdpSocket::bind("127.0.0.1:0").unwrap();
        let at = tv.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut b = [0; 2000];
            let head = |n: u8, more: u8| vec![0, 0, 0x84, 0, 0, 0, 0, n, 0, 0, 0, more];
            while let Ok((n, from)) = tv.recv_from(&mut b) {
                assert_eq!(name(&b[..n], 12).map(|n| n.0.contains("_adb-tls-")), Some(true));
                let srv = |port: u16| [&[0, 0, 0, 0], &port.to_be_bytes()[..], &written("tv.local")].concat();
                // Something else first, and nonsense.
                let _ = tv.send_to(&[0xff; 30], from);
                let _ = tv.send_to(&b[..n], from);
                if b[5] == 1 {
                    // It was asked for the one that it has only named.
                    assert_eq!(name(&b[..n], 12).unwrap().0, format!("two.{CONNECTS}"));
                    let _ = tv.send_to(&[head(1, 0), record(&written(&format!("two.{CONNECTS}")), SRV, &srv(40001))].concat(), from);
                    continue;
                }
                // The name of the service stands once, and the others point to it.
                let first = record(&written(PAIRS), PTR, &[b"\x03one".as_slice(), &[0xc0, 12]].concat());
                let point = 12 + written(PAIRS).len() + 10;
                let second = record(&[0xc0, point as u8], SRV, &srv(37123));
                let _ = tv.send_to(&[head(1, 2), first, second, record(&written("x.local"), 1, &[1, 2, 3, 4])].concat(), from);
                let _ = tv.send_to(&[head(1, 0), record(&written(CONNECTS), PTR, &written(&format!("two.{CONNECTS}")))].concat(), from);
            }
        });
        let found = ask("127.0.0.1", at, Duration::from_millis(600), &Course::new()).unwrap();
        // It has the same address as the one that asks, which is left out otherwise.
        assert!(found.is_empty());
        let found = ask("127.0.0.2", at, Duration::from_millis(600), &Course::new()).unwrap();
        assert_eq!(found, [Door { ip: "127.0.0.1".into(), port: 37123, pairs: true }, Door { ip: "127.0.0.1".into(), port: 40001, pairs: false }]);
        let all = ["10.8.0.6", "127.0.0.1", "192.168.56.1", "192.168.1.20", "172.28.0.1", "10.8.0.6", "fe80::1", "8.8.8.8"];
        assert_eq!(likely(all.map(String::from).into()), ["192.168.1.20", "10.8.0.6", "192.168.56.1", "172.28.0.1"]);
        assert_eq!(in_each(&["a".into(), "b".into(), "c".into()], |o| if o == "a" { vec![] } else { vec![o.to_string()] }), ["b"]);
        // A name that points to itself has no end.
        assert_eq!(name(&[0xc0, 0], 0), None);
    }
}
