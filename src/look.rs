//! Colours, and the small parts that everything on screen is made of. The user picks a background
//! and an accent; the rest follows from those two and always stays readable.
use crate::icons::{self, Icon};
use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use ipanatv_core::library::Lock;
use ipanatv_core::themes::{self, Colours};
pub use ipanatv_core::library::count;
pub use ipanatv_core::themes::{ACCENTS, CONTRASTS, Rgb, THEMES};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub bg: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    /// The accent where it stands for itself, as a line or in text.
    pub accent_line: Color32,
    /// On top of the accent.
    pub ink: Color32,
    /// Errors, warnings and the mark of a live channel.
    pub alert: Color32,
    pub dark: bool,
}

pub fn mix(a: Color32, b: Color32, part: f32) -> Color32 {
    let [a, b] = [a, b].map(|c| [c.r(), c.g(), c.b()]);
    of(themes::mix(a, b, part))
}

fn of([r, g, b]: Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

impl Look {
    pub fn new(background: Rgb, accent: Rgb, contrast: u8) -> Self {
        let c = Colours::new(background, accent, contrast);
        Look {
            bg: of(c.bg), panel: of(c.panel), raised: of(c.raised), line: of(c.line), text: of(c.text), muted: of(c.muted),
            accent: of(c.accent), accent_line: of(c.accent_line), ink: of(c.ink), alert: of(c.alert), dark: c.dark,
        }
    }

    /// Over the picture everything is dark, whatever the rest looks like. Only the accent follows.
    pub fn over_video(accent: Rgb, contrast: u8) -> Self {
        Self::new(crate::overlay::BACKGROUND, accent, contrast)
    }

    /// Gives egui's own widgets the same colours.
    pub fn visuals(&self) -> egui::Visuals {
        let mut v = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        let top = if self.dark { Color32::WHITE } else { Color32::BLACK };
        v.panel_fill = self.bg;
        v.window_fill = self.panel;
        v.window_stroke = Stroke::new(1.0, self.line);
        v.window_corner_radius = 10.into();
        v.menu_corner_radius = 8.into();
        v.window_shadow = egui::Shadow::NONE;
        v.popup_shadow = egui::Shadow::NONE;
        v.extreme_bg_color = mix(self.bg, if self.dark { Color32::BLACK } else { Color32::WHITE }, 0.35);
        v.text_edit_bg_color = Some(self.panel);
        v.faint_bg_color = self.panel;
        v.weak_text_color = Some(self.muted);
        v.hyperlink_color = self.accent_line;
        v.warn_fg_color = self.alert;
        v.error_fg_color = self.alert;
        v.selection.bg_fill = self.accent;
        v.selection.stroke = Stroke::new(1.0, self.ink);
        let w = &mut v.widgets;
        w.noninteractive.bg_stroke = Stroke::new(1.0, self.line);
        w.noninteractive.fg_stroke = Stroke::new(1.0, self.text);
        w.noninteractive.bg_fill = self.raised;
        for (state, part) in [(&mut w.inactive, 0.0), (&mut w.hovered, 0.07), (&mut w.active, 0.12), (&mut w.open, 0.07)] {
            let fill = mix(self.raised, top, part);
            (state.bg_fill, state.weak_bg_fill) = (mix(self.raised, top, part + 0.12), fill);
            state.bg_stroke = Stroke::NONE;
            state.fg_stroke = Stroke::new(1.0, self.text);
            state.corner_radius = 7.into();
            state.expansion = 0.0;
        }
        v
    }

    pub fn hover(&self) -> Color32 {
        mix(self.bg, self.raised, 0.6)
    }
}

/// Windows' semibold letters, or the ordinary ones where there are none.
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn plain(size: f32) -> FontId {
    FontId::proportional(size)
}

/// One line of text that ends with "…" where the room does. `at` is its left end, halfway up.
/// Returns how wide it became.
pub fn line(p: &egui::Painter, at: Pos2, room: f32, text: &str, font: FontId, color: Color32) -> f32 {
    if room < 8.0 || text.is_empty() {
        return 0.0;
    }
    let g = p.layout_job(cut(text, font, color, room, 1));
    let size = g.size();
    p.galley(pos2(at.x, at.y - size.y / 2.0), g, color);
    size.x
}

/// The same, ending at `at`. Never cut.
pub fn line_end(p: &egui::Painter, at: Pos2, text: &str, font: FontId, color: Color32) -> f32 {
    p.text(at, Align2::RIGHT_CENTER, text, font, color).width()
}

pub fn cut(text: &str, font: FontId, color: Color32, room: f32, rows: usize) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), font, color, room);
    (job.wrap.max_rows, job.wrap.break_anywhere) = (rows, rows == 1);
    job
}

/// How far something is, as a thin line.
pub fn progress(p: &egui::Painter, rect: Rect, part: f32, color: Color32, back: Color32) {
    p.rect_filled(rect, rect.height() / 2.0, back);
    let done = Rect::from_min_size(rect.min, vec2(rect.width() * part.clamp(0.0, 1.0), rect.height()));
    if done.width() > 0.5 {
        p.rect_filled(done, rect.height() / 2.0, color);
    }
}

fn named(r: &Response, name: &str, on: bool) {
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, r.enabled(), on, name));
}

pub fn focus_ring(ui: &Ui, look: &Look, r: &Response) {
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect, 8.0, Stroke::new(2.0, look.accent_line), StrokeKind::Inside);
    }
}

/// A button with words, and maybe an icon before them. `main` is the one that is meant to be pressed.
pub fn button(ui: &mut Ui, look: &Look, icon: Option<Icon>, text: &str, main: bool) -> Response {
    button_of(ui, look, icon, text, main, 36.0)
}

pub fn small_button(ui: &mut Ui, look: &Look, text: &str) -> Response {
    button_of(ui, look, None, text, false, 28.0)
}

fn button_of(ui: &mut Ui, look: &Look, icon: Option<Icon>, text: &str, main: bool, height: f32) -> Response {
    let font = if main { bold(14.5) } else { plain(14.5) };
    let color = if main { look.ink } else { look.text };
    let room = ui.available_width();
    let side = if height > 30.0 { 14.0 } else { 10.0 };
    let before = if icon.is_some() { 25.0 } else { 0.0 };
    // In a row it goes to the next line rather than be cut.
    let whole = ui.painter().layout_no_wrap(text.to_string(), font.clone(), color).size().x;
    let limit = if ui.layout().main_wrap() { ui.max_rect().width() } else { room };
    let width = (whole + before + 2.0 * side).min(limit.max(40.0));
    let (rect, r) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    named(&r, text, false);
    let base = if main { look.accent } else { look.raised };
    let top = if main { look.ink } else { look.text };
    let part = if !r.enabled() { 0.0 } else if r.is_pointer_button_down_on() { 0.16 } else if r.hovered() { 0.08 } else { 0.0 };
    let p = ui.painter();
    p.rect_filled(rect, 8.0, mix(base, top, part));
    if let Some(i) = icon {
        icons::paint(p, i, Rect::from_center_size(pos2(rect.left() + side + 8.5, rect.center().y), vec2(17.0, 17.0)), color);
    }
    line(p, pos2(rect.left() + side + before, rect.center().y), width - before - 2.0 * side + 1.0, text, font, color);
    focus_ring(ui, look, &r);
    r
}

/// A button with only an icon. Its name is said in a tip, and to screen readers.
pub fn icon_button(ui: &mut Ui, look: &Look, icon: Icon, name: &str, on: bool, size: f32) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    named(&r, name, on);
    let p = ui.painter();
    if on || r.hovered() && r.enabled() {
        p.rect_filled(rect, 7.0, if on { look.raised } else { mix(look.panel, look.text, 0.08) });
    }
    icons::paint(p, icon, Rect::from_center_size(rect.center(), vec2(18.0, 18.0)), if on { look.accent_line } else { look.text });
    focus_ring(ui, look, &r);
    r.on_hover_text(name)
}

/// One of a few choices, such as a season.
pub fn chip(ui: &mut Ui, look: &Look, text: &str, on: bool) -> Response {
    let font = if on { bold(13.5) } else { plain(13.5) };
    let g = ui.painter().layout_no_wrap(text.to_string(), font, if on { look.accent_line } else { look.text });
    let (rect, r) = ui.allocate_exact_size(g.size() + vec2(20.0, 12.0), Sense::click());
    named(&r, text, on);
    let fill = if r.hovered() { look.raised } else { look.panel };
    ui.painter().rect(rect, 7.0, fill, Stroke::new(if on { 1.5 } else { 1.0 }, if on { look.accent_line } else { look.line }), StrokeKind::Inside);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, look.text);
    focus_ring(ui, look, &r);
    r
}

/// A line in a list of places to go, such as a category. The room at the right is for a number.
pub fn entry(ui: &mut Ui, look: &Look, text: &str, note: &str, on: bool, height: f32) -> Response {
    category(ui, look, text, note, Lock::None, on, height)
}

/// The same with a lock at its right end, closed or open.
pub fn category(ui: &mut Ui, look: &Look, text: &str, note: &str, lock: Lock, on: bool, height: f32) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let (shown, said, tip) = match lock {
        Lock::None => (None, "", ""),
        Lock::Closed => (Some((Icon::Lock, look.muted)), ", locked", "Locked. Click it and enter the PIN"),
        Lock::Open => (Some((Icon::LockOpen, look.accent_line)), ", unlocked", "Unlocked until you close the app or choose Lock now"),
    };
    named(&r, &format!("{text}{said}"), on);
    let p = ui.painter();
    if on || r.hovered() {
        p.rect_filled(rect, 7.0, if on { look.raised } else { look.hover() });
    }
    let mut end = rect.right() - 10.0;
    if let Some((icon, color)) = shown {
        crate::icons::paint(p, icon, egui::Rect::from_center_size(pos2(end - 7.0, rect.center().y), vec2(17.0, 17.0)), color);
        end -= 22.0;
    }
    let taken = if note.is_empty() { 0.0 } else { line_end(p, pos2(end, rect.center().y), note, plain(12.5), look.muted) + 8.0 };
    line(p, pos2(rect.left() + 10.0, rect.center().y), end - taken - rect.left() - 10.0, text, if on { bold(14.5) } else { plain(14.5) }, look.text);
    focus_ring(ui, look, &r);
    if tip.is_empty() { r } else { r.on_hover_text(tip) }
}

/// The name of what stands beside it in a row, halfway up its height.
pub fn label(ui: &mut Ui, text: &str, width: Option<f32>, height: f32) {
    let g = ui.painter().layout_no_wrap(text.to_string(), plain(14.0), ui.visuals().weak_text_color());
    let (rect, _) = ui.allocate_exact_size(vec2(width.unwrap_or(g.size().x + 4.0), height), Sense::hover());
    ui.painter().galley(pos2(rect.left(), rect.center().y - g.size().y / 2.0), g, Color32::PLACEHOLDER);
}

pub use ipanatv_core::library::counted;
