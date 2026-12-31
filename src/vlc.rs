//! The built-in VLC engine (libVLC 3). It runs on its own thread, because stopping a stream can
//! block until the window thread has responded. The window only sends commands and reads `Status`.
use ipanatv_core::media::Details;
use std::ffi::{CStr, CString, c_char, c_float, c_int, c_void};
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc, atomic::{AtomicBool, AtomicU32, Ordering}};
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

/// libvlc_media_track_t. For sound, `more` points to the number of channels and the rate. For a
/// picture to its height, width, the shape of its dots, and its frames per second as a fraction.
#[repr(C)]
struct Part {
    codec: u32,
    _original: u32,
    id: c_int,
    kind: c_int,
    _level: [c_int; 2],
    more: *const [u32; 2],
}

/// libvlc_chapter_description_t, in milliseconds
#[repr(C)]
struct Mark {
    start: i64,
    length: i64,
    name: *const c_char,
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
    media_player_event_manager(Ptr) -> Ptr;
    event_attach(Ptr, c_int, Told, Ptr) -> c_int;
    media_player_get_time(Ptr) -> i64;
    media_player_set_time(Ptr, i64);
    media_player_set_position(Ptr, f32);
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
    audio_set_delay(Ptr, i64) -> c_int;
    media_player_set_rate(Ptr, c_float) -> c_int;
    video_set_aspect_ratio(Ptr, *const c_char);
    video_set_crop_geometry(Ptr, *const c_char);
    video_get_track(Ptr) -> c_int;
    media_tracks_get(Ptr, *mut *mut *mut Part) -> u32;
    media_tracks_release(*mut *mut Part, u32);
    media_player_get_full_chapter_descriptions(Ptr, c_int, *mut *mut *mut Mark) -> c_int;
    chapter_descriptions_release(*mut *mut Mark, u32);
    media_player_add_slave(Ptr, c_int, *const c_char, bool) -> c_int;
    track_description_list_release(*mut Track);
}

/// libvlc_event_t, as it is for `BUFFERING`: how full the buffer is, up to 100.
#[repr(C)]
struct Event {
    _kind: c_int,
    _from: Ptr,
    full: f32,
}

/// libvlc_callback_t
type Told = unsafe extern "C" fn(*const Event, Ptr);
const BUFFERING: c_int = 0x103;

/// Whether the buffer is full, and how often it has begun to be filled.
static FULL: AtomicBool = AtomicBool::new(false);
static FILLED: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn filling(e: *const Event, _: Ptr) {
    let full = unsafe { (*e).full } >= 100.0;
    if FULL.swap(full, Ordering::Relaxed) && !full {
        FILLED.fetch_add(1, Ordering::Relaxed);
    }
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
    create: unsafe extern "C" fn(Ptr, *const c_char, c_int) -> c_int,
    follow: unsafe extern "C" fn(Ptr, *const c_char, Changed, Ptr) -> c_int,
}

/// vlc_callback_t. The values are unions of eight bytes, which hold a pointer to the text here.
type Changed = unsafe extern "C" fn(Ptr, *const c_char, *const c_char, *const c_char, Ptr) -> c_int;

const TEXT: c_int = 0x40;
const METER: &CStr = c"audiobargraph_a";
const LEVELS: *const c_char = c"audiobargraph_v-i_values".as_ptr();

/// What the level meter has told since it was last asked.
static HEARD: Mutex<Vec<f32>> = Mutex::new(Vec::new());

/// Called on VLC's sound thread for every bit of sound, with the peak of each channel: "0.1:0.2:".
unsafe extern "C" fn heard(_: Ptr, _: *const c_char, _: *const c_char, now: *const c_char, _: Ptr) -> c_int {
    if !now.is_null() {
        let text = unsafe { CStr::from_ptr(now) }.to_bytes();
        let peak = text.split(|b| *b == b':').filter_map(|v| std::str::from_utf8(v).ok()?.parse::<c_float>().ok()).fold(0.0, f32::max);
        if let Ok(mut all) = HEARD.lock()
            && all.len() < 10_000
        {
            all.push(peak);
        }
    }
    0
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
                create: std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn(Ptr, *const c_char, c_int) -> c_int>(get(c"var_Create")?),
                follow: std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn(Ptr, *const c_char, Changed, Ptr) -> c_int>(get(c"var_AddCallback")?),
            })
        }
    }
    /// Switches the level meter on or off for what is opened next. It passes the sound on unchanged.
    unsafe fn meter(&self, player: Ptr, on: bool) {
        const NAME: *const c_char = c"audio-filter".as_ptr();
        let value = if on { METER.as_ptr() } else { c"".as_ptr() } as i64;
        unsafe {
            (self.set)(player, NAME, TEXT, value);
            // The sound output is there from the beginning, and has its own.
            let list = (self.children)(player);
            if list.is_null() {
                return;
            }
            for i in 0..(*list).count.max(0) as usize {
                let child = *(*list).items.add(i);
                if (self.kind)(child, NAME) & 0xf0 == TEXT {
                    (self.set)(child, NAME, TEXT, value);
                }
            }
            (self.release)(list);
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

#[derive(Clone)]
pub enum Source {
    Link(String),
    File(std::path::PathBuf),
}

pub enum Command {
    /// `start` in milliseconds, `buffer` in seconds. `id` comes back in `Status`, to tell old and new streams apart.
    /// `listen` turns the level meter on.
    Play { id: u64, source: Source, start: i64, buffer: f32, listen: bool },
    Pause(bool),
    Seek(i64),
    /// To a part of the whole, from 0 to 1, for what the engine can't find a time in.
    Place(f32),
    Volume(i32),
    Audio(i32),
    Subtitle(i32),
    SubtitleFile(std::path::PathBuf),
    /// Of the subtitles and the sound, in milliseconds. Later is positive.
    Delays(i64, i64),
    Rate(f32),
    /// The shape that the picture is given, and the one that is cut out of it, such as "16:9", or nothing.
    Shape(String, String),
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
    /// Name, start and end of each chapter.
    pub chapters: Vec<(String, i64, i64)>,
    /// Bytes per second that arrive now, and that the stream has used on average. Zero if not known.
    pub arriving: f64,
    pub needed: f64,
    /// How often the buffer has run empty, or was filled for another reason.
    pub empty: u32,
    pub details: Details,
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

/// Works out which place in the film each level belongs to. They come in bursts and some time before
/// they are heard, but each of them stands for a bit of sound of the same length.
pub struct Places {
    /// Levels since `reset`, and the first moment: the place that was heard then, and how many there were.
    count: usize,
    first: Option<(i64, usize)>,
    /// Kept until the length of a bit is known.
    waiting: Vec<f32>,
    /// The length of a bit, and the place of the next one, in milliseconds.
    length: Option<f64>,
    next: Option<f64>,
    /// How far the sound is ahead of what is heard.
    ahead: f64,
    from_start: bool,
}

impl Default for Places {
    fn default() -> Self {
        // VLC prepares two seconds of sound.
        Self { count: 0, first: None, waiting: vec![], length: None, next: None, ahead: 2_000.0, from_start: false }
    }
}

impl Places {
    /// Another film. How far the sound is ahead stays the same.
    pub fn open(&mut self, start: i64) {
        *self = Self { ahead: self.ahead, from_start: start == 0, ..Default::default() };
    }
    /// After a jump.
    pub fn jump(&mut self) {
        (self.count, self.first, self.next, self.from_start) = (0, None, None, false);
        self.waiting.clear();
    }
    /// `time` is the place that is heard now, 0 if it is not known yet. `rate` is the number of
    /// samples per second, or 0.
    pub fn add(&mut self, levels: Vec<f32>, time: i64, rate: u32) -> Vec<(i64, f32)> {
        if levels.is_empty() {
            return vec![];
        }
        self.count += levels.len();
        self.waiting.extend(levels);
        if time <= 0 {
            return vec![];
        }
        let (since, before) = *self.first.get_or_insert((time, self.count));
        if time - since >= 8_000 && self.count > before {
            let length = bit((time - since) as f64 / (self.count - before) as f64, rate);
            if self.length.is_none() && self.from_start {
                let ahead = self.count as f64 * length - time as f64;
                if (0.0..4_000.0).contains(&ahead) {
                    self.ahead = ahead;
                }
            }
            self.length = Some(length);
        }
        let Some(length) = self.length else { return vec![] };
        let end = time as f64 + self.ahead;
        let mut at = self.next.unwrap_or(end - self.waiting.len() as f64 * length);
        let out = self.waiting.drain(..).map(|v| { at += length; ((at - length) as i64, v) }).collect();
        // What is reported goes in steps, so small differences only count a little.
        self.next = Some(if (end - at).abs() > 700.0 { end } else { at + (end - at) / 16.0 });
        out
    }
}

/// The length of a bit of sound in milliseconds, from a rough measure. Most formats have fixed ones.
fn bit(about: f64, rate: u32) -> f64 {
    let exact = [256, 480, 512, 576, 960, 1024, 1152, 1536, 1920, 2048, 4096].map(|n| n as f64 * 1000.0 / rate.max(1) as f64);
    exact.into_iter().find(|e| (about / e - 1.0).abs() < 0.035).unwrap_or(about)
}

pub struct Player {
    levels: Arc<Mutex<(u64, Vec<(i64, f32)>)>>,
    commands: mpsc::Sender<Command>,
    status: Arc<Mutex<Status>>,
}

impl Player {
    pub fn new(window: isize, wake: impl Fn() + Send + 'static) -> Self {
        let (commands, inbox) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let shared = status.clone();
        let levels = Arc::new(Mutex::new((0, vec![])));
        let told = levels.clone();
        std::thread::spawn(move || {
            if let Err(e) = work(window, inbox, &shared, &told, &wake) {
                let mut s = shared.lock().unwrap();
                (s.error, s.state) = (Some(e), State::Failed);
                drop(s);
                wake();
            }
        });
        Self { levels, commands, status }
    }
    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
    /// How loud this stream has been since the last call: the place in milliseconds, and the peak.
    pub fn levels(&self, id: u64) -> Vec<(i64, f32)> {
        let mut told = self.levels.lock().unwrap();
        if told.0 == id { std::mem::take(&mut told.1) } else { vec![] }
    }
    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
}

fn load() -> Result<Api, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dll = exe.parent().unwrap_or(Path::new(".")).join("vlc").join("libvlc.dll");
    let missing = "Player files are missing. Keep the \"vlc\" folder next to the app, or download IPanaTV again.";
    if !dll.exists() {
        return Err(missing.into());
    }
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = dll.as_os_str().encode_wide().chain([0]).collect();
    // Full path and altered search path: its companion DLL is only taken from the same folder.
    unsafe { Api::load(LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH)) }.ok_or(missing.into())
}

/// What the picture and the sound that are playing are made of.
unsafe fn details(api: &Api, player: Ptr) -> Details {
    unsafe {
        let media = (api.media_player_get_media)(player);
        if media.is_null() {
            return Details::default();
        }
        let mut parts: *mut *mut Part = std::ptr::null_mut();
        let count = (api.media_tracks_get)(media, &mut parts);
        // The one that is chosen, or the first.
        let part = |kind: c_int, now: c_int| (0..count as usize).map(|n| &**parts.add(n)).filter(|p| p.kind == kind && !p.more.is_null()).min_by_key(|p| p.id != now);
        let name = |p: &Part| String::from_utf8_lossy(&p.codec.to_le_bytes()).trim_matches(['\0', ' ']).to_string();
        let mut told = Details::default();
        if let Some(p) = part(0, (api.audio_get_track)(player)) {
            let [channels, rate] = *p.more;
            (told.audio, told.channels, told.rate) = (name(p), channels, rate);
        }
        if let Some(p) = part(1, (api.video_get_track)(player)) {
            let [height, width, _, _, frames, by] = *(p.more as *const [u32; 6]);
            (told.video, told.width, told.height) = (name(p), width, height);
            told.frames = if by > 0 && frames / by < 1000 { frames as f32 / by as f32 } else { 0.0 };
        }
        if count > 0 {
            (api.media_tracks_release)(parts, count);
        }
        (api.media_release)(media);
        told
    }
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

fn work(window: isize, inbox: mpsc::Receiver<Command>, shared: &Mutex<Status>, levels: &Mutex<(u64, Vec<(i64, f32)>)>, wake: &dyn Fn()) -> Result<(), String> {
    let api = load()?;
    let core = Core::load();
    let mut args: Vec<CString> = ["--quiet", "--no-video-title-show", "--no-osd"].map(text).into();
    let meter_there = std::env::current_exe().is_ok_and(|e| e.with_file_name("vlc").join("plugins/audio_filter/libaudiobargraph_a_plugin.dll").exists());
    if meter_there {
        // Every value, and no alarm when it is silent.
        args.extend(["--audiobargraph_a-silence=0", "--audiobargraph_a-bargraph_repetition=-1"].map(text));
    }
    let args: Vec<_> = args.iter().map(|a| a.as_ptr()).collect();
    unsafe {
        let vlc = (api.new)(args.len() as c_int, args.as_ptr());
        if vlc.is_null() {
            return Err("The player couldn't start. Restart the app.".into());
        }
        let player = (api.media_player_new)(vlc);
        (api.event_attach)((api.media_player_event_manager)(player), BUFFERING, filling, std::ptr::null_mut());
        let ear = core.as_ref().filter(|_| meter_there);
        if let Some(c) = ear {
            // The first thing in libvlc_instance_t is the object that the meter reports to.
            let object = *(vlc as *const Ptr);
            (c.create)(object, LEVELS, TEXT);
            (c.follow)(object, LEVELS, heard, std::ptr::null_mut());
        }
        let mut places = Places::default();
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
        let mut rate = 0;
        let (mut lift, mut lifted) = (0, 0);
        let mut delays = (0, 0);
        loop {
            let first = match inbox.recv_timeout(Duration::from_millis(if active { 200 } else { 60_000 })) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(_) => return Ok(()),
            };
            for command in first.into_iter().chain(inbox.try_iter()) {
                match command {
                    Command::Play { id: new, source, start, buffer, listen } => {
                        id = new;
                        let media = match &source {
                            Source::Link(l) => (api.media_new_location)(vlc, text(&ipanatv_core::recorder::Recorder::the().for_player(l)).as_ptr()),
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
                        (api.media_add_option)(media, text(&format!(":network-caching={}", (buffer.clamp(0.3, 60.0) * 1000.0) as u32)).as_ptr());
                        if let Source::Link(l) = &source
                            && let Some(name) = ipanatv_core::net::called_at(l)
                        {
                            (api.media_add_option)(media, text(&format!(":http-user-agent={}", ipanatv_core::net::for_vlc(&name))).as_ptr());
                        }
                        (api.media_player_stop)(player);
                        if let Some(c) = ear {
                            c.meter(player, listen);
                            HEARD.lock().unwrap().clear();
                            *levels.lock().unwrap() = (id, vec![]);
                            places.open(start);
                        }
                        (api.media_player_set_media)(player, media);
                        (api.media_release)(media);
                        (api.media_player_play)(player);
                        (active, was_playing, meter, rate) = (true, false, Meter::default(), 0);
                        // The new picture starts with the subtitles in their usual place.
                        lifted = 0;
                    }
                    Command::Pause(on) => (api.media_player_set_pause)(player, on as c_int),
                    Command::Seek(ms) => {
                        (api.media_player_set_time)(player, ms);
                        HEARD.lock().unwrap().clear();
                        places.jump();
                    }
                    Command::Place(part) => {
                        (api.media_player_set_position)(player, part);
                        HEARD.lock().unwrap().clear();
                        places.jump();
                    }
                    Command::Volume(v) => {
                        volume = v;
                        (api.audio_set_volume)(player, v);
                    }
                    Command::Audio(t) => {
                        (api.audio_set_track)(player, t);
                        places.open(1);
                        (tracks_at, rate) = (Instant::now(), 0);
                    }
                    Command::Subtitle(t) => { (api.video_set_spu)(player, t); tracks_at = Instant::now() }
                    Command::SubtitleFile(f) => {
                        (api.media_player_add_slave)(player, 0, text(&file_link(&f)).as_ptr(), true);
                        tracks_at = Instant::now() + Duration::from_millis(500);
                    }
                    Command::Delays(subtitles, sound) => {
                        delays = (subtitles, sound);
                        (api.video_set_spu_delay)(player, subtitles * 1000);
                        (api.audio_set_delay)(player, sound * 1000);
                    }
                    Command::Rate(rate) => {
                        (api.media_player_set_rate)(player, rate);
                        places.open(1);
                    }
                    Command::Shape(shape, cut) => {
                        let given = |t: &str| if t.is_empty() { None } else { Some(text(t)) };
                        let (shape, cut) = (given(&shape), given(&cut));
                        (api.video_set_aspect_ratio)(player, shape.as_ref().map_or(std::ptr::null(), |t| t.as_ptr()));
                        (api.video_set_crop_geometry)(player, cut.as_ref().map_or(std::ptr::null(), |t| t.as_ptr()));
                    }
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
            let told = std::mem::take(&mut *HEARD.lock().unwrap());
            if !told.is_empty() {
                if rate == 0 {
                    rate = details(&api, player).rate;
                }
                let told = places.add(told, time, rate);
                levels.lock().unwrap().1.extend(told);
            }
            if state == State::Playing && !was_playing {
                // The sound output exists only now, so earlier volume changes had no effect.
                (api.audio_set_volume)(player, volume);
                // They belong to a stream, so a new one begins without.
                if delays != (0, 0) {
                    (api.video_set_spu_delay)(player, delays.0 * 1000);
                    (api.audio_set_delay)(player, delays.1 * 1000);
                }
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
                let mut marks: *mut *mut Mark = std::ptr::null_mut();
                let count = (api.media_player_get_full_chapter_descriptions)(player, -1, &mut marks);
                let mut chapters = vec![];
                for m in (0..count.max(0) as usize).map(|n| &**marks.add(n)) {
                    let name = if m.name.is_null() { String::new() } else { CStr::from_ptr(m.name).to_string_lossy().into_owned() };
                    chapters.push((name, m.start, m.start + m.length));
                }
                if count > 0 {
                    (api.chapter_descriptions_release)(marks, count as u32);
                }
                let told = details(&api, player);
                let mut s = shared.lock().unwrap();
                (s.chapters, s.details) = (chapters, told);
                drop(s);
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
            (s.arriving, s.needed, s.empty) = (meter.arriving, meter.needed(), FILLED.load(Ordering::Relaxed));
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
