//! The built-in VLC engine (libVLC 3). It runs on its own thread, because stopping a stream can
//! block until the window thread has responded. The window only sends commands and reads `Status`.
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};

type Ptr = *mut c_void;

#[repr(C)]
struct Track {
    id: c_int,
    name: *const c_char,
    next: *mut Track,
}

/// libvlc_media_stats_t. The byte counters wrap around in large films.
#[repr(C)]
#[derive(Default)]
struct Stats {
    read: u32,
    _read_rate: f32,
    demuxed: u32,
    _rest: [u32; 12],
}

macro_rules! api {
    ($($name:ident($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        #[allow(non_snake_case)]
        struct Api { $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?),* }
        impl Api {
            unsafe fn load(dll: Ptr) -> Option<Api> {
                unsafe { Some(Api { $($name: std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn($($arg),*) $(-> $ret)?>(
                    GetProcAddress(dll, concat!("libvlc_", stringify!($name), "\0").as_ptr())?)),* }) }
            }
        }
    };
}

api! {
    new(c_int, *const *const c_char) -> Ptr;
    media_new_location(Ptr, *const c_char) -> Ptr;
    media_new_path(Ptr, *const c_char) -> Ptr;
    media_add_option(Ptr, *const c_char);
    media_release(Ptr);
    media_get_stats(Ptr, *mut Stats) -> c_int;
    media_player_new(Ptr) -> Ptr;
    media_player_set_media(Ptr, Ptr);
    media_player_get_media(Ptr) -> Ptr;
    media_player_set_hwnd(Ptr, Ptr);
    media_player_play(Ptr) -> c_int;
    media_player_set_pause(Ptr, c_int);
    media_player_stop(Ptr);
    media_player_get_state(Ptr) -> c_int;
    media_player_get_time(Ptr) -> i64;
    media_player_set_time(Ptr, i64);
    media_player_get_length(Ptr) -> i64;
    video_set_mouse_input(Ptr, u32);
    video_set_key_input(Ptr, u32);
    audio_set_volume(Ptr, c_int) -> c_int;
    audio_get_track(Ptr) -> c_int;
    audio_set_track(Ptr, c_int) -> c_int;
    audio_get_track_description(Ptr) -> *mut Track;
    video_get_spu(Ptr) -> c_int;
    video_set_spu(Ptr, c_int) -> c_int;
    video_get_spu_description(Ptr) -> *mut Track;
    video_set_spu_delay(Ptr, i64) -> c_int;
    media_player_add_slave(Ptr, c_int, *const c_char, bool) -> c_int;
    track_description_list_release(*mut Track);
}

/// vlc_list_t
#[repr(C)]
struct List {
    _kind: c_int,
    count: c_int,
    items: *mut Ptr,
}

/// What VLC's core offers beyond the public interface. It is the only way to move subtitles while
/// they play. Without it they stay where they are. The VLC version is fixed, so this can't change.
struct Core {
    children: unsafe extern "C" fn(Ptr) -> *mut List,
    release: unsafe extern "C" fn(*mut List),
    kind: unsafe extern "C" fn(Ptr, *const c_char) -> c_int,
    set: unsafe extern "C" fn(Ptr, *const c_char, c_int, i64) -> c_int,
}

impl Core {
    fn load() -> Option<Core> {
        let name: Vec<u16> = "libvlccore.dll\0".encode_utf16().collect();
        unsafe {
            let dll = GetModuleHandleW(name.as_ptr());
            if dll.is_null() {
                return None;
            }
            let get = |name: &CStr| GetProcAddress(dll, name.as_ptr() as _);
            Some(Core {
                children: std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn(Ptr) -> *mut List>(get(c"vlc_list_children")?),
                release: std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn(*mut List)>(get(c"vlc_list_release")?),
                kind: std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn(Ptr, *const c_char) -> c_int>(get(c"var_Type")?),
                set: std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn(Ptr, *const c_char, c_int, i64) -> c_int>(get(c"var_SetChecked")?),
            })
        }
    }
    /// Sets the distance on the picture outputs below this object. True if there was one.
    unsafe fn lift(&self, object: Ptr, by: i32, depth: u32) -> bool {
        const NAME: *const c_char = c"sub-margin".as_ptr();
        const INTEGER: c_int = 0x30;
        unsafe {
            if (self.kind)(object, NAME) & 0xf0 == INTEGER {
                return (self.set)(object, NAME, INTEGER, by as i64) == 0;
            }
            let list = (self.children)(object);
            if list.is_null() {
                return false;
            }
            let mut found = false;
            for i in 0..(*list).count.max(0) as usize {
                found |= depth > 0 && self.lift(*(*list).items.add(i), by, depth - 1);
            }
            (self.release)(list);
            found
        }
    }
}

pub enum Source {
    Link(String),
    File(std::path::PathBuf),
}

pub enum Command {
    /// `start` in milliseconds, `buffer` in seconds. `id` comes back in `Status`, to tell old and new streams apart.
    Play { id: u64, source: Source, start: i64, buffer: u32 },
    Pause(bool),
    Seek(i64),
    Volume(i32),
    Audio(i32),
    Subtitle(i32),
    SubtitleFile(std::path::PathBuf),
    /// In milliseconds. Later is positive.
    SubtitleDelay(i64),
    /// Moves the subtitles up by this many pixels on the screen.
    Lift(i32),
    Stop,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum State {
    #[default]
    Idle,
    Opening,
    Playing,
    Paused,
    Ended,
    Failed,
}

#[derive(Clone, Default)]
pub struct Status {
    pub id: u64,
    pub state: State,
    pub time: i64,
    pub length: i64,
    pub audio: Vec<(i32, String)>,
    pub audio_now: i32,
    pub subtitles: Vec<(i32, String)>,
    pub subtitle_now: i32,
    /// Bytes per second that arrive now, and that the stream has used on average. Zero if not known.
    pub arriving: f64,
    pub needed: f64,
    /// Set when the engine itself could not start.
    pub error: Option<String>,
}

/// Works out speeds from the engine's counters.
#[derive(Default)]
pub struct Meter {
    last: Option<(Instant, u32, u32, i64)>,
    pub arriving: f64,
    used: f64,
    played: i64,
}

impl Meter {
    /// `time` is the position in milliseconds while playing, otherwise 0.
    pub fn add(&mut self, now: Instant, read: u32, demuxed: u32, time: i64) {
        let Some((at, r, d, t)) = self.last else {
            self.last = Some((now, read, demuxed, time));
            return;
        };
        let seconds = (now - at).as_secs_f64();
        if seconds < 2.0 {
            return;
        }
        self.arriving = read.wrapping_sub(r) as f64 / seconds;
        // After a jump the position says nothing about how much was played.
        if t > 0 && (0..=(seconds * 1500.0) as i64).contains(&(time - t)) {
            self.used += demuxed.wrapping_sub(d) as f64;
            self.played += time - t;
        }
        self.last = Some((now, read, demuxed, time));
    }
    /// Known after 20 seconds of playing.
    pub fn needed(&self) -> f64 {
        if self.played >= 20_000 { self.used * 1000.0 / self.played as f64 } else { 0.0 }
    }
}

pub struct Player {
    commands: mpsc::Sender<Command>,
    status: Arc<Mutex<Status>>,
}

impl Player {
    pub fn new(window: isize, wake: impl Fn() + Send + 'static) -> Self {
        let (commands, inbox) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let shared = status.clone();
        std::thread::spawn(move || {
            if let Err(e) = work(window, inbox, &shared, &wake) {
                let mut s = shared.lock().unwrap();
                (s.error, s.state) = (Some(e), State::Failed);
                drop(s);
                wake();
            }
        });
        Self { commands, status }
    }
    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
}

fn load() -> Result<Api, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dll = exe.parent().unwrap_or(Path::new(".")).join("vlc").join("libvlc.dll");
    let missing = "The player files are missing. Keep the \"vlc\" folder next to the app.";
    if !dll.exists() {
        return Err(missing.into());
    }
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = dll.as_os_str().encode_wide().chain([0]).collect();
    // Full path and altered search path: its companion DLL is only taken from the same folder.
    unsafe { Api::load(LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH)) }.ok_or(missing.into())
}

fn text(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

pub fn file_link(path: &Path) -> String {
    let mut out = String::from("file:///");
    for b in path.to_string_lossy().replace('\\', "/").bytes() {
        if b.is_ascii_alphanumeric() || b"/:-_.~".contains(&b) { out.push(b as char) } else { out.push_str(&format!("%{b:02X}")) }
    }
    out
}

fn work(window: isize, inbox: mpsc::Receiver<Command>, shared: &Mutex<Status>, wake: &dyn Fn()) -> Result<(), String> {
    let api = load()?;
    let core = Core::load();
    let args: Vec<CString> = ["--quiet", "--no-video-title-show", "--no-osd"].map(text).into();
    let args: Vec<_> = args.iter().map(|a| a.as_ptr()).collect();
    unsafe {
        let vlc = (api.new)(args.len() as c_int, args.as_ptr());
        if vlc.is_null() {
            return Err("The built-in player could not start.".into());
        }
        let player = (api.media_player_new)(vlc);
        (api.media_player_set_hwnd)(player, window as Ptr);
        // Mouse and keyboard go to the app's own window.
        (api.video_set_mouse_input)(player, 0);
        (api.video_set_key_input)(player, 0);

        let mut id = 0;
        let mut active = false;
        let mut volume = 100;
        let mut was_playing = false;
        let mut tracks_at = Instant::now();
        let mut meter = Meter::default();
        let (mut lift, mut lifted) = (0, 0);
        loop {
            let first = match inbox.recv_timeout(Duration::from_millis(if active { 200 } else { 60_000 })) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(_) => return Ok(()),
            };
            for command in first.into_iter().chain(inbox.try_iter()) {
                match command {
                    Command::Play { id: new, source, start, buffer } => {
                        id = new;
                        let media = match &source {
                            Source::Link(l) => (api.media_new_location)(vlc, text(l).as_ptr()),
                            Source::File(f) => (api.media_new_path)(vlc, text(&f.to_string_lossy().replace('/', "\\")).as_ptr()),
                        };
                        if media.is_null() {
                            // An address that the engine can't make sense of.
                            (api.media_player_stop)(player);
                            active = false;
                            *shared.lock().unwrap() = Status { id, state: State::Failed, ..Default::default() };
                            wake();
                            continue;
                        }
                        *shared.lock().unwrap() = Status { id, state: State::Opening, ..Default::default() };
                        wake();
                        if start > 0 {
                            (api.media_add_option)(media, text(&format!(":start-time={}", start / 1000)).as_ptr());
                        }
                        (api.media_add_option)(media, text(&format!(":network-caching={}", buffer.clamp(1, 60) * 1000)).as_ptr());
                        (api.media_player_stop)(player);
                        (api.media_player_set_media)(player, media);
                        (api.media_release)(media);
                        (api.media_player_play)(player);
                        (active, was_playing, meter) = (true, false, Meter::default());
                        // The new picture starts with the subtitles in their usual place.
                        lifted = 0;
                    }
                    Command::Pause(on) => (api.media_player_set_pause)(player, on as c_int),
                    Command::Seek(ms) => (api.media_player_set_time)(player, ms),
                    Command::Volume(v) => {
                        volume = v;
                        (api.audio_set_volume)(player, v);
                    }
                    Command::Audio(t) => { (api.audio_set_track)(player, t); tracks_at = Instant::now() }
                    Command::Subtitle(t) => { (api.video_set_spu)(player, t); tracks_at = Instant::now() }
                    Command::SubtitleFile(f) => {
                        (api.media_player_add_slave)(player, 0, text(&file_link(&f)).as_ptr(), true);
                        tracks_at = Instant::now() + Duration::from_millis(500);
                    }
                    Command::SubtitleDelay(ms) => { (api.video_set_spu_delay)(player, ms * 1000); }
                    Command::Lift(by) => lift = by,
                    Command::Stop => {
                        (api.media_player_stop)(player);
                        active = false;
                        *shared.lock().unwrap() = Status { id, ..Default::default() };
                    }
                }
            }
            if !active {
                continue;
            }
            let state = match (api.media_player_get_state)(player) {
                3 => State::Playing,
                4 => State::Paused,
                5 | 6 => State::Ended,
                7 => State::Failed,
                _ => State::Opening,
            };
            let (time, length) = ((api.media_player_get_time)(player), (api.media_player_get_length)(player));
            if state == State::Playing && !was_playing {
                // The sound output exists only now, so earlier volume changes had no effect.
                (api.audio_set_volume)(player, volume);
                (was_playing, tracks_at) = (true, Instant::now());
            }
            if lift != lifted && was_playing && core.as_ref().is_some_and(|c| c.lift(player, lift, 3)) {
                lifted = lift;
            }
            let list = |first: *mut Track| {
                let mut out = Vec::new();
                let mut t = first;
                while !t.is_null() {
                    out.push(((*t).id, CStr::from_ptr((*t).name).to_string_lossy().into_owned()));
                    t = (*t).next;
                }
                if !first.is_null() {
                    (api.track_description_list_release)(first);
                }
                out
            };
            let tracks = (was_playing && Instant::now() >= tracks_at).then(|| {
                tracks_at = Instant::now() + Duration::from_secs(2);
                (api.audio_set_volume)(player, volume);
                (list((api.audio_get_track_description)(player)), (api.audio_get_track)(player), list((api.video_get_spu_description)(player)), (api.video_get_spu)(player))
            });
            let media = (api.media_player_get_media)(player);
            if !media.is_null() {
                let mut stats = Stats::default();
                if (api.media_get_stats)(media, &mut stats) != 0 {
                    meter.add(Instant::now(), stats.read, stats.demuxed, if state == State::Playing { time } else { 0 });
                }
                (api.media_release)(media);
            }
            let mut s = shared.lock().unwrap();
            (s.arriving, s.needed) = (meter.arriving, meter.needed());
            (s.state, s.length) = (state, length.max(s.length));
            if time > 0 {
                s.time = time;
            }
            if let Some((a, an, t, tn)) = tracks {
                (s.audio, s.audio_now, s.subtitles, s.subtitle_now) = (a, an, t, tn);
            }
            drop(s);
            wake();
        }
    }
}
