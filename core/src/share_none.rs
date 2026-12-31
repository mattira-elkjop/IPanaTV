//! Shared folders where the app can't reach any: a web app has no way to them. What is saved about them is
//! kept, for the settings are the same everywhere. `share.rs` is the real one.
use serde::{Deserialize, Serialize};
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

const FRONT: &str = "smb://";

/// A device in the network, and who one is there. Without a name one is a guest.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Login {
    /// Its name or number in the network, with a port if it is an unusual one.
    pub host: String,
    pub user: String,
    pub password: String,
}

pub fn know(_: &[Login]) {}

pub fn is(path: &Path) -> bool {
    path.to_str().is_some_and(|p| p.starts_with(FRONT))
}

fn parts(path: &Path) -> Option<(String, String, String)> {
    let text = path.to_str()?.replace('\\', "/");
    let mut all = text.strip_prefix("smb:")?.split('/').filter(|p| !p.is_empty());
    let (host, share) = (all.next()?.to_string(), all.next()?.to_string());
    Some((host, share, all.collect::<Vec<_>>().join("/")))
}

/// What a person types, such as "\\nas\video\tv", "nas/video" or "smb://192.168.1.5/video", in the one
/// form. Only the device if no share is named.
pub fn tidy(typed: &str) -> Option<PathBuf> {
    let text = typed.trim().trim_matches('"').replace('\\', "/");
    let text = text.get(..4).filter(|s| s.eq_ignore_ascii_case("smb:")).map_or(&text[..], |_| &text[4..]);
    // A login in it would be shown.
    let text = text.trim_start_matches('/');
    let text = text.split_once('/').map_or((text, ""), |(h, r)| (h, r));
    let host = text.0.rsplit('@').next().unwrap_or("").trim();
    if host.is_empty() || host.contains(char::is_whitespace) || host.contains(':') && host.rsplit(':').next().is_none_or(|p| p.parse::<u16>().is_err()) {
        return None;
    }
    let rest: Vec<&str> = text.1.split('/').map(str::trim).filter(|p| !p.is_empty()).collect();
    if rest.iter().any(|p| *p == ".." || *p == ".") {
        return None;
    }
    Some(PathBuf::from(format!("{FRONT}{}{}{}", host.to_lowercase(), if rest.is_empty() { "" } else { "/" }, rest.join("/"))))
}

/// The device of such a path.
pub fn host(path: &Path) -> Option<String> {
    let text = path.to_str()?.replace('\\', "/");
    text.strip_prefix("smb:")?.split('/').find(|p| !p.is_empty()).map(str::to_string)
}

/// "video/tv on nas"
pub fn name(path: &Path) -> String {
    match parts(path) {
        Some((host, share, inside)) => format!("{share}{}{inside} on {host}", if inside.is_empty() { "" } else { "/" }),
        None => path.display().to_string(),
    }
}

fn none<T>() -> Result<T> {
    Err(Error::new(ErrorKind::Unsupported, "This device can't open network folders"))
}

pub fn files(_: &Path) -> Result<Vec<String>> {
    none()
}
pub fn size(_: &Path) -> Result<u64> {
    none()
}
pub fn space(_: &Path) -> Result<(u64, u64)> {
    none()
}
pub fn remove(_: &Path) -> Result<()> {
    none()
}
pub fn make_folder(_: &Path) -> Result<()> {
    none()
}

pub enum Writer {}

impl Writer {
    pub fn create(_: &Path) -> Result<Self> {
        none()
    }
    pub fn go_on(_: &Path, _: u64) -> Result<Self> {
        none()
    }
    pub fn write(&mut self, _: &[u8]) -> Result<()> {
        match *self {}
    }
    pub fn settle(&mut self) -> Result<()> {
        match *self {}
    }
    pub fn close(self) -> Result<()> {
        match self {}
    }
}

pub enum Reader {}

impl Reader {
    pub fn open(_: &Path) -> Result<Self> {
        none()
    }
    pub fn size(&self) -> u64 {
        match *self {}
    }
    pub fn read_at(&mut self, _: u64, _: usize) -> Result<Vec<u8>> {
        match *self {}
    }
}

/// A look around on a device, which never finds anything here.
#[derive(Clone)]
pub struct Visit {
    pub at: PathBuf,
    pub login: Login,
    pub takes: bool,
}

impl Visit {
    pub fn begin(typed: &str, user: &str, password: &str, takes: bool) -> Option<Self> {
        let at = tidy(typed)?;
        Some(Self { login: Login { host: host(&at)?, user: user.trim().into(), password: password.into() }, at, takes })
    }
    pub fn then(&self, at: PathBuf, takes: bool) -> Self {
        Self { at, takes, login: self.login.clone() }
    }
    pub fn found(&self) -> Option<std::result::Result<Vec<String>, String>> {
        Some(Err("This device can't open network folders".into()))
    }
    pub fn is_folder(&self) -> bool {
        parts(&self.at).is_some()
    }
    pub fn inside(&self, name: &str) -> PathBuf {
        PathBuf::from(format!("{}/{name}", self.at.display()))
    }
    pub fn above(&self) -> Option<PathBuf> {
        self.is_folder().then(|| self.at.to_string_lossy().rsplit_once('/').map(|p| p.0.into())).flatten()
    }
}
