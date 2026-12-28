//! New versions of the app, from its releases on GitHub. Everything happens in the background, and
//! an update is only put in place after the app has closed. Nothing about the user is sent.
use crate::{net, secret, store};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

pub const PAGE: &str = "https://github.com/mattira-elkjop/IPanaTV/releases/latest";
const LATEST: &str = "https://api.github.com/repos/mattira-elkjop/IPanaTV/releases/latest";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The app has long opened by then, and a stream has probably started.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Release {
    pub version: String,
    link: String,
    sha256: String,
    /// In bytes, or 0 if not known.
    pub size: u64,
}

#[derive(Clone, Default)]
pub enum Stage {
    #[default]
    None,
    UpToDate,
    Available(Release),
    /// With the number of bytes that have arrived.
    Downloading(Release, u64),
    /// Unpacked and waiting for the app to close.
    Ready(Release),
    Failed(String),
}

#[derive(Default)]
pub struct Updates {
    stage: Arc<Mutex<Stage>>,
    busy: Arc<AtomicBool>,
    /// Something plays from the net right now. A download slows down meanwhile.
    pub streaming: Arc<AtomicBool>,
    /// The user has seen the message and put it away.
    pub dismissed: bool,
    /// Open the new version at once when it is ready.
    pub now: bool,
}

pub fn newer(version: &str, than: &str) -> bool {
    let parts = |v: &str| v.trim_start_matches('v').split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>();
    parts(version) > parts(than)
}

/// The Windows package in GitHub's description of a release.
pub fn read_release(json: &[u8]) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    let asset = v["assets"].as_array()?.iter().find(|a| a["name"].as_str().is_some_and(|n| n.starts_with("IPanaTV-") && n.ends_with(".zip")))?;
    Some(Release {
        version: v["tag_name"].as_str()?.trim_start_matches('v').to_string(),
        link: asset["browser_download_url"].as_str().filter(|l| l.starts_with("https://") || cfg!(debug_assertions))?.to_string(),
        sha256: asset["digest"].as_str()?.strip_prefix("sha256:")?.to_lowercase(),
        size: asset["size"].as_u64().unwrap_or(0),
    })
}

fn folder() -> PathBuf {
    store::folder().join("update")
}

impl Updates {
    pub fn stage(&self) -> Stage {
        self.stage.lock().unwrap().clone()
    }

    fn work(&self, wake: impl Fn() + Send + 'static, work: impl FnOnce(&dyn Fn(Stage)) + Send + 'static) {
        if self.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let (stage, busy) = (self.stage.clone(), self.busy.clone());
        std::thread::spawn(move || {
            work(&|s| {
                *stage.lock().unwrap() = s;
                wake();
            });
            busy.store(false, Ordering::SeqCst);
        });
    }

    /// Looks for a new version. With `auto` it is also fetched.
    pub fn check(&self, asked: bool, auto: bool, wake: impl Fn() + Send + 'static) {
        let streaming = self.streaming.clone();
        self.work(wake, move |set| {
            if !asked {
                std::thread::sleep(PATIENCE);
            }
            let link = std::env::var("IPANATV_UPDATES").ok().filter(|_| cfg!(debug_assertions)).unwrap_or(LATEST.into());
            let release = net::fetch_bytes(&link).and_then(|b| read_release(&b).ok_or("there is no release to download".into()));
            match release {
                Ok(r) if newer(&r.version, VERSION) => {
                    if auto { fetch(r, &streaming, set) } else { set(Stage::Available(r)) }
                }
                Ok(_) => set(Stage::UpToDate),
                // Without a connection there is nothing worth saying, unless the user asked.
                Err(e) if asked => set(Stage::Failed(format!("Could not look for updates: {e}."))),
                Err(_) => {}
            }
        });
    }

    pub fn fetch(&self, r: Release, wake: impl Fn() + Send + 'static) {
        let streaming = self.streaming.clone();
        self.work(wake, move |set| fetch(r, &streaming, set));
    }

    /// Hands a waiting update to the new version's own program, which waits until this one has ended.
    pub fn install(&self, open: bool) {
        if let (Stage::Ready(_), Ok(exe)) = (self.stage(), std::env::current_exe()) {
            let mut c = std::process::Command::new(folder().join("IPanaTV.exe"));
            let _ = c.arg("--install").arg(std::process::id().to_string()).arg(exe).arg(if open { "open" } else { "quiet" }).spawn();
        }
    }
}

/// Whether this copy of the app is in a folder that it may change.
pub fn can_install() -> bool {
    let Some(dir) = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_path_buf())) else { return false };
    let test = dir.join("update.tmp");
    let ok = std::fs::write(&test, b"").is_ok();
    let _ = std::fs::remove_file(test);
    ok
}

fn fetch(r: Release, streaming: &AtomicBool, set: &dyn Fn(Stage)) {
    let result = download(&r, streaming, set).and_then(|zip| {
        let _ = std::fs::remove_dir_all(folder());
        unzip(&zip, &folder())?;
        let complete = ["IPanaTV.exe", "vlc/libvlc.dll"].iter().all(|f| folder().join(f).is_file());
        if complete { Ok(()) } else { Err("the package is not complete".into()) }
    });
    set(match result {
        Ok(()) => Stage::Ready(r),
        Err(e) => Stage::Failed(format!("The update did not work: {e}.")),
    });
}

fn download(r: &Release, streaming: &AtomicBool, set: &dyn Fn(Stage)) -> Result<Vec<u8>, String> {
    set(Stage::Downloading(r.clone(), 0));
    let mut shown = Instant::now();
    let mut body = net::source(&r.link)?.take(300_000_000);
    let (mut zip, mut buf) = (vec![], vec![0; 64 * 1024]);
    loop {
        let n = body.read(&mut buf).map_err(|_| "the connection was lost")?;
        if n == 0 {
            break;
        }
        zip.extend_from_slice(&buf[..n]);
        // Each step redraws the window, so not for every piece.
        if shown.elapsed() > Duration::from_millis(200) {
            shown = Instant::now();
            set(Stage::Downloading(r.clone(), zip.len() as u64));
        }
        if streaming.load(Ordering::Relaxed) {
            // At most 1 MB per second, so that the stream has room.
            std::thread::sleep(Duration::from_micros(n as u64));
        }
    }
    set(Stage::Downloading(r.clone(), zip.len() as u64));
    if secret::sha256(&zip).as_deref() == Some(&r.sha256) { Ok(zip) } else { Err("the download is damaged".into()) }
}

/// Unpacks a zip file without its outermost folder.
pub fn unzip(zip: &[u8], to: &Path) -> Result<(), String> {
    const BAD: &str = "the package can't be read";
    let n = |at: usize, len: usize| zip.get(at..at + len).map(|b| b.iter().rev().fold(0usize, |n, b| n << 8 | *b as usize)).ok_or(BAD);
    let end = zip.windows(4).rposition(|w| w == b"PK\x05\x06").ok_or(BAD)?;
    let (count, mut at) = (n(end + 10, 2)?, n(end + 16, 4)?);
    for _ in 0..count {
        if n(at, 4)? != 0x02014b50 {
            return Err(BAD.into());
        }
        let (method, time, date, packed, size) = (n(at + 10, 2)?, n(at + 12, 2)?, n(at + 14, 2)?, n(at + 20, 4)?, n(at + 24, 4)?);
        let (name, more, local) = (n(at + 28, 2)?, n(at + 30, 2)? + n(at + 32, 2)?, n(at + 42, 4)?);
        let path = String::from_utf8_lossy(zip.get(at + 46..at + 46 + name).ok_or(BAD)?).replace('\\', "/");
        at += 46 + name + more;
        let Some((_, path)) = path.split_once('/').filter(|(_, p)| !p.is_empty() && !p.ends_with('/')) else { continue };
        if path.contains(':') || !Path::new(path).components().all(|c| matches!(c, Component::Normal(_))) {
            return Err(BAD.into());
        }
        let start = local + 30 + n(local + 26, 2)? + n(local + 28, 2)?;
        let data = zip.get(start..start + packed).ok_or(BAD)?;
        let mut out = Vec::new();
        match method {
            0 => out.extend_from_slice(data),
            8 => drop(flate2::read::DeflateDecoder::new(data).take(size as u64 + 1).read_to_end(&mut out).map_err(|_| BAD)?),
            _ => return Err(BAD.into()),
        }
        if out.len() != size {
            return Err(BAD.into());
        }
        let file = to.join(path);
        let disk = |e: std::io::Error| format!("a file could not be saved ({e})");
        std::fs::create_dir_all(file.parent().unwrap()).map_err(disk)?;
        let mut f = std::fs::File::create(file).map_err(disk)?;
        f.write_all(&out).map_err(disk)?;
        // VLC's list of plugins only counts while the files keep their times.
        let day = chrono::NaiveDate::from_ymd_opt(1980 + (date >> 9) as i32, (date >> 5 & 15) as u32, (date & 31) as u32);
        let time = day.and_then(|d| d.and_hms_opt((time >> 11) as u32, (time >> 5 & 63) as u32, (time & 31) as u32 * 2));
        if let Some(t) = time.and_then(|t| t.and_local_timezone(chrono::Local).earliest()) {
            let _ = f.set_modified(t.into());
        }
    }
    Ok(())
}

fn problem_file() -> PathBuf {
    store::file("update-problem.txt")
}

/// What went wrong with the last installation, if anything. Told once.
pub fn last_problem() -> Option<String> {
    let text = std::fs::read_to_string(problem_file()).ok()?;
    let _ = std::fs::remove_file(problem_file());
    Some(text)
}

/// Copies `from` over `to`. Files that are the same are left alone, and none is ever half-written.
pub fn replace(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for f in std::fs::read_dir(from)? {
            let f = f?;
            replace(&f.path(), &to.join(f.file_name()))?;
        }
        return Ok(());
    }
    if std::fs::read(from)? == std::fs::read(to).unwrap_or_default() {
        return Ok(());
    }
    let new = to.with_extension("new");
    std::fs::copy(from, &new)?;
    // A virus scanner may hold the old file for a moment.
    let mut tries = 0;
    while let Err(e) = std::fs::rename(&new, to) {
        tries += 1;
        if tries == 20 {
            let _ = std::fs::remove_file(new);
            return Err(e);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

/// The new version's part: started with "--install <process> <program> open|quiet". True if this was that.
pub fn installer() -> bool {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [mark, process, target, then] = &args[..] else { return false };
    if mark != "--install" {
        return false;
    }
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    let process = process.to_string_lossy().parse().unwrap_or(0);
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, process);
        if !handle.is_null() {
            WaitForSingleObject(handle, 60_000);
            CloseHandle(handle);
        }
    }
    let target = Path::new(target);
    let result = (|| {
        let own = std::env::current_exe()?;
        // The program comes last: until then the old version still works.
        replace(&own.with_file_name("vlc"), &target.with_file_name("vlc"))?;
        replace(&own, target)
    })();
    if let Err(e) = result {
        let _ = std::fs::write(problem_file(), format!("The last update could not be installed: {e}."));
    }
    if then == "open" {
        let _ = std::process::Command::new(target).spawn();
    }
    true
}

/// Removes the files of an update that has been installed.
pub fn tidy() {
    let _ = std::fs::remove_dir_all(folder());
}
