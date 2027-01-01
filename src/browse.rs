//! The window: places at the left, categories, the list, and the video with what a title is about.
use crate::extras;
use crate::finder::About;
use crate::mine::Ask;
use crate::icons::{self, Icon};
use crate::look::{self, Look, bold, plain};
use crate::order::{Only, Sort};
use crate::player_page::Start;
use crate::settings::Page;
use crate::{Act, App, Change, Row, View, data, media, net, now, order, opened, shows, subscription, vlc, when};
use crate::library::{Line, Lock};
pub use crate::library::{left, length};
use data::Section;
use eframe::egui::{self, Align, Key, Layout, Margin, Panel, Rect, Sense, Stroke, StrokeKind, TextEdit, Ui, pos2, vec2};
use std::cell::OnceCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

const COLUMN: f32 = 204.0;
/// The room that the TV guide needs beside the categories, and the width of what is chosen in it
/// while nothing plays.
const GUIDE: f32 = 760.0;
const ASIDE: f32 = 360.0;
const RAIL: f32 = 76.0;
/// How long it takes at most until what was watched shows beside the seasons.
const SEASONS: Duration = Duration::from_secs(1);
const LOGO: egui::Vec2 = vec2(56.0, 36.0);
/// The height of a cover for its width, and the room for its title.
const SHAPE: f32 = 1.5;
const COVER_TEXT: f32 = 50.0;
const GAP: f32 = 12.0;

impl App {
    /// Covers, or else a list.
    pub(crate) fn covers_on(&self) -> bool {
        self.can_have_covers() && !self.settings.film_list
    }

    fn can_have_covers(&self) -> bool {
        match self.view {
            View::All | View::Group(_) | View::Own(_) => matches!(self.section(), Section::Movies | Section::Series),
            View::Favourites => matches!(self.part, Section::Movies | Section::Series),
            View::Next => matches!(self.section(), Section::Movies | Section::Series),
            View::Continue => self.begun != Section::Live,
            View::Show(_) | View::Downloads | View::Recordings => false,
        }
    }

    fn can_have_guide(&self) -> bool {
        match self.view {
            View::All | View::Group(_) | View::Own(_) => self.section() == Section::Live,
            View::Favourites => self.part == Section::Live,
            View::Continue => self.begun == Section::Live,
            _ => false,
        }
    }

    /// Channels with their programmes along the time, or else a list.
    pub(crate) fn guide_on(&self) -> bool {
        // Programmes that were searched for are a list.
        self.settings.guide_view && self.can_have_guide() && self.aired.is_empty()
    }

    pub(crate) fn browse(&mut self, ui: &mut Ui, status: Option<&vlc::Status>) {
        let mut acts = vec![];
        let modal = self.confirm_clear || self.dialog.is_some() || self.asking.is_some() || self.network.is_some() || self.has_question() || self.sync.is_signing();
        // Esc has already left the text field when it gets here, and must not also stop the player.
        let wants = ui.ctx().egui_wants_keyboard_input();
        let typing = std::mem::replace(&mut self.typing, wants) || wants;
        // An open menu takes the keys, and Esc only closes that.
        let menu = egui::Popup::is_any_open(ui.ctx());
        if !(modal || typing || menu) && self.page.is_some() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.page = None;
        }
        if let (false, Some(s)) = (modal || typing || menu, status) {
            self.player_keys(&ui.ctx().clone(), s, false);
        } else if !(modal || typing || menu) && self.page.is_none() {
            self.number_keys(&ui.ctx().clone());
        }
        if !(modal || typing || menu) && self.page.is_none() {
            self.list_keys(ui, &mut acts);
        }
        if !modal && ui.input(|i| i.modifiers.command && i.key_pressed(Key::K)) {
            self.page = None;
            ui.memory_mut(|m| m.request_focus(egui::Id::unique("search")));
        }
        if !modal && ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Extra1) || !typing && !menu && i.key_pressed(Key::Backspace)) {
            if self.page.is_some() {
                self.page = None;
            } else if let View::Show(_) = self.view {
                acts.push(Act::Back);
            }
        }
        let look = self.look;
        ui.add_enabled_ui(!modal, |ui| {
            let bare = egui::Frame::NONE.fill(look.bg);
            Panel::bottom("bottom").frame(bare.inner_margin(Margin::symmetric(14, 0))).show(ui, |ui| self.status_bar(ui));
            Panel::left("rail").resizable(false).exact_size(RAIL).frame(bare).show(ui, |ui| self.rail(ui, &mut acts));
            let guide = self.guide_on() && self.page.is_none();
            // The guide keeps the categories beside it where some hours of programmes still fit.
            let room = ui.available_width();
            self.guide_menu = guide && room - self.side_width(room) - COLUMN < GUIDE;
            if !self.guide_menu {
                let column = Panel::left("groups").resizable(true).default_size(COLUMN).size_range(150.0..=420.0);
                column.frame(bare.inner_margin(Margin { left: 8, right: 8, top: 12, bottom: 4 })).show(ui, |ui| match self.page {
                    Some(page) => self.settings_pages(ui, page),
                    None => self.column(ui, &mut acts),
                });
            }
            // The video and what is below it grow with the window.
            let room = ui.available_width();
            let full = self.side_width(room);
            // Without a picture the guide can have more of it.
            let narrow = guide && self.playing.is_none();
            let width = if narrow { full.min(ASIDE) } else { full };
            let side = Panel::right("side").resizable(false).exact_size(width).frame(egui::Frame::NONE.fill(look.panel)).show(ui, |ui| {
                // In a space of its own, so that nothing in it can widen the panel and move the video.
                let rect = ui.available_rect_before_wrap();
                ui.allocate_rect(rect, Sense::hover());
                let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)));
                if let Some(s) = status.filter(|_| self.playing.is_some()) {
                    self.player_side(ui, s, modal);
                }
                self.about(ui, &mut acts);
            });
            egui::CentralPanel::default().frame(bare.inner_margin(Margin { left: 12, right: 8, top: 12, bottom: 0 })).show(ui, |ui| match self.page {
                Some(page) => self.settings_page(ui, page),
                None => self.middle(ui, &mut acts),
            });
            let edge = side.response.rect;
            let edge = Rect::from_x_y_ranges(edge.left() - 4.0..=edge.left() + 3.0, edge.y_range());
            let sense = if narrow { Sense::hover() } else { Sense::drag() };
            let drag = ui.interact(edge, egui::Id::unique("side edge"), sense);
            let drag = if narrow { drag } else { drag.on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal) };
            if let (true, Some(p)) = (drag.dragged(), drag.interact_pointer_pos()) {
                self.settings.side = ((side.response.rect.right() - p.x) / room).clamp(0.2, 0.8);
            }
            if drag.drag_stopped() {
                self.settings.save();
            }
        });
        acts.into_iter().for_each(|a| self.act(a));
        self.restart_when_ready(ui.ctx());
        self.look_at_episodes(ui.ctx(), modal || self.page.is_some());
        if !modal {
            self.update_toast(ui.ctx());
            self.reminder_toast(ui.ctx());
            self.events_toast(ui.ctx());
            self.install_toast(ui.ctx());
            self.number_toast(ui.ctx());
        }
        if self.confirm_clear {
            egui::Modal::new(egui::Id::unique("clear")).show(ui.ctx(), |ui| {
                ui.label("Clear all watch history for this playlist? You also lose where you stopped in movies and episodes.");
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if look::button(ui, &look, None, "Clear history", true).clicked() {
                        self.act(Act::ClearHistory);
                        self.confirm_clear = false;
                    }
                    self.confirm_clear &= !look::button(ui, &look, None, "Cancel", false).clicked();
                });
            });
        }
        self.series_dialog(ui.ctx());
        self.asking_dialog(ui.ctx());
        self.network_dialog(ui.ctx());
        self.take_installed();
        self.install_dialog(ui.ctx());
        self.recording_dialog(ui.ctx());
        self.plan_dialogs(ui.ctx());
        self.uncover_popups(ui.ctx());
    }

    /// The width of the part with the video.
    fn side_width(&self, room: f32) -> f32 {
        (room * self.settings.side).min(room - 260.0).max(300.0)
    }

    fn list_keys(&mut self, ui: &Ui, acts: &mut Vec<Act>) {
        let press = |k| ui.input(|i| i.key_pressed(k));
        if self.rows.is_empty() {
            return;
        }
        let last = self.rows.len() - 1;
        let at = self.selected;
        let (guide, covers) = (self.guide_on(), self.covers_on());
        let line = if covers { self.columns } else { 1 };
        let to = if press(Key::ArrowDown) {
            Some(at.map_or(0, |r| (r + line).min(last)))
        } else if press(Key::ArrowUp) {
            Some(at.map_or(0, |r| r.saturating_sub(line)))
        } else if covers && press(Key::ArrowRight) {
            Some(at.map_or(0, |r| (r + 1).min(last)))
        } else if covers && press(Key::ArrowLeft) {
            Some(at.map_or(0, |r| r.saturating_sub(1)))
        } else {
            None
        };
        if let Some(row) = to.map(|r| self.row_by_keys(r)) {
            acts.push(Act::Select(row));
            // The heading above the first episode comes on screen too.
            self.scroll_to = Some(if row == 1 && self.row_by_keys(0) == 1 { 0 } else { row });
            // In the guide the next channel is entered at the same time of the day.
            let there = if guide { self.same_time(row) } else { None };
            acts.extend(there.map(|p| Act::Programme(Some(p))));
        }
        if guide && (press(Key::ArrowLeft) || press(Key::ArrowRight)) {
            self.step_programme(press(Key::ArrowRight));
        }
        if let (true, Some(row)) = (press(Key::Enter), at) {
            acts.push(Act::Play { row, start: Start::Resume });
        }
        if press(Key::S) {
            acts.extend(at.and_then(|r| self.pick_at(r)).map(Act::Favourite));
        }
        if press(Key::W) {
            acts.extend(at.and_then(|r| self.item_at(r)).filter(|n| !self.playlist.item(*n).is_live()).map(Act::Next));
        }
    }

    // --- the places at the left ---

    fn rail(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let look = self.look;
        // Within a series, the place it was opened from stays marked.
        let here = self.here();
        let (section, page) = (self.section(), self.page.is_some());
        let browsing = !matches!(here, View::Downloads | View::Recordings) && !page;
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.add_space(8.0);
        let place = |ui: &mut Ui, icon: Icon, name: &str, on: bool, enabled: bool| {
            let (whole, r) = ui.allocate_exact_size(vec2(RAIL, 54.0), if enabled { Sense::click() } else { Sense::hover() });
            let rect = whole.shrink2(vec2(6.0, 0.0));
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, name));
            let p = ui.painter();
            if on || r.hovered() && enabled {
                p.rect_filled(rect, 9.0, if on { look.raised } else { look.hover() });
            }
            let color = if on { look.accent_line } else if enabled { look.muted } else { look.line };
            icons::paint(p, icon, Rect::from_center_size(pos2(rect.center().x, rect.top() + 19.0), vec2(22.0, 22.0)), color);
            let font = if on { bold(11.0) } else { plain(11.0) };
            p.text(pos2(rect.center().x, rect.top() + 42.0), egui::Align2::CENTER_CENTER, name, font, color);
            look::focus_ring(ui, &look, &r);
            r
        };
        for (s, icon, name) in [(Section::Live, Icon::Live, "Live"), (Section::Movies, Icon::Movies, "Movies"), (Section::Series, Icon::Series, "Series")] {
            let any = self.playlist.groups.iter().any(|g| g.count(s) > 0);
            let r = place(ui, icon, name, browsing && s == section, any);
            if s == Section::Series && (!self.news().is_empty() || self.favourite_news()) {
                extras::dot(ui, r.rect.shrink2(vec2(14.0, 2.0)));
            }
            if r.clicked() {
                acts.push(Act::Section(s));
            }
        }
        let y = ui.cursor().top() + 4.0;
        ui.painter().hline(16.0..=RAIL - 16.0, y, Stroke::new(1.0, look.line));
        ui.add_space(8.0);
        let r = place(ui, Icon::Download, "Downloads", !page && here == View::Downloads, true);
        if self.download.is_some() {
            extras::dot(ui, r.rect.shrink2(vec2(14.0, 2.0)));
        }
        if r.clicked() {
            acts.push(Act::Show(View::Downloads));
        }
        let r = place(ui, if self.lib.recorder.running().is_some() { Icon::RecordOn } else { Icon::Record }, "Recordings", !page && here == View::Recordings, true);
        if self.lib.recorder.running().is_some() {
            extras::dot(ui, r.rect.shrink2(vec2(14.0, 2.0)));
        }
        if r.clicked() {
            acts.push(Act::Show(View::Recordings));
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(6.0);
            if place(ui, Icon::Settings, "Settings", page, true).clicked() {
                self.page = if page { None } else { Some(Page::Appearance) };
            }
        });
    }

    fn here(&self) -> View {
        match (&self.view, &self.back) {
            (View::Show(_), Some((view, ..))) => view.clone(),
            (view, _) => view.clone(),
        }
    }

    /// The name of a column, with room for something small at its right.
    pub(crate) fn heading(&self, ui: &mut Ui, text: &str, right: impl FnOnce(&mut Ui)) {
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), Layout::right_to_left(Align::Center), |ui| {
            ui.set_min_size(vec2(ui.available_width(), 32.0));
            right(ui);
            let rect = ui.available_rect_before_wrap();
            look::line(ui.painter(), pos2(rect.left() + 10.0, rect.center().y), rect.width() - 10.0, text, bold(18.0), self.look.text);
        });
        ui.add_space(6.0);
    }

    /// The categories, or what else a place is divided into.
    fn column(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let look = self.look;
        ui.spacing_mut().item_spacing.y = 2.0;
        let height = 34.0;
        let here = self.here();
        if here == View::Downloads {
            self.heading(ui, "Downloads", |_| ());
            look::entry(ui, &look, "All downloads", &look::count(self.rows.len()), true, height);
            return;
        }
        if here == View::Recordings {
            self.heading(ui, "Recordings", |_| ());
            look::entry(ui, &look, "All recordings", &look::count(self.lib.count()), true, height);
            ui.add_space(6.0);
            if look::small_button(ui, &look, "Change folder…").clicked() {
                self.page = Some(Page::Recordings);
            }
            return;
        }
        let section = self.section();
        let edit = self.edit_groups;
        let mut toggle = false;
        self.heading(ui, section.name(), |ui| {
            let hidden = (0..self.playlist.groups.len()).filter(|g| self.playlist.groups[*g].count(section) > 0 && self.hides(*g, section)).count();
            let tip = format!("Hide, show and reorder categories ({hidden} hidden)");
            toggle = look::small_button(ui, &look, if edit { "Done" } else { "Edit" }).on_hover_text(tip).clicked();
        });
        self.edit_groups ^= toggle;
        if self.edit_groups {
            let now = self.lib.order();
            egui::ComboBox::from_id_salt("order").width(ui.available_width()).selected_text(now.name()).show_ui(ui, |ui| {
                for order in order::Order::EVERY {
                    if ui.selectable_label(order == now, order.name()).clicked() {
                        acts.push(Act::Categories(Change::Order(order)));
                    }
                }
            }).response.on_hover_text("Order of the categories. Moving one switches to your own order");
            ui.add_space(4.0);
        }
        self.playlist_choice(ui);
        let loved = self.favourites_in(section);
        // It stays in place when the last one is taken out of it.
        if self.has_favourites(section) || here == View::Favourites {
            let button = look::entry(ui, &look, "Favourites", &look::count(loved), here == View::Favourites, height);
            if section != Section::Live && self.favourite_news() {
                extras::dot(ui, button.rect);
            }
            if button.clicked() {
                acts.push(Act::Show(View::Favourites));
            }
            if section == Section::Live {
                button.context_menu(|ui| {
                    if ui.button("Follow events…").clicked() {
                        acts.push(Act::Ask(Ask::follow("", vec![], String::new())));
                    }
                    self.unfollow_menu(ui, self.follows(), acts);
                });
            }
        }
        if section != Section::Live || self.settings.recent {
            self.begun_entries(ui, section, &here, height, acts);
        }
        let all = ["All channels", "All movies", "All series", "All titles"][section as usize];
        if look::entry(ui, &look, all, &look::count(self.titles(section)), here == View::All, height).clicked() {
            acts.push(Act::Show(View::All));
        }
        for f in self.folders_in(section) {
            let button = look::entry(ui, &look, &f.name, "Yours", here == View::Own(f.name.clone()), height).on_hover_text("Your own category. Right-click a title to add or remove it");
            if button.clicked() {
                acts.push(Act::Show(View::Own(f.name.clone())));
            }
            button.context_menu(|ui| {
                if ui.button("Rename…").clicked() {
                    acts.push(Act::Ask(Ask::Rename(f.name.clone())));
                }
                if ui.button("Delete the category").on_hover_text("The titles stay in the playlist").clicked() {
                    acts.push(Act::RemoveFolder(f.name.clone()));
                }
            });
        }
        self.categories(ui, section, &here, height, acts);
    }

    /// What a right click on a category offers beyond its place.
    fn group_menu(&self, ui: &mut Ui, name: &str, section: Section, acts: &mut Vec<Act>) {
        let locked = self.is_locked(name);
        if ui.button(if locked { "Remove PIN lock" } else { "Lock with a PIN…" }).clicked() {
            acts.push(Act::Lock(name.into()));
        }
        if locked && self.has_pin() && self.unlocked && ui.button("Lock now").clicked() {
            acts.push(Act::LockNow);
        }
        if matches!(section, Section::Live | Section::All) {
            ui.menu_button("Fix wrong guide times", |ui| {
                if let Some(m) = crate::mine::shift_choice(ui, self.shift_of(None, name), Some("Same as in Settings")) {
                    acts.push(Act::Shift(None, name.into(), m));
                }
            });
        }
        if section == Section::Live && ui.button("Follow events…").on_hover_text("Channels with these words in their name are added to your favourites").clicked() {
            acts.push(Act::Ask(Ask::follow("", vec![], name.into())));
        }
        if ui.button("New category…").clicked() {
            acts.push(Act::Ask(Ask::Folder(None)));
        }
    }

    fn unfollow_menu<'a>(&self, ui: &mut Ui, all: impl IntoIterator<Item = &'a crate::store::Follow>, acts: &mut Vec<Act>) {
        for f in all {
            if ui.button(format!("Stop following {}", f.text())).clicked() {
                acts.push(Act::Unfollow(f.clone()));
            }
        }
    }

    /// What is followed, above the favourite channels, or a way to follow what was searched for.
    fn following(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let look = self.look;
        if self.view == View::Favourites && self.part == Section::Live && self.search.trim().is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                for f in self.follows() {
                    if look::small_button(ui, &look, &format!("{}  ×", f.text())).on_hover_text("Channels with all of these words in their name. Click to stop following").clicked() {
                        acts.push(Act::Unfollow(f.clone()));
                    }
                }
                if look::small_button(ui, &look, "Follow events…").on_hover_text("For channels that come and go, such as your team's matches").clicked() {
                    acts.push(Act::Ask(Ask::follow("", vec![], String::new())));
                }
            });
        }
        let typed = crate::store::Follow::new(&self.search, "");
        let here = matches!(self.view, View::All | View::Group(_)) && matches!(self.section(), Section::Live | Section::All);
        if here && typed.is_enough() && !self.follows().contains(&typed) && self.rows.iter().any(|r| matches!(r, Row::Item(n) if self.playlist.item(*n).is_live())) {
            ui.horizontal(|ui| {
                if look::small_button(ui, &look, "Follow these words…").on_hover_text("Channels with these words in their name are added to your favourites, new ones too").clicked() {
                    let group = if let View::Group(name) = &self.view { name.clone() } else { String::new() };
                    acts.push(Act::Ask(Ask::follow(self.search.trim(), vec![], group)));
                }
            });
        }
    }

    /// What was watched in this part, above its categories.
    fn begun_entries(&mut self, ui: &mut Ui, section: Section, here: &View, height: f32, acts: &mut Vec<Act>) {
        let look = self.look;
        let live = section == Section::Live;
        let news = if section == Section::Series { self.news() } else { vec![] };
        let button = look::entry(ui, &look, if live { "Recent channels" } else { "Continue" }, "", *here == View::Continue, height);
        if button.clicked() {
            acts.push(Act::Show(View::Continue));
        }
        if !news.is_empty() {
            self.news_badge(ui, &button, &news);
            let names: Vec<String> = news.iter().map(|(n, p)| format!("{}: {} new", self.playlist.shows[*n].name, p.new)).collect();
            button.on_hover_text(format!("New episodes\n{}", names.join("\n")));
        }
        if !live && *here == View::Continue && self.own_history().next().is_some() {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                self.confirm_clear |= look::small_button(ui, &look, "Clear all history…").clicked();
            });
        }
        let next = if live { 0 } else { self.next_in(section) };
        if (next > 0 || *here == View::Next) && look::entry(ui, &look, "Watch next", &look::count(next), *here == View::Next, height).on_hover_text("Removed when you have watched it").clicked() {
            acts.push(Act::Show(View::Next));
        }
        ui.add_space(6.0);
    }

    fn playlist_choice(&mut self, ui: &mut Ui) {
        if self.settings.accounts.len() < 2 {
            return;
        }
        let mut id = self.account.id.clone();
        egui::ComboBox::from_id_salt("playlist").width(ui.available_width()).truncate().selected_text(self.account.title()).show_ui(ui, |ui| {
            for a in &self.settings.accounts {
                ui.selectable_value(&mut id, a.id.clone(), a.title());
            }
        });
        ui.add_space(4.0);
        if id != self.account.id {
            self.activate(&id, false);
        }
    }

    /// How many titles of a category can be seen. Nothing while it waits for the PIN.
    fn note_of(&self, group: usize, section: Section) -> String {
        Some(self.count_in(group, section)).filter(|n| *n > 0).map_or(String::new(), look::count)
    }

    fn categories(&mut self, ui: &mut Ui, section: Section, here: &View, height: f32, acts: &mut Vec<Act>) {
        let look = self.look;
        let every = (0..self.playlist.groups.len()).filter(|g| self.playlist.groups[*g].count(section) > 0 && (self.edit_groups || !self.hides(*g, section))).count();
        // A few are found by eye.
        if every > 15 {
            ui.add_space(2.0);
            ui.add(TextEdit::singleline(&mut self.group_search).hint_text("Find a category").desired_width(f32::INFINITY).margin(Margin::symmetric(10, 6)));
            ui.add_space(4.0);
        } else {
            self.group_search.clear();
        }
        let words = data::words(&self.group_search);
        // Each with its place among all categories.
        let fits = |g: usize| self.playlist.groups[g].count(section) > 0 && (self.edit_groups || !self.hides(g, section)) && data::has_words(&self.playlist.groups[g].search, &words);
        let shown: Vec<(usize, usize)> = self.groups.iter().copied().enumerate().filter(|(_, g)| fits(*g)).collect();
        if self.edit_groups {
            ui.horizontal(|ui| {
                for (hide, name) in [(true, "Hide all"), (false, "Show all")] {
                    if look::small_button(ui, &look, name).on_hover_text("All categories in the list below. Search first to pick only some, such as one country").clicked() {
                        acts.push(Act::Categories(Change::Hide(shown.iter().map(|(place, _)| *place).collect(), hide)));
                    }
                }
            });
        }
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, height, shown.len(), |ui, range| {
            for at in range {
                let (place, n) = shown[at];
                let g = &self.playlist.groups[n];
                if !self.edit_groups {
                    let on = matches!(here, View::Group(name) if *name == g.name);
                    let button = look::category(ui, &look, &g.name, &self.note_of(n, section), self.lock_of(n, section), on, height);
                    if button.clicked() {
                        acts.push(Act::Show(View::Group(g.name.clone())));
                    }
                    button.context_menu(|ui| {
                        if ui.button("Move to the top").clicked() {
                            acts.push(Act::Categories(Change::Move { from: place, to: 0 }));
                        }
                        if ui.button("Hide").clicked() {
                            acts.push(Act::Categories(Change::Hide(vec![place], true)));
                        }
                        self.group_menu(ui, &g.name, section, acts);
                    });
                    continue;
                }
                ui.allocate_ui_with_layout(vec2(ui.available_width(), height), Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    let mut go = |ui: &mut Ui, on: bool, icon: Icon, tip: &str, to: usize| {
                        if ui.add_enabled_ui(on, |ui| look::icon_button(ui, &look, icon, tip, false, 26.0)).inner.clicked() {
                            acts.push(Act::Categories(Change::Move { from: place, to }));
                        }
                    };
                    // A step goes past the next one on screen. Others may lie between them.
                    let beside = |n: usize| shown.get(n).map_or(place, |s| s.0);
                    go(ui, at + 1 < shown.len(), Icon::Down, "Move down", beside(at + 1));
                    go(ui, at > 0, Icon::Up, "Move up", beside(at.wrapping_sub(1)));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let mut on = !self.hides(n, section);
                        let r = ui.add(egui::Checkbox::new(&mut on, &g.name)).on_hover_text("Show this category. Right-click to move it to the top");
                        if r.changed() {
                            acts.push(Act::Categories(Change::Hide(vec![place], !on)));
                        }
                        r.context_menu(|ui| {
                            if ui.button("Move to the top").clicked() {
                                acts.push(Act::Categories(Change::Move { from: place, to: 0 }));
                            }
                        });
                    });
                });
            }
        });
    }

    /// All categories in a menu, for the TV guide, which needs the room.
    fn category_menu(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let look = self.look;
        let name = match &self.view {
            View::Group(name) | View::Own(name) => name.clone(),
            View::Favourites => "Favourite channels".into(),
            View::Continue => "Recent channels".into(),
            _ => "All channels".into(),
        };
        let text = if name.chars().count() > 22 { name.chars().take(21).chain(['…']).collect() } else { name };
        let button = look::button(ui, &look, Some(Icon::Down), &text, false);
        egui::Popup::menu(&button).width(250.0).close_behavior(egui::PopupCloseBehavior::CloseOnClick).show(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let shown: Vec<usize> = self.groups.iter().copied().filter(|g| self.playlist.groups[*g].count(Section::Live) > 0 && !self.hides(*g, Section::Live)).collect();
            if self.settings.recent && look::entry(ui, &look, "Recent channels", "", self.view == View::Continue, 32.0).clicked() {
                acts.push(Act::Show(View::Continue));
            }
            let own = self.folders_in(Section::Live);
            egui::ScrollArea::vertical().max_height(420.0).show_rows(ui, 32.0, shown.len() + 2 + own.len(), |ui, range| {
                for n in range {
                    let (name, count, view, lock) = match n {
                        0 => ("All channels", look::count(self.titles(Section::Live)), View::All, Lock::None),
                        1 => ("Favourite channels", look::count(self.favourites_in(Section::Live)), View::Favourites, Lock::None),
                        n if n - 2 < own.len() => {
                            let f = own[n - 2];
                            (f.name.as_str(), "Yours".into(), View::Own(f.name.clone()), Lock::None)
                        }
                        n => {
                            let at = shown[n - 2 - own.len()];
                            let g = &self.playlist.groups[at];
                            (g.name.as_str(), self.note_of(at, Section::Live), View::Group(g.name.clone()), self.lock_of(at, Section::Live))
                        }
                    };
                    if look::category(ui, &look, name, &count, lock, self.view == view, 32.0).clicked() {
                        acts.push(Act::Show(view));
                    }
                }
            });
        });
    }

    // --- the middle ---

    fn middle(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        ui.spacing_mut().item_spacing.y = 6.0;
        self.toolbar(ui, acts);
        if let View::Show(n) = self.view {
            self.show_header(ui, n, acts);
        }
        self.elsewhere(ui, acts);
        self.following(ui, acts);
        if self.view == View::Downloads {
            self.running_download(ui);
        }
        if self.view == View::Recordings {
            self.running_recording(ui, acts);
        }
        if self.rows.is_empty() {
            self.nothing(ui);
        } else if self.guide_on() {
            self.timeline(ui, acts);
        } else if self.covers_on() {
            self.covers(ui, acts);
        } else if let View::Show(n) = self.view {
            self.episodes(ui, n, acts);
        } else {
            let look = self.look;
            self.list(ui, &look, false, acts);
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let look = self.look;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if self.guide_menu {
                self.category_menu(ui, acts);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let choice = |ui: &mut Ui, choices: [(Icon, &str, bool, Act); 2], acts: &mut Vec<Act>| {
                    egui::Frame::NONE.stroke(Stroke::new(1.0, look.line)).corner_radius(8).inner_margin(2).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (icon, name, on, act) in choices {
                            if look::icon_button(ui, &look, icon, name, on, 32.0).clicked() {
                                acts.push(act);
                            }
                        }
                    });
                };
                if self.can_have_guide() {
                    let on = self.settings.guide_view;
                    choice(ui, [(Icon::Guide, "TV guide", on, Act::GuideView(true)), (Icon::List, "List", !on, Act::GuideView(false))], acts);
                } else if self.can_have_covers() {
                    let on = !self.settings.film_list;
                    choice(ui, [(Icon::Covers, "Covers", on, Act::FilmList(false)), (Icon::List, "List", !on, Act::FilmList(true))], acts);
                }
                if self.guide_on() {
                    self.timeline_buttons(ui);
                } else if self.sortable() {
                    self.sort_menu(ui, acts);
                }
                self.search_field(ui, acts);
            });
        });
    }

    fn search_field(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let look = self.look;
        let id = egui::Id::unique("search");
        let n = if self.search.trim().is_empty() { self.count() } else { 0 };
        let one = match (&self.view, self.section()) {
            (View::Show(_), _) => "episode",
            (View::All | View::Group(_) | View::Own(_), Section::Live) => "channel",
            (View::All | View::Group(_) | View::Own(_), Section::Movies) => "movie",
            (View::All | View::Group(_) | View::Own(_), Section::Series) => "series",
            _ => "title",
        };
        let hint = if n > 0 { format!("Search {}", look::counted(n, one)) } else { "Search".into() };
        let field = TextEdit::singleline(&mut self.search).id(id).hint_text(hint).desired_width(ui.available_width()).margin(Margin { left: 38, right: 34, top: 9, bottom: 9 });
        let field = ui.add(field);
        let rect = field.rect;
        ui.painter().rect_stroke(rect, 8.0, Stroke::new(1.0, if field.has_focus() { look.accent_line } else { look.line }), StrokeKind::Inside);
        icons::paint(ui.painter(), Icon::Search, Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(18.0, 18.0)), look.muted);
        let mut changed = field.changed();
        if !self.search.is_empty() {
            let at = Rect::from_center_size(pos2(rect.right() - 18.0, rect.center().y), vec2(26.0, 26.0));
            let clear = ui.interact(at, id.with("clear"), Sense::click()).on_hover_text("Clear the search");
            icons::paint(ui.painter(), Icon::Close, at.shrink(5.0), if clear.hovered() { look.text } else { look.muted });
            if clear.clicked() {
                self.search.clear();
                changed = true;
            }
        } else if rect.width() > 260.0 && !field.has_focus() {
            look::line_end(ui.painter(), pos2(rect.right() - 12.0, rect.center().y), "Ctrl+K", plain(12.0), look.muted);
        }
        if changed {
            self.scroll_to = Some(0);
            self.programme = None;
            self.update_rows();
        }
        if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !self.rows.is_empty() {
            acts.push(Act::Select(self.row_by_keys(0)));
        }
    }

    fn sort_menu(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let look = self.look;
        if self.view == View::Favourites {
            let now = self.settings.loved;
            let button = if ui.available_width() > 330.0 { look::button(ui, &look, Some(Icon::Sort), now.name(), false) } else { look::icon_button(ui, &look, Icon::Sort, now.name(), false, 36.0) };
            egui::Popup::menu(&button).align(egui::RectAlign::BOTTOM_END).width(210.0).show(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for how in order::Loved::EVERY {
                    let line = look::entry(ui, &look, how.name(), "", how == now, 30.0);
                    let line = if how.news_first() { line.on_hover_text("Finished series come first when they get a new episode") } else { line };
                    if line.clicked() {
                        acts.push(Act::SortLoved(how));
                    }
                }
            });
            return;
        }
        let (now, down) = (self.settings.sort, self.settings.descending);
        let name = |s: Sort| s.name();
        let text = if self.only == Only::Everything { name(now).to_string() } else { format!("{}, {}", name(now), self.only.name().to_lowercase()) };
        // Only the icon where there is little room.
        let button = if ui.available_width() > 330.0 { look::button(ui, &look, Some(Icon::Sort), &text, false) } else { look::icon_button(ui, &look, Icon::Sort, &text, false, 36.0) };
        let menu = egui::Popup::menu(&button).align(egui::RectAlign::BOTTOM_END).width(210.0).close_behavior(egui::PopupCloseBehavior::CloseOnClick);
        menu.show(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let title = |ui: &mut Ui, text: &str| {
                ui.add_space(4.0);
                ui.weak(text);
            };
            title(ui, "Sort by");
            for s in Sort::EVERY {
                let on = s != Sort::Added || self.numbered;
                let line = ui.add_enabled_ui(on, |ui| look::entry(ui, &look, name(s), "", s == now, 30.0)).inner;
                let line = line.on_disabled_hover_text("This playlist doesn't say when titles were added");
                let line = match s {
                    Sort::Added => line.on_hover_text("Based on your provider's title numbers"),
                    Sort::Year => line.on_hover_text("If the title has a year, as in \"Film (2024)\""),
                    _ => line,
                };
                if line.clicked() {
                    acts.push(Act::Sort(s, s.usually_down()));
                }
            }
            title(ui, "Direction");
            for (n, text) in now.directions().into_iter().enumerate() {
                if look::entry(ui, &look, text, "", down == (n == 1), 30.0).clicked() {
                    acts.push(Act::Sort(now, n == 1));
                }
            }
            title(ui, "Show");
            for o in Only::EVERY {
                if look::entry(ui, &look, o.name(), "", o == self.only, 30.0).clicked() {
                    acts.push(Act::Only(o));
                }
            }
        });
    }

    /// Below the search: how to look in the whole playlist instead.
    fn elsewhere(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let whole = self.view == View::All && self.section() == Section::All;
        let look = self.look;
        // Far down when many channels have that name.
        if let Some(row) = self.rows.iter().position(|r| matches!(r, Row::Aired(_))).filter(|r| *r > 8) {
            ui.horizontal(|ui| {
                if look::small_button(ui, &look, &look::counted(self.aired.len(), "TV programme")).on_hover_text("Goes to what is on and what comes").clicked() {
                    acts.push(Act::Select(row));
                    self.jump = Some(row - 1);
                }
            });
        }
        if self.search.trim().is_empty() || whole || !matches!(self.view, View::All | View::Group(_) | View::Own(_)) {
            return;
        }
        ui.horizontal(|ui| {
            ui.weak(match self.count() {
                0 => "Nothing found here.".to_string(),
                n => format!("{} found here.", look::count(n)),
            });
            if look::small_button(ui, &look, "Search everywhere").clicked() {
                acts.push(Act::Section(Section::All));
            }
        });
    }

    fn nothing(&self, ui: &mut Ui) {
        let text = match &self.view {
            _ if self.loading[0] && self.playlist.len() == 0 => "Loading the playlist…",
            _ if self.settings.accounts.is_empty() => "Add a playlist in Settings to start.",
            _ if !self.search.trim().is_empty() => "",
            _ if self.only != Only::Everything => "Nothing matches this filter.",
            View::Favourites if self.part == Section::Live && !self.follows().is_empty() => "Nothing with the words you follow right now.",
            View::Favourites => "No favourites yet. Click the star beside a title, or press S.",
            View::Continue if self.begun == Section::Live => "Channels you watch appear here.",
            View::Continue => "What you watch appears here.",
            View::Next => "Nothing here yet. Right-click a movie or an episode to add it.",
            View::Show(n) if self.lib.unknown(*n).is_some() => match &self.fetching {
                Some((name, true)) if *name == self.playlist.shows[*n].name => "Loading the episodes…",
                _ => "The episodes couldn't be loaded. Open the series again to retry.",
            },
            View::Downloads => "No downloads yet. Choose a movie or an episode and press Download.",
            View::Recordings => "No recordings yet. Right-click a channel or a programme and choose Record.",
            View::Own(_) => "Nothing here yet. Right-click a title to add it to this category.",
            View::Group(name) if self.is_shut(name) => "This category is locked. Click it and enter the PIN.",
            _ => "There is nothing in this category.",
        };
        ui.add_space(16.0);
        ui.horizontal_wrapped(|ui| ui.weak(text));
    }

    /// The name of the open series, and what it is about.
    fn show_header(&mut self, ui: &mut Ui, n: usize, acts: &mut Vec<Act>) {
        let look = self.look;
        let show = &self.playlist.shows[n];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if look::icon_button(ui, &look, Icon::Left, "Back. Also Backspace, or the back button of the mouse", false, 32.0).clicked() {
                acts.push(Act::Back);
            }
            let star = self.is_favourite(Row::Show(n));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if look::icon_button(ui, &look, if star { Icon::StarFull } else { Icon::Star }, "The whole series as a favourite", star, 32.0).clicked() {
                    acts.push(Act::Favourite(Row::Show(n)));
                }
                let rect = ui.available_rect_before_wrap();
                look::line(ui.painter(), pos2(rect.left(), rect.center().y), rect.width(), &show.name, bold(20.0), look.text);
            });
        });
        let plot = self.info_of(Row::Show(n)).map(|i| i.plot.clone()).unwrap_or_default();
        if !plot.is_empty() {
            let g = ui.painter().layout_job(look::cut(&plot, plain(13.5), look.muted, ui.available_width() - 16.0, 2));
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
            ui.painter().galley(rect.min + vec2(8.0, 0.0), g, look.muted);
        }
    }

    /// The episodes of a series, all seasons below each other, with the seasons beside them to go to.
    fn episodes(&mut self, ui: &mut Ui, n: usize, acts: &mut Vec<Act>) {
        let look = self.look;
        if self.seasons_at.is_none_or(|t| t.elapsed() > SEASONS) {
            (self.seasons, self.seasons_at) = (self.progress_by_season(n), Some(Instant::now()));
        }
        if self.seasons.len() < 2 {
            return self.list(ui, &look, false, acts);
        }
        let news = self.seasons_with_news(n);
        let here = self.season;
        let room = ui.available_rect_before_wrap();
        if room.width() < 520.0 {
            // No room beside the episodes: only the numbers, above them.
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                ui.add_space(8.0);
                ui.weak("Season");
                for (s, _) in &self.seasons {
                    let name = if *s == 0 { "Specials".to_string() } else { s.to_string() };
                    let button = look::chip(ui, &look, &name, here == Some(*s));
                    if news.contains(s) {
                        extras::dot(ui, button.rect);
                    }
                    if button.clicked() {
                        acts.push(Act::Season(*s));
                    }
                }
            });
            return self.list(ui, &look, false, acts);
        }
        let at = room.left() + 164.0;
        let part = |ui: &mut Ui, rect: Rect| ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)));
        let side = &mut part(ui, Rect::from_min_max(room.min, pos2(at - 8.0, room.bottom())));
        side.spacing_mut().item_spacing.y = 2.0;
        let moved = std::mem::take(&mut self.season_moved);
        egui::ScrollArea::vertical().id_salt(("seasons", n)).auto_shrink(false).show(side, |ui| {
            for (s, p) in &self.seasons {
                let note = if p.done == p.all { "Watched".into() } else if p.done > 0 { format!("{} of {}", p.done, p.all) } else { p.all.to_string() };
                let on = here == Some(*s);
                let button = look::entry(ui, &look, &shows::season_name(*s), &note, on, 32.0);
                if news.contains(s) {
                    extras::dot(ui, button.rect);
                }
                if on && moved {
                    button.scroll_to_me(None);
                }
                if button.clicked() {
                    acts.push(Act::Season(*s));
                }
            }
        });
        ui.painter().vline(at - 2.0, room.y_range(), Stroke::new(1.0, look.line));
        let list = &mut part(ui, Rect::from_min_max(pos2(at + 4.0, room.top()), room.max));
        self.list(list, &look, false, acts);
        ui.allocate_rect(room, Sense::hover());
    }

    // --- the list ---

    /// What a row says, with what the TV guide and the provider tell about it.
    fn line_of(&mut self, r: usize, time: i64, seen: &OnceCell<HashMap<String, bool>>, new: &[usize]) -> Line {
        let row = self.rows[r];
        let mut line = self.line(r, || seen.get_or_init(|| self.opened_keys()), new);
        line.playing = self.playing.as_ref().is_some_and(|p| p.key == self.key_of(row));
        let text = |s: &str| Some(s).filter(|s| !s.is_empty()).map(Arc::from);
        match row {
            Row::Item(n) if self.playlist.item(n).is_live() => {
                if self.can_have_guide() {
                    line.number = look::count(r + 1);
                }
                line.text = None;
                if let Some(p) = self.lib.tune(&self.guide, n).on_now(time) {
                    (line.sub, line.end, line.part) = (p.title.into(), when(p.stop, "%H:%M"), Some(p.part(time)));
                    line.text = self.texts.get(&self.guide, p.text);
                }
            }
            Row::Item(_) => {
                if let View::Show(show) = self.view {
                    let info = self.info_of(Row::Show(show));
                    let known = info.as_ref().and_then(|i| i.episodes.get(&crate::info::number(&self.key_of(row))?));
                    if let Some(e) = known {
                        line.text = text(&e.plot);
                        if line.end.is_empty() && e.length > 0 {
                            line.end = length(e.length);
                        }
                        if !line.number.is_empty() && !e.name.is_empty() {
                            line.title = e.name.clone();
                        }
                    }
                } else if let Some(i) = self.info_of(row) {
                    line.text = text(&i.plot).or(line.text);
                }
            }
            // Under Continue it says where the series goes on.
            Row::Show(_) if self.view != View::Continue => {
                if let Some(i) = self.info_of(row) {
                    line.text = text(&i.plot).or(line.text);
                }
            }
            Row::Aired(n) => {
                let f = &self.lib.aired[n];
                let on = f.start <= time && time < f.stop;
                line.playing &= on;
                let about = self.lib.tune(&self.guide, f.item).starting(f.start).and_then(|p| p.text);
                line.text = self.texts.get(&self.guide, about);
            }
            _ => {}
        }
        line
    }

    /// The rows of the list. `full` is the narrow one over the picture in full screen.
    pub(crate) fn list(&mut self, ui: &mut Ui, look: &Look, full: bool, acts: &mut Vec<Act>) {
        // Episodes without a description need no room for one.
        let bare = matches!(self.view.clone(), View::Show(n) if self.info_of(Row::Show(n)).is_none_or(|i| i.episodes.values().all(|e| e.plot.is_empty())));
        let compact = (self.settings.compact || bare) && !full;
        let height = if compact { 42.0 } else { 66.0 };
        ui.spacing_mut().item_spacing.y = if compact { 1.0 } else { 3.0 };
        let step = height + ui.spacing().item_spacing.y;
        let seen = OnceCell::new();
        let (new, mut on_screen) = (self.new_items(), vec![]);
        let time = now();
        let mut area = egui::ScrollArea::vertical().auto_shrink(false).id_salt(if full { "over" } else { "list" });
        if let Some(row) = self.scroll_to.take() {
            let (top, line) = (self.list_top, row as f32 * step);
            // Move only as far as needed to show the whole row.
            area = area.vertical_scroll_offset(if row == 0 { 0.0 } else { top.min(line).max(line + height - ui.available_height()) });
        }
        let resized = matches!(self.view, View::Show(_)) && !full && self.list_step > 0.0 && self.list_step != step;
        let jump = self.jump.take().filter(|_| !full);
        if let Some(row) = jump {
            area = area.vertical_scroll_offset(row as f32 * step);
        } else if resized {
            // The descriptions came: the same episodes stay in view.
            area = area.vertical_scroll_offset(self.list_top / self.list_step * step);
        }
        if !full {
            self.list_step = step;
        }
        let out = area.show_rows(ui, height, self.rows.len(), |ui, range| {
            for r in range {
                if self.rows[r].is_heading() {
                    let name = self.line(r, || seen.get_or_init(|| self.opened_keys()), &new).title;
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width() - 4.0, height), Sense::hover());
                    let y = rect.bottom() - 16.0;
                    let end = rect.left() + 8.0 + look::line(ui.painter(), pos2(rect.left() + 8.0, y), rect.width() - 16.0, &name, bold(16.0), look.accent_line);
                    ui.painter().hline(end + 12.0..=rect.right() - 12.0, y, Stroke::new(1.0, look.line));
                    continue;
                }
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width() - 4.0, height), Sense::click());
                if let Row::Item(n) = self.rows[r]
                    && ui.clip_rect().contains(rect.center())
                {
                    on_screen.push(n);
                }
                let line = self.line_of(r, time, &seen, &new);
                let on = self.selected == Some(r);
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, [line.title.as_str(), &line.sub, &line.end].join(" ")));
                let star = self.paint_line(ui, look, rect, &line, r, on, response.hovered(), compact);
                if star {
                    acts.extend(self.pick_at(r).map(Act::Favourite));
                } else if opened(&response) {
                    acts.push(Act::Play { row: r, start: Start::Resume });
                } else if response.clicked() {
                    acts.push(Act::Select(r));
                }
                if !full {
                    response.context_menu(|ui| self.title_menu(ui, r, acts));
                }
            }
        });
        self.list_top = out.state.clamped_offset().y;
        self.extras.on_screen = on_screen;
        if matches!(self.view, View::Show(_)) {
            self.follow_season(step, jump.is_some());
        }
    }

    /// Finds the season at the top of the list. One that was chosen stays so until the list moves,
    /// because the last seasons may be too short to come to the top.
    fn follow_season(&mut self, step: f32, jumped: bool) {
        if jumped && self.season_at.is_some() {
            self.season_at = Some(self.list_top);
        }
        if self.season_at.is_some_and(|at| (at - self.list_top).abs() < 1.0) {
            return;
        }
        self.season_at = None;
        let top = ((self.list_top / step + 0.5) as usize).min(self.rows.len().saturating_sub(1));
        let season = self.rows[..=top].iter().rev().find_map(|r| if let Row::Season(s) = r { Some(*s) } else { None });
        if season != self.season {
            (self.season, self.season_moved) = (season, true);
            self.ctx.request_repaint();
        }
    }

    /// Draws a row. True if its star was clicked.
    #[allow(clippy::too_many_arguments)]
    fn paint_line(&mut self, ui: &mut Ui, look: &Look, rect: Rect, line: &Line, r: usize, on: bool, hovered: bool, compact: bool) -> bool {
        let p = ui.painter().clone();
        if on {
            p.rect(rect.shrink(1.0), 9.0, look.raised, Stroke::new(2.0, look.accent_line), StrokeKind::Inside);
        } else if hovered {
            p.rect_filled(rect, 9.0, look.hover());
        }
        let mid = rect.center().y;
        let mut x = rect.left() + 8.0;
        if !line.number.is_empty() || line.logo.is_none() {
            let end = x + 34.0;
            if line.playing {
                icons::paint(&p, Icon::Play, Rect::from_center_size(pos2(end - 6.0, mid), vec2(15.0, 15.0)), look.accent_line);
            } else {
                let size = if line.number.len() > 5 { 11.0 } else { 13.0 };
                look::line_end(&p, pos2(end, mid), &line.number, plain(size), look.muted);
            }
            x = end + 12.0;
        }
        if let Some(logo) = &line.logo {
            let size = if compact { vec2(46.0, 30.0) } else { LOGO };
            let at = Rect::from_min_size(pos2(x, mid - size.y / 2.0), size);
            let (rows, found, list) = (&self.lib.rows, &self.lib.found, &self.lib.playlist);
            self.images.paint(ui, look, at, logo, &line.title, || match rows[r] {
                Row::Show(n) => About::show(&list.shows[n].name),
                Row::Item(n) => About::of(list, n),
                Row::Aired(_) => None,
                _ => About::of(list, found.get(r).copied().flatten()?),
            });
            x = at.right() + 12.0;
        }
        let mut right = rect.right() - 12.0;
        let mut clicked = false;
        if let Some(star) = line.star.filter(|_| rect.width() > 400.0) {
            let at = Rect::from_center_size(pos2(right - 9.0, mid), vec2(30.0, 34.0));
            let r = ui.interact(at, ui.scope_id().with(("star", r)), Sense::click()).on_hover_text("Favourite");
            let color = if star { look.accent_line } else if r.hovered() { look.text } else { look.muted };
            if star || r.hovered() || hovered || on {
                icons::paint(&p, if star { Icon::StarFull } else { Icon::Star }, Rect::from_center_size(at.center(), vec2(17.0, 17.0)), color);
            }
            clicked = r.clicked();
            right -= 32.0;
        }
        let text = line.text.as_deref().filter(|t| !t.is_empty() && !compact);
        let y = match (compact, text.is_some(), line.part.is_some()) {
            (true, _, true) => mid - 4.0,
            (false, true, true) => rect.top() + 18.0,
            (false, true, false) => mid - 10.0,
            (false, false, true) => mid - 5.0,
            _ => mid,
        };
        // Where there is a number, the mark of what is playing takes its place.
        let playing = line.playing && line.number.is_empty() && line.logo.is_some();
        let end = if playing { "Playing" } else { &line.end };
        let color = if playing { look.accent_line } else if line.new { look.alert } else { look.muted };
        let taken = if end.is_empty() { 0.0 } else { look::line_end(&p, pos2(right, y), end, plain(12.5), color) + 12.0 };
        let taken = if line.done && !playing { extras::tick(&p, pos2(right - taken - 8.0, y), 7.5); taken + 24.0 } else { taken };
        // What has been on can be watched again.
        let taken = if line.keeps {
            icons::paint(&p, Icon::Again, Rect::from_center_size(pos2(right - taken - 7.0, y), vec2(15.0, 15.0)), look.muted);
            taken + 24.0
        } else { taken };
        let room = right - taken - x;
        let size = if compact { 14.0 } else { 14.5 };
        let share = if line.sub.is_empty() { 1.0 } else { 0.55 };
        let wide = look::line(&p, pos2(x, y), room * share, &line.title, bold(size), look.text);
        if !line.sub.is_empty() {
            // The programmes stand below each other where the names allow it.
            let at = (wide + 12.0).max((room * 0.28).min(120.0));
            look::line(&p, pos2(x + at, y), room - at, &line.sub, plain(size), look.text);
        }
        if let Some(t) = text {
            look::line(&p, pos2(x, y + 20.0), right - x, t, plain(13.0), look.muted);
        }
        if let Some(part) = line.part {
            let at = if compact { rect.bottom() - 9.0 } else if text.is_some() { y + 35.0 } else { y + 17.0 };
            let color = if line.playing || on { look.accent_line } else { look.muted };
            look::progress(&p, Rect::from_min_max(pos2(x, at), pos2(right, at + 3.0)), part, color, look.line);
        }
        clicked
    }

    fn covers(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let look = self.look;
        let room = ui.available_width() - 14.0;
        self.columns = (((room + GAP) / (132.0 + GAP)) as usize).max(2);
        let columns = self.columns;
        let width = ((room - GAP * (columns - 1) as f32) / columns as f32).floor();
        let cover = vec2(width, (width * SHAPE).floor());
        let cell = cover + vec2(0.0, COVER_TEXT);
        ui.spacing_mut().item_spacing = vec2(GAP, 6.0);
        let step = cell.y + 6.0;
        let seen = OnceCell::new();
        let (new, mut on_screen) = (self.new_items(), vec![]);
        let mut area = egui::ScrollArea::vertical().auto_shrink(false).id_salt("covers");
        if let Some(row) = self.scroll_to.take() {
            let line = (row / columns) as f32 * step;
            area = area.vertical_scroll_offset(if row < columns { 0.0 } else { self.list_top.min(line).max(line + cell.y - ui.available_height()) });
        }
        let time = now();
        let out = area.show_rows(ui, cell.y, self.rows.len().div_ceil(columns), |ui, lines| {
            for line in lines {
                ui.horizontal(|ui| {
                    for r in line * columns..((line + 1) * columns).min(self.rows.len()) {
                        let (rect, response) = ui.allocate_exact_size(cell, Sense::click());
                        if let Row::Item(n) = self.rows[r]
                            && ui.clip_rect().contains(rect.center())
                        {
                            on_screen.push(n);
                        }
                        let what = self.line_of(r, time, &seen, &new);
                        let on = self.selected == Some(r);
                        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &what.title));
                        let at = Rect::from_min_size(rect.min, cover).shrink(3.0);
                        let (rows, found, list) = (&self.lib.rows, &self.lib.found, &self.lib.playlist);
                        self.images.paint(ui, &look, at, what.logo.as_deref().unwrap_or(""), &what.title, || match rows[r] {
                            Row::Show(n) => About::show(&list.shows[n].name),
                            Row::Item(n) => About::of(list, n),
                            _ => About::of(list, found.get(r).copied().flatten()?),
                        });
                        let p = ui.painter();
                        if on || response.hovered() {
                            let color = if on { look.accent_line } else { look.muted };
                            p.rect_stroke(at.expand(if on { 3.0 } else { 1.0 }), 8.0, Stroke::new(if on { 2.0 } else { 1.0 }, color), StrokeKind::Inside);
                        }
                        if what.star == Some(true) {
                            let c = at.right_top() + vec2(-15.0, 15.0);
                            p.circle_filled(c, 12.0, look.bg);
                            icons::paint(p, Icon::StarFull, Rect::from_center_size(c, vec2(15.0, 15.0)), look.accent_line);
                        }
                        if what.done {
                            extras::tick(p, at.left_top() + vec2(15.0, 15.0), 10.0);
                        } else if !what.badge.is_empty() {
                            extras::label(p, at.left_top() + vec2(5.0, 6.0), &what.badge, what.new);
                        }
                        let top = rect.top() + cover.y;
                        if let Some(part) = what.part {
                            look::progress(p, Rect::from_min_size(pos2(at.left(), top + 2.0), vec2(at.width(), 3.0)), part, look.accent_line, look.line);
                        }
                        let year = order::year(&what.title);
                        let name = year.map_or(what.title.as_str(), |y| data::without_year(&what.title, y));
                        let note = if !what.end.is_empty() { what.end.clone() } else { year.map(|y| y.to_string()).unwrap_or_default() };
                        let note = if self.view == View::Next || self.view == View::Continue && matches!(self.rows[r], Row::Show(_)) { [what.sub.clone(), note].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("  ·  ") } else { note };
                        let playing = if what.playing { "Playing" } else { &note };
                        look::line(p, pos2(at.left(), top + 17.0), at.width(), name, bold(13.0), look.text);
                        look::line(p, pos2(at.left(), top + 34.0), at.width(), playing, plain(12.0), if what.playing { look.accent_line } else if what.new { look.alert } else { look.muted });
                        if opened(&response) {
                            acts.push(Act::Play { row: r, start: Start::Resume });
                        } else if response.clicked() {
                            acts.push(Act::Select(r));
                        }
                        response.context_menu(|ui| self.title_menu(ui, r, acts));
                    }
                });
            }
        });
        self.list_top = out.state.clamped_offset().y;
        self.extras.on_screen = on_screen;
    }

    /// What a right click on a title offers.
    pub(crate) fn title_menu(&self, ui: &mut Ui, r: usize, acts: &mut Vec<Act>) {
        let Some(row) = self.rows.get(r).copied() else { return };
        if let Row::Show(n) = row {
            if let Some((next, _)) = self.going.get(&n).filter(|_| self.view == View::Continue) {
                let name = self.playlist.place(*next).map_or("Play".to_string(), |p| format!("Play {}", shows::place_text(p.season, p.number)));
                if ui.button(name).clicked() {
                    acts.push(Act::PlayItem(*next, Start::Resume));
                }
            }
            if ui.button("Show the episodes").clicked() {
                acts.push(Act::Open(n));
            }
        } else if (self.item_at(r).is_some() || matches!(row, Row::File(_))) && ui.button("Play").clicked() {
            acts.push(Act::Play { row: r, start: Start::Resume });
        }
        if let Some(name) = self.other_player().filter(|_| self.item_at(r).is_some() || matches!(row, Row::File(_) | Row::Rec(_)))
            && ui.button(format!("Play in {name}")).on_hover_text("It won't be in your watch history").clicked()
        {
            acts.push(Act::Outside(r));
        }
        if let Some(pick) = self.pick_at(r) {
            let of = if matches!(pick, Row::Show(_)) && !matches!(row, Row::Show(_)) { "the series " } else { "" };
            let name = if self.is_favourite(pick) { format!("Remove {of}from favourites") } else { format!("Add {of}to favourites") };
            if ui.button(name).clicked() {
                acts.push(Act::Favourite(pick));
            }
        }
        if let Some(n) = self.item_at(r).filter(|n| !self.playlist.item(*n).is_live())
            && ui.button(if self.is_next(n) { "Remove from Watch next" } else { "Add to Watch next" }).on_hover_text("Removed when you have watched it").clicked()
        {
            acts.push(Act::Next(n));
        }
        if let Some(n) = self.item_at(r).filter(|n| self.playlist.item(*n).is_live()) {
            self.unfollow_menu(ui, self.follows_of(n), acts);
            if ui.button("Follow events like this…").on_hover_text("For channels that come and go, such as your team's matches").clicked() {
                let group = self.playlist.groups[self.playlist.item(n).group].name.clone();
                acts.push(Act::Ask(Ask::follow("", self.words_of(n), group)));
            }
        }
        if self.can_move(r) {
            for (on, name, to) in [(r > 0, "Move to the top", 0), (r > 0, "Move up", r.saturating_sub(1)), (self.can_move(r + 1), "Move down", r + 1)] {
                if ui.add_enabled(on, egui::Button::new(name)).clicked() {
                    acts.push(Act::MoveFavourite { row: r, to });
                }
            }
        }
        if let Some(p) = self.plan_of(row) {
            return self.plan_menu(ui, p, acts);
        }
        if let Some(r) = self.recording_of(row) {
            self.recording_menu(ui, &r, acts);
        }
        if let Row::File(n) = row {
            if ui.button("Show in its folder").clicked() {
                show_in_folder(&self.downloads.files[n].path);
            }
            return;
        }
        self.watched_menu(ui, row, self.item_at(r), acts);
        if let Some(n) = self.item_at(r).filter(|n| self.playlist.item(*n).is_live()) {
            self.record_menu(ui, n, acts);
        }
        self.channel_menu(ui, self.item_at(r).map_or(row, Row::Item), acts);
        if let Row::Show(n) = row {
            self.naming_menu(ui, n, acts);
        }
        if self.view == View::Continue && !matches!(row, Row::Item(_)) && ui.button("Remove from Continue").on_hover_text("Keeps the place where you stopped. It comes back when you watch it again").clicked() {
            acts.push(Act::Leave(self.key_of(row)));
        }
        // Also from the ordinary lists, where the watched part is shown.
        let key = if let Row::Show(_) = row { None } else { Some(self.key_of(row)) };
        if let Some(e) = key.and_then(|k| self.history.get(&k)).filter(|e| !e.marked()) {
            let tip = "Also deletes the place where you stopped";
            if ui.button("Remove from history").on_hover_text(tip).clicked() {
                acts.push(Act::Forget(e.key.clone()));
            }
        }
    }

    // --- the bottom ---

    /// "34 %, 2:10 left, can be watched now"
    fn download_text(&self, d: &net::Download) -> (f32, String) {
        let p = d.progress();
        let ready = match self.download_wait() {
            _ if self.position_of(&d.key).is_some() => String::new(),
            Some(0.0) => ", can be watched now".into(),
            Some(s) => format!(", can be watched in {}", media::minutes(s)),
            None if p.length == media::Length::AtEnd => ", can be watched when complete".into(),
            None => String::new(),
        };
        let done = if p.total > 0 { p.bytes as f32 / p.total as f32 } else { 0.0 };
        let left = if p.rate > 0.0 && p.total > p.bytes { format!(", {} left", data::clock(((p.total - p.bytes) as f64 / p.rate * 1000.0) as i64)) } else { String::new() };
        let mb = |b: u64| b / 1_000_000;
        (done, format!("{} of {} MB, {}{left}{ready}", mb(p.bytes), mb(p.total), media::speed(p.rate)))
    }

    fn running_download(&mut self, ui: &mut Ui) {
        let look = self.look;
        let Some(d) = &self.download else { return };
        let (done, text) = self.download_text(d);
        egui::Frame::NONE.fill(look.panel).corner_radius(9).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(egui::RichText::new(&d.title).font(bold(14.5))).truncate());
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
            look::progress(ui.painter(), rect, done, look.accent_line, look.line);
            ui.weak(text);
            ui.horizontal(|ui| {
                if look::small_button(ui, &look, "Stop download").on_hover_text("You can continue it later").clicked() {
                    d.stop();
                }
                if self.playing.is_none() {
                    ui.checkbox(&mut self.play_when_ready, "Play when ready");
                }
            });
        });
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        let look = self.look;
        ui.set_height(28.0);
        ui.spacing_mut().item_spacing.x = 18.0;
        let small = |text: String| egui::RichText::new(text).size(12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(small(when(now(), "%H:%M")).color(look.text)).on_hover_text(when(now(), "%A %d %B %Y"));
            // What was fetched when. A click fetches it again.
            let time = |file: std::path::PathBuf| crate::modified(file).map(|t| chrono::DateTime::<chrono::Local>::from(t)).map(|t| t.format(if t.date_naive() == chrono::Local::now().date_naive() { "%H:%M" } else { "%a %d %b" }).to_string());
            let wide = ui.available_width() > 620.0;
            let again = |ui: &mut Ui, text: String, on: bool, tip: &str| {
                let r = ui.add_enabled(on, egui::Label::new(small(text).color(look.muted)).sense(Sense::click()).selectable(false));
                r.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
            };
            if self.account.link.is_empty() {
                return drop(ui.label(small(self.status.clone())));
            }
            let guide = match (self.loading[1], self.guide.is_empty()) {
                (true, _) => "Loading the TV guide…".to_string(),
                (_, true) => "No TV guide".into(),
                _ => format!("TV guide until {}", when(self.guide.end, "%a %d %b")),
            };
            if again(ui, guide, !self.loading[1], "Refresh the TV guide") {
                self.refresh_guide();
            }
            let list = if self.loading[0] { "Loading the playlist…".to_string() } else { format!("Playlist updated {}", time(self.account.playlist_file()).unwrap_or("never".into())) };
            if (wide || self.loading[0]) && again(ui, list, !self.loading[0], "Refresh the playlist") {
                self.refresh_playlist();
            }
            if self.private && ui.add(egui::Label::new(small("Private mode".into()).color(look.alert)).sense(Sense::click()).selectable(false)).on_hover_text("Your watch history is not saved. Click to turn it off").clicked() {
                self.lib.private = false;
            }
            if let Some((text, true)) = self.account.expires.map(|e| subscription(e, now())) {
                ui.label(small(text).color(look.alert));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let n = self.count();
                let one = match (&self.view, self.section()) {
                    (View::All | View::Group(_) | View::Own(_), Section::Live) => "channel",
                    (View::All | View::Group(_) | View::Own(_), Section::Movies) => "movie",
                    (View::All | View::Group(_) | View::Own(_), Section::Series) => "series",
                    (View::Show(_), _) => "episode",
                    _ => "title",
                };
                ui.label(small(look::counted(n, one)).color(look.muted));
                if let Some((r, text)) = self.recording_text().filter(|_| self.view != View::Recordings || self.page.is_some()) {
                    let text = egui::Label::new(small(format!("●  Recording {}  ·  {text}", r.name)).color(look.alert)).truncate().sense(Sense::click()).selectable(false);
                    if ui.add(text).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.act(Act::Show(View::Recordings));
                    }
                }
                if let Some(d) = self.download.as_ref().filter(|_| self.view != View::Downloads) {
                    let (_, text) = self.download_text(d);
                    ui.add(egui::Label::new(small(format!("Downloading {}: {text}", d.title)).color(look.accent_line)).truncate());
                } else {
                    ui.add(egui::Label::new(small(self.status.clone())).truncate()).on_hover_text(&self.status);
                }
            });
        });
    }
}

/// Opens the folder of a file in Windows' own window, with the file marked.
pub fn show_in_folder(path: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}
