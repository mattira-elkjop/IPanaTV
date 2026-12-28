//! The TV guide: channels below each other, with their programmes along the time.
use crate::look::{self, bold, plain};
use crate::player_page::Start;
use crate::{Act, App, Row, icons::Icon, now, opened, when};
use eframe::egui::{self, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

const NAMES: f32 = 190.0;
const HEIGHT: f32 = 56.0;
const HEAD: f32 = 28.0;
/// The width of a minute.
const MINUTE: f32 = 4.4;
const HALF: i64 = 1800;

impl App {
    /// The time at the left edge.
    fn guide_start(&self) -> i64 {
        self.guide_from.unwrap_or_else(|| { let t = now(); t - t.rem_euclid(HALF) })
    }

    pub(crate) fn timeline_buttons(&mut self, ui: &mut Ui) {
        let look = self.look;
        ui.spacing_mut().item_spacing.x = 2.0;
        // From the right to the left.
        if look::icon_button(ui, &look, Icon::Right, "Later", false, 32.0).clicked() {
            self.guide_from = Some(self.guide_start() + 2 * HALF);
        }
        if look::icon_button(ui, &look, Icon::Left, "Earlier", false, 32.0).clicked() {
            self.guide_from = Some(self.guide_start() - 2 * HALF);
        }
        if self.guide_from.is_some() && look::small_button(ui, &look, "Now").clicked() {
            (self.guide_from, self.programme) = (None, None);
        }
        ui.add_space(6.0);
    }

    /// What another channel shows when the chosen programme starts, if that is not the one on now.
    pub(crate) fn same_time(&self, row: usize) -> Option<(String, i64)> {
        let at = self.programme.as_ref()?.1.max(self.guide_start());
        let id = self.playlist.item(self.item_at(row)?).guide_id;
        let there = self.guide.on_now(id, at).or_else(|| self.guide.upcoming(id, at).next())?;
        (at > now()).then(|| (id.to_string(), there.start))
    }

    /// To the next or the previous programme of the chosen channel.
    pub(crate) fn step_programme(&mut self, forward: bool) {
        let Some(n) = self.selected.and_then(|r| self.item_at(r)) else { return };
        let id = self.playlist.item(n).guide_id.to_string();
        let time = now();
        let chosen = self.programme.as_ref().filter(|p| p.0 == id).and_then(|p| self.guide.starting(&id, p.1)).or_else(|| self.guide.on_now(&id, time));
        let to = match chosen {
            Some(p) if forward => self.guide.upcoming(&id, p.stop).find(|n| n.start > p.start),
            Some(p) => self.guide.before(&id, p.start),
            None => self.guide.upcoming(&id, time).next(),
        };
        let Some(to) = to else { return };
        let (start, stop) = (to.start, to.stop);
        self.programme = Some((id, start));
        // Bring it into view.
        let (from, shown) = (self.guide_start(), self.guide_span);
        if stop <= from || start < from {
            self.guide_from = Some(start - start.rem_euclid(HALF));
        } else if start >= from + shown - HALF {
            self.guide_from = Some(start - start.rem_euclid(HALF) - HALF);
        }
    }

    pub(crate) fn timeline(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let look = self.look;
        let width = ui.available_width() - 12.0;
        self.guide_span = ((width - NAMES) / MINUTE * 60.0) as i64;
        // Sideways on a touchpad, or with Shift and the wheel.
        let (over, by) = (ui.rect_contains_pointer(ui.available_rect_before_wrap()), ui.input(|i| i.smooth_scroll_delta().x));
        if over && by != 0.0 {
            self.guide_from = Some(self.guide_start() - (by / MINUTE * 60.0) as i64);
        }
        let (from, time) = (self.guide_start(), now());
        let to = from + self.guide_span;
        let (head, _) = ui.allocate_exact_size(vec2(width, HEAD), Sense::hover());
        let left = head.left() + NAMES;
        let x = |t: i64| left + (t - from) as f32 / 60.0 * MINUTE;
        let p = ui.painter().clone();
        let day = if when(from, "%F") == when(time, "%F") { "Today".into() } else { when(from, "%A %d %b") };
        look::line(&p, pos2(head.left() + 10.0, head.center().y), NAMES - 20.0, &day, bold(13.5), look.text);
        // Whole and half hours of the user's own clock.
        let mut t = from - from.rem_euclid(HALF);
        while t < to {
            if x(t) >= left {
                p.vline(x(t), head.bottom() - 6.0..=head.bottom(), Stroke::new(1.0, look.line));
                p.text(pos2(x(t) + 5.0, head.center().y), egui::Align2::LEFT_CENTER, when(t, "%H:%M"), plain(12.5), look.muted);
            }
            t += HALF;
        }
        ui.spacing_mut().item_spacing.y = 4.0;
        let step = HEIGHT + 4.0;
        let mut area = egui::ScrollArea::vertical().auto_shrink(false).id_salt("guide");
        if let Some(row) = self.scroll_to.take() {
            let line = row as f32 * step;
            area = area.vertical_scroll_offset(if row == 0 { 0.0 } else { self.list_top.min(line).max(line + HEIGHT - ui.available_height()) });
        }
        let out = area.show_rows(ui, HEIGHT, self.rows.len(), |ui, range| {
            for r in range {
                let (rect, response) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::click());
                let Row::Item(n) = self.rows[r] else { continue };
                let item = self.lib.playlist.item(n);
                let on = self.selected == Some(r);
                let playing = self.playing.as_ref().is_some_and(|p| p.key == crate::data::key(&self.account.id, item.url));
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, item.title));
                let p = ui.painter();
                let name = Rect::from_min_size(rect.min, vec2(NAMES - 6.0, HEIGHT));
                if on || response.hovered() {
                    p.rect_filled(name, 8.0, if on { look.raised } else { look.hover() });
                }
                let logo = Rect::from_center_size(pos2(name.left() + 32.0, name.center().y), vec2(46.0, 30.0));
                self.images.paint(ui, &look, logo, item.logo, item.title, || None);
                look::line(ui.painter(), pos2(logo.right() + 10.0, name.center().y), name.right() - logo.right() - 16.0, item.title, bold(13.5), if playing { look.accent_line } else { look.text });
                // The programmes, cut off at the edges of the view.
                let view = Rect::from_min_max(pos2(left, rect.top()), pos2(rect.right(), rect.bottom()));
                let p = ui.painter().with_clip_rect(view.intersect(ui.clip_rect()));
                let pointer = response.interact_pointer_pos().filter(|_| response.clicked() || opened(&response));
                let hover = response.hover_pos();
                let chosen = self.programme.as_ref().filter(|c| c.0 == item.guide_id && on).map(|c| c.1);
                let (mut hit, mut any) = (None, false);
                for e in self.guide.upcoming(item.guide_id, from).take_while(|e| e.start < to) {
                    any = true;
                    let cell = Rect::from_min_max(pos2(x(e.start).max(left), rect.top()), pos2(x(e.stop).min(rect.right()) - 3.0, rect.bottom()));
                    if cell.width() < 2.0 {
                        continue;
                    }
                    let live = e.start <= time && time < e.stop;
                    let marked = on && chosen.map_or(live, |c| c == e.start);
                    let over = hover.is_some_and(|h| cell.contains(h));
                    let fill = if live || over { look.raised } else { look.panel };
                    let line = if marked { Stroke::new(2.0, look.accent_line) } else { Stroke::NONE };
                    p.rect(cell, 7.0, fill, line, StrokeKind::Inside);
                    if live {
                        // Behind the text, so that it can be read.
                        p.vline(x(time), cell.y_range(), Stroke::new(1.5, look.alert));
                    }
                    let color = if e.stop <= time { look.muted } else { look.text };
                    look::line(&p, pos2(cell.left() + 9.0, cell.top() + 19.0), cell.width() - 14.0, e.title, if live { bold(13.5) } else { plain(13.5) }, color);
                    look::line(&p, pos2(cell.left() + 9.0, cell.top() + 38.0), cell.width() - 14.0, &format!("{} – {}", when(e.start, "%H:%M"), when(e.stop, "%H:%M")), plain(12.0), look.muted);
                    if pointer.is_some_and(|q| cell.contains(q)) {
                        hit = Some(e.start);
                    }
                }
                if !any {
                    p.rect_filled(view, 7.0, look.panel);
                    look::line(&p, pos2(left + 9.0, rect.center().y), view.width() - 20.0, "Nothing is listed", plain(13.0), look.muted);
                }
                if opened(&response) {
                    acts.push(Act::Play { row: r, start: Start::Resume });
                } else if response.clicked() {
                    let id = item.guide_id.to_string();
                    acts.push(Act::Select(r));
                    acts.push(Act::Programme(hit.map(|at| (id, at))));
                }
                response.context_menu(|ui| self.title_menu(ui, r, acts));
            }
        });
        self.list_top = out.state.clamped_offset().y;
        if (from..to).contains(&time) {
            p.circle_filled(pos2(x(time), head.bottom() - 4.0), 3.5, look.alert);
        }
    }
}
