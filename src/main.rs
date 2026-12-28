#![windows_subsystem = "windows"]
//! IPanaTV: browse a playlist, watch with the built-in VLC engine, and resume where you stopped.
mod accounts;
mod data;
mod extras;
mod finder;
mod guide;
mod images;
mod info;
mod media;
mod net;
mod overlay;
mod order;
mod player_page;
mod playlists;
mod secret;
mod shows;
mod store;
#[cfg(test)]
mod tests;
mod update;
mod vlc;

use chrono::{Local, TimeZone};
use accounts::Account;
use data::{Playlist, Section};
use guide::Guide;
use eframe::egui::{self, Align, Button, Key, Label, Layout, Panel, RichText, Sense, TextEdit, Ui};
use egui_extras::{Column, TableBuilder};
use finder::About;
use order::{Only, Sort};
use player_page::{Playing, Start};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, atomic::AtomicBool, mpsc};
use std::time::{Duration, Instant};
use store::{AllPicks, Downloads, History, Picks, Settings, Watched};
use vlc::Source;

const ROW: f32 = 40.0;
const THUMB: egui::Vec2 = egui::vec2(56.0, 34.0);
/// A cover with its title in the grid.
const COVER: egui::Vec2 = egui::vec2(150.0, 225.0);
const COVER_TEXT: f32 = 44.0;
const NOT_SAVED: &str = "Your watch history or favourites could not be saved. Is the disk full? The earlier copy is kept.";
/// After a refresh that failed, the next one waits this long.
const RETRY: Duration = Duration::from_secs(1800);

/// What a background thread brings back, for which playlist, and whether it is the saved copy.
struct Loaded {
    account: String,
    saved: bool,
    what: What,
}

enum What {
    Playlist(Result<Playlist, String>),
    Guide(Result<Guide, String>),
    /// When the subscription ends.
    Expiry(i64),
}

#[derive(Clone, PartialEq)]
enum View {
    All,
    Group(String),
    Favourites,
    Continue,
    History,
    /// The episodes of a series, by its number.
    Show(usize),
}

/// What a line of the list stands for, with its number in the playlist or in the history.
#[derive(Clone, Copy, PartialEq)]
enum Row {
    Item(usize),
    Show(usize),
    Past(usize),
}

enum Act {
    /// Opens a series.
    Open(usize),
    Back,
    Season(Option<u16>),
    Episode(usize),
    FavouriteShow(usize),
    Sort(Sort, bool),
    Only(Only),
    Show(View),
    Section(Section),
    Select(usize),
    Covers(bool),
    Play { row: usize, start: Start },
    PlayFile(usize),
    Download(usize),
    /// These four take a number in the playlist, not a row.
    Favourite(usize),
    Version(usize),
    CheckSpeed(usize),
    DownloadAndPlay(usize),
    MoveFavourite { row: usize, to: usize },
    Categories(Change),
    Forget(String),
    /// Marks playlist items as watched or not.
    Mark(Vec<usize>, bool),
    ClearHistory,
}

/// A change to the list of categories. Numbers are places in the user's order.
enum Change {
    Move { from: usize, to: usize },
    Hide(Vec<usize>, bool),
}

struct SpeedCheck {
    key: String,
    cancel: Arc<AtomicBool>,
    result: Arc<Mutex<Option<Result<net::Speed, String>>>>,
}

struct App {
    ctx: egui::Context,
    settings: Settings,
    /// The playlist in use.
    account: Account,
    history: History,
    downloads: Downloads,
    picks: AllPicks,
    /// The favourites that are in the playlist.
    favourites: Vec<Row>,
    /// The view, search and row to go back to from a series.
    back: Option<(View, String, Option<usize>)>,
    /// The season on screen, or all.
    season: Option<u16>,
    /// When a series was opened. The second half of a double click must not start an episode.
    entered: Option<Instant>,
    only: Only,
    extras: extras::Extras,
    /// The addresses have the provider's numbers, which tell what was added last.
    numbered: bool,
    /// By key of the title that is playing, the episode after it.
    after: (String, Option<usize>),
    /// Categories in the user's order, and by category whether it is hidden.
    groups: Vec<usize>,
    hidden: Vec<bool>,
    edit_groups: bool,
    /// The copies of the title with the first number.
    versions: (Option<usize>, Vec<usize>),
    speed: Option<SpeedCheck>,
    playlist: Playlist,
    guide: Guide,
    inbox: mpsc::Receiver<Loaded>,
    outbox: mpsc::Sender<Loaded>,
    loading: [bool; 2],
    /// When the playlist and the TV guide were last asked for.
    tried: [Option<Instant>; 2],
    /// Seconds from the start of the program until the window and until the playlist were there.
    opened: [Option<f32>; 2],
    view: View,
    rows: Vec<Row>,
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
    /// Play the download as soon as it can be watched without stops.
    play_when_ready: bool,
    settings_open: bool,
    updates: update::Updates,
    images: images::Images,
    playing: Option<Playing>,
    player: Option<vlc::Player>,
    video: isize,
    /// The controls in full screen, how far they lift the subtitles, and the part cut out of the video.
    overlay: Option<overlay::Overlay>,
    lifted: i32,
    cut: i32,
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

/// How far the download of a new version is.
fn update_bar(ui: &mut Ui, got: u64, size: u64) {
    let mb = |b: u64| b as f64 / 1e6;
    let text = match size {
        0 => format!("{:.1} MB", mb(got)),
        s if got >= s => "Unpacking…".to_string(),
        s => format!("{:.1} of {:.1} MB", mb(got), mb(s)),
    };
    let part = if size > 0 { (got as f32 / size as f32).min(1.0) } else { 0.0 };
    ui.add(egui::ProgressBar::new(part).desired_width(ui.available_width().min(310.0)).text(text));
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
            picks: AllPicks::load(),
            favourites: vec![],
            groups: vec![],
            hidden: vec![],
            edit_groups: false,
            versions: (None, vec![]),
            speed: None,
            playlist: Playlist::default(),
            guide: Guide::default(),
            inbox,
            outbox,
            loading: [false; 2],
            tried: [None; 2],
            opened: [None; 2],
            view: View::All,
            back: None,
            season: None,
            entered: None,
            only: Only::Everything,
            extras: Default::default(),
            numbered: false,
            after: Default::default(),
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
            play_when_ready: false,
            settings_open: false,
            updates: Default::default(),
            playing: None,
            player: None,
            video: 0,
            overlay: None,
            lifted: 0,
            cut: 0,
            window: 0,
            next_id: 0,
            typing: false,
        };
        app.activate(&app.settings.active.clone(), false);
        if let Some(problem) = update::last_problem() {
            app.status = problem;
        }
        if app.settings.update_check {
            app.look_for_update(false);
        }
        app
    }

    fn look_for_update(&mut self, asked: bool) {
        let ctx = self.ctx.clone();
        let auto = self.settings.update_auto && update::can_install();
        self.updates.check(asked, auto, move || ctx.request_repaint());
    }

    /// Switches to a playlist: shows its saved copy at once, then refreshes it if it is old.
    fn activate(&mut self, id: &str, fetch: bool) {
        let accounts = &self.settings.accounts;
        let Some(account) = accounts.iter().find(|a| a.id == id).or(accounts.first()).cloned() else {
            (self.account, self.playlist, self.guide, self.loading) = Default::default();
            self.arrange();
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
        (self.edit_groups, self.back, self.season, self.only) = (false, None, None, Only::Everything);
        self.arrange();
        self.update_rows();
        self.loading = [false; 2];
        self.tried = [None; 2];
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
            self.tried[0] = Some(Instant::now());
            self.background([true, false], move |send| {
                send(false, What::Playlist(net::fetch_playlist(&account)));
                tell_expiry(&account, send);
            });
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
        self.tried[1] = Some(Instant::now());
        self.background([false, true], move |send| send(false, What::Guide(net::fetch_guides(&account, &links))));
    }

    /// The playlist first, because it may name the guide.
    /// Refreshes what has become too old while the app is open. Never during playback, because it
    /// would take part of the connection, and some providers allow only one at a time.
    fn refresh_when_due(&mut self) {
        let hours = self.settings.refresh_hours;
        let due = |tried: Option<Instant>, file: PathBuf| tried.is_none_or(|t| t.elapsed() > RETRY) && store::refresh_due(hours, age(file), false);
        if self.playing.is_some() || self.download.is_some() || self.loading != [false; 2] || self.account.link.is_empty() || self.playlists.is_some() {
            return;
        }
        if due(self.tried[0], self.account.playlist_file()) {
            self.refresh_playlist();
        } else if due(self.tried[1], self.account.guide_file(0)) && !self.account.guide_links(&self.playlist.guide_link).is_empty() {
            self.refresh_guide();
        }
    }
    fn refresh_both(&mut self) {
        self.tried = [Some(Instant::now()); 2];
        let account = self.account.clone();
        self.background([true; 2], move |send| {
            let list = net::fetch_playlist(&account);
            let links = account.guide_links(list.as_ref().map_or("", |l| &l.guide_link));
            send(false, What::Playlist(list));
            tell_expiry(&account, send);
            send(false, What::Guide(net::fetch_guides(&account, &links)));
        });
    }

    fn receive(&mut self) {
        let hours = self.settings.refresh_hours;
        let stale = |f: PathBuf| store::refresh_due(hours, age(f), true);
        while let Ok(Loaded { account, saved, what }) = self.inbox.try_recv() {
            // An answer for a playlist that is no longer shown.
            if account != self.account.id {
                continue;
            }
            if let What::Expiry(end) = what {
                let own = self.settings.accounts.iter_mut().filter(|a| a.id == account);
                for a in own.chain([&mut self.account]) {
                    a.expires = Some(end);
                }
                self.settings.save();
                continue;
            }
            let (n, name) = if matches!(what, What::Playlist(_)) { (0, "playlist") } else { (1, "TV guide") };
            self.loading[n] = false;
            let result = match what {
                What::Playlist(r) => r.map(|list| {
                    // A refresh may come by itself, so the chosen title stays chosen.
                    let chosen = self.selected.filter(|_| !self.in_history()).and_then(|row| self.rows.get(row)).map(|r| self.key_of(*r));
                    let show = if let View::Show(n) = self.view { Some(self.key_of(Row::Show(n))) } else { None };
                    let row = self.selected.filter(|_| self.in_history());
                    self.remember_episodes();
                    self.playlist = list;
                    self.follow_moved();
                    self.follow_renamed_shows();
                    self.find_new_episodes();
                    self.arrange();
                    if let Some(key) = show {
                        // The series may have another number now, or be gone.
                        match (0..self.playlist.shows.len()).find(|n| self.key_of(Row::Show(*n)) == key) {
                            Some(n) => self.view = View::Show(n),
                            None => self.leave_show(),
                        }
                    }
                    self.update_rows();
                    self.selected = match chosen {
                        Some(key) => self.rows.iter().position(|r| self.key_of(*r) == key),
                        None => row.filter(|r| *r < self.rows.len()),
                    };
                    self.opened[1] = self.opened[1].or_else(running_for);
                }),
                What::Guide(r) => r.map(|guide| self.guide = guide),
                What::Expiry(_) => continue,
            };
            match result {
                _ if saved => {}
                Ok(()) => self.status = format!("The {name} is up to date."),
                Err(e) => self.status = format!("Could not refresh the {name}: {e}. Any earlier copy is kept."),
            }
            if saved && n == 0 {
                if stale(self.account.playlist_file()) {
                    self.refresh_playlist();
                } else if self.account.expires.is_none() {
                    let account = self.account.clone();
                    self.background([false; 2], move |send| tell_expiry(&account, send));
                }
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
                    self.download_ready(&d);
                }
                net::State::Stopped(why) => self.status = format!("Download stopped ({why}). Press Download again to continue: {}", d.title),
                net::State::Running => {}
            }
            self.play_when_ready = false;
        }
        if self.play_when_ready
            && self.download_wait() == Some(0.0)
            && let Some(d) = self.download.take()
        {
            self.download_ready(&d);
            self.play_when_ready = false;
            self.download = Some(d);
        }
    }

    fn download_ready(&mut self, d: &net::Download) {
        if !self.play_when_ready {
        } else if self.playing.is_none() {
            self.play(d.key.clone(), d.title.clone(), false, String::new(), Source::File(d.path.clone()), Start::Resume);
        } else {
            self.status = format!("Can be watched now, with Watch download: {}", d.title);
        }
    }

    /// Seconds until the running download can be watched to its end without stops, if that is known.
    fn download_wait(&self) -> Option<f64> {
        let d = self.download.as_ref()?;
        let watched = self.history.get(&d.key);
        // While it is being watched, its current position counts.
        let from = self.position_of(&d.key).or(watched.and_then(Watched::resume)).unwrap_or(0);
        let p = d.progress();
        let length = match p.length {
            media::Length::Ms(ms) => ms,
            media::Length::AtEnd => return None,
            media::Length::Unknown => watched.map_or(0, |e| e.length),
        };
        media::wait(p.bytes, p.total, p.rate, length, from)
    }

    pub(crate) fn save_history(&mut self) {
        if !self.history.save() {
            self.status = NOT_SAVED.into();
        }
    }

    pub(crate) fn save_history_after_delete(&mut self) {
        if !self.history.save_after_delete() {
            self.status = NOT_SAVED.into();
        }
    }

    pub(crate) fn save_picks(&mut self) {
        if !self.picks.save() {
            self.status = NOT_SAVED.into();
        }
    }

    /// Keeps history and favourites with titles that the provider has given another number.
    fn follow_moved(&mut self) {
        let account = &self.account.id;
        let history = self.own_history().map(|(_, e)| (e.key.as_str(), e.title.as_str()));
        let new = data::moved(&self.playlist, account, history);
        let taken: std::collections::HashSet<String> = self.history.entries.iter().map(|e| e.key.clone()).collect();
        let mut changed = false;
        for e in &mut self.history.entries {
            if let Some(key) = new.get(&e.key).filter(|k| !taken.contains(*k)) {
                (e.key, changed) = (key.clone(), true);
            }
        }
        if changed {
            self.save_history();
        }
        let Some(picks) = self.picks.0.get_mut(&self.account.id) else { return };
        let new = data::moved(&self.playlist, &self.account.id, picks.favourites.iter().filter(|f| !f.key.contains("/show/")).map(|f| (f.key.as_str(), f.title.as_str())));
        if !new.is_empty() {
            for f in &mut picks.favourites {
                if let Some(key) = new.get(&f.key) {
                    f.key = key.clone();
                }
            }
            self.save_picks();
        }
    }

    /// How many titles a section has, without the hidden categories.
    fn titles(&self, section: Section) -> usize {
        self.playlist.groups.iter().zip(&self.hidden).filter(|(_, hidden)| !**hidden).map(|(g, _)| g.count(section)).sum()
    }

    /// The chosen section, or all if this playlist has nothing in it.
    fn section(&self) -> Section {
        let chosen = self.settings.section;
        if self.playlist.groups.iter().any(|g| g.count(chosen) > 0) { chosen } else { Section::All }
    }

    fn own_picks(&mut self) -> &mut Picks {
        self.picks.0.entry(self.account.id.clone()).or_default()
    }

    /// Brings favourites and categories in line with the playlist. Call it when either has changed.
    fn arrange(&mut self) {
        let none = Picks::default();
        let picks = self.picks.0.get(&self.account.id).unwrap_or(&none);
        self.groups = picks.arrange(self.playlist.groups.iter().map(|g| g.name.as_str()));
        self.hidden = self.playlist.groups.iter().map(|g| picks.hidden.contains(&g.name)).collect();
        self.versions = (None, vec![]);
        let mut left: HashMap<&str, usize> = picks.favourites.iter().enumerate().map(|(n, f)| (f.key.as_str(), n)).collect();
        let mut found = vec![];
        if !left.is_empty() {
            for (n, i) in self.playlist.items().enumerate() {
                if let Some(place) = left.remove(data::key(&self.account.id, i.url).as_str()) {
                    found.push((place, Row::Item(n)));
                }
            }
            if left.keys().any(|k| k.contains("/show/")) {
                for n in 0..self.playlist.shows.len() {
                    if let Some(place) = left.remove(self.key_of(Row::Show(n)).as_str()) {
                        found.push((place, Row::Show(n)));
                    }
                }
            }
        }
        self.after = Default::default();
        self.numbered = self.playlist.items().take(200).any(|i| order::number(i.url).is_some());
        found.sort_by_key(|f| f.0);
        self.favourites = found.into_iter().map(|(_, n)| n).collect();
    }

    fn is_favourite(&self, row: Row) -> bool {
        self.picks.0.get(&self.account.id).is_some_and(|p| !p.favourites.is_empty() && p.has(&self.key_of(row)))
    }

    /// What identifies the title of a row, also after the playlist has changed.
    fn key_of(&self, row: Row) -> String {
        match row {
            Row::Item(n) => data::key(&self.account.id, self.playlist.item(n).url),
            Row::Show(n) => {
                let show = &self.playlist.shows[n];
                data::show_key(&self.account.id, &self.playlist.groups[show.group].name, &show.name)
            }
            Row::Past(n) => self.history.entries[n].key.clone(),
        }
    }

    fn title_of(&self, row: Row) -> &str {
        match row {
            Row::Item(n) => self.playlist.item(n).title,
            Row::Show(n) => &self.playlist.shows[n].name,
            Row::Past(n) => &self.history.entries[n].title,
        }
    }

    fn leave_show(&mut self) {
        let (view, search, row) = self.back.take().unwrap_or((View::All, String::new(), None));
        (self.view, self.search) = (view, search);
        self.update_rows();
        self.selected = row.filter(|r| *r < self.rows.len());
        self.scroll_to = self.selected;
    }

    /// Where to go on in a series: the episode watched last, or the next one if that is finished.
    /// Also how many of its episodes have been started.
    fn next_up(&self, show: usize) -> (Option<usize>, usize) {
        let show = &self.playlist.shows[show];
        let watched: HashMap<&str, &Watched> = self.own_history().map(|(_, e)| (e.key.as_str(), e)).collect();
        if watched.is_empty() {
            return (show.episodes.first().map(|e| e.item as usize), 0);
        }
        let mut seen: Vec<(&Watched, usize)> = vec![];
        for e in &show.episodes {
            let key = data::key(&self.account.id, self.playlist.item(e.item as usize).url);
            seen.extend(watched.get(key.as_str()).map(|w| (*w, e.item as usize)));
        }
        let last = seen.iter().max_by_key(|(w, _)| w.last).map(|(_, item)| *item);
        let next = shows::go_on(show, last, |n| seen.iter().any(|(w, item)| *item == n && w.seen()));
        (next, seen.len())
    }

    /// The episode after the one that is playing.
    pub(crate) fn next_episode(&mut self) -> Option<usize> {
        let key = &self.playing.as_ref()?.key;
        if self.after.0 != *key {
            let next = self.find(key).and_then(|n| self.playlist.shows[self.playlist.show_of(n)?].after(n));
            self.after = (key.clone(), next);
        }
        self.after.1
    }

    pub(crate) fn play_next_episode(&mut self) {
        let Some(n) = self.next_episode() else { return };
        // The list follows into the next season.
        if let View::Show(show) = self.view
            && self.season.is_some()
            && let Some(e) = self.playlist.shows[show].episodes.iter().find(|e| e.item as usize == n)
            && self.season != Some(e.season)
        {
            self.season = Some(e.season);
            self.update_rows();
        }
        if let Some(row) = self.rows.iter().position(|r| *r == Row::Item(n)) {
            (self.selected, self.scroll_to) = (Some(row), Some(row));
        }
        self.play_item(n, Start::Resume);
    }

    /// Whether a row passes the chosen filter.
    fn passes(&self, row: Row, watched: &std::collections::HashSet<&str>, seen: &HashMap<String, bool>) -> bool {
        let each = |n: usize| {
            let i = self.playlist.item(n);
            match self.only {
                Only::Everything => true,
                Only::New => watched.is_empty() || !watched.contains(data::key(&self.account.id, i.url).as_str()),
                Only::Uhd => data::weight(i.title) >= 75 || data::weight(&self.playlist.groups[i.group].name) >= 75,
            }
        };
        match row {
            Row::Item(n) => each(n),
            // A series is new until one of its episodes has been started, and again when more come after the last.
            Row::Show(n) if self.only == Only::New => {
                self.playlist.shows[n].episodes.iter().all(|e| each(e.item as usize)) || self.progress(n, seen).caught_up()
            }
            Row::Show(n) => self.playlist.shows[n].episodes.iter().any(|e| each(e.item as usize)),
            Row::Past(_) => true,
        }
    }

    fn sort_rows(&mut self) {
        let down = self.settings.descending;
        let mut rows = std::mem::take(&mut self.rows);
        let list = &self.playlist;
        // A series goes by its newest or last watched episode.
        let best = |row: &Row, value: &dyn Fn(usize) -> Option<u64>| match row {
            Row::Item(n) => value(*n),
            Row::Show(s) => list.shows[*s].episodes.iter().filter_map(|e| value(e.item as usize)).max(),
            Row::Past(_) => None,
        };
        match self.settings.sort {
            Sort::Playlist if down => rows.reverse(),
            Sort::Playlist => {}
            Sort::Name => order::sort(&mut rows, down, |row| match row {
                Row::Item(n) => Some(list.place_by_name(*n)),
                Row::Show(s) => list.shows[*s].episodes.first().map(|e| list.place_by_name(e.item as usize)),
                Row::Past(_) => None,
            }),
            Sort::Added => order::sort(&mut rows, down, |row| best(row, &|n| order::number(list.item(n).url))),
            Sort::Year => order::sort(&mut rows, down, |row| match row {
                Row::Show(s) => order::year(&list.shows[*s].name),
                row => order::year(self.title_of(*row)),
            }),
            Sort::Watched => {
                let last: HashMap<&str, i64> = self.own_history().filter(|(_, e)| !e.marked()).map(|(_, e)| (e.key.as_str(), e.last)).collect();
                if !last.is_empty() {
                    order::sort(&mut rows, down, |row| best(row, &|n| last.get(data::key(&self.account.id, list.item(n).url).as_str()).map(|t| *t as u64)));
                }
            }
        }
        self.rows = rows;
    }

    pub(crate) fn toggle_favourite(&mut self, key: &str, title: &str) {
        self.own_picks().toggle(key, title);
        self.save_picks();
        self.arrange();
        if self.view == View::Favourites {
            let row = self.selected;
            self.update_rows();
            self.selected = row.and_then(|r| Some(r.min(self.rows.len().checked_sub(1)?)));
        }
    }

    /// The playlist item with this key.
    pub(crate) fn find(&self, key: &str) -> Option<usize> {
        self.playlist.items().position(|i| data::key(&self.account.id, i.url) == key)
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
            let keep = |e: &Watched| !e.marked() && (!unfinished || e.resume().is_some()) && data::has_words(&e.title.to_lowercase(), &words);
            self.own_history().filter(|(_, e)| keep(e)).map(|(n, _)| Row::Past(n)).collect()
        };
        // Episodes are shown as their series.
        let mut shown = vec![false; self.playlist.shows.len()];
        let mut sorted = |found: Vec<usize>| -> Vec<Row> {
            let row = |n| match self.playlist.show_of(n) {
                Some(s) => (!std::mem::replace(&mut shown[s], true)).then_some(Row::Show(s)),
                None => Some(Row::Item(n)),
            };
            found.into_iter().filter_map(row).collect()
        };
        self.rows = match &self.view {
            View::All => sorted(data::filter(&self.playlist, self.section(), |g| !self.hidden[g], &self.search)),
            View::Group(name) => match self.playlist.groups.iter().position(|g| g.name == *name) {
                Some(g) => sorted(data::filter(&self.playlist, self.section(), |n| n == g, &self.search)),
                None => vec![],
            },
            View::Favourites => self.favourites.iter().copied().filter(|r| data::has_words(&self.title_of(*r).to_lowercase(), &words)).collect(),
            View::Show(s) => {
                // A search goes through all seasons.
                let fits = |e: &&shows::Episode| if words.is_empty() { self.season.is_none_or(|s| s == e.season) } else { data::has_words(&self.playlist.item(e.item as usize).title.to_lowercase(), &words) };
                self.playlist.shows[*s].episodes.iter().filter(fits).map(|e| Row::Item(e.item as usize)).collect()
            }
            View::Continue => history(true),
            View::History => history(false),
        };
        if self.sortable() {
            if self.only != Only::Everything {
                let watched = self.own_history().map(|(_, e)| e.key.as_str()).collect();
                let seen = self.opened_keys();
                self.rows = self.rows.iter().copied().filter(|r| self.passes(*r, &watched, &seen)).collect();
            }
            self.sort_rows();
        }
        self.found.clear();
        if self.in_history() {
            // One pass over the playlist, instead of a search per row.
            let keys: HashMap<&str, usize> = self.rows.iter().enumerate().filter_map(|(row, r)| if let Row::Past(n) = r { Some((self.history.entries[*n].key.as_str(), row)) } else { None }).collect();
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
        let entry = |app: &Self, r: usize| app.entry_at(r).map(|e| e.key.clone());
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
        match *self.rows.get(row)? {
            Row::Item(n) => Some(n),
            Row::Show(_) => None,
            Row::Past(_) => *self.found.get(row)?,
        }
    }

    /// The history entry of a row.
    fn entry_at(&self, row: usize) -> Option<&Watched> {
        if let Row::Past(n) = self.rows.get(row)? { self.history.entries.get(*n) } else { None }
    }

    fn show_at(&self, row: usize) -> Option<usize> {
        if let Row::Show(n) = self.rows.get(row)? { Some(*n) } else { None }
    }

    /// The history goes by time and a series by episode. Everything else can be sorted.
    fn sortable(&self) -> bool {
        matches!(self.view, View::All | View::Group(_) | View::Favourites)
    }

    fn act(&mut self, act: Act) {
        if matches!(act, Act::Play { .. } | Act::Select(_)) && self.entered.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return;
        }
        match act {
            Act::Open(show) => {
                let search = std::mem::take(&mut self.search);
                self.back = Some((self.view.clone(), search, self.selected));
                self.entered = Some(Instant::now());
                self.view = View::Show(show);
                let next = self.next_up(show).0;
                let seasons = self.playlist.shows[show].seasons();
                let of = |n: usize| self.playlist.shows[show].episodes.iter().find(|e| e.item as usize == n).map(|e| e.season);
                self.season = if seasons.len() > 1 { next.and_then(of) } else { None };
                self.update_rows();
                self.selected = self.rows.iter().position(|r| Some(*r) == next.map(Row::Item));
                self.scroll_to = self.selected;
            }
            Act::Back => self.leave_show(),
            Act::Season(season) => {
                self.season = season;
                self.scroll_to = Some(0);
                self.update_rows();
            }
            Act::Episode(n) => self.play_item(n, Start::Resume),
            Act::FavouriteShow(n) => {
                let (key, title) = (self.key_of(Row::Show(n)), self.playlist.shows[n].name.clone());
                self.toggle_favourite(&key, &title);
            }
            Act::Sort(sort, down) => {
                (self.settings.sort, self.settings.descending) = (sort, down);
                self.settings.save();
                self.scroll_to = Some(0);
                self.update_rows();
            }
            Act::Only(only) => {
                self.only = only;
                self.scroll_to = Some(0);
                self.update_rows();
            }
            Act::Show(view) => {
                self.view = view;
                self.scroll_to = Some(0);
                self.update_rows();
            }
            Act::Section(section) => {
                self.settings.section = section;
                self.settings.save();
                self.view = View::All;
                self.scroll_to = Some(0);
                self.update_rows();
            }
            Act::Select(row) => match self.show_at(row) {
                Some(show) => {
                    self.selected = Some(row);
                    self.act(Act::Open(show));
                }
                None => self.selected = Some(row),
            },
            Act::Covers(on) => {
                self.settings.covers = on;
                self.settings.save();
                self.scroll_to = self.selected;
            }
            Act::Play { row, .. } if self.show_at(row).is_some() => self.act(Act::Select(row)),
            Act::Play { row, start } => match self.item_at(row) {
                Some(n) => {
                    self.selected = Some(row);
                    self.play_item(n, start);
                }
                None => self.status = "That title is no longer in your playlist.".into(),
            },
            Act::PlayFile(row) => {
                let Some(n) = self.item_at(row) else { return };
                let i = self.playlist.item(n);
                let key = data::key(&self.account.id, i.url);
                if let Some(file) = self.downloads.get(&key).map(|f| f.path.clone()) {
                    self.play(key, i.title.to_string(), false, String::new(), Source::File(file), Start::Resume);
                }
            }
            Act::Download(row) => {
                if let Some(n) = self.item_at(row) {
                    self.start_download(n);
                }
            }
            Act::Favourite(n) => {
                let i = self.playlist.item(n);
                let (key, title) = (data::key(&self.account.id, i.url), i.title.to_string());
                self.toggle_favourite(&key, &title);
            }
            Act::MoveFavourite { row, to } => {
                let key = |r: usize| self.key_of(self.rows[r]);
                if row.max(to) < self.rows.len() {
                    let (key, beside) = (key(row), key(to));
                    self.own_picks().move_favourite(&key, &beside);
                    self.save_picks();
                    self.arrange();
                    self.update_rows();
                    (self.selected, self.scroll_to) = (Some(to), Some(to));
                }
            }
            Act::Categories(change) => {
                let names: Vec<String> = self.groups.iter().map(|g| self.playlist.groups[*g].name.clone()).collect();
                let picks = self.own_picks();
                match change {
                    Change::Move { from, to } => picks.move_category(&names.iter().map(String::as_str).collect::<Vec<_>>(), from, to),
                    Change::Hide(places, true) => picks.hidden.extend(places.into_iter().map(|p| names[p].clone())),
                    Change::Hide(places, false) => picks.hidden.retain(|h| !places.iter().any(|p| names[*p] == *h)),
                }
                self.save_picks();
                self.arrange();
                if self.view == View::All {
                    self.update_rows();
                }
            }
            Act::Version(n) => {
                // A film goes on where the copy that is playing is, or where the selected one was left.
                let key = |n: usize| data::key(&self.account.id, self.playlist.item(n).url);
                let copies = data::versions(&self.playlist, n);
                let now = copies.iter().find_map(|c| self.position_of(&key(*c)));
                let left = || copies.iter().filter_map(|c| self.history.get(&key(*c))).max_by_key(|e| e.last).and_then(Watched::resume);
                let start = now.or_else(left).map_or(Start::Resume, Start::At);
                self.play_item(n, start);
            }
            Act::CheckSpeed(n) => {
                let i = self.playlist.item(n);
                let (url, ctx) = (i.url.to_string(), self.ctx.clone());
                let check = SpeedCheck { key: data::key(&self.account.id, i.url), cancel: Default::default(), result: Default::default() };
                let (cancel, result) = (check.cancel.clone(), check.result.clone());
                std::thread::spawn(move || {
                    let speed = net::check_speed(&url, &cancel);
                    *result.lock().unwrap() = Some(speed);
                    ctx.request_repaint();
                });
                self.speed = Some(check);
            }
            Act::DownloadAndPlay(n) => self.download_and_play(n),
            Act::Mark(items, watched) => self.mark(items, watched),
            Act::Forget(key) => {
                self.history.entries.retain(|e| e.key != key);
                self.save_history_after_delete();
                // The next title takes its place in the history. Elsewhere the same one stays selected.
                let row = self.selected;
                self.update_rows();
                self.selected = row.and_then(|r| Some(r.min(self.rows.len().checked_sub(1)?)));
            }
            Act::ClearHistory => {
                let own = format!("{}/", self.account.id);
                self.history.entries.retain(|e| !e.key.starts_with(&own));
                self.save_history_after_delete();
                self.own_picks().series.clear();
                self.extras.news.clear();
                self.save_picks();
                self.update_rows();
            }
        }
    }

    fn play_item(&mut self, n: usize, start: Start) {
        let i = self.playlist.item(n);
        let (title, guide, url) = (i.title.to_string(), i.guide_id.to_string(), i.url.to_string());
        self.play(data::key(&self.account.id, i.url), title, i.is_live(), guide, Source::Link(url), start);
    }

    pub(crate) fn download_and_play(&mut self, n: usize) {
        let key = data::key(&self.account.id, self.playlist.item(n).url);
        if let Some(f) = self.downloads.get(&key).filter(|f| f.done) {
            let (path, title) = (f.path.clone(), self.playlist.item(n).title.to_string());
            self.play(key, title, false, String::new(), Source::File(path), Start::Resume);
            return;
        }
        self.start_download(n);
        self.play_when_ready = self.download.as_ref().is_some_and(|d| d.key == key);
    }

    fn start_download(&mut self, n: usize) {
        let i = self.playlist.item(n);
        if i.is_live() {
            return;
        }
        if let Some(d) = &self.download {
            self.status = format!("Another download is running: {}", d.title);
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
            if ui.button("Settings…").clicked() {
                self.settings_open = true;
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
            ui.separator();
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.small(format!("IPanaTV {}", update::VERSION));
                if let Some(end) = self.account.expires {
                    let (text, soon) = subscription(end, now());
                    let text = RichText::new(text).small();
                    ui.label(if soon { text.color(ui.visuals().warn_fg_color) } else { text });
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(Local::now().format("%a %d %b %Y  %H:%M").to_string()));
        });
    }

    fn sidebar(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        // Within a series, the place it was opened from stays marked.
        let here = match (&self.view, &self.back) {
            (View::Show(_), Some((view, ..))) => view.clone(),
            (view, _) => view.clone(),
        };
        let waiting = self.own_history().filter(|(_, e)| e.resume().is_some()).count();
        let watched = self.own_history().filter(|(_, e)| !e.marked()).count();
        let mut entry = |ui: &mut Ui, view: View, name: &str, count: usize| {
            let text = RichText::new(format!("{name}  ({count})"));
            let button = ui.add(Button::selectable(here == view, text).truncate().min_size(egui::vec2(ui.available_width(), 0.0)));
            if button.clicked() {
                acts.push(Act::Show(view));
            }
            button
        };
        entry(ui, View::Favourites, "★ Favourites", self.favourites.len());
        entry(ui, View::Continue, "Continue watching", waiting);
        let button = entry(ui, View::History, "Watch history", watched);
        let news = self.news();
        if !news.is_empty() {
            self.news_badge(ui, &button, &news);
            let names: Vec<String> = news.iter().map(|(n, p)| format!("{}: {} new", self.playlist.shows[*n].name, p.new)).collect();
            button.on_hover_text(format!("New episodes\n{}", names.join("\n")));
        }
        ui.separator();
        let section = self.section();
        let mut chosen = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = 7.0;
            ui.spacing_mut().item_spacing.x = 2.0;
            let browsing = !matches!(here, View::Favourites | View::Continue | View::History);
            for s in Section::EVERY {
                let any = self.playlist.groups.iter().any(|g| g.count(s) > 0);
                if ui.add_enabled(any, Button::selectable(browsing && s == section, s.name())).clicked() {
                    chosen = Some(Act::Section(s));
                }
            }
        });
        let all = ["All channels", "All movies", "All series", "All titles"][section as usize];
        entry(ui, View::All, all, self.titles(section));
        acts.extend(chosen);
        ui.horizontal(|ui| {
            let hidden = self.hidden.iter().filter(|h| **h).count();
            let tip = format!("Hide, show and reorder categories ({hidden} hidden)");
            if ui.selectable_label(self.edit_groups, if self.edit_groups { "Done" } else { "Edit" }).on_hover_text(tip).clicked() {
                self.edit_groups = !self.edit_groups;
            }
            ui.add(TextEdit::singleline(&mut self.group_search).hint_text("Find a category").desired_width(f32::INFINITY));
        });
        let words = data::words(&self.group_search);
        // Each with its place among all categories.
        let fits = |g: usize| self.playlist.groups[g].count(section) > 0 && (self.edit_groups || !self.hidden[g]) && data::has_words(&self.playlist.groups[g].search, &words);
        let shown: Vec<(usize, usize)> = self.groups.iter().copied().enumerate().filter(|(_, g)| fits(*g)).collect();
        if self.edit_groups {
            ui.horizontal(|ui| {
                for (hide, name) in [(true, "Hide all"), (false, "Show all")] {
                    if ui.button(name).on_hover_text("Everything in the list below. Use the search to pick, for example, one country").clicked() {
                        acts.push(Act::Categories(Change::Hide(shown.iter().map(|(place, _)| *place).collect(), hide)));
                    }
                }
            });
        }
        let height = ui.spacing().interact_size.y.max(ui.text_style_height(&egui::TextStyle::Button) + 10.0);
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, height, shown.len(), |ui, range| {
            for at in range {
                let (place, n) = shown[at];
                let g = &self.playlist.groups[n];
                if !self.edit_groups {
                    let view = View::Group(g.name.clone());
                    let text = RichText::new(format!("{}  ({})", g.name, g.count(section)));
                    let button = ui.add(Button::selectable(here == view, text).truncate().min_size(egui::vec2(ui.available_width(), 0.0)));
                    if button.clicked() {
                        acts.push(Act::Show(view));
                    }
                    button.context_menu(|ui| {
                        if ui.button("Move to the top").clicked() {
                            acts.push(Act::Categories(Change::Move { from: place, to: 0 }));
                        }
                        if ui.button("Hide").clicked() {
                            acts.push(Act::Categories(Change::Hide(vec![place], true)));
                        }
                    });
                    continue;
                }
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), height), Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    ui.spacing_mut().button_padding.x = 5.0;
                    let mut go = |ui: &mut Ui, on: bool, name: &str, tip: &str, to: usize| {
                        if ui.add_enabled(on, Button::new(name)).on_hover_text(tip).clicked() {
                            acts.push(Act::Categories(Change::Move { from: place, to }));
                        }
                    };
                    // A step goes past the next one on screen. Others may lie between them.
                    let beside = |n: usize| shown.get(n).map_or(place, |s| s.0);
                    go(ui, at + 1 < shown.len(), "↓", "Move down", beside(at + 1));
                    go(ui, at > 0, "↑", "Move up", beside(at.wrapping_sub(1)));
                    go(ui, at > 0 || (!words.is_empty() && place > 0), "Top", "Move to the top", 0);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let mut on = !self.hidden[n];
                        if ui.checkbox(&mut on, "").on_hover_text("Show this category").changed() {
                            acts.push(Act::Categories(Change::Hide(vec![place], !on)));
                        }
                        ui.add(Label::new(&g.name).truncate()).on_hover_text(&g.name);
                    });
                });
            }
        });
    }

    fn table(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let history = self.in_history();
        let seen = self.opened_keys();
        let (new, mut on_screen) = (self.new_items(), vec![]);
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
                        let Row::Past(n) = self.rows[r] else { return };
                        let e = &self.history.entries[n];
                        let logo = self.found[r].map_or("", |n| self.playlist.item(n).logo);
                        row.col(|ui| thumb(ui, &mut self.images, logo, &e.title, || about(&self.playlist, self.found[r]?)));
                        row.col(|ui| cell(ui, &watched_text(e)));
                        row.col(|ui| cell(ui, &when(e.last, "%Y-%m-%d %H:%M")));
                    } else if let Row::Show(n) = self.rows[r] {
                        let star = self.is_favourite(self.rows[r]);
                        let show = &self.playlist.shows[n];
                        row.col(|ui| {
                            if ui.add(Button::new(if star { "★" } else { "☆" }).frame(false)).on_hover_text("Favourite").clicked() {
                                acts.push(Act::FavouriteShow(n));
                            }
                            thumb(ui, &mut self.images, self.playlist.show_logo(n), &show.name, || About::show(&show.name));
                        });
                        row.col(|ui| cell(ui, &self.show_note(n, &seen)));
                        row.col(|ui| cell(ui, &self.playlist.groups[show.group].name));
                    } else if let Row::Item(n) = self.rows[r] {
                        let i = self.playlist.item(n);
                        let star = self.is_favourite(self.rows[r]);
                        row.col(|ui| {
                            if ui.add(Button::new(if star { "★" } else { "☆" }).frame(false)).on_hover_text("Favourite").clicked() {
                                acts.push(Act::Favourite(n));
                            }
                            thumb(ui, &mut self.images, i.logo, i.title, || about(&self.playlist, n));
                        });
                        row.col(|ui| {
                            // Rows at the edge are drawn too, but cannot be read.
                            if ui.clip_rect().contains(ui.max_rect().center()) {
                                on_screen.push(n);
                            }
                            if i.is_live() {
                                cell(ui, self.guide.on_now(i.guide_id, time).map_or("", |p| p.title));
                            } else if let Some(e) = self.history.get(&data::key(&self.account.id, i.url)) {
                                cell(ui, &watched_text(e));
                            } else if new.contains(&n) {
                                ui.colored_label(ui.visuals().warn_fg_color, "New");
                            }
                        });
                        row.col(|ui| cell(ui, &self.playlist.groups[i.group].name));
                    }
                    let response = row.response();
                    response.context_menu(|ui| self.title_menu(ui, r, acts));
                    if opened(&response) {
                        acts.push(Act::Play { row: r, start: Start::Resume });
                    } else if response.clicked() {
                        acts.push(Act::Select(r));
                    }
                });
            });
        self.extras.on_screen = on_screen;
    }

    fn grid(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let gap = ui.spacing().item_spacing;
        let cell = COVER + egui::vec2(0.0, COVER_TEXT);
        self.columns = (((ui.available_width() - 16.0 + gap.x) / (cell.x + gap.x)) as usize).max(1);
        let columns = self.columns;
        let seen = self.opened_keys();
        let (new, mut on_screen) = (self.new_items(), vec![]);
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
                        let list = &self.playlist;
                        let (title, logo, note) = match self.rows[r] {
                            Row::Past(n) => {
                                let e = &self.history.entries[n];
                                (e.title.as_str(), self.found[r].map_or("", |n| list.item(n).logo), watched_text(e))
                            }
                            Row::Item(n) => {
                                let i = list.item(n);
                                (i.title, i.logo, self.history.get(&data::key(&self.account.id, i.url)).filter(|e| !e.live).map(watched_text).unwrap_or_else(|| if new.contains(&n) { "New".into() } else { String::new() }))
                            }
                            Row::Show(n) => (list.shows[n].name.as_str(), list.show_logo(n), self.show_note(n, &seen)),
                        };
                        let (rect, response) = ui.allocate_exact_size(cell, Sense::click());
                        if let Row::Item(n) = self.rows[r]
                            && ui.clip_rect().contains(rect.center())
                        {
                            on_screen.push(n);
                        }
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
                        if self.selected == Some(r) {
                            ui.painter().rect_filled(rect.expand(3.0), 6.0, ui.visuals().selection.bg_fill);
                        } else if response.hovered() {
                            ui.painter().rect_filled(rect.expand(3.0), 6.0, ui.visuals().widgets.hovered.weak_bg_fill);
                        }
                        self.images.paint(ui, egui::Rect::from_min_size(rect.min, COVER), logo, title, || match self.rows[r] {
                            Row::Show(n) => About::show(&list.shows[n].name),
                            Row::Item(n) => about(list, n),
                            Row::Past(_) => about(list, self.found[r]?),
                        });
                        if !self.in_history() && self.is_favourite(self.rows[r]) {
                            let at = rect.min + egui::vec2(COVER.x - 16.0, 16.0);
                            ui.painter().circle_filled(at, 13.0, egui::Color32::from_black_alpha(180));
                            ui.painter().text(at, egui::Align2::CENTER_CENTER, "★", egui::FontId::proportional(18.0), egui::Color32::GOLD);
                        }
                        let text = egui::Rect::from_min_max(rect.min + egui::vec2(2.0, COVER.y + 2.0), rect.max);
                        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(text).layout(Layout::top_down(Align::Min)));
                        inner.spacing_mut().item_spacing.y = 0.0;
                        inner.add(Label::new(title).selectable(false).truncate());
                        inner.add(Label::new(RichText::new(note).small().weak()).selectable(false).truncate());
                        let response = response.on_hover_text(title);
                        response.context_menu(|ui| self.title_menu(ui, r, acts));
                        if opened(&response) {
                            acts.push(Act::Play { row: r, start: Start::Resume });
                        } else if response.clicked() {
                            acts.push(Act::Select(r));
                        }
                    }
                });
            }
        });
        self.grid_top = out.state.clamped_offset().y;
        self.extras.on_screen = on_screen;
    }

    /// What a right click on a title offers.
    fn title_menu(&self, ui: &mut Ui, r: usize, acts: &mut Vec<Act>) {
        let Some(row) = self.rows.get(r).copied() else { return };
        if let Row::Show(n) = row {
            if ui.button("Show the episodes").clicked() {
                acts.push(Act::Open(n));
            }
        } else if self.item_at(r).is_some() && ui.button("Play").clicked() {
            acts.push(Act::Play { row: r, start: Start::Resume });
        }
        if let Some(pick) = self.show_at(r).map(Row::Show).or(self.item_at(r).map(Row::Item)) {
            let name = if self.is_favourite(pick) { "Remove from favourites" } else { "Add to favourites" };
            if ui.button(name).clicked() {
                acts.extend(favourite(pick));
            }
        }
        self.watched_menu(ui, row, self.item_at(r), acts);
        // Also from the ordinary lists, where the watched part is shown.
        let key = if let Row::Show(_) = row { None } else { Some(self.key_of(row)) };
        if let Some(e) = key.and_then(|k| self.history.get(&k)).filter(|e| !e.marked()) {
            let tip = "Also forgets where you stopped";
            if ui.button("Remove from history").on_hover_text(tip).clicked() {
                acts.push(Act::Forget(e.key.clone()));
            }
        }
    }

    /// The selected title: its cover, and the TV guide for a channel.
    fn details(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        if let Some(show) = self.selected.and_then(|r| self.show_at(r)) {
            return self.show_details(ui, show, acts);
        }
        let Some(n) = self.selected.and_then(|r| self.item_at(r)) else {
            ui.weak("Select a title to see its cover, or a live channel to see its TV guide.");
            ui.allocate_space(ui.available_size());
            return;
        };
        self.choices(ui, n, acts);
        let item = self.playlist.item(n);
        let (logo, title) = (item.logo.to_string(), item.title.to_string());
        let (width, height) = (ui.available_width(), ui.available_height() - 4.0);
        let size = if item.is_live() { egui::vec2(width * 0.28, 110.0) } else { egui::vec2(width * 0.4, width * 0.6) };
        let size = size * (height / size.y).clamp(0.0, 1.0);
        ui.horizontal_top(|ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            self.images.paint(ui, rect, &logo, &title, || about(&self.playlist, n));
            let item = self.playlist.item(n);
            ui.vertical(|ui| self.programmes(ui, item));
        });
    }

    fn show_details(&mut self, ui: &mut Ui, n: usize, acts: &mut Vec<Act>) {
        let (next, started) = self.next_up(n);
        let progress = self.progress(n, &self.opened_keys()).text();
        let show = &self.playlist.shows[n];
        let (width, height) = (ui.available_width(), ui.available_height() - 4.0);
        let size = egui::vec2(width * 0.4, width * 0.6);
        let size = size * (height / size.y).clamp(0.0, 1.0);
        ui.horizontal_top(|ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            self.images.paint(ui, rect, self.playlist.show_logo(n), &show.name, || About::show(&show.name));
            ui.vertical(|ui| {
                ui.add(Label::new(RichText::new(&show.name).heading()).wrap());
                ui.weak(&self.playlist.groups[show.group].name);
                ui.label(show.size());
                if let Some(text) = progress {
                    ui.label(text);
                } else if started > 0 {
                    ui.label("Started");
                }
                if ui.button("Show the episodes").on_hover_text("Enter").clicked() {
                    acts.push(Act::Open(n));
                }
                if let Some(next) = next
                    && ui.add(Button::new(format!("▶ {}", self.playlist.item(next).title)).truncate()).clicked()
                {
                    acts.push(Act::Episode(next));
                }
            });
        });
    }

    /// The name of the open series and its seasons.
    fn show_header(&mut self, ui: &mut Ui, n: usize, acts: &mut Vec<Act>) {
        let show = &self.playlist.shows[n];
        ui.horizontal(|ui| {
            if ui.button("← Back").on_hover_text("Backspace, or the back button of the mouse").clicked() {
                acts.push(Act::Back);
            }
            let star = self.is_favourite(Row::Show(n));
            if ui.button(if star { "★" } else { "☆" }).on_hover_text("The whole series as a favourite").clicked() {
                acts.push(Act::FavouriteShow(n));
            }
            ui.add(Label::new(RichText::new(&show.name).heading()).truncate()).on_hover_text(show.size());
        });
        let seasons = show.seasons();
        let news = self.seasons_with_news(n);
        if seasons.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                let all = std::iter::once(None).chain(seasons.into_iter().map(Some));
                for s in all {
                    let name = s.map_or("All seasons".to_string(), |s| if s == 0 { "Specials".into() } else { format!("Season {s}") });
                    let button = ui.selectable_label(self.season == s && self.search.trim().is_empty(), name);
                    if s.is_some_and(|s| news.contains(&s)) {
                        extras::dot(ui, button.rect);
                    }
                    if button.clicked() {
                        self.search.clear();
                        acts.push(Act::Season(s));
                    }
                }
            });
        }
    }

    fn sort_bar(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        ui.horizontal(|ui| {
            let (now, down) = (self.settings.sort, self.settings.descending);
            ui.weak("Sort by");
            let name = |s: Sort| if s == Sort::Playlist && self.view == View::Favourites { "My order" } else { s.name() };
            egui::ComboBox::from_id_salt("sort").width(120.0).selected_text(name(now)).show_ui(ui, |ui| {
                for s in Sort::EVERY {
                    let on = s != Sort::Added || self.numbered;
                    let line = ui.add_enabled(on, Button::selectable(s == now, name(s)));
                    let line = line.on_disabled_hover_text("This playlist does not tell what was added when");
                    let line = match s {
                        Sort::Added => line.on_hover_text("By the numbers that the provider gives to new titles"),
                        Sort::Year => line.on_hover_text("If the title has a year, as in \"Film (2024)\""),
                        _ => line,
                    };
                    if line.clicked() {
                        acts.push(Act::Sort(s, s.usually_down()));
                    }
                }
            });
            if ui.button(now.directions()[down as usize]).on_hover_text("Change the direction").clicked() {
                acts.push(Act::Sort(now, !down));
            }
            ui.weak("Show");
            egui::ComboBox::from_id_salt("only").width(100.0).selected_text(self.only.name()).show_ui(ui, |ui| {
                for o in Only::EVERY {
                    if ui.selectable_label(o == self.only, o.name()).clicked() {
                        acts.push(Act::Only(o));
                    }
                }
            });
        });
    }

    /// Other copies of the title, and whether the connection is fast enough for it.
    fn choices(&mut self, ui: &mut Ui, n: usize, acts: &mut Vec<Act>) {
        if self.versions.0 != Some(n) {
            self.versions = (Some(n), data::versions(&self.playlist, n));
        }
        let item = self.playlist.item(n);
        let key = data::key(&self.account.id, item.url);
        if self.versions.1.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Versions");
                for v in self.versions.1.iter().take(12) {
                    let i = self.playlist.item(*v);
                    let quality = data::quality(i.title);
                    let name = if quality.is_empty() { "Standard" } else { &quality };
                    let on = self.position_of(&data::key(&self.account.id, i.url)).is_some();
                    let tip = format!("{}\n{}", i.title, self.playlist.groups[i.group].name);
                    if ui.selectable_label(on, name).on_hover_text(tip).clicked() && !on {
                        acts.push(Act::Version(*v));
                    }
                }
            });
        }
        if item.is_live() {
            return;
        }
        let check = self.speed.as_ref().filter(|c| c.key == key);
        let running = self.speed.as_ref().is_some_and(|c| c.result.lock().unwrap().is_none());
        ui.horizontal_wrapped(|ui| {
            let free = !running && self.playing.is_none() && self.download.is_none();
            let button = ui.add_enabled(free, Button::new("Check speed")).on_hover_text("Takes 8 seconds");
            if button.on_disabled_hover_text("Stop the video and the download first: they would share the speed").clicked() {
                acts.push(Act::CheckSpeed(n));
            }
            match check.map(|c| c.result.lock().unwrap().clone()) {
                None => {}
                Some(None) => drop(ui.weak("Checking…")),
                Some(Some(Err(e))) => drop(ui.weak(format!("Could not check: {e}."))),
                Some(Some(Ok(s))) => {
                    let watched = self.history.get(&key).map_or(0, |e| e.length);
                    let length = if let media::Length::Ms(ms) = s.length { ms } else { watched };
                    ui.label(media::verdict(s.rate, s.size, length));
                    if s.length == media::Length::AtEnd {
                        ui.label("A download of this file only plays once it is complete.");
                    }
                    if s.rate < media::needed(s.size, length) * 1.3 && ui.add_enabled(free, Button::new("Download and play when ready")).clicked() {
                        acts.push(Act::DownloadAndPlay(n));
                    }
                }
            }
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
            let ready = match self.download_wait() {
                _ if self.position_of(&d.key).is_some() => String::new(),
                Some(0.0) => ", can be watched now".into(),
                Some(s) => format!(", can be watched in {}", media::minutes(s)),
                None if p.length == media::Length::AtEnd => ", can be watched when complete".into(),
                None => String::new(),
            };
            ui.horizontal(|ui| {
                if ui.button("Stop download").clicked() {
                    d.stop();
                }
                if self.playing.is_none() {
                    ui.checkbox(&mut self.play_when_ready, "Play when ready");
                }
                let done = if p.total > 0 { p.bytes as f32 / p.total as f32 } else { 0.0 };
                let mb = |b: u64| b / 1_000_000;
                let left = if p.rate > 0.0 && p.total > p.bytes { format!(", {} left", data::clock(((p.total - p.bytes) as f64 / p.rate * 1000.0) as i64)) } else { String::new() };
                let text = format!("{} of {} MB, {}{left}{ready} – {}", mb(p.bytes), mb(p.total), media::speed(p.rate), d.title);
                ui.add(egui::ProgressBar::new(done).text(text));
            });
        }
        ui.horizontal(|ui| {
            let row = self.selected;
            let show = row.and_then(|r| self.show_at(r));
            let item = row.and_then(|r| self.item_at(r)).map(|n| self.playlist.item(n));
            let film = item.is_some_and(|i| !i.is_live());
            let key = item.map(|i| data::key(&self.account.id, i.url)).unwrap_or_default();
            let resume = self.history.get(&key).and_then(Watched::resume);
            let play = resume.map_or("▶ Play".to_string(), |ms| format!("▶ Resume at {}", data::clock(ms)));
            if let Some(show) = show {
                if ui.button("Show the episodes").on_hover_text("Enter").clicked() {
                    acts.push(Act::Open(show));
                }
            } else if ui.add_enabled(item.is_some(), Button::new(play)).clicked() {
                acts.push(Act::Play { row: row.unwrap(), start: Start::Resume });
            }
            if resume.is_some() && ui.button("Start over").clicked() {
                acts.push(Act::Play { row: row.unwrap(), start: Start::Beginning });
            }
            let pick = show.map(Row::Show).or(row.and_then(|r| self.item_at(r)).map(Row::Item));
            let star = pick.is_some_and(|p| self.is_favourite(p));
            if ui.add_enabled(pick.is_some(), Button::new(if star { "★ Favourite" } else { "☆ Favourite" })).on_hover_text("S").clicked() {
                acts.extend(pick.and_then(favourite));
            }
            if let (true, true, Some(row)) = (self.view == View::Favourites && self.settings.sort == Sort::Playlist && !self.settings.descending && self.only == Only::Everything, self.search.trim().is_empty(), row) {
                for (on, name, to) in [(row > 0, "↑", row.wrapping_sub(1)), (row + 1 < self.rows.len(), "↓", row + 1)] {
                    if ui.add_enabled(on, Button::new(name)).on_hover_text("Move in the favourites").clicked() {
                        acts.push(Act::MoveFavourite { row, to });
                    }
                }
            }
            if ui.add_enabled(film && self.download.is_none(), Button::new("Download")).clicked() {
                acts.push(Act::Download(row.unwrap()));
            }
            if film && self.downloads.get(&key).is_some() && ui.button("Watch download").clicked() {
                acts.push(Act::PlayFile(row.unwrap()));
            }
            if self.in_history() {
                let entry = row.and_then(|r| self.entry_at(r));
                if ui.add_enabled(entry.is_some(), Button::new("Remove from history")).clicked() {
                    acts.push(Act::Forget(entry.unwrap().key.clone()));
                }
                if ui.add_enabled(self.own_history().next().is_some(), Button::new("Clear history…")).clicked() {
                    self.confirm_clear = true;
                }
            }
            ui.separator();
            ui.label(format!("{} title{}", self.rows.len(), if self.rows.len() == 1 { "" } else { "s" }));
            ui.add(Label::new(&self.status).truncate());
        });
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        egui::Modal::new(egui::Id::unique("settings")).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.heading("Settings");
            ui.add_space(6.0);
            ui.label("How much video is fetched ahead, in seconds");
            let settings = &mut self.settings;
            for (name, value, choices) in [("Live channels", &mut settings.live_buffer, store::LIVE_BUFFERS), ("Films and episodes", &mut settings.film_buffer, store::FILM_BUFFERS)] {
                ui.horizontal(|ui| {
                    ui.add_sized([150.0, 20.0], Label::new(name));
                    for s in choices {
                        ui.selectable_value(value, s, format!("{s} s"));
                    }
                });
            }
            ui.add_space(4.0);
            ui.weak("Less starts sooner and changes channels faster. More rides out short slow moments, but not a provider that is always too slow. It applies from the next title you play.");
            ui.add_space(8.0);
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Refresh the playlist and the TV guide");
                egui::ComboBox::from_id_salt("refresh").width(210.0).selected_text(store::refresh_name(self.settings.refresh_hours)).show_ui(ui, |ui| {
                    for h in store::REFRESH_HOURS {
                        ui.selectable_value(&mut self.settings.refresh_hours, h, store::refresh_name(h));
                    }
                });
            });
            ui.weak("The time counts from the last refresh, also while the app is closed. It waits while something is playing. The buttons at the top refresh at once.");
            ui.add_space(8.0);
            ui.separator();
            let find = ui.checkbox(&mut self.settings.find_covers, "Look for missing covers in public film databases");
            find.on_hover_text("Only for titles whose own cover does not load. What is found is kept on this computer");
            ui.weak("Off unless you turn it on. It sends the names of the titles you scroll past, for example \"Alex\", to TVmaze or TMDB. Your playlist, links, username, password and history are never sent.");
            if self.settings.find_covers {
                ui.horizontal(|ui| {
                    ui.label("TMDB API key (optional)");
                    ui.add(TextEdit::singleline(&mut self.settings.tmdb_key).password(true).hint_text("only series are found without it").desired_width(260.0));
                });
                ui.weak("Series come from TVmaze (tvmaze.com) without a key. Films need a free key of your own from themoviedb.org, which is then used for series too. This product uses the TMDB API but is not endorsed or certified by TMDB.");
            }
            ui.add_space(8.0);
            ui.separator();
            ui.label(format!("Updates (this is version {})", update::VERSION));
            ui.checkbox(&mut self.settings.update_check, "Look for a new version when the app opens");
            ui.add_enabled(self.settings.update_check, egui::Checkbox::new(&mut self.settings.update_auto, "Update automatically, after I close the app"));
            ui.horizontal(|ui| {
                if ui.button("Look now").clicked() {
                    self.updates.dismissed = false;
                    self.look_for_update(true);
                }
                match self.updates.stage() {
                    update::Stage::None => {}
                    update::Stage::UpToDate => drop(ui.weak("You have the latest version.")),
                    update::Stage::Available(r) => drop(ui.label(format!("Version {} is available.", r.version))),
                    update::Stage::Downloading(r, _) => drop(ui.label(format!("Downloading version {}…", r.version))),
                    update::Stage::Ready(r) => drop(ui.label(format!("Version {} is installed when you close the app.", r.version))),
                    update::Stage::Failed(e) => drop(ui.weak(e)),
                }
            });
            let stage = self.updates.stage();
            if let update::Stage::Downloading(r, got) = &stage {
                update_bar(ui, *got, r.size);
            }
            ui.horizontal_wrapped(|ui| self.update_buttons(ui, &stage));
            ui.weak("Updates come from the app's page on GitHub. Nothing about you or your playlists is sent.");
            if let [Some(window), list] = self.opened {
                let list = list.map_or(String::new(), |l| format!(", and your playlist after {l:.1} s"));
                ui.add_space(8.0);
                ui.separator();
                ui.weak(format!("This time the window was ready {window:.1} s after the program started{list}. If it felt longer, the rest was Windows checking the program first."));
            }
            ui.add_space(8.0);
            if ui.button("Close").clicked() {
                self.settings_open = false;
                self.settings.save();
            }
        });
    }

    /// A small message in the corner away from the video. It never takes the keyboard.
    /// Closes the app when the user has chosen to restart for an update that is ready. It opens again
    /// by itself. If something started to play meanwhile, it waits for that.
    fn restart_when_ready(&mut self, ctx: &egui::Context) {
        self.updates.streaming.store(self.playing.is_some(), std::sync::atomic::Ordering::Relaxed);
        if self.updates.now && self.playing.is_none() && matches!(self.updates.stage(), update::Stage::Ready(_)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// The choices for a new version: at once with a restart, or after the app has been closed.
    fn update_buttons(&mut self, ui: &mut Ui, stage: &update::Stage) {
        use update::Stage;
        match stage {
            Stage::Available(r) if update::can_install() => {
                for (name, now, tip) in [("Update and restart", true, "Downloads it, then closes the app, installs it and opens the app again"), ("When I close the app", false, "Downloads it now and installs it after you close the app")] {
                    if ui.button(name).on_hover_text(tip).clicked() {
                        self.updates.now = now;
                        let ctx = ui.ctx().clone();
                        self.updates.fetch(r.clone(), move || ctx.request_repaint());
                    }
                }
            }
            Stage::Available(_) => drop(ui.weak(format!("Get it from {}", update::PAGE))),
            Stage::Downloading(..) => {
                ui.checkbox(&mut self.updates.now, "Restart when it is ready").on_hover_text("If something is playing then, it waits until you stop it");
            }
            Stage::Ready(_) if ui.button("Restart now").on_hover_text("Installs the update and opens the app again. If something is playing, your place is kept").clicked() => {
                if self.playing.is_some() {
                    self.close_player();
                }
                self.updates.now = true;
            }
            _ => {}
        }
    }

    fn update_toast(&mut self, ctx: &egui::Context) {
        use update::Stage;
        let stage = self.updates.stage();
        if self.updates.dismissed {
            return;
        }
        let text = match &stage {
            Stage::Available(r) => format!("IPanaTV {} is available", r.version),
            Stage::Downloading(r, _) => format!("Downloading IPanaTV {}…", r.version),
            Stage::Ready(r) => format!("IPanaTV {} is installed when you close the app", r.version),
            Stage::Failed(e) => e.clone(),
            Stage::None | Stage::UpToDate => return,
        };
        egui::Area::new(egui::Id::unique("update")).anchor(egui::Align2::LEFT_BOTTOM, [12.0, -56.0]).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(330.0);
                ui.label(text);
                if let Stage::Downloading(r, got) = &stage {
                    update_bar(ui, *got, r.size);
                }
                ui.horizontal_wrapped(|ui| {
                    self.update_buttons(ui, &stage);
                    self.updates.dismissed = ui.button(if matches!(stage, Stage::Available(_)) { "Later" } else { "OK" }).clicked();
                });
            });
        });
    }

    fn browse(&mut self, ui: &mut Ui, status: Option<&vlc::Status>) {
        let mut acts = vec![];
        let modal = self.playlists.is_some() || self.confirm_clear || self.settings_open;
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
                acts.push(Act::Play { row, start: Start::Resume });
            }
            if press(Key::S) {
                let pick = at.and_then(|r| self.show_at(r).map(Row::Show).or(self.item_at(r).map(Row::Item)));
                acts.extend(pick.and_then(favourite));
            }
        }
        if let (View::Show(_), false) = (&self.view, modal)
            && ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Extra1) || !typing && i.key_pressed(Key::Backspace))
        {
            acts.push(Act::Back);
        }
        ui.add_enabled_ui(!modal, |ui| {
            Panel::top("top").show(ui, |ui| self.top_bar(ui));
            Panel::bottom("bottom").show(ui, |ui| self.bottom_bar(ui, &mut acts));
            Panel::left("groups").resizable(true).default_size(240.0).show(ui, |ui| self.sidebar(ui, &mut acts));
            // The video and the guide are beside the list and grow with the window.
            let room = ui.available_width();
            let width = (room * self.settings.side).min(room - 260.0).max(300.0);
            let side = Panel::right("side").resizable(false).exact_size(width).show(ui, |ui| {
                // In a space of its own, so that nothing in it can widen the panel and move the video.
                let rect = ui.available_rect_before_wrap();
                ui.allocate_rect(rect, Sense::hover());
                let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)));
                if let Some(s) = status.filter(|_| self.playing.is_some()) {
                    self.player_side(ui, s, modal);
                }
                self.details(ui, &mut acts);
            });
            egui::CentralPanel::default().show(ui, |ui| {
                let open = if let View::Show(n) = self.view { Some(n) } else { None };
                if let Some(n) = open {
                    self.show_header(ui, n, &mut acts);
                }
                let hint = if open.is_some() { "Search the episodes" } else if !matches!(self.view, View::Group(_)) { ["Search channels", "Search movies", "Search series", "Search titles"][if self.view == View::All { self.section() as usize } else { 3 }] } else { "Search in this category" };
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
                if self.sortable() {
                    self.sort_bar(ui, &mut acts);
                }
                let elsewhere = self.rows.is_empty() && !self.search.trim().is_empty() && matches!(self.view, View::All | View::Group(_)) && (self.view != View::All || self.section() != Section::All);
                if elsewhere {
                    ui.horizontal(|ui| {
                        ui.label("Nothing found here.");
                        if ui.button("Search in everything").clicked() {
                            acts.push(Act::Section(Section::All));
                        }
                    });
                }
                if self.view == View::History {
                    self.news_bar(ui, &mut acts);
                }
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
        self.settings_window(ui.ctx());
        self.restart_when_ready(ui.ctx());
        self.look_at_episodes(ui.ctx(), modal);
        if !modal {
            self.update_toast(ui.ctx());
        }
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
fn favourite(row: Row) -> Option<Act> {
    match row {
        Row::Item(n) => Some(Act::Favourite(n)),
        Row::Show(n) => Some(Act::FavouriteShow(n)),
        Row::Past(_) => None,
    }
}

/// What to look for if a title has no cover of its own. An episode gets that of its series.
fn about(list: &Playlist, n: usize) -> Option<About> {
    match (list.show_of(n), list.item(n)) {
        (Some(show), _) => About::show(&list.shows[show].name),
        (None, i) if i.is_live() => None,
        (None, i) => About::film(i.title),
    }
}

fn thumb(ui: &mut Ui, images: &mut images::Images, logo: &str, title: &str, about: impl FnOnce() -> Option<About>) {
    let (rect, _) = ui.allocate_exact_size(THUMB, Sense::hover());
    images.paint(ui, rect, logo, title, about);
    ui.add(Label::new(title).selectable(false).truncate());
}

fn watched_text(e: &Watched) -> String {
    match e {
        e if e.live => "Live".into(),
        e if e.finished() || (e.done && e.resume().is_none()) => "Watched".into(),
        e if e.done => format!("Watched, now at {}", data::clock(e.position)),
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
        self.refresh_when_due();
        if self.opened[0].is_none() {
            self.opened[0] = running_for();
        }
        self.images.enabled = self.settings.images;
        // Not while the key is being typed.
        if !self.settings_open {
            self.images.set_find(self.settings.find_covers.then_some(self.settings.tmdb_key.trim()));
        }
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
        self.updates.install(self.updates.now);
        // Everything is saved. Leave at once rather than wait for a slow stream to close.
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    }
}

/// How old a saved file is.
fn age(file: PathBuf) -> Option<Duration> {
    modified(file)?.elapsed().ok()
}

fn tell_expiry(account: &Account, send: &dyn Fn(bool, What)) {
    if let Some(end) = net::fetch_expiry(account) {
        send(false, What::Expiry(end));
    }
}

/// What to say about the end of a subscription, and whether it needs attention.
pub fn subscription(end: i64, now: i64) -> (String, bool) {
    const DAY: i64 = 86_400;
    match end {
        0 => ("Subscription has no end date".into(), false),
        e if e <= now => (format!("Subscription ended {}", when(e, "%Y-%m-%d")), true),
        e if e < now + 14 * DAY => (format!("Subscription ends {} ({} days left)", when(e, "%Y-%m-%d"), (e - now) / DAY), true),
        e => (format!("Subscription until {}", when(e, "%Y-%m-%d")), false),
    }
}

/// Seconds since Windows started this program.
fn running_for() -> Option<f32> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
    let [created, ended, kernel, user] = &mut t;
    if unsafe { GetProcessTimes(GetCurrentProcess(), created, ended, kernel, user) } == 0 {
        return None;
    }
    // Windows counts tenths of microseconds since 1601.
    let created = (created.dwHighDateTime as u64) << 32 | created.dwLowDateTime as u64;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as u64 / 100 + 116_444_736_000_000_000;
    Some(now.checked_sub(created)? as f32 / 1e7)
}

/// False if the app is already open with the same data. Its window is brought to the front.
fn only_one() -> bool {
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let name = wide(&format!("IPanaTV {:016x}", data::hash(&store::folder().to_string_lossy().to_lowercase())));
    unsafe {
        // Kept until the app ends.
        CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return true;
        }
        let window = FindWindowW(std::ptr::null(), wide("IPanaTV").as_ptr());
        if !window.is_null() {
            if IsIconic(window) != 0 {
                ShowWindow(window, SW_RESTORE);
            }
            SetForegroundWindow(window);
        }
        false
    }
}

fn main() -> eframe::Result {
    if update::installer() {
        return Ok(());
    }
    // Two windows would overwrite each other's watch history. Show the one that is open instead.
    if !only_one() {
        return Ok(());
    }
    std::thread::spawn(update::tidy);
    let icon = egui::IconData { rgba: include_bytes!("../icon.rgba").to_vec(), width: 64, height: 64 };
    let viewport = egui::ViewportBuilder::default().with_title("IPanaTV").with_inner_size([1360.0, 800.0]).with_min_inner_size([900.0, 560.0]).with_icon(icon);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("IPanaTV", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
