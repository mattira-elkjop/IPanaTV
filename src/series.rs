//! Series that the titles alone do not sort out: names from the provider's lists, and naming and
//! joining by the user.
use crate::accounts::Account;
use crate::data::{self, Playlist};
use crate::look::{self, Look, bold};
use crate::store::Favourite;
use crate::{Act, App, Row, What, info, net, now, shows};
use eframe::egui::{self, Key, RichText, TextEdit, Ui, vec2};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

/// What the user has decided about a series.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Own {
    /// Its key, and its name in the playlist.
    pub show: String,
    pub base: String,
    /// The user's name for it, or nothing.
    pub name: String,
    /// The key of the series it is joined with, or nothing.
    pub join: String,
    /// The keys of its episodes, if they do not tell a name. The first of them may leave the playlist.
    pub episodes: BTreeSet<String>,
    /// It was a favourite when it was joined, and the other one was not.
    pub favourite: bool,
    pub lent: bool,
}

/// What the provider's lists tell about episodes without the name of their series.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Names {
    /// By the provider's number of the episode.
    pub names: BTreeMap<u64, String>,
    /// Series that have been asked about, and episodes that are in none of them.
    asked: BTreeSet<u64>,
    pub missing: BTreeSet<u64>,
    /// When the asking began. It begins again after a while.
    since: i64,
}

impl Names {
    pub fn load(account: &Account) -> Self {
        let mut names: Self = info::load(&account.names_file()).unwrap_or_default();
        if now() - names.since > 14 * 86_400 {
            (names.asked, names.missing, names.since) = (BTreeSet::new(), BTreeSet::new(), now());
        }
        names
    }
}

/// The search in the provider's lists.
#[derive(Default)]
pub struct Naming {
    running: bool,
    tried: Option<Instant>,
    stop: Arc<AtomicBool>,
}

impl Naming {
    pub fn done(&mut self) {
        self.running = false;
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    /// After a refresh there may be other episodes to look for.
    pub fn again(&mut self) {
        self.tried = None;
    }
}

const AGAIN: Duration = Duration::from_secs(600);

fn key_of(list: &Playlist, account: &str, n: usize) -> String {
    let s = &list.shows[n];
    data::show_key(account, &list.groups[s.group].name, &s.base)
}

/// Brings the names and joined series into a playlist that is sorted by its titles only. Returns
/// whether something in `own` has changed.
pub fn apply(list: &mut Playlist, account: &str, names: &Names, own: &mut [Own]) -> bool {
    if names.names.is_empty() && own.is_empty() {
        return false;
    }
    let mut changed = false;
    let mut into: Vec<usize> = (0..list.shows.len()).collect();
    let mut keys: HashMap<String, usize> = HashMap::new();
    if !own.is_empty() {
        for n in 0..list.shows.len() {
            keys.entry(key_of(list, account, n)).or_insert(n);
        }
    }
    let mut decided = HashSet::new();
    let nameless: Vec<(usize, Vec<String>)> = (0..list.shows.len()).filter(|n| list.shows[*n].nameless()).map(|n| (n, list.shows[n].episodes.iter().map(|e| data::key(account, list.item(e.item as usize).url)).collect())).collect();
    for o in own.iter_mut() {
        let found = nameless.iter().map(|(n, ids)| (ids.iter().filter(|k| o.episodes.contains(*k)).count(), *n, ids)).filter(|f| f.0 > 0).max_by_key(|f| f.0);
        let n = match found {
            Some((_, n, ids)) => {
                let before = o.episodes.len();
                o.episodes.extend(ids.iter().cloned());
                changed |= o.episodes.len() != before;
                // It keeps its key when its first episode is gone.
                let show = &mut list.shows[n];
                (show.base, show.name) = (o.base.clone(), o.base.clone());
                keys.insert(o.show.clone(), n);
                n
            }
            None if o.base == shows::NAMELESS => continue,
            None => match keys.get(&o.show) {
                Some(n) => *n,
                None => continue,
            },
        };
        if !o.name.is_empty() {
            list.shows[n].name = o.name.clone();
        }
        if !o.name.is_empty() || !o.join.is_empty() {
            decided.insert(n);
        }
    }
    if !names.names.is_empty() && !nameless.is_empty() {
        let mut index: HashMap<(usize, String), usize> = list.shows.iter().enumerate().filter(|(_, s)| !s.nameless()).map(|(n, s)| ((s.group, shows::same(&s.base)), n)).collect();
        for (n, ids) in nameless.iter().filter(|(n, _)| !decided.contains(n)) {
            let Some(name) = ids.iter().find_map(|k| names.names.get(&info::number(k)?)) else { continue };
            list.shows[*n].name = name.clone();
            into[*n] = *index.entry((list.shows[*n].group, shows::same(name))).or_insert(*n);
        }
    }
    for o in own.iter().filter(|o| !o.join.is_empty()) {
        if let (Some(n), Some(to)) = (keys.get(&o.show), keys.get(&o.join))
            && list.shows[*n].group == list.shows[*to].group
        {
            into[*n] = *to;
        }
    }
    list.join(&into);
    changed
}

/// A nameless series to look for: its category, and the numbers of its episodes.
pub type Wanted = (String, Vec<u64>);

/// Looks for nameless series in the provider's lists. Those have only the names of all series, so the
/// episodes are asked for one series at a time, and only of those that the playlist seems to lack.
pub fn search(account: &Account, mut names: Names, mut wanted: Vec<Wanted>, known: &HashMap<String, HashSet<String>>, stop: &AtomicBool) -> Names {
    let before = names.clone();
    let link = |action: &str| Some(format!("{}&action={action}", account.status_link()?));
    let list = |action: &str| -> Option<Vec<Value>> { serde_json::from_slice(&net::fetch_bytes(&link(action)?).ok()?).ok() };
    let (Some(categories), Some(series)) = (list("get_series_categories"), list("get_series")) else { return names };
    let text = |v: &Value| match v {
        Value::String(s) => data::without_codes(s).trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let plain = |s: &str| shows::plain(s);
    let categories: HashMap<String, String> = categories.iter().map(|c| (text(&c["category_id"]), plain(&text(&c["category_name"])))).collect();
    let there: HashSet<&String> = categories.values().collect();
    let known: HashMap<String, &HashSet<String>> = known.iter().map(|(g, k)| (plain(g), k)).collect();
    // A category that the lists call something else could be any.
    let any = wanted.iter().any(|(g, _)| !there.contains(&plain(g)));
    let groups: HashSet<String> = wanted.iter().map(|(g, _)| plain(g)).collect();
    let mut ask: Vec<(bool, u64, String)> = vec![];
    for s in &series {
        let (name, id) = (text(&s["name"]), text(&s["series_id"]).parse::<u64>());
        let (Ok(id), false) = (id, name.is_empty()) else { continue };
        let category = categories.get(&text(&s["category_id"])).cloned().unwrap_or_default();
        let here = groups.contains(&category);
        let short = name.rfind(" (").map_or(name.as_str(), |n| &name[..n]);
        let is = [shows::same(&name), shows::same(short)];
        let had = |k: &HashSet<String>| is.iter().any(|n| k.contains(n));
        let had = if here { known.get(&category).is_some_and(|k| had(k)) } else { known.values().any(|k| had(k)) };
        if (here || any) && !had && !names.asked.contains(&id) {
            ask.push((!here, id, name));
        }
    }
    // First those of the right category.
    ask.sort_by_key(|(other, ..)| *other);
    let start = Instant::now();
    let (mut failed, mut all) = (0, true);
    for (_, id, name) in ask {
        if wanted.is_empty() {
            break;
        }
        if stop.load(Ordering::Relaxed) || failed > 2 || start.elapsed() > Duration::from_secs(90) {
            all = false;
            break;
        }
        let answer = link(&format!("get_series_info&series_id={id}")).and_then(|l| net::fetch_small(&l)).and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        let Some(answer) = answer else {
            failed += 1;
            all = false;
            continue;
        };
        failed = 0;
        names.asked.insert(id);
        if names.since == 0 {
            names.since = now();
        }
        let has: HashSet<u64> = info::episodes(&answer).filter_map(info::episode_number).collect();
        wanted.retain(|(_, ids)| {
            let found = ids.iter().any(|i| has.contains(i));
            if found {
                names.names.extend(ids.iter().map(|i| (*i, name.clone())));
            }
            !found
        });
        // Not all at once, for the sake of the server.
        std::thread::sleep(Duration::from_millis(50));
    }
    if all {
        names.missing.extend(wanted.into_iter().flat_map(|w| w.1));
    }
    if names != before {
        info::save(&account.names_file(), &names);
    }
    names
}

#[derive(Clone)]
pub enum Dialog {
    /// The key of the series, and what is typed.
    Name(String, String),
    Join(String, String),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Undo {
    Name,
    Join,
}

impl App {
    /// Call it after the playlist was sorted into series by its titles.
    pub(crate) fn sort_into_series(&mut self) {
        let mut own = self.picks.0.get_mut(&self.account.id).map(|p| std::mem::take(&mut p.own)).unwrap_or_default();
        let changed = apply(&mut self.playlist, &self.account.id, &self.names, &mut own);
        if !own.is_empty() {
            self.own_picks().own = own;
        }
        if changed {
            self.save_picks();
        }
    }

    /// The series with this key, or the one that it was joined with.
    pub(crate) fn find_show(&self, key: &str) -> Option<usize> {
        let shows = &self.playlist.shows;
        let was = |n: &usize| shows[*n].also.iter().any(|b| data::show_key(&self.account.id, &self.playlist.groups[shows[*n].group].name, b) == key);
        (0..shows.len()).find(|n| self.key_of(Row::Show(*n)) == key).or_else(|| (0..shows.len()).find(was))
    }

    /// Looks for the names of series whose titles have none. Never during playback, because it would
    /// take part of the connection.
    pub(crate) fn find_names(&mut self) {
        let busy = self.playing.is_some() || self.download.is_some();
        if self.naming.running {
            if busy {
                self.naming.stop();
            }
            return;
        }
        if busy || !self.settings.descriptions || self.loading != [false; 2] || self.playlist.shows.is_empty() || self.naming.tried.is_some_and(|t| t.elapsed() < AGAIN) {
            return;
        }
        self.naming.tried = Some(Instant::now());
        if self.account.status_link().is_none() {
            return;
        }
        let list = &self.playlist;
        let group = |s: &shows::Show| list.groups[s.group].name.clone();
        let ids = |s: &shows::Show| s.episodes.iter().filter_map(|e| info::number(&data::key(&self.account.id, list.item(e.item as usize).url))).collect::<Vec<_>>();
        let unknown = list.shows.iter().filter(|s| s.nameless() && s.name == s.base).map(|s| (group(s), ids(s)));
        let wanted: Vec<Wanted> = unknown.filter(|(_, ids)| ids.iter().any(|i| !self.names.missing.contains(i))).collect();
        if wanted.is_empty() {
            return;
        }
        let mut known: HashMap<String, HashSet<String>> = HashMap::new();
        for s in &list.shows {
            known.entry(group(s)).or_default().extend(s.also.iter().chain([&s.base, &s.name]).map(|n| shows::same(n)));
        }
        self.naming.running = true;
        self.naming.stop = Default::default();
        let (account, names, stop) = (self.account.clone(), self.names.clone(), self.naming.stop.clone());
        self.background([false; 2], move |send| send(true, What::Names(search(&account, names, wanted, &known, &stop))));
    }

    /// The part of the right-click menu of a series about its name.
    pub(crate) fn naming_menu(&self, ui: &mut Ui, n: usize, acts: &mut Vec<Act>) {
        let (show, key) = (&self.playlist.shows[n], self.key_of(Row::Show(n)));
        ui.menu_button("Name and join", |ui| {
            if ui.button("Name this series…").clicked() {
                let name = if show.name.starts_with(shows::NAMELESS) { String::new() } else { show.name.clone() };
                acts.push(Act::Dialog(Dialog::Name(key.clone(), name)));
            }
            if ui.button("Join with another series…").clicked() {
                acts.push(Act::Dialog(Dialog::Join(key.clone(), String::new())));
            }
            let own = self.picks.0.get(&self.account.id).map_or(&[][..], |p| &p.own);
            for o in own {
                if o.show == key && !o.name.is_empty() && ui.button(format!("Back to the name \"{}\"", o.base)).clicked() {
                    acts.push(Act::Undo(o.show.clone(), Undo::Name));
                }
                if !o.join.is_empty() && o.show != key && show.also.contains(&o.base) && self.find_show(&o.show) == Some(n) {
                    let name = if o.name.is_empty() { &o.base } else { &o.name };
                    if ui.button(format!("Take out \"{name}\"")).clicked() {
                        acts.push(Act::Undo(o.show.clone(), Undo::Join));
                    }
                }
            }
        });
    }

    /// The user's own entry about a series, made if there is none.
    fn own_of(&mut self, n: usize) -> &mut Own {
        let (key, show) = (self.key_of(Row::Show(n)), &self.playlist.shows[n]);
        let mut new = Own { show: key.clone(), base: show.base.clone(), ..Default::default() };
        if show.nameless() {
            new.episodes = show.episodes.iter().map(|e| self.key_of(Row::Item(e.item as usize))).collect();
        }
        let own = &mut self.own_picks().own;
        let at = own.iter().position(|o| o.show == key).unwrap_or_else(|| {
            own.push(new);
            own.len() - 1
        });
        &mut own[at]
    }

    fn name_series(&mut self, key: &str, name: &str) {
        let Some(n) = self.find_show(key) else { return };
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name == self.playlist.shows[n].name {
            return;
        }
        let same = name == self.playlist.shows[n].base;
        self.own_of(n).name = if same { String::new() } else { name };
        self.naming_changed();
    }

    fn join_series(&mut self, key: &str, with: &str) {
        let (Some(mut n), Some(mut to)) = (self.find_show(key), self.find_show(with)) else { return };
        // The one with a name gives it to both.
        let bare = |n: usize| self.playlist.shows[n].name.starts_with(shows::NAMELESS);
        if bare(to) && !bare(n) {
            (n, to) = (to, n);
        }
        if n == to {
            return;
        }
        let (from, target) = (self.key_of(Row::Show(n)), self.key_of(Row::Show(to)));
        let name = self.playlist.shows[to].name.clone();
        let (favourite, other) = (self.is_favourite(Row::Show(n)), self.is_favourite(Row::Show(to)));
        if self.playlist.shows[to].nameless() {
            self.own_of(to);
        }
        let own = self.own_of(n);
        (own.join, own.favourite, own.lent) = (target.clone(), favourite, favourite && !other);
        debug_assert_ne!(from, target);
        self.naming_changed();
        self.status = format!("Joined as \"{name}\". A right click on it can undo this.");
    }

    pub(crate) fn undo_naming(&mut self, key: &str, what: Undo) {
        let own = &mut self.own_picks().own;
        let Some(o) = own.iter_mut().find(|o| o.show == key) else { return };
        match what {
            Undo::Name => o.name.clear(),
            Undo::Join => {
                let (was, join) = (o.clone(), std::mem::take(&mut o.join));
                (o.favourite, o.lent) = (false, false);
                let picks = self.own_picks();
                // Each takes along the marks of its own new episodes.
                if let Some(known) = picks.series.get(&join).cloned() {
                    picks.series.entry(key.into()).or_insert(known);
                }
                if was.lent {
                    picks.favourites.retain(|f| f.key != join);
                }
                if was.favourite && !picks.has(key) {
                    picks.favourites.push(Favourite { key: key.into(), title: if was.name.is_empty() { was.base } else { was.name } });
                }
            }
        }
        self.naming_changed();
    }

    fn naming_changed(&mut self) {
        // What says nothing any more goes, except as the other half of a pair.
        let own = &mut self.own_picks().own;
        let pairs: HashSet<String> = own.iter().map(|o| o.join.clone()).collect();
        own.retain(|o| !o.name.is_empty() || !o.join.is_empty() || !o.episodes.is_empty() && pairs.contains(&o.show));
        self.take_playlist(None);
        self.save_picks();
    }

    /// The series of the same category, those with a similar name first.
    fn partners(&self, n: usize, search: &str) -> Vec<usize> {
        let words = data::words(&shows::unmarked(search));
        let shows = &self.playlist.shows;
        let plain = |n: usize| shows::unmarked(&shows[n].name);
        let own: Vec<String> = shows::plain(&plain(n)).split(' ').filter(|w| w.chars().count() > 2).map(str::to_string).collect();
        let mut all: Vec<(usize, String, usize)> = (0..shows.len()).filter(|o| *o != n && shows[*o].group == shows[n].group).map(|o| (plain(o), o)).filter(|(name, _)| data::has_words(name, &words)).map(|(name, o)| {
            let alike = own.iter().filter(|w| name.contains(w.as_str())).count();
            (usize::MAX - alike, name, o)
        }).collect();
        all.sort();
        all.into_iter().map(|(_, _, o)| o).collect()
    }

    pub(crate) fn series_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else { return };
        let look = self.look;
        let key = match &dialog {
            Dialog::Name(key, _) | Dialog::Join(key, _) => key.clone(),
        };
        // It may have gone with a refresh.
        let Some(n) = self.find_show(&key) else { return };
        let (mut open, mut done) = (true, None);
        let modal = egui::Modal::new(egui::Id::unique("series")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            match &mut dialog {
                Dialog::Name(_, text) => {
                    heading(ui, &look, "Name this series");
                    ui.add(egui::Label::new(RichText::new(format!("In the playlist: {}", self.playlist.shows[n].base)).weak()).truncate());
                    let enter = field(ui, text, "For example Alex");
                    ui.horizontal(|ui| {
                        let ok = !text.trim().is_empty();
                        if ui.add_enabled_ui(ok, |ui| look::button(ui, &look, None, "Save", true).clicked()).inner || ok && enter {
                            done = Some(text.clone());
                        }
                        open &= !look::button(ui, &look, None, "Cancel", false).clicked();
                    });
                }
                Dialog::Join(_, text) => {
                    heading(ui, &look, &format!("Join \"{}\" with", self.playlist.shows[n].name));
                    field(ui, text, "Find a series in the same category");
                    let found = self.partners(n, text);
                    if found.is_empty() {
                        ui.weak("No such series in this category.");
                    }
                    egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show_rows(ui, 32.0, found.len(), |ui, range| {
                        for o in &found[range] {
                            let show = &self.playlist.shows[*o];
                            if look::entry(ui, &look, &show.name, &show.size(), false, 32.0).clicked() {
                                done = Some(self.key_of(Row::Show(*o)));
                            }
                        }
                    });
                    ui.add(egui::Label::new(RichText::new("Their episodes become one series with the name you choose here. What you have watched stays.").weak()).wrap());
                    open &= !look::button(ui, &look, None, "Cancel", false).clicked();
                }
            }
        });
        open &= !modal.should_close();
        match (done, &dialog) {
            (Some(name), Dialog::Name(key, _)) => self.name_series(key, &name),
            (Some(with), Dialog::Join(key, _)) => self.join_series(key, &with),
            (None, _) if open => self.dialog = Some(dialog),
            _ => {}
        }
    }
}

fn heading(ui: &mut Ui, look: &Look, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).font(bold(16.0)).color(look.text)).truncate());
}

/// A text field that has the keyboard from the start. Returns whether Enter was pressed in it.
fn field(ui: &mut Ui, text: &mut String, hint: &str) -> bool {
    let r = ui.add(TextEdit::singleline(text).hint_text(hint).char_limit(200).margin(vec2(10.0, 8.0)).desired_width(f32::INFINITY));
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if !r.has_focus() && !enter && ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    enter
}
