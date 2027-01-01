//! Puts IPanaTV on an Android TV from a phone or tablet: what the user sees of `adb`. The phone sends its own
//! copy of the app, so nothing is downloaded and the TV gets the same version, signed with the same key.
use crate::adb::{self, Adb, Key, Opened};
use crate::{info, store};
use serde::{Deserialize, Serialize};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

pub const APP: &str = "io.github.mattira_elkjop.ipanatv";
const THERE: &str = "/data/local/tmp/ipanatv.apk";
/// Where an older TV listens.
const OLDER: u16 = 5555;
/// Where the system gives a newer one a place, another one each time.
const NEWER: std::ops::RangeInclusive<u16> = 32768..=60999;
const SOON: Duration = Duration::from_secs(20);
/// The first Android that the app runs on.
const OLDEST: u32 = 26;

/// A TV that the app was put on, or that was chosen for it.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Television {
    pub id: String,
    pub name: String,
    pub ip: String,
    pub port: u16,
    pub version: String,
}

#[derive(PartialEq, Debug)]
pub enum Trouble {
    /// The TV has to be paired first, or once more.
    Pair,
    Other(String),
}

fn other<T>(text: impl Into<String>) -> Result<T, Trouble> {
    Err(Trouble::Other(text.into()))
}

/// What goes on, for whoever shows it, and whether the user has had enough.
#[derive(Default)]
pub struct Course {
    text: Mutex<String>,
    stop: AtomicBool,
}

impl Course {
    pub const fn new() -> Self {
        Self { text: Mutex::new(String::new()), stop: AtomicBool::new(false) }
    }
    pub fn begin(&self) {
        self.stop.store(false, Ordering::Relaxed);
        self.tell("Looking at the TV…");
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    pub fn text(&self) -> String {
        self.text.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn tell(&self, text: &str) {
        *self.text.lock().unwrap_or_else(|e| e.into_inner()) = text.into();
    }
    fn going(&self) -> Result<(), Trouble> {
        if self.stopped() { other("Stopped. You can start again at any time.") } else { Ok(()) }
    }
}

// --- what is saved ---

static SAVED: Mutex<()> = Mutex::new(());

/// This device's key. A TV remembers it, so it is made once.
fn key() -> Option<Key> {
    let _one = SAVED.lock().unwrap_or_else(|e| e.into_inner());
    let file = store::folder().join("adb");
    if let Some(k) = info::load::<Vec<u8>>(&file).and_then(|b| Key::read(&b)) {
        return Some(k);
    }
    let new = Key::new()?;
    info::save(&file, &new.bytes());
    Some(new)
}

fn list() -> std::path::PathBuf {
    store::folder().join("androids")
}

/// The last one is the one that was chosen last.
pub fn tvs() -> Vec<Television> {
    info::load(&list()).unwrap_or_default()
}

fn keep(tv: &Television) {
    let _one = SAVED.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = tvs();
    // One that was only chosen has no number yet.
    all.retain(|t| if tv.id.is_empty() || t.id.is_empty() { t.ip != tv.ip } else { t.id != tv.id });
    all.push(tv.clone());
    info::save(&list(), &all);
}

/// Only here: nothing changes on the TV.
pub fn forget(tv: &str) {
    let _one = SAVED.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = tvs();
    all.retain(|t| t.id != tv);
    info::save(&list(), &all);
}

// --- finding it ---

/// Whether that is an address as a home network has them.
pub fn is_address(ip: &str) -> bool {
    matches!(ip.parse(), Ok(IpAddr::V4(a)) if a.is_private() || a.is_loopback() || a.is_link_local())
}

/// Does this with many at the same time, and returns what came of it in the same order.
pub(crate) fn beside<T: Sync, U: Send>(all: &[T], many: usize, work: impl Fn(&T) -> Option<U> + Sync) -> Vec<U> {
    let next = AtomicUsize::new(0);
    let found = Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..many.min(all.len()) {
            s.spawn(|| {
                while let Some((n, one)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|n| Some((n, all.get(n)?))) {
                    if let Some(u) = work(one) {
                        found.lock().unwrap_or_else(|e| e.into_inner()).push((n, u));
                    }
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap_or_else(|e| e.into_inner());
    found.sort_by_key(|(n, _)| *n);
    found.into_iter().map(|(_, u)| u).collect()
}

/// Older TVs with debugging turned on, in the home network of this address: the address and name of each.
pub fn find(own: &str, course: &Course) -> Vec<(String, String)> {
    let Some((net, _)) = own.rsplit_once('.').filter(|_| is_address(own)) else { return vec![] };
    let all: Vec<String> = (1..255).map(|n| format!("{net}.{n}")).filter(|ip| ip != own).collect();
    beside(&all, 64, |ip| {
        let at = SocketAddr::new(ip.parse().ok()?, OLDER);
        (!course.stopped() && TcpStream::connect_timeout(&at, Duration::from_millis(900)).is_ok() && adb::is_one(at)).then(|| (ip.clone(), name_of(ip)))
    })
}

/// The name that the TV tells to phones that send it videos, or its address.
pub fn name_of(ip: &str) -> String {
    let ask = || -> Option<String> {
        let mut s = TcpStream::connect_timeout(&SocketAddr::new(ip.parse().ok()?, 8008), Duration::from_millis(900)).ok()?;
        s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        s.write_all(format!("GET /setup/eureka_info?params=name HTTP/1.0\r\nHost: {ip}\r\n\r\n").as_bytes()).ok()?;
        let mut said = vec![];
        let _ = s.take(20_000).read_to_end(&mut said);
        let text = String::from_utf8_lossy(&said).to_string();
        let j: serde_json::Value = serde_json::from_str(&text[text.find('{')?..]).ok()?;
        clean(j["name"].as_str()?)
    };
    ask().unwrap_or_else(|| format!("Android TV, {ip}"))
}

/// What a device says of itself, fit to be shown.
fn clean(name: &str) -> Option<String> {
    let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
    let name = name.trim();
    (!name.is_empty() && name != "null").then(|| name.to_string())
}

// --- the file, for a device that has no copy of its own ---

/// The newest version for a kind of TV, as the project's page names it.
#[derive(Deserialize, Clone, Debug)]
pub struct Newest {
    #[serde(alias = "name")]
    pub version: String,
    /// What Android goes by.
    #[serde(default)]
    pub code: i64,
    link: String,
    sha256: String,
    size: u64,
}

const PROJECT: &str = "https://raw.githubusercontent.com/mattira-elkjop/IPanaTV/main";
const OFFLINE: &str = "The app for the TV couldn't be downloaded. Check this device's internet connection, then try again.";

impl Newest {
    /// `kind` is "android" or "tizen".
    pub fn look(kind: &str) -> Result<Self, String> {
        let from = std::env::var("IPANATV_TV_APPS").ok().filter(|_| cfg!(debug_assertions)).unwrap_or(PROJECT.into());
        let new: Self = crate::net::fetch_bytes(&format!("{from}/{kind}/latest.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).ok_or(OFFLINE)?;
        if (1..=200_000_000).contains(&new.size) { Ok(new) } else { Err(OFFLINE.into()) }
    }

    /// Fetches it, and lets nothing pass that isn't exactly the file that was named.
    pub fn fetch(&self, course: &Course) -> Result<Vec<u8>, String> {
        let mut from = crate::net::source(&self.link).map_err(|_| OFFLINE)?.take(self.size + 1);
        let (mut all, mut part) = (vec![], vec![0; 1 << 16]);
        loop {
            if course.stopped() {
                return Err("Stopped. You can start again at any time.".into());
            }
            let n = from.read(&mut part).map_err(|_| OFFLINE)?;
            if n == 0 {
                break;
            }
            all.extend(&part[..n]);
            course.tell(&format!("Downloading IPanaTV {}… {} %", self.version, all.len() as u64 * 100 / self.size));
        }
        if all.len() as u64 != self.size || crate::secret::sha256(&all).is_none_or(|s| !s.eq_ignore_ascii_case(&self.sha256)) {
            return Err("The app for the TV arrived damaged. Try again.".into());
        }
        Ok(all)
    }

    /// The same as a file, which stays for the next try or the next TV until `tidy`.
    pub fn file(&self, course: &Course) -> Result<std::path::PathBuf, String> {
        let file = store::folder().join("tv-app.apk");
        let same = std::fs::read(&file).ok().and_then(|b| crate::secret::sha256(&b)).is_some_and(|s| s.eq_ignore_ascii_case(&self.sha256));
        if !same {
            store::write(&file, &self.fetch(course)?).map_err(|_| "The app for the TV couldn't be saved. Free up space on this device, then try again.")?;
        }
        Ok(file)
    }
}

/// Deletes the file again.
pub fn tidy() {
    let _ = std::fs::remove_file(store::folder().join("tv-app.apk"));
}

// --- pairing ---

/// Pairs with the TV that shows these digits, at the address that it shows with them.
pub fn pair(ip: &str, port: u16, digits: &str) -> Result<(), String> {
    let digits: String = digits.chars().filter(char::is_ascii_digit).collect();
    if digits.len() != 6 {
        return Err("The code has 6 digits.".into());
    }
    let at = ip.parse().ok().filter(|_| is_address(ip) && port > 0).map(|ip| SocketAddr::new(ip, port)).ok_or("This isn't an address. It looks like 192.168.1.20:37123.")?;
    let key = key().ok_or("The key for the TV couldn't be made. Restart this device, then try again.")?;
    match adb::pair(at, &digits, &key) {
        Ok(true) => {
            if !tvs().iter().any(|t| t.ip == ip) {
                keep(&Television { name: name_of(ip), ip: ip.into(), ..Default::default() });
            }
            Ok(())
        }
        Ok(false) => Err("The code is wrong. Type the one that the TV shows now.".into()),
        Err(_) => Err("The TV doesn't answer there. Keep the page with the code open on the TV, and check that both are on the same network.".into()),
    }
}

/// An older TV was chosen: it needs no code.
pub fn choose(ip: &str) {
    if let Some(known) = tvs().into_iter().rev().find(|t| t.ip == ip) {
        keep(&known);
    } else {
        keep(&Television { name: name_of(ip), ip: ip.into(), port: OLDER, ..Default::default() });
    }
}

// --- installing ---

pub struct Done {
    pub name: String,
    pub version: String,
    /// It was there before, and nothing was sent.
    pub already: bool,
}

/// Where it answers. `hint` is what the network tells, if it does. A newer TV has another port each time.
fn door(ip: IpAddr, hint: u16, saved: u16, course: &Course) -> Option<SocketAddr> {
    let quick = [hint, saved, OLDER].into_iter().filter(|p| *p > 0).map(|p| SocketAddr::new(ip, p)).find(|at| adb::is_one(*at));
    quick.or_else(|| {
        // Windows asks three times at every closed door.
        course.tell(if cfg!(windows) { "Looking for the way into the TV… This can take a few minutes." } else { "Looking for the way into the TV…" });
        let ports: Vec<u16> = NEWER.collect();
        let found = AtomicBool::new(false);
        beside(&ports, 96, |p| {
            let at = SocketAddr::new(ip, *p);
            let good = !course.stopped() && !found.load(Ordering::Relaxed) && TcpStream::connect_timeout(&at, Duration::from_millis(700)).is_ok() && adb::is_one(at);
            good.then(|| {
                found.store(true, Ordering::Relaxed);
                at
            })
        })
        .into_iter()
        .next()
    })
}

/// Everything between a tap on Install and IPanaTV on the TV. An update is the same: the watch history stays.
/// It never removes the app there. `code` and `version` are of the file, `port` is a hint or 0.
pub fn install(ip: &str, port: u16, file: &Path, code: i64, version: &str, course: &Course) -> Result<Done, Trouble> {
    let Ok(at) = ip.parse::<IpAddr>() else { return other("Find your TV first.") };
    let Some(key) = key() else { return other("The key for the TV couldn't be made. Restart this device, then try again.") };
    let saved = tvs().into_iter().rev().find(|t| t.ip == ip).unwrap_or_default();
    course.going()?;
    if !reaches(at, &[port, saved.port, OLDER]) && !is_on(at) {
        return other("The TV doesn't answer. Turn it on and check that it's on the same network as this device. If its address has changed, find it again.");
    }
    let Some(at) = door(at, port, saved.port, course) else {
        course.going()?;
        return other("The TV doesn't let this device in. Check that debugging is turned on there, as in step 1. Some TVs turn it off again after a restart.");
    };
    let (mut unpaired, mut sent, mut n) = (0, false, 0);
    let (id, name, already) = loop {
        course.going()?;
        // What was begun is done anew: the file is written over, and what is installed already is found so.
        let broken = match Adb::open(at, &key, &|| course.tell("Your TV now asks whether to allow debugging. Choose Always allow, and then Allow.")) {
            Ok(Opened::Here(mut adb)) => {
                course.tell("Looking at the TV…");
                match send(&mut adb, file, code, version, &mut sent, course) {
                    Ok(done) => break done?,
                    Err(e) if e.kind() == ErrorKind::NotFound => return other("This device can't read its own copy of IPanaTV. Restart it, then try again."),
                    Err(e) => e,
                }
            }
            // Just after pairing the TV may still be writing it down.
            Ok(Opened::Unpaired) if unpaired == 2 => return Err(Trouble::Pair),
            Ok(Opened::Unpaired) => {
                unpaired += 1;
                std::thread::sleep(Duration::from_millis(700));
                continue;
            }
            Ok(Opened::Refused) => return other("Nobody has allowed it on the TV. Try again, and choose Allow when the TV asks."),
            Err(e) => e,
        };
        course.going()?;
        n += 1;
        if n == 3 {
            return other(format!("The connection to the TV broke off ({broken}). Check that the TV is on and the Wi-Fi works, then try again. The watch history on the TV is safe."));
        }
        course.tell("The connection to the TV broke off. Trying again…");
        std::thread::sleep(Duration::from_secs(2));
    };
    let name = name.unwrap_or_else(|| if saved.name.is_empty() { format!("Android TV, {ip}") } else { saved.name.clone() });
    if saved.id.is_empty() {
        forget_unnamed(ip);
    }
    keep(&Television { id: if id.is_empty() { ip.into() } else { id }, name: name.clone(), ip: ip.into(), port: at.port(), version: version.into() });
    Ok(Done { name, version: version.into(), already: already && !sent })
}

fn forget_unnamed(ip: &str) {
    let _one = SAVED.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = tvs();
    all.retain(|t| !(t.id.is_empty() && t.ip == ip));
    info::save(&list(), &all);
}

fn reaches(ip: IpAddr, ports: &[u16]) -> bool {
    ports.iter().filter(|p| **p > 0).any(|p| TcpStream::connect_timeout(&SocketAddr::new(ip, *p), Duration::from_millis(1500)).is_ok())
}

/// One that is on refuses what it has no use for. One that is off says nothing at all.
fn is_on(ip: IpAddr) -> bool {
    (0..2).any(|_| match TcpStream::connect_timeout(&SocketAddr::new(ip, 9), Duration::from_secs(2)) {
        Ok(_) => true,
        Err(e) => e.kind() == ErrorKind::ConnectionRefused,
    }) || reaches(ip, &[8008, 8009])
}

type Sent = (String, Option<String>, bool);

fn send(adb: &mut Adb, file: &Path, code: i64, version: &str, sent: &mut bool, course: &Course) -> std::io::Result<Result<Sent, Trouble>> {
    let size = std::fs::metadata(file)?.len().max(1);
    let sdk = adb.shell("getprop ro.build.version.sdk", SOON)?;
    let id = adb.shell("getprop ro.serialno", SOON)?;
    let id: String = id.chars().filter(|c| c.is_ascii_graphic()).take(64).collect();
    let name = clean(&adb.shell("settings get global device_name", SOON)?);
    let name = match name {
        Some(n) => Some(n),
        None => clean(&adb.shell("getprop ro.product.model", SOON)?),
    };
    if sdk.parse::<u32>().is_ok_and(|n| n < OLDEST) {
        let has = clean(&adb.shell("getprop ro.build.version.release", SOON)?).unwrap_or_default();
        return Ok(other(format!("IPanaTV needs Android 8 or newer, and this TV has Android {has}. Look for an update in the TV's settings.")));
    }
    let now = adb.shell(&format!("dumpsys package {APP} | grep versionCode="), SOON)?;
    let now = now.split("versionCode=").nth(1).and_then(|s| s.split_whitespace().next()).and_then(|n| n.parse::<i64>().ok());
    if now.is_some_and(|n| n > code) {
        return Ok(other("The TV has a newer IPanaTV than this device. Update IPanaTV here first: Settings, About."));
    }
    if now == Some(code) {
        return Ok(Ok((id, name, true)));
    }
    // Android closes the app for it.
    if now.is_some() && adb.shell(&format!("dumpsys activity services {APP} | grep RecordService"), SOON)?.contains("ServiceRecord") {
        return Ok(other("IPanaTV is recording on the TV. Try again when the recording is finished."));
    }
    let mut from = std::fs::File::open(file)?;
    let pushed = adb.push(&mut from, THERE, &mut |n| {
        course.tell(&format!("Sending IPanaTV {version} to the TV… {} %", n * 100 / size));
        !course.stopped()
    });
    if let Err(why) = pushed? {
        let _ = adb.shell(&format!("rm -f {THERE}"), SOON);
        return Ok(other(if why.contains("No space") { FULL.into() } else { format!("The TV didn't take the file ({}). Restart the TV, then try again.", clean(&why).unwrap_or_default()) }));
    }
    course.tell("Installing on the TV… If the TV asks something, allow it there.");
    *sent = true;
    let said = adb.shell(&format!("pm install -r {THERE}"), Duration::from_secs(300));
    let _ = adb.shell(&format!("rm -f {THERE}"), SOON);
    if let Some(wrong) = refusal(&said?) {
        return Ok(other(wrong));
    }
    course.tell("Opening IPanaTV on the TV…");
    let _ = adb.shell(&format!("am start -n {APP}/{APP}.MainActivity"), SOON);
    Ok(Ok((id, name, false)))
}

const FULL: &str = "The TV has no room for IPanaTV. Delete an app on the TV that you don't use, then try again.";

/// What the TV's answer means, or nothing if it is installed.
pub fn refusal(said: &str) -> Option<String> {
    if said.lines().any(|l| l.trim() == "Success") {
        return None;
    }
    let has = |s: &str| said.contains(s);
    Some(if has("INSUFFICIENT_STORAGE") || has("No space") || has("not enough space") {
        FULL.into()
    } else if has("UPDATE_INCOMPATIBLE") || has("SHARED_USER_INCOMPATIBLE") {
        "The TV has an IPanaTV that was signed with another key, so this one can't replace it. Save a backup there, delete it, and try again.".into()
    } else if has("VERSION_DOWNGRADE") {
        "The TV has a newer IPanaTV than this device. Update IPanaTV here first: Settings, About.".into()
    } else if has("VERIFICATION") {
        "Google's check on the TV stopped the installation. Try again, and allow it if the TV asks.".into()
    } else if has("USER_RESTRICTED") || has("ABORTED") {
        "The installation was refused on the TV. Try again, and allow it there. Some TVs have a setting for that beside the one for debugging.".into()
    } else if has("NO_MATCHING_ABIS") {
        "This TV has a processor that IPanaTV doesn't run on.".into()
    } else {
        let why = said.split('[').nth(1).and_then(|s| s.split([']', ':']).next()).and_then(clean).unwrap_or_else(|| "no answer".into());
        format!("The TV didn't install IPanaTV ({why}). Restart the TV, then try again.")
    })
}

#[cfg(test)]
#[path = "tests/installer.rs"]
pub mod tests;
