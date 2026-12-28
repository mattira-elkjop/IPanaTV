#![windows_subsystem = "windows"]
//! IPanaTV: browse a playlist, watch with the built-in VLC engine, and resume where you stopped.
mod about;
mod browse;
mod extras;
mod icons;
mod images;
mod look;
mod overlay;
mod player_page;
mod playlists;
mod series;
mod settings;
mod skip;
#[cfg(test)]
mod tests;
mod timeline;
mod update;
mod vlc;

pub(crate) use ipanatv_core::{accounts, data, finder, guide, info, intro, media, names, net, now, order, secret, shows, store, subscription, when};
use accounts::Account;
use data::{Playlist, Section};
use guide::Guide;
use eframe::egui::{self, Ui};
use finder::About;
use order::{Only, Sort};
use player_page::{Playing, Start};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, atomic::AtomicBool, mpsc};
use std::time::{Duration, Instant};
use store::{AllPicks, Downloads, History, Picks, Settings, Watched};
use vlc::Source;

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
    /// Of series, from the provider's lists.
    Names(names::Names),
}

#[derive(Clone, PartialEq)]
enum View {
    All,
    Group(String),
    Favourites,
    Continue,
    History,
    Downloads,
    /// The episodes of a series, by its number.
    Show(usize),
}

/// What a line of the list stands for, with its number in the playlist or in the history.
#[derive(Clone, Copy, PartialEq)]
enum Row {
    Item(usize),
    Show(usize),
    Past(usize),
    /// The heading above the episodes of a season.
    Season(u16),
    /// A downloaded file.
    File(usize),
}

enum Act {
    /// Opens a series.
    Open(usize),
    Back,
    /// Goes to a season in the list of episodes.
    Season(u16),
    /// A title by its number in the playlist, whatever the list shows.
    PlayItem(usize, Start),
    Sort(Sort, bool),
    Only(Only),
    Show(View),
    Section(Section),
    Select(usize),
    /// Films and series as a list, or as covers.
    FilmList(bool),
    /// Channels as a TV guide, or as a list.
    GuideView(bool),
    /// Which favourites to show.
    Part(Section),
    /// The programme in the TV guide that is chosen, by the channel's name there and its start.
    Programme(Option<(String, i64)>),
    Play { row: usize, start: Start },
    /// The download with this key.
    PlayFile(String),
    /// A title or a series, not an entry of the history.
    Favourite(Row),
    /// These take a number in the playlist, not a row.
    Download(usize),
    Version(usize),
    CheckSpeed(usize),
    DownloadAndPlay(usize),
    MoveFavourite { row: usize, to: usize },
    Categories(Change),
    Forget(String),
    /// Asks for a name, or for the series to join with this one.
    Dialog(series::Dialog),
    /// Undoes what the user has changed about the series with this key.
    Undo(String, series::Undo),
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
    /// The season at the top of the list, and where the list was when that season was chosen.
    season: Option<u16>,
    season_at: Option<f32>,
    /// It changed by scrolling, so its place beside the list may be out of sight.
    season_moved: bool,
    /// How far each season has been watched, and when that was worked out.
    seasons: Vec<(u16, shows::Progress)>,
    seasons_at: Option<Instant>,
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
    list_top: f32,
    /// The height of a row, with the gap below it.
    list_step: f32,
    selected: Option<usize>,
    scroll_to: Option<usize>,
    /// The row to bring to the top of the list.
    jump: Option<usize>,
    search: String,
    group_search: String,
    status: String,
    /// The page of the settings that is open instead of the lists.
    page: Option<settings::Page>,
    unsaved: bool,
    playlists: playlists::Window,
    look: look::Look,
    /// The colours of what is drawn over the picture.
    over: look::Look,
    /// What programmes are about, and films and series.
    texts: guide::Reader,
    infos: info::Infos,
    /// The title that was chosen last, and since when.
    rested: (String, Instant),
    /// The key of what is playing, and its number in the playlist.
    here: (String, Option<usize>),
    /// Which favourites are shown.
    part: Section,
    programme: Option<(String, i64)>,
    /// The time at the left edge of the TV guide, if the user has moved it, and the seconds it shows.
    guide_from: Option<i64>,
    guide_span: i64,
    /// The TV guide has a menu for the categories, for lack of room beside it.
    guide_menu: bool,
    confirm_clear: bool,
    dialog: Option<series::Dialog>,
    /// What the provider's lists tell about series without a name, and a search for that.
    names: names::Names,
    naming: series::Naming,
    skip: skip::Skip,
    download: Option<net::Download>,
    /// Play the download as soon as it can be watched without stops.
    play_when_ready: bool,
    updates: update::Updates,
    images: images::Images,
    playing: Option<Playing>,
    player: Option<vlc::Player>,
    video: isize,
    /// The controls in full screen, how far they lift the subtitles, and the part cut out of the video.
    overlay: Option<overlay::Overlay>,
    /// The same for the list over the picture.
    list_overlay: Option<overlay::Overlay>,
    skip_overlay: Option<overlay::Overlay>,
    lifted: i32,
    /// What is drawn over the picture that has to show through it, if copying does not work.
    holes: Vec<egui::Rect>,
    copied: bool,
    /// The volume to go back to after silence.
    loud: i32,
    cut: Vec<[i32; 4]>,
    window: isize,
    next_id: u64,
    /// A text field had the keyboard at the end of the last frame.
    typing: bool,
}

fn modified(path: PathBuf) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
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
    let mut bold = fonts.families[&egui::FontFamily::Proportional].clone();
    if let Ok(bytes) = std::fs::read(dir.join("seguisb.ttf")) {
        fonts.font_data.insert("bold".into(), Arc::new(egui::FontData::from_owned(bytes)));
        bold.insert(0, "bold".into());
    }
    fonts.families.insert(egui::FontFamily::Name("bold".into()), bold);
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|s| {
        for font in s.text_styles.values_mut() {
            font.size *= 1.12;
        }
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        // Nothing fades or slides: what is chosen is there at once, also on a slow computer.
        s.animation_time = 0.0;
    });
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        fonts(&cc.egui_ctx);
        let (outbox, inbox) = mpsc::channel();
        let settings = Settings::load();
        let page = settings.accounts.is_empty().then_some(settings::Page::Playlists);
        let wake = || { let ctx = cc.egui_ctx.clone(); move || ctx.request_repaint() };
        let mut app = App {
            ctx: cc.egui_ctx.clone(),
            page,
            unsaved: false,
            playlists: Default::default(),
            look: look::Look::new(settings.background, settings.accent),
            over: look::Look::over_video(settings.accent),
            texts: guide::Reader::new(wake()),
            infos: info::Infos::new(wake()),
            rested: (String::new(), Instant::now()),
            here: Default::default(),
            part: Section::All,
            programme: None,
            guide_from: None,
            guide_span: 0,
            guide_menu: false,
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
            season_at: None,
            season_moved: false,
            list_step: 0.0,
            seasons: vec![],
            seasons_at: None,
            jump: None,
            entered: None,
            only: Only::Everything,
            extras: Default::default(),
            numbered: false,
            after: Default::default(),
            rows: vec![],
            found: vec![],
            columns: 1,
            list_top: 0.0,
            images: images::Images::new(cc.egui_ctx.clone()),
            selected: None,
            scroll_to: None,
            search: String::new(),
            group_search: String::new(),
            status: String::new(),
            confirm_clear: false,
            dialog: None,
            names: Default::default(),
            naming: Default::default(),
            skip: Default::default(),
            download: None,
            play_when_ready: false,
            updates: Default::default(),
            playing: None,
            player: None,
            video: 0,
            overlay: None,
            list_overlay: None,
            skip_overlay: None,
            lifted: 0,
            holes: vec![],
            copied: false,
            loud: 100,
            cut: vec![],
            window: 0,
            next_id: 0,
            typing: false,
        };
        app.dress();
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
        self.listened();
        self.account = account.clone();
        self.names = names::Names::load(&account);
        self.naming.stop();
        (self.naming, self.dialog) = Default::default();
        (self.playlist, self.guide) = Default::default();
        (self.view, self.search, self.group_search, self.status) = (View::All, String::new(), String::new(), String::new());
        self.scroll_to = Some(0);
        (self.edit_groups, self.back, self.season, self.only) = (false, None, None, Only::Everything);
        (self.programme, self.guide_from) = (None, None);
        self.texts.clear();
        self.infos.clear();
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
            self.status = "This playlist names no TV guide. You can add a guide link under Settings, Playlists.".into();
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
        if self.playing.is_some() || self.download.is_some() || self.loading != [false; 2] || self.account.link.is_empty() || self.playlists.editing() {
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
            if let What::Names(names) = what {
                self.naming.done();
                if self.names != names {
                    self.names = names;
                    self.take_playlist(None);
                }
                continue;
            }
            let (n, name) = if matches!(what, What::Playlist(_)) { (0, "playlist") } else { (1, "TV guide") };
            self.loading[n] = false;
            let result = match what {
                What::Playlist(r) => r.map(|list| self.take_playlist(Some(list))),
                What::Guide(r) => r.map(|guide| {
                    self.guide = guide;
                    self.texts.clear();
                }),
                What::Expiry(_) | What::Names(_) => continue,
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

    /// Takes a newer playlist into use, or sorts the episodes of this one into series again.
    pub(crate) fn take_playlist(&mut self, list: Option<Playlist>) {
        // A refresh may come by itself, so the chosen title stays chosen.
        let chosen = self.selected.filter(|_| !self.in_history()).and_then(|row| self.rows.get(row)).map(|r| self.key_of(*r));
        let show = if let View::Show(n) = self.view { Some(self.key_of(Row::Show(n))) } else { None };
        let row = self.selected.filter(|_| self.in_history());
        let regrouped = list.is_none();
        if !regrouped {
            self.naming.again();
        }
        self.remember_episodes();
        match list {
            Some(list) => self.playlist = list,
            None => self.playlist.collect(),
        }
        self.sort_into_series();
        if !regrouped {
            self.follow_moved();
        }
        self.follow_renamed_shows();
        self.find_new_episodes(regrouped);
        self.arrange();
        let place = |app: &Self, key: &str| if key.contains("/show/") { app.find_show(key) } else { None };
        if let Some(key) = show {
            // The series may have another number now, or be gone.
            match place(self, &key) {
                Some(n) => {
                    self.view = View::Show(n);
                }
                None => self.leave_show(),
            }
        }
        self.update_rows();
        self.selected = match chosen {
            Some(key) => {
                let show = place(self, &key).map(Row::Show);
                self.rows.iter().position(|r| Some(*r) == show || self.key_of(*r) == key)
            }
            None => row.filter(|r| *r < self.rows.len()),
        };
        self.opened[1] = self.opened[1].or_else(running_for);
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
        self.forget_heard();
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
        self.here = Default::default();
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
                data::show_key(&self.account.id, &self.playlist.groups[show.group].name, &show.base)
            }
            Row::Past(n) => self.history.entries[n].key.clone(),
            Row::Season(_) => String::new(),
            Row::File(n) => self.downloads.files[n].key.clone(),
        }
    }

    fn title_of(&self, row: Row) -> &str {
        match row {
            Row::Item(n) => self.playlist.item(n).title,
            Row::Show(n) => &self.playlist.shows[n].name,
            Row::Past(n) => &self.history.entries[n].title,
            Row::Season(_) => "",
            Row::File(n) => self.downloads.files[n].path.file_stem().and_then(|n| n.to_str()).unwrap_or("?"),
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
            Row::Past(_) | Row::File(_) | Row::Season(_) => true,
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
            Row::Past(_) | Row::File(_) | Row::Season(_) => None,
        };
        match self.settings.sort {
            Sort::Playlist if down => rows.reverse(),
            Sort::Playlist => {}
            Sort::Name => order::sort(&mut rows, down, |row| match row {
                Row::Item(n) => Some(list.place_by_name(*n)),
                Row::Show(s) if list.shows[*s].name != list.shows[*s].base => Some(list.place_of_name(&list.shows[*s].name)),
                Row::Show(s) => list.shows[*s].episodes.first().map(|e| list.place_by_name(e.item as usize)),
                Row::Past(_) | Row::File(_) | Row::Season(_) => None,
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
        self.seasons_at = None;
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
            View::Favourites => self.favourites.iter().copied().filter(|r| self.part.has(self.section_of(*r)) && data::has_words(&self.title_of(*r).to_lowercase(), &words)).collect(),
            View::Show(s) => {
                let show = &self.playlist.shows[*s];
                let fits = |e: &&shows::Episode| words.is_empty() || data::has_words(&self.playlist.item(e.item as usize).title.to_lowercase(), &words);
                let several = show.seasons().len() > 1;
                let found: Vec<&shows::Episode> = show.episodes.iter().filter(fits).collect();
                let part = |p: &[&shows::Episode]| several.then_some(Row::Season(p[0].season)).into_iter().chain(p.iter().map(|e| Row::Item(e.item as usize))).collect::<Vec<_>>();
                found.chunk_by(|a, b| a.season == b.season).flat_map(part).collect()
            }
            View::Continue => history(true),
            View::History => history(false),
            // The latest first, and only what is still there.
            View::Downloads => self.downloads.files.iter().enumerate().rev().filter(|(n, f)| f.path.exists() && data::has_words(&self.title_of(Row::File(*n)).to_lowercase(), &words)).map(|(n, _)| Row::File(n)).collect(),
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
        if self.in_history() || self.view == View::Downloads {
            // One pass over the playlist, instead of a search per row.
            let keys: HashMap<&str, usize> = self.rows.iter().enumerate().filter_map(|(row, r)| match r {
                Row::Past(n) => Some((self.history.entries[*n].key.as_str(), row)),
                Row::File(n) => Some((self.downloads.files[*n].key.as_str(), row)),
                _ => None,
            }).collect();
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
            Row::Show(_) | Row::Season(_) => None,
            Row::Past(_) | Row::File(_) => *self.found.get(row)?,
        }
    }

    /// What becomes a favourite with this row: the title itself, or the series.
    fn pick_at(&self, row: usize) -> Option<Row> {
        self.show_at(row).map(Row::Show).or(self.item_at(row).map(Row::Item))
    }

    /// The history entry of a row.
    fn entry_at(&self, row: usize) -> Option<&Watched> {
        if let Row::Past(n) = self.rows.get(row)? { self.history.entries.get(*n) } else { None }
    }

    /// The row to go to with the keys: never a heading.
    fn row_by_keys(&self, to: usize) -> usize {
        let heading = |r: usize| matches!(self.rows.get(r), Some(Row::Season(_)));
        if !heading(to) {
            return to;
        }
        if to > 0 && self.selected.is_some_and(|at| to < at) { to - 1 } else { to + 1 }
    }

    /// How many titles the list has.
    fn count(&self) -> usize {
        self.rows.iter().filter(|r| !matches!(r, Row::Season(_))).count()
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
                self.update_rows();
                self.selected = self.rows.iter().position(|r| Some(*r) == next.map(Row::Item));
                // With the heading of its season if that is near, or else a little of what comes before it.
                let top = self.selected.map_or(0, |r| {
                    let heading = self.rows[..r].iter().rposition(|r| matches!(r, Row::Season(_)));
                    heading.filter(|h| r - h < 8).unwrap_or(r.saturating_sub(2))
                });
                (self.scroll_to, self.jump) = (None, Some(top));
            }
            Act::Back => self.leave_show(),
            Act::Season(season) => {
                if !self.search.is_empty() {
                    self.search.clear();
                    self.update_rows();
                }
                if let Some(row) = self.rows.iter().position(|r| *r == Row::Season(season)) {
                    (self.season, self.season_at) = (Some(season), Some(f32::NAN));
                    (self.selected, self.scroll_to, self.jump) = (Some(row + 1), None, Some(row));
                }
            }
            Act::PlayItem(n, start) => self.play_item(n, start),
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
                self.page = None;
                if self.view != view {
                    self.search.clear();
                }
                self.back = None;
                self.view = view;
                self.scroll_to = Some(0);
                self.update_rows();
            }
            Act::Section(section) => {
                if self.settings.section != section {
                    self.settings.section = section;
                    self.settings.save();
                }
                // A search goes on in everything, but does not come along to another place.
                if section != Section::All {
                    self.search.clear();
                    self.group_search.clear();
                }
                self.page = None;
                self.back = None;
                self.view = View::All;
                self.scroll_to = Some(0);
                self.update_rows();
            }
            Act::Select(row) => {
                if self.selected != Some(row) {
                    self.programme = None;
                }
                self.selected = Some(row).filter(|r| *r < self.rows.len());
            }
            Act::FilmList(on) => {
                self.settings.film_list = on;
                self.settings.save();
                self.scroll_to = self.selected;
            }
            Act::GuideView(on) => {
                self.settings.guide_view = on;
                self.settings.save();
                (self.scroll_to, self.guide_from) = (self.selected, None);
            }
            Act::Part(part) => {
                self.page = None;
                self.back = None;
                (self.view, self.part) = (View::Favourites, part);
                self.scroll_to = Some(0);
                self.update_rows();
            }
            Act::Programme(programme) => self.programme = programme,
            Act::Play { row, .. } if self.show_at(row).is_some() => {
                self.selected = Some(row);
                self.act(Act::Open(self.show_at(row).unwrap()));
            }
            Act::Play { row, .. } if matches!(self.rows.get(row), Some(Row::File(_))) => {
                self.selected = Some(row);
                self.act(Act::PlayFile(self.key_of(self.rows[row])));
            }
            Act::Play { row, start } => match self.item_at(row) {
                Some(n) => {
                    self.selected = Some(row);
                    self.play_item(n, start);
                }
                None => self.status = "That title is no longer in your playlist.".into(),
            },
            Act::PlayFile(key) => {
                let title = self.downloads.files.iter().position(|f| f.key == key).map(|n| self.title_of(Row::File(n)).to_string());
                let title = self.find(&key).map(|n| self.playlist.item(n).title.to_string()).or(title).unwrap_or_default();
                if let Some(file) = self.downloads.get(&key).map(|f| f.path.clone()) {
                    self.play(key, title, false, String::new(), Source::File(file), Start::Resume);
                }
            }
            Act::Download(n) => self.start_download(n),
            Act::Favourite(row) => {
                let (key, title) = (self.key_of(row), self.title_of(row).to_string());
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
            Act::Dialog(dialog) => self.dialog = Some(dialog),
            Act::Undo(key, what) => self.undo_naming(&key, what),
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

}

/// A double-click soon after another click, for example on a category, is reported as a triple-click.
fn opened(r: &egui::Response) -> bool {
    r.double_clicked() || r.triple_clicked()
}

/// What to look for if a title has no cover of its own. An episode gets that of its series.
fn about(list: &Playlist, n: usize) -> Option<About> {
    match (list.show_of(n), list.item(n)) {
        (Some(show), _) => About::show(&list.shows[show].name),
        (None, i) if i.is_live() => None,
        (None, i) => About::film(i.title),
    }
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
        self.find_names();
        if self.opened[0].is_none() {
            self.opened[0] = running_for();
        }
        self.images.enabled = self.settings.images;
        // Not while the key is being typed.
        if self.page != Some(settings::Page::Pictures) {
            self.images.set_find(self.settings.find_covers.then_some(self.settings.tmdb_key.trim()));
        }
        if self.images.account != self.account {
            self.images.account = self.account.clone();
        }
        self.images.update();
        self.infos.update();
        self.save_settings_soon();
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
        self.listened();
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
