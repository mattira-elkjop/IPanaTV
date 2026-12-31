//! Fetching the playlist and guide, and resumable downloads.
use crate::accounts::{Account, GUIDE, Kind};
use crate::{data, episodes, guide::{self, Guide}, media, past::Kept, portal, secret, store};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};
use ureq::http::Response;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    #[cfg(windows)]
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    #[cfg(not(windows))]
    let tls = TlsConfig::builder().provider(TlsProvider::Rustls).root_certs(RootCerts::WebPki).build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .user_agent("IPanaTV/1.0")
        .build()
        .into()
});

/// What an app can call itself, and what it then sends with each request. Some providers let in only the
/// kinds that they know.
pub const CALLED: [(&str, &str); 4] = [
    ("IPanaTV", ""),
    ("VLC media player", "VLC/3.0.21 LibVLC/3.0.21"),
    ("A TV box", "Mozilla/5.0 (QtEmbedded; U; Linux; C) AppleWebKit/533.3 (KHTML, like Gecko) MAG200 stbapp ver: 2 rev: 250 Safari/533.3"),
    ("A web browser", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"),
];

/// By the name of a server: of each playlist itself, of the streams in the one that is in use, and of
/// where portals have sent the app.
static CALLED_AT: LazyLock<Mutex<[HashMap<String, String>; 3]>> = LazyLock::new(Default::default);

/// What the user has chosen for each playlist counts for its own server, and nowhere else.
pub fn call_itself(accounts: &[Account]) {
    let all = accounts.iter().filter(|a| !a.agent.is_empty()).map(|a| (data::host(&a.link).to_lowercase(), a.agent.clone())).collect();
    CALLED_AT.lock().unwrap_or_else(|e| e.into_inner())[0] = all;
}

/// The streams can come from other servers than the playlist.
pub fn call_itself_in(account: &Account, list: &data::Playlist) {
    let mut all = HashMap::new();
    if !account.agent.is_empty() {
        for i in list.items() {
            let host = data::host(i.url);
            if !all.contains_key(host) {
                all.insert(host.to_string(), account.agent.clone());
            }
        }
        all = all.into_iter().map(|(host, agent)| (host.to_lowercase(), agent)).collect();
    }
    CALLED_AT.lock().unwrap_or_else(|e| e.into_inner())[1] = all;
}

/// The same in the only form that VLC sends. It leaves the header out if there is anything else in it:
/// words with at most one slash and no colons and such, and remarks in brackets.
pub fn for_vlc(agent: &str) -> String {
    let word = |w: &str| {
        let parts: Vec<String> = w.split('/').map(|p| p.chars().filter(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(*c)).collect::<String>()).filter(|p| !p.is_empty()).collect();
        parts.split_first().map(|(first, rest)| if rest.is_empty() { first.clone() } else { format!("{first}/{}", rest.join("-")) })
    };
    let (mut told, mut rest) = (Vec::<String>::new(), agent);
    while let Some((before, after)) = rest.split_once('(') {
        told.extend(before.split(' ').filter_map(word));
        let Some((remark, next)) = after.split_once(')') else {
            rest = after;
            break;
        };
        // It can't begin with a remark.
        if !told.is_empty() {
            told.push(format!("({})", remark.replace(['(', '\\'], "")));
        }
        rest = next;
    }
    told.extend(rest.split(' ').filter_map(word));
    told.join(" ")
}

/// What to say at this address if it is not the usual, for the players too.
pub fn called_at(url: &str) -> Option<String> {
    let usual = portal::is(url).then(|| portal::AGENT.to_string());
    let all = CALLED_AT.lock().unwrap_or_else(|e| e.into_inner());
    if all.iter().all(HashMap::is_empty) {
        return usual;
    }
    let host = data::host(url).to_lowercase();
    all.iter().find_map(|a| a.get(&host).cloned()).or(usual)
}

/// The same at this address, because a portal has sent the app there.
pub fn call_itself_too(url: &str, name: String) {
    let mut all = CALLED_AT.lock().unwrap_or_else(|e| e.into_inner());
    if all[2].len() > 100 {
        all[2].clear();
    }
    all[2].insert(data::host(url).to_lowercase(), name);
}

/// An answer to a question with headers of its own.
pub fn fetch_with(url: &str, name: &str, headers: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    let request = headers.iter().fold(AGENT.get(encode(url)).header("User-Agent", name), |r, (k, v)| r.header(*k, *v));
    let response = request.config().timeout_global(Some(Duration::from_secs(60))).build().call().map_err(|e| reason(&e))?;
    if !response.status().is_success() {
        return Err(format!("the server refused the link ({}). Check the link and your subscription", response.status().as_u16()));
    }
    let mut bytes = vec![];
    response.into_body().into_reader().take(300_000_000).read_to_end(&mut bytes).map_err(|_| LOST)?;
    Ok(bytes)
}

fn ask(url: &str) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
    let request = AGENT.get(encode(url));
    match called_at(url) {
        Some(name) => request.header("User-Agent", name),
        None => request,
    }
}

fn get(url: &str, from: u64) -> Result<Response<ureq::Body>, String> {
    let mut request = ask(&portal::real(url)?);
    if from > 0 {
        request = request.header("Range", format!("bytes={from}-"));
    }
    request.call().map_err(|e| reason(&e))
}

/// A cover or logo, if it can be had quickly and is not unreasonably large.
pub fn image(url: &str) -> Option<Vec<u8>> {
    let response = ask(url).config().timeout_global(Some(Duration::from_secs(12))).build().call().ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut bytes = vec![];
    response.into_body().into_reader().take(8_000_000).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// Playlists often contain characters that are not strictly allowed in addresses.
fn encode(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for b in url.bytes() {
        if b.is_ascii_graphic() && !b"\"<>\\^`{|}".contains(&b) { out.push(b as char) } else { out.push_str(&format!("%{b:02X}")) }
    }
    out
}

/// Never includes the address, because it usually contains the login.
fn reason(e: &ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => "the server didn't answer in time",
        ureq::Error::HostNotFound => "the server wasn't found. Check the address",
        ureq::Error::ConnectionFailed | ureq::Error::Io(_) => "couldn't connect to the server",
        ureq::Error::BadUri(_) | ureq::Error::Http(_) => "the link isn't valid",
        #[cfg(windows)]
        ureq::Error::NativeTls(_) => "a secure connection failed",
        #[cfg(not(windows))]
        ureq::Error::Rustls(_) => "a secure connection failed",
        ureq::Error::Tls(_) => "a secure connection failed",
        _ => "network error",
    }
    .to_string()
}

pub fn source(link: &str) -> Result<Box<dyn Read>, String> {
    if !data::is_web_link(link) {
        return Ok(Box::new(File::open(link).map_err(|e| e.to_string())?));
    }
    let response = get(link, 0)?;
    if !response.status().is_success() {
        return Err(format!("the server refused the link ({}). Check the link and your subscription", response.status().as_u16()));
    }
    Ok(Box::new(response.into_body().into_reader()))
}

/// Whether the server of this address answers at all. Nothing is asked of it.
pub fn reaches(link: &str) -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    let Some((way, rest)) = link.split_once("://") else { return false };
    let host = rest.split(['/', '?']).next().unwrap_or("").rsplit('@').next().unwrap_or("");
    let port = host.rsplit_once(':').is_some_and(|(_, p)| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    let place = if port { host.to_string() } else { format!("{host}:{}", if way.eq_ignore_ascii_case("https") { 443 } else { 80 }) };
    place.to_socket_addrs().is_ok_and(|all| all.take(3).any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(4)).is_ok()))
}

/// A stream that may go on for hours, and the address that it really came from.
pub fn stream(link: &str, silence: Duration) -> Result<(String, Box<dyn Read + Send>), String> {
    let response = ask(&portal::real(link)?).config().timeout_per_read(Some(silence)).timeout_recv_response(Some(silence)).build().call().map_err(|e| reason(&e))?;
    if !response.status().is_success() {
        return Err(format!("the provider refused the stream ({})", response.status().as_u16()));
    }
    let from = ureq::ResponseExt::get_uri(&response).to_string();
    Ok((from, Box::new(response.into_body().into_reader())))
}

const LOST: &str = "the connection was lost";

/// The playlist holds the login in every address, so it only ever reaches the disk encrypted.
pub fn fetch_playlist(account: &Account) -> Result<data::Playlist, String> {
    let direct = if portal::has(account) {
        portal::playlist(account).and_then(|(text, whole)| {
            // A list without its films would make the app forget them, so the earlier one stays.
            if !whole && account.playlist_file().exists() { Err("the portal sent only part of its list".into()) } else { playlist(text.into_bytes()) }
        })
    } else {
        fetch_bytes(&account.playlist_link()).and_then(playlist)
    };
    let list = match direct {
        // Some Xtream servers offer no M3U file, only their own interface.
        Err(why) if account.kind == Kind::Xtream => xtream(account).map_err(|_| why)?,
        other => other?,
    };
    let mut packed = ZlibEncoder::new(vec![], Compression::fast());
    let packed = packed.write_all(list.text().as_bytes()).and_then(|_| packed.finish()).map_err(|e| e.to_string())?;
    let sealed = secret::seal(&store::folder(), &packed).ok_or("it could not be encrypted")?;
    store::write(&account.playlist_file(), &sealed).map_err(|e| e.to_string())?;
    Kept::fetch(account, &list);
    episodes::refresh(account, &list);
    Ok(filled(account, list))
}

/// With the episodes that only the provider's own lists tell, as far as they are known.
pub fn filled(account: &Account, mut list: data::Playlist) -> data::Playlist {
    if !list.stubs.is_empty() {
        episodes::fill(account, &mut list);
        list.collect();
    }
    list
}

/// An answer about one title, if it comes soon.
pub fn fetch_small(link: &str) -> Option<Vec<u8>> {
    let response = ask(link).config().timeout_global(Some(Duration::from_secs(20))).build().call().ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut bytes = vec![];
    response.into_body().into_reader().take(16_000_000).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

pub fn fetch_bytes(link: &str) -> Result<Vec<u8>, String> {
    let mut bytes = vec![];
    source(link)?.read_to_end(&mut bytes).map_err(|_| LOST)?;
    Ok(bytes)
}

/// The end of the subscription in an Xtream server's answer: seconds since 1970, or 0 for no end.
pub fn read_expiry(json: &[u8]) -> Option<i64> {
    let v: Value = serde_json::from_slice(json).ok()?;
    let user = v.get("user_info")?.as_object()?;
    // A refused login has no date, which must not look like a subscription without an end.
    if user.get("auth").is_some_and(|a| *a == 0 || *a == "0" || *a == false) {
        return None;
    }
    match user.get("exp_date")? {
        Value::Null => Some(0),
        Value::Number(n) => n.as_i64(),
        Value::String(s) if s.trim().is_empty() || s == "null" => Some(0),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// How many streams an Xtream server allows at once, in the same answer. 0 if it does not tell.
pub fn read_connections(json: &[u8]) -> u32 {
    let v: Value = serde_json::from_slice(json).unwrap_or_default();
    let n = &v["user_info"]["max_connections"];
    n.as_u64().or_else(|| n.as_str()?.trim().parse().ok()).map_or(0, |n| n.min(999) as u32)
}

/// The end of the subscription, and how many streams it allows at once.
pub fn fetch_expiry(account: &Account) -> Option<(i64, u32)> {
    if portal::has(account) {
        return Some((portal::expiry(account)?, 0));
    }
    let mut answer = vec![];
    source(&account.status_link()?).ok()?.take(1 << 20).read_to_end(&mut answer).ok()?;
    Some((read_expiry(&answer)?, read_connections(&answer)))
}

/// Channels, films and the names of series from the Xtream interface, written as a playlist so that the
/// rest stays the same.
fn xtream(account: &Account) -> Result<data::Playlist, String> {
    #[derive(serde::Deserialize)]
    #[serde(default)]
    #[derive(Default)]
    struct Entry {
        name: Value,
        stream_id: Value,
        category_id: Value,
        category_name: Value,
        stream_icon: Value,
        epg_channel_id: Value,
        container_extension: Value,
        series_id: Value,
        cover: Value,
        last_modified: Value,
    }
    // Servers disagree on whether numbers are written as text.
    let text = |v: &Value| match v {
        Value::String(s) => s.replace(['"', '\r', '\n'], " ").trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let ask = |action: &str| -> Result<Vec<Entry>, String> {
        serde_json::from_slice(&fetch_bytes(&account.api_link(action))?).map_err(|_| "the server gave an unexpected answer".to_string())
    };
    let mut out = String::from("#EXTM3U\n");
    for (section, categories, streams) in [("live", "get_live_categories", "get_live_streams"), ("movie", "get_vod_categories", "get_vod_streams")] {
        let names: HashMap<String, String> = ask(categories).unwrap_or_default().iter().map(|c| (text(&c.category_id), text(&c.category_name))).collect();
        let list = match ask(streams) {
            Ok(list) => list,
            Err(e) if section == "live" => return Err(e),
            Err(_) => continue,
        };
        for e in list {
            let id = text(&e.stream_id);
            if id.is_empty() {
                continue;
            }
            let group = names.get(&text(&e.category_id)).map_or("", String::as_str);
            let ext = match section { "live" => "ts".into(), _ => Some(text(&e.container_extension)).filter(|x| !x.is_empty()).unwrap_or("mp4".into()) };
            out += &format!("#EXTINF:-1 tvg-id=\"{}\" tvg-logo=\"{}\" group-title=\"{group}\",{}\n{}\n", text(&e.epg_channel_id), text(&e.stream_icon), text(&e.name), account.stream_link(section, &id, &ext));
        }
    }
    // Without them the rest is still worth having.
    let names: HashMap<String, String> = ask("get_series_categories").unwrap_or_default().iter().map(|c| (text(&c.category_id), text(&c.category_name))).collect();
    for e in ask("get_series").unwrap_or_default() {
        let (id, name) = (text(&e.series_id), text(&e.name));
        if id.parse::<u64>().is_err() || name.is_empty() {
            continue;
        }
        let group = names.get(&text(&e.category_id)).map_or("", String::as_str);
        let link = account.stream_link("series", "0", "mp4");
        out += &format!("#EXTINF:-1 tvg-logo=\"{}\" group-title=\"{group}\",{name}\n{link}{}{id},{}\n", text(&e.cover), data::STUB, text(&e.last_modified).parse::<i64>().unwrap_or(0));
    }
    playlist(out.into_bytes())
}

pub fn read_playlist(account: &Account) -> Result<data::Playlist, String> {
    let sealed = std::fs::read(account.playlist_file()).map_err(|e| e.to_string())?;
    let packed = secret::open(&store::folder(), &sealed).ok_or("it can't be decrypted")?;
    let mut bytes = vec![];
    ZlibDecoder::new(&packed[..]).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    playlist(bytes).map(|list| filled(account, list))
}

fn playlist(bytes: Vec<u8>) -> Result<data::Playlist, String> {
    let text = String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    let list = data::parse_playlist(text);
    if list.len() == 0 { Err("the playlist is empty".into()) } else { Ok(list) }
}

/// Notes whether the connection broke, which must not pass for the end of the guide.
struct Watch(Box<dyn Read>, Arc<AtomicBool>);

impl Read for Watch {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(to).inspect_err(|e| {
            if e.kind() != std::io::ErrorKind::Interrupted {
                self.1.store(true, Ordering::Relaxed);
            }
        })
    }
}

/// Sends something, and returns how the server judged it and its answer. Only for the user's own
/// cloud drive: nothing else is ever sent anywhere.
pub fn send(method: &str, url: &str, token: Option<&str>, kind: &str, body: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let mut request = ureq::http::Request::builder().method(method).uri(url);
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    if !kind.is_empty() {
        request = request.header("Content-Type", kind);
    }
    let limit = Some(Duration::from_secs(60));
    let answer = if body.is_empty() && matches!(method, "GET" | "DELETE") {
        let request = request.body(()).map_err(|_| "the request is not valid")?;
        AGENT.run(AGENT.configure_request(request).timeout_global(limit).build())
    } else {
        let request = request.body(body).map_err(|_| "the request is not valid")?;
        AGENT.run(AGENT.configure_request(request).timeout_global(limit).build())
    };
    let answer = answer.map_err(|e| reason(&e))?;
    let status = answer.status().as_u16();
    let mut bytes = vec![];
    answer.into_body().into_reader().take(64_000_000).read_to_end(&mut bytes).map_err(|_| LOST)?;
    Ok((status, bytes))
}

/// Fetches all guides of a playlist. One that fails is replaced by its earlier copy.
pub fn fetch_guides(account: &Account, links: &[String]) -> Result<Guide, String> {
    let kept = Kept::load(account).guides;
    let mut all: Option<Guide> = None;
    let mut problem = "the playlist has no TV guide".to_string();
    for (n, link) in links.iter().enumerate() {
        let got = fetch_guide(account, link, &account.guide_file(n), kept.clone()).or_else(|e| { problem = e; read_guide(account, n).ok_or(()) });
        if let Ok(g) = got {
            let _ = std::fs::remove_file(account.old_guide_file(n));
            match &mut all {
                Some(a) => a.fill_from(g),
                None => all = Some(g),
            }
        }
    }
    all.ok_or(problem)
}

pub fn read_guides(account: &Account) -> Result<Guide, String> {
    let mut all = Guide::default();
    let there = |n: &usize| account.guide_file(*n).exists() || account.old_guide_file(*n).exists();
    (0..).take_while(there).filter_map(|n| read_guide(account, n)).for_each(|g| all.fill_from(g));
    if all.is_empty() { Err("there is no saved guide".into()) } else { Ok(all) }
}

/// How far back the guide goes, in seconds.
const PAST: i64 = 12 * 3600;

fn fetch_guide(account: &Account, link: &str, target: &Path, kept: BTreeMap<String, u8>) -> Result<Guide, String> {
    let lost = Arc::new(AtomicBool::new(false));
    let from: Box<dyn Read> = if portal::has(account) && link.ends_with(GUIDE) { Box::new(std::io::Cursor::new(portal::guide(account)?)) } else { source(link)? };
    let watch = Watch(from, lost.clone());
    let now = crate::now();
    // Further back where the provider keeps what was shown.
    let from = move |id: &str| now - kept.get(id).map_or(PAST, |days| PAST.max(*days as i64 * 86_400));
    let new = target.with_extension("fetched");
    // Only a complete guide replaces the earlier copy.
    let result = guide::build(watch, &new, from).and_then(|_| if lost.load(Ordering::Relaxed) { Err(LOST.to_string()) } else { Ok(()) });
    let result = result.and_then(|_| std::fs::rename(&new, target).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&new);
    result?;
    guide::open(target).ok_or("it could not be saved".into())
}

/// The saved copy. One from an earlier version is turned into the new form first.
fn read_guide(account: &Account, n: usize) -> Option<Guide> {
    let (file, old) = (account.guide_file(n), account.old_guide_file(n));
    if let Some(g) = guide::open(&file) {
        return Some(g);
    }
    // Without the damaged file the guide is fetched again.
    let _ = std::fs::remove_file(&file);
    let age = std::fs::metadata(&old).and_then(|m| m.modified()).ok();
    let guide = guide::build(File::open(&old).ok()?, &file, |_| crate::now() - PAST).ok()?;
    // It is as old as it was, so that the next refresh comes in time.
    if let (Some(age), Ok(f)) = (age, OpenOptions::new().write(true).open(&file)) {
        let _ = f.set_modified(age);
    }
    let _ = std::fs::remove_file(&old);
    Some(guide)
}

#[derive(Clone, PartialEq, Debug)]
pub enum State {
    Running,
    Finished,
    Stopped(String),
}

#[derive(Clone)]
pub struct Progress {
    pub bytes: u64,
    pub total: u64,
    /// Bytes per second, averaged over the last seconds.
    pub rate: f64,
    /// Playing time of the film, once it is known.
    pub length: media::Length,
    pub state: State,
}

pub struct Download {
    pub key: String,
    pub title: String,
    pub path: PathBuf,
    progress: Arc<Mutex<Progress>>,
    cancel: Arc<AtomicBool>,
}

#[derive(Clone)]
pub struct Speed {
    /// Bytes per second.
    pub rate: f64,
    pub size: u64,
    pub length: media::Length,
}

/// Fetches a film for a few seconds to see how fast it comes. Nothing is stored.
pub fn check_speed(url: &str, cancel: &AtomicBool) -> Result<Speed, String> {
    const LONGEST: Duration = Duration::from_secs(8);
    let limit = Some(LONGEST + Duration::from_secs(12));
    let response = ask(&portal::real(url)?).config().timeout_global(limit).build().call().map_err(|e| reason(&e))?;
    if !response.status().is_success() {
        return Err(format!("the server refused it ({})", response.status().as_u16()));
    }
    let size = header(&response, "content-length").parse().unwrap_or(0);
    let mut body = response.into_body().into_reader();
    let (mut start, mut buf) = (vec![], vec![0u8; 128 * 1024]);
    let (began, mut bytes) = (Instant::now(), 0u64);
    // Many servers send the first part fast and then slow down, so only the later part counts.
    let mut settled = None;
    while began.elapsed() < LONGEST && !cancel.load(Ordering::Relaxed) {
        let n = body.read(&mut buf).map_err(|_| LOST)?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if start.len() < media::START {
            start.extend_from_slice(&buf[..n]);
        }
        if settled.is_none() && began.elapsed() > LONGEST / 2 {
            settled = Some((Instant::now(), bytes));
        }
    }
    let (from, before) = settled.unwrap_or((began, 0));
    let rate = (bytes - before) as f64 / from.elapsed().as_secs_f64().max(0.001);
    Ok(Speed { rate, size, length: media::length(&start) })
}

enum Problem {
    Retry(String),
    GiveUp(String),
}

impl Download {
    /// Continues the file at `path` if it exists, so only pass a path that belongs to this title.
    pub fn start(url: String, key: String, title: String, path: PathBuf, wake: impl Fn() + Send + 'static) -> Self {
        let progress = Arc::new(Mutex::new(Progress { bytes: 0, total: 0, rate: 0.0, length: Default::default(), state: State::Running }));
        let cancel = Arc::new(AtomicBool::new(false));
        let (p, c, file) = (progress.clone(), cancel.clone(), path.clone());
        std::thread::spawn(move || {
            let state = run(&url, &file, &p, &c, &wake);
            p.lock().unwrap().state = state;
            wake();
        });
        Self { key, title, path, progress, cancel }
    }
    pub fn progress(&self) -> Progress {
        self.progress.lock().unwrap().clone()
    }
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn run(url: &str, path: &Path, progress: &Mutex<Progress>, cancel: &AtomicBool, wake: &dyn Fn()) -> State {
    let mut failures = 0;
    loop {
        let before = size(path);
        match attempt(url, path, progress, cancel, wake) {
            Ok(true) => return State::Finished,
            Ok(false) => return State::Stopped("stopped".into()),
            Err(Problem::GiveUp(why)) => return State::Stopped(why),
            Err(Problem::Retry(why)) => {
                // Dropped connections are common: carry on from where it stopped.
                failures = if size(path) > before { 1 } else { failures + 1 };
                if failures > 5 {
                    return State::Stopped(why);
                }
                for _ in 0..failures * 10 {
                    if cancel.load(Ordering::Relaxed) {
                        return State::Stopped("stopped".into());
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        }
    }
}

fn size(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

fn header<'a>(r: &'a Response<ureq::Body>, name: &str) -> &'a str {
    r.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
}

/// Ok(true) when the file is complete, Ok(false) when cancelled.
fn attempt(url: &str, path: &Path, progress: &Mutex<Progress>, cancel: &AtomicBool, wake: &dyn Fn()) -> Result<bool, Problem> {
    use Problem::*;
    let have = size(path);
    let response = get(url, have).map_err(Retry)?;
    let length: u64 = header(&response, "content-length").parse().unwrap_or(0);
    let range = header(&response, "content-range").trim_start_matches("bytes").trim().to_string();
    let full: u64 = range.rsplit('/').next().and_then(|n| n.parse().ok()).unwrap_or(0);
    let (mut bytes, total) = match response.status().as_u16() {
        206 if range.split('-').next().and_then(|n| n.trim().parse().ok()) == Some(have) => (have, if full > 0 { full } else { have + length }),
        206 => return Err(GiveUp("the server continued at the wrong place".into())),
        416 if have > 0 && full == have => return Ok(true),
        200 if have > 0 && length == have => return Ok(true),
        200 => (0, length), // no resume support: start over
        code @ (429 | 500..=599) => return Err(Retry(format!("the server is busy ({code})"))),
        code => return Err(GiveUp(format!("the server refused it ({code})"))),
    };
    let disk = |e: std::io::Error| GiveUp(format!("could not save the file: {e}"));
    let mut out = OpenOptions::new().create(true).write(true).append(bytes > 0).truncate(bytes == 0).open(path).map_err(disk)?;
    let mut body = response.into_body().into_reader();
    let mut buf = vec![0u8; 128 * 1024];
    let (mut mark, mut mark_bytes) = (Instant::now(), bytes);
    let mut report = |bytes: u64, force: bool| {
        let t = mark.elapsed().as_secs_f64();
        if force || t >= 1.0 {
            let mut p = progress.lock().unwrap();
            (p.bytes, p.total) = (bytes, total);
            if t >= 1.0 {
                let new = (bytes - mark_bytes) as f64 / t;
                p.rate = if p.rate > 0.0 { p.rate * 0.8 + new * 0.2 } else { new };
                (mark, mark_bytes) = (Instant::now(), bytes);
            }
            drop(p);
            wake();
        }
    };
    report(bytes, true);
    let mut look_at = 0;
    loop {
        // The start of the file tells the length of the film. More of it may be needed than there is yet.
        if bytes >= look_at && look_at <= media::START as u64 {
            look_at = (bytes + 1).max(look_at * 2).max(1 << 18);
            let length = File::open(path).map_or(media::Length::Unknown, |f| {
                let mut start = vec![];
                let _ = f.take(media::START as u64).read_to_end(&mut start);
                media::length(&start)
            });
            if length != media::Length::Unknown {
                progress.lock().unwrap().length = length;
                look_at = u64::MAX;
            }
        }
        if cancel.load(Ordering::Relaxed) {
            report(bytes, true);
            return Ok(false);
        }
        let n = body.read(&mut buf).map_err(|_| Retry("the connection was lost".into()))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(disk)?;
        bytes += n as u64;
        report(bytes, false);
    }
    report(bytes, true);
    if total > 0 && bytes < total { Err(Retry("the connection was lost".into())) } else { Ok(true) }
}
