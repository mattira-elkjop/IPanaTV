//! The player beside the lists or in full screen: video, controls, and remembering the position.
use crate::store::Watched;
use crate::vlc::{Command, Player, Source, State, Status};
use crate::{Act, App, data, media, net, now, overlay};
use eframe::egui::{self, Button, Key, Label, RichText, Slider, Ui, ViewportCommand};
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
    target: Option<(i64, Instant)>,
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
            paused_live: false, tracks: false, subtitle_set: false, audio_set: false, subtitle_delay: 0, mouse: time, placed: [0; 4],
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
        (p.subtitle_set, p.audio_set, p.subtitle_delay) = (false, false, 0);
        let source = match p.origin.clone() {
            Origin::Link(l) => Source::Link(l),
            Origin::File(f) => Source::File(f),
        };
        let start = if p.live { 0 } else { p.position };
        p.flow.interrupted(Instant::now());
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
        self.controls_gone();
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
                    choose = match self.settings.subtitle.as_deref() {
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
                    if let (Some(id), Some(player)) = (self.settings.audio.as_ref().and_then(same).filter(|id| *id != s.audio_now), &self.player) {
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
        let shown = p.mouse.elapsed() <= Duration::from_secs(3) || p.tracks || p.message.is_some();
        // The picture always fills the window, so that it does not move when the controls come.
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(egui::Color32::BLACK)).show(ui, |ui| {
            let size = ui.available_size();
            self.video(ui, size, s, true);
        });
        if shown {
            self.controls_on_top(&ctx, s);
        } else {
            ctx.set_cursor_icon(egui::CursorIcon::None);
            self.controls_gone();
        }
        self.player_keys(&ctx, s, true);
    }

    fn controls_on_top(&mut self, ctx: &egui::Context, s: &Status) {
        let [r, g, b] = overlay::BACKGROUND;
        let area = egui::Area::new(egui::Id::unique("controls")).anchor(egui::Align2::LEFT_BOTTOM, [0.0, 0.0]).fade_in(false).show(ctx, |ui| {
            // Always dark, whatever the picture and the rest of the app look like.
            let mut look = egui::Visuals::dark();
            look.widgets.noninteractive.fg_stroke.color = egui::Color32::from_gray(225);
            look.widgets.inactive.bg_fill = egui::Color32::from_gray(95);
            look.weak_text_color = Some(egui::Color32::from_gray(180));
            *ui.visuals_mut() = look;
            egui::Frame::NONE.fill(egui::Color32::from_rgb(r, g, b)).inner_margin(egui::Margin::symmetric(8, 2)).show(ui, |ui| {
                ui.set_width(ctx.content_rect().width() - 16.0);
                self.controls(ui, s);
            });
        });
        let rect = area.response.rect.intersect(ctx.content_rect());
        // One of the buttons may just have ended full screen, or the picture.
        if !self.fullscreen() || self.playing.as_ref().is_none_or(|p| p.placed == [0; 4]) || rect.height() < 1.0 {
            self.controls_gone();
            return;
        }
        let scale = ctx.pixels_per_point();
        let [x, y, w, h] = [rect.left(), rect.top(), rect.width(), rect.height()].map(|v| (v * scale).round() as i32);
        self.lift_subtitles(h);
        let overlay = self.overlay.get_or_insert_with(|| overlay::Overlay::new(self.window)).clone();
        if !overlay.works() {
            self.cut_video(h);
            return;
        }
        if overlay.want() {
            ctx.request_repaint();
        }
        let window = self.window;
        let copy = eframe::egui_glow::CallbackFn::new(move |info, painter| {
            overlay.copy(painter.gl(), window, [x, y, w, h], info.screen_size_px[1] as i32);
        });
        // After the controls themselves, and before any tips.
        ctx.layer_painter(area.response.layer_id).add(egui::PaintCallback { rect, callback: std::sync::Arc::new(copy) });
    }

    /// Full screen without controls, or no full screen.
    fn controls_gone(&mut self) {
        if let Some(o) = &self.overlay {
            o.hide();
        }
        self.lift_subtitles(0);
        self.cut_video(0);
    }

    /// Moves the subtitles up by this many pixels.
    fn lift_subtitles(&mut self, by: i32) {
        if std::mem::replace(&mut self.lifted, by) != by {
            self.send(Command::Lift(by));
        }
    }

    /// Leaves the lowest part of VLC's window out, so that the controls beneath it can be seen.
    fn cut_video(&mut self, by: i32) {
        if std::mem::replace(&mut self.cut, by) == by {
            return;
        }
        let Some(p) = &self.playing else { return };
        use windows_sys::Win32::Graphics::Gdi::CreateRectRgn;
        // Windows owns the region from here on.
        let region = if by > 0 { unsafe { CreateRectRgn(0, 0, p.placed[2], p.placed[3] - by) } } else { std::ptr::null_mut() };
        unsafe { windows_sys::Win32::Graphics::Gdi::SetWindowRgn(self.video as _, region, 1) };
    }

    /// The video with its controls below it, beside the lists.
    pub(crate) fn player_side(&mut self, ui: &mut Ui, s: &Status, covered: bool) {
        self.controls_gone();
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
        let sleep = self.sleep_notice();
        let Some(p) = &mut self.playing else { return };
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
        let on_now = self.guide.on_now(&p.guide_id, now()).filter(|_| live).map(|p| p.title.to_string());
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
        let (mut stop, mut download, mut buffer, mut lighter) = (false, false, None, None);
        if slow {
            if p.lighter.is_none() {
                p.lighter = Some(lighter_copies(&self.playlist, &self.account.id, &p.key));
            }
            ui.add(Label::new(RichText::new(notice).color(ui.visuals().warn_fg_color)).wrap());
            // What can be done about it, each as a button that does it.
            ui.horizontal_wrapped(|ui| {
                for (key, name, tip) in p.lighter.iter().flatten() {
                    if ui.button(format!("Play the lighter version: {name}")).on_hover_text(tip).clicked() {
                        lighter = Some(key.clone());
                    }
                }
                if !live {
                    download = ui.button("Download and play when ready").on_hover_text("Stops now, and goes on from here once enough is there").clicked();
                }
                if let Some(seconds) = self.settings.larger_buffer(live) {
                    let tip = if short { "Helps only if the slow moment passes. The picture starts again" } else { "The picture starts again, and stops less often" };
                    if ui.button(format!("Fetch {seconds} seconds ahead")).on_hover_text(tip).clicked() {
                        buffer = Some(seconds);
                    }
                }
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
            if self.next_episode().is_some() && ui.button("Next episode").clicked() {
                self.play_next_episode();
            }
            if ui.button(if fullscreen { "Exit full screen" } else { "Full screen" }).on_hover_text("F, or double-click the video").clicked() {
                self.set_fullscreen(!fullscreen);
            }
            if ui.add_enabled(s.state != State::Opening, Button::selectable(tracks, "Subtitles, audio, timer")).clicked()
                && let Some(p) = &mut self.playing
            {
                p.tracks = !p.tracks;
            }
            ui.spacing_mut().slider_width = 110.0;
            // A slider does not go to the next line by itself, and would make the panel too wide.
            if ui.available_size_before_wrap().x < 190.0 {
                ui.end_row();
            }
            ui.label("Volume");
            let volume = ui.add(Slider::new(&mut self.settings.volume, 0..=125).show_value(false));
            if volume.changed() {
                self.change_volume(0);
            }
            volume.surrender_focus();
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
                            } else if *id >= 0 && label.contains('[') {
                                // "Track 2" without a language means something else in every file.
                                self.settings.audio = Some(language(label).to_string());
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
        if tracks {
            self.extra_rows(ui, live);
        }
        ui.add_space(4.0);
        if let Some(ms) = jump {
            self.seek(ms);
        }
    }
}
