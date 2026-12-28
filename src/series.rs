//! Naming and joining series by the user, and when to look for names in the provider's lists.
use crate::data;
use crate::names::{Own, Wanted, apply, search};
use crate::look::{self, Look, bold};
use crate::store::Favourite;
use crate::{Act, App, Row, What, info, shows};
use eframe::egui::{self, Key, RichText, TextEdit, Ui, vec2};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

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
