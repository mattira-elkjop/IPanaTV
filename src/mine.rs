//! What the user arranges for channels and programmes, and what keeps it: own categories, the TV guide
//! of a channel, searching it, reminders, the PIN, backups and other devices. All of it asks in one dialog.
use crate::guide::Found;
use crate::look::{self, Look, bold, plain};
use crate::player_page::Start;
use crate::store::{Follow, Reminder, SHIFT_MOST, SHIFT_STEP, shift_name};
use crate::{Act, App, Row, View, now, when};
use ipanatv_core::remind::{EARLY, early_name};
use eframe::egui::{self, Key, Label, Margin, RichText, TextEdit, Ui, vec2};
use ipanatv_core::drive::{self, Step};
use ipanatv_core::sync::{self, Extra, Place};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Controls::Dialogs::*;

/// What the open dialog is for.
pub enum Ask {
    /// The PIN, before this is done.
    Unlock(Option<Box<Act>>),
    NewPin(Option<Box<Act>>),
    /// A new category, for the title with this key and name if there is one.
    Folder(Option<(String, String)>),
    Rename(String),
    /// The name in the TV guide of the channel with this key.
    Channel(String),
    /// Looks for these words in the TV guide.
    Programme(String),
    /// Words to follow.
    Follow {
        typed: String,
        /// Words of a channel's name to choose from.
        words: Vec<String>,
        /// The category that it can be limited to, and whether it is.
        group: String,
        here: bool,
    },
    Backup,
    Restore,
    Sync(Place),
    /// The one of the other devices, to get the playlists from them.
    Get,
    /// A new password, because the old one is forgotten.
    Anew,
    /// A better one than now, because this is to go along too.
    Longer(Extra),
}

impl Ask {
    pub fn follow(typed: &str, words: Vec<String>, group: String) -> Self {
        // A search looks for the words wherever they are, and so does what was made of it.
        Self::Follow { typed: typed.into(), here: typed.is_empty() && !group.is_empty(), words, group }
    }
}

pub struct Dialog {
    ask: Ask,
    text: String,
    problem: String,
    /// Playlists' logins go along.
    logins: bool,
    /// The keyboard has been given to the field.
    ready: bool,
    /// What the search has found, and for which words.
    found: (String, Vec<Found>),
    /// The channels that the words to follow find now.
    fits: (Follow, Vec<usize>),
}

impl Dialog {
    pub fn new(mut ask: Ask) -> Self {
        let text = match &mut ask {
            Ask::Rename(name) => name.clone(),
            Ask::Programme(words) | Ask::Follow { typed: words, .. } => std::mem::take(words),
            _ => String::new(),
        };
        // A backup stays with the user. Where devices share, no playlist goes along unasked.
        let logins = !matches!(ask, Ask::Sync(_));
        Self { ask, text, problem: String::new(), logins, ready: false, found: Default::default(), fits: Default::default() }
    }
}

pub const PROGRAMS: &str = "Programs\0*.exe\0\0";
const KINDS: &str = "Backups of IPanaTV\0*.backup\0All files\0*.*\0\0";

/// Windows' own dialog for a file to open, or to save as `name`.
pub fn pick(window: isize, name: Option<&str>, kinds: &str) -> Option<std::path::PathBuf> {
    let filter: Vec<u16> = kinds.encode_utf16().collect();
    let kind: Vec<u16> = "backup\0".encode_utf16().collect();
    let mut file = [0u16; 2048];
    name.unwrap_or("").encode_utf16().zip(&mut file[..2000]).for_each(|(c, f)| *f = c);
    let mut ask: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ask.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    ask.hwndOwner = window as _;
    ask.lpstrFilter = filter.as_ptr();
    ask.lpstrFile = file.as_mut_ptr();
    ask.nMaxFile = file.len() as u32;
    ask.lpstrDefExt = kind.as_ptr();
    ask.Flags = OFN_NOCHANGEDIR | OFN_EXPLORER | if name.is_some() { OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST } else { OFN_FILEMUSTEXIST };
    let done = unsafe { if name.is_some() { GetSaveFileNameW(&mut ask) } else { GetOpenFileNameW(&mut ask) } } != 0;
    let end = done.then(|| file.iter().position(|c| *c == 0))??;
    Some(String::from_utf16_lossy(&file[..end]).into())
}

/// Windows' own dialog for a folder.
pub fn pick_folder(window: isize, title: &str) -> Option<std::path::PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::*;
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let mut path = [0u16; 2048];
    unsafe {
        let mut ask: BROWSEINFOW = std::mem::zeroed();
        ask.hwndOwner = window as _;
        ask.lpszTitle = title.as_ptr();
        ask.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX;
        let chosen = SHBrowseForFolderW(&ask);
        if chosen.is_null() {
            return None;
        }
        let there = SHGetPathFromIDListEx(chosen, path.as_mut_ptr(), path.len() as u32, 0) != 0;
        CoTaskMemFree(chosen as _);
        there.then(|| path.iter().position(|c| *c == 0)).flatten().map(|end| String::from_utf16_lossy(&path[..end]).into())
    }
}

/// All that the guide can be moved by, the likely ones first.
fn shifts() -> impl Iterator<Item = i32> {
    (1..=SHIFT_MOST / SHIFT_STEP).flat_map(|n| [n * SHIFT_STEP, -n * SHIFT_STEP])
}

/// A choice of how far the times of the guide are moved. `rest` says what counts without an own rule.
/// Returns what was chosen now.
pub fn shift_choice(ui: &mut Ui, now: Option<i32>, rest: Option<&str>) -> Option<Option<i32>> {
    let mut chosen = None;
    egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
        let first = rest.map(|name| (None, name.to_string()));
        for (minutes, name) in first.into_iter().chain([(Some(0), shift_name(0))]).chain(shifts().map(|m| (Some(m), shift_name(m)))) {
            if ui.selectable_label(minutes == now, name).clicked() {
                chosen = Some(minutes);
                ui.close();
            }
        }
    });
    chosen
}

fn day(at: i64, time: i64) -> String {
    when(at, if when(at, "%F") == when(time, "%F") { "%H:%M" } else { "%a %d %b %H:%M" })
}

impl App {
    pub(crate) fn ask(&mut self, ask: Ask) {
        let known = matches!(ask, Ask::Sync(_)) && self.sync.on() && self.sync.logins();
        let mut dialog = Dialog::new(ask);
        dialog.logins |= known;
        self.asking = Some(dialog);
    }

    /// The part of the right-click menu about a channel, and about the user's own categories.
    pub(crate) fn channel_menu(&self, ui: &mut Ui, row: Row, acts: &mut Vec<Act>) {
        if matches!(row, Row::Item(_) | Row::Show(_)) {
            let (key, title) = (self.key_of(row), self.title_of(row).to_string());
            ui.menu_button("Add to my categories", |ui| {
                for f in self.folders_in(self.section_of(row)) {
                    let mut on = self.in_folder(&f.name, &key);
                    if ui.checkbox(&mut on, &f.name).clicked() {
                        acts.push(Act::Folder(f.name.clone(), key.clone(), title.clone()));
                    }
                }
                if ui.button("New category…").clicked() {
                    acts.push(Act::Ask(Ask::Folder(Some((key.clone(), title.clone())))));
                }
            });
        }
        let Row::Item(n) = row else { return };
        if !self.playlist.item(n).is_live() {
            return;
        }
        let (key, time) = (self.key_of(row), now());
        if self.can_replay(n, time, time) {
            // In the guide it is offered with the programme already.
            if let Some(p) = self.lib.tune(&self.guide, n).on_now(time).filter(|p| !self.guide_on() && self.can_replay(n, p.start, time))
                && ui.button("Watch from the beginning").clicked()
            {
                acts.push(Act::Replay(n, p.title.into(), p.start, p.stop));
            }
            ui.menu_button("Earlier programmes", |ui| {
                let mut past: Vec<_> = self.lib.tune(&self.guide, n).upcoming(0).take_while(|p| p.start <= time).filter(|p| self.can_replay(n, p.start, time)).collect();
                past.reverse();
                if past.is_empty() {
                    ui.weak("The TV guide lists nothing.");
                }
                egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
                    for p in past.into_iter().take(150) {
                        if ui.button(format!("{}  {}", when(p.start, "%a %H:%M"), p.title)).clicked() {
                            acts.push(Act::Replay(n, p.title.into(), p.start, p.stop));
                        }
                    }
                });
            });
        }
        ui.menu_button("TV guide for this channel", |ui| {
            let now = self.guide_choice(&key);
            if ui.selectable_label(now.is_none(), "Same as playlist").clicked() {
                acts.push(Act::GuideName(key.clone(), None));
            }
            if let Some(id) = now {
                let _ = ui.selectable_label(true, id);
            }
            if ui.button("Choose it by hand…").clicked() {
                acts.push(Act::Ask(Ask::Channel(key.clone())));
            }
        });
        let group = &self.playlist.groups[self.playlist.item(n).group].name;
        ui.menu_button("Fix wrong guide times", |ui| {
            if let Some(m) = shift_choice(ui, self.shift_of(Some(&key), group), Some("Same as its category")) {
                acts.push(Act::Shift(Some(key.clone()), group.clone(), m));
            }
        });
    }

    /// The part of the right-click menu about a programme in the TV guide.
    pub(crate) fn programme_menu(&self, ui: &mut Ui, n: usize, start: i64, acts: &mut Vec<Act>) {
        let time = now();
        let Some(p) = self.lib.tune(&self.guide, n).starting(start) else { return };
        ui.weak(format!("{}  {}", when(p.start, "%H:%M"), p.title));
        self.programme_buttons(p.start, p.stop, n, time).into_iter().for_each(|(name, does)| {
            if ui.button(name).clicked() {
                acts.push(does(p.title.into()));
            }
        });
        ui.separator();
    }

    /// What can be done about a programme: it is still to come, or can be watched again.
    #[allow(clippy::type_complexity)]
    pub(crate) fn programme_buttons(&self, start: i64, stop: i64, n: usize, time: i64) -> Vec<(&'static str, Box<dyn FnOnce(String) -> Act>)> {
        if start > time {
            let on = self.reminds(&self.key_of(Row::Item(n)), start);
            let planned = self.lib.schedule.of(&self.key_of(Row::Item(n)), start);
            vec![
                (if on { "Cancel reminder" } else { "Remind me" }, Box::new(move |title| Act::Remind(n, title, start))),
                match planned {
                    Some(id) => ("Don't record", Box::new(move |_| Act::Unplan(id))),
                    None => ("Record", Box::new(move |title| Act::Plan(n, title, start, stop, false))),
                },
            ]
        } else if self.can_replay(n, start, time) {
            vec![(if stop > time { "Watch from the beginning" } else { "Watch this programme" }, Box::new(move |title| Act::Replay(n, title, start, stop)))]
        } else {
            vec![]
        }
    }

    /// Plays a programme of the past, from where it was left.
    pub(crate) fn play_past(&mut self, n: usize, title: String, start: i64, stop: i64) {
        if !self.is_open(Row::Item(n)) {
            return self.ask(Ask::Unlock(Some(Box::new(Act::Replay(n, title, start, stop)))));
        }
        let title = format!("{}: {title}", self.name_of(n));
        match self.lib.replay(n, &title, start, stop, 0) {
            Some(r) => self.play_replay(r, Start::Resume),
            None => self.status = "Your provider has no catch-up for this programme.".into(),
        }
    }

    pub(crate) fn play_replay(&mut self, r: crate::library::Replay, start: Start) {
        self.play(r.key, r.title, false, crate::vlc::Source::Link(r.url), start);
        if let Some(p) = &mut self.playing {
            p.length = r.length;
        }
    }

    // --- the dialog ---

    pub(crate) fn asking_dialog(&mut self, ctx: &egui::Context) {
        self.signing_dialog(ctx);
        let Some(mut d) = self.asking.take() else { return };
        let look = self.look;
        let (mut open, mut acts) = (true, vec![]);
        let modal = egui::Modal::new(egui::Id::unique("asking")).show(ctx, |ui| {
            ui.set_width(if matches!(d.ask, Ask::Programme(_) | Ask::Channel(_) | Ask::Follow { .. }) { 560.0 } else { 440.0 });
            ui.spacing_mut().item_spacing.y = 8.0;
            open = self.ask_in(ui, &look, &mut d, &mut acts);
        });
        if open && !modal.should_close() {
            self.asking = Some(d);
        }
        acts.into_iter().for_each(|a| self.act(a));
    }

    /// Draws the open dialog. False when it is done.
    fn ask_in(&mut self, ui: &mut Ui, look: &Look, d: &mut Dialog, acts: &mut Vec<Act>) -> bool {
        let (title, note, hint, main) = match &d.ask {
            Ask::Unlock(_) => ("Enter your PIN", "", "", "Unlock"),
            Ask::NewPin(_) => ("Choose a PIN", "4 to 8 digits, needed to open what you lock. Write it down: without it you have to delete the app's data.", "", "Save"),
            Ask::Folder(_) => ("New category", "It is added to the section you are in now. Right-click a title to add it to the category.", "Its name", "Create"),
            Ask::Rename(_) => ("Rename the category", "", "Its name", "Save"),
            Ask::Channel(_) => ("The channel's name in the TV guide", "Best matches first.", "Search by name", ""),
            Ask::Programme(_) => ("Search the TV guide", "Searches all your channels: on now, coming up and catch-up.", "Title", ""),
            Ask::Follow { .. } => ("Follow events", "Live channels with all of these words in their name are added to your favourites. To follow two teams, add each one separately.", "Such as the sport and the league, or a team", "Follow"),
            Ask::Backup => ("Save a backup", "One encrypted file with your favourites, categories, watch history and settings. It works on every device with IPanaTV. Write the password down: it can't be recovered.", "At least 8 characters, or 12 with logins", "Save as…"),
            Ask::Restore => ("Restore a backup", "Adds what is missing here. What you have watched since the backup is kept.", "Backup password", "Choose the file…"),
            Ask::Sync(_) => ("Sync password", "At least 8 characters, or 12 with logins. Use the same one on all your devices. It encrypts everything before it leaves this computer. Write it down: it can't be recovered.", "The password", "Turn it on"),
            Ask::Get => ("Your sync password", "The one that you chose for Backup and sync on your other device. Your playlist, favourites and watch history come from there.", "The password", "Get it"),
            Ask::Anew => ("New sync password", "The synced data is replaced with this computer's. Enter the new password on your other devices too, and theirs is added.", "The new password", "Start over"),
            Ask::Longer(_) => ("A longer sync password", "Logins need at least 12 characters. Four random words are a good password. Write it down, and enter it on your other devices too.", "The new password", "Change it"),
        };
        ui.label(RichText::new(title).font(bold(17.0)).color(look.text));
        if !note.is_empty() {
            ui.add(Label::new(RichText::new(note).weak()).wrap());
        }
        let hidden = matches!(d.ask, Ask::Unlock(_) | Ask::Restore);
        let field = ui.add(TextEdit::singleline(&mut d.text).password(hidden).hint_text(hint).margin(Margin::symmetric(10, 8)).desired_width(f32::INFINITY));
        if !std::mem::replace(&mut d.ready, true) {
            field.request_focus();
        }
        if field.changed() {
            d.problem.clear();
            if matches!(d.ask, Ask::Unlock(_) | Ask::NewPin(_)) {
                d.text.retain(|c| c.is_ascii_digit());
            }
        }
        if matches!(d.ask, Ask::Backup | Ask::Sync(_) | Ask::Anew | Ask::Longer(_)) && !(matches!(d.ask, Ask::Sync(_)) && self.sync.on()) && look::small_button(ui, look, "Suggest a password").clicked() {
            d.text = crate::secret::phrase();
            d.problem.clear();
        }
        if matches!(d.ask, Ask::Backup | Ask::Sync(_)) {
            ui.checkbox(&mut d.logins, "Include playlist links and logins").on_hover_text("Your other devices then get the playlists too, encrypted. Otherwise add the playlist on each device yourself. TMDB and OMDb keys are also included");
        }
        match &d.ask {
            Ask::Programme(_) => return self.found_programmes(ui, look, d, acts),
            Ask::Channel(key) => return self.guide_names_in(ui, look, key, &d.text, acts),
            _ => {}
        }
        self.follow_in(ui, look, d);
        if !d.problem.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &d.problem);
        }
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let mut open = true;
        ui.horizontal(|ui| {
            let ok = !d.text.trim().is_empty();
            if (ui.add_enabled_ui(ok, |ui| look::button(ui, look, None, main, true).clicked()).inner || ok && enter) && open {
                match self.answer(d, acts) {
                    Ok(done) => open = !done,
                    Err(e) => (d.problem, d.ready) = (e, false),
                }
            }
            open &= !look::button(ui, look, None, "Cancel", false).clicked();
        });
        open
    }

    /// Takes this along in the sync, or not any more. It may need a better password first.
    fn include(&mut self, part: Extra, on: bool) {
        if on && !self.sync.is_strong_enough() { self.ask(Ask::Longer(part)) } else { self.sync.include(part, on) }
    }

    /// Takes what was typed. True if the dialog is done.
    fn answer(&mut self, d: &mut Dialog, acts: &mut Vec<Act>) -> Result<bool, String> {
        match &mut d.ask {
            Ask::Unlock(then) => {
                if !self.lib.unlock(&d.text) {
                    d.text.clear();
                    return Err("Wrong PIN.".into());
                }
                self.arrange();
                self.keep_selection(|_| ());
                acts.extend(then.take().map(|a| *a));
            }
            Ask::NewPin(then) => {
                if !self.lib.set_pin(&d.text) {
                    return Err("The PIN needs 4 to 8 digits.".into());
                }
                acts.extend(then.take().map(|a| *a));
            }
            Ask::Folder(title) => {
                let home = title.as_ref().map_or(self.section(), |t| self.home_of(&t.0));
                if !self.add_folder(&d.text, home) {
                    return Err("Another category has that name.".into());
                }
                let name = d.text.split_whitespace().collect::<Vec<_>>().join(" ");
                if let Some((key, title)) = title.take() {
                    self.lib.toggle_in_folder(&name, &key, &title);
                }
                self.status = format!("{name} was added to the categories of {}.", home.name());
            }
            Ask::Rename(name) => {
                if d.text.trim() != name && !self.lib.rename_folder(name, &d.text) {
                    return Err("Another category has that name.".into());
                }
            }
            Ask::Follow { group, here, .. } => {
                let follow = Follow::new(&d.text, if *here { group } else { "" });
                self.lib.follow(follow.clone())?;
                self.status = format!("Following {}. See Favourites under Live.", follow.text());
                self.keep_selection(|_| ());
                self.sync.soon();
            }
            Ask::Backup => {
                let bytes = sync::backup(&self.lib, &d.text, d.logins)?;
                let Some(file) = pick(self.window, Some(&format!("IPanaTV {}.backup", when(now(), "%Y-%m-%d"))), KINDS) else { return Ok(false) };
                crate::store::write(&file, &bytes).map_err(|e| format!("Couldn't save: {e}"))?;
                self.status = "Backup saved.".into();
            }
            Ask::Restore => {
                let Some(file) = pick(self.window, None, KINDS) else { return Ok(false) };
                let bytes = crate::store::read(&file).map_err(|e| format!("The file couldn't be read: {e}"))?;
                let (change, missing) = sync::restore(&mut self.lib, &d.text, &bytes)?;
                self.status = match missing.first() {
                    Some(name) => format!("The backup has more for the playlist {name}. Add that playlist, then restore again."),
                    None if change.any() => "Backup restored.".into(),
                    None => "Nothing to restore: you already have everything in this backup.".into(),
                };
                self.take_change(change);
                self.sync.soon();
            }
            Ask::Sync(_) if d.logins && !self.sync.on() && sync::will_do(&d.text, true).is_err() => {
                return Err(format!("With logins, a password needs at least {} characters, not all alike. If your other devices already use this one, untick the logins for now.", sync::LONG));
            }
            Ask::Sync(place) => self.sync.turn_on(&mut self.lib, place.clone(), &d.text, d.logins)?,
            Ask::Get => {
                match self.sync.get(&mut self.lib, &d.text, false) {
                    Err(e) if e == sync::NOT_ALONG => {
                        self.sync.stop_looking();
                        self.status = format!("{e}.");
                        return Ok(true);
                    }
                    done => done?,
                }
                self.dress();
                self.activate("", false);
                self.status = "Your playlist is here. What you watch is now shared with your other devices.".into();
            }
            Ask::Anew => self.sync.begin_anew(&d.text)?,
            Ask::Longer(part) => self.sync.include_with(*part, &d.text)?,
            Ask::Channel(_) | Ask::Programme(_) => {}
        }
        Ok(true)
    }

    /// Words to click, and what they find now.
    fn follow_in(&mut self, ui: &mut Ui, look: &Look, d: &mut Dialog) {
        let Ask::Follow { words, group, here, .. } = &mut d.ask else { return };
        if !words.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                let typed = ipanatv_core::data::words(&d.text);
                for w in words {
                    let small = w.to_lowercase();
                    let on = typed.contains(&small);
                    if look::small_button(ui, look, &format!("{}{w}", if on { "✓  " } else { "+  " })).clicked() {
                        let rest = d.text.split_whitespace().filter(|t| t.to_lowercase() != small);
                        d.text = rest.chain((!on).then_some(w.as_str())).collect::<Vec<_>>().join(" ");
                        d.problem.clear();
                        // Back to the field, for Enter.
                        d.ready = false;
                    }
                }
            });
        }
        if !group.is_empty() {
            ui.checkbox(here, format!("Only in {group}"));
        }
        let now = Follow::new(&d.text, if *here { group } else { "" });
        if !now.is_enough() {
            return drop(ui.weak("Nothing yet."));
        }
        if d.fits.0 != now {
            d.fits = (now.clone(), self.found_by(&now));
        }
        let found = &d.fits.1;
        ui.colored_label(look.text, match found.len() {
            0 => "No channels right now. New ones are added automatically.".to_string(),
            n => format!("{} now:", look::counted(n, "channel")),
        });
        for n in found.iter().take(5) {
            ui.add(Label::new(RichText::new(self.name_of(*n)).weak()).truncate());
        }
        if found.len() > 5 {
            ui.weak(format!("and {} more", look::count(found.len() - 5)));
        }
    }

    fn guide_names_in(&mut self, ui: &mut Ui, look: &Look, key: &str, text: &str, acts: &mut Vec<Act>) -> bool {
        let mut open = true;
        let names = self.find(key).map(|n| self.guide_names(&self.guide, n, text)).unwrap_or_default();
        if names.is_empty() {
            ui.weak(if self.guide.is_empty() { "There is no TV guide for this playlist yet." } else { "No channel with that name in the TV guide." });
        }
        let now = self.guide_choice(key).map(str::to_string);
        egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show_rows(ui, 32.0, names.len(), |ui, range| {
            for name in &names[range] {
                if look::entry(ui, look, name, "", now.as_ref() == Some(name), 32.0).clicked() {
                    acts.push(Act::GuideName(key.to_string(), Some(name.clone())));
                    open = false;
                }
            }
        });
        open && !look::button(ui, look, None, "Cancel", false).clicked()
    }

    fn found_programmes(&mut self, ui: &mut Ui, look: &Look, d: &mut Dialog, acts: &mut Vec<Act>) -> bool {
        let (mut open, time) = (true, now());
        let words = d.text.trim().to_string();
        if d.found.0 != words {
            let found = if words.chars().count() < 2 { vec![] } else { self.search_guide(&self.guide, &words, time, 500) };
            d.found = (words.clone(), found);
        }
        let found = &d.found.1;
        if found.is_empty() {
            ui.weak(match () {
                _ if self.guide.is_empty() => "There is no TV guide for this playlist yet.",
                _ if words.chars().count() < 2 => "",
                _ => "No programme of that name.",
            });
        }
        egui::ScrollArea::vertical().max_height(400.0).auto_shrink([false, true]).show_rows(ui, 46.0, found.len(), |ui, range| {
            for f in &found[range] {
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), egui::Sense::click());
                let on = f.start <= time && time < f.stop;
                let state = match () {
                    _ if on => "On now",
                    _ if f.start <= time => "Watch",
                    _ if self.reminds(&self.key_of(Row::Item(f.item)), f.start) => "You will be reminded",
                    _ => "Remind me",
                };
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}, {state}", f.title)));
                let p = ui.painter();
                if r.hovered() {
                    p.rect_filled(rect, 7.0, look.raised);
                }
                let taken = look::line_end(p, egui::pos2(rect.right() - 10.0, rect.top() + 15.0), state, plain(12.5), look.accent_line) + 20.0;
                look::line(p, egui::pos2(rect.left() + 10.0, rect.top() + 15.0), rect.width() - taken - 10.0, &f.title, bold(14.0), look.text);
                look::line(p, egui::pos2(rect.left() + 10.0, rect.top() + 33.0), rect.width() - 20.0, &format!("{} – {}  ·  {}", day(f.start, time), when(f.stop, "%H:%M"), self.name_of(f.item)), plain(12.5), look.muted);
                if r.clicked() {
                    acts.push(match () {
                        _ if on => Act::PlayItem(f.item, Start::Resume),
                        _ if f.start <= time => Act::Replay(f.item, f.title.clone(), f.start, f.stop),
                        _ => Act::Remind(f.item, f.title.clone(), f.start),
                    });
                    open = f.start > time;
                }
            }
        });
        if !self.settings.remind_closed() {
            ui.add(Label::new(RichText::new("Reminders only appear while the app is open. You can change that in Settings, Channels and guide.").weak()).wrap());
        }
        open && !look::button(ui, look, None, "Close", false).clicked()
    }

    /// The code for signing in at Google, while the app waits for it.
    fn signing_dialog(&mut self, ctx: &egui::Context) {
        let Some(step) = self.sync.signing() else { return };
        let look = self.look;
        if let Step::Done(_) = step {
            // Already on: it only needed a new sign-in.
            if self.getting {
                self.look_there(ctx);
            } else if !self.sync.on() {
                self.ask(Ask::Sync(Place::Drive));
            }
            return;
        }
        let modal = egui::Modal::new(egui::Id::unique("signing")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new("Sign in to Google").font(bold(17.0)).color(look.text));
            match &step {
                Step::Asking => drop(ui.weak("Getting a code from Google…")),
                Step::Failed(e) => drop(ui.colored_label(ui.visuals().error_fg_color, e)),
                Step::Code { code, page, link } => {
                    ui.add(Label::new("Sign in on Google's page, and paste this code there. It is copied when you open the page.").wrap());
                    if look::button(ui, &look, None, "Open Google's page", true).clicked() {
                        ui.ctx().copy_text(code.clone());
                        ui.ctx().open_url(egui::OpenUrl::new_tab(link));
                    }
                    ui.add(Label::new("Or open it on another device:").wrap());
                    ui.add(Label::new(RichText::new(page).color(look.accent_line)).selectable(true));
                    ui.add(Label::new(RichText::new(code).font(bold(26.0)).color(look.text)).selectable(true));
                    if look::small_button(ui, &look, "Copy the code").clicked() {
                        ui.ctx().copy_text(code.clone());
                    }
                    ui.add(Label::new(RichText::new("IPanaTV only sees its own encrypted files in your Google Drive. Your sign-in stays on this computer.").weak()).wrap());
                }
                Step::Done(_) => {}
            }
            look::button(ui, &look, None, "Cancel", false).clicked()
        });
        if modal.inner || modal.should_close() {
            self.sync.stop_signing();
            self.getting = false;
        }
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    /// Gets the playlists from what the user's other devices share, for one without any.
    pub(crate) fn get_shared(&mut self, ctx: &egui::Context) {
        if self.sync.signed_in() {
            return self.look_there(ctx);
        }
        self.getting = true;
        let ctx = ctx.clone();
        self.sync.sign_in(move || ctx.request_repaint());
    }
    fn look_there(&mut self, ctx: &egui::Context) {
        self.getting = false;
        self.status = "Looking for your playlist…".into();
        let ctx = ctx.clone();
        self.sync.look(move || ctx.request_repaint());
    }

    // --- what comes by itself ---

    /// Shares with the other devices when it is time, and takes in what they did.
    pub(crate) fn keep_in_step(&mut self) {
        match self.sync.looked() {
            Some(Ok(())) => {
                self.status.clear();
                self.ask(Ask::Get);
            }
            Some(Err(e)) => self.status = format!("{e}."),
            None => {}
        }
        let change = self.sync.take(&mut self.lib);
        if let Some(told) = self.sync.told() {
            self.status = format!("{told}.");
        }
        self.take_change(change);
        if self.sync.due() {
            let ctx = self.ctx.clone();
            self.sync.start(&mut self.lib, move || ctx.request_repaint());
        }
    }

    /// Something was changed from outside: shows it.
    fn take_change(&mut self, change: sync::Change) {
        if !change.any() {
            return;
        }
        if change.settings {
            self.dress();
        }
        let own = self.settings.accounts.iter().find(|a| a.id == self.account.id).cloned();
        match own {
            Some(a) => self.account = a,
            None if change.accounts => return self.activate("", false),
            None => {}
        }
        if self.playlist.len() > 0 {
            self.take_playlist(None);
        }
        if matches!(&self.view, View::Own(name) if !self.has_folder(name, self.section())) {
            self.act(Act::Show(View::All));
        }
    }

    /// Also runs while the window is hidden.
    pub(crate) fn look_for_reminder(&mut self, ctx: &egui::Context) {
        if self.reminder.is_none() {
            self.reminder = self.take_reminder(now()).map(|r| (r, Instant::now()));
            if self.reminder.is_some() {
                // It may be behind other windows.
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
            } else if let Some(start) = self.locked_reminder(now()).filter(|s| *s != self.reminder_waits) {
                self.reminder_waits = start;
                self.status = ipanatv_core::tv::LOCKED_REMINDER.into();
            }
        }
        // It counts from when it can be seen.
        if ctx.input(|i| i.viewport().minimized == Some(true)) && let Some(r) = &mut self.reminder {
            r.1 = Instant::now();
        }
        if let Some(wait) = self.until_reminder(now()) {
            ctx.request_repaint_after(Duration::from_secs(wait as u64 + 1));
        }
    }

    /// Tells about a programme that begins, until it is answered or some minutes have gone by.
    pub(crate) fn reminder_toast(&mut self, ctx: &egui::Context) {
        self.look_for_reminder(ctx);
        let Some((Reminder { key, channel, title, start }, since)) = self.reminder.clone() else { return };
        let (look, mut done) = (self.look, since.elapsed() > Duration::from_secs(300));
        let (corner, off, wide) = if self.is_mini() { (egui::Align2::LEFT_TOP, [6.0, 6.0], 210.0) } else { (egui::Align2::LEFT_BOTTOM, [84.0, -140.0], 330.0) };
        egui::Area::new(egui::Id::unique("reminder")).anchor(corner, off).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(12).show(ui, |ui| {
                ui.set_max_width(wide);
                ui.add(Label::new(RichText::new(&title).font(bold(15.0)).color(look.text)).wrap());
                ui.label(format!("{} on {channel}", if start <= now() { "Has started".to_string() } else { format!("Starts {}", when(start, "%H:%M")) }));
                ui.horizontal(|ui| {
                    if look::button(ui, &look, None, "Watch", true).clicked() {
                        done = true;
                        if let Some(n) = self.find(&key) {
                            self.act(Act::PlayItem(n, Start::Resume));
                        }
                    }
                    done |= look::button(ui, &look, None, "Dismiss", false).clicked();
                });
            });
        });
        if done {
            self.reminder = None;
        }
    }

    /// Tells of new events that are followed, beside the lists only, where it is in nobody's way.
    pub(crate) fn events_toast(&mut self, ctx: &egui::Context) {
        let Some((text, since)) = self.events.clone().filter(|_| self.reminder.is_none()) else { return };
        let (look, mut done, mut show) = (self.look, since.elapsed() > Duration::from_secs(120), false);
        egui::Area::new(egui::Id::unique("events")).anchor(egui::Align2::LEFT_BOTTOM, [84.0, -140.0]).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(12).show(ui, |ui| {
                ui.set_max_width(330.0);
                ui.add(Label::new(RichText::new(&text).color(look.text)).wrap());
                ui.horizontal(|ui| {
                    show = look::button(ui, &look, None, "Show", true).clicked();
                    done |= show | look::button(ui, &look, None, "Dismiss", false).clicked();
                });
            });
        });
        if done {
            self.events = None;
        }
        if show {
            self.act(Act::Section(crate::data::Section::Live));
            self.act(Act::Show(crate::View::Favourites));
        }
    }

    /// The number of a channel while it is typed.
    pub(crate) fn number_toast(&self, ctx: &egui::Context) {
        let Some(text) = self.typed_number() else { return };
        let look = self.look;
        egui::Area::new(egui::Id::unique("number")).anchor(egui::Align2::CENTER_TOP, [0.0, 60.0]).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(14).show(ui, |ui| ui.add(Label::new(RichText::new(text).font(bold(22.0)).color(look.text)).extend()));
        });
    }

    /// The whole window waits for the PIN.
    pub(crate) fn locked_page(&mut self, ui: &mut Ui) {
        let look = self.look;
        let mut d = self.asking.take().filter(|d| matches!(d.ask, Ask::Unlock(_))).unwrap_or_else(|| Dialog::new(Ask::Unlock(None)));
        let mut open = true;
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(look.bg)).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.3);
                ui.set_width(280.0);
                ui.label(RichText::new("IPanaTV is locked").font(bold(20.0)).color(look.text));
                ui.add_space(8.0);
                let field = ui.add(TextEdit::singleline(&mut d.text).password(true).hint_text("Your PIN").margin(Margin::symmetric(10, 8)).desired_width(f32::INFINITY));
                d.text.retain(|c| c.is_ascii_digit());
                if !std::mem::replace(&mut d.ready, true) {
                    field.request_focus();
                }
                if !d.problem.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &d.problem);
                }
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if look::button(ui, &look, None, "Unlock", true).clicked() || enter {
                    match self.answer(&mut d, &mut vec![]) {
                        Ok(_) => open = false,
                        Err(e) => (d.problem, d.ready) = (e, false),
                    }
                }
            });
        });
        self.asking = open.then_some(d);
    }

    // --- pages of the settings ---

    pub(crate) fn channels_page(&mut self, ui: &mut Ui) {
        let look = self.look;
        crate::settings::title(ui, &look, "Names and categories");
        ui.checkbox(&mut self.settings.tidy_names, "Short channel names");
        crate::settings::note(ui, "Hides extras such as the country and HD.");
        ui.checkbox(&mut self.settings.hide_new, "Hide new categories");
        crate::settings::note(ui, "Categories your provider adds stay hidden until you show them with Edit.");
        ui.checkbox(&mut self.settings.tell_events, "Notify me about new followed events");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("When reminders come");
            egui::ComboBox::from_id_salt("reminders").width(170.0).selected_text(early_name(self.settings.remind_early)).show_ui(ui, |ui| {
                for m in EARLY {
                    ui.selectable_value(&mut self.settings.remind_early, m, early_name(m));
                }
            });
        });
        let mut closed = self.settings.remind_closed();
        if ui.checkbox(&mut closed, "Reminders when closed").on_hover_text("Wakes the computer if it sleeps, and opens IPanaTV before the programme starts").changed() {
            self.settings.remind_closed = Some(closed);
        }
        crate::settings::note(ui, "Shows a short note when your provider adds one. Never over the video.");
        ui.checkbox(&mut self.settings.numbers, "Channel numbers");
        crate::settings::note(ui, "Shown in the TV guide. Type a number to go to that channel.");
        ui.checkbox(&mut self.settings.recent, "Show recent channels");
        crate::settings::note(ui, "Adds the channels you watched last above the categories.");
        if look::small_button(ui, &look, "New category…").clicked() {
            self.ask(Ask::Folder(None));
        }
        crate::settings::title(ui, &look, "Fix wrong guide times");
        ui.horizontal(|ui| {
            ui.label("All channels");
            let now = self.settings.guide_shift;
            egui::ComboBox::from_id_salt("shift").width(170.0).height(360.0).selected_text(shift_name(now)).show_ui(ui, |ui| {
                if let Some(Some(m)) = shift_choice(ui, Some(now), None) {
                    self.settings.guide_shift = m;
                }
            });
        });
        crate::settings::note(ui, "If programmes are shown too early or too late. Right-click a channel or a category to fix only that one.");
        let (channels, groups) = self.picks.0.get(&self.account.id).map_or((0, 0), |p| (p.shifts.len(), p.group_shifts.len()));
        if channels + groups > 0 {
            ui.horizontal(|ui| {
                ui.weak(format!("Fixed separately: {}, {}.", look::counted(channels, "channel"), if groups == 1 { "1 category".into() } else { format!("{groups} categories") }));
                if look::small_button(ui, &look, "Remove these").clicked() {
                    let p = self.own_picks();
                    p.shifts.clear();
                    p.group_shifts.clear();
                    self.save_picks();
                }
            });
        }
        crate::settings::title(ui, &look, "Search");
        if look::small_button(ui, &look, "Search the TV guide…").clicked() {
            self.ask(Ask::Programme(String::new()));
        }
    }

    pub(crate) fn privacy_page(&mut self, ui: &mut Ui) {
        let look = self.look;
        crate::settings::title(ui, &look, "Private mode");
        ui.checkbox(&mut self.lib.private, "Don't save what I watch");
        crate::settings::note(ui, "What you watch is not saved in your history, until you turn this off or close the app.");
        crate::settings::title(ui, &look, "PIN");
        let has = self.has_pin();
        // Whoever does not know it must not get past it here.
        let known = !has || self.unlocked;
        ui.horizontal(|ui| {
            if !has && look::small_button(ui, &look, "Choose a PIN…").clicked() {
                self.ask(Ask::NewPin(None));
            }
            if !known && look::small_button(ui, &look, "Enter the PIN to change this…").clicked() {
                self.ask(Ask::Unlock(None));
            }
            if has && known {
                if look::small_button(ui, &look, "Change PIN…").clicked() {
                    self.ask(Ask::NewPin(None));
                }
                if look::small_button(ui, &look, "Remove PIN").clicked() {
                    self.lib.set_pin("");
                }
                if look::small_button(ui, &look, "Lock now").clicked() {
                    self.act(Act::LockNow);
                }
            }
        });
        if has {
            let mut all = self.settings.lock_app;
            if ui.add_enabled(known, egui::Checkbox::new(&mut all, "Ask for PIN at start")).changed() {
                self.settings.lock_app = all;
            }
        }
        crate::settings::note(ui, "Right-click a category to lock it. Its titles are hidden everywhere until the PIN is entered.");
        crate::settings::more(ui, "The PIN keeps other people at this computer out, but it doesn't stop someone who knows computers well.");
    }

    pub(crate) fn devices_page(&mut self, ui: &mut Ui) {
        let look = self.look;
        crate::settings::title(ui, &look, "Sync and backup");
        if self.sync.on() {
            let place = match self.sync.place() {
                Place::Folder(f) => format!("Folder {}", f.display()),
                _ => "Google Drive".into(),
            };
            ui.add(Label::new(format!("{place}. {}.", self.sync.status())).wrap());
            for s in self.sync.strangers(&self.lib).to_vec() {
                ui.add(Label::new(RichText::new(format!("{}.", s.text())).color(look.accent_line)).wrap());
                if look::small_button(ui, &look, "Same playlist: join them").on_hover_text("Joins their watch history and favourites. This can't be undone").clicked() {
                    let change = self.sync.is_the_same(&mut self.lib, &s.who);
                    self.take_change(change);
                }
                ui.add_space(4.0);
            }
            let mut logins = self.sync.logins();
            if ui.checkbox(&mut logins, "Include playlist links and logins").on_hover_text("TMDB and OMDb keys are also included").changed() {
                self.include(Extra::Logins, logins);
            }
            let mut share = self.sync.shares_folder();
            if (share || !self.settings.share_folder.is_empty()) && ui.checkbox(&mut share, "Include my network folder").on_hover_text("Your other devices get the folder with its login, and find the recordings in it").changed() {
                self.include(Extra::Folder, share);
            }
            let mut key = self.sync.shares_tv_key();
            if self.sync.has_tv_key() && ui.checkbox(&mut key, "Include the TV key in your sync").on_hover_text("The key that updates your Samsung TVs, so that your other devices can do it too").changed() {
                self.include(Extra::TvKey, key);
            }
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled_ui(!self.sync.busy(), |ui| look::small_button(ui, &look, "Sync now")).inner.clicked() {
                    let ctx = self.ctx.clone();
                    self.sync.start(&mut self.lib, move || ctx.request_repaint());
                }
                if self.sync.problem() == drive::SIGN_IN && look::small_button(ui, &look, "Sign in again…").clicked() {
                    let ctx = self.ctx.clone();
                    self.sync.sign_in(move || ctx.request_repaint());
                }
                if look::small_button(ui, &look, "Enter the password again…").clicked() {
                    self.ask(Ask::Sync(self.sync.place().clone()));
                }
                if look::small_button(ui, &look, "Forgot password…").clicked() {
                    self.ask(Ask::Anew);
                }
                if look::small_button(ui, &look, "Turn off here").on_hover_text("Your other devices keep syncing").clicked() {
                    self.sync.turn_off(&mut self.lib);
                }
            });
            let earlier = self.sync.earlier();
            if !earlier.is_empty() {
                let slot = egui::Id::unique("restore point");
                let chosen: String = ui.data(|d| d.get_temp(slot)).unwrap_or_default();
                crate::settings::title(ui, &look, "Restore points");
                ui.horizontal_wrapped(|ui| {
                    for (name, id) in &earlier {
                        if look::small_button(ui, &look, name).clicked() {
                            ui.data_mut(|d| d.insert_temp(slot, id.clone()));
                        }
                    }
                });
                if let Some((name, id)) = earlier.iter().find(|e| e.1 == chosen) {
                    ui.add(Label::new(RichText::new(format!("{name}, on all your devices:")).color(look.accent_line)).wrap());
                    ui.horizontal_wrapped(|ui| {
                        let missing = look::small_button(ui, &look, "Restore only what is missing").on_hover_text("Deleted things come back. What you have watched since then is kept").clicked();
                        let exact = look::small_button(ui, &look, "Restore everything to that day").on_hover_text("Also your watch history, favourites, categories and settings. The current state is saved first, so you can undo it").clicked();
                        if missing || exact {
                            let ctx = self.ctx.clone();
                            self.sync.go_back(&mut self.lib, id, exact, move || ctx.request_repaint());
                        }
                        if missing || exact || look::small_button(ui, &look, "Cancel").clicked() {
                            ui.data_mut(|d| d.insert_temp(slot, String::new()));
                        }
                    });
                }
            }
        } else {
            if self.sync.signed_in() {
                ui.add(Label::new(RichText::new("One step left: press “Google Drive…” and enter your sync password.").color(look.accent_line)).wrap());
            }
            ui.horizontal(|ui| {
                if look::small_button(ui, &look, "Synced folder…").clicked()
                    && let Some(folder) = pick_folder(self.window, "Choose a folder that OneDrive, Syncthing or similar keeps in sync")
                {
                    self.ask(Ask::Sync(Place::Folder(folder)));
                }
                if drive::possible() && look::small_button(ui, &look, "Google Drive…").clicked() {
                    if self.sync.signed_in() {
                        self.ask(Ask::Sync(Place::Drive));
                    } else {
                        let ctx = self.ctx.clone();
                        self.sync.sign_in(move || ctx.request_repaint());
                    }
                }
            });
        }
        crate::settings::note(ui, "Shares your watch history, favourites, categories and most settings between your devices, encrypted with your password.");
        crate::settings::more(ui, "Use the same password on all devices, and the same Google account or synced folder (such as OneDrive or Syncthing). Devices also work offline and catch up later. It is a backup too: you can restore any of the last seven days you used the app, and each of the last months.");
        crate::settings::title(ui, &look, "Backup file");
        ui.horizontal(|ui| {
            if look::small_button(ui, &look, "Save a backup…").clicked() {
                self.ask(Ask::Backup);
            }
            if look::small_button(ui, &look, "Restore a backup…").clicked() {
                self.ask(Ask::Restore);
            }
        });
        crate::settings::note(ui, "Saves the same things in one encrypted file.");
    }
}
