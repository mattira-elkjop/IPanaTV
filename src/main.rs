#![windows_subsystem = "windows"]
//! IPanaTV: browse a playlist, watch with the built-in VLC engine, and resume where you stopped.
mod about;
mod browse;
mod extras;
mod icons;
mod images;
mod install;
mod look;
mod mine;
mod mini;
mod network;
mod overlay;
mod pause;
mod plan;
mod player_page;
mod playlists;
mod series;
mod settings;
mod skip;
#[cfg(test)]
mod tests;
mod timeline;
mod update;
mod record;
mod screen;
mod vlc;
mod wake;

pub(crate) use ipanatv_core::{accounts, data, finder, guide, info, library, media, names, net, now, order, secret, shows, store, subscription, tv, when};
use accounts::Account;
use data::{Playlist, Section};
use guide::Guide;
use library::{Library, Row, View, watched_text};
use eframe::egui::{self, Ui};
use order::{Only, Sort};
use player_page::{Playing, Start};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, atomic::AtomicBool, mpsc};
use std::time::{Duration, Instant};
use store::Watched;
use vlc::Source;

const NOT_SAVED: &str = "Your watch history couldn't be saved. Free up some disk space. The last saved copy is safe.";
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
    /// When the subscription ends, and how many streams it allows at a time.
    Expiry(i64, u32),
    /// Of series, from the provider's lists.
    Names(names::Names),
    /// Those of the series with this name could be fetched, or not.
    Episodes(String, bool),
}

enum Act {
    /// Plays this row in another program.
    Outside(usize),
    /// Opens a series.
    Open(usize),
    Back,
    /// Goes to a season in the list of episodes.
    Season(u16),
    /// A title by its number in the playlist, whatever the list shows.
    PlayItem(usize, Start),
    Sort(Sort, bool),
    /// The order of favourite films and series.
    SortLoved(order::Loved),
    Only(Only),
    Show(View),
    Section(Section),
    Select(usize),
    /// Films and series as a list, or as covers.
    FilmList(bool),
    /// Channels as a TV guide, or as a list.
    GuideView(bool),
    /// The programme in the TV guide that is chosen, by the channel's name there and its start.
    Programme(Option<(String, i64)>),
    Play { row: usize, start: Start },
    /// The download with this key.
    PlayFile(String),
    /// A recording by its key.
    PlayRecording(String, Start),
    /// A channel by its number in the playlist, the title of the programme, and until when, or 0.
    Record(usize, String, i64),
    RecordUntil(i64),
    StopRecording,
    /// A recording to come: the channel, the programme or nothing, from when until when, and whether the
    /// user knows what else is planned then.
    Plan(usize, String, i64, i64, bool),
    PlanInstead(Vec<i64>, Box<Act>),
    PlanTime(usize),
    PlanBoth(i64),
    Unplan(i64),
    /// Asks before it does it. The key and the title.
    DeleteRecording(String, String),
    /// A title or a series, not an entry of the history.
    Favourite(Row),
    /// Puts a film or an episode among those to watch next, or takes it out.
    Next(usize),
    /// These take a number in the playlist, not a row.
    Download(usize),
    Version(usize),
    CheckSpeed(usize),
    DownloadAndPlay(usize),
    MoveFavourite { row: usize, to: usize },
    Categories(Change),
    Forget(String),
    /// Away from Continue only.
    Leave(String),
    /// Asks for a name, or for the series to join with this one.
    Dialog(series::Dialog),
    /// Undoes what the user has changed about the series with this key.
    Undo(String, series::Undo),
    /// Marks playlist items as watched or not.
    Mark(Vec<usize>, bool),
    ClearHistory,
    /// Asks for something to be typed.
    Ask(mine::Ask),
    /// Copies a title into an own category or takes it out: the category, the key and the name.
    Folder(String, String, String),
    RemoveFolder(String),
    Unfollow(store::Follow),
    Lock(String),
    LockNow,
    /// A channel's name in the TV guide, or the playlist's.
    GuideName(String, Option<String>),
    /// Moves the guide's times for a channel by its key, or for a category by its name.
    Shift(Option<String>, String, Option<i32>),
    /// A programme of the past: the channel, its title, start and stop.
    Replay(usize, String, i64, i64),
    Remind(usize, String, i64),
}

/// A change to the list of categories. Numbers are places in the user's order.
enum Change {
    Move { from: usize, to: usize },
    Hide(Vec<usize>, bool),
    Order(order::Order),
}

struct SpeedCheck {
    key: String,
    cancel: Arc<AtomicBool>,
    result: Arc<Mutex<Option<Result<net::Speed, String>>>>,
}

struct App {
    ctx: egui::Context,
    /// The playlist and all that is saved. Its fields and functions are used as the app's own.
    lib: Library,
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
    extras: extras::Extras,
    /// By key of the title that is playing, the episode after it.
    after: (String, Option<usize>),
    edit_groups: bool,
    /// The copies of the title with the first number.
    versions: (Option<usize>, Vec<usize>),
    speed: Option<SpeedCheck>,
    guide: Guide,
    inbox: mpsc::Receiver<Loaded>,
    outbox: mpsc::Sender<Loaded>,
    loading: [bool; 2],
    /// They are too old, but something was playing when that was found out.
    late: [bool; 2],
    /// The app has just been opened, and may begin with the channel that was watched last.
    starting: bool,
    /// The series whose episodes are being fetched, or could not be.
    fetching: Option<(String, bool)>,
    /// The open series, once the provider's word on its episodes was compared.
    compared: Option<usize>,
    /// When the playlist and the TV guide were last asked for.
    tried: [Option<Instant>; 2],
    /// Seconds from the start of the program until the window and until the playlist were there.
    opened: [Option<f32>; 2],
    /// Covers per line in the grid, for the arrow keys.
    columns: usize,
    list_top: f32,
    /// The height of a row, with the gap below it.
    list_step: f32,
    selected: Option<usize>,
    scroll_to: Option<usize>,
    /// The row to bring to the top of the list.
    jump: Option<usize>,
    /// An episode was chosen since the series was opened.
    picked: bool,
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
    /// Age ratings and scores.
    ratings: ipanatv_core::ratings::Ratings,
    /// The title that was chosen last, and since when.
    rested: (String, Instant),
    /// When the open place was saved last, in case the app or the computer ends all of a sudden.
    noted: Instant,
    /// The key of what is playing, and its number in the playlist.
    here: (String, Option<usize>),
    programme: Option<(String, i64)>,
    /// The time at the left edge of the TV guide, if the user has moved it, and the seconds it shows.
    guide_from: Option<i64>,
    guide_span: i64,
    /// The TV guide has a menu for the categories, for lack of room beside it.
    guide_menu: bool,
    confirm_clear: bool,
    dialog: Option<series::Dialog>,
    asking: Option<mine::Dialog>,
    /// The sign-in at Google is for getting the playlists.
    getting: bool,
    recordings: record::Recordings,
    screen: screen::Screen,
    /// The dialog for a folder in the network.
    network: Option<network::Network>,
    /// Putting the app on a TV.
    install: install::Install,
    plans: plan::Plans,
    /// How much room there is where recordings go, and when that was looked up.
    room: Option<(PathBuf, Instant, String)>,
    /// The same for paused channels, for so many minutes.
    pause_room: Option<(PathBuf, u32, Instant, String)>,
    /// Keeps other devices in step.
    sync: ipanatv_core::sync::Sync,
    /// A programme that begins, and since when that is told.
    reminder: Option<(store::Reminder, Instant)>,
    /// The start of a programme for which one waits for the PIN.
    reminder_waits: i64,
    /// The number of a channel that is being typed.
    digits: Option<(String, Instant)>,
    /// How fast films are played, and the shape of the picture, until the app closes.
    rate: f32,
    shape: player_page::Shape,
    /// The search for the names of series without one.
    naming: series::Naming,
    skip: skip::Skip,
    mini: mini::Mini,
    /// What is new among the followed events, and since when that is told.
    events: Option<(String, Instant)>,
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

impl std::ops::Deref for App {
    type Target = Library;
    fn deref(&self) -> &Library {
        &self.lib
    }
}

impl std::ops::DerefMut for App {
    fn deref_mut(&mut self) -> &mut Library {
        &mut self.lib
    }
}

/// The country that is chosen in Windows' settings, as "FI". Windows knows it without looking where the
/// computer is.
fn country() -> String {
    let mut name = [0u16; 16];
    let n = unsafe { windows_sys::Win32::Globalization::GetUserDefaultGeoName(name.as_mut_ptr(), name.len() as i32) };
    let name = String::from_utf16_lossy(&name[..(n.max(1) - 1) as usize]);
    // A larger region is a number, such as 001 for the world.
    if name.len() == 2 { name.to_uppercase() } else { String::new() }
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
        let mut lib = Library::open();
        lib.pause_place = crate::store::folder();
        lib.clean_pause();
        let settings = &lib.settings;
        let page = settings.accounts.is_empty().then_some(settings::Page::Playlists);
        let wake = || { let ctx = cc.egui_ctx.clone(); move || ctx.request_repaint() };
        let mut app = App {
            ctx: cc.egui_ctx.clone(),
            page,
            unsaved: false,
            playlists: Default::default(),
            look: look::Look::new(settings.background, settings.accent, settings.contrast),
            over: look::Look::over_video(settings.accent, settings.contrast),
            texts: guide::Reader::new(wake()),
            infos: info::Infos::new(wake()),
            ratings: ipanatv_core::ratings::Ratings::new(wake()),
            rested: (String::new(), Instant::now()),
            noted: Instant::now(),
            here: Default::default(),
            programme: None,
            guide_from: None,
            guide_span: 0,
            guide_menu: false,
            edit_groups: false,
            versions: (None, vec![]),
            speed: None,
            guide: Guide::default(),
            inbox,
            outbox,
            loading: [false; 2],
            late: [false; 2],
            starting: true,
            fetching: None,
            compared: None,
            tried: [None; 2],
            opened: [None; 2],
            back: None,
            season: None,
            season_at: None,
            season_moved: false,
            list_step: 0.0,
            seasons: vec![],
            seasons_at: None,
            jump: None,
            picked: false,
            entered: None,
            extras: Default::default(),
            after: Default::default(),
            columns: 1,
            list_top: 0.0,
            images: images::Images::new(cc.egui_ctx.clone()),
            selected: None,
            scroll_to: None,
            group_search: String::new(),
            status: String::new(),
            confirm_clear: false,
            lib,
            dialog: None,
            asking: None,
            getting: false,
            recordings: Default::default(),
            network: None,
            install: Default::default(),
            screen: Default::default(),
            plans: Default::default(),
            room: None,
            pause_room: None,
            sync: ipanatv_core::sync::Sync::load(),
            reminder: None,
            reminder_waits: 0,
            digits: None,
            rate: 1.0,
            shape: Default::default(),
            naming: Default::default(),
            skip: Default::default(),
            mini: Default::default(),
            events: None,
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
        app.lib.sharing = app.sync.on();
        app.lib.country = country();
        app.begin_installs();
        app.ctx.set_zoom_factor(app.lib.settings.zoom.clamp(50, 300) as f32 / 100.0);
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
            (self.lib.account, self.lib.playlist, self.guide, self.loading) = Default::default();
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
        (self.late, self.fetching) = ([false; 2], None);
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
            self.status = "This playlist has no TV guide. Add a guide link in Settings, Playlists.".into();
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
        if self.playing.is_some() || self.download.is_some() || self.lib.recorder.running().is_some() || self.loading != [false; 2] || self.account.link.is_empty() || self.playlists.editing() {
            return;
        }
        if std::mem::take(&mut self.late[0]) || due(self.tried[0], self.account.playlist_file()) {
            self.refresh_playlist();
        } else if (std::mem::take(&mut self.late[1]) || due(self.tried[1], self.account.guide_file(0))) && !self.account.guide_links(&self.playlist.guide_link).is_empty() {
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
        // After the PIN, if there is one.
        self.begin();
        while let Ok(Loaded { account, saved, what }) = self.inbox.try_recv() {
            // An answer for a playlist that is no longer shown.
            if account != self.account.id {
                continue;
            }
            if let What::Expiry(end, connections) = what {
                let own = self.lib.settings.accounts.iter_mut().filter(|a| a.id == account);
                for a in own.chain([&mut self.lib.account]) {
                    (a.expires, a.connections) = (Some(end), connections);
                }
                self.settings.save();
                continue;
            }
            if let What::Names(names) = what {
                self.naming.done();
                if self.lib.meet_names(names) {
                    self.take_playlist(None);
                }
                continue;
            }
            if let What::Episodes(name, fetched) = what {
                self.fetching = Some((name, false));
                if fetched {
                    self.lib.fill();
                    self.take_playlist(None);
                    if let View::Show(n) = self.view && !self.rows.is_empty() {
                        self.to_next(n);
                    }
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
                    self.lib.update_plans(&self.guide);
                }),
                What::Expiry(..) | What::Names(_) | What::Episodes(..) => continue,
            };
            match result {
                _ if saved => {}
                Ok(()) => self.status = format!("The {name} is up to date."),
                Err(e) => self.status = format!("Couldn't refresh the {name}: {e}. The last copy is still used."),
            }
            if saved && n == 0 {
                self.begin();
                if self.playing.is_some() {
                    self.late[0] = stale(self.account.playlist_file());
                } else if stale(self.account.playlist_file()) {
                    self.refresh_playlist();
                } else if self.account.expires.is_none() || self.account.connections == 0 {
                    let account = self.account.clone();
                    self.background([false; 2], move |send| tell_expiry(&account, send));
                }
            }
            if !saved && n == 0 && self.guide.is_empty() && !self.loading[1] {
                self.refresh_guide();
            }
            if saved && n == 1 && stale(self.account.guide_file(0)) && !self.account.guide_links(&self.playlist.guide_link).is_empty() {
                if self.playing.is_some() { self.late[1] = true } else { self.refresh_guide() }
            }
        }
        self.compare();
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
                net::State::Stopped(why) => self.status = format!("Download stopped ({why}). Press Download to continue: {}", d.title),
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

    /// Once after the start: plays the channel that was watched last, if the user wants that.
    fn begin(&mut self) {
        if !self.starting || self.playlist.len() == 0 || self.must_unlock() {
            return;
        }
        self.starting = false;
        if let Some(n) = self.lib.first_channel().filter(|_| self.playing.is_none() && self.page.is_none()) {
            let row = self.rows.iter().position(|r| *r == Row::Item(n));
            if row.is_some() {
                (self.selected, self.scroll_to) = (row, row);
            }
            self.play_item(n, Start::Resume);
        }
    }

    /// Puts the episodes of the open series where the provider says they belong, once that is known.
    fn compare(&mut self) {
        let View::Show(n) = self.view else { return self.compared = None };
        if self.compared == Some(n) {
            return;
        }
        let Some(info) = self.info_of(Row::Show(n)) else { return };
        self.compared = Some(n);
        if let Some(names) = self.lib.put_right(n, &info)
            && self.lib.meet_names(names)
        {
            self.take_playlist(None);
        }
    }

    /// Asks for the episodes of the open series, if only its name is known.
    fn fetch_episodes(&mut self, show: usize) {
        let Some(ids) = self.lib.unknown(show) else { return };
        let (account, name) = (self.account.clone(), self.playlist.shows[show].name.clone());
        if self.fetching.as_ref().is_some_and(|(n, running)| *running && *n == name) {
            return;
        }
        self.fetching = Some((name.clone(), true));
        self.background([false; 2], move |send| {
            let fetched = ipanatv_core::episodes::fetch(&account, &ids);
            send(false, What::Episodes(name, fetched));
        });
    }

    /// Chooses the episode to go on with in the open series.
    fn to_next(&mut self, show: usize) {
        let next = self.next_up(show).0;
        self.selected = self.rows.iter().position(|r| Some(*r) == next.map(Row::Item));
        // With the heading of its season if that is near, or else a little of what comes before it.
        let top = self.selected.map_or(0, |r| {
            let heading = self.rows[..r].iter().rposition(|r| matches!(r, Row::Season(_)));
            heading.filter(|h| r - h < 8).unwrap_or(r.saturating_sub(2))
        });
        (self.scroll_to, self.jump) = (None, Some(top));
    }

    /// Takes a newer playlist into use, or sorts the episodes of this one into series again.
    pub(crate) fn take_playlist(&mut self, list: Option<Playlist>) {
        // A refresh may come by itself, so the chosen title stays chosen.
        let chosen = self.selected.filter(|_| !self.in_history()).and_then(|row| self.rows.get(row)).map(|r| self.key_of(*r));
        let show = matches!(self.view, View::Show(_));
        let row = self.selected.filter(|_| self.in_history());
        let regrouped = list.is_none();
        if !regrouped {
            self.naming.again();
        }
        self.lib.take(list);
        let events = self.lib.take_events();
        if !events.is_empty() {
            self.events = Some((events, Instant::now()));
        }
        self.lib.update_plans(&self.guide);
        self.arrange();
        if show && !matches!(self.view, View::Show(_)) {
            self.leave_show();
        }
        let place = |app: &Self, key: &str| if key.contains("/show/") { app.find_show(key) } else { None };
        self.update_rows();
        self.selected = match chosen {
            Some(key) => {
                let show = place(self, &key).map(Row::Show);
                self.rows.iter().position(|r| Some(*r) == show || self.key_of(*r) == key)
            }
            None => row.filter(|r| *r < self.rows.len()),
        };
        self.opened[1] = self.opened[1].or_else(running_for);
        // The first list after the start opens where the last one was left, unless the user was faster.
        if self.placed != self.account.id && self.playlist.len() > 0 {
            self.lib.placed = self.account.id.clone();
            if self.view == View::All && self.search.is_empty() && self.selected.is_none() {
                self.take_place();
            }
        }
    }

    fn download_ready(&mut self, d: &net::Download) {
        if !self.play_when_ready {
        } else if self.playing.is_none() {
            self.play(d.key.clone(), d.title.clone(), false, Source::File(d.path.clone()), Start::Resume);
        } else {
            self.status = format!("Ready to watch. Press Watch download: {}", d.title);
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

    /// Brings favourites and categories in line with the playlist. Call it when either has changed.
    fn arrange(&mut self) {
        self.lib.arrange();
        self.versions = (None, vec![]);
        self.after = Default::default();
        self.here = Default::default();
    }

    /// Remembers what is open in this part of the playlist, and the title that is chosen.
    fn note_place(&mut self) {
        let (view, key) = match (&self.view, &self.back) {
            (View::Show(n), Some((view, ..))) => (view.clone(), self.key_of(Row::Show(*n))),
            (view, _) => (view.clone(), self.selected.and_then(|r| self.rows.get(r)).map_or(String::new(), |r| self.key_of(*r))),
        };
        self.lib.note_place(&view, &key);
    }

    /// Opens it as it was left.
    fn take_place(&mut self) {
        let key = self.lib.take_place();
        self.update_rows();
        self.selected = self.rows.iter().position(|r| self.key_of(*r) == key);
        self.scroll_to = Some(self.selected.unwrap_or(0));
    }

    fn leave_show(&mut self) {
        let (view, search, row) = self.back.take().unwrap_or((View::All, String::new(), None));
        (self.view, self.search) = (view, search);
        self.update_rows();
        self.selected = row.filter(|r| *r < self.rows.len());
        self.scroll_to = self.selected;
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

    pub(crate) fn toggle_favourite(&mut self, key: &str, title: &str) {
        self.lib.toggle_favourite(key, title);
        self.arrange();
        if self.view == View::Favourites {
            let row = self.selected;
            self.update_rows();
            self.selected = row.and_then(|r| Some(r.min(self.rows.len().checked_sub(1)?)));
        }
    }

    fn update_rows(&mut self) {
        self.selected = None;
        self.seasons_at = None;
        self.lib.update_rows();
        if !self.lib.search.trim().is_empty() {
            self.lib.add_programmes(&self.guide, now(), false);
        }
    }

    /// Makes a change that affects the list, and keeps the same title selected.
    fn keep_selection(&mut self, change: impl FnOnce(&mut Self)) {
        let row = self.selected;
        let entry = |app: &Self, r: usize| app.rows.get(r).map(|r| app.key_of(*r));
        let key = row.filter(|_| self.in_history()).and_then(|r| entry(self, r));
        change(self);
        self.update_rows();
        self.selected = if self.in_history() { key.and_then(|k| (0..self.rows.len()).find(|r| entry(self, *r).as_ref() == Some(&k))) } else { row };
    }

    /// The row to go to with the keys: never a heading.
    fn row_by_keys(&self, to: usize) -> usize {
        let heading = |r: usize| self.rows.get(r).is_some_and(|r| r.is_heading());
        if !heading(to) {
            return to;
        }
        if to > 0 && self.selected.is_some_and(|at| to < at) { to - 1 } else { to + 1 }
    }

    fn act(&mut self, act: Act) {
        if matches!(act, Act::Play { .. } | Act::Select(_)) && self.entered.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return;
        }
        // The other devices learn of it soon.
        if !matches!(act, Act::Open(_) | Act::Back | Act::Season(_) | Act::Show(_) | Act::Section(_) | Act::Select(_) | Act::Programme(_) | Act::Play { .. } | Act::PlayItem(..) | Act::Only(_) | Act::Ask(_) | Act::Dialog(_)) {
            self.sync.soon();
        }
        match act {
            Act::Open(show) => {
                let search = std::mem::take(&mut self.search);
                self.back = Some((self.view.clone(), search, self.selected));
                self.entered = Some(Instant::now());
                self.picked = false;
                self.view = View::Show(show);
                self.update_rows();
                self.to_next(show);
                self.fetch_episodes(show);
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
            Act::SortLoved(how) => {
                self.settings.loved = how;
                self.settings.save();
                self.scroll_to = Some(0);
                self.update_rows();
            }
            Act::Only(only) => {
                self.only = only;
                self.scroll_to = Some(0);
                self.update_rows();
            }
            Act::Show(View::Group(name)) if self.is_shut(&name) => self.ask(mine::Ask::Unlock(Some(Box::new(Act::Show(View::Group(name)))))),
            Act::Show(view) => {
                self.note_place();
                self.page = None;
                if self.view != view {
                    self.search.clear();
                }
                self.back = None;
                self.lib.show(view);
                self.scroll_to = Some(0);
                self.update_rows();
            }
            Act::Section(section) => {
                self.note_place();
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
                if section != Section::All {
                    return self.take_place();
                }
                self.view = View::All;
                self.scroll_to = Some(0);
                self.update_rows();
            }
            Act::Select(row) => {
                if self.selected != Some(row) {
                    self.programme = None;
                }
                self.picked = true;
                self.selected = Some(row).filter(|r| *r < self.rows.len());
                if let Some(Row::Aired(n)) = self.rows.get(row) {
                    // That programme is what it tells about.
                    let f = &self.lib.aired[*n];
                    self.programme = Some((self.lib.tune(&self.guide, f.item).id, f.start));
                }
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
            Act::Programme(programme) => self.programme = programme,
            Act::Play { row, .. } if self.show_at(row).is_some() => {
                self.selected = Some(row);
                self.act(Act::Open(self.show_at(row).unwrap()));
            }
            Act::Play { row, .. } if matches!(self.rows.get(row), Some(Row::File(_))) => {
                self.selected = Some(row);
                self.act(Act::PlayFile(self.key_of(self.rows[row])));
            }
            Act::Play { row, start } if self.rows.get(row).is_some_and(|r| ipanatv_core::recorder::is_key(&self.key_of(*r))) => {
                self.selected = Some(row);
                self.play_recording(self.key_of(self.rows[row]), start);
            }
            Act::Outside(row) => self.play_outside(row),
            Act::PlayRecording(key, start) => self.play_recording(key, start),
            Act::Record(n, title, until) => self.record(n, &title, until),
            Act::RecordUntil(until) => {
                self.lib.schedule.set_end(until);
                self.status = if until > 0 { format!("Recording until {}.", when(until, "%H:%M")) } else { "Recording until you stop it.".into() };
            }
            Act::StopRecording => self.stop_recording(),
            Act::Plan(n, title, start, stop, sure) => self.plan(n, &title, start, stop, sure),
            Act::PlanInstead(others, then) => {
                if let Act::Plan(_, _, start, ..) = *then {
                    self.lib.schedule.give_way(&others, start - self.lib.settings.record_before as i64 * 60);
                }
                self.act(*then);
            }
            Act::PlanTime(n) => self.choose_time(n),
            Act::PlanBoth(id) => self.lib.schedule.allow_both(id),
            Act::Unplan(id) => self.unplan(id),
            Act::DeleteRecording(key, title) => self.ask_to_delete(key, title),
            Act::Play { row, start } => match self.item_at(row) {
                Some(n) => {
                    self.selected = Some(row);
                    self.play_item(n, start);
                }
                None => {
                    // A programme of the past is in the history without being a title of the playlist.
                    let past = self.entry_at(row).and_then(|e| self.replay_key(&e.key, &e.title, 0));
                    match past {
                        Some(r) => self.play_replay(r, start),
                        None => self.status = "That title is no longer in your playlist.".into(),
                    }
                }
            },
            Act::PlayFile(key) => {
                let title = self.downloads.files.iter().position(|f| f.key == key).map(|n| self.title_of(Row::File(n)).to_string());
                let title = self.find(&key).map(|n| self.playlist.item(n).title.to_string()).or(title).unwrap_or_default();
                if let Some(file) = self.downloads.get(&key).map(|f| f.path.clone()) {
                    self.play(key, title, false, Source::File(file), Start::Resume);
                }
            }
            Act::Download(n) => self.start_download(n),
            Act::Favourite(row) => {
                let row = self.whole(row);
                let (key, title) = (self.key_of(row), self.title_of(row).to_string());
                self.toggle_favourite(&key, &title);
            }
            Act::Next(n) => {
                let on = self.lib.toggle_next(n);
                let row = self.selected;
                if self.view == View::Next {
                    self.update_rows();
                    self.selected = row.and_then(|r| Some(r.min(self.rows.len().checked_sub(1)?)));
                }
                self.status = if on { "Added to Watch next. It is removed when you have watched it." } else { "Removed from Watch next." }.into();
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
                match change {
                    Change::Order(order) => self.own_picks().sorted = order,
                    Change::Move { from, to } => self.own_picks().move_category(&names.iter().map(String::as_str).collect::<Vec<_>>(), from, to),
                    Change::Hide(places, on) => self.hide(&places.into_iter().map(|p| names[p].clone()).collect::<Vec<_>>(), on),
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
            Act::CheckSpeed(_) if self.lib.disturbs(&self.account.id) => self.status = "Not possible while recording. It would slow the recording down.".into(),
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
                self.lib.forget(&key);
                self.forget_heard();
                // The next title takes its place in the history. Elsewhere the same one stays selected.
                let row = self.selected;
                self.update_rows();
                self.selected = row.and_then(|r| Some(r.min(self.rows.len().checked_sub(1)?)));
            }
            Act::Leave(key) => {
                self.lib.leave(&key);
                let row = self.selected;
                self.update_rows();
                self.selected = row.and_then(|r| Some(r.min(self.rows.len().checked_sub(1)?)));
            }
            Act::ClearHistory => {
                let own = format!("{}/", self.account.id);
                self.delete_history(|e| e.key.starts_with(&own));
                self.forget_heard();
                self.own_picks().series.clear();
                self.lib.news.clear();
                self.save_picks();
                self.update_rows();
            }
            Act::Ask(ask) => self.ask(ask),
            Act::Folder(name, key, title) => {
                self.toggle_in_folder(&name, &key, &title);
                if self.view == View::Own(name) {
                    self.keep_selection(|_| ());
                }
            }
            Act::Unfollow(follow) => {
                self.keep_selection(|app| app.lib.unfollow(&follow));
                self.status = format!("Stopped following {}.", follow.text());
            }
            Act::RemoveFolder(name) => {
                self.remove_folder(&name);
                self.update_rows();
            }
            Act::Lock(name) => {
                let again = Some(Box::new(Act::Lock(name.clone())));
                if !self.has_pin() {
                    return self.ask(mine::Ask::NewPin(again));
                }
                if !self.unlocked {
                    return self.ask(mine::Ask::Unlock(again));
                }
                self.toggle_lock(&name);
                self.arrange();
                if self.is_locked(&name) {
                    self.status = format!("{name} is locked when you close the app or choose Lock now.");
                }
            }
            Act::LockNow => {
                self.lib.lock();
                self.status.clear();
                let shut = self.playing.as_ref().is_some_and(|p| !self.lib.is_key_open(&p.key));
                if self.must_unlock() || shut {
                    self.close_player();
                }
                self.arrange();
                self.update_rows();
            }
            Act::GuideName(key, id) => self.choose_guide(&key, id.as_deref()),
            Act::Shift(channel, group, minutes) => self.set_shift(channel.as_deref(), &group, minutes),
            Act::Replay(n, title, start, stop) => self.play_past(n, title, start, stop),
            Act::Remind(n, title, start) => self.toggle_reminder(n, &title, start),
        }
    }

    fn play_item(&mut self, n: usize, start: Start) {
        // Wherever the wish came from: a reminder, the channel before, or the next one.
        if !self.is_open(Row::Item(n)) {
            return self.ask(mine::Ask::Unlock(Some(Box::new(Act::PlayItem(n, start)))));
        }
        let i = self.playlist.item(n);
        let (title, url) = (self.name_of(n), i.url.to_string());
        self.play(data::key(&self.account.id, i.url), title, i.is_live(), Source::Link(url), start);
    }

    pub(crate) fn download_and_play(&mut self, n: usize) {
        let key = data::key(&self.account.id, self.playlist.item(n).url);
        if let Some(f) = self.downloads.get(&key).filter(|f| f.done) {
            let (path, title) = (f.path.clone(), self.playlist.item(n).title.to_string());
            self.play(key, title, false, Source::File(path), Start::Resume);
            return;
        }
        self.start_download(n);
        self.play_when_ready = self.download.as_ref().is_some_and(|d| d.key == key);
    }

    fn start_download(&mut self, n: usize) {
        let i = self.lib.playlist.item(n);
        if i.is_live() {
            return;
        }
        if let Some(d) = &self.download {
            self.status = format!("Another download is running: {}", d.title);
            return;
        }
        let key = data::key(&self.account.id, i.url);
        if self.lib.disturbs(&key) {
            self.status = "Not possible while recording. Many providers allow only one stream.".into();
            return;
        }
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
        self.lib.downloads.set(&key, &path, false);
        let ctx = self.ctx.clone();
        self.download = Some(net::Download::start(i.url.to_string(), key, i.title.to_string(), path, move || ctx.request_repaint()));
    }

}

/// A double-click soon after another click, for example on a category, is reported as a triple-click.
fn opened(r: &egui::Response) -> bool {
    r.double_clicked() || r.triple_clicked()
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.follow_plans(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        if self.window == 0 {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(RawWindowHandle::Win32(h)) = frame.window_handle().map(|h| h.as_raw()) {
                self.window = h.hwnd.get();
            }
        }
        self.settle_window();
        self.receive();
        if std::mem::take(&mut self.not_saved) {
            self.status = NOT_SAVED.into();
        }
        self.refresh_when_due();
        self.keep_in_step();
        self.follow_recording(&ui.ctx().clone());
        self.find_names();
        if self.opened[0].is_none() {
            self.opened[0] = running_for();
        }
        self.images.enabled = self.settings.images;
        // Not while the key is being typed.
        if self.page != Some(settings::Page::Pictures) {
            let find = self.lib.settings.find_covers.then_some(self.lib.settings.tmdb_key.trim());
            self.images.set_find(find);
            self.infos.set_find(find);
        }
        if self.images.account != self.account {
            self.images.account = self.account.clone();
        }
        self.images.update();
        self.infos.update();
        if self.ratings.update() && let Some(problem) = self.ratings.problem {
            self.status = problem.into();
        }
        // Also when it was changed with Ctrl and +.
        let zoom = (self.ctx.zoom_factor() * 100.0).round() as u32;
        if self.settings.zoom != zoom {
            self.settings.zoom = zoom;
            self.unsaved = true;
        }
        self.save_settings_soon();
        if self.noted.elapsed() > Duration::from_secs(20) && !self.must_unlock() {
            self.noted = Instant::now();
            self.note_place();
        }
        let status = self.playing.is_some().then(|| self.player_status());
        self.match_screen(status.as_ref().map_or(0.0, |s| s.details.frames));
        match &status {
            _ if self.must_unlock() => self.locked_page(ui),
            Some(s) if self.fullscreen() => self.player_full(ui, s),
            s => self.browse(ui, s.as_ref()),
        }
        // Keeps the clock and "On now" right.
        ui.ctx().request_repaint_after(Duration::from_secs(20));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.remember(true);
        self.listened();
        self.note_place();
        self.settings.save();
        // The window goes at once, and the rest is still done.
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(self.window as _, 0) };
        // One that was planned goes on if the app is opened again in time.
        self.lib.schedule.pause();
        self.lib.recorder.stop();
        self.lib.recorder.await_end(Duration::from_secs(5));
        self.send_stop();
        ipanatv_core::rewind::Rewind::the().end_now(Duration::from_secs(2));
        if self.sync.on() {
            // What was watched last is shared.
            self.send_stop();
            self.sync.last_call(&mut self.lib, Duration::from_secs(5));
        }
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
    if let Some((end, connections)) = net::fetch_expiry(account) {
        send(false, What::Expiry(end, connections));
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
fn only_one(quiet: bool) -> bool {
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
        if quiet {
            return false;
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
    let quiet = std::env::args().any(|a| a == wake::RECORDING);
    if !only_one(quiet) {
        return Ok(());
    }
    std::thread::spawn(update::tidy);
    let icon = egui::IconData { rgba: include_bytes!("../icon.rgba").to_vec(), width: 64, height: 64 };
    let viewport = egui::ViewportBuilder::default().with_title("IPanaTV").with_inner_size([1360.0, 800.0]).with_min_inner_size(mini::SMALLEST).with_icon(icon).with_active(!quiet);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("IPanaTV", options, Box::new(move |cc| {
        let mut app = App::new(cc);
        if quiet {
            (app.plans.quiet, app.starting) = (Some(Instant::now()), false);
            cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        let ctx = cc.egui_ctx.clone();
        app.lib.schedule.call(move || ctx.request_repaint());
        Ok(Box::new(app))
    }))
}
