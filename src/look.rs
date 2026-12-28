//! Colours, and the small parts that everything on screen is made of. The user picks a background
//! and an accent; the rest follows from those two and always stays readable.
use crate::icons::{self, Icon};
use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

pub type Rgb = [u8; 3];

/// Ready-made pairs of background and accent.
pub const THEMES: [(&str, Rgb, Rgb); 6] = [
    ("Graphite", [0x14, 0x16, 0x1A], [0xFF, 0xC2, 0x4A]),
    ("Midnight", [0x0E, 0x16, 0x26], [0x7C, 0xC4, 0xFF]),
    ("Spruce", [0x0A, 0x16, 0x18], [0x5E, 0xDF, 0xC2]),
    ("Black", [0x00, 0x00, 0x00], [0xF5, 0xF5, 0xF4]),
    ("Plum", [0x1C, 0x14, 0x24], [0xFF, 0x8F, 0xB8]),
    ("Paper", [0xF4, 0xF4, 0xF1], [0xA8, 0x4E, 0x0C]),
];
pub const ACCENTS: [Rgb; 8] = [[0xFF, 0xC2, 0x4A], [0x5E, 0xDF, 0xC2], [0x7C, 0xC4, 0xFF], [0xFF, 0x8A, 0x73], [0xFF, 0x8F, 0xB8], [0xB9, 0xA2, 0xFF], [0xB7, 0xE0, 0x5C], [0xF5, 0xF5, 0xF4]];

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

fn light(c: Color32) -> f32 {
    let part = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * part(c.r()) + 0.7152 * part(c.g()) + 0.0722 * part(c.b())
}

/// From 1, the same, to 21, black on white. Text needs 4.5.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub fn mix(a: Color32, b: Color32, part: f32) -> Color32 {
    let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * part).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

impl Look {
    pub fn new(background: Rgb, accent: Rgb) -> Self {
        let [bg, accent] = [background, accent].map(|[r, g, b]| Color32::from_rgb(r, g, b));
        let (black, white) = (Color32::BLACK, Color32::WHITE);
        let dark = contrast(white, bg) >= contrast(black, bg);
        let (top, other) = if dark { (white, black) } else { (black, white) };
        // Surfaces step towards the text, unless that would leave too little contrast for it.
        let step = if contrast(top, mix(bg, top, 0.09)) >= 6.0 { top } else { other };
        let (panel, raised) = (mix(bg, step, 0.035), mix(bg, step, 0.09));
        let readable = |c: Color32, least: f32| {
            let fits = |c: Color32| [bg, panel, raised].iter().all(|s| contrast(c, *s) >= least);
            (0..=20).map(|n| mix(c, top, n as f32 / 20.0)).find(|c| fits(*c)).unwrap_or(top)
        };
        Look {
            bg, panel, raised, accent, dark,
            line: mix(bg, top, 0.16),
            text: readable(mix(top, bg, 0.05), 7.0),
            muted: readable(mix(bg, top, 0.55), 4.5),
            accent_line: readable(accent, 4.5),
            ink: if contrast(black, accent) >= contrast(white, accent) { black } else { white },
            alert: readable(Color32::from_rgb(0xFF, 0x7A, 0x5C), 4.5),
        }
    }

    /// Over the picture everything is dark, whatever the rest looks like. Only the accent follows.
    pub fn over_video(accent: Rgb) -> Self {
        Self::new(crate::overlay::BACKGROUND, accent)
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
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    named(&r, text, on);
    let p = ui.painter();
    if on || r.hovered() {
        p.rect_filled(rect, 7.0, if on { look.raised } else { look.hover() });
    }
    let end = rect.right() - 10.0;
    let taken = if note.is_empty() { 0.0 } else { line_end(p, pos2(end, rect.center().y), note, plain(12.5), look.muted) + 8.0 };
    line(p, pos2(rect.left() + 10.0, rect.center().y), end - taken - rect.left() - 10.0, text, if on { bold(14.5) } else { plain(14.5) }, look.text);
    focus_ring(ui, look, &r);
    r
}

/// The name of what stands beside it in a row, halfway up its height.
pub fn label(ui: &mut Ui, text: &str, width: Option<f32>, height: f32) {
    let g = ui.painter().layout_no_wrap(text.to_string(), plain(14.0), ui.visuals().weak_text_color());
    let (rect, _) = ui.allocate_exact_size(vec2(width.unwrap_or(g.size().x + 4.0), height), Sense::hover());
    ui.painter().galley(pos2(rect.left(), rect.center().y - g.size().y / 2.0), g, Color32::PLACEHOLDER);
}

/// "18,402"
pub fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "1 channel", "1,284 channels"
pub fn counted(n: usize, one: &str) -> String {
    match (n, one) {
        (1, _) => format!("1 {one}"),
        (_, "series") => format!("{} series", count(n)),
        _ => format!("{} {one}s", count(n)),
    }
}
