//! Settings, watch history and the list of downloads, kept as small files in the user's profile.
use crate::{accounts::Account, secret};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

pub fn folder() -> PathBuf {
    if let Some(dir) = std::env::var_os("IPANATV_DATA") {
        return dir.into();
    }
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("IPanaTV")
}

pub fn file(name: &str) -> PathBuf {
    folder().join(name)
}

/// Replaces a file in one step, so a crash can't leave a half-written one.
pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(folder())?;
    let new = path.with_extension("new");
    std::fs::write(&new, bytes)?;
    std::fs::rename(&new, path)
}

fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    let path = file(&format!("{name}.dat"));
    if let Ok(sealed) = std::fs::read(&path) {
        return secret::open(&folder(), &sealed).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| {
            // Keep an unreadable file for rescue instead of silently overwriting it.
            let _ = std::fs::rename(&path, path.with_extension("damaged"));
            T::default()
        });
    }
    // A plain file placed here by hand is taken over: encrypted, and the readable copy removed.
    let plain = file(&format!("{name}.json"));
    let text = std::fs::read_to_string(&plain).unwrap_or_default();
    serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default()
}

fn save<T: Serialize>(name: &str, value: &T) -> bool {
    let Some(sealed) = serde_json::to_vec(value).ok().and_then(|b| secret::seal(&folder(), &b)) else { return false };
    write(&file(&format!("{name}.dat")), &sealed).is_ok()
}

fn take_over<T: Serialize>(name: &str, value: &T) {
    let plain = file(&format!("{name}.json"));
    if plain.exists() && save(name, value) {
        let _ = std::fs::remove_file(plain);
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub accounts: Vec<Account>,
    /// Id of the playlist in use.
    pub active: String,
    pub volume: i32,
    /// Show covers in a grid instead of a list.
    pub covers: bool,
    /// Name of the last chosen subtitle track, chosen again when a stream has it. Empty means off.
    pub subtitle: Option<String>,
    /// Fetch covers and logos from the servers named in the playlist.
    pub images: bool,
    /// Share of the window's width used by the video and the TV guide.
    pub side: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { accounts: vec![], active: String::new(), volume: 100, covers: false, subtitle: None, images: true, side: 0.42 }
    }
}

impl Settings {
    pub fn load() -> Self {
        let s: Self = load("settings");
        take_over("settings", &s);
        s
    }
    pub fn save(&self) {
        save("settings", self);
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Watched {
    pub key: String,
    pub title: String,
    pub live: bool,
    /// Where watching stopped and the full length, in milliseconds. Unused for live channels.
    pub position: i64,
    pub length: i64,
    /// Unix time of the last viewing.
    pub last: i64,
}

impl Watched {
    /// Within the last 5%, which is normally the end credits.
    pub fn finished(&self) -> bool {
        self.length > 0 && self.position >= self.length / 100 * 95
    }
    /// Where to continue: a few seconds early, to pick up the thread. Live channels never resume.
    pub fn resume(&self) -> Option<i64> {
        (!self.live && !self.finished() && self.position >= 30_000).then(|| self.position - 5_000)
    }
}

/// Most recently watched first.
#[derive(Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct History {
    pub entries: Vec<Watched>,
}

impl History {
    pub fn load() -> Self {
        load("history")
    }
    pub fn save(&self) {
        save("history", self);
    }
    pub fn get(&self, key: &str) -> Option<&Watched> {
        self.entries.iter().find(|e| e.key == key)
    }
    pub fn record(&mut self, entry: Watched) {
        self.entries.retain(|e| e.key != entry.key);
        self.entries.insert(0, entry);
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Saved {
    pub key: String,
    pub path: PathBuf,
    pub done: bool,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct Downloads {
    pub files: Vec<Saved>,
}

impl Downloads {
    pub fn load() -> Self {
        load("downloads")
    }
    pub fn save(&self) {
        save("downloads", self);
    }
    pub fn get(&self, key: &str) -> Option<&Saved> {
        self.files.iter().find(|f| f.key == key && f.path.exists())
    }
    pub fn set(&mut self, key: &str, path: &Path, done: bool) {
        self.files.retain(|f| f.key != key);
        self.files.push(Saved { key: key.into(), path: path.into(), done });
        self.save();
    }
}
