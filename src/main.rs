#![windows_subsystem = "windows"]
//! IPanaTV: browse a playlist, watch with the built-in VLC engine, and resume where you stopped.
mod accounts;
mod data;
mod images;
mod net;
mod player_page;
mod playlists;
mod secret;
mod store;
#[cfg(test)]
mod tests;
mod vlc;

use chrono::{Local, TimeZone};
use accounts::Account;
use data::{Guide, Playlist};
use eframe::egui::{self, Align, Button, Key, Label, Layout, Panel, RichText, Sense, TextEdit, Ui};
use egui_extras::{Column, TableBuilder};
use player_page::Playing;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::Duration;
use store::{Downloads, History, Settings, Watched};
use vlc::Source;

const ROW: f32 = 40.0;
const THUMB: egui::Vec2 = egui::vec2(56.0, 34.0);
/// A cover with its title in the grid.
const COVER: egui::Vec2 = egui::vec2(150.0, 225.0);
const COVER_TEXT: f32 = 44.0;
/// Older copies are refreshed when the app opens.
const MAX_AGE: Duration = Duration::from_secs(3600);

/// What a background thread brings back, for which playlist, and whether it is the saved copy.
struct Loaded {
    account: String,
    saved: bool,
    what: What,
}

enum What {
    Playlist(Result<Playlist, String>),
    Guide(Result<Guide, String>),
}

#[derive(Clone, PartialEq)]
enum View {
    All,
    Group(String),
    Continue,
    History,
}

enum Act {
    Show(View),
    Select(usize),
    Covers(bool),
    Play { row: usize, restart: bool },
    PlayFile(usize),
    Download(usize),
    Forget(String),
    ClearHistory,
}

struct App {
    ctx: egui::Context,
    settings: Settings,
    /// The playlist in use.
    account: Account,
    history: History,
    downloads: Downloads,
    playlist: Playlist,
    guide: Guide,
    inbox: mpsc::Receiver<Loaded>,
    outbox: mpsc::Sender<Loaded>,
    loading: [bool; 2],
    view: View,
    /// Item numbers, or history entry numbers in the two history views.
    rows: Vec<usize>,
    /// In the history views, the playlist item behind each row, if it is still there.
    found: Vec<Option<usize>>,
    /// Covers per line in the grid, for the arrow keys.
    columns: usize,
    grid_top: f32,
    selected: Option<usize>,
    scroll_to: Option<usize>,
    search: String,
    group_search: String,
    status: String,
    playlists: Option<playlists::Window>,
    confirm_clear: bool,
    download: Option<net::Download>,
    images: images::Images,
    playing: Option<Playing>,
    player: Option<vlc::Player>,
    video: isize,
    window: isize,
    next_id: u64,
    /// A text field had the keyboard at the end of the last frame.
    typing: bool,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn when(unix: i64, format: &str) -> String {
    Local.timestamp_opt(unix, 0).single().map_or(String::new(), |t| t.format(format).to_string())
}

fn modified(path: PathBuf) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn updated(path: PathBuf) -> String {
    modified(path).map_or("not loaded yet".into(), |t| format!("updated {}", chrono::DateTime::<Local>::from(t).format("%Y-%m-%d %H:%M")))
}

fn fonts(ctx: &egui::Context) {
    // Windows' own fonts: a native look and most alphabets, without adding to the app's size.
    let mut fonts = egui::FontDefinitions::default();
    let dir = PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts");
    for (n, file) in ["segoeui.ttf", "seguisym.ttf"].into_iter().enumerate() {
        let Ok(bytes) = std::fs::read(dir.join(file)) else { continue };
        fonts.font_data.insert(file.into(), Arc::new(egui::FontData::from_owned(bytes)));
        let list = fonts.families.entry(egui::FontFamily::Proportional).or_default();
        list.insert(n.min(list.len()), file.into());
    }
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|s| {
        for font in s.text_styles.values_mut() {
            font.size *= 1.12;
        }
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
    });
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        fonts(&cc.egui_ctx);
        let (outbox, inbox) = mpsc::channel();
        let settings = Settings::load();
        let playlists = settings.accounts.is_empty().then(Default::default);
        let mut app = App {
            ctx: cc.egui_ctx.clone(),
            playlists,
            account: Account::default(),
            settings,
            history: History::load(),
            downloads: Downloads::load(),
            playlist: Playlist::default(),
            guide: Guide::default(),
            inbox,
            outbox,
            loading: [false; 2],
            view: View::All,
            rows: vec![],
            found: vec![],
            columns: 1,
            grid_top: 0.0,
            images: images::Images::new(cc.egui_ctx.clone()),
            selected: None,
            scroll_to: None,
            search: String::new(),
            group_search: String::new(),
            status: String::new(),
            confirm_clear: false,
            download: None,
            playing: None,
            player: None,
            video: 0,
            window: 0,
            next_id: 0,
            typing: false,
        };
        app.activate(&app.settings.active.clone(), false);
        app
    }

    /// Switches to a playlist: shows its saved copy at once, then refreshes it if it is old.
    fn activate(&mut self, id: &str, fetch: bool) {
        let accounts = &self.settings.accounts;
        let Some(account) = accounts.iter().find(|a| a.id == id).or(accounts.first()).cloned() else {
            (self.account, self.playlist, self.guide, self.loading) = Default::default();
            self.update_rows();
            return;
        };
        if self.settings.active != account.id {
            self.settings.active = account.id.clone();
            self.settings.save();
        }
        self.account = account.clone();
        (self.playlist, self.guide) = Default::default();
        (self.view, self.search, self.group_search, self.status) = (View::All, String::new(), String::new(), String::new());
        self.scroll_to = Some(0);
        self.update_rows();
        self.loading = [false; 2];
        if fetch {
            return self.refresh_both();
        }
        self.background([true; 2], move |send| {
            send(true, What::Playlist(net::read_playlist(&account)));
            send(true, What::Guide(net::read_guides(&account)));
        });
    }

    fn background(&mut self, loading: [bool; 2], work: impl FnOnce(&dyn Fn(bool, What)) + Send + 'static) {
        self.loading = [self.loading[0] || loading[0], self.loading[1] || loading[1]];
        let (out, ctx, account) = (self.outbox.clone(), self.ctx.clone(), self.account.id.clone());
        std::thread::spawn(move || {
            work(&|saved, what| {
                let _ = out.send(Loaded { account: account.clone(), saved, what });
                ctx.request_repaint();
            })
        });
    }

    fn refresh_playlist(&mut self) {
        let account = self.account.clone();
        if !account.link.is_empty() && !self.loading[0] {
            self.background([true, false], move |send| send(false, What::Playlist(net::fetch_playlist(&account))));
        }
    }

    fn refresh_guide(&mut self) {
        let (account, links) = (self.account.clone(), self.account.guide_links(&self.playlist.guide_link));
        if account.link.is_empty() || self.loading[1] {
            return;
        }
        if links.is_empty() {
            self.status = "This playlist names no TV guide. You can add a guide link under Playlists.".into();
            return;
        }
        self.background([false, true], move |send| send(false, What::Guide(net::fetch_guides(&account, &links))));
    }

    /// The playlist first, because it may name the guide.
    fn refresh_both(&mut self) {
        let account = self.account.clone();
        self.background([true; 2], move |send| {
            let list = net::fetch_playlist(&account);
            let links = account.guide_links(list.as_ref().map_or("", |l| &l.guide_link));
            send(false, What::Playlist(list));
            send(false, What::Guide(net::fetch_guides(&account, &links)));
        });
    }

    fn receive(&mut self) {
        let stale = |f: PathBuf| modified(f).and_then(|t| t.elapsed().ok()).is_none_or(|age| age > MAX_AGE);
        while let Ok(Loaded { account, saved, what }) = self.inbox.try_recv() {
            // An answer for a playlist that is no longer shown.
            if account != self.account.id {
                continue;
            }
            let (n, name) = if matches!(what, What::Playlist(_)) { (0, "playlist") } else { (1, "TV guide") };
            self.loading[n] = false;
            let result = match what {
                What::Playlist(r) => r.map(|list| {
                    self.playlist = list;
                    self.update_rows();
                }),
                What::Guide(r) => r.map(|guide| self.guide = guide),
            };
            match result {
                _ if saved => {}
                Ok(()) => self.status = format!("The {name} is up to date."),
                Err(e) => self.status = format!("Could not refresh the {name}: {e}. Any earlier copy is kept."),
            }
            if saved && n == 0 && stale(self.account.playlist_file()) {
                self.refresh_playlist();
            }
            if !saved && n == 0 && self.guide.is_empty() && !self.loading[1] {
                self.refresh_guide();
            }
            if saved && n == 1 && stale(self.account.guide_file(0)) && !self.account.guide_links(&self.playlist.guide_link).is_empty() {
                self.refresh_guide();
            }
        }
        if let Some(d) = &self.download
            && d.progress().state != net::State::Running
        {
            let d = self.download.take().unwrap();
            match d.progress().state {
                net::State::Finished => {
                    self.downloads.set(&d.key, &d.path, true);
                    self.status = format!("Downloaded: {}", d.title);
                }
                net::State::Stopped(why) => self.status = format!("Download stopped ({why}). Press Download again to continue: {}", d.title),
                net::State::Running => {}
            }
        }
    }

    /// History entries of the playlist in use.
    fn own_history(&self) -> impl Iterator<Item = (usize, &Watched)> {
        let id = &self.account.id;
        self.history.entries.iter().enumerate().filter(move |(_, e)| e.key.split('/').next() == Some(id))
    }

    fn update_rows(&mut self) {
        self.selected = None;
        let words = data::words(&self.search);
        let history = |unfinished: bool| {
            let keep = |e: &Watched| (!unfinished || e.resume().is_some()) && data::has_words(&e.title.to_lowercase(), &words);
            self.own_history().filter(|(_, e)| keep(e)).map(|(n, _)| n).collect()
        };
        self.rows = match &self.view {
            View::All => data::filter(&self.playlist, None, &self.search),
            View::Group(name) => match self.playlist.groups.iter().position(|g| g.name == *name) {
                Some(g) => data::filter(&self.playlist, Some(g), &self.search),
                None => vec![],
            },
            View::Continue => history(true),
            View::History => history(false),
        };
        self.found.clear();
        if self.in_history() {
            // One pass over the playlist, instead of a search per row.
            let keys: HashMap<&str, usize> = self.rows.iter().enumerate().map(|(row, n)| (self.history.entries[*n].key.as_str(), row)).collect();
            let mut found = vec![None; self.rows.len()];
            for (n, i) in self.playlist.items().enumerate() {
                if let Some(row) = keys.get(data::key(&self.account.id, i.url).as_str()) {
                    found[*row] = Some(n);
                }
            }
            self.found = found;
        }
    }

    /// Makes a change that affects the list, and keeps the same title selected.
    fn keep_selection(&mut self, change: impl FnOnce(&mut Self)) {
        let row = self.selected;
        let entry = |app: &Self, r: usize| app.rows.get(r).and_then(|n| app.history.entries.get(*n)).map(|e| e.key.clone());
        let key = row.filter(|_| self.in_history()).and_then(|r| entry(self, r));
        change(self);
        self.update_rows();
        self.selected = if self.in_history() { key.and_then(|k| (0..self.rows.len()).find(|r| entry(self, *r).as_ref() == Some(&k))) } else { row };
    }

    fn in_history(&self) -> bool {
        matches!(self.view, View::Continue | View::History)
    }

    /// The playlist item behind a row. A history entry may no longer be in the playlist.
    fn item_at(&self, row: usize) -> Option<usize> {
        if self.in_history() { *self.found.get(row)? } else { self.rows.get(row).copied() }
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Show(view) => {
                self.view = view;
                self.scroll_to = Some(0);
                self.update_rows();
            }
            Act::Select(row) => self.selected = Some(row),
            Act::Covers(on) => {
                self.settings.covers = on;
                self.settings.save();
                self.scroll_to = self.selected;
            }
            Act::Play { row, restart } => match self.item_at(row) {
                Some(n) => {
                    self.selected = Some(row);
                    self.play_item(n, restart);
                }
                None => self.status = "That title is no longer in your playlist.".into(),
            },
            Act::PlayFile(row) => {
                let Some(n) = self.item_at(row) else { return };
                let i = self.playlist.item(n);
                let key = data::key(&self.account.id, i.url);
                if let Some(file) = self.downloads.get(&key).map(|f| f.path.clone()) {
                    self.play(key, i.title.to_string(), false, String::new(), Source::File(file), false);
                }
            }
            Act::Download(row) => {
                if let Some(n) = self.item_at(row) {
                    self.start_download(n);
                }
            }
            Act::Forget(key) => {
                self.history.entries.retain(|e| e.key != key);
                self.history.save();
                self.update_rows();
            }
            Act::ClearHistory => {
                let own = format!("{}/", self.account.id);
                self.history.entries.retain(|e| !e.key.starts_with(&own));
                self.history.save();
                self.update_rows();
            }
        }
    }

    fn play_item(&mut self, n: usize, restart: bool) {
        let i = self.playlist.item(n);
        let (title, guide, url) = (i.title.to_string(), i.guide_id.to_string(), i.url.to_string());
        self.play(data::key(&self.account.id, i.url), title, i.is_live(), guide, Source::Link(url), restart);
    }

    fn start_download(&mut self, n: usize) {
        let i = self.playlist.item(n);
        if i.is_live() || self.download.is_some() {
            return;
        }
        let key = data::key(&self.account.id, i.url);
        let known = self.downloads.get(&key);
        if known.is_some_and(|f| f.done) {
            self.status = "Already downloaded. Press Watch download.".into();
            return;
        }
        // Continue our own partial file, but never touch another file that has the same name.
        let path = known.map(|f| f.path.clone()).unwrap_or_else(|| {
            let folder = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Videos");
            let folder = std::env::var_os("IPANATV_DATA").map(PathBuf::from).unwrap_or(folder);
            let _ = std::fs::create_dir_all(&folder);
            (1..)
                .map(|n| folder.join(data::safe_file_name(&if n == 1 { i.title.to_string() } else { format!("{} ({n})", i.title) }, i.kind)))
                .find(|p| !p.exists())
                .unwrap()
        });
        self.downloads.set(&key, &path, false);
        let ctx = self.ctx.clone();
        self.download = Some(net::Download::start(i.url.to_string(), key, i.title.to_string(), path, move || ctx.request_repaint()));
    }

    // --- the window ---

    fn top_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.add_enabled(!self.loading[0] && !self.account.link.is_empty(), Button::new("Refresh playlist")).clicked() {
                self.refresh_playlist();
            }
            if ui.add_enabled(!self.loading[1], Button::new("Refresh TV guide")).clicked() {
                self.refresh_guide();
            }
            if ui.button("Playlists…").clicked() {
                self.playlists = Some(Default::default());
            }
            if self.settings.accounts.len() > 1 {
                let mut id = self.account.id.clone();
                egui::ComboBox::from_id_salt("playlist").selected_text(self.account.title()).show_ui(ui, |ui| {
                    for a in &self.settings.accounts {
                        ui.selectable_value(&mut id, a.id.clone(), a.title());
                    }
                });
                if id != self.account.id {
                    self.activate(&id, false);
                }
            }
            ui.separator();
            let end = if self.guide.is_empty() { String::new() } else { format!(", runs until {}", when(self.guide.end, "%Y-%m-%d %H:%M")) };
            let state = |busy: bool, file: PathBuf| if busy { "loading…".into() } else { updated(file) };
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.small(format!("Playlist {}", state(self.loading[0], self.account.playlist_file())));
                ui.small(format!("TV guide {}{end}", state(self.loading[1], self.account.guide_file(0))));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(Local::now().format("%a %d %b %Y  %H:%M").to_string()));
        });
    }

    fn sidebar(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let waiting = self.own_history().filter(|(_, e)| e.resume().is_some()).count();
        let watched = self.own_history().count();
        let mut entry = |ui: &mut Ui, view: View, name: &str, count: usize| {
            let text = RichText::new(format!("{name}  ({count})"));
            if ui.add(Button::selectable(self.view == view, text).truncate().min_size(egui::vec2(ui.available_width(), 0.0))).clicked() {
                acts.push(Act::Show(view));
            }
        };
        entry(ui, View::Continue, "Continue watching", waiting);
        entry(ui, View::History, "Watch history", watched);
        entry(ui, View::All, "All titles", self.playlist.len());
        ui.separator();
        ui.add(TextEdit::singleline(&mut self.group_search).hint_text("Find a category").desired_width(f32::INFINITY));
        let words = data::words(&self.group_search);
        let shown: Vec<_> = self.playlist.groups.iter().filter(|g| data::has_words(&g.search, &words)).collect();
        let height = ui.spacing().interact_size.y.max(ui.text_style_height(&egui::TextStyle::Button) + 10.0);
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, height, shown.len(), |ui, range| {
            for g in &shown[range] {
                entry(ui, View::Group(g.name.clone()), &g.name, g.count);
            }
        });
    }

    fn table(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let history = self.in_history();
        let time = now();
        let cell = |ui: &mut Ui, text: &str| {
            ui.add(Label::new(text).selectable(false).truncate());
        };
        let width = ui.available_width() - 2.0 * ui.spacing().item_spacing.x - ui.spacing().scroll.allocated_width();
        let mut table = TableBuilder::new(ui)
            .id_salt(history)
            .striped(true)
            .auto_shrink(false)
            .sense(Sense::click())
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::exact(width * 0.55).clip(true))
            .column(Column::exact(width * 0.25).clip(true))
            .column(Column::exact(width * 0.2).clip(true));
        if let Some(row) = self.scroll_to.take().filter(|r| *r < self.rows.len()) {
            table = table.scroll_to_row(row, None);
        }
        let names = if history { ["Title", "Stopped at", "Last watched"] } else { ["Title", "On now / watched", "Category"] };
        table
            .header(24.0, |mut header| {
                for name in names {
                    header.col(|ui| {
                        ui.strong(name);
                    });
                }
            })
            .body(|body| {
                body.rows(ROW, self.rows.len(), |mut row| {
                    let r = row.index();
                    row.set_selected(self.selected == Some(r));
                    if history {
                        let e = &self.history.entries[self.rows[r]];
                        let logo = self.found[r].map_or("", |n| self.playlist.item(n).logo);
                        row.col(|ui| thumb(ui, &mut self.images, logo, &e.title));
                        row.col(|ui| cell(ui, &watched_text(e)));
                        row.col(|ui| cell(ui, &when(e.last, "%Y-%m-%d %H:%M")));
                    } else {
                        let i = self.playlist.item(self.rows[r]);
                        row.col(|ui| thumb(ui, &mut self.images, i.logo, i.title));
                        row.col(|ui| {
                            if i.is_live() {
                                cell(ui, self.guide.on_now(i.guide_id, time).map_or("", |p| &p.title));
                            } else if let Some(e) = self.history.get(&data::key(&self.account.id, i.url)) {
                                cell(ui, &watched_text(e));
                            }
                        });
                        row.col(|ui| cell(ui, &self.playlist.groups[i.group].name));
                    }
                    let response = row.response();
                    if opened(&response) {
                        acts.push(Act::Play { row: r, restart: false });
                    } else if response.clicked() {
                        acts.push(Act::Select(r));
                    }
                });
            });
    }

    fn grid(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let gap = ui.spacing().item_spacing;
        let cell = COVER + egui::vec2(0.0, COVER_TEXT);
        self.columns = (((ui.available_width() - 16.0 + gap.x) / (cell.x + gap.x)) as usize).max(1);
        let columns = self.columns;
        let mut area = egui::ScrollArea::vertical().auto_shrink(false).id_salt("covers");
        if let Some(row) = self.scroll_to.take() {
            let line = (row / columns) as f32 * (cell.y + gap.y);
            let (top, height) = (self.grid_top, ui.available_height());
            // Move only as far as needed to show the whole line.
            area = area.vertical_scroll_offset(if row == 0 { 0.0 } else { top.min(line).max(line + cell.y - height) });
        }
        let out = area.show_rows(ui, cell.y, self.rows.len().div_ceil(columns), |ui, lines| {
            for line in lines {
                ui.horizontal(|ui| {
                    for r in line * columns..((line + 1) * columns).min(self.rows.len()) {
                        let (title, logo, note) = if self.in_history() {
                            let e = &self.history.entries[self.rows[r]];
                            (e.title.as_str(), self.found[r].map_or("", |n| self.playlist.item(n).logo), watched_text(e))
                        } else {
                            let i = self.playlist.item(self.rows[r]);
                            (i.title, i.logo, self.history.get(&data::key(&self.account.id, i.url)).filter(|e| !e.live).map(watched_text).unwrap_or_default())
                        };
                        let (rect, response) = ui.allocate_exact_size(cell, Sense::click());
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
                        if self.selected == Some(r) {
                            ui.painter().rect_filled(rect.expand(3.0), 6.0, ui.visuals().selection.bg_fill);
                        } else if response.hovered() {
                            ui.painter().rect_filled(rect.expand(3.0), 6.0, ui.visuals().widgets.hovered.weak_bg_fill);
                        }
                        self.images.paint(ui, egui::Rect::from_min_size(rect.min, COVER), logo, title);
                        let text = egui::Rect::from_min_max(rect.min + egui::vec2(2.0, COVER.y + 2.0), rect.max);
                        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(text).layout(Layout::top_down(Align::Min)));
                        inner.spacing_mut().item_spacing.y = 0.0;
                        inner.add(Label::new(title).selectable(false).truncate());
                        inner.add(Label::new(RichText::new(note).small().weak()).selectable(false).truncate());
                        let response = response.on_hover_text(title);
                        if opened(&response) {
                            acts.push(Act::Play { row: r, restart: false });
                        } else if response.clicked() {
                            acts.push(Act::Select(r));
                        }
                    }
                });
            }
        });
        self.grid_top = out.state.clamped_offset().y;
    }

    /// The selected title: its cover, and the TV guide for a channel.
    fn details(&mut self, ui: &mut Ui) {
        let Some(n) = self.selected.and_then(|r| self.item_at(r)) else {
            ui.weak("Select a title to see its cover, or a live channel to see its TV guide.");
            ui.allocate_space(ui.available_size());
            return;
        };
        let item = self.playlist.item(n);
        let (logo, title) = (item.logo.to_string(), item.title.to_string());
        let (width, height) = (ui.available_width(), ui.available_height() - 4.0);
        let size = if item.is_live() { egui::vec2(width * 0.28, 110.0) } else { egui::vec2(width * 0.4, width * 0.6) };
        let size = size * (height / size.y).clamp(0.0, 1.0);
        ui.horizontal_top(|ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            self.images.paint(ui, rect, &logo, &title);
            let item = self.playlist.item(n);
            ui.vertical(|ui| self.programmes(ui, item));
        });
    }

    fn programmes(&self, ui: &mut Ui, item: data::Item) {
        if !item.is_live() {
            ui.add(Label::new(RichText::new(item.title).heading()).wrap());
            ui.weak(&self.playlist.groups[item.group].name);
            if let Some(e) = self.history.get(&data::key(&self.account.id, item.url)) {
                ui.label(format!("{}, last watched {}", watched_text(e), when(e.last, "%Y-%m-%d %H:%M")));
            }
            return;
        }
        let time = now();
        ui.strong(format!("TV guide: {}", item.title));
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let mut any = false;
            for p in self.guide.upcoming(item.guide_id, time) {
                any = true;
                let day = if when(p.start, "%F") > when(time, "%F") { when(p.start, "%a ") } else { String::new() };
                let line = format!("{day}{} – {}   {}", when(p.start, "%H:%M"), when(p.stop, "%H:%M"), p.title);
                if p.start <= time { ui.strong(line) } else { ui.label(line) };
            }
            if !any {
                ui.weak("Nothing is listed for this channel.");
            }
        });
    }

    fn bottom_bar(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        if let Some(d) = &self.download {
            let p = d.progress();
            ui.horizontal(|ui| {
                if ui.button("Stop download").clicked() {
                    d.stop();
                }
                let done = if p.total > 0 { p.bytes as f32 / p.total as f32 } else { 0.0 };
                let mb = |b: u64| b / 1_000_000;
                let left = if p.rate > 0.0 && p.total > p.bytes { format!(", {} left", data::clock(((p.total - p.bytes) as f64 / p.rate * 1000.0) as i64)) } else { String::new() };
                let text = format!("{} of {} MB, {:.1} MB/s{left} – {}", mb(p.bytes), mb(p.total), p.rate / 1e6, d.title);
                ui.add(egui::ProgressBar::new(done).text(text));
            });
        }
        ui.horizontal(|ui| {
            let row = self.selected;
            let item = row.and_then(|r| self.item_at(r)).map(|n| self.playlist.item(n));
            let film = item.is_some_and(|i| !i.is_live());
            let key = item.map(|i| data::key(&self.account.id, i.url)).unwrap_or_default();
            let resume = self.history.get(&key).and_then(Watched::resume);
            let play = resume.map_or("▶ Play".to_string(), |ms| format!("▶ Resume at {}", data::clock(ms)));
            if ui.add_enabled(item.is_some(), Button::new(play)).clicked() {
                acts.push(Act::Play { row: row.unwrap(), restart: false });
            }
            if resume.is_some() && ui.button("Start over").clicked() {
                acts.push(Act::Play { row: row.unwrap(), restart: true });
            }
            if ui.add_enabled(film && self.download.is_none(), Button::new("Download")).clicked() {
                acts.push(Act::Download(row.unwrap()));
            }
            if film && self.downloads.get(&key).is_some() && ui.button("Watch download").clicked() {
                acts.push(Act::PlayFile(row.unwrap()));
            }
            if self.in_history() {
                let entry = row.and_then(|r| self.rows.get(r)).and_then(|n| self.history.entries.get(*n));
                if ui.add_enabled(entry.is_some(), Button::new("Remove from history")).clicked() {
                    acts.push(Act::Forget(entry.unwrap().key.clone()));
                }
                if ui.add_enabled(self.own_history().next().is_some(), Button::new("Clear history…")).clicked() {
                    self.confirm_clear = true;
                }
            }
            ui.separator();
            ui.label(format!("{} titles", self.rows.len()));
            ui.add(Label::new(&self.status).truncate());
        });
    }

    fn browse(&mut self, ui: &mut Ui, status: Option<&vlc::Status>) {
        let mut acts = vec![];
        let modal = self.playlists.is_some() || self.confirm_clear;
        // Esc has already left the text field when it gets here, and must not also stop the player.
        let wants = ui.ctx().egui_wants_keyboard_input();
        let typing = std::mem::replace(&mut self.typing, wants) || wants;
        if let (false, Some(s)) = (modal || typing, status) {
            self.player_keys(&ui.ctx().clone(), s, false);
        }
        if !modal && !typing && !self.rows.is_empty() {
            let last = self.rows.len() - 1;
            let at = self.selected;
            let press = |k| ui.input(|i| i.key_pressed(k));
            let (covers, line) = (self.settings.covers, if self.settings.covers { self.columns } else { 1 });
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
            if to.is_some() {
                (self.selected, self.scroll_to) = (to, to);
            }
            if let (true, Some(row)) = (press(Key::Enter), at) {
                acts.push(Act::Play { row, restart: false });
            }
        }
        ui.add_enabled_ui(!modal, |ui| {
            Panel::top("top").show(ui, |ui| self.top_bar(ui));
            Panel::bottom("bottom").show(ui, |ui| self.bottom_bar(ui, &mut acts));
            Panel::left("groups").resizable(true).default_size(240.0).show(ui, |ui| self.sidebar(ui, &mut acts));
            // The video and the guide are beside the list and grow with the window.
            let room = ui.available_width();
            let width = (room * self.settings.side).min(room - 260.0).max(300.0);
            let side = Panel::right("side").resizable(false).exact_size(width).show(ui, |ui| {
                if let Some(s) = status.filter(|_| self.playing.is_some()) {
                    self.player_side(ui, s, modal);
                }
                self.details(ui);
            });
            egui::CentralPanel::default().show(ui, |ui| {
                let hint = if self.view == View::All || self.in_history() { "Search titles" } else { "Search in this category" };
                ui.horizontal(|ui| {
                    for (on, name) in [(false, "List"), (true, "Covers")] {
                        if ui.selectable_label(self.settings.covers == on, name).clicked() {
                            acts.push(Act::Covers(on));
                        }
                    }
                    if ui.add(TextEdit::singleline(&mut self.search).hint_text(hint).desired_width(f32::INFINITY)).changed() {
                        self.scroll_to = Some(0);
                        self.update_rows();
                    }
                });
                if self.settings.covers { self.grid(ui, &mut acts) } else { self.table(ui, &mut acts) }
            });
            let edge = side.response.rect;
            let edge = egui::Rect::from_x_y_ranges(edge.left() - 4.0..=edge.left() + 4.0, edge.y_range());
            let drag = ui.interact(edge, egui::Id::unique("side edge"), Sense::drag()).on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
            if let (true, Some(p)) = (drag.dragged(), drag.interact_pointer_pos()) {
                self.settings.side = ((side.response.rect.right() - p.x) / room).clamp(0.2, 0.8);
            }
            if drag.drag_stopped() {
                self.settings.save();
            }
        });
        acts.into_iter().for_each(|a| self.act(a));
        self.playlists_window(ui.ctx().clone());
        if self.confirm_clear {
            egui::Modal::new(egui::Id::unique("clear")).show(ui.ctx(), |ui| {
                ui.label("Clear the watch history of this playlist? You also lose the places where you stopped.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Clear history").clicked() {
                        self.act(Act::ClearHistory);
                        self.confirm_clear = false;
                    }
                    self.confirm_clear &= !ui.button("Cancel").clicked();
                });
            });
        }
    }

}

/// A double-click soon after another click, for example on a category, is reported as a triple-click.
fn opened(r: &egui::Response) -> bool {
    r.double_clicked() || r.triple_clicked()
}

/// A small picture followed by the title.
fn thumb(ui: &mut Ui, images: &mut images::Images, logo: &str, title: &str) {
    let (rect, _) = ui.allocate_exact_size(THUMB, Sense::hover());
    images.paint(ui, rect, logo, title);
    ui.add(Label::new(title).selectable(false).truncate());
}

fn watched_text(e: &Watched) -> String {
    match e {
        e if e.live => "Live".into(),
        e if e.finished() => "Watched".into(),
        e if e.length > 0 => format!("{} of {}", data::clock(e.position), data::clock(e.length)),
        e => data::clock(e.position),
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        if self.window == 0 {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(RawWindowHandle::Win32(h)) = frame.window_handle().map(|h| h.as_raw()) {
                self.window = h.hwnd.get();
            }
        }
        self.receive();
        self.images.enabled = self.settings.images;
        if self.images.account != self.account {
            self.images.account = self.account.clone();
        }
        self.images.update();
        let status = self.playing.is_some().then(|| self.player_status());
        match &status {
            Some(s) if self.fullscreen() => self.player_full(ui, s),
            s => self.browse(ui, s.as_ref()),
        }
        // Keeps the clock and "On now" right.
        ui.ctx().request_repaint_after(Duration::from_secs(20));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.remember(true);
        self.settings.save();
        // Everything is saved. Leave at once rather than wait for a slow stream to close.
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    }
}

fn main() -> eframe::Result {
    let icon = egui::IconData { rgba: include_bytes!("../icon.rgba").to_vec(), width: 64, height: 64 };
    let viewport = egui::ViewportBuilder::default().with_title("IPanaTV").with_inner_size([1360.0, 800.0]).with_min_inner_size([900.0, 560.0]).with_icon(icon);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("IPanaTV", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
