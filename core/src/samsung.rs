//! Puts IPanaTV on a Samsung TV: everything between a click on Install and the app on the TV. The phone app has the
//! same in Kotlin (`android/…/samsung/`), with the same saved forms and the same words: change both.
//!
//! A Samsung TV only takes apps that are signed for it. The author's certificate says whose app it is, and a TV takes
//! an update only with the same one. So it is made once and never replaced, unless the user asks for that, and even
//! then it is kept beside the new one. The distributor's only says which TVs may install it, ends after about a year,
//! and can be made again.
//!
//! This never removes the app from a TV, never makes a second author's key while there is one, and has everything
//! saved before the TV is asked for anything. So it can break off anywhere and simply be started again.
pub mod certificates;
mod package;
mod sdb;

use crate::installer::{Course, beside, is_address};
use crate::{secret, store};
use certificates::{Certificate, Identity, Private, ask_author, ask_distributor};
use package::{APP, Package};
use sdb::Sdb;
use serde::{Deserialize, Serialize};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::{Mutex, atomic::{AtomicBool, Ordering}, mpsc};
use std::time::Duration;

const DAY: i64 = 24 * 3_600_000;
/// So many TVs fit into one of Samsung's certificates.
const MOST: usize = 10;
const SOON: Duration = Duration::from_secs(15);

/// What went wrong and what to do next, in words for the user.
#[derive(Clone, PartialEq, Debug)]
pub enum Trouble {
    Stopped,
    /// The TV doesn't accept the certificate, so the next installation asks for a new one.
    Certificate(String),
    Other(String),
}

impl Trouble {
    pub fn text(&self) -> &str {
        match self {
            Trouble::Stopped => "Stopped. Nothing is lost, and you can start again at any time.",
            Trouble::Certificate(s) | Trouble::Other(s) => s,
        }
    }
}

fn other<T>(text: impl Into<String>) -> Result<T, Trouble> {
    Err(Trouble::Other(text.into()))
}

// --- what is saved ---

static SAVED: Mutex<()> = Mutex::new(());

/// What a saved file turned out to be.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Found {
    Nothing,
    /// There is one, and it can't be read right now. It may well be good.
    Locked,
    /// There is one, and it will never open.
    Damaged,
    Here,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Taken {
    New,
    Same,
    /// A different one is here already, and stays.
    Other,
    Wrong,
    Failed,
}

/// A TV that was chosen or installed to. `ends` is when the certificate ends that the app was installed there with, in
/// milliseconds since 1970, and `mark` what the TV tells about itself without being asked for its number.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Known {
    pub id: String,
    pub name: String,
    pub ip: String,
    pub version: String,
    pub ends: i64,
    pub mark: String,
}

impl Known {
    /// The numbers say it if both are known. Addresses move from one TV to another, and names are often alike.
    fn same(&self, o: &Known) -> bool {
        match () {
            _ if !self.id.is_empty() && !o.id.is_empty() => self.id == o.id,
            _ if !self.mark.is_empty() && !o.mark.is_empty() => self.mark == o.mark,
            _ => self.ip == o.ip,
        }
    }
    /// Its certificate has ended, or ends within a month.
    pub fn is_due(&self, now: i64) -> bool {
        !self.version.is_empty() && self.ends > 0 && days_left(self.ends, now).is_some()
    }
}

/// The user's keys and certificates: small encrypted files, each in two copies that are written one after the other
/// and always in one step, so that a crash, a power cut or a damaged file leaves a good one.
pub struct Keys {
    folder: PathBuf,
}

impl Default for Keys {
    fn default() -> Self {
        Self { folder: store::folder().join("samsung") }
    }
}

const AUTHOR: &str = "author";
const DISTRIBUTOR: &str = "distributor";
const TVS: &str = "tvs";

impl Keys {
    #[cfg(test)]
    pub fn at(folder: &Path) -> Self {
        Self { folder: folder.into() }
    }

    fn copies(&self, name: &str) -> [PathBuf; 2] {
        ["dat", "copy"].map(|end| self.folder.join(format!("{name}.{end}")))
    }

    fn read(&self, name: &str) -> (Found, Vec<u8>) {
        let ready = secret::ready(&store::folder());
        let (mut locked, mut damaged) = (false, false);
        let all = self.copies(name);
        for f in &all {
            let sealed = match store::read(f) {
                Ok(b) => b,
                Err(e) => {
                    locked |= e.kind() != ErrorKind::NotFound;
                    continue;
                }
            };
            if !ready {
                locked = true;
            } else if let Some(bytes) = secret::open(&store::folder(), &sealed) {
                for o in all.iter().filter(|o| *o != f && std::fs::read(o).ok().as_ref() != Some(&sealed)) {
                    let _ = store::write(o, &sealed);
                }
                return (Found::Here, bytes);
            } else {
                damaged = true;
            }
        }
        (if locked { Found::Locked } else if damaged { Found::Damaged } else { Found::Nothing }, vec![])
    }

    /// False if it isn't certain that it can be read again.
    fn write(&self, name: &str, bytes: &[u8]) -> bool {
        let Some(sealed) = secret::seal(&store::folder(), bytes) else { return false };
        self.copies(name).iter().all(|f| store::write(f, &sealed).is_ok()) && self.read(name) == (Found::Here, bytes.to_vec())
    }

    /// Moves both copies out of the way, and returns their new name. Nothing is deleted.
    fn aside(&self, name: &str) -> Option<String> {
        let then = (1..).map(|n| format!("{name}.before{n}")).find(|n| self.copies(n).iter().all(|f| !f.exists()))?;
        self.rename(name, &then).then_some(then)
    }

    fn rename(&self, name: &str, to: &str) -> bool {
        self.copies(name).iter().zip(self.copies(to)).all(|(now, then)| !now.exists() || std::fs::rename(now, then).is_ok())
    }

    /// The author's, or why there is none.
    fn author(&self) -> (Found, Option<Identity>) {
        let (found, bytes) = self.read(AUTHOR);
        match Identity::read(&String::from_utf8_lossy(&bytes)) {
            _ if found != Found::Here => (found, None),
            Some(who) => (found, Some(who)),
            None => (Found::Damaged, None),
        }
    }

    pub fn found(&self) -> Found {
        self.author().0
    }

    /// Keeps a new one, only where there is none at all.
    fn keep(&self, author: &Identity) -> bool {
        let _one = SAVED.lock().unwrap_or_else(|e| e.into_inner());
        self.read(AUTHOR).0 == Found::Nothing && self.write(AUTHOR, author.json().to_string().as_bytes())
    }

    /// The author's key and certificate as plain text, for whoever encrypts them: the key file and the sync.
    pub fn give(&self) -> Option<String> {
        self.author().1.map(|a| a.json().to_string())
    }

    /// Whether that is the key which is here.
    pub fn holds(&self, text: &str) -> bool {
        matches!((self.author().1, Identity::read(text)), (Some(a), Some(b)) if a.chain[0] == b.chain[0])
    }

    /// Takes what `give` gave on this or another device. A different one that is here already stays, unless `instead`
    /// says that the user wants that. Then the one before is put aside.
    pub fn take(&self, text: &str, instead: bool) -> Taken {
        let Some(new) = Identity::read(text) else { return Taken::Wrong };
        let _one = SAVED.lock().unwrap_or_else(|e| e.into_inner());
        let (found, now) = self.author();
        if now.is_some_and(|n| n.chain[0] == new.chain[0]) {
            return Taken::Same;
        }
        let mut before = None;
        if found != Found::Nothing {
            if !instead {
                return Taken::Other;
            }
            before = self.aside(AUTHOR);
            if before.is_none() {
                return Taken::Failed;
            }
        }
        if self.write(AUTHOR, new.json().to_string().as_bytes()) {
            return Taken::New;
        }
        // The one before is still better than none.
        if let Some(b) = before.filter(|_| self.read(AUTHOR).0 == Found::Nothing) {
            self.rename(&b, AUTHOR);
        }
        Taken::Failed
    }

    /// Takes the key from the user's sync, where there is none here: with a new one, TVs would take no updates.
    pub fn adopt(&self, shared: &[String]) -> bool {
        self.found() == Found::Nothing && shared.iter().any(|k| self.take(k, false) == Taken::New)
    }

    /// Makes room for a new one, after one that will never open again.
    pub fn give_up(&self) -> bool {
        let _one = SAVED.lock().unwrap_or_else(|e| e.into_inner());
        self.author().0 == Found::Damaged && self.aside(AUTHOR).is_some()
    }

    /// The distributor's certificate with the TVs that it is for.
    fn distributor(&self) -> Option<(Identity, Vec<String>)> {
        let text = String::from_utf8(self.read(DISTRIBUTOR).1).ok()?;
        let j: serde_json::Value = serde_json::from_str(&text).ok()?;
        Some((Identity::read(&text)?, j["tvs"].as_array()?.iter().filter_map(|t| Some(t.as_str()?.to_string())).collect()))
    }

    fn keep_distributor(&self, who: &Identity, tvs: &[String]) -> bool {
        let mut j = who.json();
        j["tvs"] = tvs.into();
        self.write(DISTRIBUTOR, j.to_string().as_bytes())
    }

    /// The last one is the chosen one.
    pub fn tvs(&self) -> Vec<Known> {
        serde_json::from_slice(&self.read(TVS).1).unwrap_or_default()
    }

    fn save(&self, all: &[Known]) {
        self.write(TVS, &serde_json::to_vec(all).unwrap_or_default());
    }

    fn keep_tv(&self, tv: Known) {
        let _one = SAVED.lock().unwrap_or_else(|e| e.into_inner());
        // One that was only looked at makes room first.
        let mut all: Vec<Known> = self.tvs().into_iter().filter(|o| !o.same(&tv) && (!o.version.is_empty() || o.ip != tv.ip)).collect();
        all.sort_by_key(|t| !t.version.is_empty());
        all.drain(..all.len().saturating_sub(9));
        all.push(tv);
        self.save(&all);
    }

    /// Only here: nothing changes on the TV.
    pub fn forget(&self, tv: &Known) {
        let _one = SAVED.lock().unwrap_or_else(|e| e.into_inner());
        self.save(&self.tvs().into_iter().filter(|o| !o.same(tv)).collect::<Vec<_>>());
    }

    /// The user has chosen this TV. Its address may be another one than last time.
    pub fn choose(&self, tv: &Television) {
        let all = self.tvs();
        let by_mark = all.iter().rev().find(|t| !tv.mark.is_empty() && t.mark == tv.mark);
        let old: Vec<&Known> = all.iter().filter(|t| tv.mark.is_empty() || t.mark.is_empty()).collect();
        let known = by_mark.or_else(|| old.iter().rev().find(|t| t.ip == tv.ip).copied()).or_else(|| {
            let mut named = old.iter().filter(|t| t.name == tv.name);
            named.next().copied().filter(|_| named.next().is_none())
        });
        self.keep_tv(Known { name: tv.name.clone(), ip: tv.ip.clone(), mark: tv.mark.clone(), ..known.cloned().unwrap_or_default() });
    }
}

/// Days until the certificate ends, if that is less than a month away. Negative after it.
fn days_left(ends: i64, now: i64) -> Option<i64> {
    Some((ends - now).div_euclid(DAY)).filter(|d| *d < 30)
}

/// What to remind of, or nothing. Each TV has the certificate that it was installed with.
pub fn reminder(tvs: &[Known], now: i64) -> String {
    let mut due: Vec<&Known> = tvs.iter().filter(|t| t.is_due(now)).collect();
    due.sort_by_key(|t| t.ends);
    let when = |t: &Known| match days_left(t.ends, now).unwrap_or(0) {
        ..0 => "has ended".into(),
        0 => "ends today".into(),
        1 => "ends in 1 day".into(),
        n => format!("ends in {n} days"),
    };
    match &due[..] {
        [] => String::new(),
        [one] => format!("The certificate for IPanaTV on {} {}. Renew it in Settings, Install on a TV.", one.name, when(one)),
        all => format!("Certificates to renew in Settings, Install on a TV: {}.", all.iter().map(|t| format!("{} ({})", t.name, when(t))).collect::<Vec<_>>().join(", ")),
    }
}

/// The file that the user keeps the author's key in, encrypted with a password. The phone app reads it too.
pub const KEY_FILE: &str = "IPanaTV Samsung TV.key";
const KEY_MARK: &[u8] = b"IPanaTV Samsung 1\n";

pub fn seal_key(password: &str, key: &str) -> Option<Vec<u8>> {
    secret::seal_as(KEY_MARK, password, key.as_bytes())
}

pub fn is_key_file(file: &[u8]) -> bool {
    file.starts_with(KEY_MARK) && file.len() > KEY_MARK.len() + 48
}

/// None if the password is another one, or the file is damaged.
pub fn open_key(password: &str, file: &[u8]) -> Option<String> {
    String::from_utf8(secret::open_as(KEY_MARK, password, file)?).ok()
}

// --- the TV ---

/// Where a TV answers. Only tests use others.
#[derive(Clone, Copy)]
struct Ports {
    info: u16,
    sdb: u16,
}

const PORTS: Ports = Ports { info: 8001, sdb: 26101 };

/// What a Samsung TV tells about itself to anyone in the home network.
#[derive(Clone, Debug)]
pub struct Television {
    pub ip: String,
    pub name: String,
    pub model: String,
    mark: String,
    /// Whether developer mode is on, if it says so, and for which address.
    developer: Option<bool>,
    meant: String,
    open: bool,
}

impl Television {
    /// What still has to be done on the TV, or nothing if it is ready. `own` is this device's address.
    pub fn lacks(&self, own: &str) -> Option<String> {
        match self.developer {
            Some(false) => Some(format!("Developer mode is off on the TV. Turn it on as in step 1 and type {own} there.")),
            Some(true) if !self.meant.is_empty() && self.meant != own => Some(format!("The TV waits for another device: {}. Turn on developer mode again as in step 1 and type {own}, this device's address. Then restart the TV.", self.meant)),
            _ if !self.open => Some("The TV isn't ready yet. Hold the power button on its remote until it restarts, then try again. Turning it off and on is not enough.".into()),
            _ => None,
        }
    }
}

fn reaches(ip: &str, port: u16, wait: u64) -> bool {
    ip.parse().is_ok_and(|ip| TcpStream::connect_timeout(&SocketAddr::new(ip, port), Duration::from_millis(wait)).is_ok())
}

/// Nothing if there is no Samsung TV at this address, or it is off.
pub fn look(ip: &str) -> Option<Television> {
    look_at(ip, PORTS)
}

fn look_at(ip: &str, ports: Ports) -> Option<Television> {
    let open = reaches(ip, ports.sdb, 1500);
    let said = || -> Option<serde_json::Value> {
        let mut text = vec![];
        let answer = crate::ask::Request::new("GET", &format!("http://{ip}:{}/api/v2/", ports.info)).within(Duration::from_secs(5)).send(&[]).ok()?;
        // Other devices answer there too, some with a page.
        answer.into_reader().take(100_000).read_to_end(&mut text).ok()?;
        serde_json::from_slice::<serde_json::Value>(&text).ok().map(|j| j["device"].clone()).filter(|d| d.is_object())
    };
    let tv = Television { ip: ip.into(), name: "Samsung TV".into(), model: String::new(), mark: String::new(), developer: None, meant: String::new(), open };
    let Some(said) = reaches(ip, ports.info, 1500).then(said).flatten() else { return open.then_some(tv) };
    let get = |key: &str| said[key].as_str().unwrap_or("").to_string();
    // Names come with signs written as in web pages.
    let name = [("&quot;", "\""), ("&#39;", "'"), ("&lt;", "<"), ("&gt;", ">"), ("&amp;", "&")].iter().fold(get("name"), |n, (a, b)| n.replace(a, b));
    let mode = get("developerMode");
    Some(Television {
        name: if name.trim().is_empty() { tv.name } else { name }, model: get("modelName"), mark: get("id"),
        developer: (!mode.is_empty()).then(|| mode == "1"), meant: get("developerIP"), ..tv
    })
}

/// Looks at every address of the home network that this device is in.
pub fn find(own: &str, course: &Course) -> Vec<Television> {
    find_at(own, PORTS, course)
}

fn find_at(own: &str, ports: Ports, course: &Course) -> Vec<Television> {
    let Some((net, _)) = own.rsplit_once('.').filter(|_| is_address(own)) else { return vec![] };
    let all: Vec<String> = (1..255).map(|n| format!("{net}.{n}")).filter(|ip| ip != own).collect();
    beside(&all, 64, |ip| (!course.stopped() && (reaches(ip, ports.info, 900) || reaches(ip, ports.sdb, 900))).then(|| look_at(ip, ports)).flatten())
}

/// The address that this device has for that TV. Nothing is sent for it.
pub fn own_address(ip: &str) -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect((ip, 8001)).ok()?;
    Some(socket.local_addr().ok()?.ip()).filter(|ip| !ip.is_unspecified()).map(|ip| ip.to_string())
}

// --- Samsung ---

/// What Samsung hands over after the sign-in. Only kept in memory, until the certificates are there.
#[derive(Clone)]
struct Token {
    access: String,
    user: String,
    mail: String,
}

/// Samsung sends the browser nowhere but there.
const PORT: u16 = 4794;
const CALLBACK: &str = "/signin/callback";
/// Samsung hands it back as it is. Others use the same, so it is certain to be accepted.
const STATE: &str = "accountcheckdogeneratedstatetext";
/// Samsung's own page for signing in.
pub const SIGN_IN: &str = "https://account.samsung.com/accounts/be1dce529476c1a6d407c4c7578c31bd/signInGate?locale=&clientId=v285zxnl3h&redirect_uri=http%3A%2F%2Flocalhost%3A4794%2Fsignin%2Fcallback&state=accountcheckdogeneratedstatetext&tokenType=TOKEN";

fn decode(text: &str) -> Option<String> {
    let (from, mut out, mut n) = (text.as_bytes(), vec![], 0);
    while n < from.len() {
        if from[n] == b'%' {
            out.push(u8::from_str_radix(text.get(n + 1..n + 3)?, 16).ok()?);
            n += 3;
        } else {
            out.push(from[n]);
            n += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The field `code` holds everything as JSON. Another state than ours comes from some other page.
fn token(form: &str) -> Option<Token> {
    let field = |name: &str| form.split('&').find_map(|f| decode(f.split_once('=').filter(|f| f.0 == name)?.1));
    if field("state").is_some_and(|s| s != STATE) {
        return None;
    }
    let j: serde_json::Value = serde_json::from_str(&field("code")?).ok()?;
    let get = |key: &str| j[key].as_str().unwrap_or("").trim().to_string();
    Some(Token { access: get("access_token"), user: get("userId"), mail: get("inputEmailID").replace("%40", "@") }).filter(|t| !t.access.is_empty() && !t.user.is_empty())
}

/// Waits for the end of the sign-in. The user signs in on Samsung's own page in the browser, so the app never sees the
/// password. Samsung's page then sends the browser to `localhost`, which is this device. Nothing outside of it can
/// reach these sockets.
struct Door {
    came: mpsc::Receiver<Token>,
    over: std::sync::Arc<AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Door {
    fn open(port: u16) -> Result<Self, Trouble> {
        let (send, came) = mpsc::channel();
        let over = std::sync::Arc::new(AtomicBool::new(false));
        // Browsers may take either address for `localhost`.
        let sockets: Vec<TcpListener> = ["127.0.0.1", "::1"].iter().filter_map(|ip| TcpListener::bind((*ip, port)).ok()).filter(|s| s.set_nonblocking(true).is_ok()).collect();
        if sockets.is_empty() {
            return other("Another program is in the way of the sign-in. Restart this device, then try again.");
        }
        let threads = sockets.into_iter().map(|s| {
            let (send, over) = (send.clone(), over.clone());
            std::thread::spawn(move || while !over.load(Ordering::Relaxed) {
                match s.accept() {
                    Ok((from, _)) => if let Some(t) = answer(from) { let _ = send.send(t); },
                    Err(_) => std::thread::sleep(Duration::from_millis(50)),
                }
            })
        }).collect();
        Ok(Self { came, over, threads })
    }

    fn wait(&self, course: &Course) -> Result<Token, Trouble> {
        loop {
            if let Ok(t) = self.came.recv_timeout(Duration::from_millis(200)) {
                return Ok(t);
            }
            if course.stopped() {
                return Err(Trouble::Stopped);
            }
        }
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
        self.threads.drain(..).for_each(|t| drop(t.join()));
    }
}

fn answer(mut socket: TcpStream) -> Option<Token> {
    socket.set_nonblocking(false).ok()?;
    socket.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut from = std::io::BufReader::new(socket.try_clone().ok()?);
    let (mut head, mut one) = (vec![], [0]);
    while !head.ends_with(b"\r\n\r\n") {
        from.read_exact(&mut one).ok()?;
        head.push(one[0]);
        if head.len() > 32_000 {
            return None;
        }
    }
    let head = String::from_utf8_lossy(&head).to_string();
    let mut first = head.split(' ');
    let (method, path) = (first.next()?, first.next()?);
    let (path, mut form) = path.split_once('?').map_or((path, String::new()), |(p, f)| (p, f.into()));
    if method == "POST" {
        let size = head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length"))?.1.trim().parse::<usize>().ok()).unwrap_or(0);
        let mut body = vec![0; Some(size).filter(|s| *s <= 100_000)?];
        from.read_exact(&mut body).ok()?;
        form = String::from_utf8(body).ok()?;
    }
    let token = (path == CALLBACK).then(|| token(&form)).flatten();
    let (code, said) = if token.is_some() { ("200 OK", "Signed in. Go back to IPanaTV.") } else { ("400 Bad Request", "The sign-in isn't finished. Go back to IPanaTV and try again.") };
    let page = format!("<!DOCTYPE html><html lang=\"en\"><meta name=\"viewport\" content=\"width=device-width\"><title>IPanaTV</title><body style=\"font:22px system-ui;margin:3em 1em;text-align:center\">{said}</html>");
    let _ = write!(socket, "HTTP/1.1 {code}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}", page.len());
    token
}

/// Everything that tests have their own of.
struct World {
    ports: Ports,
    /// Samsung's service for certificates.
    service: String,
    /// The public certificates of those at Samsung who give them.
    authorities: Vec<Certificate>,
    now: fn() -> i64,
    door: u16,
}

fn world() -> World {
    let authorities = [include_bytes!("samsung/author.pem").as_slice(), include_bytes!("samsung/distributor.pem")];
    World {
        ports: PORTS,
        service: "https://svdca.samsungqbe.com/apis/v3".into(),
        authorities: authorities.iter().flat_map(|a| Certificate::all(a)).collect(),
        now: || crate::now() * 1000,
        door: PORT,
    }
}

impl World {
    fn author(&self, token: &Token) -> Result<Identity, Trouble> {
        let (key, asked) = Private::new().and_then(|k| ask_author(&k).map(|a| (k, a))).ok_or(Trouble::Other("The key for the TV couldn't be made. Restart this device, then try again.".into()))?;
        let answer = self.ask("authors", token, &[], "author.csr", &asked)?;
        self.identity(key, &answer)
    }

    /// One certificate for all of the user's TVs.
    fn distributor(&self, token: &Token, tvs: &[String]) -> Result<Identity, Trouble> {
        if !token.mail.contains('@') || !token.mail.bytes().all(|c| c.is_ascii_graphic()) {
            return other("Your Samsung account has no email address, and Samsung needs one for the certificate. Add one at account.samsung.com, then try again.");
        }
        let (key, asked) = Private::new().and_then(|k| ask_distributor(&k, &token.mail, tvs).map(|a| (k, a))).ok_or(Trouble::Other("The key for the TV couldn't be made. Restart this device, then try again.".into()))?;
        let answer = self.ask("distributors", token, &[("privilege_level", "public"), ("developer_type", "Individual")], "distributor.csr", &asked)?;
        let who = self.identity(key, &answer)?;
        let named = &who.chain[0].tvs;
        if !named.is_empty() && !named.iter().any(|t| t.eq_ignore_ascii_case(&tvs[0])) {
            return other("Samsung's certificate is for another TV than yours. Find the TV again, then try again.");
        }
        Ok(who)
    }

    fn ask(&self, what: &str, token: &Token, more: &[(&str, &str)], name: &str, asked: &str) -> Result<Vec<u8>, Trouble> {
        let edge = "*****";
        let part = |head: &str, body: &str| format!("--{edge}\r\nContent-Disposition: form-data; {head}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n");
        let fields = [("access_token", token.access.as_str()), ("user_id", &token.user)].into_iter().chain(more.iter().copied()).chain([("platform", "VD")]);
        let body: String = fields.map(|(k, v)| part(&format!("name={k}"), v)).collect::<String>() + &part(&format!("name=csr; filename={name}"), asked) + &format!("--{edge}--\r\n");
        let (code, answer) = crate::net::send("POST", &format!("{}/{what}", self.service), None, &format!("multipart/form-data; boundary=\"{edge}\""), body.as_bytes())
            .map_err(|_| Trouble::Other("Samsung's certificate service couldn't be reached. Check this device's internet connection, then try again.".into()))?;
        if matches!(code, 401 | 403) {
            return other("Samsung didn't accept the sign-in. Try again and sign in once more.");
        }
        // It also says no with a 200.
        if code != 200 || Certificate::all(&answer).is_empty() {
            let text = String::from_utf8_lossy(&answer).replace(&token.access, "");
            let plain: String = text.split('<').enumerate().map(|(n, p)| if n == 0 { p } else { p.split_once('>').map_or("", |p| p.1) }).collect::<Vec<_>>().join(" ");
            let said: String = plain.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(150).collect();
            return other(format!("Samsung gave no certificate (answer {code}{}). Try again later. If it stays so, report it on the project's page.", if said.is_empty() { said } else { format!(": {said}") }));
        }
        Ok(answer)
    }

    /// Puts a certificate and the one above it together. A TV would refuse what doesn't fit, with less to go by.
    fn identity(&self, key: Private, answer: &[u8]) -> Result<Identity, Trouble> {
        let all = Certificate::all(answer);
        let Some(own) = all.iter().find(|c| c.is_for(&key)) else { return other("Samsung's answer doesn't have your certificate in it. Try again.") };
        let Some(above) = all.iter().chain(&self.authorities).find(|a| own.is_from(a)) else { return other("Samsung gives certificates in a new way that this version of IPanaTV doesn't know. Update IPanaTV here, then try again.") };
        Ok(Identity { chain: vec![own.clone(), above.clone()], key })
    }
}

// --- installing ---

#[derive(Debug)]
pub struct Done {
    pub name: String,
    pub version: String,
    pub ends: i64,
}

/// Puts this file on the TV, or the newer version over the older one there: the watch history stays. `browser` opens
/// `SIGN_IN` for the user, if that is needed.
pub fn install(keys: &Keys, ip: &str, file: &[u8], browser: &dyn Fn(), course: &Course) -> Result<Done, Trouble> {
    install_in(&world(), keys, ip, file, browser, course)
}

fn install_in(world: &World, keys: &Keys, ip: &str, file: &[u8], browser: &dyn Fn(), course: &Course) -> Result<Done, Trouble> {
    let going = || if course.stopped() { Err(Trouble::Stopped) } else { Ok(()) };
    let app = Package::read(file).map_err(|why| Trouble::Other(format!("This file can't be installed: {why}. Download the newest IPanaTV file for Samsung TVs and choose that one.")))?;
    // First what can fail without the user having done anything for it.
    let (found, own) = keys.author();
    match found {
        Found::Locked => return other("Your key for the TV can't be opened right now. Nothing is lost. Restart this device, then try again."),
        Found::Damaged => return other("Your key for the TV is damaged. Choose \"Restore the TV key\" and take it from your file."),
        _ => {}
    }
    course.tell("Looking at the TV…");
    let Some(me) = own_address(ip) else { return other("This device isn't connected to your home network. Connect it, then try again.") };
    let Some(tv) = look_at(ip, world.ports) else { return other("The TV doesn't answer. Turn it on and check that it's on the same network as this device. If its address has changed, find it again.") };
    if let Some(lacks) = tv.lacks(&me) {
        return other(lacks);
    }
    let id = on(world, ip, &me, |sdb| {
        if let Some(wrong) = older(&app.needs, &sdb.capability("platform_version")?) {
            return Ok(other(wrong));
        }
        // A slow TV sometimes answers with nothing at first.
        for n in 0..3 {
            if n > 0 {
                std::thread::sleep(Duration::from_millis(500));
            }
            let said = sdb.shell("0 getduid", SOON, &mut |_| ())?;
            if let Some(id) = said.lines().map(str::trim).find(|l| !l.is_empty()).filter(|l| (10..=64).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_alphanumeric())) {
                return Ok(Ok(id.to_string()));
            }
        }
        Ok(other("The TV doesn't tell its number, which the certificate needs. Restart the TV by holding its power button, then try again."))
    })?;
    going()?;

    // The author's is made once. The distributor's is made again for another TV, and in its last month.
    let (saved, tvs) = keys.distributor().map_or((None, vec![]), |(w, t)| (Some(w), t));
    let saved = saved.filter(|w| tvs.iter().any(|t| t.eq_ignore_ascii_case(&id)) && days_left(w.ends(), (world.now)()).is_none());
    let fresh = saved.is_none() || own.is_none();
    let (author, distributor) = match (own, saved) {
        (Some(a), Some(d)) => (a, d),
        (own, saved) => {
            let door = Door::open(world.door)?;
            course.tell("Sign in to Samsung on the page that opens in your browser, then come back here.");
            browser();
            let token = door.wait(course)?;
            drop(door);
            course.tell("Getting your certificate from Samsung…");
            let author = match own {
                Some(a) => a,
                None => {
                    let new = world.author(&token)?;
                    // Without it no update would ever be possible, so nothing goes on before it is safe.
                    if !keys.keep(&new) {
                        return other("Your new key for the TV couldn't be saved, so nothing was installed. Free up space on this device, then try again.");
                    }
                    new
                }
            };
            let distributor = match saved {
                Some(d) => d,
                None => {
                    let all: Vec<String> = std::iter::once(id.clone()).chain(tvs.into_iter().filter(|t| !t.eq_ignore_ascii_case(&id))).take(MOST).collect();
                    let new = world.distributor(&token, &all)?;
                    let named = if new.chain[0].tvs.is_empty() { all } else { new.chain[0].tvs.clone() };
                    if !keys.keep_distributor(&new, &named) {
                        return other("Your certificate couldn't be saved, so nothing was installed. Free up space on this device, then try again.");
                    }
                    new
                }
            };
            (author, distributor)
        }
    };
    // The TV goes by its own clock, which should say the same as this device's.
    let wait = author.begins().max(distributor.begins()) - (world.now)();
    if wait > 0 {
        return other(format!("Your certificate is only valid in {} minutes. Try again then. If that seems wrong, check this device's date and time.", wait / 60_000 + 1));
    }

    going()?;
    course.tell("Preparing the app…");
    let Some(signed) = package::sign(&app, &author, &distributor) else { return other("The app couldn't be signed. Restart this device, then try again.") };
    let result = on(world, ip, &me, |sdb| {
        let folder = sdb.capability("sdk_toolpath")?;
        let path = format!("{}/IPanaTV.wgt", if folder.is_empty() { "/opt/usr/apps/tmp" } else { &folder });
        let pushed = sdb.push(&signed, &path, &mut |n| {
            course.tell(&format!("Sending it to the TV… {n} %"));
            !course.stopped()
        })?;
        if let Err(t) = pushed {
            return Ok(Err(t));
        }
        course.tell("Installing on the TV…");
        let said = sdb.shell(&format!("0 vd_appinstall {APP} {path}"), Duration::from_secs(180), &mut |all| {
            if let Some(n) = all.rsplit("installing[").next().filter(|_| all.contains("installing[")).and_then(|s| s.split(']').next()?.parse::<u32>().ok()) {
                course.tell(&format!("Installing on the TV… {} %", n.min(100)));
            }
        })?;
        if let Some(t) = wrong(&said, fresh, author.ends() < (world.now)()) {
            return Ok(Err(t));
        }
        course.tell("Opening IPanaTV on the TV…");
        let opened = sdb.shell(&format!("0 was_execute {APP}"), SOON, &mut |_| ()).unwrap_or_default();
        let launched = opened.split(|c: char| !c.is_alphanumeric()).any(|w| w == "launched");
        Ok(if finished(&said) || launched { Ok(()) } else { other("The TV didn't say whether it installed IPanaTV. Look for it in the TV's apps. If it isn't there, restart the TV and try again.") })
    });
    if let Err(Trouble::Certificate(_)) = &result {
        // What the TV doesn't take now, it won't take later.
        keys.keep_distributor(&distributor, &[]);
    }
    result?;
    keys.keep_tv(Known { id, name: tv.name.clone(), ip: ip.into(), version: app.version.clone(), ends: distributor.ends(), mark: tv.mark });
    Ok(Done { name: tv.name, version: app.version, ends: distributor.ends() })
}

/// Talks to the TV, and says in words if that breaks off.
fn on<T>(world: &World, ip: &str, me: &str, work: impl FnOnce(&mut Sdb) -> std::io::Result<Result<T, Trouble>>) -> Result<T, Trouble> {
    let Ok(at) = ip.parse::<IpAddr>() else { return other("Find your TV first.") };
    let Ok(sdb) = Sdb::connect(SocketAddr::new(at, world.ports.sdb)) else {
        return other(format!("The TV ends the connection. Check that developer mode on the TV has the address {me}, and that no other phone or computer is connected to it. Then restart the TV and try again."));
    };
    work(&mut sdb?).unwrap_or_else(|_| other("The connection to the TV broke off. Check that the TV is on and the network works, then try again. Your key and the watch history on the TV are safe."))
}

/// Says it if the app needs a newer TV than this one.
fn older(needs: &str, has: &str) -> Option<String> {
    let numbers = |s: &str| s.split('.').filter_map(|n| n.parse::<u32>().ok()).collect::<Vec<_>>();
    let (want, mut there) = (numbers(needs), numbers(has));
    if there.is_empty() {
        return None;
    }
    there.resize(there.len().max(want.len()), 0);
    (want > there).then(|| format!("IPanaTV needs a newer TV: this one has Tizen {has}, and Tizen {needs} is the oldest that works. Update the TV's software in its settings, if there is an update."))
}

fn finished(said: &str) -> bool {
    said.contains("installing[100]") || said.to_lowercase().contains("install completed")
}

const OTHER_KEY: &str = "IPanaTV on this TV was installed with another key, so this device can't update it. Choose \"Restore the TV key\" and take the key from the device that installed it. If that key is lost, delete IPanaTV on the TV and install it again. That also deletes the watch history on the TV, unless its sync is turned on.";

/// What the TV's answer means, or nothing if nothing went wrong. It ends well for the TV's own tools either way, so only
/// the text tells. `fresh` is a certificate from just now, and `over` an author's that has ended. The numbers are known
/// from others who install on these TVs.
fn wrong(said: &str, fresh: bool, over: bool) -> Option<Trouble> {
    let said = said.to_lowercase();
    let has = |s: &str| said.contains(&s.to_lowercase());
    let failed = |codes: &[&str]| codes.iter().any(|c| has(&format!("install failed[{c}]")));
    let text = |s: &str| Some(Trouble::Other(s.into()));
    if has("download failed[116]") {
        return text("The TV has no room for IPanaTV. Delete an app on the TV that you don't use, then try again.");
    }
    if !has("install failed[") && !has("val[fail]") && !has("download failed[") {
        return None;
    }
    if failed(&["118012", "118, -12", "118011", "118, -11", "118022", "118, -22"]) {
        let why = has("Check certificate error") && !has("same id and different certificate") && !failed(&["118022", "118, -22"]);
        return match () {
            _ if !why => text(OTHER_KEY),
            _ if has("not valid yet") => text("The TV says that your certificate isn't valid yet, so its clock is behind. Set the date and time in the TV's settings, then try again."),
            // Nobody has reported this so far. A new author's certificate would mean another key.
            _ if has("expired") && over => text("The certificate of your TV key has ended, and the TV no longer takes it. IPanaTV on the TV goes on working as it is. Please report this on the project's page."),
            // One that was just made can only look old to a TV with a wrong clock.
            _ if has("expired") && fresh => text("The TV says that your new certificate has ended, so its clock is ahead. Set the date and time in the TV's settings, then try again."),
            _ if has("expired") => Some(Trouble::Certificate("Your certificate has ended. Try again and sign in to Samsung to renew it. The watch history on the TV stays.".into())),
            _ => Some(Trouble::Certificate("The TV doesn't accept your certificate. Check that the TV is connected to the internet and its date and time are right. Then try again and sign in for a new one. The watch history on the TV stays.".into())),
        };
    }
    if failed(&["118, -4", "118004"]) {
        return text("The TV doesn't allow this version of IPanaTV (118, -4). Update the TV's software, or wait for a newer IPanaTV.");
    }
    if failed(&["118, -19", "118019"]) {
        return text("The TV can't read this version of IPanaTV (118, -19). Update the TV's software, or wait for a newer IPanaTV.");
    }
    let number = said.split_once("failed[").and_then(|s| s.1.split(']').next()).unwrap_or("no number");
    text(&format!("The TV didn't install IPanaTV ({number}). Restart the TV by holding its power button, then try again."))
}

#[cfg(test)]
#[path = "tests/samsung.rs"]
pub mod tests;
