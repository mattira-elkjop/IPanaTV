//! The player beside the lists or in full screen: video, controls, and remembering the position.
use crate::store::Watched;
use crate::vlc::{Command, Player, Source, State, Status};
use crate::icons::Icon;
use crate::look::{self, bold, plain};
use crate::{Act, App, Row, View, browse, data, media, net, now, overlay, pause};
use ipanatv_core::recorder::Recorder;
use ipanatv_core::rewind::{Place, Rewind};
use eframe::egui::{self, Align, Key, Label, Layout, Margin, RichText, Slider, Ui, ViewportCommand, pos2, vec2};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Where to reopen a stream after the connection was lost.
#[derive(Clone)]
enum Origin {
    Link(String),
    File(std::path::PathBuf),
}

impl Playing {
    /// The seconds that are fetched ahead since a moment ago.
    fn told(&self) -> Option<f32> {
        self.ahead.filter(|a| a.1.elapsed() < Duration::from_secs(20)).map(|a| a.0)
    }

    /// It uses a connection of the provider's.
    /// It has to begin at once: a channel, and a programme of the past, where each jump begins anew.
    fn brisk(&self) -> bool {
        self.live || self.replay.is_some()
    }

    /// What to tell about a programme of the past, at the place that is shown or looked for.
    fn aired(&self) -> Option<ipanatv_core::past::Aired> {
        self.replay.and_then(|_| ipanatv_core::past::aired(&self.key, self.target.map_or(self.position, |t| t.0), now()))
    }

    pub(crate) fn name(&self) -> &str {
        &self.title
    }

    pub(crate) fn is_past(&self) -> bool {
        self.replay.is_some()
    }

    /// The provider's address.
    pub(crate) fn link(&self) -> String {
        match &self.origin { Origin::Link(l) => l.clone(), Origin::File(_) => String::new() }
    }

    /// The moment that the engine's clock began at. Such a stream can't be moved in: each jump opens another.
    fn base(&self) -> Option<i64> {
        self.replay.or(self.kept)
    }

    pub(crate) fn is_from_provider(&self) -> bool {
        matches!(self.origin, Origin::Link(_)) && !self.relayed && !ipanatv_core::recorder::is_key(&self.key)
    }

    /// The place of a moment in a recording as a part of the whole. The engine does not begin one at a
    /// time, and what it finds by the time can be in the middle of a picture. Also the moment that is there.
    fn place(&self, ms: i64, recorder: &Recorder) -> Option<(f32, i64)> {
        if self.size == 0 || self.live {
            return None;
        }
        let (byte, its) = recorder.byte_soon(&self.key, ms)?;
        Some(((byte as f64 / self.size as f64).min(0.999) as f32, its))
    }

    /// It is to go on from there, which takes a moment.
    fn jump(&mut self, ms: i64) {
        (self.target, self.landed) = (Some((ms, Instant::now())), None);
    }
}

/// Where a title starts.
#[derive(Clone, Copy, PartialEq)]
pub enum Start {
    /// Where it was left.
    Resume,
    Beginning,
    /// In milliseconds.
    At(i64),
}

/// How fast films and episodes can be played.
const RATES: [f32; 7] = [0.75, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

/// The shape of the picture.
#[derive(Clone, Copy, PartialEq, Default)]
pub enum Shape {
    #[default]
    Own,
    /// Cut off at the edges, so that nothing stays black.
    Fill,
    Stretch,
    Wide,
    Old,
}

const SHAPES: [(Shape, &str, &str); 5] = [
    (Shape::Own, "As it is", ""), (Shape::Fill, "Fill", "No black edges: a little is cut off instead"), (Shape::Stretch, "Stretch", "No black edges: the picture is pulled wide or tall instead"),
    (Shape::Wide, "16:9", "For a picture that is squeezed together"), (Shape::Old, "4:3", "For an old programme that is pulled wide"),
];

/// The width of the list over the picture.
const LIST: f32 = 440.0;

const SUBTITLES: [&str; 6] = ["srt", "ass", "ssa", "vtt", "sub", "ttml"];

/// VLC names tracks like "Track 2 - [Finnish]". The number differs between streams, the language does not.
fn language(track: &str) -> &str {
    track.rsplit_once('[').and_then(|(_, l)| l.split(']').next()).unwrap_or(track)
}

/// Windows' own file dialog.
fn pick_subtitle(window: isize) -> Option<std::path::PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let kinds = SUBTITLES.map(|s| format!("*.{s}")).join(";");
    let filter: Vec<u16> = format!("Subtitles\0{kinds}\0All files\0*.*\0\0").encode_utf16().collect();
    let mut name = [0u16; 2048];
    let mut ask: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ask.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    ask.hwndOwner = window as _;
    ask.lpstrFilter = filter.as_ptr();
    ask.lpstrFile = name.as_mut_ptr();
    ask.nMaxFile = name.len() as u32;
    ask.Flags = OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER;
    let end = (unsafe { GetOpenFileNameW(&mut ask) } != 0).then(|| name.iter().position(|c| *c == 0))??;
    Some(String::from_utf16_lossy(&name[..end]).into())
}

pub struct Playing {
    pub(crate) id: u64,
    pub(crate) key: String,
    title: String,
    pub(crate) live: bool,
    /// A programme of the past: how far into it the stream has begun.
    replay: Option<i64>,
    /// A channel that is kept on this device: the moment of it that the stream has begun with.
    pub(crate) kept: Option<i64>,
    /// Where in it the next one is to begin.
    pub(crate) wanted: Option<Place>,
    /// It is paused, and kept from the pause on. That begins when the player has let go of the connection.
    pub(crate) holding: bool,
    pub(crate) hold_since: Option<Instant>,
    /// Something of it has played, or it is known to be refused.
    played: bool,
    refused: bool,
    origin: Origin,
    /// It comes from the recording of this channel.
    relayed: bool,
    /// How long the recording was when it was opened, in milliseconds. The engine knows no more of it.
    opened: i64,
    /// Its size then, in bytes. 0 if it is no recording.
    size: u64,
    pub(crate) position: i64,
    pub(crate) length: i64,
    /// Shown position while the slider is dragged, or until a jump has taken effect.
    pub(crate) target: Option<(i64, Instant)>,
    /// Where the engine says it is since that jump. It plays once it goes on from there.
    landed: Option<i64>,
    saved: Instant,
    retries: u32,
    retry_at: Option<Instant>,
    pub(crate) good_since: Option<Instant>,
    pub(crate) message: Option<String>,
    flow: media::Flow,
    /// The seconds that are fetched ahead for this channel alone, because it kept stopping, and since when.
    ahead: Option<(f32, Instant)>,
    /// Copies that need less: key, quality, and full name. Looked up when the stream proves too slow.
    lighter: Option<Vec<(String, String, String)>>,
    pub(crate) paused_live: bool,
    pub(crate) tracks: bool,
    /// The list is open over the picture in full screen.
    pub(crate) list: bool,
    /// The remembered subtitle choice has been applied to this stream.
    subtitle_set: bool,
    subtitle_delay: i64,
    sound_delay: i64,
    /// What the engine was last told about the shape.
    shaped: (String, String),
    /// The same for the remembered audio language.
    audio_set: bool,
    pub(crate) fullscreen: bool,
    pub(crate) mouse: Instant,
    placed: [i32; 4],
}

impl App {
    pub(crate) fn play(&mut self, key: String, title: String, live: bool, source: Source, start: Start) {
        // A third quick click on a title that has just been opened.
        if start == Start::Resume && self.playing.as_ref().is_some_and(|p| p.key == key && p.saved.elapsed() < Duration::from_secs(1)) {
            return;
        }
        if self.asks_before(&key, &title, live, &source, start) {
            return;
        }
        self.remember(true);
        self.listened();
        if !self.playing.as_ref().is_some_and(|p| p.key == key) {
            Rewind::the().end();
        }
        if live {
            self.extras.channel(&key);
        }
        // A speed check would take part of the connection.
        if let Some(check) = &self.speed {
            check.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            if check.result.lock().unwrap().is_none() {
                self.speed = None;
            }
        }
        let resume = match start {
            Start::At(ms) if !live => Some(ms),
            Start::Resume if !live => self.history.get(&key).and_then(Watched::resume),
            _ => None,
        };
        let origin = match source {
            Source::Link(l) => Origin::Link(l),
            Source::File(f) => Origin::File(f),
        };
        let fullscreen = self.playing.as_ref().is_some_and(|p| p.fullscreen);
        let length = self.history.get(&key).map_or(0, |e| e.length);
        let time = Instant::now();
        self.playing = Some(Playing {
            replay: ipanatv_core::past::read_key(&key).map(|_| 0),
            kept: None, wanted: None, holding: false, hold_since: None,
            played: false,
            refused: false,
            relayed: false, opened: 0, size: 0, id: 0, key, title, live, origin, length, fullscreen,
            position: resume.unwrap_or(0),
            target: None, landed: None, saved: time, retries: 0, retry_at: None, good_since: None, message: None,
            flow: media::Flow::new(time), ahead: None, lighter: None,
            paused_live: false, tracks: false, list: false, subtitle_set: false, audio_set: false, subtitle_delay: 0, sound_delay: 0,
            shaped: Default::default(), mouse: time, placed: [0; 4],
        });
        if self.player.is_none() {
            // A plain black child window for VLC to draw in. It is disabled so that mouse and
            // keyboard input reaches the app's window underneath.
            let class: Vec<u16> = "IPanaTV video\0".encode_utf16().collect();
            self.video = unsafe {
                let mut c: WNDCLASSW = std::mem::zeroed();
                c.lpfnWndProc = Some(DefWindowProcW);
                c.hbrBackground = windows_sys::Win32::Graphics::Gdi::GetStockObject(windows_sys::Win32::Graphics::Gdi::BLACK_BRUSH);
                c.lpszClassName = class.as_ptr();
                RegisterClassW(&c);
                CreateWindowExW(0, class.as_ptr(), std::ptr::null(), WS_CHILD | WS_DISABLED | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                    0, 0, 16, 16, self.window as _, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null()) as isize
            };
            let ctx = self.ctx.clone();
            self.player = Some(Player::new(self.video, move || ctx.request_repaint()));
        }
        self.send_volume();
        let key = self.playing.as_ref().filter(|p| !p.live).map(|p| p.key.clone());
        if let Some(key) = key {
            self.listen_to(&key);
        }
        self.open();
    }

    /// Silence, while the app is closing.
    pub(crate) fn send_stop(&self) {
        self.send(Command::Stop);
    }

    pub(crate) fn send(&self, command: Command) {
        if let Some(p) = &self.player {
            p.send(command);
        }
    }

    /// Opens the current stream at the remembered position. Live channels always open at the live moment.
    pub(crate) fn open(&mut self) {
        // The provider is asked for the place in a programme of the past.
        let past = self.playing.as_ref().filter(|p| p.replay.is_some()).map(|p| (p.key.clone(), p.position));
        let past = past.and_then(|(key, at)| self.lib.replay_key(&key, "", at));
        self.open_at(past);
    }

    fn open_at(&mut self, past: Option<crate::library::Replay>) {
        self.next_id += 1;
        // It can have got another part meanwhile.
        let recording = self.playing.as_ref().and_then(|p| self.recording_now(&p.key));
        let Some(p) = &mut self.playing else { return };
        if let Some(r) = past {
            (p.origin, p.replay) = (Origin::Link(r.url), Some(r.from));
        }
        p.size = recording.as_ref().map_or(0, |r| r.1);
        match recording {
            Some((Source::File(f), _)) => p.origin = Origin::File(f),
            Some((Source::Link(l), _)) => p.origin = Origin::Link(l),
            None => {}
        }
        (p.id, p.retry_at, p.good_since, p.paused_live, p.holding) = (self.next_id, None, None, false, false);
        (p.subtitle_set, p.audio_set) = (false, false);
        let source = match p.origin.clone() {
            // A channel that is being recorded comes from the recording.
            Origin::Link(l) if p.live => {
                // One that is kept goes on where it was, also after something went wrong.
                let behind = p.kept_now().filter(|n| p.behind(n).is_some()).and_then(|_| Rewind::the().jump(&p.key, p.position, p.position));
                let link = p.wanted.take().or(behind).map_or_else(|| self.lib.source_of(&p.key, &l), |place| place.url);
                p.kept = Rewind::the().begins(&link);
                if let Some(from) = p.kept {
                    p.position = from;
                    p.jump(from);
                }
                Source::Link(link)
            }
            Origin::Link(l) => Source::Link(l),
            Origin::File(f) => Source::File(f),
        };
        p.relayed = p.live && self.lib.recorder.records(&p.key);
        p.opened = self.lib.recorder.length(&p.key);
        // In a recording it is brought to its place as soon as it plays.
        let start = if p.live || p.replay.is_some() || p.size > 0 { 0 } else { p.position };
        let rate = if p.live { 1.0 } else { self.rate };
        let delays = Command::Delays(p.subtitle_delay, p.sound_delay);
        p.flow.interrupted(Instant::now());
        let id = p.id;
        let buffer = if p.brisk() { p.ahead.map_or(self.lib.settings.live_buffer, |a| a.0) } else if p.size > 0 { 1.0 } else { self.lib.settings.film_buffer };
        let listen = !p.live && p.replay.is_none() && self.lib.settings.skip_intro;
        self.send(delays);
        self.send(Command::Rate(rate));
        self.send(Command::Play { id, source, start, buffer, listen });
    }

    /// Stores the current position in the history.
    pub(crate) fn remember(&mut self, force: bool) {
        let Some(p) = &mut self.playing else { return };
        // Opening something that never played is not watching it.
        if p.good_since.is_none() && p.retries == 0 && !p.paused_live || (!force && p.saved.elapsed() < Duration::from_secs(10)) {
            return;
        }
        p.saved = Instant::now();
        let (position, length) = if p.live { (0, 0) } else { (p.position, p.length) };
        let entry = Watched { key: p.key.clone(), title: p.title.clone(), live: p.live, position, length, last: now(), done: false };
        if self.in_history() && self.history.entries.first().is_none_or(|e| e.key != entry.key) {
            // The list on screen changes its order.
            self.keep_selection(|app| app.lib.record(entry));
        } else {
            let waiting = self.lib.waiting.len();
            self.lib.record(entry);
            if self.view == View::Next && self.lib.waiting.len() != waiting {
                self.keep_selection(|_| ());
                self.selected = self.selected.filter(|r| *r < self.rows.len());
            }
        }
    }

    pub(crate) fn plays_from(&self, account: &str) -> bool {
        self.playing.as_ref().is_some_and(|p| p.key.split('/').next() == Some(account))
    }

    /// The current position if this title is playing.
    pub(crate) fn position_of(&self, key: &str) -> Option<i64> {
        self.playing.as_ref().filter(|p| p.key == key).map(|p| p.position)
    }

    /// The progress of the download that is being watched while it runs.
    fn growing(&self) -> Option<net::Progress> {
        let (p, d) = (self.playing.as_ref()?, self.download.as_ref()?);
        let same = matches!(&p.origin, Origin::File(f) if *f == d.path);
        Some(d.progress()).filter(|g| same && g.state == net::State::Running)
    }

    /// The name of the other program that can play titles, if the user has chosen one.
    pub(crate) fn other_player(&self) -> Option<String> {
        std::path::Path::new(&self.settings.other_player).file_stem().map(|n| n.to_string_lossy().into())
    }

    pub(crate) fn play_outside(&mut self, row: usize) {
        let to: std::ffi::OsString = if let Some(Row::File(n)) = self.rows.get(row) {
            self.downloads.files[*n].path.clone().into()
        } else if let Some(r) = self.rows.get(row).and_then(|r| self.recording_of(*r)) {
            match self.recording_source(&r.key) {
                Some(Source::File(f)) => f.into(),
                Some(Source::Link(l)) => l.into(),
                None => return self.status = "That recording can't be reached now.".into(),
            }
        } else if let Some(n) = self.item_at(row) {
            let key = self.key_of(Row::Item(n));
            if self.lib.disturbs(&key) {
                return self.status = "Something is being recorded, and another program would take its connection.".into();
            }
            // The one that is recorded comes from there.
            self.lib.recorder.live_address(&key).unwrap_or_else(|| self.lib.recorder.for_player(self.playlist.item(n).url)).into()
        } else {
            return;
        };
        // Most providers allow one stream at a time.
        if self.playing.is_some() {
            self.close_player();
        }
        let program = self.settings.other_player.clone();
        self.status = match std::process::Command::new(&program).arg(to).spawn() {
            Ok(_) => String::new(),
            Err(_) => "That program can't be opened. Choose it again in Settings, Playback.".into(),
        };
    }

    pub(crate) fn toggle_sound(&mut self) {
        let to = if self.settings.volume == 0 { self.loud.max(20) } else { 0 };
        self.loud = self.settings.volume;
        self.settings.volume = to;
        self.change_volume(0);
    }

    pub(crate) fn fullscreen(&self) -> bool {
        self.playing.as_ref().is_some_and(|p| p.fullscreen)
    }

    pub(crate) fn close_player(&mut self) {
        self.remember(true);
        self.listened();
        self.controls_gone();
        self.cut_video(vec![]);
        self.send(Command::Stop);
        Rewind::the().end();
        if self.playing.take().is_some_and(|p| p.fullscreen) {
            self.end_mini();
            self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        }
        unsafe { ShowWindow(self.video as _, SW_HIDE) };
        self.settings.save();
        self.sync.soon();
        // A finished film leaves "Continue watching".
        self.keep_selection(|_| ());
    }

    pub(crate) fn seek(&mut self, ms: i64) {
        // Not past what has been downloaded.
        let there = self.growing().filter(|g| g.total > 0).map_or(1.0, |g| g.bytes as f64 / g.total as f64);
        let Some(p) = &mut self.playing else { return };
        if p.kept.is_some() {
            return self.seek_kept(ms);
        }
        if p.live || p.good_since.is_none() {
            return;
        }
        let ms = ms.clamp(0, (p.length - 2_000).max(0));
        // Nor past the live moment.
        let ms = p.aired().map_or(ms, |a| ms.min(a.most));
        let ms = if there < 1.0 { ms.min((p.length as f64 * there) as i64 - 30_000).max(0) } else { ms };
        let before = std::mem::replace(&mut p.position, ms);
        p.jump(ms);
        p.flow.interrupted(Instant::now());
        if p.replay.is_some() {
            let key = p.key.clone();
            let past = self.lib.replay_jump(&key, before, ms);
            return self.open_at(past);
        }
        // What has been recorded since it was opened is only there when it is opened again.
        if p.opened > 0 && p.length > p.opened && ms > p.opened - 5_000 {
            return self.open_at(None);
        }
        let to = p.place(ms, &self.lib.recorder);
        if let Some((_, its)) = to {
            p.jump(its);
        }
        self.send(to.map_or(Command::Seek(ms), |(part, _)| Command::Place(part)));
    }

    fn change_volume(&mut self, by: i32) {
        self.settings.volume = (self.settings.volume + by).clamp(0, 125);
        self.send_volume();
    }

    /// The channel's own loudness on top of the app's.
    fn send_volume(&self) {
        let own = self.playing.as_ref().map_or(100, |p| self.volume_of(&self.channel_of(p)));
        self.send(Command::Volume((self.settings.volume * own / 100).min(200)));
    }

    /// The key of the channel, also for its programmes of the past.
    fn channel_of(&self, p: &Playing) -> String {
        ipanatv_core::past::read_key(&p.key).map_or_else(|| p.key.clone(), |k| k.0)
    }

    /// Gives the picture the chosen shape, by the size that it has now.
    fn send_shape(&mut self) {
        let Some(p) = &mut self.playing else { return };
        let [_, _, w, h] = p.placed;
        if w <= 0 || h <= 0 {
            return;
        }
        let window = format!("{w}:{h}");
        let want = match self.shape {
            Shape::Own => (String::new(), String::new()),
            Shape::Fill => (String::new(), window),
            Shape::Stretch => (window, String::new()),
            Shape::Wide => ("16:9".into(), String::new()),
            Shape::Old => ("4:3".into(), String::new()),
        };
        if p.shaped != want {
            p.shaped = want.clone();
            self.send(Command::Shape(want.0, want.1));
        }
    }

    pub(crate) fn toggle_pause(&mut self, s: &Status) {
        if self.playing.as_ref().is_some_and(|p| p.live) && self.pause_live(s) {
            return;
        }
        let Some(p) = &mut self.playing else { return };
        if p.live {
            // Pausing a live channel closes it, so that playing again shows what is on now.
            if p.paused_live || s.state != State::Playing {
                self.open();
            } else {
                p.paused_live = true;
                self.send(Command::Stop);
            }
        } else if matches!(s.state, State::Ended | State::Failed) {
            if p.length > 0 && p.position >= p.length - 5_000 {
                p.position = 0;
            }
            (p.retries, p.message) = (0, None);
            self.open();
        } else {
            self.send(Command::Pause(s.state != State::Paused));
        }
    }

    fn add_subtitle(&mut self, file: std::path::PathBuf) {
        if let Some(p) = &mut self.playing {
            // The file was chosen on purpose, so the remembered language must not replace it.
            p.subtitle_set = true;
            self.send(Command::SubtitleFile(file));
        }
    }

    /// Changes to the next or previous channel: in the list on screen, or else in the playlist.
    pub(crate) fn step(&mut self, forward: bool) {
        let Some(p) = &self.playing else { return };
        let list = &self.playlist;
        let current = |n: usize| data::key(&self.account.id, list.item(n).url) == p.key;
        let next = |at: usize, len: usize, fits: &dyn Fn(usize) -> bool| if forward { (at + 1..len).find(|r| fits(*r)) } else { (0..at).rev().find(|r| fits(*r)) };
        let item = |r: usize| if self.in_history() { None } else { self.item_at(r) };
        // The chosen row first: after a search a channel can be in the list twice.
        if let Some(row) = self.selected.into_iter().chain(0..self.rows.len()).find(|r| item(*r).is_some_and(current)) {
            if let Some(r) = next(row, self.rows.len(), &|r| item(r).is_some_and(|n| list.item(n).is_live())) {
                (self.selected, self.scroll_to) = (Some(r), Some(r));
                self.play_item(self.item_at(r).unwrap(), Start::Resume);
            }
            return;
        }
        let Some(at) = (0..list.len()).find(|n| current(*n)) else { return };
        let group = list.item(at).group;
        if let Some(n) = next(at, list.len(), &|n| list.item(n).is_live() && list.item(n).group == group) {
            self.play_item(n, Start::Resume);
        }
    }

    fn follow(&mut self, s: &Status) {
        let begun = self.playing.as_ref().is_some_and(|p| p.good_since.is_some());
        self.follow_on(s);
        // Whether the provider really has what it says.
        let Some(p) = self.playing.as_mut().filter(|p| p.replay.is_some() && s.id == p.id) else { return };
        if !begun && p.good_since.is_some() {
            p.played = true;
            let key = p.key.clone();
            self.lib.replayed(&key, true);
        } else if !p.played && !p.refused && p.retries >= 2 {
            p.refused = true;
            let key = p.key.clone();
            self.lib.replayed(&key, false);
        }
    }

    fn follow_on(&mut self, s: &Status) {
        let growing = self.growing().is_some();
        let wait = if growing { self.download_wait() } else { None };
        let Some(p) = &mut self.playing else { return };
        if s.id != p.id {
            return;
        }
        if let Some(e) = &s.error {
            p.message = Some(e.clone());
            return;
        }
        let recorded = ipanatv_core::recorder::is_key(&p.key);
        match s.state {
            State::Playing | State::Paused => {
                if p.good_since.is_none() && (s.time > 0 || s.state == State::Paused) {
                    (p.good_since, p.message) = (Some(Instant::now()), None);
                    // The engine can't begin such a one where it should. At the beginning there can be
                    // some seconds without a picture.
                    if recorded && let (Some((place, its)), Some(player)) = (p.place(p.position, &self.lib.recorder), &self.player)
                        && (p.position > 5_000 || its > 1_500)
                    {
                        p.jump(its);
                        player.send(Command::Place(place));
                    }
                }
                if p.good_since.is_some_and(|t| t.elapsed() > Duration::from_secs(30)) {
                    p.retries = 0;
                }
                let ending = !p.live && p.position >= p.length - 10_000;
                if s.state == State::Paused || p.target.is_some() || p.good_since.is_none() || ending {
                    p.flow.interrupted(Instant::now());
                } else {
                    let time = Instant::now();
                    let settings = if p.brisk() { self.lib.settings.live_buffer } else { self.lib.settings.film_buffer };
                    let now = p.ahead.map_or(settings, |a| a.0);
                    p.flow.playing_vlc(time, s.time, s.empty, now);
                    // What is being recorded comes from there, and is not to be disturbed.
                    let own = p.live && !p.relayed && p.kept.is_none() && matches!(p.origin, Origin::Link(_));
                    if own && let media::Help::Larger(seconds) = p.flow.help(time, now) {
                        p.ahead = Some((seconds, time));
                        return self.open();
                    }
                }
                let mut choose = None;
                if !p.subtitle_set && s.subtitles.len() > 1 {
                    p.subtitle_set = true;
                    choose = match self.lib.settings.subtitle.as_deref() {
                        Some("") => Some(-1),
                        Some(name) => s.subtitles.iter().find(|(_, n)| language(n) == name).map(|(id, _)| *id),
                        None => None,
                    };
                }
                if let (Some(id), Some(player)) = (choose, &self.player) {
                    player.send(Command::Subtitle(id));
                }
                if !p.audio_set && s.audio.len() > 1 {
                    p.audio_set = true;
                    let same = |name: &String| s.audio.iter().find(|(id, n)| *id >= 0 && language(n) == name).map(|(id, _)| *id);
                    // Changing it takes a moment, so only if another one is playing.
                    if let (Some(id), Some(player)) = (self.lib.settings.audio.as_ref().and_then(same).filter(|id| *id != s.audio_now), &self.player) {
                        player.send(Command::Audio(id));
                    }
                }
                // The length of a programme is known from the guide.
                if recorded {
                    // The engine guesses, and the recording can still be growing.
                    p.length = self.lib.recorder.length(&p.key).max(p.length);
                } else if s.length > 0 && p.replay.is_none() {
                    p.length = s.length;
                }
                // Until a jump has taken effect the engine still reports the old position. It also tells
                // the new one before anything plays there, so it has to go on from it.
                if let Some((ms, at)) = p.target {
                    let off = s.time + p.base().unwrap_or(0) - ms;
                    let near = off.abs() < 5_000 || p.base().is_some() && s.time > 0;
                    let moves = near && *p.landed.get_or_insert(s.time) != s.time;
                    if recorded && !moves && s.state == State::Playing && at.elapsed() > Duration::from_secs(8) && p.retries < 3 {
                        // It stands still there. Opened anew it goes on.
                        p.retries += 1;
                        p.position = ms;
                        return self.open();
                    }
                    if moves || near && s.state == State::Paused || at.elapsed() > Duration::from_secs(20) {
                        p.target = None;
                    }
                }
                if p.target.is_none() && s.time > 0 && (!p.live || p.kept.is_some()) {
                    p.position = s.time + p.base().unwrap_or(0);
                }
            }
            // It has only come to what was there when it was opened.
            State::Ended if recorded && p.retry_at.is_none() && p.retries < 3 && self.lib.recorder.length(&p.key) > p.position + 5_000 => {
                p.retries += 1;
                p.length = self.lib.recorder.length(&p.key);
                p.retry_at = Some(Instant::now());
            }
            State::Ended if !p.live && p.length > 0 && p.position >= p.length / 100 * 95 => {
                p.position = p.length;
                p.message = Some("The end. Press Play to watch it again.".into());
            }
            State::Ended if growing && p.retry_at.is_none() => {
                // Caught up with the download.
                let pause = wait.unwrap_or(60.0).clamp(10.0, 3600.0);
                p.retry_at = Some(Instant::now() + Duration::from_secs_f64(pause));
                p.message = Some(format!("Waiting for the download. Continues in about {}.", media::minutes(pause)));
            }
            State::Ended | State::Failed if p.retry_at.is_none() && p.message.is_none() | (p.retries > 0 && p.retries < 6) => {
                // The connection was lost, or a download was caught up with: reopen where it stopped.
                p.retries += 1;
                p.flow.lost(Instant::now());
                if p.retries < if p.replay.is_some() && !p.played { 3 } else { 6 } {
                    // A recording that has ended leaves the connection to the channel itself.
                    let wait = if p.relayed || p.kept.is_some() { 300 } else { p.retries as u64 * 2000 };
                    p.retry_at = Some(Instant::now() + Duration::from_millis(wait));
                    p.message = Some("The stream stopped. Reconnecting…".into());
                } else if p.replay.is_some() && !p.played {
                    p.retries = 6;
                    p.message = Some("Your provider sends no catch-up for this programme.".into());
                } else {
                    p.message = Some("The stream does not play. Press Play to try again.".into());
                }
            }
            _ => {}
        }
        if p.retry_at.is_some_and(|t| Instant::now() >= t) {
            self.open();
        }
        self.remember(false);
    }

    /// Follows the engine. Call this once per frame, before anything is drawn.
    pub(crate) fn player_status(&mut self) -> Status {
        let s = self.player.as_ref().map(Player::status).unwrap_or_default();
        self.follow(&s);
        self.follow_pause(&s);
        self.after_the_end(&s);
        self.look_for_intro(&s);
        self.send_shape();
        self.ctx.request_repaint_after(Duration::from_millis(500));
        match &self.playing {
            Some(p) if p.id == s.id => s,
            _ => Status { state: State::Opening, ..Default::default() },
        }
    }

    /// The whole window is video. The controls go away while the mouse is still.
    pub(crate) fn player_full(&mut self, ui: &mut Ui, s: &Status) {
        if self.is_mini() {
            return self.player_mini(ui, s);
        }
        let ctx = ui.ctx().clone();
        let Some(p) = &mut self.playing else { return };
        if ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_down()) {
            p.mouse = Instant::now();
        }
        let shown = p.mouse.elapsed() <= Duration::from_secs(3) || p.tracks || p.list || p.message.is_some() || p.told().is_some();
        // The picture always fills the window, so that it does not move when the controls come.
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(egui::Color32::BLACK)).show(ui, |ui| {
            let size = ui.available_size();
            self.video(ui, size, s, true);
        });
        if shown {
            self.controls_on_top(&ctx, s);
        } else {
            ctx.set_cursor_icon(egui::CursorIcon::None);
            self.lift_subtitles(0);
            let button = if self.skip_is_new() { self.skip_button(&ctx) } else { None };
            self.on_top(&ctx, [None, None, button]);
            if self.holes.is_empty() {
                self.cut_video(vec![]);
            }
        }
        self.player_keys(&ctx, s, true);
        self.reminder_toast(&ctx);
        self.number_toast(&ctx);
        if self.fullscreen() {
            self.uncover_popups(&ctx);
        }
    }

    /// Everything over the picture in full screen: the controls, and the list if it is open.
    fn controls_on_top(&mut self, ctx: &egui::Context, s: &Status) {
        let over = self.over;
        let whole = ctx.content_rect();
        let frame = egui::Frame::NONE.fill(over.bg);
        let area = |name: &str, align| egui::Area::new(egui::Id::unique(name)).anchor(align, [0.0, 0.0]).fade_in(false);
        let controls = area("controls", egui::Align2::LEFT_BOTTOM).show(ctx, |ui| {
            *ui.visuals_mut() = over.visuals();
            frame.inner_margin(Margin::symmetric(18, 6)).show(ui, |ui| {
                ui.set_width(whole.width() - 36.0);
                self.controls(ui, s);
            });
        });
        let bottom = controls.response.rect.intersect(whole);
        let mut acts = vec![];
        let list = self.playing.as_ref().is_some_and(|p| p.list).then(|| {
            let size = vec2(LIST.min(whole.width() * 0.6), bottom.top() - whole.top());
            let list = area("list", egui::Align2::LEFT_TOP).show(ctx, |ui| {
                *ui.visuals_mut() = over.visuals();
                frame.show(ui, |ui| {
                    ui.set_min_size(size);
                    ui.set_max_size(size);
                    self.list_on_top(ui, &mut acts);
                });
            });
            list.response.rect.intersect(whole)
        });
        let chosen = acts.iter().any(|a| matches!(a, Act::Play { .. }));
        acts.into_iter().for_each(|a| self.act(a));
        if let Some(p) = self.playing.as_mut().filter(|_| chosen) {
            p.list = false;
        }
        // One of the buttons may just have ended full screen, or the picture.
        if !self.fullscreen() || self.playing.as_ref().is_none_or(|p| p.placed == [0; 4]) || bottom.height() < 1.0 {
            self.controls_gone();
            return;
        }
        let skip = self.skip_button(ctx);
        self.lift_subtitles((bottom.height() * ctx.pixels_per_point()).round() as i32);
        self.on_top(ctx, [Some(bottom), list, skip]);
    }

    /// Puts what the app has drawn at these places over the picture: the controls, the list and the
    /// button for the intro.
    pub(crate) fn on_top(&mut self, ctx: &egui::Context, rects: [Option<egui::Rect>; 3]) {
        let window = self.window;
        let overlays = [(&mut self.overlay, overlay::SOLID), (&mut self.list_overlay, overlay::SOLID_LIST), (&mut self.skip_overlay, overlay::SOLID)]
            .map(|(o, solid)| o.get_or_insert_with(|| overlay::Overlay::new(window, solid)).clone());
        self.copied = overlays.iter().all(|o| o.works());
        for (overlay, _) in overlays.iter().zip(rects).filter(|(_, rect)| !self.copied || rect.is_none()) {
            overlay.hide();
        }
        self.holes = if self.copied { vec![] } else { rects.into_iter().flatten().collect() };
        if !self.copied {
            return;
        }
        for (overlay, rect) in overlays.into_iter().zip(rects) {
            let Some(rect) = rect else { continue };
            if overlay.want() {
                ctx.request_repaint();
            }
            let scale = ctx.pixels_per_point();
            let at = [rect.left(), rect.top(), rect.width(), rect.height()].map(|v| (v * scale).round() as i32);
            let copy = eframe::egui_glow::CallbackFn::new(move |info, painter| {
                overlay.copy(painter.gl(), window, at, info.screen_size_px[1] as i32);
            });
            // After everything else, so that a tip within it is there too.
            let last = egui::LayerId::new(egui::Order::Debug, egui::Id::unique("copy"));
            ctx.layer_painter(last).add(egui::PaintCallback { rect, callback: std::sync::Arc::new(copy) });
        }
    }

    /// Skips the intro, at the right above the place of the controls, so that it stays where it is
    /// when they come.
    fn skip_button(&mut self, ctx: &egui::Context) -> Option<egui::Rect> {
        if !self.can_skip() {
            return None;
        }
        let (over, name) = (self.over, self.skip_name());
        let button = egui::Area::new(egui::Id::unique("skip")).anchor(egui::Align2::RIGHT_BOTTOM, [-28.0, -132.0]).fade_in(false).show(ctx, |ui| {
            *ui.visuals_mut() = over.visuals();
            egui::Frame::NONE.fill(over.bg).inner_margin(Margin::same(10)).show(ui, |ui| look::button(ui, &over, Some(Icon::Forward), &name, true).clicked()).inner
        });
        if button.inner {
            self.skip_intro();
            return None;
        }
        Some(button.response.rect)
    }

    /// The channels, or the episodes, at the left of the picture.
    fn list_on_top(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let over = self.over;
        let name = match &self.view {
            View::Show(n) => self.playlist.shows[*n].name.clone(),
            View::Group(name) | View::Own(name) => name.clone(),
            View::Favourites => "Favourites".into(),
            _ => "All channels".into(),
        };
        egui::Frame::NONE.inner_margin(Margin { left: 14, right: 10, top: 14, bottom: 6 }).show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), egui::Sense::hover());
            look::line(ui.painter(), rect.left_center() + vec2(8.0, 0.0), rect.width() - 80.0, &name, bold(17.0), over.text);
            look::line_end(ui.painter(), rect.right_center() - vec2(8.0, 0.0), &look::count(self.count()), plain(13.0), over.muted);
            ui.add_space(4.0);
            // What the chosen one is about has its place below the list.
            if self.selected.and_then(|r| self.item_at(r)).is_some_and(|n| self.playlist.item(n).is_live()) {
                let below = (ui.available_height() * 0.45).min(330.0);
                let size = vec2(ui.available_width(), (ui.available_height() - below).max(80.0));
                ui.allocate_ui(size, |ui| self.list(ui, &over, true, acts));
                return self.programmes_of_chosen(ui);
            }
            let text = self.text_of_chosen();
            let below = if text.is_empty() { 0.0 } else { 96.0 };
            let size = vec2(ui.available_width(), (ui.available_height() - below).max(80.0));
            ui.allocate_ui(size, |ui| self.list(ui, &over, true, acts));
            if !text.is_empty() {
                ui.add_space(8.0);
                let g = ui.painter().layout_job(look::cut(&text, plain(13.5), over.text, ui.available_width() - 16.0, 4));
                ui.painter().galley(ui.cursor().min + vec2(8.0, 0.0), g, over.text);
            }
        });
    }

    /// Below the channels: what the chosen one shows, and what comes after that.
    fn programmes_of_chosen(&mut self, ui: &mut Ui) {
        let (over, time) = (self.over, now());
        let Some(n) = self.selected.and_then(|r| self.item_at(r)) else { return };
        let tuned = self.lib.tune(&self.guide, n);
        // One that was searched for, or what is on.
        let start = self.programme.as_ref().filter(|p| p.0 == tuned.id).map(|p| p.1);
        let shown = start.and_then(|s| tuned.starting(s)).or_else(|| tuned.on_now(time));
        let room = ui.available_rect_before_wrap().shrink2(vec2(8.0, 0.0));
        let (p, mut y) = (ui.painter().clone(), room.top() + 16.0);
        p.hline(room.x_range(), room.top() + 3.0, egui::Stroke::new(1.0, over.line));
        let from = shown.map_or(time, |e| e.stop);
        if let Some(e) = shown {
            let on = e.start <= time && time < e.stop;
            let when = if on { format!("{} – {}  ·  {}", crate::when(e.start, "%H:%M"), crate::when(e.stop, "%H:%M"), browse::left((e.stop - time) * 1000)) } else { crate::library::day(e.start, time) };
            y += 4.0;
            look::line(&p, pos2(room.left(), y), room.width(), e.title, bold(15.0), over.text);
            y += 20.0;
            look::line(&p, pos2(room.left(), y), room.width(), &when, plain(12.5), over.muted);
            y += 12.0;
            if let Some(text) = self.texts.get(&self.guide, e.text) {
                let g = p.layout_job(look::cut(&text, plain(13.5), over.text, room.width(), 5));
                let high = g.size().y;
                p.galley(pos2(room.left(), y), g, over.text);
                y += high;
            }
            y += 18.0;
        } else {
            let text = if self.guide.is_empty() { "There is no TV guide for this playlist yet." } else { "The TV guide lists nothing for this channel." };
            look::line(&p, pos2(room.left(), y), room.width(), text, plain(13.5), over.muted);
            y += 24.0;
        }
        for e in tuned.upcoming(from).filter(|e| e.start >= from).take(12) {
            if y + 10.0 > room.bottom() {
                break;
            }
            let at = look::line(&p, pos2(room.left(), y), 130.0, &crate::library::day(e.start, time), plain(13.0), over.muted);
            let x = (at + 12.0).max(52.0);
            look::line(&p, pos2(room.left() + x, y), room.width() - x, e.title, plain(13.5), over.text);
            y += 22.0;
        }
    }

    fn text_of_chosen(&mut self) -> String {
        let Some(n) = self.selected.and_then(|r| self.item_at(r)) else { return String::new() };
        let id = crate::info::number(&self.key_of(Row::Item(n)));
        self.info_of(Row::Item(n)).map_or(String::new(), |i| id.and_then(|id| i.episodes.get(&id)).map(|e| e.plot.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| i.plot.clone()))
    }

    /// Whether there is a list to choose from in full screen: channels, or the episodes of a series.
    fn has_list(&self) -> bool {
        let Some(p) = &self.playing else { return false };
        p.live || matches!(self.view, View::Show(_)) && self.next_or_previous(&p.key)
    }

    fn next_or_previous(&self, key: &str) -> bool {
        (0..self.rows.len()).any(|r| self.item_at(r).is_some_and(|n| self.key_of(Row::Item(n)) == key))
    }

    fn toggle_list(&mut self) {
        let Some(p) = &mut self.playing else { return };
        if std::mem::take(&mut p.list) {
            return;
        }
        let (key, live) = (p.key.clone(), p.live);
        if !self.has_list() {
            return;
        }
        let place = |app: &Self| (0..app.rows.len()).find(|r| app.item_at(*r).is_some_and(|n| app.key_of(Row::Item(n)) == key));
        if live && (self.in_history() || place(self).is_none()) {
            // It was started from somewhere else, such as the watch history.
            self.act(Act::Section(data::Section::Live));
            self.search.clear();
            self.update_rows();
        }
        // The channel can be in the list twice after a search.
        let same = self.selected.filter(|r| self.item_at(*r).is_some_and(|n| self.key_of(Row::Item(n)) == key));
        self.selected = same.or_else(|| place(self));
        self.scroll_to = self.selected;
        if let Some(p) = &mut self.playing {
            p.list = true;
        }
    }

    /// Full screen without controls, or no full screen.
    pub(crate) fn controls_gone(&mut self) {
        for o in [&self.overlay, &self.list_overlay, &self.skip_overlay].into_iter().flatten() {
            o.hide();
        }
        self.holes.clear();
        self.lift_subtitles(0);
    }

    /// Makes menus and tips visible that lie over the video. Call it last in a frame.
    pub(crate) fn uncover_popups(&mut self, ctx: &egui::Context) {
        let Some(p) = &self.playing else { return };
        let (placed, scale) = (p.placed, ctx.pixels_per_point());
        let mut rects = self.holes.clone();
        ctx.memory(|m| {
            for id in m.layer_ids().filter(|l| matches!(l.order, egui::Order::Foreground | egui::Order::Tooltip) && m.areas().is_visible(l)) {
                rects.extend(m.area_rect(id.id));
            }
        });
        let holes = rects.into_iter().filter_map(|r| {
            let [x, y] = [placed[0], placed[1]];
            let edge = |v: f32, from: i32, most: i32| ((v * scale).round() as i32 - from).clamp(0, most);
            let hole = [edge(r.left(), x, placed[2]), edge(r.top(), y, placed[3]), edge(r.right(), x, placed[2]), edge(r.bottom(), y, placed[3])];
            (hole[2] > hole[0] && hole[3] > hole[1]).then_some(hole)
        });
        self.cut_video(holes.collect());
    }

    /// Moves the subtitles up by this many pixels.
    pub(crate) fn lift_subtitles(&mut self, by: i32) {
        if std::mem::replace(&mut self.lifted, by) != by {
            self.send(Command::Lift(by));
        }
    }

    /// Leaves these parts out of VLC's window, so that what the app draws there can be seen.
    fn cut_video(&mut self, holes: Vec<[i32; 4]>) {
        if self.cut == holes {
            return;
        }
        let Some(p) = &self.playing else { return };
        use windows_sys::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, RGN_DIFF, SetWindowRgn};
        unsafe {
            let region = if holes.is_empty() { std::ptr::null_mut() } else { CreateRectRgn(0, 0, p.placed[2], p.placed[3]) };
            for [left, top, right, bottom] in &holes {
                let hole = CreateRectRgn(*left, *top, *right, *bottom);
                CombineRgn(region, region, hole, RGN_DIFF);
                DeleteObject(hole as _);
            }
            // Windows owns the region from here on.
            SetWindowRgn(self.video as _, region, 1);
        }
        self.cut = holes;
        self.ctx.request_repaint();
    }

    /// The video with its controls below it, beside the lists.
    pub(crate) fn player_side(&mut self, ui: &mut Ui, s: &Status, covered: bool) {
        self.controls_gone();
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width();
        let size = egui::vec2(width, (width * 9.0 / 16.0).min(ui.available_height() * 0.6));
        self.video(ui, size, s, !covered);
        egui::Frame::NONE.fill(self.look.bg).inner_margin(Margin::symmetric(14, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            self.controls(ui, s);
        });
    }

    pub(crate) fn video(&mut self, ui: &mut Ui, size: egui::Vec2, s: &Status, visible: bool) {
        let area = ui.allocate_response(size, egui::Sense::click());
        ui.painter().rect_filled(area.rect, 0.0, egui::Color32::BLACK);
        // Without a picture VLC leaves its window blank, and it would also cover a dialog.
        let picture = matches!(s.state, State::Opening | State::Playing | State::Paused) && !self.playing.as_ref().is_some_and(|p| p.paused_live);
        if visible && picture {
            self.place(ui.ctx(), area.rect);
        } else if let Some(p) = &mut self.playing {
            p.placed = [0; 4];
            unsafe { ShowWindow(self.video as _, SW_HIDE) };
        }
        if area.double_clicked() {
            self.set_fullscreen(!self.fullscreen());
        }
    }

    /// In full screen all keys belong to the player. Beside the lists the arrows also move in the list.
    pub(crate) fn player_keys(&mut self, ctx: &egui::Context, s: &Status, full: bool) {
        let dropped = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).next());
        if let Some(file) = dropped.filter(|f| f.extension().is_some_and(|e| SUBTITLES.iter().any(|s| e.eq_ignore_ascii_case(s)))) {
            self.add_subtitle(file);
        }
        let press = |k| ctx.input(|i| i.key_pressed(k));
        if full && self.playing.as_ref().is_some_and(|p| p.list) {
            return self.list_keys_on_top(ctx);
        }
        if full && !self.is_mini() && press(Key::Enter) {
            self.toggle_list();
        }
        if press(Key::M) {
            return if self.is_mini() { self.set_fullscreen(false) } else { self.begin_mini() };
        }
        if press(Key::F) || press(Key::F11) {
            // From the mini player it goes to the whole screen.
            self.set_fullscreen(!full || self.is_mini());
        }
        if press(Key::Space) {
            self.toggle_pause(s);
        }
        if full || !(self.covers_on() || self.guide_on()) {
            let at = self.playing.as_ref().map_or(0, |p| p.position);
            if press(Key::ArrowLeft) {
                self.seek(at - 10_000);
            }
            if press(Key::ArrowRight) {
                self.seek(at + 30_000);
            }
        }
        self.number_keys(ctx);
        if press(Key::I) {
            self.skip_intro();
        }
        if self.playing.as_ref().is_some_and(|p| p.live) {
            if press(Key::PageUp) {
                self.step(false);
            }
            if press(Key::PageDown) {
                self.step(true);
            }
            if press(Key::L) {
                self.play_last_channel();
            }
            if press(Key::End) && self.playing.as_ref().is_some_and(|p| p.kept.is_some() || p.holding) {
                self.go_live();
            }
        }
        if self.playing.as_ref().is_some_and(|p| p.replay.is_some()) && press(Key::L) {
            self.go_live();
        }
        if full && press(Key::ArrowUp) {
            self.change_volume(5);
        }
        if full && press(Key::ArrowDown) {
            self.change_volume(-5);
        }
        if press(Key::Escape) {
            if full { self.set_fullscreen(false) } else { self.close_player() }
        }
    }

    fn list_keys_on_top(&mut self, ctx: &egui::Context) {
        let press = |k| ctx.input(|i| i.key_pressed(k));
        let last = self.rows.len().saturating_sub(1);
        let at = self.selected.unwrap_or(0);
        let to = [(Key::ArrowDown, at + 1), (Key::ArrowUp, at.saturating_sub(1)), (Key::PageDown, at + 8), (Key::PageUp, at.saturating_sub(8))];
        if let Some((_, to)) = to.into_iter().find(|(k, _)| press(*k)) {
            let to = self.row_by_keys(to.min(last));
            self.act(Act::Select(to));
            self.scroll_to = self.selected;
        }
        if press(Key::Enter) {
            self.toggle_list();
            self.act(Act::Play { row: at, start: Start::Resume });
        } else if press(Key::Escape) || press(Key::ArrowLeft) {
            self.toggle_list();
        } else if press(Key::F) || press(Key::F11) {
            self.set_fullscreen(false);
        }
    }

    pub(crate) fn set_fullscreen(&mut self, on: bool) {
        self.end_mini();
        if let Some(p) = &mut self.playing {
            p.list = false;
            (p.fullscreen, p.mouse) = (on, Instant::now());
        }
        self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(on));
    }

    /// Keeps VLC's window exactly over the video area.
    fn place(&mut self, ctx: &egui::Context, rect: egui::Rect) {
        let Some(p) = &mut self.playing else { return };
        let scale = ctx.pixels_per_point();
        let px = |v: f32| (v * scale).round() as i32;
        let want = [px(rect.left()), px(rect.top()), px(rect.width()), px(rect.height())];
        if want != p.placed {
            if want[2..] != p.placed[2..] && !self.cut.is_empty() {
                // The parts left out belong to the earlier size.
                self.cut = vec![[-1; 4]];
            }
            p.placed = want;
            unsafe {
                SetWindowPos(self.video as _, HWND_TOP, want[0], want[1], want[2], want[3], SWP_NOACTIVATE | SWP_SHOWWINDOW);
                // Black borders at once, not only when Windows gets round to it.
                use windows_sys::Win32::Graphics::Gdi::*;
                RedrawWindow(self.video as _, std::ptr::null(), std::ptr::null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ERASENOW);
            }
        }
    }

    fn controls(&mut self, ui: &mut Ui, s: &Status) {
        let sleep = self.sleep_notice();
        let has_list = self.has_list();
        let can_skip = self.can_skip().then(|| self.skip_name());
        let typed = self.typed_number();
        let item = self.playing_item();
        let Some(p) = &mut self.playing else { return };
        let look = if p.fullscreen { self.over } else { self.look };
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        let kept = p.kept_now();
        let behind = kept.as_ref().and_then(|n| p.behind(n));
        // What was on then.
        let time = now() - behind.unwrap_or(0) / 1000;
        let (live, at, length) = (p.live, p.target.map_or(p.position, |t| t.0), kept.as_ref().map_or(p.length, |n| n.length));
        let can_jump = !live || p.kept.is_some();
        let mut jump = None;
        let busy = match &p.message {
            Some(m) => m.clone(),
            None if typed.is_some() => typed.unwrap(),
            None if sleep.is_some() => sleep.unwrap(),
            None if let Some(n) = kept.as_ref().filter(|_| p.holding || s.state == State::Paused) => pause::paused_text(n),
            None if p.paused_live => "Paused. Play continues live.".into(),
            None if s.state == State::Paused => "Paused".into(),
            None if p.good_since.is_none() || p.target.is_some() || p.flow.waiting => "Buffering…".into(),
            None => String::new(),
        };
        let aired = p.aired();
        let on_now = item.filter(|_| live).and_then(|n| self.lib.tune(&self.guide, n).on_now(time));
        let mut begins = item.and_then(|n| on_now.as_ref().filter(|e| self.lib.can_replay(n, e.start, time)).map(|e| (e.title.to_string(), e.start, e.stop)));
        let stops = p.flow.stops(Instant::now());
        let slow = stops >= 2 && matches!(p.origin, Origin::Link(_));
        let short = s.arriving > 0.0 && s.arriving < s.needed * 0.95;
        let what = if live { "channel" } else { "film" };
        let notice = if short {
            format!("This {what} needs {}, but only {} arrives. That is why it keeps stopping.", media::speed(s.needed), media::speed(s.arriving))
        } else {
            format!("This {what} has stopped {stops} times to wait for more video.")
        };
        let (key, p_title) = (p.key.clone(), p.title.clone());
        let (running, tracks, fullscreen) = (s.state == State::Playing && !p.paused_live, p.tracks, p.fullscreen);
        // What is playing. The state comes first, so that a long title can't push it out of view.
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), egui::Sense::hover());
        let (painter, middle) = (ui.painter().clone(), rect.center().y);
        let mut x = rect.left();
        let mut end = rect.right();
        if fullscreen {
            end -= look::line_end(&painter, pos2(end, middle), &crate::when(now(), "%H:%M"), bold(15.0), look.text) + 18.0;
        }
        if let Some(a) = aired.as_ref().filter(|_| busy.is_empty()) {
            end -= look::line_end(&painter, pos2(end, middle), &a.note, bold(13.0), look.accent_line) + 12.0;
        }
        if let Some(e) = on_now.as_ref().filter(|_| busy.is_empty()) {
            end -= look::line_end(&painter, pos2(end, middle), &browse::left((e.stop - time) * 1000), plain(12.5), look.muted) + 12.0;
        }
        if busy.is_empty() {
            painter.circle_filled(pos2(x + 4.0, middle), 4.0, if live && behind.is_none() { look.alert } else { look.accent_line });
            x += 16.0;
        } else {
            x += look::line(&painter, pos2(x, middle), end - x, &busy, bold(14.0), look.alert) + 12.0;
        }
        // Nobody should take it for the live picture.
        if live || aired.is_some() {
            let late = behind.map(pause::behind_text);
            let (word, color) = if let Some(late) = &late { (late.as_str(), look.accent_line) } else if live { ("LIVE", look.alert) } else { ("CATCH-UP", look.accent_line) };
            x += look::line(&painter, pos2(x, middle), end - x, word, bold(12.5), color) + 12.0;
        }
        x += look::line(&painter, pos2(x, middle), (end - x) * if on_now.is_some() { 0.6 } else { 1.0 }, &p.title, bold(14.5), look.text) + 12.0;
        if let Some(e) = &on_now {
            look::line(&painter, pos2(x, middle), end - x, e.title, plain(14.5), look.text);
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 3.0), egui::Sense::hover());
            look::progress(ui.painter(), rect, e.part(time), look.accent_line, look.line);
            // Beside the picture it is told already.
            if let Some(text) = self.texts.get(&self.guide, e.text).filter(|_| fullscreen) {
                let g = ui.painter().layout_job(look::cut(&text, plain(13.5), look.text, ui.available_width(), 2));
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), egui::Sense::hover());
                ui.painter().galley(rect.min, g, look.text);
            }
        }
        if can_jump {
            // Of a channel only what is kept can be seen.
            let first = kept.as_ref().map_or(0, |n| n.oldest);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let clock = |ui: &mut Ui, ms: i64| ui.label(RichText::new(data::clock(ms)).size(13.0).color(look.muted));
                let left = |ui: &mut Ui, text: String| ui.label(RichText::new(text).size(13.0).color(look.muted));
                if live { left(ui, format!("−{}", data::clock((length - at).max(0)))) } else { clock(ui, at) };
                let mut value = at as f64 / 1000.0;
                ui.spacing_mut().slider_width = (ui.available_width() - 66.0).max(60.0);
                let slider = ui.add_enabled(length > 0, Slider::new(&mut value, first as f64 / 1000.0..=(length as f64 / 1000.0).max(first as f64 / 1000.0 + 1.0)).show_value(false).trailing_fill(true));
                if slider.dragged() || slider.changed() {
                    p.jump((value * 1000.0) as i64);
                }
                if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
                    jump = p.target.map(|t| t.0);
                }
                // Arrow keys belong to the player, not to the slider.
                slider.surrender_focus();
                if live { left(ui, "live".into()) } else { clock(ui, length) };
            });
        }
        let mut acts = vec![];
        let (mut stop, mut download, mut to_live, mut buffer, mut lighter) = (false, false, false, None, None);
        if slow {
            if p.lighter.is_none() {
                p.lighter = Some(data::lighter(&self.lib.playlist, &self.lib.account.id, &p.key));
            }
            ui.add(Label::new(RichText::new(notice).color(look.alert)).wrap());
            // What can be done about it, each as a button that does it.
            ui.horizontal_wrapped(|ui| {
                for (key, name, tip) in p.lighter.iter().flatten() {
                    if look::small_button(ui, &look, &format!("Play the lighter version: {name}")).on_hover_text(tip).clicked() {
                        lighter = Some(key.clone());
                    }
                }
                if !live {
                    download = look::small_button(ui, &look, "Download and play when ready").on_hover_text("Stops now, and goes on from here once enough is there").clicked();
                }
                if let Some(seconds) = self.lib.settings.larger_buffer(p.brisk(), p.ahead.map(|a| a.0)) {
                    let tip = if short { "Helps only if the slow moment passes. The picture starts again" } else { "The picture starts again, and stops less often" };
                    if look::small_button(ui, &look, &format!("Fetch {seconds} s ahead")).on_hover_text(tip).clicked() {
                        buffer = Some(seconds);
                    }
                }
            });
        }
        if !slow && let Some(seconds) = p.told() {
            ui.add(Label::new(RichText::new(format!("This channel kept stopping, so {seconds} s are fetched ahead now, until you change the channel.")).color(look.muted)).wrap());
        }
        ui.horizontal(|ui| {
            let size = if fullscreen { 38.0 } else { 34.0 };
            let button = |ui: &mut Ui, icon: Icon, name: &str, on: bool| look::icon_button(ui, &look, icon, name, on, size).clicked();
            if button(ui, if running { Icon::Pause } else { Icon::Play }, if running { "Pause (Space)" } else { "Play (Space)" }, false) {
                self.toggle_pause(s);
            }
            // Beside the lists there is no room for them and the way back to live.
            if live && (fullscreen || behind.is_none()) {
                if button(ui, Icon::Previous, "Previous channel (Page Up)", false) {
                    self.step(false);
                }
                if button(ui, Icon::Next, "Next channel (Page Down)", false) {
                    self.step(true);
                }
            }
            if can_jump {
                if button(ui, Icon::Back, "10 seconds back (←)", false) {
                    jump = Some(at - 10_000);
                }
                if button(ui, Icon::Forward, "30 seconds forward (→)", false) {
                    jump = Some(at + 30_000);
                }
                if behind.is_some() {
                    to_live = look::small_button(ui, &look, "Go to live").on_hover_text("What the channel shows now (End)").clicked();
                }
                if aired.is_some() {
                    to_live = look::small_button(ui, &look, "Go to live").on_hover_text("The channel as it is now (L). Your place in this programme is kept").clicked();
                }
            }
            if self.next_episode().is_some() && button(ui, Icon::NextEpisode, "Next episode", false) {
                self.play_next_episode();
            }
            if let Some(n) = item.filter(|_| live) {
                if let Some((title, start, stop)) = begins.take()
                    && button(ui, Icon::Again, "Watch this programme from its beginning", false)
                {
                    acts.push(Act::Replay(n, title, start, stop));
                }
                let on = self.lib.recorder.records(&key);
                let r = look::icon_button(ui, &look, if on { Icon::RecordOn } else { Icon::Record }, if on { "It is being recorded" } else { "Record" }, on, size);
                egui::Popup::menu(&r).show(|ui| self.record_popup(ui, n, &mut acts));
            }
            stop = button(ui, Icon::Stop, if fullscreen { "Stop and return to the lists" } else { "Stop (Esc)" }, false);
            if fullscreen && has_list && button(ui, Icon::List, "The list (Enter)", self.playing.as_ref().is_some_and(|p| p.list)) {
                self.toggle_list();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, if fullscreen { Icon::FullEnd } else { Icon::Full }, if fullscreen { "Exit full screen (F)" } else { "Full screen (F, or double-click the video)" }, false) {
                    self.set_fullscreen(!fullscreen);
                }
                if button(ui, Icon::Mini, "Mini player that stays above other windows (M)", false) {
                    self.begin_mini();
                }
                if s.state != State::Opening && button(ui, Icon::Subtitles, "Subtitles, audio and sleep timer", tracks)
                    && let Some(p) = &mut self.playing
                {
                    p.tracks = !p.tracks;
                }
                // An episode stands for its series.
                let (key, name, of) = match self.playing_item().and_then(|n| self.playlist.show_of(n)) {
                    Some(n) => (self.key_of(Row::Show(n)), self.playlist.shows[n].name.clone(), "the series "),
                    None => (key.clone(), p_title.clone(), ""),
                };
                let recorded = ipanatv_core::recorder::is_key(&key);
                let star = self.picks.0.get(&self.account.id).is_some_and(|f| f.has(&key));
                let tip = if star { format!("Remove {of}from favourites") } else { format!("Add {of}to favourites") };
                if self.plays_from(&self.account.id) && !recorded && button(ui, if star { Icon::StarFull } else { Icon::Star }, &tip, star) {
                    self.toggle_favourite(&key, &name);
                }
                // The sound gets the room that is left.
                let room = ui.available_width();
                if room > size + 50.0 {
                    ui.spacing_mut().slider_width = (room - size - 16.0).min(110.0);
                    let volume = ui.add(Slider::new(&mut self.settings.volume, 0..=125).show_value(false).trailing_fill(true)).on_hover_text("Volume");
                    if volume.changed() {
                        self.change_volume(0);
                    }
                    volume.surrender_focus();
                }
                let quiet = self.settings.volume == 0;
                if room > size && button(ui, if quiet { Icon::Mute } else { Icon::Volume }, if quiet { "Sound on" } else { "Sound off" }, false) {
                    self.toggle_sound();
                }
            });
        });
        if !acts.is_empty() {
            acts.into_iter().for_each(|a| self.act(a));
            return;
        }
        if to_live {
            return self.go_live();
        }
        if let Some(n) = lighter.and_then(|key| self.find(&key)) {
            self.act(Act::Version(n));
            return;
        }
        if let Some(seconds) = buffer {
            let brisk = self.playing.as_ref().is_some_and(|p| p.brisk());
            *(if brisk { &mut self.settings.live_buffer } else { &mut self.settings.film_buffer }) = seconds;
            self.settings.save();
            if let Some(p) = &mut self.playing {
                (p.flow, p.ahead) = (media::Flow::new(Instant::now()), None);
            }
            self.open();
            return;
        }
        if stop || download {
            self.close_player();
            match self.find(&key) {
                Some(n) if download => self.download_and_play(n),
                None if download => self.status = "That title is no longer in your playlist.".into(),
                _ => {}
            }
            return;
        }
        if tracks {
            self.track_rows(ui, &look, s);
            self.picture_rows(ui, &look, s, live);
            self.extra_rows(ui, &look, live);
            ui.add_space(4.0);
        }
        if let Some(ms) = jump {
            self.seek(ms);
        }
        // Below the others, so that they stay where they are when it comes.
        if let Some(name) = can_skip.filter(|_| !fullscreen)
            && look::button(ui, &look, Some(Icon::Forward), &name, true).clicked()
        {
            self.skip_intro();
        }
    }

    /// Shown in rows below the video, where they stay while one tries them out.
    fn track_rows(&mut self, ui: &mut Ui, look: &look::Look, s: &Status) {
        for (name, list, current, make) in [("Subtitles", &s.subtitles, s.subtitle_now, Command::Subtitle as fn(i32) -> Command), ("Audio", &s.audio, s.audio_now, Command::Audio)] {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                look::label(ui, name, Some(80.0), 30.0);
                if list.is_empty() {
                    look::label(ui, "None", None, 30.0);
                }
                for (id, label) in list {
                    let shown = if *id < 0 { "Off" } else { label };
                    if look::chip(ui, look, shown, *id == current).clicked() {
                        self.send(make(*id));
                        if name == "Subtitles" {
                            self.settings.subtitle = Some(if *id < 0 { String::new() } else { language(label).to_string() });
                            self.settings.save();
                        } else if *id >= 0 && label.contains('[') {
                            // "Track 2" without a language means something else in every file.
                            self.settings.audio = Some(language(label).to_string());
                            self.settings.save();
                        }
                    }
                }
                if name != "Subtitles" {
                    return;
                }
                if look::small_button(ui, look, "Open subtitle file…").on_hover_text("You can also drop the file on the window").clicked()
                    && let Some(file) = pick_subtitle(self.window)
                {
                    self.add_subtitle(file);
                }
                look::label(ui, "Timing", None, 30.0);
                for (by, text) in [(-500, "−0.5 s"), (500, "+0.5 s")] {
                    if look::small_button(ui, look, text).clicked()
                        && let Some(p) = &mut self.playing
                    {
                        p.subtitle_delay += by;
                        let delays = Command::Delays(p.subtitle_delay, p.sound_delay);
                        self.send(delays);
                    }
                }
                let delay = self.playing.as_ref().map_or(0, |p| p.subtitle_delay);
                look::label(ui, &format!("{:+.1} s", delay as f64 / 1000.0), None, 30.0);
            });
        }
    }

    /// The speed, the shape of the picture, when the sound comes, and what the stream is made of.
    fn picture_rows(&mut self, ui: &mut Ui, look: &look::Look, s: &Status, live: bool) {
        let row = |ui: &mut Ui, name: &str, add: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                look::label(ui, name, Some(80.0), 30.0);
                add(ui);
            });
        };
        row(ui, "Sound", &mut |ui| {
            for (by, text) in [(-100, "−0.1 s"), (100, "+0.1 s")] {
                if look::small_button(ui, look, text).on_hover_text("When the voices do not fit the lips. It counts for this title").clicked()
                    && let Some(p) = &mut self.playing
                {
                    p.sound_delay = (p.sound_delay + by).clamp(-5_000, 5_000);
                    let delays = Command::Delays(p.subtitle_delay, p.sound_delay);
                    self.send(delays);
                }
            }
            let ms = self.playing.as_ref().map_or(0, |p| p.sound_delay);
            look::label(ui, &if ms == 0 { "on time".into() } else { format!("{:.1} s {}", ms.abs() as f64 / 1000.0, if ms > 0 { "later" } else { "earlier" }) }, None, 30.0);
        });
        if !live {
            row(ui, "Speed", &mut |ui| {
                for rate in RATES {
                    if look::chip(ui, look, &format!("{rate}×"), self.rate == rate).clicked() {
                        self.rate = rate;
                        self.send(Command::Rate(rate));
                    }
                }
            });
        }
        row(ui, "Picture", &mut |ui| {
            for (shape, name, tip) in SHAPES {
                let chip = look::chip(ui, look, name, self.shape == shape);
                let chip = if tip.is_empty() { chip } else { chip.on_hover_text(tip) };
                if chip.clicked() {
                    self.shape = shape;
                }
            }
        });
        let channel = self.playing.as_ref().map(|p| self.channel_of(p)).filter(|k| k.contains("/live/") && self.plays_from(&self.account.id));
        if let Some(key) = channel {
            row(ui, "Loudness", &mut |ui| {
                let now = self.volume_of(&key);
                for (by, text) in [(-10, "−10 %"), (10, "+10 %")] {
                    if look::small_button(ui, look, text).on_hover_text("Of this channel only, for one that is louder or quieter than the others. It is remembered").clicked() {
                        self.set_volume_of(&key, now + by);
                        self.send_volume();
                    }
                }
                look::label(ui, &format!("{now} %"), None, 30.0);
            });
        }
        let details = s.details.text(if s.needed > 0.0 { s.needed } else { s.arriving });
        if !details.is_empty() {
            row(ui, "Stream", &mut |ui| {
                ui.add(Label::new(RichText::new(&details).color(look.muted)).wrap());
            });
        }
    }

    /// Digits that are typed one after the other are the place of a channel in the list.
    pub(crate) fn number_keys(&mut self, ctx: &egui::Context) {
        const DIGITS: [Key; 10] = [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        if let Some(n) = DIGITS.iter().position(|k| ctx.input(|i| i.key_pressed(*k) && i.modifiers.is_none())) {
            let (text, _) = self.digits.get_or_insert_with(|| (String::new(), Instant::now()));
            if text.len() < 5 && (n > 0 || !text.is_empty()) {
                text.push((b'0' + n as u8) as char);
            }
            self.digits = self.digits.take().filter(|d| !d.0.is_empty()).map(|d| (d.0, Instant::now()));
        }
        let Some((text, at)) = &self.digits else { return };
        if at.elapsed() < Duration::from_millis(1500) && !ctx.input(|i| i.key_pressed(Key::Enter)) {
            return ctx.request_repaint_after(Duration::from_millis(200));
        }
        let row = text.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
        self.digits = None;
        let Some(row) = row.filter(|r| self.is_channel(*r)) else { return };
        (self.selected, self.scroll_to) = (Some(row), Some(row));
        // Beside a film the number only finds the channel.
        if self.playing.as_ref().is_some_and(|p| p.live || p.replay.is_some()) {
            self.act(Act::Play { row, start: Start::Resume });
        }
    }

    fn is_channel(&self, row: usize) -> bool {
        self.item_at(row).is_some_and(|n| self.playlist.item(n).is_live())
    }

    /// From a programme of the past to what its channel shows now.
    fn go_live(&mut self) {
        if self.playing.as_ref().is_some_and(|p| p.live) {
            return self.end_pause();
        }
        let channel = self.playing.as_ref().and_then(|p| p.aired()).and_then(|a| self.find(&a.channel));
        match channel {
            Some(n) => self.play_item(n, Start::Resume),
            None => self.status = "That channel is no longer in your playlist.".into(),
        }
    }

    /// "12  Name", while a number is typed.
    pub(crate) fn typed_number(&self) -> Option<String> {
        let text = &self.digits.as_ref()?.0;
        let row = text.parse::<usize>().ok()?.checked_sub(1)?;
        let name = if self.is_channel(row) { self.item_at(row).map(|n| self.name_of(n)) } else { None };
        Some(format!("{text}  {}", name.unwrap_or("–".into())))
    }
}
