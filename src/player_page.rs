//! The player beside the lists or in full screen: video, controls, and remembering the position.
use crate::store::Watched;
use crate::vlc::{Command, Player, Source, State, Status};
use crate::{App, data, media, net, now};
use eframe::egui::{self, Button, Key, Label, Panel, RichText, Slider, Ui, ViewportCommand};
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
    id: u64,
    key: String,
    title: String,
    live: bool,
    guide_id: String,
    origin: Origin,
    position: i64,
    length: i64,
    /// Shown position while the slider is dragged, or until a jump has taken effect.
    target: Option<(i64, Instant)>,
    saved: Instant,
    retries: u32,
    retry_at: Option<Instant>,
    good_since: Option<Instant>,
    message: Option<String>,
    /// The last new position and when it came, to notice when the stream stops to buffer.
    moved: (i64, Instant),
    stalled: bool,
    stalls: u32,
    paused_live: bool,
    tracks: bool,
    /// The remembered subtitle choice has been applied to this stream.
    subtitle_set: bool,
    subtitle_delay: i64,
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
            moved: (0, time), stalled: false, stalls: 0,
            paused_live: false, tracks: false, subtitle_set: false, subtitle_delay: 0, mouse: time, placed: [0; 4],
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
        (p.subtitle_set, p.subtitle_delay) = (false, 0);
        let source = match p.origin.clone() {
            Origin::Link(l) => Source::Link(l),
            Origin::File(f) => Source::File(f),
        };
        let start = if p.live { 0 } else { p.position };
        (p.moved, p.stalled) = ((0, Instant::now()), false);
        let id = p.id;
        let buffer = if p.live { self.settings.live_buffer } else { self.settings.film_buffer };
        self.send(Command::Play { id, source, start, buffer });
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
        self.send(Command::Stop);
        if self.playing.take().is_some_and(|p| p.fullscreen) {
            self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        }
        unsafe { ShowWindow(self.video as _, SW_HIDE) };
        self.settings.save();
        // A finished film leaves "Continue watching".
        self.keep_selection(|_| ());
    }

    fn seek(&mut self, ms: i64) {
        // Not past what has been downloaded.
        let there = self.growing().filter(|g| g.total > 0).map_or(1.0, |g| g.bytes as f64 / g.total as f64);
        let Some(p) = &mut self.playing else { return };
        if p.live || p.good_since.is_none() {
            return;
        }
        let ms = ms.clamp(0, (p.length - 2_000).max(0));
        let ms = if there < 1.0 { ms.min((p.length as f64 * there) as i64 - 30_000).max(0) } else { ms };
        (p.position, p.target) = (ms, Some((ms, Instant::now())));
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
        let next = |items: &[usize], at: usize, fits: &dyn Fn(usize) -> bool| {
            let fits = |r: &usize| list.item(items[*r]).is_live() && fits(items[*r]);
            if forward { (at + 1..items.len()).find(fits) } else { (0..at).rev().find(fits) }
        };
        let row = if self.in_history() { None } else { self.rows.iter().position(|n| current(*n)) };
        if let Some(row) = row {
            if let Some(r) = next(&self.rows, row, &|_| true) {
                (self.selected, self.scroll_to) = (Some(r), Some(r));
                self.play_item(self.rows[r], Start::Resume);
            }
            return;
        }
        let all: Vec<usize> = (0..list.len()).collect();
        let Some(at) = all.iter().position(|n| current(*n)) else { return };
        let group = list.item(at).group;
        if let Some(n) = next(&all, at, &|n| list.item(n).group == group) {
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
                if s.time != p.moved.0 || s.state == State::Paused || p.target.is_some() || p.good_since.is_none() {
                    (p.moved, p.stalled) = ((s.time, Instant::now()), false);
                } else if !p.stalled && p.moved.1.elapsed() > Duration::from_secs(2) && (p.live || p.position < p.length - 10_000) {
                    p.stalled = true;
                    p.stalls += 1;
                }
                let mut choose = None;
                if !p.subtitle_set && s.subtitles.len() > 1 {
                    p.subtitle_set = true;
                    choose = match self.settings.subtitle.as_deref() {
                        Some("") => Some(-1),
                        Some(name) => s.subtitles.iter().find(|(_, n)| language(n) == name).map(|(id, _)| *id),
                        None => None,
                    };
                }
                if let (Some(id), Some(player)) = (choose, &self.player) {
                    player.send(Command::Subtitle(id));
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
        if p.mouse.elapsed() > Duration::from_secs(3) && !p.tracks && p.message.is_none() {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        } else {
            Panel::bottom("controls").show(ui, |ui| self.controls(ui, s));
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(egui::Color32::BLACK)).show(ui, |ui| {
            let size = ui.available_size();
            self.video(ui, size, s, true);
        });
        self.player_keys(&ctx, s, true);
    }

    /// The video with its controls below it, beside the lists.
    pub(crate) fn player_side(&mut self, ui: &mut Ui, s: &Status, covered: bool) {
        let width = ui.available_width();
        let size = egui::vec2(width, (width * 9.0 / 16.0).min(ui.available_height() * 0.6));
        self.video(ui, size, s, !covered);
        self.controls(ui, s);
        ui.separator();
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
        if press(Key::F) || press(Key::F11) {
            self.set_fullscreen(!full);
        }
        if press(Key::Space) {
            self.toggle_pause(s);
        }
        if full || !self.settings.covers {
            let at = self.playing.as_ref().map_or(0, |p| p.position);
            if press(Key::ArrowLeft) {
                self.seek(at - 10_000);
            }
            if press(Key::ArrowRight) {
                self.seek(at + 30_000);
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

    fn set_fullscreen(&mut self, on: bool) {
        if let Some(p) = &mut self.playing {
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
        let Some(p) = &mut self.playing else { return };
        let (live, at, length) = (p.live, p.target.map_or(p.position, |t| t.0), p.length);
        let mut jump = None;
        let busy = match &p.message {
            Some(m) => m.clone(),
            None if p.paused_live => "Paused. Play continues live.".into(),
            None if s.state == State::Paused => "Paused".into(),
            None if p.good_since.is_none() || p.target.is_some() || p.stalled => "Buffering…".into(),
            None => String::new(),
        };
        let on_now = self.guide.on_now(&p.guide_id, now()).filter(|_| live).map(|p| p.title.clone());
        let slow = (p.stalls >= 2 && matches!(p.origin, Origin::Link(_))).then(|| {
            let what = if live { "channel" } else { "film" };
            let facts = if s.needed > 0.0 && s.arriving > 0.0 && s.arriving < s.needed {
                format!("{} arrives and this {what} needs {}.", media::speed(s.arriving), media::speed(s.needed))
            } else {
                format!("This {what} has stopped to buffer {} times.", p.stalls)
            };
            format!("{facts} Try a lighter version{}", if live { ", or a larger buffer under Settings…" } else { ", or" })
        });
        let (key, p_title) = (p.key.clone(), p.title.clone());
        let (running, tracks, fullscreen) = (s.state == State::Playing && !p.paused_live, p.tracks, p.fullscreen);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            // The state comes first, so that a long title can't push it out of view.
            if !busy.is_empty() {
                ui.label(RichText::new(busy).color(ui.visuals().warn_fg_color));
            }
            let title = [Some(p.title.clone()), on_now].into_iter().flatten().collect::<Vec<_>>().join("  –  ");
            ui.add(Label::new(RichText::new(title).strong()).truncate());
        });
        if !live {
            ui.horizontal(|ui| {
                ui.monospace(data::clock(at));
                let mut value = at as f64 / 1000.0;
                ui.spacing_mut().slider_width = (ui.available_width() - 80.0).max(60.0);
                let slider = ui.add_enabled(length > 0, Slider::new(&mut value, 0.0..=(length as f64 / 1000.0).max(1.0)).show_value(false).trailing_fill(true));
                if slider.dragged() || slider.changed() {
                    p.target = Some(((value * 1000.0) as i64, Instant::now()));
                }
                if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
                    jump = p.target.map(|t| t.0);
                }
                // Arrow keys belong to the player, not to the slider.
                slider.surrender_focus();
                ui.monospace(data::clock(length));
            });
        }
        let (mut stop, mut download) = (false, false);
        if let Some(text) = slow {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(text).color(ui.visuals().warn_fg_color));
                download = !live && ui.button("Download and play when ready").on_hover_text("Stops now, and goes on from here once enough is there").clicked();
            });
        }
        ui.horizontal_wrapped(|ui| {
            if ui.add(Button::new(if running { "⏸ Pause" } else { "▶ Play" }).min_size(egui::vec2(84.0, 0.0))).on_hover_text("Space").clicked() {
                self.toggle_pause(s);
            }
            let star = self.picks.0.get(&self.account.id).is_some_and(|f| f.has(&key));
            if self.plays_from(&self.account.id) && ui.button(if star { "★" } else { "☆" }).on_hover_text("Favourite").clicked() {
                self.toggle_favourite(&key, &p_title);
            }
            stop = ui.button("■ Stop").on_hover_text(if fullscreen { "Stop and return to the lists" } else { "Esc" }).clicked();
            if live {
                if ui.button("Previous channel").clicked() {
                    self.step(false);
                }
                if ui.button("Next channel").clicked() {
                    self.step(true);
                }
            } else {
                if ui.button("−10 s").clicked() {
                    jump = Some(at - 10_000);
                }
                if ui.button("+30 s").clicked() {
                    jump = Some(at + 30_000);
                }
            }
            if ui.button(if fullscreen { "Exit full screen" } else { "Full screen" }).on_hover_text("F, or double-click the video").clicked() {
                self.set_fullscreen(!fullscreen);
            }
            if ui.add_enabled(s.state != State::Opening, Button::selectable(tracks, "Subtitles and audio")).clicked()
                && let Some(p) = &mut self.playing
            {
                p.tracks = !p.tracks;
            }
            ui.label("Volume");
            ui.spacing_mut().slider_width = 110.0;
            let volume = ui.add(Slider::new(&mut self.settings.volume, 0..=125).show_value(false));
            if volume.changed() {
                self.change_volume(0);
            }
            volume.surrender_focus();
        });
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
            // Shown in a row, because a pop-up menu would end up behind the video.
            for (name, list, current, make) in [("Subtitles", &s.subtitles, s.subtitle_now, Command::Subtitle as fn(i32) -> Command), ("Audio", &s.audio, s.audio_now, Command::Audio)] {
                ui.horizontal_wrapped(|ui| {
                    ui.weak(name);
                    if list.is_empty() {
                        ui.weak("none");
                    }
                    for (id, label) in list {
                        let shown = if *id < 0 { "Off" } else { label };
                        if ui.selectable_label(*id == current, shown).clicked() {
                            self.send(make(*id));
                            if name == "Subtitles" {
                                self.settings.subtitle = Some(if *id < 0 { String::new() } else { language(label).to_string() });
                                self.settings.save();
                            }
                        }
                    }
                    if name == "Subtitles" {
                        ui.separator();
                        if ui.button("Open subtitle file…").on_hover_text("You can also drop the file on the window").clicked()
                            && let Some(file) = pick_subtitle(self.window)
                        {
                            self.add_subtitle(file);
                        }
                        ui.label("Timing");
                        for (by, text) in [(-500, "−0.5 s"), (500, "+0.5 s")] {
                            if ui.button(text).clicked()
                                && let Some(p) = &mut self.playing
                            {
                                p.subtitle_delay += by;
                                let ms = p.subtitle_delay;
                                self.send(Command::SubtitleDelay(ms));
                            }
                        }
                        let delay = self.playing.as_ref().map_or(0, |p| p.subtitle_delay);
                        ui.weak(format!("{:+.1} s", delay as f64 / 1000.0));
                    }
                });
            }
        }
        ui.add_space(4.0);
        if let Some(ms) = jump {
            self.seek(ms);
        }
    }
}
