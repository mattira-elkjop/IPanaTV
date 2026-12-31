//! What the chosen title is about, beside the list: a channel's programmes, a film, a series or an
//! episode, and what can be done with it.
use crate::icons::Icon;
use crate::info::{Info, number};
use crate::look::{self, bold, plain};
use crate::player_page::Start;
use crate::store::Watched;
use crate::{Act, App, Row, View, browse, data, media, now, shows, watched_text, when};
use eframe::egui::{self, Label, Margin, RichText, Sense, Ui, pos2, vec2};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// So long a title must stay chosen before the provider is asked about it.
const REST: Duration = Duration::from_millis(400);

impl App {
    /// What is known about a film or series, without asking anyone.
    pub(crate) fn info_of(&mut self, row: Row) -> Option<Arc<Info>> {
        let row = match row {
            Row::Item(n) => self.playlist.show_of(n).map_or(row, Row::Show),
            row => row,
        };
        let key = self.info_key(row);
        let ask = if self.infos.knows(&key) { None } else { self.ask_of(row) };
        self.infos.saved(&self.lib.account, &key, || ask)
    }

    /// Asks the provider about the chosen title, once the user has stayed on it for a moment.
    fn rest_on(&mut self, row: Row) {
        if !self.settings.descriptions {
            return;
        }
        let row = match row {
            Row::Item(n) => self.playlist.show_of(n).map_or(row, Row::Show),
            row => row,
        };
        let key = self.info_key(row);
        if self.rested.0 != key {
            self.rested = (key, Instant::now());
        }
        match REST.checked_sub(self.rested.1.elapsed()) {
            Some(left) if !left.is_zero() => self.ctx.request_repaint_after(left),
            _ => {
                if let Some(ask) = self.ask_of(row) {
                    let find = self.lib.settings.find_covers.then_some(self.lib.settings.tmdb_key.trim());
                    self.infos.rest_on(&self.lib.account, ask, self.playing.is_some(), find);
                }
            }
        }
    }

    /// Age ratings and scores, for the line below the title. They are asked for once the user has stayed
    /// on it for a moment, and once the provider has told which title it is.
    fn rated(&mut self, row: Row, info: Option<&Info>) -> String {
        let look = self.lib.look();
        if !look.ages && !look.scores {
            return String::new();
        }
        let empty = Info::default();
        let Some((ask, place)) = self.lib.rating_of(row, info.unwrap_or(&empty)) else { return String::new() };
        let asks = self.settings.descriptions && self.account.status_link().is_some();
        let told = info.is_some() || !asks || self.rested.1.elapsed() > Duration::from_secs(4);
        // A series that was just chosen counts from when it was. Without descriptions nothing notes that.
        let key = self.info_key(match row {
            Row::Item(n) => self.playlist.show_of(n).map_or(row, Row::Show),
            row => row,
        });
        if self.rested.0 != key {
            self.rested = (key, Instant::now());
        }
        let rested = self.rested.1.elapsed() >= REST;
        let (found, waits) = self.ratings.get(&ask, &look, rested && told);
        if !waits && !(rested && told) {
            self.ctx.request_repaint_after(REST);
        }
        let (found, own) = (found.unwrap_or_default(), info.map_or("", |i| &i.age));
        let mut facts = found.facts(&look, self.lib.region(), place, own);
        // Not for what is only passed over.
        if rested {
            facts.extend(found.sought(&look, place, own, waits || !told));
        }
        facts.join("  ·  ")
    }

    pub(crate) fn about(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let look = self.look;
        let row = self.selected.and_then(|r| Some(self.item_at(r).map_or(*self.rows.get(r)?, Row::Item))).filter(|r| !r.is_heading());
        // With nothing chosen it is about what is playing.
        let row = row.or_else(|| self.playing_item().map(Row::Item));
        // An opened series tells about itself until an episode is chosen.
        let row = match self.view {
            View::Show(n) if !self.picked && self.playing.is_none() => Some(Row::Show(n)),
            _ => row,
        };
        let frame = egui::Frame::NONE.inner_margin(Margin { left: 16, right: 10, top: 12, bottom: 4 });
        frame.show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            let Some(row) = row else {
                ui.weak(match &self.view {
                    _ if self.settings.accounts.is_empty() || self.page.is_some() => "",
                    _ => "Choose a title to see its description. Double-click to play it.",
                });
                ui.allocate_space(ui.available_size());
                return;
            };
            let id = egui::Id::unique("about").with(self.key_of(row));
            egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
                ui.set_max_width(ui.available_width() - 6.0);
                match row {
                    Row::Show(n) => self.about_show(ui, n, acts),
                    Row::Item(n) if self.playlist.item(n).is_live() => self.about_channel(ui, n, acts),
                    Row::Item(n) => self.about_film(ui, n, acts),
                    _ => {
                        ui.add(Label::new(RichText::new(self.title_of(row)).font(bold(18.0)).color(look.text)).wrap());
                        let at = self.selected.unwrap_or(0);
                        if let Some(p) = self.plan_of(row) {
                            return self.about_plan(ui, p, acts);
                        }
                        if let Some(r) = self.recording_of(row) {
                            return self.about_recording(ui, &r, acts);
                        }
                        match self.replay_key(&self.key_of(row), "", 0) {
                            _ if matches!(row, Row::File(_)) => self.buttons(ui, row, acts),
                            // A programme that the provider has kept.
                            Some(_) if self.playing.as_ref().is_some_and(|p| p.key == self.key_of(row)) => {}
                            Some(_) => {
                                let resume = self.history.get(&self.key_of(row)).and_then(Watched::resume);
                                ui.horizontal_wrapped(|ui| {
                                    let text = resume.map_or("Play".to_string(), |ms| format!("Resume at {}", data::clock(ms)));
                                    if look::button(ui, &look, Some(Icon::Play), &text, true).clicked() {
                                        acts.push(Act::Play { row: at, start: Start::Resume });
                                    }
                                    if resume.is_some() && look::button(ui, &look, None, "Start over", false).clicked() {
                                        acts.push(Act::Play { row: at, start: Start::Beginning });
                                    }
                                });
                            }
                            None if ipanatv_core::past::read_key(&self.key_of(row)).is_some() => drop(ui.weak("This programme is no longer available.")),
                            None => drop(ui.weak("This title is no longer in your playlist.")),
                        }
                    }
                }
            });
        });
    }

    /// The place in the playlist of what is playing. Looked up once per title.
    pub(crate) fn playing_item(&mut self) -> Option<usize> {
        let key = &self.playing.as_ref()?.key;
        if self.here.0 != *key {
            self.here = (key.clone(), self.find(key));
        }
        self.here.1.filter(|n| *n < self.playlist.len())
    }

    fn about_channel(&mut self, ui: &mut Ui, n: usize, acts: &mut Vec<Act>) {
        let look = self.look;
        let time = now();
        let i = self.playlist.item(n);
        let (tuned, title, logo) = (self.lib.tune(&self.guide, n), self.name_of(n), i.logo.to_string());
        let id = tuned.id.clone();
        let start = self.programme.as_ref().filter(|p| p.0 == id).map(|p| p.1);
        // The channel, and then the programme that is chosen or on.
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
        let at = egui::Rect::from_min_size(rect.min, vec2(50.0, 34.0));
        self.images.paint(ui, &look, at, &logo, &title, || None);
        look::line(ui.painter(), pos2(at.right() + 12.0, rect.center().y), rect.right() - at.right() - 12.0, &title, bold(16.0), look.text);
        let shown = start.and_then(|s| tuned.starting(s)).or_else(|| tuned.on_now(time));
        let (mut from, listed) = (time, shown.is_some());
        if let Some(p) = shown {
            from = p.stop;
            let live = p.start <= time && time < p.stop;
            let text = self.texts.get(&self.guide, p.text);
            ui.add_space(2.0);
            ui.add(Label::new(RichText::new(p.title).font(bold(18.0)).color(look.text)).wrap());
            let day = if when(p.start, "%F") == when(time, "%F") { String::new() } else { when(p.start, "%A ") };
            let state = if live { format!("  ·  {}", browse::left((p.stop - time) * 1000)) } else { format!("  ·  {}", browse::length((p.stop - p.start) as u32)) };
            ui.weak(format!("{day}{} – {}{state}", when(p.start, "%H:%M"), when(p.stop, "%H:%M")));
            if live {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
                look::progress(ui.painter(), rect, p.part(time), look.accent_line, look.line);
            }
            if let Some(text) = text {
                ui.add_space(2.0);
                ui.add(Label::new(RichText::new(&*text).color(look.text)).wrap());
            }
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                for (name, does) in self.programme_buttons(p.start, p.stop, n, time) {
                    if look::small_button(ui, &look, name).clicked() {
                        acts.push(does(p.title.into()));
                    }
                }
            });
        }
        ui.add_space(4.0);
        self.buttons(ui, Row::Item(n), acts);
        self.choices(ui, n, acts);
        ui.add_space(6.0);
        // Only what fits a day or two, so that a long guide costs nothing.
        let next: Vec<(i64, String)> = self.lib.tune(&self.guide, n).upcoming(from).filter(|p| p.start >= from).take(40).map(|p| (p.start, p.title.to_string())).collect();
        if next.is_empty() {
            if !listed {
                ui.weak(if self.guide.is_empty() { "There is no TV guide for this playlist yet." } else { "The TV guide lists nothing for this channel." });
            }
            return;
        }
        ui.label(RichText::new("Next").font(bold(13.5)).color(look.muted));
        ui.spacing_mut().item_spacing.y = 0.0;
        for (at, title) in next {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &title));
            if !ui.is_rect_visible(rect) {
                continue;
            }
            if response.hovered() {
                ui.painter().rect_filled(rect.expand2(vec2(6.0, 0.0)), 6.0, look.raised);
            }
            let other = when(at, "%F") != when(time, "%F");
            look::line(ui.painter(), rect.left_center(), 80.0, &when(at, if other { "%a %H:%M" } else { "%H:%M" }), plain(13.0), look.muted);
            let x = rect.left() + if other { 78.0 } else { 52.0 };
            look::line(ui.painter(), pos2(x, rect.center().y), rect.right() - x, &title, plain(14.5), look.text);
            if response.clicked() {
                self.programme = Some((id.clone(), at));
            }
        }
    }

    /// The cover at the left, and lines of text beside it.
    fn cover_and(&mut self, ui: &mut Ui, row: Row, logo: &str, title: &str, lines: impl FnOnce(&mut Self, &mut Ui)) {
        let look = self.look;
        let width = (ui.available_width() * 0.3).clamp(80.0, 150.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let (rect, _) = ui.allocate_exact_size(vec2(width, width * 1.5), Sense::hover());
            let lib = &self.lib;
            self.images.paint(ui, &look, rect, logo, title, || match row {
                Row::Show(n) => crate::finder::About::show(&lib.playlist.shows[n].name),
                Row::Item(n) => crate::finder::About::of(&lib.playlist, n),
                _ => None,
            });
            ui.vertical(|ui| lines(self, ui));
        });
    }

    fn about_film(&mut self, ui: &mut Ui, n: usize, acts: &mut Vec<Act>) {
        self.rest_on(Row::Item(n));
        let look = self.look;
        let known = self.info_of(Row::Item(n));
        let rated = self.rated(Row::Item(n), known.as_deref());
        let asked = known.is_some();
        let info = known.unwrap_or_default();
        let i = self.playlist.item(n);
        let (title, logo, group) = (i.title.to_string(), i.logo.to_string(), self.playlist.groups[i.group].name.clone());
        let key = self.key_of(Row::Item(n));
        let past = self.history.get(&key).cloned();
        let show = self.playlist.show_of(n);
        let episode = number(&key).and_then(|id| info.episodes.get(&id)).cloned().unwrap_or_default();
        // An episode is named after itself, below the name of its series.
        let place = show.and_then(|_| self.playlist.place(n)).filter(|p| p.number != shows::WHOLE);
        let (name, above) = match (show, &place) {
            (Some(s), Some(p)) => {
                let own = if episode.name.is_empty() { shows::episode_name(&title) } else { &episode.name };
                let number = shows::place_text(p.season, p.number);
                let show = &self.playlist.shows[s].name;
                if own.is_empty() { (number, Some(show.clone())) } else { (own.to_string(), Some(format!("{show}  ·  {number}"))) }
            }
            _ => (order_name(&title), None),
        };
        let long = past.as_ref().map(|e| (e.length / 1000) as u32).filter(|s| *s > 0).unwrap_or(if show.is_some() { episode.length } else { info.length });
        let year = crate::order::year(&title).map(|y| y.to_string()).unwrap_or(info.year.clone());
        let mut facts = vec![year, rated, info.genre.clone(), if long > 0 { browse::length(long) } else { String::new() }, data::quality(&title)];
        facts.retain(|f| !f.is_empty());
        self.cover_and(ui, Row::Item(n), &logo, &title, |app, ui| {
            if let Some(above) = above {
                ui.add(Label::new(RichText::new(above).color(look.muted)).wrap());
            }
            ui.add(Label::new(RichText::new(name).font(bold(18.0)).color(look.text)).wrap());
            if !facts.is_empty() {
                ui.add(Label::new(RichText::new(facts.join("  ·  ")).color(look.muted)).wrap());
            }
            if let Some(e) = &past {
                ui.add(Label::new(RichText::new(format!("{}, {}", watched_text(e), when(e.last, "%a %d %b %Y"))).color(look.muted)).wrap());
                if let Some(at) = e.resume().filter(|_| e.length > 0) {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
                    look::progress(ui.painter(), rect, at as f32 / e.length as f32, look.accent_line, look.line);
                }
            }
            ui.add_space(4.0);
            app.buttons(ui, Row::Item(n), acts);
        });
        let plot = if show.is_some() && !episode.plot.is_empty() { &episode.plot } else { &info.plot };
        let waits = self.looks_for(Row::Item(n));
        self.plot(ui, plot, &info, (asked, waits), show.is_some());
        self.choices(ui, n, acts);
        ui.add_space(4.0);
        ui.weak(format!("Category: {group}"));
        added(ui, if show.is_some() { episode.added } else { info.added });
    }

    /// Whether its description is on its way. None while that isn't known yet.
    fn looks_for(&self, row: Row) -> Option<bool> {
        let row = match row {
            Row::Item(n) => self.playlist.show_of(n).map_or(row, Row::Show),
            row => row,
        };
        (self.settings.descriptions && self.rested.1.elapsed() >= REST + Duration::from_millis(200)).then(|| self.infos.waits(&self.info_key(row)))
    }

    fn plot(&self, ui: &mut Ui, plot: &str, info: &Info, (asked, waits): (bool, Option<bool>), series: bool) {
        let look = self.look;
        ui.add_space(4.0);
        if !plot.is_empty() {
            ui.add(Label::new(RichText::new(plot).color(look.text)).wrap());
        } else if asked {
            ui.weak("No description from your provider.");
        } else if series && self.settings.descriptions && self.playing.is_some() && self.account.status_link().is_some() {
            ui.weak("The description loads when nothing is playing, to keep the stream fast.");
        } else {
            match waits {
                Some(true) => drop(ui.weak("Looking for a description…")),
                Some(false) => drop(ui.weak("No description found.")),
                None => self.ctx.request_repaint_after(REST),
            }
        }
        for (name, text) in [("Director", &info.director), ("With", &info.cast)] {
            if !text.is_empty() {
                ui.add(Label::new(RichText::new(format!("{name}: {text}")).color(look.muted)).wrap());
            }
        }
    }

    fn about_show(&mut self, ui: &mut Ui, n: usize, acts: &mut Vec<Act>) {
        self.rest_on(Row::Show(n));
        let look = self.look;
        let known = self.info_of(Row::Show(n));
        let rated = self.rated(Row::Show(n), known.as_deref());
        let asked = known.is_some();
        let info = known.unwrap_or_default();
        let (next, started) = self.next_up(n);
        let progress = self.progress(n, &self.opened_keys()).text();
        let show = &self.playlist.shows[n];
        let (name, size, group) = (show.name.clone(), show.size(), self.playlist.groups[show.group].name.clone());
        let logo = self.playlist.show_logo(n).to_string();
        let mut facts = vec![info.year.clone(), rated, info.genre.clone(), size];
        facts.retain(|f| !f.is_empty());
        self.cover_and(ui, Row::Show(n), &logo, &name, |app, ui| {
            ui.add(Label::new(RichText::new(&name).font(bold(18.0)).color(look.text)).wrap());
            ui.add(Label::new(RichText::new(facts.join("  ·  ")).color(look.muted)).wrap());
            if let Some(text) = progress.or((started > 0).then(|| "Started".into())) {
                ui.label(RichText::new(text).color(look.text));
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                // Under Continue most want to go on, and elsewhere to choose.
                let on = app.view == View::Continue && next.is_some();
                let mut episodes = |ui: &mut Ui| {
                    if look::button(ui, &look, Some(Icon::List), "Episodes", !on).on_hover_text("Enter").clicked() {
                        acts.push(Act::Open(n));
                    }
                };
                let open = matches!(app.view, View::Show(_));
                if !on && !open {
                    episodes(ui);
                }
                let mut play = false;
                if let Some(next) = next {
                    let title = app.playlist.item(next).title;
                    let text = app.playlist.place(next).map_or("Play".to_string(), |p| shows::place_text(p.season, p.number));
                    if look::button(ui, &look, Some(Icon::Play), &text, on).on_hover_text(title).clicked() {
                        play = true;
                    }
                }
                if on {
                    episodes(ui);
                }
                if let Some(next) = next.filter(|_| play) {
                    acts.push(Act::PlayItem(next, Start::Resume));
                }
                app.star(ui, Row::Show(n), acts);
            });
        });
        let waits = self.looks_for(Row::Show(n));
        self.plot(ui, &info.plot, &info, (asked, waits), true);
        ui.add_space(4.0);
        ui.weak(format!("Category: {group}"));
        added(ui, info.added);
    }

    fn star(&self, ui: &mut Ui, pick: Row, acts: &mut Vec<Act>) {
        let on = self.is_favourite(pick);
        let tip = if on { "Remove from favourites (S)" } else { "Add to favourites (S)" };
        if look::icon_button(ui, &self.look, if on { Icon::StarFull } else { Icon::Star }, tip, on, 36.0).clicked() {
            acts.push(Act::Favourite(pick));
        }
    }

    /// Play, resume, favourite, download.
    fn buttons(&mut self, ui: &mut Ui, row: Row, acts: &mut Vec<Act>) {
        let look = self.look;
        let key = self.key_of(row);
        let item = if let Row::Item(n) = row { Some(n) } else { None };
        // Among the downloads it is the file that is played.
        let file = self.view == View::Downloads;
        let play = |start| match row {
            Row::Item(n) if !file => Act::PlayItem(n, start),
            _ => Act::PlayFile(self.key_of(row)),
        };
        let film = item.is_some_and(|n| !self.playlist.item(n).is_live());
        let here = self.playing.as_ref().is_some_and(|p| p.key == key);
        let resume = self.history.get(&key).and_then(Watched::resume);
        ui.horizontal_wrapped(|ui| {
            if !here {
                let text = resume.map_or("Play".to_string(), |ms| format!("Resume at {}", data::clock(ms)));
                if look::button(ui, &look, Some(Icon::Play), &text, true).on_hover_text("Enter, or a double click").clicked() {
                    acts.push(play(Start::Resume));
                }
            }
            if resume.is_some() && item.is_some() && !file && look::button(ui, &look, None, "Start over", false).clicked() {
                acts.push(play(Start::Beginning));
            }
            // Its star is just above, below the picture.
            if let Some(n) = item.filter(|_| !here) {
                self.star(ui, Row::Item(n), acts);
            }
            let Some(n) = item.filter(|_| film) else { return };
            let saved = self.downloads.get(&key).map(|f| f.done);
            if saved.is_some() && !file && look::button(ui, &look, None, "Watch download", false).clicked() {
                acts.push(Act::PlayFile(key.clone()));
            }
            if saved != Some(true) && self.download.is_none() {
                let tip = if saved.is_some() { "Continue the download" } else { "Download" };
                if look::icon_button(ui, &look, Icon::Download, tip, false, 36.0).clicked() {
                    acts.push(Act::Download(n));
                }
            }
        });
    }

    /// Other copies of the title, and whether the connection is fast enough for it.
    fn choices(&mut self, ui: &mut Ui, n: usize, acts: &mut Vec<Act>) {
        let look = self.look;
        if self.versions.0 != Some(n) {
            self.versions = (Some(n), data::versions(&self.playlist, n));
        }
        let item = self.playlist.item(n);
        let key = data::key(&self.account.id, item.url);
        if self.versions.1.len() > 1 {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                look::label(ui, "Versions", None, 30.0);
                for v in self.versions.1.iter().take(12) {
                    let i = self.playlist.item(*v);
                    let quality = data::quality(i.title);
                    let name = if quality.is_empty() { "Standard" } else { &quality };
                    let on = self.position_of(&data::key(&self.account.id, i.url)).is_some();
                    let tip = format!("{}\n{}", i.title, self.playlist.groups[i.group].name);
                    if look::chip(ui, &look, name, on).on_hover_text(tip).clicked() && !on {
                        acts.push(Act::Version(*v));
                    }
                }
            });
        }
        if item.is_live() {
            return;
        }
        ui.add_space(4.0);
        let check = self.speed.as_ref().filter(|c| c.key == key);
        let running = self.speed.as_ref().is_some_and(|c| c.result.lock().unwrap().is_none());
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if look::chip(ui, &look, "Watch next", self.is_next(n)).on_hover_text("Adds it to Watch next until you have watched it (W)").clicked() {
                acts.push(Act::Next(n));
            }
            let free = !running && self.playing.is_none() && self.download.is_none();
            let button = ui.add_enabled_ui(free, |ui| look::small_button(ui, &look, "Check speed")).inner;
            let button = button.on_hover_text("Tests if your connection is fast enough for this title. Takes 8 seconds");
            if button.on_disabled_hover_text("Stop the video and the download first, for a correct result").clicked() {
                acts.push(Act::CheckSpeed(n));
            }
            match check.map(|c| c.result.lock().unwrap().clone()) {
                None => {}
                Some(None) => drop(ui.weak("Checking…")),
                Some(Some(Err(e))) => drop(ui.weak(format!("Couldn't check: {e}."))),
                Some(Some(Ok(s))) => {
                    let watched = self.history.get(&key).map_or(0, |e| e.length);
                    let length = if let media::Length::Ms(ms) = s.length { ms } else { watched };
                    ui.label(media::verdict(s.rate, s.size, length));
                    if s.length == media::Length::AtEnd {
                        ui.label("This file can only be watched when the download is complete.");
                    }
                    if s.rate < media::needed(s.size, length) * 1.3 && ui.add_enabled_ui(free, |ui| look::small_button(ui, &look, "Download and play when ready")).inner.clicked() {
                        acts.push(Act::DownloadAndPlay(n));
                    }
                }
            }
        });
    }
}

/// When the provider added a title, if it tells that.
fn added(ui: &mut Ui, time: i64) {
    let day = crate::library::added(time);
    if !day.is_empty() {
        ui.weak(format!("Added: {day}"));
    }
}

/// The name of a film without its year, which is told below it.
fn order_name(title: &str) -> String {
    crate::order::year(title).map_or(title, |y| data::without_year(title, y)).to_string()
}
