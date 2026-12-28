//! The player beside the lists or in full screen: video, controls, and remembering the position.
use crate::store::Watched;
use crate::vlc::{Command, Player, Source, State, Status};
use crate::icons::Icon;
use crate::look::{self, bold, plain};
use crate::{Act, App, Row, View, browse, data, media, net, now, overlay};
use eframe::egui::{self, Align, Key, Label, Layout, Margin, RichText, Slider, Ui, ViewportCommand, pos2, vec2};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Where to reopen a stream after the connection was lost.
#[derive(Clone)]
enum Origin {
    Link(String),
    File(std::path::PathBuf),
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

const SKIP: &str = "Skip intro (I)";

/// The width of the list over the picture.
const LIST: f32 = 440.0;

const SUBTITLES: [&str; 6] = ["srt", "ass", "ssa", "vtt", "sub", "ttml"];

/// VLC names tracks like "Track 2 - [Finnish]". The number differs between streams, the language does not.
fn language(track: &str) -> &str {
    track.rsplit_once('[').and_then(|(_, l)| l.split(']').next()).unwrap_or(track)
}

/// The best copies that are lighter than the one with this key, at most two.
fn lighter_copies(list: &data::Playlist, account: &str, key: &str) -> Vec<(String, String, String)> {
    let Some(n) = list.items().position(|i| data::key(account, i.url) == key) else { return vec![] };
    let weight = |n: usize| data::weight(list.item(n).title);
    let mut copies: Vec<usize> = data::versions(list, n).into_iter().filter(|c| weight(*c) < weight(n)).collect();
    copies.sort_by_key(|c| std::cmp::Reverse(weight(*c)));
    copies.dedup_by_key(|c| weight(*c));
    let describe = |c: usize| {
        let i = list.item(c);
        let quality = data::quality(i.title);
        let name = if quality.is_empty() { "Standard".into() } else { quality };
        (data::key(account, i.url), name, format!("{}\n{}", i.title, list.groups[i.group].name))
    };
    copies.into_iter().take(2).map(describe).collect()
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
    guide_id: String,
    origin: Origin,
    pub(crate) position: i64,
    pub(crate) length: i64,
    /// Shown position while the slider is dragged, or until a jump has taken effect.
    pub(crate) target: Option<(i64, Instant)>,
    saved: Instant,
    retries: u32,
    retry_at: Option<Instant>,
    good_since: Option<Instant>,
    pub(crate) message: Option<String>,
    flow: media::Flow,
    /// Copies that need less: key, quality, and full name. Looked up when the stream proves too slow.
    lighter: Option<Vec<(String, String, String)>>,
    paused_live: bool,
    tracks: bool,
    /// The list is open over the picture in full screen.
    list: bool,
    /// The remembered subtitle choice has been applied to this stream.
    subtitle_set: bool,
    subtitle_delay: i64,
    /// The same for the remembered audio language.
    audio_set: bool,
    fullscreen: bool,
    mouse: Instant,
    placed: [i32; 4],
}

impl App {
    pub(crate) fn play(&mut self, key: String, title: String, live: bool, guide_id: String, source: Source, start: Start) {
        // A third quick click on a title that has just been opened.
        if start == Start::Resume && self.playing.as_ref().is_some_and(|p| p.key == key && p.saved.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.remember(true);
        self.listened();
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
            id: 0, key, title, live, guide_id, origin, length, fullscreen,
            position: resume.unwrap_or(0),
            target: None, saved: time, retries: 0, retry_at: None, good_since: None, message: None,
            flow: media::Flow::new(time), lighter: None,
            paused_live: false, tracks: false, list: false, subtitle_set: false, audio_set: false, subtitle_delay: 0, mouse: time, placed: [0; 4],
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
        self.send(Command::Volume(self.settings.volume));
        let key = self.playing.as_ref().filter(|p| !p.live).map(|p| p.key.clone());
        if let Some(key) = key {
            self.listen_to(&key);
        }
        self.open();
    }

    fn send(&self, command: Command) {
        if let Some(p) = &self.player {
            p.send(command);
        }
    }

    /// Opens the current stream at the remembered position. Live channels always open at the live moment.
    fn open(&mut self) {
        self.next_id += 1;
        let Some(p) = &mut self.playing else { return };
        (p.id, p.retry_at, p.good_since, p.paused_live) = (self.next_id, None, None, false);
        (p.subtitle_set, p.audio_set, p.subtitle_delay) = (false, false, 0);
        let source = match p.origin.clone() {
            Origin::Link(l) => Source::Link(l),
            Origin::File(f) => Source::File(f),
        };
        let start = if p.live { 0 } else { p.position };
        p.flow.interrupted(Instant::now());
        let id = p.id;
        let buffer = if p.live { self.lib.settings.live_buffer } else { self.lib.settings.film_buffer };
        let listen = !p.live && self.lib.settings.skip_intro;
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
            self.keep_selection(|app| app.history.record(entry));
        } else {
            self.history.record(entry);
        }
        self.save_history();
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

    pub(crate) fn fullscreen(&self) -> bool {
        self.playing.as_ref().is_some_and(|p| p.fullscreen)
    }

    pub(crate) fn close_player(&mut self) {
        self.remember(true);
        self.listened();
        self.controls_gone();
        self.cut_video(vec![]);
        self.send(Command::Stop);
        if self.playing.take().is_some_and(|p| p.fullscreen) {
            self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        }
        unsafe { ShowWindow(self.video as _, SW_HIDE) };
        self.settings.save();
        // A finished film leaves "Continue watching".
        self.keep_selection(|_| ());
    }

    pub(crate) fn seek(&mut self, ms: i64) {
        // Not past what has been downloaded.
        let there = self.growing().filter(|g| g.total > 0).map_or(1.0, |g| g.bytes as f64 / g.total as f64);
        let Some(p) = &mut self.playing else { return };
        if p.live || p.good_since.is_none() {
            return;
        }
        let ms = ms.clamp(0, (p.length - 2_000).max(0));
        let ms = if there < 1.0 { ms.min((p.length as f64 * there) as i64 - 30_000).max(0) } else { ms };
        (p.position, p.target) = (ms, Some((ms, Instant::now())));
        p.flow.interrupted(Instant::now());
        self.send(Command::Seek(ms));
    }

    fn change_volume(&mut self, by: i32) {
        self.settings.volume = (self.settings.volume + by).clamp(0, 125);
        self.send(Command::Volume(self.settings.volume));
    }

    fn toggle_pause(&mut self, s: &Status) {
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
    fn step(&mut self, forward: bool) {
        let Some(p) = &self.playing else { return };
        let list = &self.playlist;
        let current = |n: usize| data::key(&self.account.id, list.item(n).url) == p.key;
        let next = |at: usize, len: usize, fits: &dyn Fn(usize) -> bool| if forward { (at + 1..len).find(|r| fits(*r)) } else { (0..at).rev().find(|r| fits(*r)) };
        let item = |r: usize| if self.in_history() { None } else { self.item_at(r) };
        if let Some(row) = (0..self.rows.len()).find(|r| item(*r).is_some_and(current)) {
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
        match s.state {
            State::Playing | State::Paused => {
                if p.good_since.is_none() && (s.time > 0 || s.state == State::Paused) {
                    (p.good_since, p.message) = (Some(Instant::now()), None);
                }
                if p.good_since.is_some_and(|t| t.elapsed() > Duration::from_secs(30)) {
                    p.retries = 0;
                }
                let ending = !p.live && p.position >= p.length - 10_000;
                if s.state == State::Paused || p.target.is_some() || p.good_since.is_none() || ending {
                    p.flow.interrupted(Instant::now());
                } else {
                    p.flow.playing(Instant::now(), s.time);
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
                if s.length > 0 {
                    p.length = s.length;
                }
                // Until a jump has taken effect the engine still reports the old position.
                if p.target.is_some_and(|(ms, at)| (s.time - ms).abs() < 5_000 || at.elapsed() > Duration::from_secs(20)) {
                    p.target = None;
                }
                if p.target.is_none() && s.time > 0 && !p.live {
                    p.position = s.time;
                }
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
                if p.retries < 6 {
                    let wait = p.retries as u64 * 2;
                    p.retry_at = Some(Instant::now() + Duration::from_secs(wait));
                    p.message = Some("The stream stopped. Reconnecting…".into());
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
        self.after_the_end(&s);
        self.look_for_intro(&s);
        self.ctx.request_repaint_after(Duration::from_millis(500));
        match &self.playing {
            Some(p) if p.id == s.id => s,
            _ => Status { state: State::Opening, ..Default::default() },
        }
    }

    /// The whole window is video. The controls go away while the mouse is still.
    pub(crate) fn player_full(&mut self, ui: &mut Ui, s: &Status) {
        let ctx = ui.ctx().clone();
        let Some(p) = &mut self.playing else { return };
        if ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_down()) {
            p.mouse = Instant::now();
        }
        let shown = p.mouse.elapsed() <= Duration::from_secs(3) || p.tracks || p.list || p.message.is_some();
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
    fn on_top(&mut self, ctx: &egui::Context, rects: [Option<egui::Rect>; 3]) {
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
        let over = self.over;
        let button = egui::Area::new(egui::Id::unique("skip")).anchor(egui::Align2::RIGHT_BOTTOM, [-28.0, -132.0]).fade_in(false).show(ctx, |ui| {
            *ui.visuals_mut() = over.visuals();
            egui::Frame::NONE.fill(over.bg).inner_margin(Margin::same(10)).show(ui, |ui| look::button(ui, &over, Some(Icon::Forward), SKIP, true).clicked()).inner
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
            View::Group(name) => name.clone(),
            View::Favourites => "Favourites".into(),
            _ => "All channels".into(),
        };
        egui::Frame::NONE.inner_margin(Margin { left: 14, right: 10, top: 14, bottom: 6 }).show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), egui::Sense::hover());
            look::line(ui.painter(), rect.left_center() + vec2(8.0, 0.0), rect.width() - 80.0, &name, bold(17.0), over.text);
            look::line_end(ui.painter(), rect.right_center() - vec2(8.0, 0.0), &look::count(self.count()), plain(13.0), over.muted);
            ui.add_space(4.0);
            // What the chosen one is about has its place below the list.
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

    fn text_of_chosen(&mut self) -> String {
        let Some(n) = self.selected.and_then(|r| self.item_at(r)) else { return String::new() };
        let i = self.playlist.item(n);
        if i.is_live() {
            let text = self.guide.on_now(i.guide_id, now()).and_then(|p| p.text);
            return self.texts.get(&self.guide, text).map_or(String::new(), |t| t.to_string());
        }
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
        self.selected = place(self);
        self.scroll_to = self.selected;
        if let Some(p) = &mut self.playing {
            p.list = true;
        }
    }

    /// Full screen without controls, or no full screen.
    fn controls_gone(&mut self) {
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
    fn lift_subtitles(&mut self, by: i32) {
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

    fn video(&mut self, ui: &mut Ui, size: egui::Vec2, s: &Status, visible: bool) {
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
        if full && press(Key::Enter) {
            self.toggle_list();
        }
        if press(Key::F) || press(Key::F11) {
            self.set_fullscreen(!full);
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

    fn set_fullscreen(&mut self, on: bool) {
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
        let can_skip = self.can_skip();
        let Some(p) = &mut self.playing else { return };
        let look = if p.fullscreen { self.over } else { self.look };
        let time = now();
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        let (live, at, length) = (p.live, p.target.map_or(p.position, |t| t.0), p.length);
        let mut jump = None;
        let busy = match &p.message {
            Some(m) => m.clone(),
            None if sleep.is_some() => sleep.unwrap(),
            None if p.paused_live => "Paused. Play continues live.".into(),
            None if s.state == State::Paused => "Paused".into(),
            None if p.good_since.is_none() || p.target.is_some() || p.flow.waiting => "Buffering…".into(),
            None => String::new(),
        };
        let on_now = self.guide.on_now(&p.guide_id, time).filter(|_| live);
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
            end -= look::line_end(&painter, pos2(end, middle), &crate::when(time, "%H:%M"), bold(15.0), look.text) + 18.0;
        }
        if let Some(e) = on_now.as_ref().filter(|_| busy.is_empty()) {
            end -= look::line_end(&painter, pos2(end, middle), &browse::left((e.stop - time) * 1000), plain(12.5), look.muted) + 12.0;
        }
        if busy.is_empty() {
            painter.circle_filled(pos2(x + 4.0, middle), 4.0, if live { look.alert } else { look.accent_line });
            x += 16.0;
        } else {
            x += look::line(&painter, pos2(x, middle), end - x, &busy, bold(14.0), look.alert) + 12.0;
        }
        x += look::line(&painter, pos2(x, middle), (end - x) * if on_now.is_some() { 0.6 } else { 1.0 }, &p.title, bold(14.5), look.text) + 12.0;
        if let Some(e) = &on_now {
            look::line(&painter, pos2(x, middle), end - x, e.title, plain(14.5), look.text);
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 3.0), egui::Sense::hover());
            look::progress(ui.painter(), rect, e.part(time), look.accent_line, look.line);
        }
        if !live {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let clock = |ui: &mut Ui, ms: i64| ui.label(RichText::new(data::clock(ms)).size(13.0).color(look.muted));
                clock(ui, at);
                let mut value = at as f64 / 1000.0;
                ui.spacing_mut().slider_width = (ui.available_width() - 66.0).max(60.0);
                let slider = ui.add_enabled(length > 0, Slider::new(&mut value, 0.0..=(length as f64 / 1000.0).max(1.0)).show_value(false).trailing_fill(true));
                if slider.dragged() || slider.changed() {
                    p.target = Some(((value * 1000.0) as i64, Instant::now()));
                }
                if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
                    jump = p.target.map(|t| t.0);
                }
                // Arrow keys belong to the player, not to the slider.
                slider.surrender_focus();
                clock(ui, length);
            });
        }
        let (mut stop, mut download, mut buffer, mut lighter) = (false, false, None, None);
        if slow {
            if p.lighter.is_none() {
                p.lighter = Some(lighter_copies(&self.lib.playlist, &self.lib.account.id, &p.key));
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
                if let Some(seconds) = self.lib.settings.larger_buffer(live) {
                    let tip = if short { "Helps only if the slow moment passes. The picture starts again" } else { "The picture starts again, and stops less often" };
                    if look::small_button(ui, &look, &format!("Fetch {seconds} s ahead")).on_hover_text(tip).clicked() {
                        buffer = Some(seconds);
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            let size = if fullscreen { 38.0 } else { 34.0 };
            let button = |ui: &mut Ui, icon: Icon, name: &str, on: bool| look::icon_button(ui, &look, icon, name, on, size).clicked();
            if button(ui, if running { Icon::Pause } else { Icon::Play }, if running { "Pause (Space)" } else { "Play (Space)" }, false) {
                self.toggle_pause(s);
            }
            if live {
                if button(ui, Icon::Previous, "Previous channel (Page Up)", false) {
                    self.step(false);
                }
                if button(ui, Icon::Next, "Next channel (Page Down)", false) {
                    self.step(true);
                }
            } else {
                if button(ui, Icon::Back, "10 seconds back (←)", false) {
                    jump = Some(at - 10_000);
                }
                if button(ui, Icon::Forward, "30 seconds forward (→)", false) {
                    jump = Some(at + 30_000);
                }
            }
            if self.next_episode().is_some() && button(ui, Icon::NextEpisode, "Next episode", false) {
                self.play_next_episode();
            }
            stop = button(ui, Icon::Stop, if fullscreen { "Stop and return to the lists" } else { "Stop (Esc)" }, false);
            if fullscreen && has_list && button(ui, Icon::List, "The list (Enter)", self.playing.as_ref().is_some_and(|p| p.list)) {
                self.toggle_list();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, if fullscreen { Icon::FullEnd } else { Icon::Full }, if fullscreen { "Exit full screen (F)" } else { "Full screen (F, or double-click the video)" }, false) {
                    self.set_fullscreen(!fullscreen);
                }
                if s.state != State::Opening && button(ui, Icon::Subtitles, "Subtitles, audio and sleep timer", tracks)
                    && let Some(p) = &mut self.playing
                {
                    p.tracks = !p.tracks;
                }
                let star = self.picks.0.get(&self.account.id).is_some_and(|f| f.has(&key));
                if self.plays_from(&self.account.id) && button(ui, if star { Icon::StarFull } else { Icon::Star }, if star { "Remove from favourites" } else { "Add to favourites" }, star) {
                    self.toggle_favourite(&key, &p_title);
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
                    let to = if quiet { self.loud.max(20) } else { 0 };
                    self.loud = self.settings.volume;
                    self.settings.volume = to;
                    self.change_volume(0);
                }
            });
        });
        if let Some(n) = lighter.and_then(|key| self.find(&key)) {
            self.act(Act::Version(n));
            return;
        }
        if let Some(seconds) = buffer {
            *(if live { &mut self.settings.live_buffer } else { &mut self.settings.film_buffer }) = seconds;
            self.settings.save();
            if let Some(p) = &mut self.playing {
                p.flow = media::Flow::new(Instant::now());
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
            self.extra_rows(ui, &look, live);
            ui.add_space(4.0);
        }
        if let Some(ms) = jump {
            self.seek(ms);
        }
        // Below the others, so that they stay where they are when it comes.
        if !fullscreen && can_skip && look::button(ui, &look, Some(Icon::Forward), SKIP, true).clicked() {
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
                        let ms = p.subtitle_delay;
                        self.send(Command::SubtitleDelay(ms));
                    }
                }
                let delay = self.playing.as_ref().map_or(0, |p| p.subtitle_delay);
                look::label(ui, &format!("{:+.1} s", delay as f64 / 1000.0), None, 30.0);
            });
        }
    }
}
