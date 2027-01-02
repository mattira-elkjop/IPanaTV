//! The app for a TV, apart from drawing and playing: its places, lists, menus and settings, as a
//! remote control walks through them. What it knows and decides comes from `library`.
use crate::accounts::Account;
use crate::data::{self, Playlist, Section};
use crate::finder;
use crate::guide::{self, Guide};
use crate::info::{self, Info, Infos};
use crate::drive::{self, Step};
use crate::library::{self, Library, Line, Lock, Replay, Row, Undo, View, count};
use crate::net;
use crate::names::{Names, Wanted};
use crate::order::{self, Loved, Only, Order, Sort};
use crate::ratings::{self, Ratings};
use crate::recorder::{self, How, Order as Recorded};
use crate::rewind::{self, Mode, Rewind};
use crate::{place, share};
use crate::schedule::{self, State, Word};
use crate::skip::{Chapter, Part, Skip};
use crate::remind::{EARLY, early_name};
use crate::store::{self, Follow, LIVE_BUFFERS, RECORD_BEFORE, RECORD_MORE, REFRESH_HOURS, Reminder, SHIFT_MOST, SHIFT_STEP, Watched, refresh_name, shift_name};
use crate::sync::{self, Change, Extra, Sync};
use crate::themes::{Colours, CONTRASTS, THEMES};
use crate::{now, secret, shows, subscription, when};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the rail at the left goes to, in its order.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Search,
    Live,
    Movies,
    Series,
    /// Only as long as there are any, or some are planned.
    Recordings,
}

impl Place {
    pub const EVERY: [Place; 5] = [Place::Search, Place::Live, Place::Movies, Place::Series, Place::Recordings];

    fn section(self) -> Section {
        [Section::All, Section::Live, Section::Movies, Section::Series, Section::Live][self as usize]
    }
}

/// What stands beside the list in a part of the playlist.
#[derive(Clone, PartialEq)]
enum Spot {
    /// The favourites of this part.
    Loved,
    Begun,
    /// What to watch next.
    Next,
    Recordings,
    All,
    Own(String),
    /// A category by its number in the playlist.
    Group(usize),
}

/// An entry beside the list: a category, or a season of the open series.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Side {
    pub name: String,
    pub note: String,
    /// Something new that nobody has seen yet.
    pub news: bool,
    pub lock: Lock,
}

/// Something to play, and where it starts. Without an address it has to be asked first: show the menu.
#[derive(Clone, PartialEq, Debug)]
pub struct Play {
    pub row: usize,
    pub key: String,
    pub title: String,
    pub live: bool,
    pub start: i64,
    pub length: i64,
    pub url: String,
    /// The title of the next episode, and whether there is an earlier one.
    pub next: String,
    pub earlier: bool,
    /// It is an episode, so its intro may be known by its sound.
    pub listen: bool,
    /// How loud this channel is, in percent.
    pub volume: i32,
    /// For a programme of the past: how far into it the address begins, in milliseconds. To jump,
    /// another address is needed: `Tv::replay_at`.
    pub from: Option<i64>,
}

/// Something that the user has to type.
#[derive(Clone, PartialEq, Debug)]
enum Asked {
    /// The PIN, before this is done.
    Unlock(Box<Deed>),
    NewPin(Box<Deed>),
    /// A new category, for the title with this key and name if there is one.
    Folder(Option<(String, String)>),
    Rename(String),
    /// A channel's name in the TV guide.
    Channel(usize),
    Programme,
    /// The name of the series with this key, or a part of the name of one to join it with.
    Series(String),
    Partner(String),
    /// What the app calls itself.
    Call,
    /// Words to follow, in the category of this name or in all.
    Follow(String),
    Sync,
    /// The one of the other devices, to get the playlists from them.
    Get,
    /// A new password, because the old one is forgotten.
    Anew,
    /// A better one than now, because this is to go along too.
    Longer(Extra),
    /// With the playlists' logins, or without.
    Backup(bool),
    Restore,
    /// The user's own key for what this setting shows. It turns that on.
    Key(What),
    /// A device in the network that keeps recordings, with a user name and a password.
    Share,
}

/// How to ask for it.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Question {
    pub title: &'static str,
    pub text: &'static str,
    /// Only digits are allowed.
    pub digits: bool,
    pub secret: bool,
    /// What to ask for if it is more than one thing, with an s in front of a secret and a t in front of
    /// other text. The answer has a line for each.
    pub fields: &'static [&'static str],
    /// What was typed before and did not work, a line for each.
    pub typed: String,
    /// What a button can fill in, if a new password is asked for.
    pub suggested: String,
}

/// What a title is about, or what a channel shows.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct About {
    pub title: String,
    pub facts: String,
    pub text: String,
    /// More of it is on its way: ask again in a moment.
    pub waiting: bool,
    /// How much of a programme has been shown.
    pub part: Option<f32>,
}

/// A line of the settings: a heading if it has no value.
#[derive(Clone, PartialEq, Debug)]
pub struct Setting {
    pub name: &'static str,
    pub value: Option<String>,
    /// What the user gets from it, in a sentence or two. Or nothing, where the name says it all.
    pub help: &'static str,
}

impl Setting {
    /// More about it, for those who want to know. Usually nothing.
    pub fn more(&self) -> &'static str {
        match self.name {
            "Skip intro button" => MORE_INTRO,
            "Pause live TV" => MORE_PAUSE,
            _ => "",
        }
    }
}

/// How large everything can be drawn. A large TV that is far away needs more than a near one.
/// Phones and tablets have other pages than TVs.
const HANDS: [&str; 3] = ["Automatic", "Remote", "Touch"];
const SIZES: [(u32, &str); 6] = [(60, "Smallest"), (70, "Smaller"), (80, "Usual"), (90, "Larger"), (100, "Large"), (115, "Largest")];

#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    /// The name of a page, with all that follows until the next one.
    Heading(&'static str),
    Colours,
    Size,
    Contrast,
    Hand,
    Covers,
    Images,
    Details,
    Next,
    Intro,
    Buffer,
    Refresh,
    Descriptions,
    Updates,
    Tidy,
    HideNew,
    Recent,
    Numbers,
    Events,
    Remind,
    RemindClosed,
    StartLast,
    /// What the app calls itself at the provider.
    Agent,
    Rate,
    Shift,
    Find,
    Ages,
    Region,
    Tmdb,
    Scores,
    Omdb,
    Private,
    Pin,
    LockApp,
    Sync,
    Rewind,
    RewindMost,
    RewindTo,
    RecordTo,
    RecordBefore,
    RecordMore,
    RecordAwake,
    RecordTrial,
}

/// Its title is not told.
pub const LOCKED_REMINDER: &str = "You have a reminder for a locked channel. Enter your PIN to see it.";

/// What stands behind "More" in the settings of every app.
pub const MORE_INTRO: &str = "If the video has its intro, recap or credits marked, the button appears right away, in movies too. Otherwise the app learns the intro from the sound of two episodes and shows the button from the third. Nothing is skipped by itself.";
pub const MORE_PAUSE: &str = "All flash storage wears slowly with use. If you watch a lot of live TV, an external hard drive or a network folder spares the device's own storage.";

/// The settings in their order, by page.
const SETTINGS: [What; 52] = [
    What::Heading("Appearance"), What::Colours, What::Contrast, What::Size, What::Hand, What::Covers, What::Details,
    What::Heading("Playback"), What::StartLast, What::Next, What::Intro, What::Buffer, What::Rate,
    What::Heading("Channels and guide"), What::Tidy, What::Numbers, What::Recent, What::HideNew, What::Events, What::Remind, What::RemindClosed, What::Shift,
    What::Heading("Covers and descriptions"), What::Images, What::Descriptions, What::Find, What::Ages, What::Region,
    What::Tmdb, What::Scores, What::Omdb,
    What::Heading("Pause live TV"), What::Rewind, What::RewindMost, What::RewindTo,
    What::Heading("Recordings"), What::RecordTo, What::RecordBefore, What::RecordMore, What::RecordAwake, What::RecordTrial,
    What::Heading("Playlists"), What::Refresh, What::Agent,
    What::Heading("Backup and sync"), What::Sync,
    What::Heading("Privacy"), What::Private, What::Pin, What::LockApp,
    What::Heading("About"), What::Updates,
];

impl Offer {
    /// Which button below the picture does this, for the TVs' row of buttons. All others are behind "More".
    pub fn button(&self) -> &'static str {
        match &self.what {
            Deed::Favourite(_) => "star",
            Deed::Play { begin: true, .. } | Deed::Replay(..) => "begin",
            Deed::More(_) if self.name == RECORD => "record",
            Deed::More(_) if self.name == RECORDING => "recording",
            _ => "",
        }
    }
}

/// An entry of the menu that opens when OK is held.
#[derive(Clone, PartialEq, Debug)]
pub struct Offer {
    pub name: String,
    pub what: Deed,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Deed {
    /// Another menu.
    More(Vec<Offer>),
    Open(usize),
    Play { row: usize, begin: bool },
    Favourite(Row),
    MoveFavourite { row: usize, to: usize },
    /// The menu with the words of a channel's name: those that are ticked, and whether only its
    /// category counts.
    Words { item: usize, on: Vec<String>, here: bool },
    Follow(Follow),
    Unfollow(Follow),
    /// Puts a film or an episode among those to watch next, or takes it out.
    Next(usize),
    /// Playlist items, and whether they are watched.
    Mark(Vec<usize>, bool),
    Forget(String),
    /// Away from Continue only.
    Leave(String),
    Hide(String, bool),
    MoveCategory { from: usize, to: usize },
    /// Lets the user move this category with the arrows, by its name.
    Carry(String),
    Order(Order),
    Sort(Sort),
    SortLoved(Loved),
    Only(Only),
    /// Shows these channels in the TV guide.
    Guide(View),
    /// Gives a setting, by its line, one of its values.
    Set(usize, usize),
    /// Removes the playlist in use.
    Remove,
    Nothing,
    /// Closes the menu, and everything stays as it is.
    Stay,
    /// A channel's own volume, by its key.
    Volume(String, i32),
    /// A channel's name in the TV guide, or the playlist's.
    GuideName(String, Option<String>),
    /// Moves the guide's times for a channel by its key, or for a category by its name.
    Shift(Option<String>, String, Option<i32>),
    /// Copies a title into an own category or takes it out: the category, the key and the name.
    Folder(String, String, String),
    RemoveFolder(String),
    Lock(String),
    /// Ends that locked categories are open.
    LockNow,
    RemovePin,
    /// A programme of the past: the channel, its title, start and stop.
    Replay(usize, String, i64, i64),
    Remind(usize, String, i64),
    /// Plays a channel by its number in the playlist.
    Channel(usize),
    /// The same for an episode, from where it was left.
    Go(usize),
    SyncNow,
    /// With this in what the devices share, or without.
    SyncPart(Extra, bool),
    /// The playlist of another device that is the one in use here.
    SyncSame(String),
    /// Goes back to this earlier copy.
    SyncBack(String, bool),
    SignIn,
    SyncOff,
    /// Records a channel: its number, the programme, and until when, or 0. `sure` if it may end what plays.
    Record { item: usize, title: String, until: i64, sure: bool },
    RecordUntil(i64),
    /// Records it when it comes: the channel, its programme or nothing, and from when until when.
    Plan { item: usize, title: String, start: i64, stop: i64, sure: bool },
    /// The same instead of what is planned for that time.
    PlanInstead(Vec<i64>, Box<Deed>),
    /// The menus for a time of the user's own: the day, the hour, the minute, and how long.
    When(usize, u8, i64),
    Unplan(i64),
    PlanBoth(i64),
    StopRecording,
    /// Deletes a recording with its files.
    Erase(String),
    /// Ends the recording, and then does this.
    Instead(Box<Deed>),
    /// Does this while the recording goes on.
    Both(Box<Deed>),
    /// Shows what the series with this key can be joined with.
    Partners(String),
    JoinSeries(String, String),
    UndoSeries(String, Undo),
    /// What the app calls itself at the provider from now on.
    Call(String),
    /// Keeps recordings in this folder, or in the usual place.
    RecordTo(String),
    PauseTo(String),
    /// Looks into this folder in the network, or tries to use it.
    Visit(PathBuf, bool),
    ForgetShares,
    /// Asks for something to be typed.
    Ask(Box<Typed>),
}

/// What is done with what the user types. Only `Tv` knows what is in it.
#[derive(Clone, PartialEq, Debug)]
pub struct Typed(Asked);

/// What the screen has to do after a deed.
#[derive(Clone, PartialEq, Debug)]
pub enum Then {
    /// Draw the lists anew, with this row chosen.
    Lists(usize),
    /// The same, and what plays ends, because its category was locked.
    Shut(usize),
    /// Show the next menu.
    Menu,
    Play(usize, bool),
    /// A series was opened, at this row.
    Opened(usize),
    Settings,
    /// The playlist was removed: begin anew.
    Begin,
    /// The arrows move this entry beside the list, until OK is pressed.
    Carry(usize),
    /// Ask `Tv::question`, and give what was typed to `Tv::answer`.
    Ask,
    /// Plays what `Tv::ready` holds.
    Ready,
    /// Show the code of `Tv::signing` until it is done.
    SignIn,
    /// Write a backup, or read one: the password is known.
    Backup,
    Restore,
    /// End what plays, so that its connection is free, and then call `Tv::begin_recording`.
    Record,
    /// Wait for a device in the network: ask `Tv::visited` until it says what is next.
    Visit,
}

const NOT_SAVED: &str = "Your watch history couldn't be saved. Free up some storage. The last saved copy is safe.";
/// After a refresh that failed, the next one waits this long.
const RETRY: Duration = Duration::from_secs(1800);
/// So long until the provider's lists are searched for names again.
const NAMES: Duration = Duration::from_secs(600);

#[derive(Default)]
pub struct Tv {
    pub lib: Library,
    /// Where a series was opened from: the list, the row in it, and what was searched for.
    back: Option<(View, usize, String)>,
    /// The search is open, or the TV guide.
    searching: bool,
    /// What was open before titles were searched for within a place.
    before: Option<View>,
    /// The search looks only for programmes.
    programmes: bool,
    /// The search that was opened from a list on a TV, and the one to go back to from a category that it found.
    seek: Option<Seek>,
    sought: Option<Seek>,
    /// The row that was played last. A channel can be in the list more than once.
    at: usize,
    opened: HashMap<String, bool>,
    new: Vec<usize>,
    offers: Vec<Offer>,
    tried: Option<Instant>,
    note: String,
    pub(crate) guide: Guide,
    texts: Option<guide::Reader>,
    guide_tried: Option<Instant>,
    infos: Option<Infos>,
    ratings: Option<Ratings>,
    /// Counts what has arrived that rows may show, so that the screen draws them anew.
    news: u32,
    names_tried: Option<Instant>,
    skip: Skip,
    /// The key of what plays.
    playing: Option<String>,
    /// The channel that is playing, or played last, and the one before it.
    pub(crate) channels: [String; 2],
    asked: Option<Asked>,
    ready: Option<Play>,
    /// The episode that plays has one after it.
    goes_on: bool,
    pub sync: Sync,
    /// Whether the file that is being saved has the playlists' logins.
    logins: bool,
    /// Typed for the sync or a backup, until that is done.
    password: String,
    /// A sign-in goes on that was open when the app was closed.
    resumed: bool,
    /// The start of a programme for which a reminder waits for the PIN, which was told.
    waits: i64,
    /// The playlists are on their way from the user's other devices.
    getting: bool,
    /// Where this device can keep recordings, the usual place first: what each is called, and its folder.
    pub places: Vec<(String, PathBuf)>,
    /// What is to be recorded next.
    order: Option<Recorded>,
    /// The device in the network that is asked now.
    visit: Option<share::Visit>,
}

/// Menus of a channel or title that make sense while it plays, too.
const BEGIN: &str = "Watch from the beginning";
const PAST: &str = "Earlier programmes";
const VOLUME: &str = "Volume for this channel";
const GUIDE: &str = "TV guide for this channel";
const TIMES: &str = "Fix wrong guide times";
/// An offer that begins with one of these is a star, empty or full.
const STAR: char = '☆';
const STAR_FULL: char = '★';
const FOLDERS: &str = "Add to my categories";
/// Before what can be ticked. The menu stays open and the screen keeps its place in it.
const OFF: &str = "+  ";
const ON: &str = "✓  ";
const RECORD: &str = "Record";
/// The same button while that channel is being recorded.
const RECORDING: &str = "Recording";
const UNTIL: &str = "Record until…";
/// An app in the web engine of a TV can't: it has no disk for it, and does nothing while it is closed.
const RECORDS: bool = !cfg!(target_family = "wasm");
const KEPT: [&str; 7] = [BEGIN, RECORD, PAST, VOLUME, GUIDE, TIMES, FOLDERS];

/// All that the guide can be moved by, in minutes.
fn shifts() -> Vec<i32> {
    // The likely ones first: from nothing to both sides.
    (0..=SHIFT_MOST / SHIFT_STEP).flat_map(|n| if n == 0 { vec![0] } else { vec![n * SHIFT_STEP, -n * SHIFT_STEP] }).collect()
}

fn ask(name: &str, what: Asked) -> Offer {
    Offer { name: name.into(), what: Deed::Ask(Box::new(Typed(what))) }
}

fn question(asked: &Asked) -> Question {
    let (title, text, digits, secret) = match asked {
        Asked::Unlock(_) => ("Enter your PIN", "", true, true),
        Asked::NewPin(_) => ("Choose a PIN", "4 to 8 digits, needed to open what you lock. Write it down: without it you have to delete the app's data.", true, false),
        Asked::Folder(_) => ("Name of the category", "", false, false),
        Asked::Series(_) => ("Name this series", "Only you see this name. Your watch history is kept.", false, false),
        Asked::Call => ("App name your provider sees", "Type the User-Agent that your provider gave you.", false, false),
        Asked::Partner(_) => ("Join with another series", "A part of its name. It has to be in the same category.", false, false),
        Asked::Rename(_) => ("New name of the category", "", false, false),
        Asked::Channel(_) => ("Find the channel in the TV guide", "", false, false),
        Asked::Programme => ("Search the TV guide", "Searches all your channels.", false, false),
        Asked::Follow(_) => ("Words to follow", "Live channels with all of these words in their name are added to your favourites.", false, false),
        Asked::Sync => ("Sync password", "At least 8 characters, or 12 if you want to include logins later. Use the same one on all your devices. It encrypts everything, so Google can't read it. Write it down: it can't be recovered. Your logins are not included unless you turn that on later.", false, false),
        Asked::Anew => ("New sync password", "The synced data is replaced with this device's. Enter the new password on your other devices too, and theirs is added.", false, false),
        Asked::Get => ("Your sync password", "The one that you chose for Backup and sync on your other device. Your playlist, favourites and watch history come from there.", false, false),
        Asked::Longer(_) => ("A longer sync password", "Logins need at least 12 characters. Four random words are a good password. Write it down, and enter it on your other devices too.", false, false),
        Asked::Backup(true) => ("Backup password", "At least 12 characters. The backup has your playlists with logins, favourites, categories and watch history. Write the password down: it can't be recovered.", false, false),
        Asked::Backup(false) => ("Backup password", "At least 8 characters. The backup has your favourites, categories and watch history, but no playlists or logins. Write the password down: it can't be recovered.", false, false),
        Asked::Restore => ("Backup password", "", false, true),
        Asked::Key(What::Tmdb) => ("Your own TMDB key", "Optional. Finds more covers, descriptions and age ratings. Make a free account at themoviedb.org, then copy the “API Key” from Settings, API. Leave it empty to remove it. This product uses the TMDB API but is not endorsed or certified by TMDB.", false, false),
        Asked::Share => ("Network folder", "For example on a NAS or another computer. Use that device's user name and password, or leave them empty if it needs none. They are saved encrypted, only on this device.", false, false),
        Asked::Key(_) => ("Your OMDb key", "Shows IMDb and Rotten Tomatoes scores. Choose FREE at omdbapi.com, then open the link in the e-mail you get. Only the titles you look at are sent to OMDb. Leave it empty to remove it.", false, false),
    };
    let fields: &[&str] = if *asked == Asked::Share { &["tAddress, such as nas or 192.168.1.20/video", "tUser name", "sPassword"] } else { &[] };
    let suggested = if matches!(asked, Asked::Sync | Asked::Anew | Asked::Longer(_) | Asked::Backup(_)) { secret::phrase() } else { String::new() };
    Question { title, text, digits, secret, fields, typed: String::new(), suggested }
}

/// How a recording is doing, in a line.
/// What the screen has to do about what is planned.
#[derive(Clone, PartialEq, Debug)]
pub enum Soon {
    Nothing,
    /// Show the menu under this heading.
    Asks(String),
    /// Let go of the connection, and tell the schedule. If true, what plays goes on from the recording.
    MakeWay(i64, bool),
}

pub fn status_of(r: &recorder::Recording, s: &recorder::Status) -> String {
    let mut all = vec![data::clock(s.length), recorder::size(s.size)];
    if !s.problem.is_empty() {
        all.push(format!("{}. Trying again", s.problem));
    } else if s.full > 0 {
        all.push(format!("the drive will be full at about {}", when(s.full, "%H:%M")));
    }
    if r.until > 0 {
        all.push(format!("until {}", when(r.until, "%H:%M")));
    }
    all.join("  ·  ")
}

const LOUD: [i32; 11] = [40, 50, 60, 70, 80, 90, 100, 110, 125, 150, 175];
/// A search from Live, Movies or Series: what it looks for and where, and what was open before it.
#[derive(Clone)]
struct Seek {
    words: String,
    titles: bool,
    groups: bool,
    /// Only in the category that was open.
    only: bool,
    /// In the two other parts too.
    wide: bool,
    section: Section,
    view: View,
    filter: Only,
    row: usize,
    key: String,
    found: Vec<(Section, Spot)>,
}

/// What can be ticked in it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tick {
    Titles,
    Groups,
    Only,
    Wide,
}

/// The search as it is shown.
pub struct Sought {
    pub name: String,
    pub words: String,
    /// What it is, its name, and whether it is ticked.
    pub ticks: Vec<(Tick, String, bool)>,
    /// The categories that were found.
    pub groups: Vec<Side>,
    /// What stands above the titles.
    pub heading: String,
}

/// So many entries a menu may have before a search is better.
const MANY: usize = 60;

impl Tv {
    /// With everything that is saved, apart from the playlist. Returns the playlist's account.
    pub fn open(&mut self) -> Option<Account> {
        *self = Tv { lib: Library::open(), sync: Sync::load(), places: std::mem::take(&mut self.places), ..Default::default() };
        self.lib.sharing = self.sync.on();
        if let Some(password) = self.sync.resume_signing() {
            // Without one it was for getting the playlists, and the page for that is shown again.
            self.getting = password.is_empty();
            (self.password, self.resumed) = (password, !self.getting);
        }
        let s = &mut self.lib.settings;
        // The search looks in everything, but nobody wants to begin with that.
        if s.section == Section::All {
            s.section = Section::Live;
        }
        let account = s.accounts.iter().find(|a| a.id == s.active).or(s.accounts.first()).cloned()?;
        self.lib.names = Names::load(&account);
        self.lib.account = account.clone();
        Some(account)
    }

    /// A playlist that is entered again keeps its id, and with that its history and favourites.
    pub fn known_as(&self, mut new: Account) -> Account {
        if let Some(old) = self.lib.settings.accounts.iter().find(|a| a.same_as(&new)) {
            (new.id, new.name) = (old.id.clone(), old.name.clone());
            new.agent = old.agent.clone();
            if new.guide.is_empty() {
                new.guide = old.guide.clone();
            }
        }
        new
    }

    /// Uses this playlist from now on. The others stay, with what was watched in them.
    pub fn use_account(&mut self, account: Account, list: Playlist) {
        self.stopped();
        if self.lib.account.id != account.id {
            (self.guide, self.guide_tried, self.names_tried, self.channels) = Default::default();
            self.texts = None;
            self.infos = None;
            self.ratings = None;
        }
        let s = &mut self.lib.settings;
        s.active = account.id.clone();
        match s.accounts.iter_mut().find(|a| a.id == account.id) {
            Some(old) => *old = account.clone(),
            None => s.accounts.push(account.clone()),
        }
        s.save();
        self.lib.names = Names::load(&account);
        (self.lib.account, self.lib.playlist, self.lib.view) = (account, Playlist::default(), View::All);
        self.lib.arrange();
        self.tried = Some(Instant::now());
        self.take(list, "");
    }

    /// The playlist after the one in use, if there are several.
    pub fn next_account(&self) -> Option<Account> {
        let all = &self.lib.settings.accounts;
        let at = all.iter().position(|a| a.id == self.lib.account.id)?;
        Some(all[(at + 1) % all.len()].clone()).filter(|_| all.len() > 1)
    }

    /// Takes a newer playlist into use. `key` is the title that is chosen now: returns its row.
    pub fn take(&mut self, list: Playlist, key: &str) -> usize {
        // They name titles by their numbers in the earlier playlist.
        self.offers.clear();
        self.lib.take(Some(list));
        let events = self.lib.take_events();
        if !events.is_empty() {
            self.note = format!("{events}. See Favourites under Live");
        }
        if !matches!(self.lib.view, View::Show(_)) {
            self.back = None;
        }
        self.lib.update_plans(&self.guide);
        crate::laps::lap("recordings");
        self.update();
        crate::laps::lap("rows");
        self.row_of(key).unwrap_or(0)
    }

    /// The row that was meant: the list may have changed since it was drawn.
    pub fn meant(&self, row: usize, key: &str) -> usize {
        if key.is_empty() || self.key_at(row) == key { row } else { self.row_of(key).unwrap_or(usize::MAX) }
    }

    /// Whether the playlist should be fetched again now. Never ask this during playback.
    pub fn due(&mut self, starting: bool) -> bool {
        if self.lib.recorder.running().is_some() {
            return false;
        }
        let age = std::fs::metadata(self.lib.account.playlist_file()).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        let due = self.tried.is_none_or(|t| t.elapsed() > RETRY) && store::refresh_due(self.lib.settings.refresh_hours, age, starting);
        if due {
            self.tried = Some(Instant::now());
        }
        due
    }

    /// The same for the TV guide.
    pub fn guide_due(&mut self, starting: bool) -> bool {
        let account = &self.lib.account;
        if self.lib.recorder.running().is_some() || account.link.is_empty() || account.guide_links(&self.lib.playlist.guide_link).is_empty() {
            return false;
        }
        let age = std::fs::metadata(account.guide_file(0)).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        // "At each opening" goes on being due until it was tried: something may play until then.
        let due = self.guide_tried.is_none_or(|t| t.elapsed() > RETRY) && store::refresh_due(self.lib.settings.refresh_hours, age, starting || self.guide_tried.is_none());
        if due {
            self.guide_tried = Some(Instant::now());
        }
        due
    }

    /// Takes a newer TV guide into use.
    pub fn take_guide(&mut self, guide: Guide) {
        self.guide_tried = Some(Instant::now());
        self.take_saved_guide(guide);
    }

    /// The one that was saved is no reason to wait with fetching a newer one.
    pub fn take_saved_guide(&mut self, guide: Guide) {
        self.guide = guide;
        self.news += 1;
        self.lib.update_plans(&self.guide);
        if let Some(t) = &mut self.texts {
            t.clear();
        }
    }

    /// Series whose names should be looked for now in the provider's lists, if any.
    pub fn nameless(&mut self) -> Option<(Vec<Wanted>, HashMap<String, HashSet<String>>)> {
        let tried = self.names_tried.is_some_and(|t| t.elapsed() < NAMES);
        if tried || self.is_busy() || !self.lib.settings.descriptions || self.lib.playlist.shows.is_empty() {
            return None;
        }
        self.names_tried = Some(Instant::now());
        self.lib.nameless()
    }

    /// The looking was cut short: it begins again at the next chance.
    pub fn names_later(&mut self) {
        self.names_tried = None;
    }

    /// Takes the names that were found into use. `key` is the title that is chosen now: returns its
    /// row, or None if nothing has changed.
    pub fn take_names(&mut self, names: Names, key: &str) -> Option<usize> {
        if !self.lib.meet_names(names) {
            return None;
        }
        self.offers.clear();
        self.lib.take(None);
        if !matches!(self.lib.view, View::Show(_)) {
            self.back = None;
        }
        self.update();
        Some(self.row_of(key).unwrap_or(0))
    }

    /// The provider's connection is in use.
    fn is_busy(&self) -> bool {
        self.playing.is_some() || self.lib.recorder.running().is_some()
    }

    fn update(&mut self) {
        self.lib.update_rows();
        if self.seek.is_some() && !matches!(self.lib.view, View::Show(_)) {
            self.look_for_groups();
        } else if self.searching && self.lib.view == View::All && self.lib.search.trim().is_empty() {
            // Everything there is would be no answer to nothing.
            self.lib.rows.clear();
            self.lib.found.clear();
        } else if !self.lib.search.trim().is_empty() && !(self.searching && self.lib.section() == Section::Live && !self.programmes) {
            self.lib.add_programmes(&self.guide, now(), self.programmes);
        }
        self.opened = self.lib.opened_keys();
        self.new = self.lib.new_items();
    }

    // --- places ---

    pub fn has(&self, place: Place) -> bool {
        if place == Place::Recordings {
            // It stays when the last one is deleted in it.
            // With a folder in the network, other devices may have recorded something there.
            return self.lib.count_recordings() > 0 || self.place() == place || !self.lib.settings.share_folder.is_empty() && !cfg!(target_family = "wasm");
        }
        self.lib.playlist.groups.iter().any(|g| g.count(place.section()) > 0)
    }

    pub fn place(&self) -> Place {
        if self.searching {
            return Place::Search;
        }
        let part = |s| match s {
            Section::Movies => Place::Movies,
            Section::Series => Place::Series,
            _ => Place::Live,
        };
        if let Some(s) = &self.seek {
            return part(s.section);
        }
        if self.lib.view == View::Recordings {
            return Place::Recordings;
        }
        part(self.lib.section())
    }

    /// Remembers where this place is left. `key` is the title that is chosen, by its row.
    pub fn rest(&mut self, row: usize, key: &str) {
        if self.searching || self.before.is_some() || self.seek.is_some() {
            return;
        }
        let (view, key) = match (&self.lib.view, &self.back) {
            (View::Show(n), Some((view, ..))) => (view.clone(), self.lib.key_of(Row::Show(*n))),
            (View::Show(_), None) => return,
            (view, _) => (view.clone(), if self.key_at(row) == key { key.to_string() } else { String::new() }),
        };
        self.lib.note_place(&view, &key);
    }

    /// Opens the part of the playlist that was used last where it was left, once for each playlist.
    /// Returns the row to choose.
    pub fn resume(&mut self) -> usize {
        if self.lib.placed == self.lib.account.id || self.lib.playlist.len() == 0 {
            return 0;
        }
        self.lib.placed = self.lib.account.id.clone();
        self.take_place()
    }

    fn take_place(&mut self) -> usize {
        let key = self.lib.take_place();
        self.update();
        self.row_of(&key).unwrap_or(0)
    }

    /// Goes to a place, as it was left. Returns the row to choose.
    pub fn go(&mut self, place: Place) -> usize {
        self.back = None;
        self.lib.search.clear();
        self.programmes = false;
        self.searching = place == Place::Search;
        self.before = None;
        (self.seek, self.sought) = (None, None);
        self.lib.only = Only::Everything;
        self.lib.view = View::All;
        if place.section() != self.lib.settings.section {
            self.lib.settings.section = place.section();
            if place != Place::Search {
                self.lib.settings.save();
            }
        }
        match place {
            Place::Search => {}
            Place::Recordings => self.lib.show(View::Recordings),
            _ => return self.take_place(),
        }
        self.update();
        0
    }

    /// Looks for titles with these words.
    pub fn search(&mut self, words: &str) {
        if let (View::Show(_), Some((view, ..))) = (&self.lib.view, self.back.take()) {
            self.lib.view = view;
        }
        self.lib.search = words.into();
        self.update();
    }

    /// Looks for titles in all of the place that is open, whichever category was chosen. That one comes back
    /// when there are no words any more.
    pub fn find_here(&mut self, words: &str) {
        if self.searching {
            return self.search(words);
        }
        if let (View::Show(_), Some((view, ..))) = (&self.lib.view, self.back.take()) {
            self.lib.view = view;
        }
        if words.trim().is_empty() {
            self.lib.search.clear();
            if let Some(view) = self.before.take() {
                self.lib.view = view;
            }
        } else {
            if self.before.is_none() {
                self.before = Some(self.lib.view.clone());
            }
            if self.lib.view != View::Recordings {
                self.lib.view = View::All;
            }
            self.lib.search = words.into();
        }
        self.update();
    }

    /// What the field above the list searches, or nothing where there is none.
    pub fn seeks(&self) -> String {
        if self.searching || self.seek.is_some() || matches!(self.lib.view, View::Show(_) | View::Recordings) || self.lib.playlist.len() == 0 {
            return String::new();
        }
        format!("Search {}", self.name_of_view(&self.lib.view, self.lib.section()))
    }

    fn name_of_view(&self, view: &View, section: Section) -> String {
        match view {
            View::Group(name) | View::Own(name) => name.clone(),
            View::Favourites => "Favourites".into(),
            View::Next => "Watch next".into(),
            View::Continue if section == Section::Live => "Recent channels".into(),
            View::Continue => "Continue".into(),
            _ => match section {
                Section::Movies => "all movies",
                Section::Series => "all series",
                _ => "all channels",
            }.into(),
        }
    }

    /// Opens the search from a list. `groups` if that was the categories, or else the titles, and the chosen one.
    pub fn seek(&mut self, groups: bool, row: usize, key: &str) {
        if self.seeks().is_empty() {
            return;
        }
        let view = self.lib.view.clone();
        // Without the heading that a playlist without parts would have.
        let section = match self.place() {
            Place::Movies => Section::Movies,
            Place::Series => Section::Series,
            _ => Section::Live,
        };
        let only = !groups && view != View::All;
        self.sought = None;
        self.before = None;
        self.seek = Some(Seek { words: String::new(), titles: !groups, groups, only, wide: false, section, view, filter: self.lib.only, row, key: key.into(), found: vec![] });
        self.lib.only = Only::Everything;
        self.look();
    }

    /// Shows what the search finds now.
    fn look(&mut self) {
        let Some(s) = &self.seek else { return };
        self.back = None;
        self.lib.settings.section = if s.wide { Section::All } else { s.section };
        self.lib.view = if s.only { s.view.clone() } else { View::All };
        self.lib.search = s.words.clone();
        self.update();
    }

    /// The titles are in the list already, unless they are not wanted.
    fn look_for_groups(&mut self) {
        let Some(s) = &self.seek else { return };
        let blank = s.words.trim().is_empty();
        if blank || !s.titles {
            self.lib.rows.clear();
            self.lib.found.clear();
        }
        let mut found = vec![];
        if !blank && s.groups {
            let (words, lib) = (data::words(&s.words), &self.lib);
            let fits = |name: &str| data::has_words(&name.to_lowercase(), &words);
            for part in [s.section, Section::Live, Section::Movies, Section::Series] {
                if part != s.section && !s.wide || found.iter().any(|(p, _)| *p == part) {
                    continue;
                }
                found.extend(lib.folders_in(part).iter().filter(|f| fits(&f.name)).map(|f| (part, Spot::Own(f.name.clone()))));
                found.extend(lib.groups.iter().filter(|g| !lib.hides(**g, part) && lib.playlist.groups[**g].count(part) > 0 && fits(&lib.playlist.groups[**g].name)).map(|g| (part, Spot::Group(*g))));
            }
        }
        if let Some(s) = &mut self.seek {
            s.found = found;
        }
    }

    /// The search that is open, as it is shown. None while there is no such search, or a series is open in it.
    pub fn sought(&self) -> Option<Sought> {
        let s = self.seek.as_ref().filter(|_| !matches!(self.lib.view, View::Show(_)))?;
        let lib = &self.lib;
        let (name, titles, wide) = match s.section {
            Section::Movies => ("Movies", "Titles", "Live TV and series too"),
            Section::Series => ("Series", "Titles", "Live TV and movies too"),
            _ => ("Live TV", "Channels", "Movies and series too"),
        };
        let mut ticks = vec![(Tick::Titles, titles.to_string(), s.titles), (Tick::Groups, "Categories".into(), s.groups)];
        let within = self.name_of_view(&s.view, s.section);
        if s.view != View::All {
            ticks.push((Tick::Only, format!("Only in {within}"), s.only));
        }
        // There is nothing more in a playlist with channels only.
        if [Section::Live, Section::Movies, Section::Series].iter().any(|p| *p != s.section && lib.playlist.groups.iter().any(|g| g.count(*p) > 0)) {
            ticks.push((Tick::Wide, wide.into(), s.wide));
        }
        let groups = s.found.iter().map(|(part, spot)| {
            let other = (*part != s.section).then_some(match part {
                Section::Movies => "Movies",
                Section::Series => "Series",
                _ => "Live TV",
            });
            let side = match spot {
                Spot::Own(name) => Side { name: name.clone(), note: "Yours".into(), ..Default::default() },
                Spot::Group(g) => self.group_side(*g, *part),
                _ => Default::default(),
            };
            Side { note: other.map_or(side.note, String::from), ..side }
        }).collect();
        let heading = if lib.rows.is_empty() { String::new() } else if s.only { format!("{titles} in {within}") } else if s.wide { "Titles".into() } else { titles.into() };
        Some(Sought { name: format!("Search in {name}"), words: s.words.clone(), ticks, groups, heading })
    }

    /// Looks for these words in the search that is open.
    pub fn seek_words(&mut self, words: &str) {
        if let Some(s) = &mut self.seek {
            s.words = words.into();
            self.look();
        }
    }

    /// Ticks or unticks this one of them. One kind of thing is always looked for, and only one place counts.
    pub fn seek_tick(&mut self, n: usize) {
        let Some(tick) = self.sought().and_then(|s| s.ticks.get(n).map(|t| t.0)) else { return };
        let Some(s) = &mut self.seek else { return };
        match tick {
            Tick::Titles => s.titles = !s.titles || !s.groups,
            Tick::Groups => s.groups = !s.groups || !s.titles,
            Tick::Only => (s.only, s.wide) = (!s.only, s.wide && s.only),
            Tick::Wide => (s.wide, s.only) = (!s.wide, s.only && s.wide),
        }
        self.look();
    }

    /// Opens a category that was found. `seek_again` leads back from it.
    pub fn seek_open(&mut self, n: usize) -> usize {
        let Some((part, spot)) = self.seek.as_ref().and_then(|s| s.found.get(n).cloned()) else { return 0 };
        self.sought = self.seek.take();
        self.lib.search.clear();
        self.lib.settings.section = part;
        self.lib.settings.save();
        self.lib.show(match spot {
            Spot::Own(name) => View::Own(name),
            Spot::Group(g) => View::Group(self.lib.playlist.groups[g].name.clone()),
            _ => View::All,
        });
        self.update();
        0
    }

    /// Back to what the search had found, from a category that was opened there. False if that isn't where it is.
    pub fn seek_again(&mut self) -> bool {
        let Some(s) = self.sought.take() else { return false };
        self.seek = Some(s);
        self.look();
        true
    }

    /// A category is open that the search had found.
    pub fn is_sought(&self) -> bool {
        self.sought.is_some() && self.seek.is_none() && !matches!(self.lib.view, View::Show(_))
    }

    /// Closes the search. Everything is as it was before it. Returns the row to choose.
    pub fn seek_end(&mut self) -> usize {
        let Some(s) = self.seek.take() else { return 0 };
        self.back = None;
        self.lib.search.clear();
        (self.lib.settings.section, self.lib.only) = (s.section, s.filter);
        self.lib.view = s.view;
        self.update();
        self.row_of(&s.key).unwrap_or(s.row.min(self.lib.rows.len().saturating_sub(1)))
    }

    /// Which entries beside the list have these words in their name.
    pub fn side_with(&self, words: &str) -> Vec<usize> {
        let words = data::words(words);
        self.side().iter().enumerate().filter(|(_, s)| data::has_words(&s.name.to_lowercase(), &words)).map(|(n, _)| n).collect()
    }

    /// Whether the channels are shown with their programmes along the time. A list is better as long
    /// as there is no TV guide at all.
    pub fn guides(&self) -> bool {
        self.place() == Place::Live && self.lib.section() == Section::Live && !self.guide.is_empty() && self.before.is_none() && self.seek.is_none()
    }

    /// Whether the list shows covers.
    pub fn covers(&self) -> bool {
        let films = match self.lib.view {
            View::All | View::Group(_) | View::Own(_) | View::Next => matches!(self.lib.section(), Section::Movies | Section::Series),
            View::Favourites => matches!(self.lib.part, Section::Movies | Section::Series),
            View::Continue => matches!(self.lib.begun, Section::Movies | Section::Series),
            _ => false,
        };
        // In all parts at once they stay as they are where the search began.
        let films = films || self.seek.as_ref().is_some_and(|s| s.wide && s.section != Section::Live && self.lib.view == View::All);
        films && !self.lib.settings.film_list
    }

    /// Categories in the order shown, by their number in the playlist.
    fn groups(&self) -> Vec<usize> {
        let section = self.lib.section();
        self.lib.groups.iter().copied().filter(|g| !self.lib.hides(*g, section) && self.lib.playlist.groups[*g].count(section) > 0).collect()
    }

    /// The user's own categories that have something in this section, or nothing at all yet.
    fn folders(&self) -> Vec<&str> {
        self.lib.folders_in(self.lib.section()).iter().map(|f| f.name.as_str()).collect()
    }

    /// What stands beside the list, in its order.
    fn spots(&self) -> Vec<Spot> {
        if self.lib.view == View::Recordings {
            return vec![Spot::Recordings];
        }
        let live = self.lib.section() == Section::Live;
        let mut all = vec![];
        // It stays in place when the last one is taken out of it.
        if self.lib.has_favourites(self.lib.section()) || self.lib.view == View::Favourites {
            all.push(Spot::Loved);
        }
        if !live || self.lib.settings.recent {
            all.push(Spot::Begun);
        }
        if !live && (self.lib.next_in(self.lib.section()) > 0 || self.lib.view == View::Next) {
            all.push(Spot::Next);
        }
        all.push(Spot::All);
        all.extend(self.folders().into_iter().map(|f| Spot::Own(f.into())));
        all.extend(self.groups().into_iter().map(Spot::Group));
        all
    }

    /// How many favourites this part has.
    fn loved(&self) -> usize {
        self.lib.favourites_in(self.lib.section())
    }

    /// Which of them is open.
    fn spot(&self) -> Spot {
        match &self.lib.view {
            View::Continue => Spot::Begun,
            View::Next => Spot::Next,
            View::Recordings => Spot::Recordings,
            View::Favourites => Spot::Loved,
            View::Own(name) => Spot::Own(name.clone()),
            View::Group(name) => self.groups().into_iter().find(|g| self.lib.playlist.groups[*g].name == *name).map_or(Spot::All, Spot::Group),
            _ => Spot::All,
        }
    }

    fn place_of_spot(&self, spot: &Spot) -> usize {
        let all = self.spots();
        all.iter().position(|s| s == spot).or_else(|| all.iter().position(|s| *s == Spot::All)).unwrap_or(0)
    }

    /// The category at this place beside the list, by its place in `groups`.
    fn group_at(&self, side: usize) -> Option<usize> {
        let Some(Spot::Group(g)) = self.spots().get(side).cloned() else { return None };
        self.groups().iter().position(|n| *n == g)
    }

    /// The parts of a playlist that can be searched.
    const SEARCHED: [(Section, &str); 5] = [(Section::All, "Everything"), (Section::Live, "Channels"), (Section::Live, Self::PROGRAMMES), (Section::Movies, "Movies"), (Section::Series, "Series")];
    const PROGRAMMES: &str = "TV programmes";

    /// A category of the playlist, with how many titles of it can be seen.
    fn group_side(&self, g: usize, part: Section) -> Side {
        let n = self.lib.count_in(g, part);
        Side { name: self.lib.playlist.groups[g].name.clone(), note: if n > 0 { count(n) } else { String::new() }, news: false, lock: self.lib.lock_of(g, part) }
    }

    pub fn side(&self) -> Vec<Side> {
        let lib = &self.lib;
        let entry = |name: &str, n: usize| Side { name: name.into(), note: if n > 0 { count(n) } else { String::new() }, ..Default::default() };
        match lib.view {
            View::Show(show) => {
                let news = lib.seasons_with_news(show);
                let note = |p: shows::Progress| if p.done == p.all { "Watched".into() } else if p.done > 0 { format!("{} of {}", p.done, p.all) } else { p.all.to_string() };
                lib.progress_by_season(show).into_iter().map(|(s, p)| Side { name: shows::season_name(s), note: note(p), news: news.contains(&s), ..Default::default() }).collect()
            }
            _ if self.searching => Self::SEARCHED.map(|p| entry(p.1, 0)).into(),
            _ => {
                let section = lib.section();
                let all = ["All channels", "All movies", "All series", "Everything"][section as usize];
                self.spots().into_iter().map(|s| match s {
                    Spot::Begun => Side { news: section != Section::Live && !lib.news().is_empty(), ..entry(if section == Section::Live { "Recent channels" } else { "Continue" }, 0) },
                    Spot::Next => entry("Watch next", lib.next_in(section)),
                    Spot::Recordings => entry("All recordings", lib.count_recordings()),
                    Spot::All => entry(all, lib.titles(section)),
                    Spot::Loved => Side { news: section != Section::Live && lib.favourite_news(), ..entry("Favourites", self.loved()) },
                    Spot::Own(name) => Side { name, note: "Yours".into(), ..Default::default() },
                    Spot::Group(g) => self.group_side(g, section),
                }).collect()
            }
        }
    }

    /// Which entry beside the list is the one shown. In a series that depends on the row.
    pub fn side_at(&self, row: usize) -> usize {
        match &self.lib.view {
            View::Show(show) => {
                let rows = &self.lib.rows[..(row + 1).min(self.lib.rows.len())];
                let season = rows.iter().rev().find_map(|r| if let Row::Season(s) = r { Some(*s) } else { None });
                self.lib.playlist.shows[*show].seasons().iter().position(|s| Some(*s) == season).unwrap_or(0)
            }
            _ if self.searching => Self::SEARCHED.iter().position(|p| p.0 == self.lib.settings.section && self.programmes == (p.1 == Self::PROGRAMMES)).unwrap_or(0),
            _ => self.place_of_spot(&self.spot()),
        }
    }

    /// Shows what an entry beside the list stands for. Returns the row to choose.
    pub fn choose_side(&mut self, n: usize) -> usize {
        match self.lib.view {
            View::Show(show) => {
                let season = self.lib.playlist.shows[show].seasons().get(n).copied();
                return self.lib.rows.iter().position(|r| matches!(r, Row::Season(s) if Some(*s) == season)).map_or(0, |r| r + 1);
            }
            _ if self.searching => {
                let what = Self::SEARCHED.get(n).unwrap_or(&Self::SEARCHED[0]);
                (self.lib.settings.section, self.programmes) = (what.0, what.1 == Self::PROGRAMMES);
            }
            _ => {
                let spot = self.spots().get(n).cloned().unwrap_or(Spot::All);
                self.sought = None;
                if self.before.take().is_some() | self.seek.take().is_some() {
                    self.lib.search.clear();
                }
                self.lib.show(match spot {
                    Spot::Loved => View::Favourites,
                    Spot::Begun => View::Continue,
                    Spot::Next => View::Next,
                    Spot::Recordings => View::Recordings,
                    Spot::All => View::All,
                    Spot::Own(name) => View::Own(name),
                    Spot::Group(g) => View::Group(self.lib.playlist.groups[g].name.clone()),
                });
            }
        }
        self.update();
        0
    }

    /// The name of the open series.
    pub fn show_name(&self) -> Option<&str> {
        if let View::Show(n) = self.lib.view { Some(&self.lib.playlist.shows[n].name) } else { None }
    }

    /// Opens a series from this row, and returns the row of the episode to go on with.
    pub fn open_show(&mut self, show: usize, from: usize) -> usize {
        if !matches!(self.lib.view, View::Show(_)) {
            // The words searched for would leave out episodes.
            self.back = Some((self.lib.view.clone(), from, std::mem::take(&mut self.lib.search)));
        }
        self.lib.view = View::Show(show);
        // What the provider knows about its episodes is better than a guess from their titles.
        if let Some(info) = self.info_of(Row::Show(show), true).0
            && let Some(names) = self.lib.put_right(show, &info)
            && self.lib.meet_names(names)
        {
            self.offers.clear();
            self.lib.take(None);
        }
        self.update();
        self.go_on_row()
    }

    /// The row of the episode to go on with in the open series.
    fn go_on_row(&self) -> usize {
        let View::Show(show) = self.lib.view else { return 0 };
        let next = self.lib.next_up(show).0.map(Row::Item);
        self.lib.rows.iter().position(|r| Some(*r) == next).unwrap_or(0)
    }

    /// The numbers of the open series, if the provider has to be asked for its episodes first.
    pub fn unknown(&self) -> Option<Vec<(u64, i64)>> {
        if let View::Show(n) = self.lib.view { self.lib.unknown(n) } else { None }
    }

    /// They are there now, or could not be fetched. Returns the row to choose, or None if the user has
    /// left the series.
    pub fn fill(&mut self, fetched: bool) -> Option<usize> {
        if fetched {
            self.offers.clear();
            self.lib.fill();
            self.lib.take(None);
        }
        if self.unknown().is_some() {
            self.note = if fetched { "Your provider lists no episodes for this series" } else { "The episodes couldn't be loaded. Open the series again to retry" }.into();
        }
        self.update();
        matches!(self.lib.view, View::Show(_)).then(|| self.go_on_row())
    }

    /// The channel to begin with, if the user wants that.
    pub fn first_channel(&mut self) -> Option<Play> {
        // It would ask right away otherwise.
        let n = self.lib.first_channel().filter(|n| !self.lib.disturbs(&self.lib.key_of(Row::Item(*n))));
        self.play_key(n)
    }

    /// Back to where the series was opened from. Returns the row to choose, or None if none is open.
    pub fn leave_show(&mut self) -> Option<usize> {
        if !matches!(self.lib.view, View::Show(_)) {
            return None;
        }
        let (view, row, search) = self.back.take().unwrap_or_default();
        (self.lib.view, self.lib.search) = (view, search);
        self.update();
        Some(row.min(self.lib.rows.len().saturating_sub(1)))
    }

    /// Whether the title of a row, or the series that is open, is a favourite. None if it can't be one.
    pub fn starred(&self, row: usize) -> Option<bool> {
        self.star_of(row).map(|pick| self.lib.is_favourite(pick))
    }

    fn star_of(&self, row: usize) -> Option<Row> {
        if let View::Show(n) = self.lib.view { Some(Row::Show(n)) } else { self.lib.pick_at(row) }
    }

    /// Makes it a favourite, or no longer one. Returns the row to choose.
    pub fn star(&mut self, row: usize) -> usize {
        let Some(pick) = self.star_of(row) else { return row };
        let (key, title) = (self.lib.key_of(pick), self.lib.title_of(pick).to_string());
        self.lib.toggle_favourite(&key, &title);
        self.update();
        row.min(self.lib.rows.len().saturating_sub(1))
    }

    // --- the list ---

    pub fn line(&mut self, row: usize) -> Option<Line> {
        let what = *self.lib.rows.get(row)?;
        let mut line = self.lib.line(row, || &self.opened, &self.new);
        if let Row::Aired(_) = what {
            line.text = Some(std::mem::take(&mut line.sub).into());
        }
        let Row::Item(n) = what else { return Some(line) };
        if self.lib.playlist.item(n).is_live() {
            let time = now();
            if self.lib.settings.numbers {
                line.number = (row + 1).to_string();
            }
            if let Some(p) = self.lib.tune(&self.guide, n).on_now(time) {
                (line.text, line.end, line.part) = (Some(p.title.into()), format!("until {}", when(p.stop, "%H:%M")), Some(p.part(time)));
            }
        } else if matches!(self.lib.view, View::Show(_)) {
            let known = self.info_of(what, false).0;
            if let Some(e) = known.as_ref().and_then(|i| i.episodes.get(&info::number(&self.lib.key_of(what))?)) {
                if !line.number.is_empty() && !e.name.is_empty() {
                    line.title = e.name.clone();
                }
                if line.end.is_empty() && e.length > 0 {
                    line.end = library::length(e.length);
                }
            }
        }
        Some(line)
    }

    /// Rows may say something new when this has changed.
    pub fn news(&mut self) -> u32 {
        if let Some(told) = self.lib.recorder.take_news() {
            self.note = told;
        }
        if self.infos.as_mut().is_some_and(Infos::update) {
            self.news += 1;
        }
        // Rows say nothing of these.
        if self.ratings.as_mut().is_some_and(Ratings::update)
            && let Some(problem) = self.ratings.as_ref().and_then(|r| r.problem)
        {
            self.note = problem.into();
        }
        self.news
    }

    // --- what titles are about ---

    /// What is known about a film or series, and whether an answer is on its way. The provider is
    /// only asked with `ask`: when the user stays on the title.
    fn info_of(&mut self, row: Row, ask: bool) -> (Option<Arc<Info>>, bool) {
        let row = match row {
            Row::Item(n) => self.lib.playlist.show_of(n).map_or(row, Row::Show),
            row => row,
        };
        self.news();
        let busy = self.is_busy();
        let infos = self.infos.get_or_insert_with(|| Infos::new(|| ()));
        let find = self.lib.settings.find_covers.then(|| self.lib.settings.tmdb_key.trim().to_string());
        infos.set_find(find.as_deref());
        let key = self.lib.info_key(row);
        let known = infos.saved(&self.lib.account, &key, || self.lib.ask_of(row));
        if ask && self.lib.settings.descriptions && !infos.waits(&key) && let Some(what) = self.lib.ask_of(row) {
            infos.rest_on(&self.lib.account, what, busy, find.as_deref());
        }
        (known, infos.waits(&key))
    }

    /// The text about a programme, or None while it is read from the disk.
    fn text_of(&mut self, at: Option<guide::TextAt>) -> Option<String> {
        if at.is_none() {
            return Some(String::new());
        }
        self.texts.get_or_insert_with(|| guide::Reader::new(|| ())).get(&self.guide, at).map(|t| t.to_string())
    }

    /// What a channel shows at this time, or now. `start` is that of a programme in the guide.
    fn about_channel(&mut self, n: usize, start: Option<i64>, whole: bool) -> About {
        let (time, i) = (now(), self.lib.playlist.item(n));
        let (name, tuned) = (self.lib.name_of(n), self.lib.tune(&self.guide, n));
        let shown = start.and_then(|s| tuned.starting(s)).or_else(|| tuned.on_now(time));
        let Some(p) = shown else {
            let text = if self.guide.is_empty() { "" } else { "The TV guide lists nothing for this channel." };
            return About { title: name, facts: self.lib.playlist.groups[i.group].name.clone(), text: text.into(), ..Default::default() };
        };
        let on = p.start <= time && time < p.stop;
        let day = if when(p.start, "%F") == when(time, "%F") { String::new() } else { when(p.start, "%A ") };
        let state = if on { library::left((p.stop - time) * 1000) } else { library::length((p.stop - p.start) as u32) };
        let mut facts = vec![name, format!("{day}{} – {}", when(p.start, "%H:%M"), when(p.stop, "%H:%M")), state];
        let (title, stop, text, part) = (p.title.to_string(), p.stop, p.text, on.then(|| p.part(time)));
        let again = if whole && start.is_some() { tuned.again(p.title, p.start) } else { vec![] };
        let keeps = self.lib.keeps(n);
        if on && keeps > 0 {
            facts.push(format!("Catch-up, {}", library::counted(keeps as usize, "day")));
        }
        let next: Vec<String> = tuned.upcoming(stop).filter(|p| p.start >= stop).take(if whole { 12 } else { 1 }).map(|p| format!("{}  {}", when(p.start, "%H:%M"), p.title)).collect();
        if !whole && start.is_none() {
            facts.extend(next.first().map(|n| format!("then {n}")));
        }
        if let Some(start) = start {
            let key = self.lib.key_of(Row::Item(n));
            if stop <= time && self.lib.can_replay(n, start, time) {
                facts.push("Can still be watched".into());
            } else if self.lib.reminds(&key, start) {
                facts.push("You will be reminded".into());
            }
        }
        let read = self.text_of(text);
        let waiting = read.is_none();
        let mut text = read.unwrap_or_default();
        if !again.is_empty() {
            text = format!("{text}\n\nAlso\n{}", again.into_iter().map(|t| library::day(t, time)).collect::<Vec<_>>().join("\n")).trim_start().into();
        }
        if whole && !next.is_empty() {
            text = format!("{text}\n\nNext\n{}", next.join("\n")).trim_start().into();
        }
        About { title, facts: facts.join("  ·  "), text, waiting, part }
    }

    /// What the series is about whose episodes are listed.
    pub fn about_opened(&mut self, whole: bool) -> About {
        let View::Show(n) = self.lib.view else { return About::default() };
        self.about_title(Row::Show(n), whole)
    }

    /// Whether a row starts a film, an episode or a recording. Such a one is chosen first by touch, so
    /// that nothing starts by accident. Channels start at once.
    pub fn starts(&self, row: usize) -> bool {
        match self.lib.rows.get(row) {
            Some(Row::Item(n)) => !self.lib.playlist.item(*n).is_live(),
            Some(Row::Past(n)) => !self.lib.history.entries[*n].live,
            Some(Row::File(_) | Row::Rec(_)) => true,
            _ => false,
        }
    }

    /// What the title in a row is about. The provider is asked about it, so do this only when the
    /// user stays there. `whole` adds what a page of its own has room for.
    pub fn about(&mut self, r: usize, whole: bool) -> About {
        let Some(row) = self.lib.rows.get(r).copied() else { return About::default() };
        if let Row::Aired(n) = row {
            let (item, start) = (self.lib.aired[n].item, self.lib.aired[n].start);
            return self.about_channel(item, Some(start), whole);
        }
        if let Row::Plan(n) = row {
            let p = &self.lib.plans[n];
            let mut facts = vec![format!("{}, {} to {}", when(p.start, "%A %d %B"), when(p.start, "%H:%M"), when(p.stop, "%H:%M"))];
            if !p.trial {
                facts.insert(0, p.name.clone());
            }
            let place = self.places.iter().find(|o| o.1 == p.folder).map_or_else(|| share::name(&p.folder), |o| o.0.clone());
            let text = match &p.state {
                State::Missed(why) => format!("It was not recorded: {why}."),
                State::Told(what) => format!("{what}."),
                _ if p.trial => "Turn the device off as usual before that time. If it wakes up by itself, planned recordings work while it is off. Nothing is recorded in this test.".into(),
                _ => format!("Recording from {} to {}, even if the app is closed or the device sleeps.\nSaved to: {place}", when(p.from(), "%H:%M"), when(p.until(), "%H:%M")),
            };
            return About { title: p.title().into(), facts: facts.join("  ·  "), text, ..Default::default() };
        }
        if let Some(r) = self.recording_at(r) {
            let mut facts = vec![r.name.clone(), when(r.start, "%A %d %B, %H:%M")];
            // Of one that is running, the line at the bottom tells it as it grows.
            if r.how != How::Running {
                facts.extend([library::length((r.length / 1000) as u32), recorder::size(r.size)]);
            }
            let place = self.places.iter().find(|p| p.1 == r.folder).map_or_else(|| share::name(&r.folder), |p| p.0.clone());
            let state = match &r.how {
                How::Running => "Recording now. You can already watch it.".into(),
                How::Whole => String::new(),
                How::Broken(why) => format!("Ended too early: {why}."),
            };
            return About { title: r.title.clone(), facts: facts.join("  ·  "), text: format!("{state}\nSaved to: {place}").trim_start().into(), ..Default::default() };
        }
        let row = self.lib.item_at(r).map_or(row, Row::Item);
        match row {
            Row::Item(n) if self.lib.playlist.item(n).is_live() => self.about_channel(n, None, whole),
            Row::Item(_) | Row::Show(_) => self.about_title(row, whole),
            Row::Past(n) if crate::past::read_key(&self.lib.history.entries[n].key).is_some() => About { title: self.lib.title_of(row).into(), facts: "An earlier programme".into(), ..Default::default() },
            Row::Past(_) => About { title: self.lib.title_of(row).into(), facts: "No longer in your playlist".into(), ..Default::default() },
            _ => About::default(),
        }
    }

    fn about_title(&mut self, row: Row, whole: bool) -> About {
        let (known, mut waiting) = self.info_of(row, true);
        let looking = waiting;
        let info = known.clone().unwrap_or_default();
        let look = self.lib.look();
        let mut rated = vec![];
        if (look.ages || look.scores) && let Some((ask, place)) = self.lib.rating_of(row, &info) {
            // The provider's answer comes first, because it tells which title it is.
            let (found, more) = self.ratings.get_or_insert_with(|| Ratings::new(|| ())).get(&ask, &look, !waiting);
            waiting |= more;
            let found = found.unwrap_or_default();
            rated = found.facts(&look, self.lib.region(), place, &info.age);
            rated.extend(found.sought(&look, place, &info.age, waiting));
        }
        let busy = self.is_busy();
        let lib = &self.lib;
        let (mut title, mut facts, mut plot, group) = match row {
            Row::Show(n) => {
                let show = &lib.playlist.shows[n];
                (show.name.clone(), vec![info.year.clone(), rated.join("  ·  "), info.genre.clone(), show.size(), Some(lib.show_note(n, &self.opened)).filter(|n| *n != show.size()).unwrap_or_default()], info.plot.clone(), show.group)
            }
            Row::Item(n) => {
                let (i, key) = (lib.playlist.item(n), lib.key_of(row));
                let past = lib.history.get(&key);
                let episode = info::number(&key).and_then(|id| info.episodes.get(&id)).cloned().unwrap_or_default();
                let show = lib.playlist.show_of(n).map(|s| &lib.playlist.shows[s]);
                let long = past.map(|e| (e.length / 1000) as u32).filter(|s| *s > 0).unwrap_or(if show.is_some() { episode.length } else { info.length });
                let year = order::year(i.title).map_or(info.year.clone(), |y| y.to_string());
                let mut facts = vec![year, rated.join("  ·  "), info.genre.clone(), if long > 0 { library::length(long) } else { String::new() }, data::quality(i.title)];
                let mut title = order::year(i.title).map_or(i.title, |y| data::without_year(i.title, y)).to_string();
                if let (Some(show), Some(p)) = (show, lib.playlist.place(n)) {
                    let own = if episode.name.is_empty() { shows::episode_name(i.title) } else { &episode.name };
                    let number = shows::place_text(p.season, p.number);
                    title = if own.is_empty() { number.clone() } else { own.into() };
                    facts.insert(0, if own.is_empty() { show.name.clone() } else { format!("{}, {number}", show.name) });
                }
                facts.push(past.map(library::watched_text).unwrap_or_default());
                (title, facts, if episode.plot.is_empty() { info.plot.clone() } else { episode.plot }, i.group)
            }
            _ => return About::default(),
        };
        facts.retain(|f| !f.is_empty());
        if title.is_empty() {
            title = lib.title_of(row).into();
        }
        if plot.is_empty() {
            let series = !matches!(row, Row::Item(n) if lib.playlist.show_of(n).is_none());
            plot = match &known {
                _ if !lib.settings.descriptions => if whole { "Descriptions are turned off in the settings." } else { "" },
                Some(_) => "No description from your provider.",
                None if looking => "Looking for a description…",
                None if busy && series => "The description loads when nothing is playing.",
                None => "No description found.",
            }.into();
        }
        if whole {
            let of_episode = if let Row::Item(_) = row { info::number(&lib.key_of(row)).and_then(|id| info.episodes.get(&id)) } else { None };
            let added = library::added(of_episode.map_or(info.added, |e| e.added));
            for (name, text) in [("Director", &info.director), ("With", &info.cast), ("Category", &lib.playlist.groups[group].name), ("Added", &added)] {
                if !text.is_empty() {
                    plot += &format!("\n\n{name}: {text}");
                }
            }
        }
        About { title, facts: facts.join("  ·  "), text: plot.trim_start().into(), waiting, part: None }
    }

    // --- the TV guide ---

    /// The programmes of a channel in the TV guide between two times: title, start and stop.
    pub fn programmes(&self, row: usize, from: i64, to: i64) -> Vec<(String, i64, i64)> {
        let Some(n) = self.lib.item_at(row) else { return vec![] };
        self.lib.tune(&self.guide, n).upcoming(from).take_while(|p| p.start < to).map(|p| (p.title.to_string(), p.start, p.stop)).collect()
    }

    /// What the programme is about that starts at this time.
    pub fn programme(&mut self, row: usize, start: i64) -> About {
        self.lib.item_at(row).filter(|n| self.lib.playlist.item(*n).is_live()).map_or(About::default(), |n| self.about_channel(n, Some(start), false))
    }

    /// What a channel shows now, by its key: while it plays.
    pub fn on_now(&mut self, key: &str) -> About {
        let Some(n) = self.lib.find(key) else { return About::default() };
        if self.lib.tune(&self.guide, n).on_now(now()).is_none() {
            return About::default();
        }
        self.about_channel(n, None, false)
    }

    /// The rows that are headings, which can't be chosen.
    pub fn headings(&self) -> Vec<usize> {
        self.lib.rows.iter().enumerate().filter(|(_, r)| r.is_heading()).map(|(n, _)| n).collect()
    }

    /// The row with this title, after the list has changed.
    pub fn row_of(&self, key: &str) -> Option<usize> {
        self.lib.rows.iter().position(|r| self.lib.key_of(*r) == key)
    }

    /// The same, but this row if it is that title too.
    fn place_of(&self, row: usize, key: &str) -> Option<usize> {
        if self.key_at(row) == key { Some(row) } else { self.row_of(key) }
    }

    pub fn key_at(&self, row: usize) -> String {
        self.lib.rows.get(row).map_or(String::new(), |r| self.lib.key_of(*r))
    }

    /// These episodes have been before somebody's eyes, so they are no news any more.
    pub fn saw(&mut self, rows: std::ops::Range<usize>) {
        let View::Show(show) = self.lib.view else { return };
        let rows = &self.lib.rows[rows.start.min(self.lib.rows.len())..rows.end.min(self.lib.rows.len())];
        let items: Vec<usize> = rows.iter().filter_map(|r| if let Row::Item(n) = r { Some(*n) } else { None }).collect();
        self.lib.saw(show, &items);
    }

    /// What pressing OK on a row does.
    pub fn press(&mut self, row: usize) -> Option<Then> {
        match *self.lib.rows.get(row)? {
            Row::Season(_) | Row::Heading(_) => None,
            // Its channel shows something else now, so ask what is meant.
            Row::Aired(n) if self.lib.aired[n].start > now() => {
                let f = self.lib.aired[n].clone();
                self.offers = self.programme_offers(f.item, &f.title, f.start, f.stop);
                Some(Then::Menu)
            }
            Row::Show(n) => Some(Then::Opened(self.open_show(n, row))),
            Row::Plan(_) => {
                self.offers = self.offers_of_row(row);
                Some(Then::Menu)
            }
            _ => Some(Then::Play(row, false)),
        }
    }

    // --- recordings ---

    /// The recording in a row.
    fn recording_at(&self, row: usize) -> Option<recorder::Recording> {
        match *self.lib.rows.get(row)? {
            Row::Rec(n) => self.lib.recordings.get(n).cloned(),
            _ => None,
        }
    }

    fn play_recording(&mut self, key: &str, row: usize, begin: bool) -> Option<Play> {
        let (r, url) = (self.lib.recorder.get(key), self.lib.recorder.address(key));
        let Some((r, url)) = r.zip(url) else {
            self.note = "The recording can't be opened. Check that its drive is connected.".into();
            return None;
        };
        self.stopped();
        self.at = row;
        (self.playing, self.goes_on) = (Some(key.into()), false);
        let start = self.lib.history.get(key).and_then(Watched::resume).filter(|_| !begin).unwrap_or(0);
        Some(Play { row, key: key.into(), title: r.title, live: false, start, length: self.lib.recorder.length(key), url, next: String::new(), earlier: false, listen: false, volume: self.lib.volume_of(&r.channel), from: None })
    }

    /// If playing this now would end the recording that is running: a menu that asks what to do, and
    /// nothing to play. `again` is what to do after that.
    fn asks(&mut self, key: &str, again: Deed) -> Option<Play> {
        if !self.lib.disturbs(key) {
            return None;
        }
        self.ask_which(again);
        Some(Play { row: 0, key: String::new(), title: String::new(), live: false, start: 0, length: 0, url: String::new(), next: String::new(), earlier: false, listen: false, volume: 100, from: None })
    }

    fn ask_which(&mut self, again: Deed) {
        let name = self.lib.recorder.running().map_or(String::new(), |r| r.0.name);
        let offer = |name: String, what: Deed| Offer { name, what };
        self.offers = vec![
            offer(format!("Keep recording {name}"), Deed::Stay),
            offer("Stop recording and watch this".into(), Deed::Instead(Box::new(again.clone()))),
            offer("Try both (many providers allow only one stream)".into(), Deed::Both(Box::new(again))),
        ];
    }

    /// Where a player gets this from now. A channel that is being recorded comes from the recording,
    /// so ask each time before it connects.
    pub fn source(&self, key: &str, url: &str) -> String {
        self.lib.source_of(key, &self.direct(key, url))
    }

    /// The provider's address: the one that played may be the recording's, or lead to what is kept.
    fn direct(&self, key: &str, url: &str) -> String {
        let own = if url.starts_with("http://127.0.0.1:") { self.lib.find(key).map(|n| self.lib.playlist.item(n).url.to_string()) } else { None };
        own.unwrap_or_else(|| url.into())
    }

    /// Keeps a channel from now on, because it was paused and the player has let go of the connection.
    pub fn hold(&self, key: &str, url: &str) -> Result<(), String> {
        self.lib.hold(key, &self.direct(key, url))
    }

    /// From what was kept to what the channel shows now.
    pub fn to_live(&self, key: &str, url: &str) -> String {
        if self.lib.settings.rewind != Mode::Both {
            Rewind::the().end();
        }
        self.source(key, url)
    }

    /// Whether there is more of this recording than when it was opened: how long it is now, or 0.
    pub fn grown(&self, key: &str, position: i64) -> i64 {
        let length = if recorder::is_key(key) { self.lib.recorder.length(key) } else { 0 };
        if length > position + 5_000 { length } else { 0 }
    }

    fn record_folder(&self) -> PathBuf {
        self.lib.record_folder(&self.usual_folder())
    }
    fn usual_folder(&self) -> PathBuf {
        self.places.first().map_or_else(|| store::folder().join("recordings"), |p| p.1.clone())
    }

    /// Ask this often, with what plays: whether something that is planned begins soon. If there is a
    /// question, the menu has what can be done, and without an answer it is recorded.
    pub fn planned(&mut self, playing: &str) -> Soon {
        if let Some(told) = self.lib.schedule.take_news() {
            self.note = told;
        }
        self.lib.look_for_recordings(self.lib.view == View::Recordings);
        if self.lib.schedule.take_changed() | self.lib.recorder.take_changed() {
            self.news += 1;
            if self.lib.view == View::Recordings {
                self.update();
            }
        }
        match self.lib.schedule.ask(playing, self.lib.account.connections < 2) {
            Word::Nothing => Soon::Nothing,
            // What is kept of it lets go of the connection by itself.
            Word::MakeWay(id, true) if Rewind::the().holds(playing) => {
                self.lib.schedule.made_way(id);
                Soon::Nothing
            }
            Word::MakeWay(id, same) => Soon::MakeWay(id, same),
            Word::Soon(plan, ends) => {
                let at = when(plan.from(), "%H:%M");
                let offer = |name: String, what: Deed| Offer { name, what };
                let not = offer("Don't record".into(), Deed::Unplan(plan.id));
                let (text, offers) = match self.lib.recorder.running() {
                    Some((r, _)) if !self.lib.schedule.is_planned(&r.key) => {
                        let text = format!("{} should be recorded at {at}, but {} is still recording", plan.title(), r.title);
                        (text, vec![offer(format!("Finish {} first, then record the other", r.title), Deed::Stay), offer(format!("Stop it at {at} and record {}", plan.title()), Deed::RecordUntil(plan.from())), not])
                    }
                    _ if ends => {
                        let mut all = vec![offer(format!("Record it (playback stops at {at})"), Deed::Stay)];
                        if let Some(n) = self.lib.find(&plan.channel) {
                            all.push(offer(format!("Watch {} while it records", plan.name), Deed::Channel(n)));
                        }
                        all.extend([not, offer("Try both (many providers allow only one stream)".into(), Deed::PlanBoth(plan.id))]);
                        (format!("{} on {} will be recorded at {at}", plan.title(), plan.name), all)
                    }
                    _ => {
                        self.note = format!("{} will be recorded at {at}", plan.title());
                        return Soon::Nothing;
                    }
                };
                self.offers = offers;
                Soon::Asks(text)
            }
        }
    }

    /// What was chosen for recordings also counts for what is planned already.
    pub fn settle_plans(&self) {
        let usual = self.usual_folder();
        self.lib.schedule.configure(&self.lib.record_folder(&usual), &usual, self.lib.settings.record_awake);
    }

    /// What has to happen to what plays before `begin_recording`: 0 nothing, 1 it ends for a moment,
    /// and goes on from the recording, and 2 it ends.
    pub fn makes_way(&self, playing: &str) -> i32 {
        match &self.order {
            // What is kept of the channel lets go of the connection by itself.
            Some(o) if o.channel == playing && Rewind::the().holds(playing) => 0,
            Some(o) if o.channel == playing => 1,
            Some(o) if self.lib.is_disturbed(playing, &o.channel) => 2,
            _ => 0,
        }
    }

    /// Begins what the menu has ordered. Nothing else may use the connection by then.
    pub fn begin_recording(&mut self, wake: impl Fn() + Send + 'static) -> bool {
        let Some(order) = self.order.take() else { return false };
        let name = order.name.clone();
        let done = self.lib.recorder.start(order, wake);
        let good = done.is_ok();
        self.note = done.map_or_else(|e| e, |_| format!("Recording {name}"));
        self.update();
        good
    }

    /// The recording that is running: what it is, and how it is doing. Nothing if there is none.
    pub fn recording(&self) -> Option<(String, String)> {
        let (r, s) = self.lib.recorder.running()?;
        let title = if r.title == r.name { r.name.clone() } else { format!("{}: {}", r.name, r.title) };
        Some((title, status_of(&r, &s)))
    }

    fn record_offers(&self, item: usize) -> Vec<Offer> {
        if !RECORDS {
            return vec![];
        }
        let ends = self.lib.record_ends(&self.guide, item);
        if self.lib.recorder.records(&self.lib.key_of(Row::Item(item))) {
            let more = ends.into_iter().map(|(name, until, _)| Offer { name, what: Deed::RecordUntil(until) }).collect();
            return vec![Offer { name: "Stop recording".into(), what: Deed::StopRecording }, Offer { name: UNTIL.into(), what: Deed::More(more) }];
        }
        let mut all: Vec<Offer> = ends.into_iter().map(|(name, until, title)| Offer { name, what: Deed::Record { item, title, until, sure: false } }).collect();
        all.push(Offer { name: "Choose a time…".into(), what: Deed::When(item, 0, 0) });
        vec![Offer { name: RECORD.into(), what: Deed::More(all) }]
    }

    pub fn play(&mut self, row: usize, begin: bool) -> Option<Play> {
        if let Some(r) = self.recording_at(row) {
            return self.play_recording(&r.key, row, begin);
        }
        let again = Deed::Play { row, begin };
        if let Some(asks) = self.asks(&self.key_at(row), again) {
            return Some(asks);
        }
        let Some(n) = self.lib.item_at(row) else {
            // A programme of the past is in the history without being a title of the playlist.
            if let Some(e) = self.lib.entry_at(row).cloned()
                && let Some(r) = self.lib.replay_key(&e.key, &e.title, if begin { 0 } else { e.resume().unwrap_or(0) })
            {
                return Some(self.play_replay(r, row, if begin { 0 } else { e.resume().unwrap_or(0) }));
            }
            self.note = "That title is no longer in your playlist.".into();
            return None;
        };
        if !self.may_play(n) {
            return None;
        }
        Some(self.play_item(n, row, begin))
    }

    /// Nothing leads to a locked title without the PIN, wherever the wish came from.
    fn may_play(&mut self, n: usize) -> bool {
        let open = self.lib.is_open(Row::Item(n));
        if !open {
            self.note = "That category is locked. Open it and enter the PIN".into();
        }
        open
    }

    /// `row` is where it is in the list, or beyond that if it is not there.
    fn play_item(&mut self, n: usize, row: usize, begin: bool) -> Play {
        self.stopped();
        self.at = row;
        let key = self.lib.key_of(Row::Item(n));
        self.rest(row, &key);
        let i = self.lib.playlist.item(n);
        let live = i.is_live();
        let past = self.lib.history.get(&key).filter(|_| !live);
        let start = past.and_then(Watched::resume).filter(|_| !begin).unwrap_or(0);
        let next = self.lib.beside(n, true).map_or(String::new(), |n| self.lib.playlist.item(n).title.into());
        let show = self.lib.playlist.show_of(n).filter(|_| self.lib.settings.skip_intro);
        let p = Play { row, title: self.lib.name_of(n), live, start, length: past.map_or(0, |e| e.length), url: if live { self.lib.source_of(&key, i.url) } else { i.url.into() }, volume: if live { self.lib.volume_of(&key) } else { 100 }, from: None, next, earlier: self.lib.beside(n, false).is_some(), listen: show.is_some(), key };
        if live && self.channels[0] != p.key {
            self.channels = [p.key.clone(), std::mem::take(&mut self.channels[0])];
        }
        if let Some(show) = show {
            let series = self.lib.key_of(Row::Show(show));
            self.skip.listen(&self.lib.account, &p.key, series, || ());
        }
        (self.playing, self.goes_on) = (Some(p.key.clone()), !p.next.is_empty());
        p
    }

    fn play_replay(&mut self, r: Replay, row: usize, start: i64) -> Play {
        self.stopped();
        (self.playing, self.goes_on) = (Some(r.key.clone()), false);
        let volume = self.lib.volume_of(&self.lib.key_of(Row::Item(r.item)));
        Play { row, key: r.key, title: r.title, live: false, start, length: r.length, url: r.url, next: String::new(), earlier: false, listen: false, volume, from: Some(r.from) }
    }

    /// The address for a programme of the past from another place in it, and where that begins.
    pub fn replay_at(&self, key: &str, at: i64, to: i64) -> Option<(String, i64)> {
        self.lib.replay_jump(key, at, to).map(|r| (r.url, r.from))
    }

    /// What a deed has made ready to be played.
    pub fn ready(&mut self) -> Option<Play> {
        self.ready.take()
    }

    /// The channel with this key, such as the one of a reminder.
    pub fn play_channel(&mut self, key: &str) -> Option<Play> {
        self.play_key(self.lib.find(key))
    }

    /// Copies of a channel that need less: key and quality.
    pub fn lighter(&self, key: &str) -> Vec<(String, String)> {
        data::lighter(&self.lib.playlist, &self.lib.account.id, key).into_iter().filter(|(key, ..)| self.lib.is_key_open(key)).map(|(key, name, _)| (key, name)).collect()
    }

    /// The place in the list of the channel with this number, and its name.
    pub fn number(&self, number: usize) -> Option<(usize, String)> {
        let row = number.checked_sub(1)?;
        let n = self.lib.item_at(row).filter(|n| self.lib.playlist.item(*n).is_live())?;
        Some((row, self.lib.name_of(n)))
    }

    /// A programme to be reminded of now, if there is one.
    pub fn reminder(&mut self) -> Option<Reminder> {
        let due = self.lib.take_reminder(now());
        if due.is_none() && let Some(start) = self.lib.locked_reminder(now()).filter(|s| *s != self.waits) {
            self.waits = start;
            self.tell(LOCKED_REMINDER.into());
        }
        due
    }

    fn play_key(&mut self, n: Option<usize>) -> Option<Play> {
        let n = n.filter(|n| self.may_play(*n))?;
        if let Some(asks) = self.asks(&self.lib.key_of(Row::Item(n)), Deed::Channel(n)) {
            return Some(asks);
        }
        let row = self.row_of(&self.lib.key_of(Row::Item(n))).unwrap_or(self.lib.rows.len());
        Some(self.play_item(n, row, false))
    }

    /// The episode after or before this one, also if the list shows something else.
    pub fn beside(&mut self, key: &str, forward: bool) -> Option<Play> {
        let n = self.lib.find(key).and_then(|n| self.lib.beside(n, forward));
        self.play_key(n)
    }

    /// The channel that played before this one.
    pub fn last_channel(&mut self) -> Option<Play> {
        let n = if self.channels[1].is_empty() { None } else { self.lib.find(&self.channels[1]) };
        self.play_key(n)
    }

    /// Nothing plays any more, or something else.
    fn stopped(&mut self) {
        self.playing = None;
        self.skip.listened(&self.lib.account, self.lib.settings.skip_intro);
    }

    /// Follows an episode or film while it plays, as `Skip::look`. Returns where a skip leads now,
    /// whether the button is new enough to be over the picture by itself, and what it says. After
    /// the credits comes the next episode, if there is one: that is no place, but -1.
    pub fn heard(&mut self, position: i64, busy: bool, levels: Vec<(i64, f32)>, chapters: &[Chapter]) -> Option<(i64, bool, &'static str)> {
        if !self.lib.settings.skip_intro {
            return None;
        }
        self.skip.look(position, busy, levels, chapters);
        let (to, part) = (self.skip.to()?, self.skip.part()?);
        if part == Part::Credits && self.goes_on {
            return Some((-1, self.skip.is_new(), "Next episode"));
        }
        Some((to, self.skip.is_new(), part.name()))
    }

    /// Remembers the language of the sound or the subtitles that was chosen. Empty means none.
    pub fn prefer(&mut self, subtitles: bool, name: &str) {
        let s = &mut self.lib.settings;
        *(if subtitles { &mut s.subtitle } else { &mut s.audio }) = Some(name.into());
        s.save();
    }

    /// The channel before or after this one: in the list, or else in its category.
    pub fn step(&mut self, key: &str, forward: bool) -> Option<Play> {
        let live = |t: &Self, r: usize| t.lib.item_at(r).is_some_and(|n| t.lib.playlist.item(n).is_live());
        let at = self.place_of(self.at, key)?;
        let next = if forward { (at + 1..self.lib.rows.len()).find(|r| live(self, *r)) } else { (0..at).rev().find(|r| live(self, *r)) };
        self.play(next?, false)
    }

    /// Writes down where something is being watched.
    pub fn record(&mut self, key: &str, title: &str, live: bool, position: i64, length: i64) {
        let (position, length) = if live { (0, 0) } else { (position, length) };
        self.lib.record(Watched { key: key.into(), title: title.into(), live, position, length, last: now(), done: false });
    }

    /// After playing: the lists show what was watched. Returns the row of that title, or this one.
    pub fn played(&mut self, key: &str, row: usize) -> usize {
        self.stopped();
        self.update();
        self.sync.soon();
        self.place_of(row, key).unwrap_or(row.min(self.lib.rows.len().saturating_sub(1)))
    }

    // --- other devices ---

    /// Shares what is new, if it is time for that. Never waits. `wake` is called when `synced` has
    /// something to do.
    pub fn share(&mut self, wake: impl Fn() + Send + 'static) {
        // Nobody looks at a sign-in that goes on from before.
        if self.resumed {
            self.resumed = !matches!(self.signing(), None | Some(Step::Done(_) | Step::Failed(_)));
        }
        if self.sync.due() {
            self.sync.start(&mut self.lib, wake);
        }
    }

    /// Takes in what other devices have done. `key` is the title that is chosen now.
    pub fn synced(&mut self, key: &str) -> Option<(Change, usize)> {
        let change = self.sync.take(&mut self.lib);
        if let Some(told) = self.sync.told() {
            self.note = told;
        }
        change.any().then(|| (change, self.changed(key)))
    }

    /// The saved things were changed from outside. Returns the row of the chosen title.
    fn changed(&mut self, key: &str) -> usize {
        // They name what may be gone.
        self.offers.clear();
        if let Some(a) = self.lib.settings.accounts.iter().find(|a| a.id == self.lib.account.id) {
            self.lib.account = a.clone();
        }
        if self.lib.playlist.len() > 0 {
            self.lib.take(None);
        }
        if matches!(&self.lib.view, View::Own(name) if !self.lib.has_folder(name, self.lib.section())) {
            self.lib.view = View::All;
        }
        self.update();
        self.row_of(key).unwrap_or(0)
    }

    /// How the sign-in goes on. When it is done, the sync is turned on.
    pub fn signing(&mut self) -> Option<Step> {
        let step = self.sync.signing()?;
        match step {
            Step::Code { .. } if self.getting || !self.password.is_empty() => self.sync.keep_signing(Some(&self.password)),
            Step::Done(_) | Step::Failed(_) => self.sync.keep_signing(None),
            _ => {}
        }
        if let Step::Done(_) = step && self.getting {
            self.sync.look(|| ());
            return Some(step);
        }
        if let Step::Done(_) = step {
            let password = if self.password.is_empty() { None } else { Some(std::mem::take(&mut self.password)) };
            if let Some(password) = password
                && let Err(e) = self.sync.turn_on(&mut self.lib, sync::Place::Drive, &password, false)
            {
                return Some(Step::Failed(e));
            }
        }
        Some(step)
    }

    /// For a device without a playlist: gets it from what the user's other devices share. True if that needs a
    /// sign-in first, which `signing` tells of. Then `looked` tells how it goes on.
    pub fn get_shared(&mut self) -> bool {
        self.getting = true;
        self.password.clear();
        if self.sync.signed_in() {
            self.sync.look(|| ());
            return false;
        }
        if !self.sync.is_signing() {
            self.sync.sign_in(|| ());
        }
        true
    }
    pub fn is_getting(&self) -> bool {
        self.getting
    }
    /// Something was found, and the question for the password is ready. Or what is wrong.
    pub fn looked(&mut self) -> Option<Result<(), String>> {
        let found = self.sync.looked()?;
        if found.is_ok() { self.asked = Some(Asked::Get) } else { self.getting = false }
        Some(found)
    }
    /// What the keys have to be made from that the next answer needs.
    pub fn locks(&self, password: &str) -> Vec<([u8; 16], u32)> {
        if self.asked == Some(Asked::Get) { self.sync.locks(password) } else { vec![] }
    }

    /// Whether a sign-in from before the app was closed is still open.
    pub fn is_resumed(&self) -> bool {
        self.resumed
    }

    pub fn stop_signing(&mut self) {
        (self.resumed, self.getting) = (false, false);
        self.sync.stop_signing();
        self.sync.stop_looking();
        self.password.clear();
    }

    /// Everything as a file, after the password was asked for.
    pub fn backup(&mut self) -> Result<Vec<u8>, String> {
        sync::backup(&self.lib, &std::mem::take(&mut self.password), self.logins)
    }

    /// Brings a backup in. Returns whether a playlist came with it.
    pub fn restore(&mut self, bytes: &[u8], key: &str) -> Result<bool, String> {
        let (change, missing) = sync::restore(&mut self.lib, &std::mem::take(&mut self.password), bytes)?;
        self.changed(key);
        self.note = match missing.first() {
            Some(name) => format!("The backup has more for the playlist {name}. Add that playlist, then restore again"),
            None if change.any() => "Backup restored".into(),
            None => "Nothing to restore: you already have everything in this backup".into(),
        };
        self.sync.soon();
        Ok(change.accounts)
    }

    // --- questions ---

    /// `logins` includes the playlists with theirs.
    pub fn ask_backup(&mut self, logins: bool) {
        self.asked = Some(Asked::Backup(logins));
    }
    pub fn ask_restore(&mut self) {
        self.asked = Some(Asked::Restore);
    }
    pub fn ask_sync(&mut self) {
        self.asked = Some(Asked::Sync);
    }
    /// Asks for the PIN, before this place can be used.
    pub fn ask_pin(&mut self) {
        self.asked = Some(Asked::Unlock(Box::new(Deed::Nothing)));
    }

    /// Shuts what is locked, because the user wants it or has left the app. True if what plays is among it.
    pub fn lock(&mut self) -> bool {
        if self.lib.has_pin() && self.lib.unlocked {
            self.lib.lock();
            self.update();
        }
        self.playing.as_ref().is_some_and(|k| !self.lib.is_key_open(k))
    }

    /// Whether the open category waits for the PIN.
    pub fn is_shut(&self) -> bool {
        matches!(&self.lib.view, View::Group(name) if self.lib.is_shut(name))
    }

    pub fn question(&self) -> Question {
        let mut q = self.asked.as_ref().map_or(Question::default(), question);
        if let Some(v) = self.visit.as_ref().filter(|_| self.asked == Some(Asked::Share)) {
            q.typed = [v.at.to_string_lossy().trim_start_matches("smb://"), &v.login.user, &v.login.password].join("\n");
        }
        match &self.asked {
            Some(Asked::Call) => q.typed = self.lib.account.agent.clone(),
            Some(Asked::Rename(name)) => q.typed = name.clone(),
            Some(Asked::Series(key)) => q.typed = self.lib.find_show(key).map(|n| self.lib.playlist.shows[n].name.clone()).filter(|n| !n.starts_with(shows::NAMELESS)).unwrap_or_default(),
            // The other devices have one already.
            Some(Asked::Sync) if self.sync.on() => q.suggested.clear(),
            _ => {}
        }
        q
    }

    /// The names and pairs of series have changed.
    fn sort_anew(&mut self, key: &str, row: usize) -> Then {
        // They name titles by their numbers in the list from before.
        self.offers.clear();
        self.lib.take(None);
        if !matches!(self.lib.view, View::Show(_)) {
            self.back = None;
        }
        self.update();
        self.sync.soon();
        let there = self.lib.find_show(key).and_then(|n| self.lib.rows.iter().position(|r| *r == Row::Show(n)));
        Then::Lists(there.unwrap_or(row.min(self.lib.rows.len().saturating_sub(1))))
    }

    /// The series that this one can be joined with, the likely ones first.
    fn partner_offers(&self, key: &str, search: &str) -> Vec<Offer> {
        let Some(n) = self.lib.find_show(key) else { return vec![] };
        self.lib.partners(n, search).into_iter().take(MANY).map(|o| {
            let show = &self.lib.playlist.shows[o];
            Offer { name: format!("{}  ·  {}", show.name, show.size()), what: Deed::JoinSeries(key.into(), self.lib.key_of(Row::Show(o))) }
        }).collect()
    }

    /// Takes what was typed. An error says what is wrong with it, and the question stays.
    pub fn answer(&mut self, text: &str, row: usize) -> Result<Then, String> {
        let Some(asked) = self.asked.clone() else { return Ok(Then::Lists(row)) };
        let then = match asked {
            Asked::Unlock(deed) => {
                if !self.lib.unlock(text) {
                    return Err("Wrong PIN".into());
                }
                self.after_pin(*deed, row)
            }
            Asked::NewPin(deed) => {
                if !self.lib.set_pin(text) {
                    return Err("The PIN needs 4 to 8 digits".into());
                }
                self.after_pin(*deed, row)
            }
            Asked::Folder(title) => {
                let home = title.as_ref().map_or(self.lib.section(), |t| self.lib.home_of(&t.0));
                if !self.lib.add_folder(text, home) {
                    return Err("Type a name that no other category has".into());
                }
                let name = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if let Some((key, title)) = title {
                    self.lib.toggle_in_folder(&name, &key, &title);
                }
                self.note = format!("{name} was added to the categories of {}", home.name());
                self.update();
                Then::Lists(row)
            }
            Asked::Rename(name) => {
                if !self.lib.rename_folder(&name, text) {
                    return Err("Type a name that no other category has".into());
                }
                self.update();
                Then::Lists(row)
            }
            Asked::Series(key) => {
                if text.trim().is_empty() {
                    return Err("Type a name".into());
                }
                if self.lib.name_series(&key, text) { self.sort_anew(&key, row) } else { Then::Lists(row) }
            }
            Asked::Call => {
                self.lib.call_itself(text);
                Then::Settings
            }
            Asked::Partner(key) => {
                self.offers = self.partner_offers(&key, text);
                if self.offers.is_empty() {
                    return Err("No series found in this category".into());
                }
                Then::Menu
            }
            Asked::Follow(group) => {
                self.follow(Follow::new(text, &group))?;
                self.update();
                self.sync.soon();
                Then::Lists(row)
            }
            Asked::Key(what) => {
                let s = &mut self.lib.settings;
                let key: String = text.split_whitespace().collect();
                if what == What::Tmdb && ratings::is_token(&key) {
                    return Err(ratings::TOKEN.into());
                }
                if !key.chars().all(|c| c.is_ascii_alphanumeric()) {
                    return Err("A key has only letters and digits. Copy it again".into());
                }
                let on = !key.is_empty();
                match what {
                    // The first one is entered for what it finds. Another one leaves that as it is.
                    What::Tmdb if on && s.tmdb_key.is_empty() && !s.find_covers && !s.ages => (s.tmdb_key, s.find_covers, s.ages) = (key, true, true),
                    What::Tmdb => s.tmdb_key = key,
                    _ => (s.omdb_key, s.scores) = (key, on),
                }
                s.save();
                Then::Settings
            }
            Asked::Share => {
                let mut lines = text.split('\n');
                let mut next = || lines.next().unwrap_or("");
                let (address, user, password) = (next(), next(), next());
                self.visit = Some(share::Visit::begin(address, user, password, false).ok_or("Type the device's name or address, such as nas or 192.168.1.20")?);
                Then::Visit
            }
            Asked::Channel(item) => {
                self.offers = self.guide_offers(item, text);
                if self.offers.is_empty() {
                    return Err("No channel with that name in the TV guide".into());
                }
                Then::Menu
            }
            Asked::Programme => {
                self.offers = self.found(text);
                if self.offers.is_empty() {
                    return Err("No programme with that name in the TV guide".into());
                }
                Then::Menu
            }
            Asked::Anew => {
                self.sync.begin_anew(text)?;
                Then::Settings
            }
            Asked::Get => {
                self.sync.get(&mut self.lib, text, true)?;
                self.getting = false;
                Then::Begin
            }
            Asked::Longer(part) => {
                self.sync.include_with(part, text)?;
                Then::Settings
            }
            Asked::Sync if self.sync.signed_in() => {
                let logins = self.sync.on() && self.sync.logins();
                self.sync.turn_on(&mut self.lib, sync::Place::Drive, text, logins)?;
                Then::Settings
            }
            Asked::Sync | Asked::Backup(_) | Asked::Restore => {
                if asked != Asked::Restore {
                    sync::will_do(text, asked == Asked::Backup(true))?;
                }
                self.password = text.into();
                match asked {
                    Asked::Sync => {
                        self.sync.sign_in(|| ());
                        Then::SignIn
                    }
                    Asked::Backup(logins) => {
                        self.logins = logins;
                        Then::Backup
                    }
                    _ => Then::Restore,
                }
            }
        };
        self.asked = None;
        self.sync.soon();
        Ok(then)
    }

    fn after_pin(&mut self, deed: Deed, row: usize) -> Then {
        let settings = matches!(deed, Deed::Set(..) | Deed::RemovePin);
        self.update();
        if deed == Deed::Nothing {
            return Then::Lists(row);
        }
        let then = self.does(deed, row);
        if settings && matches!(then, Then::Lists(_)) { Then::Settings } else { then }
    }

    /// Programmes with these words, each with what can be done about it.
    fn found(&self, text: &str) -> Vec<Offer> {
        let time = now();
        self.lib.search_guide(&self.guide, text, time, MANY).into_iter().map(|f| {
            let day = if when(f.start, "%F") == when(time, "%F") { when(f.start, "%H:%M") } else { when(f.start, "%a %d %b %H:%M") };
            let name = format!("{day}  {}  ·  {}", f.title, self.lib.name_of(f.item));
            Offer { name, what: Deed::More(self.programme_offers(f.item, &f.title, f.start, f.stop)) }
        }).collect()
    }

    fn programme_offers(&self, item: usize, title: &str, start: i64, stop: i64) -> Vec<Offer> {
        let (time, mut all) = (now(), vec![]);
        let mut offer = |name: &str, what: Deed| all.push(Offer { name: name.into(), what });
        if start > time {
            let on = self.lib.reminds(&self.lib.key_of(Row::Item(item)), start);
            let early = self.lib.settings.remind_early;
            offer(&if on { "Cancel reminder".into() } else if early == 0 { "Remind me when it starts".into() } else { format!("Remind me {}", early_name(early)) }, Deed::Remind(item, title.into(), start));
            match self.lib.schedule.of(&self.lib.key_of(Row::Item(item)), start) {
                Some(id) => offer("Don't record", Deed::Unplan(id)),
                None if !RECORDS => {}
                None => offer("Record", Deed::Plan { item, title: title.into(), start, stop, sure: false }),
            }
        } else if self.lib.can_replay(item, start, time) {
            offer(if stop > time { BEGIN } else { "Watch this programme" }, Deed::Replay(item, title.into(), start, stop));
        }
        offer("Watch the channel", Deed::Channel(item));
        all
    }

    /// What can be done with a programme in the TV guide, and with its channel.
    pub fn menu_of_programme(&mut self, row: usize, start: i64) -> &[Offer] {
        let mut all = vec![];
        if let Some(n) = self.lib.item_at(row)
            && let Some((title, start, stop)) = self.lib.tune(&self.guide, n).starting(start).map(|p| (p.title.to_string(), p.start, p.stop))
        {
            all = self.programme_offers(n, &title, start, stop);
            all.truncate(all.len() - 1);
        }
        let more = self.offers_of_row(row).into_iter().filter(|o| !all.contains(o)).collect::<Vec<_>>();
        all.extend(more);
        self.offers = all;
        &self.offers
    }

    /// What pressing OK on a programme does: one of the past is played, if it can be.
    pub fn press_programme(&mut self, row: usize, start: i64) -> Then {
        let programme = self.lib.item_at(row).and_then(|n| Some((n, self.lib.tune(&self.guide, n).starting(start)?)));
        match programme.map(|(n, p)| (n, p.title.to_string(), p.start, p.stop)) {
            Some((n, title, start, stop)) if stop <= now() && self.lib.can_replay(n, start, now()) => self.does(Deed::Replay(n, title, start, stop), row),
            Some((n, title, start, stop)) if start > now() => {
                // Its channel shows something else now, so ask what is meant.
                self.offers = self.programme_offers(n, &title, start, stop);
                Then::Menu
            }
            _ => Then::Play(row, false),
        }
    }

    // --- the menu ---

    /// What can be done with a title.
    pub fn menu_of_row(&mut self, r: usize) -> &[Offer] {
        if let Some(Row::Aired(n)) = self.lib.rows.get(r) {
            return self.menu_of_programme(r, self.lib.aired[*n].start);
        }
        self.offers = self.offers_of_row(r);
        &self.offers
    }

    /// The same while that title plays. Marking it or removing it from the history would not last,
    /// because the player goes on writing down where it is.
    pub fn menu_while_playing(&mut self, r: usize) -> &[Offer] {
        let mut offers = self.offers_of_row(r);
        offers.retain(|o| matches!(o.what, Deed::Open(_) | Deed::Favourite(_) | Deed::StopRecording) || o.name == UNTIL || KEPT.contains(&o.name.as_str()));
        // One button for what is being recorded, and one line for what is set seldom.
        let (rec, rest): (Vec<Offer>, Vec<Offer>) = offers.into_iter().partition(|o| o.what == Deed::StopRecording || o.name == UNTIL);
        let (set, mut offers): (Vec<Offer>, Vec<Offer>) = rest.into_iter().partition(|o| [VOLUME, GUIDE, TIMES].contains(&o.name.as_str()));
        if !rec.is_empty() {
            offers.push(Offer { name: RECORDING.into(), what: Deed::More(rec) });
        }
        if !set.is_empty() {
            offers.push(Offer { name: "Channel settings".into(), what: Deed::More(set) });
        }
        if self.lib.item_at(r).is_some_and(|n| !self.lib.playlist.item(n).is_live()) {
            offers.insert(0, Offer { name: "Play from the beginning".into(), what: Deed::Play { row: r, begin: true } });
        }
        self.offers = offers;
        &self.offers
    }

    /// The core's buttons below the picture: which one, and its name with how it is now. It leaves the menu that
    /// is open alone, because this is asked at any time.
    pub fn buttons(&mut self, r: usize) -> Vec<(&'static str, String)> {
        let was = std::mem::take(&mut self.offers);
        let all = self.menu_while_playing(r).iter().filter(|o| !o.button().is_empty()).map(|o| (o.button(), o.name.clone())).collect();
        self.offers = was;
        all
    }
    /// Does what one of them is for, if it is still there.
    pub fn press_button(&mut self, r: usize, button: &str) -> Then {
        match self.menu_while_playing(r).iter().position(|o| o.button() == button) {
            Some(n) => self.choose(n, r),
            None => Then::Lists(r),
        }
    }

    /// The same for a category.
    pub fn menu_of_side(&mut self, n: usize) -> &[Offer] {
        self.offers = self.offers_of_side(n);
        &self.offers
    }

    /// The guide's names for a channel.
    fn guide_offers(&self, item: usize, search: &str) -> Vec<Offer> {
        let key = self.lib.key_of(Row::Item(item));
        let now = self.lib.guide_choice(&key).map(str::to_string);
        let tick = |on: bool, name: &str| if on { format!("✓  {name}") } else { name.to_string() };
        self.lib.guide_names(&self.guide, item, search).into_iter().take(MANY).map(|id| Offer { name: tick(now.as_ref() == Some(&id), &id), what: Deed::GuideName(key.clone(), Some(id)) }).collect()
    }

    /// The times that the guide can be moved by. `rest` says what counts without an own rule.
    fn shift_offers(&self, channel: Option<String>, group: &str, rest: &str) -> Vec<Offer> {
        let now = self.lib.shift_of(channel.as_deref(), group);
        let tick = |on: bool, name: String| if on { format!("✓  {name}") } else { name };
        let offer = |m: Option<i32>| Offer { name: tick(m == now, m.map_or(rest.into(), shift_name)), what: Deed::Shift(channel.clone(), group.into(), m) };
        std::iter::once(None).chain(shifts().into_iter().map(Some)).map(offer).collect()
    }

    fn folder_offers(&self, key: &str, title: &str) -> Vec<Offer> {
        let tick = |f: &str| if self.lib.in_folder(f, key) { format!("✓  {f}") } else { f.to_string() };
        let mut all: Vec<Offer> = self.lib.folders_in(self.lib.home_of(key)).iter().map(|f| Offer { name: tick(&f.name), what: Deed::Folder(f.name.clone(), key.into(), title.into()) }).collect();
        all.push(ask("New category…", Asked::Folder(Some((key.into(), title.into())))));
        all
    }

    /// How many channels these words find now, for a menu.
    fn follow_offer(&self, name: &str, follow: Follow) -> Offer {
        Offer { name: format!("{name} {}  ·  {} now", follow.text(), count(self.lib.found_by(&follow).len())), what: Deed::Follow(follow) }
    }

    fn unfollow_offers<'a>(&self, all: impl IntoIterator<Item = &'a Follow>) -> Vec<Offer> {
        all.into_iter().map(|f| Offer { name: format!("Stop following {}  ·  {} now", f.text(), count(self.lib.found_by(f).len())), what: Deed::Unfollow(f.clone()) }).collect()
    }

    /// The words of a channel's name to tick, so that nothing has to be typed with a remote control.
    /// What does it is always the first, so that no other entry changes its place.
    fn word_offers(&self, item: usize, on: &[String], here: bool) -> Vec<Offer> {
        let group = &self.lib.playlist.groups[self.lib.playlist.item(item).group].name;
        let only = if here { group.as_str() } else { "" };
        let again = |on: Vec<String>, here| Deed::Words { item, on, here };
        let tick = |is: bool, name: &str| format!("{}{name}", if is { ON } else { OFF });
        let mut all = vec![match on {
            [] => Offer { name: "Choose words from the name".into(), what: again(vec![], here) },
            _ => self.follow_offer("Follow", Follow::new(&on.join(" "), only)),
        }];
        for word in self.lib.words_of(item) {
            let is = on.contains(&word);
            let then = if is { on.iter().filter(|w| **w != word).cloned().collect() } else { on.iter().cloned().chain([word.clone()]).collect() };
            all.push(Offer { name: tick(is, &word), what: again(then, here) });
        }
        all.push(Offer { name: tick(here, &format!("Only in {group}")), what: again(on.into(), !here) });
        all.push(ask("Type the words…", Asked::Follow(only.into())));
        all
    }

    /// What belongs to a channel for good, each in a menu of its own.
    fn channel_offers(&self, n: usize) -> Vec<Offer> {
        let (key, mut all) = (self.lib.key_of(Row::Item(n)), vec![]);
        let time = now();
        let more = |name: &str, list: Vec<Offer>| Offer { name: name.into(), what: Deed::More(list) };
        if self.lib.can_replay(n, time, time) {
            if let Some(p) = self.lib.tune(&self.guide, n).on_now(time).filter(|p| self.lib.can_replay(n, p.start, time)) {
                all.push(Offer { name: BEGIN.into(), what: Deed::Replay(n, p.title.into(), p.start, p.stop) });
            }
            let mut past: Vec<_> = self.lib.tune(&self.guide, n).upcoming(0).take_while(|p| p.start <= time).filter(|p| self.lib.can_replay(n, p.start, time)).map(|p| (p.title.to_string(), p.start, p.stop)).collect();
            past.reverse();
            let list: Vec<Offer> = past.into_iter().take(MANY * 2).map(|(title, start, stop)| Offer { name: format!("{}  {title}", when(start, "%a %H:%M")), what: Deed::Replay(n, title, start, stop) }).collect();
            if !list.is_empty() {
                all.push(more(PAST, list));
            }
        }
        // The player of such a TV has no volume of its own.
        if !cfg!(target_family = "wasm") {
            let loud = self.lib.volume_of(&key);
            all.push(more(VOLUME, LOUD.iter().map(|v| Offer { name: format!("{}{v} %", if *v == loud { "✓  " } else { "" }), what: Deed::Volume(key.clone(), *v) }).collect()));
        }
        let mut names = vec![Offer { name: "Same as playlist".into(), what: Deed::GuideName(key.clone(), None) }, ask("Search by name…", Asked::Channel(n))];
        names.extend(self.guide_offers(n, "").into_iter().take(20));
        all.push(more(GUIDE, names));
        let group = &self.lib.playlist.groups[self.lib.playlist.item(n).group].name;
        all.push(more(TIMES, self.shift_offers(Some(key), group, "Same as its category")));
        all
    }

    pub fn menu(&self) -> &[Offer] {
        &self.offers
    }

    fn offers_of_row(&self, r: usize) -> Vec<Offer> {
        let lib = &self.lib;
        let Some(row) = lib.rows.get(r).copied().filter(|r| !r.is_heading()) else { return vec![] };
        let row = if let Row::Aired(n) = row { Row::Item(lib.aired[n].item) } else { row };
        let mut all = vec![];
        let mut offer = |name: &str, what: Deed| all.push(Offer { name: name.into(), what });
        // First, so that holding OK and pressing it once more is all it takes.
        if let Some(pick) = lib.pick_at(r) {
            let whole = matches!(pick, Row::Show(_)) && !matches!(row, Row::Show(_));
            offer(&format!("{}  {}", if lib.is_favourite(pick) { STAR_FULL } else { STAR }, if whole { "Favourite series" } else { "Favourite" }), Deed::Favourite(pick));
        }
        if let Row::Plan(n) = row {
            let p = &lib.plans[n];
            offer(if !p.is_open() { "Remove from the list" } else if p.trial { "Cancel test" } else { "Don't record" }, Deed::Unplan(p.id));
            if let Some(item) = lib.find(&p.channel) {
                offer("Watch the channel", Deed::Channel(item));
            }
            return all;
        }
        if let Some(rec) = self.recording_at(r) {
            let running = lib.recorder.is_running(&rec.key);
            let at = lib.history.get(&rec.key).and_then(Watched::resume);
            if rec.there() || running {
                if let Some(at) = at {
                    offer(&format!("Continue from {}", data::clock(at)), Deed::Play { row: r, begin: false });
                }
                offer("Play from the beginning", Deed::Play { row: r, begin: true });
            }
            if running {
                offer("Stop recording", Deed::StopRecording);
            }
            let sure = vec![Offer { name: "Keep it".into(), what: Deed::Stay }, Offer { name: format!("Delete permanently, {}", recorder::size(rec.size)), what: Deed::Erase(rec.key.clone()) }];
            offer("Delete the recording", Deed::More(sure));
            return all;
        }
        let item = lib.item_at(r);
        let entry = match row {
            Row::Show(_) => None,
            _ => lib.history.get(&lib.key_of(row)),
        };
        if let Row::Show(n) = row {
            if let Some((next, at)) = lib.going.get(&n).filter(|_| lib.view == View::Continue) {
                let name = lib.playlist.place(*next).map_or(String::new(), |p| format!(" {}", shows::place_text(p.season, p.number)));
                offer(&format!("{}{name}", if at.is_some() { "Continue" } else { "Play" }), Deed::Go(*next));
            }
            offer("Show the episodes", Deed::Open(n));
        } else if item.is_some() {
            if let Some(at) = entry.and_then(Watched::resume) {
                offer(&format!("Continue from {}", data::clock(at)), Deed::Play { row: r, begin: false });
                offer("Play from the beginning", Deed::Play { row: r, begin: true });
            } else {
                offer("Play", Deed::Play { row: r, begin: true });
            }
        }
        if let Some(n) = item.filter(|n| !lib.playlist.item(*n).is_live()) {
            offer(if lib.is_next(n) { "Remove from Watch next" } else { "Add to Watch next" }, Deed::Next(n));
        }
        let show = match row {
            Row::Show(n) => Some(n),
            _ => item.and_then(|n| lib.playlist.show_of(n)),
        };
        if let (Some(n), false) = (show, matches!(row, Row::Show(_)) || matches!(lib.view, View::Show(_))) {
            offer("Show all episodes", Deed::Open(n));
        }
        if let Some(n) = item.filter(|n| lib.playlist.item(*n).is_live()) {
            all.extend(self.record_offers(n));
        }
        let mut offer = |name: &str, what: Deed| all.push(Offer { name: name.into(), what });
        if let Some(pick) = lib.title_at(r) {
            offer(FOLDERS, Deed::More(self.folder_offers(&lib.key_of(pick), lib.title_of(pick))));
        }
        if let Some(n) = item.filter(|n| lib.playlist.item(*n).is_live()) {
            all.extend(self.unfollow_offers(lib.follows_of(n)));
            // The words that were searched for are the likely ones.
            let typed = Follow::new(&lib.search, "");
            if self.searching && typed.is_enough() && !lib.follows().contains(&typed) {
                all.push(self.follow_offer("Follow", typed));
            }
            all.push(Offer { name: "Follow events like this".into(), what: Deed::More(self.word_offers(n, &[], true)) });
        }
        let mut offer = |name: &str, what: Deed| all.push(Offer { name: name.into(), what });
        if lib.can_move(r) {
            let places = [(r > 1, "Move to the top", 0), (r > 0, "Move up", r.saturating_sub(1)), (lib.can_move(r + 1), "Move down", r + 1)];
            let more: Vec<Offer> = places.iter().filter(|p| p.0).map(|p| Offer { name: p.1.into(), what: Deed::MoveFavourite { row: r, to: p.2 } }).collect();
            if !more.is_empty() {
                offer("Move in the list", Deed::More(more));
            }
        }
        if let Some(n) = item.filter(|n| !lib.playlist.item(*n).is_live()) {
            let seen = entry.is_some_and(Watched::seen);
            offer(if seen { "Mark as not watched" } else { "Mark as watched" }, Deed::Mark(vec![n], !seen));
        }
        if let Some(show) = show.map(|n| &lib.playlist.shows[n]) {
            let some = |fits: &dyn Fn(&shows::Episode) -> bool| show.episodes.iter().filter(|e| fits(e)).map(|e| e.item as usize).collect::<Vec<_>>();
            let mut more = vec![];
            let mut mark = |name: String, items, watched| more.push(Offer { name, what: Deed::Mark(items, watched) });
            if let Some(now) = item.and_then(|n| show.episodes.iter().find(|e| e.item as usize == n)) {
                let season = shows::season_name(now.season);
                mark("This and all before it: watched".into(), some(&|e| (e.season, e.number) <= (now.season, now.number)), true);
                mark(format!("{season}: watched"), some(&|e| e.season == now.season), true);
                mark(format!("{season}: not watched"), some(&|e| e.season == now.season), false);
            }
            mark("Whole series: watched".into(), some(&|_| true), true);
            mark("Whole series: not watched".into(), some(&|_| true), false);
            // In a menu of its own, because a slip here would change many titles at once.
            offer("Whole series and seasons", Deed::More(more));
        }
        if let Some(n) = show.filter(|_| matches!(row, Row::Show(_)) || matches!(lib.view, View::Show(_))) {
            let key = lib.key_of(Row::Show(n));
            let mut more = vec![ask("Name this series…", Asked::Series(key.clone())), Offer { name: "Join with another series…".into(), what: Deed::Partners(key) }];
            more.extend(lib.undos(n).into_iter().map(|(key, what, name)| Offer { name, what: Deed::UndoSeries(key, what) }));
            offer("Name and join", Deed::More(more));
        }
        if lib.view == View::Continue && !matches!(row, Row::Item(_)) {
            offer("Remove from Continue", Deed::Leave(lib.key_of(row)));
        }
        if let Some(e) = entry.filter(|e| !e.marked()) {
            offer("Remove from history", Deed::Forget(e.key.clone()));
        }
        if let Some(n) = item.filter(|n| lib.playlist.item(*n).is_live()) {
            all.extend(self.channel_offers(n));
        }
        let mut offer = |name: &str, what: Deed| all.push(Offer { name: name.into(), what });
        if self.guides() {
            offer("Search the TV guide…", Deed::Ask(Box::new(Typed(Asked::Programme))));
        }
        if lib.sortable() {
            offer("Sort the list", Deed::More(self.sorts()));
        }
        all
    }

    fn sorts(&self) -> Vec<Offer> {
        let s = &self.lib.settings;
        if self.lib.view == View::Favourites {
            return Loved::EVERY.into_iter().map(|l| Offer { name: format!("{}{}", if l == s.loved { "✓  " } else { "" }, l.name()), what: Deed::SortLoved(l) }).collect();
        }
        let fits = |sort: &Sort| *sort != Sort::Added || self.lib.numbered;
        let sort = |sort: Sort| {
            let on = sort == s.sort;
            let name = if on { format!("✓  {}: {}", sort.name(), sort.directions()[s.descending as usize]) } else { sort.name().into() };
            Offer { name, what: Deed::Sort(sort) }
        };
        let only = |o: Only| Offer { name: format!("{}{}", if o == self.lib.only { "✓  " } else { "" }, if o == Only::Everything { "Show everything" } else { o.name() }), what: Deed::Only(o) };
        Sort::EVERY.into_iter().filter(fits).map(sort).chain(Only::EVERY.map(only)).collect()
    }

    fn offers_of_side(&self, n: usize) -> Vec<Offer> {
        let lib = &self.lib;
        if matches!(lib.view, View::Show(_)) {
            return vec![];
        }
        if self.searching {
            return vec![Offer { name: "Sort the list".into(), what: Deed::More(self.sorts()) }];
        }
        let mut all = vec![];
        let shown = self.groups();
        let place = |g: usize| lib.groups.iter().position(|o| *o == g).unwrap_or(0);
        if let Some(Spot::Own(name)) = self.spots().get(n).cloned() {
            all.push(ask("Rename category…", Asked::Rename(name.clone())));
            all.push(Offer { name: "Delete category".into(), what: Deed::More(vec![Offer { name: "Keep it".into(), what: Deed::Guide(lib.view.clone()) }, Offer { name: "Delete (titles are kept)".into(), what: Deed::RemoveFolder(name) }]) });
        }
        if let Some(at) = self.group_at(n).filter(|n| *n < shown.len()) {
            let from = place(shown[at]);
            if at > 0 {
                all.push(Offer { name: "Move to the top".into(), what: Deed::MoveCategory { from, to: place(shown[0]) } });
                all.push(Offer { name: "Move up".into(), what: Deed::MoveCategory { from, to: place(shown[at - 1]) } });
            }
            if at + 1 < shown.len() {
                all.push(Offer { name: "Move down".into(), what: Deed::MoveCategory { from, to: place(shown[at + 1]) } });
            }
            if shown.len() > 2 {
                all.push(Offer { name: "Move with the arrows".into(), what: Deed::Carry(lib.playlist.groups[shown[at]].name.clone()) });
            }
            all.push(Offer { name: "Hide category".into(), what: Deed::Hide(lib.playlist.groups[shown[at]].name.clone(), true) });
            let name = &lib.playlist.groups[shown[at]].name;
            all.push(Offer { name: if lib.is_locked(name) { "Remove PIN lock" } else { "Lock with a PIN" }.into(), what: Deed::Lock(name.clone()) });
            if lib.playlist.groups[shown[at]].count(Section::Live) > 0 {
                all.push(Offer { name: TIMES.into(), what: Deed::More(self.shift_offers(None, name, "Same as in Settings")) });
            }
        }
        if lib.section() == Section::Live {
            let group = self.group_at(n).and_then(|n| shown.get(n)).map_or(String::new(), |g| lib.playlist.groups[*g].name.clone());
            all.push(ask("Follow events…", Asked::Follow(group)));
            if !lib.follows().is_empty() {
                all.push(Offer { name: format!("What you follow ({})", lib.follows().len()), what: Deed::More(self.unfollow_offers(lib.follows())) });
            }
        }
        if lib.has_pin() && lib.unlocked {
            all.push(Offer { name: "Lock now".into(), what: Deed::LockNow });
        }
        all.push(ask("New category…", Asked::Folder(None)));
        let hidden = lib.groups.iter().filter(|g| lib.hides(**g, lib.section()) && lib.playlist.groups[**g].count(lib.section()) > 0);
        let back: Vec<Offer> = hidden.map(|g| lib.playlist.groups[*g].name.clone()).map(|name| Offer { name: name.clone(), what: Deed::Hide(name, false) }).collect();
        if !back.is_empty() {
            all.push(Offer { name: format!("Show a hidden category ({})", back.len()), what: Deed::More(back) });
        }
        all.push(Offer { name: "Sort the categories".into(), what: Deed::More(self.orders()) });
        if lib.sortable() {
            all.push(Offer { name: "Sort the list".into(), what: Deed::More(self.sorts()) });
        }
        all
    }

    /// The orders for the categories. The user's own only once there is one.
    fn orders(&self) -> Vec<Offer> {
        let now = self.lib.order();
        let moved = self.lib.picks.0.get(&self.lib.account.id).is_some_and(|p| !p.order.is_empty());
        // Without anything moved the user's own order is the playlist's.
        let on = |o: Order| o == now || o == Order::Playlist && now == Order::Own && !moved;
        Order::EVERY.into_iter().filter(|o| *o != Order::Own || moved).map(|o| Offer { name: format!("{}{}", if on(o) { "✓  " } else { "" }, o.name()), what: Deed::Order(o) }).collect()
    }

    /// Moves an entry beside the list to the place of the one before or after it. Returns where it is then.
    pub fn carry(&mut self, n: usize, down: bool) -> usize {
        let shown = self.groups();
        let beside = if down { n + 1 } else { n.saturating_sub(1) };
        let (Some(a), Some(b)) = (self.group_at(n).and_then(|n| shown.get(n)), self.group_at(beside).and_then(|n| shown.get(n))) else { return n };
        let place = |g: &usize| self.lib.groups.iter().position(|o| o == g).unwrap_or(0);
        self.move_category(place(a), place(b));
        beside
    }

    fn follow(&mut self, follow: Follow) -> Result<(), String> {
        self.lib.follow(follow.clone())?;
        self.note = format!("Following {}. {} found now. See Favourites under Live", follow.text(), library::counted(self.lib.found_by(&follow).len(), "channel"));
        Ok(())
    }

    fn move_category(&mut self, from: usize, to: usize) {
        let names: Vec<String> = self.lib.groups.iter().map(|g| self.lib.playlist.groups[*g].name.clone()).collect();
        self.lib.own_picks().move_category(&names.iter().map(String::as_str).collect::<Vec<_>>(), from, to);
        self.lib.save_picks();
        self.lib.arrange();
    }

    /// Does what the menu offers at this place. `row` is the one that is chosen in the list.
    pub fn choose(&mut self, offer: usize, row: usize) -> Then {
        let Some(offer) = self.offers.get(offer).cloned() else { return Then::Lists(row) };
        self.does(offer.what, row)
    }

    fn does(&mut self, deed: Deed, row: usize) -> Then {
        let key = self.key_at(row);
        let mut to = None;
        match deed {
            Deed::More(more) => {
                self.offers = more;
                return Then::Menu;
            }
            Deed::Words { item, on, here } => {
                self.offers = self.word_offers(item, &on, here);
                return Then::Menu;
            }
            Deed::Follow(follow) => self.follow(follow).unwrap_or_else(|e| self.note = e),
            Deed::Unfollow(follow) => {
                self.lib.unfollow(&follow);
                self.note = format!("Stopped following {}", follow.text());
            }
            Deed::Open(show) => return Then::Opened(self.open_show(show, row)),
            Deed::Play { row, begin } => return Then::Play(row, begin),
            Deed::Favourite(pick) => {
                let (key, title) = (self.lib.key_of(pick), self.lib.title_of(pick).to_string());
                self.lib.toggle_favourite(&key, &title);
            }
            Deed::MoveFavourite { row, to: beside } => {
                let (key, beside_key) = (self.key_at(row), self.key_at(beside));
                self.lib.own_picks().move_favourite(&key, &beside_key);
                self.lib.save_picks();
                self.lib.arrange();
                to = Some(beside);
            }
            Deed::Next(item) => {
                let on = self.lib.toggle_next(item);
                self.note = if on { "Added to Watch next. It is removed when you have watched it" } else { "Removed from Watch next" }.into();
            }
            Deed::Mark(items, watched) => {
                self.lib.mark(&items, watched);
                if !watched {
                    self.skip.forget(&self.lib.account, &self.lib.history.entries);
                }
            }
            Deed::Leave(key) => self.lib.leave(&key),
            Deed::Forget(key) => {
                self.lib.forget(&key);
                self.skip.forget(&self.lib.account, &self.lib.history.entries);
            }
            Deed::Hide(name, hide) => {
                self.lib.hide(std::slice::from_ref(&name), hide);
                if hide && self.lib.view == View::Group(name) {
                    self.lib.view = View::All;
                }
            }
            Deed::MoveCategory { from, to } => {
                self.move_category(from, to);
            }
            Deed::Carry(name) => {
                let at = self.lib.playlist.groups.iter().position(|g| g.name == name).map(Spot::Group);
                return at.filter(|s| self.spots().contains(s)).map_or(Then::Lists(row), |s| Then::Carry(self.place_of_spot(&s)));
            }
            Deed::Order(order) => self.lib.order_categories(order),
            Deed::Sort(sort) => {
                let s = &mut self.lib.settings;
                // The same again turns it round.
                s.descending = if s.sort == sort { !s.descending } else { sort.usually_down() };
                s.sort = sort;
                s.save();
                to = Some(0);
            }
            Deed::SortLoved(how) => {
                self.lib.settings.loved = how;
                self.lib.settings.save();
                to = Some(0);
            }
            Deed::Only(only) => (self.lib.only, to) = (only, Some(0)),
            Deed::Guide(view) => {
                self.lib.show(view);
                to = Some(0);
            }
            Deed::Set(line, value) => {
                self.set(line, value);
                return Then::Settings;
            }
            Deed::Remove => {
                self.stopped();
                self.lib.recorder.stop();
                let id = self.lib.account.id.clone();
                self.lib.remove_account(&id);
                return Then::Begin;
            }
            Deed::Nothing => return Then::Settings,
            Deed::Stay => return Then::Lists(row),
            Deed::Volume(key, percent) => self.lib.set_volume_of(&key, percent),
            Deed::GuideName(key, id) => {
                self.lib.choose_guide(&key, id.as_deref());
                self.news += 1;
            }
            Deed::Shift(channel, group, minutes) => {
                self.lib.set_shift(channel.as_deref(), &group, minutes);
                self.news += 1;
            }
            Deed::Folder(name, key, title) => self.lib.toggle_in_folder(&name, &key, &title),
            Deed::RemoveFolder(name) => self.lib.remove_folder(&name),
            Deed::Lock(name) => {
                let again = Box::new(Deed::Lock(name.clone()));
                if !self.lib.has_pin() {
                    self.asked = Some(Asked::NewPin(again));
                    return Then::Ask;
                }
                if !self.lib.unlocked {
                    self.asked = Some(Asked::Unlock(again));
                    return Then::Ask;
                }
                self.lib.toggle_lock(&name);
                self.note = if self.lib.is_locked(&name) { format!("{name} is locked when you close the app or choose Lock now") } else { String::new() };
            }
            Deed::LockNow => {
                let shut = self.lock();
                self.note.clear();
                if shut {
                    return Then::Shut(self.row_of(&key).unwrap_or(0));
                }
            }
            Deed::RemovePin => {
                self.lib.set_pin("");
                self.update();
                return Then::Settings;
            }
            Deed::Replay(item, title, start, stop) => {
                let again = Deed::Replay(item, title.clone(), start, stop);
                if self.asks("", again).is_some() {
                    return Then::Menu;
                }
                let title = format!("{}: {title}", self.lib.name_of(item));
                let known = crate::past::key(&self.lib.key_of(Row::Item(item)), start, stop).and_then(|k| self.lib.history.get(&k)).and_then(Watched::resume).unwrap_or(0);
                match self.lib.replay(item, &title, start, stop, known) {
                    Some(r) => {
                        self.ready = Some(self.play_replay(r, row, known));
                        return Then::Ready;
                    }
                    None => self.note = "Your provider has no catch-up for this programme".into(),
                }
            }
            Deed::Remind(item, title, start) => self.lib.toggle_reminder(item, &title, start),
            Deed::Channel(item) | Deed::Go(item) if !self.lib.is_open(Row::Item(item)) => {
                self.asked = Some(Asked::Unlock(Box::new(Deed::Channel(item))));
                return Then::Ask;
            }
            Deed::Channel(item) | Deed::Go(item) => {
                let play = self.play_key(Some(item));
                if play.as_ref().is_some_and(|p| p.url.is_empty()) {
                    return Then::Menu;
                }
                self.ready = play;
                return Then::Ready;
            }
            Deed::SyncNow => {
                self.sync.start(&mut self.lib, || ());
                return Then::Settings;
            }
            Deed::SyncSame(who) => {
                self.sync.is_the_same(&mut self.lib, &who);
                self.changed("");
                self.note = "Playlists joined. Your other device follows at its next sync".into();
                return Then::Settings;
            }
            Deed::SyncBack(id, exact) => {
                self.sync.go_back(&mut self.lib, &id, exact, || ());
                self.note = "Loading the earlier copy…".into();
                return Then::Settings;
            }
            Deed::SyncPart(part, on) => {
                if on && !self.sync.is_strong_enough() {
                    self.asked = Some(Asked::Longer(part));
                    return Then::Ask;
                }
                self.sync.include(part, on);
                return Then::Settings;
            }
            Deed::SignIn => {
                self.sync.sign_in(|| ());
                return Then::SignIn;
            }
            Deed::SyncOff => {
                self.sync.turn_off(&mut self.lib);
                return Then::Settings;
            }
            Deed::Record { item, title, until, sure } => {
                let key = self.lib.key_of(Row::Item(item));
                if let Some((r, _)) = self.lib.recorder.running() {
                    self.note = format!("Only one recording can run at a time. {} is recording now", r.name);
                    return Then::Lists(row);
                }
                if !sure && self.playing.as_ref().is_some_and(|p| self.lib.is_disturbed(p, &key)) {
                    let offer = |name: &str, what: Deed| Offer { name: name.into(), what };
                    self.offers = vec![offer("Record and stop playing", Deed::Record { item, title, until, sure: true }), offer("Don't record (many providers allow only one stream)", Deed::Stay)];
                    return Then::Menu;
                }
                self.order = Some(self.lib.record_order(item, &title, until, &self.usual_folder()));
                return Then::Record;
            }
            Deed::When(item, step, time) => {
                let next = |all: Vec<(String, i64)>| all.into_iter().map(|(name, t)| Offer { name, what: Deed::When(item, step + 1, t) }).collect();
                self.offers = match step {
                    0 => next(library::coming_days(now())),
                    1 => next(library::hours_from(time)),
                    2 => next(library::minutes_from(time, now())),
                    _ => library::LENGTHS.iter().map(|m| Offer { name: format!("{}, until {}", library::length(*m as u32 * 60), when(time + m * 60, "%H:%M")), what: Deed::Plan { item, title: String::new(), start: time, stop: time + m * 60, sure: false } }).collect(),
                };
                return if self.offers.is_empty() { Then::Lists(row) } else { Then::Menu };
            }
            Deed::Plan { item, title, start, stop, sure } => {
                let others = self.lib.schedule.clashes(start, stop);
                if !sure && let Some(first) = others.first() {
                    let what = format!("{}, {} to {}", first.title(), when(first.start, "%H:%M"), when(first.stop, "%H:%M"));
                    let what = if others.len() > 1 { format!("{what}, and {} more", others.len() - 1) } else { what };
                    let again = Deed::Plan { item, title, start, stop, sure: true };
                    let offer = |name: String, what: Deed| Offer { name, what };
                    self.offers = vec![
                        offer(format!("Record only {what}"), Deed::Stay),
                        offer("Record only this one".into(), Deed::PlanInstead(others.iter().map(|p| p.id).collect(), Box::new(again.clone()))),
                        offer("Record both, one after the other".into(), again),
                    ];
                    return Then::Menu;
                }
                let plan = self.lib.plan(item, &title, start, stop, &self.usual_folder());
                self.note = format!("{} will be recorded {}", plan.title(), schedule::moment(start, now()));
                if let Some(warning) = self.lib.schedule.room_for(&plan) {
                    self.note += &format!(". {warning}");
                }
                self.lib.schedule.add(plan);
            }
            Deed::PlanInstead(others, then) => {
                if let Deed::Plan { start, .. } = *then {
                    self.lib.schedule.give_way(&others, start - self.lib.settings.record_before as i64 * 60);
                }
                return self.does(*then, row);
            }
            Deed::Unplan(id) => {
                self.lib.schedule.remove(id);
                self.note = "Planned recording removed".into();
            }
            Deed::PlanBoth(id) => self.lib.schedule.allow_both(id),
            Deed::RecordUntil(until) => {
                self.lib.schedule.set_end(until);
                self.note = if until > 0 { format!("Recording until {}", when(until, "%H:%M")) } else { "Recording until you stop it".into() };
            }
            Deed::StopRecording => {
                self.lib.stop_recording();
                self.lib.recorder.await_end(Duration::from_secs(3));
                self.news();
            }
            Deed::Erase(key) => match self.lib.recorder.delete(&key) {
                Ok(()) => {
                    self.lib.forget(&key);
                    self.note = "Recording deleted".into();
                }
                Err(e) => self.note = e,
            },
            Deed::Instead(then) => {
                self.lib.stop_recording();
                self.lib.recorder.await_end(Duration::from_secs(3));
                self.news();
                return self.does(*then, row);
            }
            Deed::Both(then) => {
                self.lib.recorder.allow_both();
                return self.does(*then, row);
            }
            Deed::Call(agent) => {
                self.lib.call_itself(&agent);
                return Then::Settings;
            }
            Deed::Partners(key) => {
                self.offers = [vec![ask("Search by name…", Asked::Partner(key.clone()))], self.partner_offers(&key, "")].concat();
                return Then::Menu;
            }
            Deed::JoinSeries(key, with) => {
                let Some(name) = self.lib.join_series(&key, &with) else { return Then::Lists(row) };
                let then = self.sort_anew(&with, row);
                self.note = format!("Joined as {name}. Hold OK on it to undo");
                return then;
            }
            Deed::UndoSeries(key, what) => {
                return if self.lib.undo_naming(&key, what) { self.sort_anew(&key, row) } else { Then::Lists(row) };
            }
            Deed::RecordTo(folder) => {
                self.lib.settings.record_folder = folder;
                self.lib.settings.save();
                self.settle_plans();
                return Then::Settings;
            }
            Deed::PauseTo(folder) => {
                self.lib.settings.rewind_folder = folder;
                self.lib.settings.save();
                return Then::Settings;
            }
            Deed::ForgetShares => {
                self.lib.settings.forget_shares();
                self.settle_plans();
                return Then::Settings;
            }
            Deed::Visit(at, takes) => {
                let Some(v) = &self.visit else { return Then::Settings };
                self.visit = Some(v.then(at, takes));
                return Then::Visit;
            }
            Deed::Ask(typed) => {
                self.asked = Some(typed.0);
                return Then::Ask;
            }
        }
        self.update();
        self.sync.soon();
        let last = self.lib.rows.len().saturating_sub(1);
        Then::Lists(to.or_else(|| self.row_of(&key)).unwrap_or(row).min(last))
    }

    // --- settings, and what the bottom line says ---

    pub fn settings(&self) -> Vec<Setting> {
        let line = |w: What| {
            let (name, help) = match w {
                What::Heading(name) => return Setting { name, value: None, help: "" },
                What::Colours => ("Colours", ""),
                What::Contrast => ("Text contrast", "Makes grey texts, times and lines easier to see."),
                What::Size => ("Text and button size", ""),
                What::Hand => ("Controls", "Automatic picks the layout that suits this device."),
                What::Covers => ("Show movies and series as", ""),
                What::Images => ("Show covers and logos", ""),
                What::Details => ("Show descriptions", "What the chosen title is about, above the list."),
                What::Next => ("Autoplay next episode", ""),
                What::Intro => ("Skip intro button", "Shows a button to skip intros. It can take two episodes to learn a new series."),
                What::Buffer => ("Buffer for live TV", "Raise this if the picture keeps stopping. Lower it to change channels faster."),
                What::Refresh => ("Refresh automatically", "Keeps the playlist and the TV guide up to date."),
                What::Descriptions => ("Get descriptions from provider", "Shows what the title you choose is about."),
                What::Updates => ("Check for updates automatically", ""),
                What::Tidy => ("Short channel names", "Hides extras such as the country and HD."),
                What::HideNew => ("Hide new categories", "Categories your provider adds stay hidden until you show them."),
                What::Numbers => ("Channel numbers", "Shown in the TV guide. Type a number to go to that channel."),
                What::Events => ("Notify me about new followed events", "Shows a short note when your provider adds one. Never over the video."),
                What::Recent => ("Show recent channels", "Adds the channels you watched last above the categories."),
                What::StartLast => ("Start with last channel", "Plays the channel you watched last when the app opens."),
                What::Agent => ("App name your provider sees", "Change only if your provider asks for it."),
                What::Rate => ("Match TV refresh rate to video", "Makes motion smoother. The screen may go black for a moment."),
                What::Find => ("Find missing covers and descriptions", "Searches TVmaze, Wikipedia and Wikidata by title. No account needed."),
                What::Ages => ("Show age ratings", "Searches Wikipedia, Wikidata and, for Finland, KAVI by title. No account needed."),
                What::Region => ("Country for age ratings", "If a title has no rating in this country, another country's rating is shown."),
                What::Tmdb => ("TMDB key (optional)", "Finds more covers, descriptions and age ratings."),
                What::Scores => ("IMDb and Rotten Tomatoes scores", "Needs a free OMDb key."),
                What::Omdb => ("OMDb key", "Free by e-mail. For scores, and age ratings of single episodes."),
                What::Shift => ("Fix wrong guide times", "If programmes are shown too early or too late. Hold OK on a channel or a category to fix only that one."),
                What::Private => ("Private mode", "What you watch is not saved in your history."),
                What::Pin => ("PIN for locked categories", "Hold OK on a category to lock it."),
                What::LockApp => ("Ask for PIN at start", ""),
                What::Sync => ("Sync with Google Drive", "Shares your watch history and favourites between your devices, encrypted with your password. It is a backup too."),
                What::Rewind => ("Pause live TV", "Pause only saves while paused. Pause and rewind saves all the time you watch live TV, so it uses the storage more."),
                What::RewindMost => ("Longest pause", "Also how far back you can rewind."),
                What::RewindTo => ("Where to save paused TV", "Deleted when you leave the channel. Some space is always left free."),
                What::RecordTo => ("Where to save recordings", "If you remove the app, recordings on this device and its USB drives are deleted. Those in a network folder stay."),
                What::RecordMore => ("Extra time after recordings", "Programmes often end later than the guide says."),
                What::Remind => ("When reminders come", "For programmes in the TV guide, on this device."),
                What::RemindClosed => ("Reminders when closed", if store::IS_PHONE.load(std::sync::atomic::Ordering::Relaxed) { "You get a notification, also while the app is closed." } else { "Turns this device on and opens the app before the programme starts." }),
                What::RecordBefore => ("Extra time before recordings", ""),
                What::RecordAwake => ("Stay awake for recordings", "Turn on if this device doesn't wake up for planned recordings. It then stays awake from a day before."),
                What::RecordTrial => ("Test wake-up for recordings", "Shows if this device can record while it is off. Nothing is recorded in the test."),
            };
            if w == What::Sync {
                return Setting { name, value: Some(if drive::possible() || self.sync.on() { self.sync.status() } else { "Not available in this version".into() }), help };
            }
            // What is still missing says more than that it is off.
            let s = &self.lib.settings;
            let lacks = match w {
                What::Tmdb if s.tmdb_key.is_empty() => "Not entered",
                What::Scores if s.omdb_key.is_empty() => "Needs a key",
                _ => "",
            };
            if !lacks.is_empty() {
                return Setting { name, value: Some(lacks.into()), help };
            }
            if w == What::RewindTo {
                let to = self.lib.pause_folder();
                let place = if place::far(&to) { share::name(&to) } else { self.places.iter().find(|p| p.1 == to).map_or("A drive that isn't connected".into(), |p| p.0.clone()) };
                return Setting { name, value: Some(format!("{place}. {}", rewind::about(&to, s.rewind_minutes))), help };
            }
            if w == What::RecordTo {
                let to = self.record_folder();
                if place::far(&to) {
                    return Setting { name, value: Some(format!("{}: {}", share::name(&to), recorder::room(&to))), help };
                }
                let place = self.places.iter().find(|p| p.1 == to).map_or("A drive that isn't connected".into(), |p| p.0.clone());
                return Setting { name, value: Some(format!("{place}: {}", recorder::room(&to))), help };
            }
            let (values, now) = self.values(w);
            Setting { name, value: Some(now.and_then(|n| values.get(n).cloned()).unwrap_or("Your own".into())), help }
        };
        SETTINGS.map(line).into()
    }

    /// What a setting can be, and which of that it is.
    fn values(&self, w: What) -> (Vec<String>, Option<usize>) {
        let s = &self.lib.settings;
        let either = |names: [&str; 2], on: bool| (names.map(String::from).into(), Some(on as usize));
        let on = |on: bool| either(["Off", "On"], on);
        match w {
            What::Heading(_) => (vec![], None),
            What::Colours => (THEMES.iter().map(|t| t.0.to_string()).collect(), THEMES.iter().position(|t| (t.1, t.2) == (s.background, s.accent))),
            What::Contrast => (CONTRASTS.map(String::from).to_vec(), Some(s.contrast.min(2) as usize)),
            What::Size => (SIZES.iter().map(|(n, name)| format!("{name}, {n} %")).collect(), SIZES.iter().position(|(n, _)| *n == s.size)),
            What::Covers => either(["Covers", "List"], s.film_list),
            What::Images => on(s.images),
            What::Details => on(!s.compact),
            What::Hand => (HANDS.map(String::from).to_vec(), Some(s.hand as usize)),
            What::Next => on(s.next_episode),
            What::Intro => on(s.skip_intro),
            What::Buffer => (LIVE_BUFFERS.iter().map(|b| format!("{b} s")).collect(), LIVE_BUFFERS.iter().position(|b| *b == s.live_buffer)),
            What::Refresh => (REFRESH_HOURS.iter().map(|h| refresh_name(*h)).collect(), REFRESH_HOURS.iter().position(|h| *h == s.refresh_hours)),
            What::Descriptions => on(s.descriptions),
            What::Updates => on(s.update_check),
            What::Tidy => on(s.tidy_names),
            What::HideNew => on(s.hide_new),
            What::Numbers => on(s.numbers),
            What::Events => on(s.tell_events),
            What::Remind => (EARLY.iter().map(|m| early_name(*m)).collect(), EARLY.iter().position(|m| *m == s.remind_early)),
            What::RemindClosed => on(s.remind_closed()),
            What::Recent => on(s.recent),
            What::StartLast => on(s.start_last),
            What::Agent => {
                let own = &self.lib.account.agent;
                let mut all: Vec<String> = net::CALLED.iter().map(|c| c.0.to_string()).collect();
                let at = net::CALLED.iter().position(|c| c.1 == own);
                all.push(if at.is_some() { "Another name…".into() } else { own.clone() });
                (all, at.or(Some(net::CALLED.len())))
            }
            What::Rate => on(s.match_rate),
            What::Find => on(s.find_covers),
            What::Ages => on(s.ages),
            What::Scores => on(s.scores),
            What::Region => {
                let own = if self.lib.country.is_empty() { "Same as this device".into() } else { format!("Same as this device: {}", ratings::country(&self.lib.country)) };
                (std::iter::once(own).chain(ratings::COUNTRIES.iter().map(|c| c.1.to_string())).collect(), if s.region.is_empty() { Some(0) } else { ratings::COUNTRIES.iter().position(|c| c.0 == s.region).map(|n| n + 1) })
            }
            What::Tmdb => either(["Not entered", "Entered"], !s.tmdb_key.is_empty()),
            What::Omdb => either(["Not entered", "Entered"], !s.omdb_key.is_empty()),
            What::Shift => (shifts().into_iter().map(shift_name).collect(), shifts().iter().position(|m| *m == s.guide_shift)),
            What::Private => either(["Off", "On until the app closes"], self.lib.private),
            What::Pin => on(self.lib.has_pin()),
            What::LockApp => on(s.lock_app && self.lib.has_pin()),
            What::Sync => (vec![], None),
            What::Rewind => (rewind::MODES.iter().map(|m| m.1.to_string()).collect(), rewind::MODES.iter().position(|m| m.0 == s.rewind)),
            What::RewindMost => (rewind::MINUTES.iter().map(|m| format!("{m} minutes")).collect(), rewind::MINUTES.iter().position(|m| *m == s.rewind_minutes)),
            What::RewindTo => (vec![], None),
            What::RecordTo => (self.places.iter().map(|p| format!("{}: {}", p.0, recorder::room(&p.1))).collect(), self.places.iter().position(|p| p.1 == self.record_folder())),
            What::RecordBefore => (RECORD_BEFORE.iter().map(|m| if *m == 0 { "None".into() } else { library::counted(*m as usize, "minute") }).collect(), RECORD_BEFORE.iter().position(|m| *m == s.record_before)),
            What::RecordAwake => on(s.record_awake),
            What::RecordTrial => (vec!["Start 10-minute test".into()], Some(0)),
            What::RecordMore => (RECORD_MORE.iter().map(|m| if *m == 0 { "None".into() } else { format!("{m} minutes") }).collect(), RECORD_MORE.iter().position(|m| *m == s.record_more)),
        }
    }

    fn set(&mut self, line: usize, n: usize) {
        let s = &mut self.lib.settings;
        let on = n == 1;
        match SETTINGS.get(line) {
            Some(What::Colours) if n < THEMES.len() => (s.background, s.accent) = (THEMES[n].1, THEMES[n].2),
            Some(What::Contrast) if n < CONTRASTS.len() => s.contrast = n as u8,
            Some(What::Size) if n < SIZES.len() => s.size = SIZES[n].0,
            Some(What::Covers) => s.film_list = on,
            Some(What::Images) => s.images = on,
            Some(What::Details) => s.compact = !on,
            Some(What::Hand) if n < HANDS.len() => s.hand = n as u8,
            Some(What::Next) => s.next_episode = on,
            Some(What::Intro) => s.skip_intro = on,
            Some(What::Buffer) if n < LIVE_BUFFERS.len() => s.live_buffer = LIVE_BUFFERS[n],
            Some(What::Refresh) if n < REFRESH_HOURS.len() => s.refresh_hours = REFRESH_HOURS[n],
            Some(What::Descriptions) => s.descriptions = on,
            Some(What::Updates) => s.update_check = on,
            Some(What::Tidy) => (s.tidy_names, self.news) = (on, self.news + 1),
            Some(What::HideNew) => s.hide_new = on,
            Some(What::Numbers) => s.numbers = on,
            Some(What::Events) => s.tell_events = on,
            Some(What::Recent) => s.recent = on,
            Some(What::StartLast) => s.start_last = on,
            Some(What::Rate) => s.match_rate = on,
            Some(What::Find) => s.find_covers = on,
            Some(What::Ages) => s.ages = on,
            Some(What::Scores) => s.scores = on,
            Some(What::Region) if n <= ratings::COUNTRIES.len() => s.region = n.checked_sub(1).map_or(String::new(), |n| ratings::COUNTRIES[n].0.into()),
            Some(What::Shift) if n < shifts().len() => (s.guide_shift, self.news) = (shifts()[n], self.news + 1),
            Some(What::RewindMost) if n < rewind::MINUTES.len() => s.rewind_minutes = rewind::MINUTES[n],
            Some(What::Rewind) if n < rewind::MODES.len() => return self.lib.set_rewind(rewind::MODES[n].0),
            Some(What::RecordBefore) if n < RECORD_BEFORE.len() => s.record_before = RECORD_BEFORE[n],
            Some(What::RecordAwake) => s.record_awake = on,
            Some(What::Remind) if n < EARLY.len() => s.remind_early = EARLY[n],
            Some(What::RemindClosed) => s.remind_closed = Some(on),
            Some(What::RecordMore) if n < RECORD_MORE.len() => s.record_more = RECORD_MORE[n],
            Some(What::LockApp) => s.lock_app = on,
            Some(What::Private) => return self.lib.private = on,
            _ => return,
        }
        s.save();
        self.settle_plans();
        self.sync.soon();
    }

    /// Pressing a setting: turns it over, or shows a menu if it can be more than two things.
    pub fn change(&mut self, line: usize) -> Then {
        let Some(w) = SETTINGS.get(line) else { return Then::Settings };
        let (values, now) = self.values(*w);
        // Whoever does not know the PIN must not get past it here.
        let again = Box::new(Deed::Set(line, 1 - now.unwrap_or(0).min(1)));
        match w {
            What::Pin | What::LockApp if self.lib.has_pin() && !self.lib.unlocked => {
                self.asked = Some(Asked::Unlock(Box::new(Deed::Nothing)));
                return Then::Ask;
            }
            What::Pin if self.lib.has_pin() => {
                self.offers = vec![ask("Change PIN…", Asked::NewPin(Box::new(Deed::Set(usize::MAX, 0)))), Offer { name: "Remove PIN".into(), what: Deed::RemovePin }];
                return Then::Menu;
            }
            What::Pin => {
                self.asked = Some(Asked::NewPin(Box::new(Deed::Set(usize::MAX, 0))));
                return Then::Ask;
            }
            What::LockApp if !self.lib.has_pin() => {
                self.asked = Some(Asked::NewPin(again));
                return Then::Ask;
            }
            What::Agent => {
                let same = |n: usize| now == Some(n);
                self.offers = net::CALLED.iter().enumerate().map(|(n, c)| Offer { name: format!("{}{}", if same(n) { ON } else { "" }, c.0), what: Deed::Call(c.1.into()) }).collect();
                self.offers.push(ask(&if same(net::CALLED.len()) { format!("{ON}Another name…") } else { "Another name…".into() }, Asked::Call));
                return Then::Menu;
            }
            What::Tmdb | What::Omdb => {
                self.asked = Some(Asked::Key(*w));
                return Then::Ask;
            }
            // Without a key it would show nothing.
            What::Scores if self.lib.settings.omdb_key.is_empty() => {
                self.asked = Some(Asked::Key(*w));
                return Then::Ask;
            }
            What::Sync if self.sync.on() => {
                self.offers = vec![Offer { name: "Sync now".into(), what: Deed::SyncNow }];
                if self.sync.problem() == drive::SIGN_IN {
                    self.offers.push(Offer { name: "Sign in again".into(), what: Deed::SignIn });
                }
                // First of all, because without it nothing arrives.
                let strangers: Vec<Offer> = self.sync.strangers(&self.lib).iter().map(|s| {
                    let sure = vec![Offer { name: format!("{} watched there, {} of them here", crate::library::counted(s.watched, "title"), crate::library::count(s.known)), what: Deed::Nothing }, Offer { name: "Same playlist: join them permanently".into(), what: Deed::SyncSame(s.who.clone()) }, Offer { name: "Different playlists".into(), what: Deed::Nothing }];
                    Offer { name: format!("Is “{}” on your other device the same playlist?", s.name), what: Deed::More(sure) }
                }).collect();
                self.offers.splice(0..0, strangers);
                let logins = self.sync.logins();
                self.offers.push(Offer { name: format!("{}Include playlist logins and keys", if logins { "✓  " } else { "" }), what: Deed::SyncPart(Extra::Logins, !logins) });
                let share = self.sync.shares_folder();
                if share || !self.lib.settings.share_folder.is_empty() {
                    self.offers.push(Offer { name: format!("{}Include my network folder", if share { "✓  " } else { "" }), what: Deed::SyncPart(Extra::Folder, !share) });
                }
                let key = self.sync.shares_tv_key();
                if key || self.sync.has_tv_key() {
                    self.offers.push(Offer { name: format!("{}Include my Samsung TV key", if key { "✓  " } else { "" }), what: Deed::SyncPart(Extra::TvKey, !key) });
                }
                let earlier = self.sync.earlier();
                if !earlier.is_empty() {
                    let all = earlier.into_iter().map(|(name, id)| {
                        let how = vec![Offer { name: "Restore only what is missing".into(), what: Deed::SyncBack(id.clone(), false) }, Offer { name: "Restore everything to that day".into(), what: Deed::SyncBack(id, true) }];
                        Offer { name, what: Deed::More(how) }
                    }).collect();
                    self.offers.push(Offer { name: "Restore points".into(), what: Deed::More(all) });
                }
                self.offers.push(ask("Enter the password again…", Asked::Sync));
                self.offers.push(ask("Forgot password: start over…", Asked::Anew));
                self.offers.push(Offer { name: "Turn off on this device".into(), what: Deed::SyncOff });
                return Then::Menu;
            }
            What::Sync if drive::possible() => {
                self.asked = Some(Asked::Sync);
                return Then::Ask;
            }
            What::RecordTrial => {
                let Some(url) = (self.lib.playlist.len() > 0).then(|| self.lib.playlist.item(0).url.to_string()) else { return Then::Settings };
                self.lib.schedule.try_waking(&url);
                self.note = "Turn the TV off now, as usual. It should wake up by itself after ten minutes. See the result under Recordings".into();
                return Then::Settings;
            }
            What::RewindTo => {
                let s = &self.lib.settings;
                let now = self.lib.pause_folder();
                let offer = |name: String, to: &Path, what: String| Offer { name: format!("{}{name}. {}", if now == to { ON } else { "" }, rewind::about(to, s.rewind_minutes)), what: Deed::PauseTo(what) };
                let mut all: Vec<Offer> = self.places.iter().enumerate().map(|(n, p)| offer(p.0.clone(), &p.1, if n == 0 { String::new() } else { p.1.to_string_lossy().into() })).collect();
                let to = PathBuf::from(&s.share_folder);
                all.push(if s.share_folder.is_empty() { Offer { name: "Set up the network folder under Recordings first".into(), what: Deed::Stay } } else { offer(share::name(&to), &to, s.share_folder.clone()) });
                self.offers = all;
                return Then::Menu;
            }
            // Always a menu, so that the room of each is seen.
            What::RecordTo => {
                let s = &self.lib.settings;
                let offer = |name: &str, on: bool, what: Deed| Offer { name: format!("{}{name}", if on { ON } else { "" }), what };
                let mut all: Vec<Offer> = values.iter().enumerate().map(|(n, v)| offer(v, now == Some(n), Deed::RecordTo(if n == 0 { String::new() } else { self.places[n].1.to_string_lossy().into() }))).collect();
                if s.share_folder.is_empty() {
                    all.push(ask("Network folder (NAS)…", Asked::Share));
                } else {
                    let to = PathBuf::from(&s.share_folder);
                    all.push(offer(&format!("{}: {}", share::name(&to), recorder::room(&to)), s.record_folder == s.share_folder, Deed::RecordTo(s.share_folder.clone())));
                    all.push(ask("Another network folder…", Asked::Share));
                    all.push(offer("Remove the network folder", false, Deed::More(vec![Offer { name: "Keep it".into(), what: Deed::Stay }, Offer { name: "Remove folder and login (recordings stay there)".into(), what: Deed::ForgetShares }])));
                }
                self.offers = all;
                return Then::Menu;
            }
            What::Sync | What::Heading(_) => return Then::Settings,
            _ => {}
        }
        if values.len() <= 2 {
            self.set(line, 1 - now.unwrap_or(0));
            return Then::Settings;
        }
        self.offers = values.into_iter().enumerate().map(|(n, v)| Offer { name: if now == Some(n) { format!("✓  {v}") } else { v }, what: Deed::Set(line, n) }).collect();
        Then::Menu
    }

    /// Asks whether the playlist in use shall go.
    pub fn removal(&mut self) -> &[Offer] {
        self.offers = vec![Offer { name: "Keep it".into(), what: Deed::Nothing }, Offer { name: "Remove it with favourites and history".into(), what: Deed::Remove }];
        &self.offers
    }

    /// How large everything is drawn, 1 being what Android suggests.
    pub fn size(&self) -> f32 {
        self.lib.settings.size.clamp(50, 150) as f32 / 100.0
    }

    pub fn colours(&self) -> Colours {
        Colours::new(self.lib.settings.background, self.lib.settings.accent, self.lib.settings.contrast)
    }

    /// What the device in the network has said, if it has: what is wrong or has been done, and what is next.
    pub fn visited(&mut self) -> Option<(String, Then)> {
        let found = self.visit.as_ref()?.found()?;
        let v = self.visit.clone()?;
        let names = match found {
            Err(why) => {
                self.asked = Some(Asked::Share);
                return Some((why, Then::Ask));
            }
            Ok(_) if v.takes => {
                self.lib.settings.use_share(&v);
                self.settle_plans();
                self.visit = None;
                return Some((String::new(), Then::Settings));
            }
            Ok(names) => names,
        };
        let mut all = vec![];
        if v.is_folder() {
            all.push(Offer { name: "Save recordings here".into(), what: Deed::Visit(v.at.clone(), true) });
            if !v.at.ends_with("IPanaTV") && !names.iter().any(|n| n == "IPanaTV") {
                all.push(Offer { name: "Save in a new folder “IPanaTV” here".into(), what: Deed::Visit(v.inside("IPanaTV"), true) });
            }
            if let Some(up) = v.above() {
                all.push(Offer { name: "‹  Back".into(), what: Deed::Visit(up, false) });
            }
        } else if names.is_empty() {
            self.asked = Some(Asked::Share);
            return Some(("No shared folders found. Add the folder's name to the address, such as nas/video".into(), Then::Ask));
        }
        all.extend(names.iter().map(|n| Offer { name: format!("{n}  ›"), what: Deed::Visit(v.inside(n), false) }));
        self.offers = all;
        Some((if v.is_folder() { share::name(&v.at) } else { format!("Shared by {}", v.login.host) }, Then::Menu))
    }

    /// Whether this address of a cover or logo may be asked: never one that carries the login elsewhere.
    pub fn may_load(&self, image: &str) -> bool {
        self.lib.settings.images && data::is_web_link(image) && !self.lib.account.leaks(image)
    }

    /// What to ask for the picture of a row: its own address, and after a line break what to look for in
    /// a public database if that has none, which is only there if the user wants it.
    pub fn picture(&self, row: usize, own: &str) -> String {
        let own = if self.may_load(own) { own } else { "" };
        let look_for = self.finds().and_then(|key| {
            let list = &self.lib.playlist;
            let about = match self.lib.title_at(row)? {
                Row::Show(n) => finder::About::show(&list.shows[n].name),
                Row::Item(n) => finder::About::of(list, n),
                _ => None,
            };
            Some(about?.text(&key))
        });
        look_for.map_or(own.to_string(), |f| format!("{own}\n{f}"))
    }

    /// The key for looking for missing covers, which can be empty. None if the user does not want it.
    pub fn finds(&self) -> Option<String> {
        let s = &self.lib.settings;
        (s.images && s.find_covers).then(|| s.tmdb_key.trim().to_string())
    }

    pub fn tell(&mut self, note: String) {
        self.note = note;
    }

    /// The bottom line: what the list has, news about what was done, and the state of the playlist.
    pub fn status(&mut self) -> [String; 3] {
        if std::mem::take(&mut self.lib.not_saved) {
            self.note = NOT_SAVED.into();
        }
        let n = self.lib.count();
        let one = match (&self.lib.view, self.lib.section()) {
            (View::Show(_), _) => "episode",
            (View::Recordings, _) => "recording",
            (View::All | View::Group(_) | View::Own(_), Section::Live) => "channel",
            (View::All | View::Group(_) | View::Own(_), Section::Movies) => "movie",
            (View::All | View::Group(_) | View::Own(_), Section::Series) => "series",
            _ => "title",
        };
        let s = if n == 1 || one == "series" { "" } else { "s" };
        let updated = std::fs::metadata(self.lib.account.playlist_file()).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|t| t.as_secs() as i64);
        let updated = updated.map(|t| format!("Playlist updated {}", when(t, if now() - t < 86_400 { "%H:%M" } else { "%d %b %H:%M" })));
        let end = self.lib.account.expires.map(|e| subscription(e, now()).0);
        let private = self.lib.private.then(|| "Private mode".to_string());
        let state = [private, updated, end].into_iter().flatten().collect::<Vec<_>>().join("   ");
        // A search that finds only categories has no titles to count.
        let many = if n == 0 && self.seek.is_some() { String::new() } else { format!("{} {one}{s}", count(n)) };
        [many, self.note.clone(), state]
    }

    /// When the subscription ends, as the provider tells.
    pub fn expires(&mut self, (end, connections): (i64, u32)) {
        (self.lib.account.expires, self.lib.account.connections) = (Some(end), connections);
        let own = self.lib.account.id.clone();
        self.lib.settings.accounts.iter_mut().filter(|a| a.id == own).for_each(|a| (a.expires, a.connections) = (Some(end), connections));
        self.lib.settings.save();
    }
}
