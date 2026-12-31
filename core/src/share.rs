//! Folders on other devices in the home network, such as a NAS, a router with a drive or a computer that
//! shares a folder (SMB). They are written as "smb://device/share/folder", without a login. The logins are
//! kept in the settings, and go to nobody but the device itself.
use serde::{Deserialize, Serialize};
use smb2::client::{Connection, stream::FileReader};
use smb2::msg::flush::FlushRequest;
use smb2::msg::write::{WriteRequest, WriteResponse};
use smb2::pack::{ReadCursor, Unpack};
use smb2::types::{Command, CreditCharge, FileId, status::NtStatus};
use smb2::{ClientConfig, ErrorKind as Kind, SmbClient, Tree};
use std::collections::HashMap;
use std::future::Future;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

const FRONT: &str = "smb://";
/// So long a device may take to answer. One that sleeps needs some seconds to start its drive.
const PATIENCE: Duration = Duration::from_secs(12);

/// A device in the network, and who one is there. Without a name one is a guest.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Login {
    /// Its name or number in the network, with a port if it is an unusual one.
    pub host: String,
    pub user: String,
    pub password: String,
}

static LOGINS: Mutex<Vec<Login>> = Mutex::new(vec![]);
type Links = HashMap<String, Arc<tokio::sync::Mutex<Option<Link>>>>;
static LINKS: LazyLock<Mutex<Links>> = LazyLock::new(Default::default);

struct Link {
    client: SmbClient,
    tree: Tree,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the settings know. Called whenever they change.
pub fn know(logins: &[Login]) {
    let mut now = lock(&LOGINS);
    if now[..] != *logins {
        *now = logins.to_vec();
        drop(now);
        lock(&LINKS).clear();
    }
}

pub fn is(path: &Path) -> bool {
    path.to_str().is_some_and(|p| p.starts_with(FRONT) || p.starts_with("smb:\\"))
}

/// The device, the share, and the way inside it.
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

/// Runs what waits for the network. One quiet thread for all shares, made when the first one is asked.
fn run<T>(what: impl Future<Output = Result<T>>) -> Result<T> {
    static DOER: LazyLock<Option<tokio::runtime::Handle>> = LazyLock::new(|| {
        let doer = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
        let handle = doer.handle().clone();
        std::thread::Builder::new().name("shares".into()).spawn(move || doer.block_on(std::future::pending::<()>())).ok()?;
        Some(handle)
    });
    let doer = DOER.as_ref().ok_or_else(|| Error::other("no thread"))?;
    doer.block_on(async { tokio::time::timeout(PATIENCE, what).await.unwrap_or_else(|_| Err(ErrorKind::TimedOut.into())) })
}

fn wrong(e: smb2::Error) -> Error {
    let kind = match e.kind() {
        Kind::AuthRequired | Kind::SigningRequired | Kind::AccessDenied | Kind::GuestSessionRefused | Kind::SignatureInvalid => ErrorKind::PermissionDenied,
        Kind::NotFound => ErrorKind::NotFound,
        Kind::AlreadyExists => ErrorKind::AlreadyExists,
        Kind::DiskFull => ErrorKind::StorageFull,
        Kind::InvalidName => ErrorKind::InvalidFilename,
        Kind::TimedOut => ErrorKind::TimedOut,
        Kind::HostLookupFailed => ErrorKind::HostUnreachable,
        Kind::ConnectionLost | Kind::SessionExpired | Kind::Cancelled => ErrorKind::ConnectionAborted,
        _ => ErrorKind::Other,
    };
    // The text of the error could hold a path or a name.
    kind.into()
}

/// Whether another connection could help.
fn lost(e: &Error) -> bool {
    matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::ConnectionAborted | ErrorKind::HostUnreachable | ErrorKind::Other)
}

async fn client(login: &Login) -> Result<SmbClient> {
    let addr = if login.host.contains(':') { login.host.clone() } else { format!("{}:445", login.host) };
    // A name such as DOMAIN\name.
    let (domain, user) = login.user.split_once('\\').unwrap_or(("", &login.user));
    SmbClient::connect(ClientConfig {
        addr,
        timeout: Duration::from_secs(5),
        username: user.into(),
        password: login.password.clone(),
        domain: domain.into(),
        // What is lost is begun anew here, where it is known how far a recording has come.
        auto_reconnect: false,
        // The login never goes to another device than the one that the user has named.
        dfs_enabled: false,
        ..Default::default()
    }).await.map_err(wrong)
}

fn login(host: &str) -> Login {
    lock(&LOGINS).iter().find(|l| l.host == host).cloned().unwrap_or_else(|| Login { host: host.into(), ..Default::default() })
}

/// Does something with a share, over the connection that is there or a new one.
async fn with<T>(path: &Path, what: impl AsyncFn(&mut SmbClient, &mut Tree, &str) -> std::result::Result<T, smb2::Error>) -> Result<T> {
    let (host, share, inside) = parts(path).ok_or(ErrorKind::InvalidFilename)?;
    let link = lock(&LINKS).entry(format!("{host}/{share}")).or_default().clone();
    let mut link = link.lock().await;
    for again in [true, false] {
        let old = link.is_some();
        // Taken out, so that one that was given up in the middle is not used again.
        let mut l = match link.take() {
            Some(l) => l,
            None => {
                let mut client = client(&login(&host)).await?;
                let tree = client.connect_share(&share).await.map_err(wrong)?;
                Link { client, tree }
            }
        };
        match what(&mut l.client, &mut l.tree, &inside).await.map_err(wrong) {
            Err(e) if lost(&e) => {
                if !(old && again) {
                    return Err(e);
                }
            }
            other => {
                *link = Some(l);
                return other;
            }
        }
    }
    Err(ErrorKind::ConnectionAborted.into())
}

/// The shares of a device, for choosing one. Also tells whether the login is right.
pub fn shares(login: &Login) -> Result<Vec<String>> {
    run(async {
        let mut client = client(login).await?;
        let mut all: Vec<String> = client.list_shares().await.map_err(wrong)?.into_iter().map(|s| s.name).collect();
        all.sort_by_key(|n| n.to_lowercase());
        Ok(all)
    })
}

/// The folders in a folder.
pub fn folders(path: &Path) -> Result<Vec<String>> {
    run(with(path, async |c, t, p| {
        let all = c.list_directory(t, p).await?;
        let mut names: Vec<String> = all.into_iter().filter(|e| e.is_directory && !e.name.starts_with(['.', '$', '@', '#'])).map(|e| e.name).collect();
        names.sort_by_key(|n| n.to_lowercase());
        Ok(names)
    }))
}

/// The names of the files in a folder.
pub fn files(path: &Path) -> Result<Vec<String>> {
    run(with(path, async |c, t, p| Ok(c.list_directory(t, p).await?.into_iter().filter(|e| !e.is_directory).map(|e| e.name).collect())))
}

/// How long a file is.
pub fn size(path: &Path) -> Result<u64> {
    run(with(path, async |c, t, p| Ok(c.stat(t, p).await?.size)))
}

/// The bytes that are free where this folder is.
pub fn free(path: &Path) -> Result<u64> {
    space(path).map(|s| s.0)
}

/// The same, and how large the drive is.
pub fn space(path: &Path) -> Result<(u64, u64)> {
    run(with(path, async |c, t, _| c.fs_info(t).await.map(|i| (i.free_bytes, i.total_bytes))))
}

pub fn remove(path: &Path) -> Result<()> {
    run(with(path, async |c, t, p| c.delete_file(t, p).await))
}

/// Makes a folder, and those that it is in.
pub fn make_folder(path: &Path) -> Result<()> {
    run(with(path, async |c, t, p| {
        let mut way = String::new();
        for part in p.split('/').filter(|p| !p.is_empty()) {
            way = if way.is_empty() { part.into() } else { format!("{way}/{part}") };
            match c.create_directory(t, &way).await {
                // What is there already may also be told as something that is not allowed.
                Err(e) if matches!(e.kind(), Kind::AlreadyExists | Kind::AccessDenied | Kind::SharingViolation) => {}
                other => other?,
            }
        }
        Ok(())
    }))
}

/// A file that is written to, open in a way that lets others read it meanwhile.
pub struct Writer {
    way: Connection,
    tree: Tree,
    file: FileId,
    at: u64,
}

impl Writer {
    /// A new file. An error if there is one of this name.
    pub fn create(path: &Path) -> Result<Self> {
        match size(path) {
            Ok(_) => Err(ErrorKind::AlreadyExists.into()),
            Err(e) if e.kind() == ErrorKind::NotFound => Self::go_on(path, 0),
            Err(e) => Err(e),
        }
    }

    /// Goes on in a file that is there, from this byte.
    pub fn go_on(path: &Path, at: u64) -> Result<Self> {
        run(with(path, async |c, t, p| {
            let mut way = c.connection_for(t)?;
            let (file, _) = t.open_file_readwrite(&mut way, p).await?;
            Ok(Self { way, tree: t.clone(), file, at })
        }))
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        const UNIT: usize = 65_536;
        let mut rest = bytes;
        while !rest.is_empty() {
            // A larger piece costs more of what the device allows to be under way.
            let units = if self.way.credits() >= 16 { 4 } else { 1 };
            let most = self.way.params().map_or(UNIT, |p| p.max_write_size as usize).min(units * UNIT);
            let (piece, later) = rest.split_at(most.min(rest.len()));
            let ask = WriteRequest { data_offset: 0x70, offset: self.at, file_id: self.file, channel: 0, remaining_bytes: 0, write_channel_info_offset: 0, write_channel_info_length: 0, flags: 0, data: piece.to_vec() };
            let done = run(async {
                let frame = self.way.execute_with_credits(Command::Write, &ask, Some(self.tree.tree_id), CreditCharge(piece.len().div_ceil(UNIT) as u16)).await.map_err(wrong)?;
                if frame.header.status != NtStatus::SUCCESS {
                    return Err(wrong(smb2::Error::Protocol { status: frame.header.status, command: Command::Write }));
                }
                WriteResponse::unpack(&mut ReadCursor::new(&frame.body)).map(|r| r.count as usize).map_err(wrong)
            })?;
            if done != piece.len() {
                return Err(ErrorKind::WriteZero.into());
            }
            self.at += done as u64;
            rest = later;
        }
        Ok(())
    }

    /// When this returns, everything is on the disk there.
    pub fn settle(&mut self) -> Result<()> {
        run(async {
            let frame = self.way.execute(Command::Flush, &FlushRequest { file_id: self.file }, Some(self.tree.tree_id)).await.map_err(wrong)?;
            if frame.header.status == NtStatus::SUCCESS { Ok(()) } else { Err(wrong(smb2::Error::Protocol { status: frame.header.status, command: Command::Flush })) }
        })
    }

    pub fn close(mut self) -> Result<()> {
        self.settle()
    }
}

/// Tells the device that nobody writes to it any more, if it is still there.
impl Drop for Writer {
    fn drop(&mut self) {
        let _ = run(async { tokio::time::timeout(Duration::from_secs(2), self.tree.close_handle(&mut self.way, self.file)).await.map(drop).map_err(|_| ErrorKind::TimedOut.into()) });
    }
}

/// A file that is read here and there. It knows how long the file was when it was opened.
pub struct Reader {
    file: Option<FileReader>,
    path: PathBuf,
}

impl Reader {
    pub fn open(path: &Path) -> Result<Self> {
        Ok(Self { file: Some(Self::file(path)?), path: path.into() })
    }

    fn file(path: &Path) -> Result<FileReader> {
        run(with(path, async |c, t, p| c.open_file_reader(t, p).await))
    }

    pub fn size(&self) -> u64 {
        self.file.as_ref().map_or(0, |f| f.size())
    }

    pub fn read_at(&mut self, at: u64, most: usize) -> Result<Vec<u8>> {
        for again in [true, false] {
            if self.file.is_none() {
                self.file = Some(Self::file(&self.path)?);
            }
            let file = self.file.as_ref().unwrap();
            match run(async { file.read_at(at, most as u64).await.map_err(wrong) }) {
                Err(e) if again && lost(&e) => self.let_go(),
                other => return other,
            }
        }
        Err(ErrorKind::ConnectionAborted.into())
    }

    fn let_go(&mut self) {
        let f = self.file.take();
        let _ = run(async { drop(f); Ok(()) });
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.let_go();
    }
}

/// Why a device or a folder can't be used, for the user.
fn trouble(e: &Error) -> &'static str {
    match e.kind() {
        ErrorKind::PermissionDenied => "The device does not let IPanaTV in. Are the user name and the password right, and may this user write there?",
        ErrorKind::NotFound => "The device has no shared folder of that name",
        ErrorKind::HostUnreachable => "No device of that name was found in your network. Its number, such as 192.168.1.20, always works",
        ErrorKind::StorageFull => "There is no room left in that folder",
        ErrorKind::InvalidFilename => "That is not the address of a folder in the network",
        _ => "The device does not answer. Is it on, and does it share folders with Windows computers (SMB)?",
    }
}

/// Writes a small file and deletes it again.
fn try_out(folder: &Path) -> Result<()> {
    make_folder(folder)?;
    let test = PathBuf::from(format!("{}/ipanatv-{}.tmp", folder.display(), crate::now()));
    let mut w = Writer::create(&test)?;
    let done = w.write(b"IPanaTV was here to see whether it can write.").and_then(|_| w.close());
    remove(&test)?;
    done
}

/// Looks around on a device for a folder to use, without anybody waiting for it.
#[derive(Clone)]
pub struct Visit {
    /// The device alone, or a folder on it.
    pub at: PathBuf,
    pub login: Login,
    /// Whether it can be used is tried, instead of what is in it.
    pub takes: bool,
    found: Arc<Mutex<Option<std::result::Result<Vec<String>, String>>>>,
}

impl Visit {
    /// `typed` is the address in any form. None if it is none. `takes` is for the folder that is chosen.
    pub fn begin(typed: &str, user: &str, password: &str, takes: bool) -> Option<Self> {
        let at = tidy(typed)?;
        let login = Login { host: host(&at)?, user: user.trim().into(), password: password.into() };
        let visit = Self { at, login, takes, found: Default::default() };
        visit.go();
        Some(visit)
    }

    /// On to another folder, or to trying this one.
    pub fn then(&self, at: PathBuf, takes: bool) -> Self {
        let visit = Self { at, takes, found: Default::default(), login: self.login.clone() };
        visit.go();
        visit
    }

    fn go(&self) {
        // The settings get it only once it has worked.
        {
            let mut all = lock(&LOGINS);
            if !all.contains(&self.login) {
                all.retain(|l| l.host != self.login.host);
                all.push(self.login.clone());
                let front = format!("{}/", self.login.host);
                lock(&LINKS).retain(|k, _| !k.starts_with(&front));
            }
        }
        let one = self.clone();
        std::thread::spawn(move || {
            let found = if one.takes { try_out(&one.at).map(|_| vec![]) } else if parts(&one.at).is_none() { shares(&one.login) } else { folders(&one.at) };
            *lock(&one.found) = Some(found.map_err(|e| trouble(&e).to_string()));
        });
    }

    /// The names of what is there, or what is wrong. None as long as it has not answered.
    pub fn found(&self) -> Option<std::result::Result<Vec<String>, String>> {
        lock(&self.found).clone()
    }

    /// Whether this is a folder, and not only the device.
    pub fn is_folder(&self) -> bool {
        parts(&self.at).is_some()
    }

    pub fn inside(&self, name: &str) -> PathBuf {
        PathBuf::from(format!("{}/{name}", self.at.display()))
    }

    /// The folder that this one is in, or the device.
    pub fn above(&self) -> Option<PathBuf> {
        self.is_folder().then(|| self.at.to_string_lossy().rsplit_once('/').map(|p| p.0.into())).flatten()
    }
}
