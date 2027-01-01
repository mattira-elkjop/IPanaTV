//! The app's own file in the user's Google Drive, reached with a sign-in by code: the code is
//! entered on any phone or computer. Google allows this way only for the app's own files, so nothing
//! else in the Drive can be seen. The access is kept encrypted on the device and nowhere else.
use crate::accounts::escape;
use crate::net;
use serde_json::Value;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

/// The app's public ID at Google comes from whoever builds the app, and tells nothing about any user.
/// Without one there is no sign-in. Google calls the other one a secret too, but it is in every app.
const ID: Option<&str> = option_env!("IPANATV_GOOGLE_ID");
const SECRET: Option<&str> = option_env!("IPANATV_GOOGLE_SECRET");
/// Only files that the app has made itself. Google refuses its hidden folder (`drive.appdata`) for this
/// way of signing in, although it lists it as allowed.
const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
const NAME: &str = crate::sync::FILE;

/// The servers for signing in and for the files. A build for trying it can name another one.
fn hosts() -> (String, String) {
    #[cfg(test)]
    if let Some(host) = tests::HOST.get() {
        return (host.clone(), host.clone());
    }
    match option_env!("IPANATV_GOOGLE_HOST") {
        Some(h) if !h.is_empty() => (h.into(), h.into()),
        _ => ("https://oauth2.googleapis.com".into(), "https://www.googleapis.com".into()),
    }
}

fn id() -> Option<&'static str> {
    if cfg!(test) { Some("test-id") } else { ID.filter(|i| !i.is_empty()) }
}

/// Whether this build of the app can use a Drive.
pub fn possible() -> bool {
    id().is_some()
}

fn form(path: &str, fields: &[(&str, &str)]) -> Result<Value, String> {
    let own = [("client_id", id().unwrap_or("")), ("client_secret", SECRET.unwrap_or(""))];
    let body = own.iter().chain(fields).filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}={}", escape(v))).collect::<Vec<_>>().join("&");
    let (status, answer) = net::send("POST", &format!("{}{path}", hosts().0), None, "application/x-www-form-urlencoded", body.as_bytes())?;
    serde_json::from_slice(&answer).map_err(|_| format!("Google gave an unexpected answer ({status})"))
}

fn text(v: &Value, name: &str) -> String {
    v[name].as_str().unwrap_or("").to_string()
}

#[derive(Clone, PartialEq, Debug)]
pub enum Step {
    Asking,
    /// What to enter where.
    /// `link` leads to the same page. It has the code in it only if Google gave such a link.
    Code { code: String, page: String, link: String },
    /// With the lasting access.
    Done(String),
    Failed(String),
}

/// A sign-in on its way, on a thread of its own.
pub struct SignIn {
    step: Arc<Mutex<Step>>,
    stop: Arc<AtomicBool>,
    waits: Arc<Mutex<Option<Waits>>>,
}

/// What an open sign-in needs to go on after the app was closed.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Waits {
    device: String,
    /// Until when it counts, in seconds.
    until: i64,
    /// The password for the sync, which was asked for first.
    pub password: String,
    /// It is for getting the playlists, so the password is asked for afterwards.
    #[serde(default)]
    pub get: bool,
}

impl Waits {
    pub fn count(&self) -> bool {
        !self.device.is_empty() && crate::now() < self.until
    }
}

impl SignIn {
    pub fn begin(wake: impl Fn() + Send + 'static) -> Self {
        Self::open(None, wake)
    }
    /// Goes on with one that the user may have allowed while the app was closed.
    pub fn resume(from: Waits, wake: impl Fn() + Send + 'static) -> Self {
        Self::open(Some(from), wake)
    }
    fn open(from: Option<Waits>, wake: impl Fn() + Send + 'static) -> Self {
        let (step, stop, waits) = (Arc::new(Mutex::new(Step::Asking)), Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(from.clone())));
        let (told, stopped, open) = (step.clone(), stop.clone(), waits.clone());
        let tell = move |s: Step| {
            *told.lock().unwrap() = s;
            wake();
        };
        crate::aside::aside(move || match from.map_or_else(|| Asking::begin(&open, &tell), |w| Ok(Asking::again(w))) {
            Ok(asking) => go_on(asking, tell, stopped),
            Err(e) => tell(Step::Failed(e)),
        });
        Self { step, stop, waits }
    }
    pub fn step(&self) -> Step {
        self.step.lock().unwrap().clone()
    }
    pub fn waits(&self) -> Option<Waits> {
        self.waits.lock().unwrap().clone()
    }
}

impl Drop for SignIn {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Asks again and again whether the user has allowed it, until there is an answer.
fn go_on(#[cfg_attr(target_family = "wasm", allow(unused_mut))] mut asking: Asking, tell: impl Fn(Step) + Send + 'static, stop: Arc<AtomicBool>) {
    let end = |end: Result<String, String>| end.map_or_else(Step::Failed, Step::Done);
    let look = move |asking: &mut Asking| if stop.load(Ordering::Relaxed) { Some(Err("Sign-in cancelled".into())) } else { asking.answer() };
    #[cfg(target_family = "wasm")]
    {
        // It gives way to whatever else waits in the line.
        fn again(mut asking: Asking, look: impl Fn(&mut Asking) -> Option<Result<String, String>> + 'static, done: impl FnOnce(Result<String, String>) + 'static) {
            crate::aside::later(move || match look(&mut asking) {
                Some(end) => done(end),
                None => again(asking, look, done),
            });
        }
        again(asking, look, move |e| tell(end(e)));
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let answer = loop {
            if let Some(answer) = look(&mut asking) {
                break answer;
            }
            std::thread::sleep(Duration::from_millis(200));
        };
        tell(end(answer));
    }
}

struct Asking {
    device: String,
    until: Instant,
    pause: Duration,
    next: Instant,
}

impl Asking {
    fn again(from: Waits) -> Self {
        let now = Instant::now();
        Self { device: from.device, until: now + Duration::from_secs((from.until - crate::now()).clamp(1, 3600) as u64), pause: Duration::from_secs(5), next: now }
    }
    fn begin(open: &Mutex<Option<Waits>>, tell: &dyn Fn(Step)) -> Result<Self, String> {
        let v = form("/device/code", &[("scope", SCOPE)])?;
        let (device, code) = (text(&v, "device_code"), text(&v, "user_code"));
        if device.is_empty() || code.is_empty() {
            return Err(format!("Google refused the sign-in ({})", text(&v, "error")));
        }
        let page = [text(&v, "verification_url"), text(&v, "verification_uri"), "https://www.google.com/device".into()].into_iter().find(|p| !p.is_empty()).unwrap_or_default();
        let whole = [text(&v, "verification_url_complete"), text(&v, "verification_uri_complete")].into_iter().find(|p| !p.is_empty());
        // The code only goes into the link if Google itself puts it there. Added here, Google refused the
        // sign-in in the end ("invalid_request").
        let link = whole.unwrap_or_else(|| format!("{}{page}", if page.contains("://") { "" } else { "https://" }));
        let lasts = v["expires_in"].as_u64().unwrap_or(900).min(3600);
        *open.lock().unwrap() = Some(Waits { device: device.clone(), until: crate::now() + lasts as i64, ..Default::default() });
        tell(Step::Code { code, page, link });
        let pause = Duration::from_secs(v["interval"].as_u64().unwrap_or(5).clamp(1, 60));
        let now = Instant::now();
        Ok(Self { device, until: now + Duration::from_secs(lasts), pause, next: now + pause })
    }

    /// How it ended, or None as long as it goes on. Google is asked only as often as it wants.
    fn answer(&mut self) -> Option<Result<String, String>> {
        let now = Instant::now();
        if now >= self.until {
            return Some(Err("The code has expired. Try again".into()));
        }
        if now < self.next {
            return None;
        }
        // A short break of the network does not end it.
        let v = form("/token", &[("device_code", &self.device), ("grant_type", "urn:ietf:params:oauth:grant-type:device_code")]);
        self.next = Instant::now() + self.pause;
        let v = v.ok()?;
        let lasting = text(&v, "refresh_token");
        if !lasting.is_empty() {
            return Some(Ok(lasting));
        }
        Some(Err(match text(&v, "error").as_str() {
            "authorization_pending" => return None,
            "slow_down" => {
                self.pause += Duration::from_secs(5);
                self.next += Duration::from_secs(5);
                return None;
            }
            "access_denied" => "Access was not allowed. Sign in again and allow it".into(),
            "expired_token" => "The code has expired. Try again".into(),
            e => format!("Google refused the sign-in ({e})"),
        }))
    }
}

/// Says that the user has to sign in again.
pub const SIGN_IN: &str = "Sign in to Google again";

/// A copy of what was shared, from before a day.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
pub struct Earlier {
    pub id: String,
    /// Such as 2026-12-29.
    pub day: String,
}

/// The user's folder, open for a few minutes.
pub struct Drive {
    token: String,
}

impl Drive {
    pub fn open(lasting: &str) -> Result<Self, String> {
        let v = form("/token", &[("refresh_token", lasting), ("grant_type", "refresh_token")])?;
        let token = text(&v, "access_token");
        match text(&v, "error").as_str() {
            _ if !token.is_empty() => Ok(Self { token }),
            "invalid_grant" => Err(SIGN_IN.into()),
            e => Err(format!("Google refused the access ({e})")),
        }
    }

    fn ask(&self, method: &str, path: &str, kind: &str, body: &[u8]) -> Result<Vec<u8>, String> {
        match net::send(method, &format!("{}{path}", hosts().1), Some(&self.token), kind, body)? {
            (200..=299, answer) => Ok(answer),
            (401, _) => Err(SIGN_IN.into()),
            (status, answer) => {
                let full = String::from_utf8_lossy(&answer).contains("storageQuotaExceeded");
                Err(if full { "Your Google Drive is full".into() } else { format!("Google Drive refused it ({status})") })
            }
        }
    }

    /// The app's files there, the oldest first. A mark that only the app sees tells them, so they can be
    /// renamed and moved. Two devices may have begun at the same moment.
    /// The second are the earlier copies, each with the day that it is from before.
    pub fn files(&self) -> Result<(Vec<String>, Vec<Earlier>), String> {
        let query = format!("spaces=drive&orderBy=createdTime&pageSize=100&fields=files(id,appProperties)&q={}", escape("(appProperties has { key='kind' and value='sync' } or appProperties has { key='kind' and value='earlier' }) and trashed=false"));
        let v: Value = serde_json::from_slice(&self.ask("GET", &format!("/drive/v3/files?{query}"), "", &[])?).map_err(|_| "Google Drive gave an unexpected answer")?;
        let list = v["files"].as_array().ok_or("Google Drive gave an unexpected answer")?;
        let (mut files, mut earlier) = (vec![], vec![]);
        for f in list.iter().filter(|f| !text(f, "id").is_empty()) {
            let (id, day) = (text(f, "id"), text(&f["appProperties"], "day"));
            if day.is_empty() { files.push(id) } else { earlier.push(Earlier { id, day }) }
        }
        Ok((files, earlier))
    }

    pub fn read(&self, id: &str) -> Result<Vec<u8>, String> {
        self.ask("GET", &format!("/drive/v3/files/{}?alt=media", escape(id)), "", &[])
    }

    /// Writes into this file, or a new one.
    pub fn write(&self, id: Option<&str>, bytes: &[u8]) -> Result<(), String> {
        if let Some(id) = id {
            return self.ask("PATCH", &format!("/upload/drive/v3/files/{}?uploadType=media", escape(id)), "application/octet-stream", bytes).map(drop);
        }
        self.add(&format!("{{\"name\":\"{NAME}\",\"description\":\"Keeps IPanaTV the same on your devices. It is encrypted with your sync password.\",\"appProperties\":{{\"kind\":\"sync\"}}}}"), bytes)
    }

    /// Keeps an earlier copy.
    pub fn keep(&self, name: &str, day: &str, bytes: &[u8]) -> Result<(), String> {
        self.add(&format!("{{\"name\":\"{name}\",\"description\":\"What IPanaTV knew before that day, to go back to. It is encrypted with your sync password.\",\"appProperties\":{{\"kind\":\"earlier\",\"day\":\"{day}\"}}}}"), bytes)
    }

    fn add(&self, about: &str, bytes: &[u8]) -> Result<(), String> {
        const EDGE: &str = "ipanatv-7f3a90c1d5";
        let head = format!("--{EDGE}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{about}\r\n--{EDGE}\r\nContent-Type: application/octet-stream\r\n\r\n");
        let body = [head.as_bytes(), bytes, format!("\r\n--{EDGE}--\r\n").as_bytes()].concat();
        self.ask("POST", "/upload/drive/v3/files?uploadType=multipart", &format!("multipart/related; boundary={EDGE}"), &body).map(drop)
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        self.ask("DELETE", &format!("/drive/v3/files/{}", escape(id)), "", &[]).map(drop)
    }
}

#[cfg(test)]
pub mod tests {
    /// The made-up server of the tests.
    pub static HOST: std::sync::OnceLock<String> = std::sync::OnceLock::new();
}
