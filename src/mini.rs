//! The mini player: the window itself becomes small, has only the video, and stays above all others.
//! It counts as full screen, because there too the picture is all there is.
use crate::App;
use crate::icons::Icon;
use crate::look;
use crate::vlc::{State, Status};
use eframe::egui::{self, Align, Label, Layout, Margin, RichText, ResizeDirection, ViewportCommand, WindowLevel, pos2, vec2};
use std::time::{Duration, Instant};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, IsZoomed, SetWindowPlacement, WINDOWPLACEMENT};

/// The smallest size of the window otherwise, and of the mini player.
pub const SMALLEST: egui::Vec2 = vec2(900.0, 560.0);
const LEAST: egui::Vec2 = vec2(256.0, 144.0);
const USUAL: egui::Vec2 = vec2(448.0, 252.0);
/// So near to an edge the mouse takes hold of it.
const EDGE: f32 = 9.0;

/// How the window is, or was before the mini player.
#[derive(Clone, Copy)]
pub struct Before {
    size: egui::Vec2,
    at: Option<egui::Pos2>,
    maximized: bool,
    placement: WINDOWPLACEMENT,
}

/// Where the mini player was last, until the app closes.
#[derive(Default)]
pub struct Mini {
    /// The window while it is neither the mini player nor full screen.
    usual: Option<Before>,
    before: Option<Before>,
    last: Option<egui::Rect>,
    /// A maximized window also has a size that it goes back to. It is given once the window is large again.
    later: Option<(WINDOWPLACEMENT, Instant)>,
}

/// The part of the screen with this window that the taskbar leaves free, in pixels.
fn room(window: isize) -> Option<[i32; 4]> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let found = unsafe { GetMonitorInfoW(MonitorFromWindow(window as _, MONITOR_DEFAULTTONEAREST), &mut info) } != 0;
    found.then_some([info.rcWork.left, info.rcWork.top, info.rcWork.right, info.rcWork.bottom])
}

/// Which edge or corner is there, if any.
fn edge(all: egui::Rect, p: egui::Pos2) -> Option<ResizeDirection> {
    let near = |a: f32, b: f32| (a - b).abs() <= EDGE;
    let (left, right, top, bottom) = (near(p.x, all.left()), near(p.x, all.right()), near(p.y, all.top()), near(p.y, all.bottom()));
    Some(match () {
        _ if top && left => ResizeDirection::NorthWest,
        _ if top && right => ResizeDirection::NorthEast,
        _ if bottom && left => ResizeDirection::SouthWest,
        _ if bottom && right => ResizeDirection::SouthEast,
        _ if left => ResizeDirection::West,
        _ if right => ResizeDirection::East,
        _ if top => ResizeDirection::North,
        _ if bottom => ResizeDirection::South,
        _ => return None,
    })
}

impl App {
    pub(crate) fn is_mini(&self) -> bool {
        self.mini.before.is_some()
    }

    pub(crate) fn begin_mini(&mut self) {
        if self.is_mini() || self.playing.is_none() {
            return;
        }
        if self.fullscreen() {
            self.set_fullscreen(false);
        }
        let ctx = self.ctx.clone();
        let Some(before) = self.mini.usual else { return };
        let maximized = before.maximized;
        self.mini.before = Some(before);
        self.mini.later = None;
        if let Some(p) = &mut self.playing {
            (p.fullscreen, p.list, p.tracks, p.mouse) = (true, false, false, Instant::now());
        }
        let scale = ctx.pixels_per_point();
        // Its screen may have been taken away since.
        let there = |r: &egui::Rect| {
            let c = r.center() * scale;
            !unsafe { MonitorFromPoint(windows_sys::Win32::Foundation::POINT { x: c.x as i32, y: c.y as i32 }, MONITOR_DEFAULTTONULL) }.is_null()
        };
        let to = self.mini.last.filter(there).or_else(|| {
            let [_, _, right, bottom] = room(self.window)?.map(|v| v as f32 / scale);
            Some(egui::Rect::from_min_size(pos2(right, bottom) - USUAL - vec2(16.0, 16.0), USUAL))
        });
        let size = to.map_or(USUAL, |r| r.size());
        if maximized {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        }
        for c in [ViewportCommand::Decorations(false), ViewportCommand::MinInnerSize(LEAST), ViewportCommand::InnerSize(size), ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop)] {
            ctx.send_viewport_cmd(c);
        }
        // Dragged to an edge of the screen, Windows would otherwise make it large.
        ctx.send_viewport_cmd(ViewportCommand::EnableButtons { close: true, minimized: true, maximize: false });
        if let Some(r) = to {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(r.min));
        }
    }

    /// The window as it was. Whoever calls this also ends full screen.
    pub(crate) fn end_mini(&mut self) {
        let Some(before) = self.mini.before.take() else { return };
        let ctx = self.ctx.clone();
        self.mini.last = ctx.input(|i| i.viewport().outer_rect.zip(i.viewport().inner_rect)).map(|(o, i)| egui::Rect::from_min_size(o.min, i.size()));
        for c in [ViewportCommand::WindowLevel(WindowLevel::Normal), ViewportCommand::Decorations(true), ViewportCommand::InnerSize(before.size)] {
            ctx.send_viewport_cmd(c);
        }
        ctx.send_viewport_cmd(ViewportCommand::EnableButtons { close: true, minimized: true, maximize: true });
        if let Some(at) = before.at {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(at));
        }
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(SMALLEST));
        if before.maximized {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
            self.mini.later = Some((before.placement, Instant::now()));
        }
    }

    /// Call it once per frame.
    pub(crate) fn settle_window(&mut self) {
        if !self.fullscreen() {
            let mut placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            unsafe { GetWindowPlacement(self.window as _, &mut placement) };
            self.mini.usual = self.ctx.input(|i| {
                let v = i.viewport();
                v.inner_rect.map(|r| Before { size: r.size(), at: v.outer_rect.map(|r| r.min), maximized: v.maximized == Some(true), placement })
            }).or(self.mini.usual);
        }
        if let Some((placement, since)) = &self.mini.later && since.elapsed() > Duration::from_millis(700) {
            unsafe {
                if IsZoomed(self.window as _) != 0 {
                    SetWindowPlacement(self.window as _, placement);
                }
            }
            self.mini.later = None;
        }
    }

    /// The whole window is video. Dragging it moves the window, and its edges make it larger.
    pub(crate) fn player_mini(&mut self, ui: &mut egui::Ui, s: &Status) {
        let ctx = ui.ctx().clone();
        let whole = ctx.content_rect();
        let mut size = whole.size();
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(egui::Color32::BLACK)).show(ui, |ui| {
            size = ui.available_size();
            self.video(ui, size, s, true);
        });
        // A double-click has just brought the lists back.
        if !self.is_mini() {
            return;
        }
        let at = ctx.input(|i| i.pointer.hover_pos());
        let here = at.and_then(|p| edge(whole, p));
        if let Some(d) = here {
            ctx.set_cursor_icon(match d {
                ResizeDirection::North | ResizeDirection::South => egui::CursorIcon::ResizeVertical,
                ResizeDirection::East | ResizeDirection::West => egui::CursorIcon::ResizeHorizontal,
                ResizeDirection::NorthEast | ResizeDirection::SouthWest => egui::CursorIcon::ResizeNeSw,
                _ => egui::CursorIcon::ResizeNwSe,
            });
        }
        let shown = at.is_some() || self.playing.as_ref().is_some_and(|p| p.mouse.elapsed() < Duration::from_secs(3) || p.message.is_some());
        let bar = shown.then(|| self.mini_bar(&ctx, whole, s)).flatten();
        if !self.is_mini() || self.playing.is_none() {
            return self.controls_gone();
        }
        // Not where the buttons are.
        let free = at.is_some_and(|p| bar.is_none_or(|b| !b.contains(p)));
        if let Some(d) = here.filter(|_| ctx.input(|i| i.pointer.primary_pressed())) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
        } else if free && ctx.input(|i| i.pointer.primary_down() && i.pointer.is_decidedly_dragging()) {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        self.lift_subtitles(bar.map_or(0, |b| (b.height() * ctx.pixels_per_point()).round() as i32));
        self.on_top(&ctx, [bar, None, None]);
        self.player_keys(&ctx, s, true);
        if self.is_mini() {
            self.reminder_toast(&ctx);
            self.uncover_popups(&ctx);
        }
    }

    /// The few buttons that fit. Returns where they are.
    fn mini_bar(&mut self, ctx: &egui::Context, whole: egui::Rect, s: &Status) -> Option<egui::Rect> {
        let over = self.over;
        let p = self.playing.as_ref()?;
        let (live, at, paused, past) = (p.live, p.position, p.paused_live || s.state == State::Paused, p.is_past());
        let jumps = !live || p.kept.is_some();
        let text = match &p.message {
            Some(m) => m.clone(),
            None if let Some(late) = p.kept_now().and_then(|n| p.behind(&n)) => format!("{}  {}", ipanatv_core::rewind::behind_text(late), p.name()),
            None if past => format!("CATCH-UP  {}", p.name()),
            None => p.name().to_string(),
        };
        let (mut toggle, mut jump, mut back, mut stop, mut quiet, mut step) = (false, 0, false, false, false, None);
        let bar = egui::Area::new(egui::Id::unique("mini")).anchor(egui::Align2::LEFT_BOTTOM, [0.0, 0.0]).fade_in(false).show(ctx, |ui| {
            *ui.visuals_mut() = over.visuals();
            egui::Frame::NONE.fill(over.bg).inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
                ui.set_width(whole.width() - 16.0);
                ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
                ui.add(Label::new(RichText::new(text).size(12.5).color(over.text)).truncate().selectable(false));
                ui.horizontal(|ui| {
                    let button = |ui: &mut egui::Ui, icon, tip: &str| look::icon_button(ui, &over, icon, tip, false, 28.0).clicked();
                    toggle = button(ui, if paused { Icon::Play } else { Icon::Pause }, "Pause and play (Space)");
                    if live {
                        step = button(ui, Icon::Previous, "Earlier channel (Page Up)").then_some(false);
                        step = step.or(button(ui, Icon::Next, "Next channel (Page Down)").then_some(true));
                    }
                    if jumps {
                        jump = if button(ui, Icon::Back, "10 seconds back") { -10_000 } else { 0 };
                        jump += if button(ui, Icon::Forward, "30 seconds forward") { 30_000 } else { 0 };
                    }
                    quiet = button(ui, if self.settings.volume == 0 { Icon::Mute } else { Icon::Volume }, "Sound on and off");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        stop = button(ui, Icon::Close, "Stop");
                        back = button(ui, Icon::Full, "Back to the lists (Esc, or double-click the video)");
                    });
                });
            });
        });
        if toggle {
            self.toggle_pause(s);
        }
        if jump != 0 {
            self.seek(at + jump);
        }
        if let Some(forward) = step {
            self.step(forward);
        }
        if quiet {
            self.toggle_sound();
        }
        if stop {
            self.close_player();
        } else if back {
            self.set_fullscreen(false);
        }
        Some(bar.response.rect.intersect(whole))
    }
}
