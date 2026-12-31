//! Recording a channel: the menu, the running one, the list of recordings, and the questions before one
//! would be disturbed. The core does the recording itself.
use crate::look::{self, bold};
use crate::player_page::Start;
use crate::store::Watched;
use crate::vlc::{Source, State};
use crate::{Act, App, Row, View, browse, data, when};
use eframe::egui::{self, Label, RichText, Ui, ViewportCommand};
use ipanatv_core::recorder::{self, How, Order, Recording};
use ipanatv_core::rewind::Rewind;
use ipanatv_core::tv::status_of;
use ipanatv_core::{place, share};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Something that has to wait for an answer.
pub enum Question {
    /// Playing this could end the recording.
    Play { key: String, title: String, live: bool, source: Source, start: Start },
    /// Recording this ends what plays.
    Record(Order),
    Delete(String, String),
    Close,
}

#[derive(Default)]
pub struct Recordings {
    question: Option<Question>,
    /// Waits until the player has let go of the connection, but not for ever.
    order: Option<(Order, Instant)>,
    /// The user wants to close the app although something is being recorded.
    closing: bool,
}

/// What a menu about recording offers. The times are when it ends, or 0.
type Ends = Vec<(String, i64, String)>;

impl App {
    pub(crate) fn record_folder(&self) -> PathBuf {
        self.lib.record_folder(&self.usual_folder())
    }
    /// Where they go if the user has chosen nothing.
    pub(crate) fn usual_folder(&self) -> PathBuf {
        let videos = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Videos");
        std::env::var_os("IPANATV_DATA").map(PathBuf::from).unwrap_or(videos).join("IPanaTV")
    }

    /// Something waits for the user, and the rest of the window for that.
    pub(crate) fn has_question(&self) -> bool {
        self.recordings.question.is_some() || self.has_plan_question()
    }

    /// Call it once per frame.
    pub(crate) fn follow_recording(&mut self, ctx: &egui::Context) {
        if let Some((_, since)) = &self.recordings.order {
            let free = self.recordings.order.as_ref().is_some_and(|o| Rewind::the().holds(&o.0.channel)) || self.player.as_ref().is_none_or(|p| p.status().state == State::Idle) && (self.download.is_none() || self.account.connections > 1);
            if free || since.elapsed() > Duration::from_secs(4) {
                let (order, _) = self.recordings.order.take().unwrap();
                let (name, channel) = (order.name.clone(), order.channel.clone());
                let wake = { let ctx = ctx.clone(); move || ctx.request_repaint() };
                self.status = self.lib.recorder.start(order, wake).map_or_else(|e| format!("{e}."), |_| format!("Recording {name}."));
                if self.playing.as_ref().is_some_and(|p| p.key == channel) && !Rewind::the().holds(&channel) {
                    self.open();
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
        if let Some(news) = self.lib.recorder.take_news() {
            self.status = news;
        }
        if self.lib.recorder.take_changed() && self.view == View::Recordings {
            let key = self.selected.and_then(|r| self.rows.get(r)).map(|r| self.key_of(*r));
            self.update_rows();
            self.selected = key.and_then(|k| self.rows.iter().position(|r| self.key_of(*r) == k));
        }
        let running = self.lib.recorder.running().is_some();
        if running {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        if running && !self.recordings.closing && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            // An update must not try it again by itself.
            self.updates.now = false;
            if self.fullscreen() {
                self.set_fullscreen(false);
            }
            self.recordings.question = Some(Question::Close);
        }
    }

    pub(crate) fn record(&mut self, n: usize, title: &str, until: i64) {
        if let Some((r, _)) = self.lib.recorder.running() {
            self.status = format!("One at a time: {} is being recorded.", r.name);
            return;
        }
        if self.recordings.order.is_some() {
            return;
        }
        let order = self.lib.record_order(n, title, until, &self.usual_folder());
        if self.playing.as_ref().is_some_and(|p| self.lib.is_disturbed(&p.key, &order.channel)) {
            if self.fullscreen() {
                self.set_fullscreen(false);
            }
            self.recordings.question = Some(Question::Record(order));
        } else {
            self.begin_recording(order);
        }
    }

    /// Many providers allow one connection, so what plays lets go of its own first. The channel that is
    /// recorded comes from the recording then.
    fn begin_recording(&mut self, order: Order) {
        if self.lib.settings.active == order.account {
            if let Some(check) = &self.speed {
                check.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            if Rewind::the().holds(&order.channel) {
                // What is kept of it lets go of the connection by itself.
            } else if self.playing.as_ref().is_some_and(|p| p.key == order.channel) {
                self.send_stop();
            } else if self.playing.as_ref().is_some_and(|p| self.lib.is_disturbed(&p.key, &order.channel)) {
                self.close_player();
            }
            if let Some(d) = self.download.as_ref().filter(|_| self.account.connections < 2) {
                d.stop();
            }
        }
        self.recordings.order = Some((order, Instant::now()));
        self.ctx.request_repaint();
    }

    pub(crate) fn stop_recording(&mut self) {
        self.lib.stop_recording();
        self.lib.recorder.await_end(Duration::from_secs(2));
    }

    /// True if playing this has to wait for the user's answer.
    pub(crate) fn asks_before(&mut self, key: &str, title: &str, live: bool, source: &Source, start: Start) -> bool {
        if matches!(source, Source::File(_)) || !self.lib.disturbs(key) {
            return false;
        }
        if self.fullscreen() {
            self.set_fullscreen(false);
        }
        self.recordings.question = Some(Question::Play { key: key.into(), title: title.into(), live, source: source.clone(), start });
        true
    }

    /// A file of its own, or the way to several of them, or to one that still grows, as one that stays as it is.
    pub(crate) fn recording_source(&self, key: &str) -> Option<Source> {
        self.recording_now(key).map(|(source, _)| source)
    }

    /// Also how many bytes it has.
    pub(crate) fn recording_now(&self, key: &str) -> Option<(Source, u64)> {
        let recorder = &self.lib.recorder;
        let (address, size) = recorder.address_now(key)?;
        let grows = recorder.running().is_some_and(|(r, _)| r.key == key);
        Some(match recorder.get(key)?.one_file() {
            Some(one) if !grows => (Source::File(one), size),
            _ => (Source::Link(address), size),
        })
    }

    pub(crate) fn play_recording(&mut self, key: String, start: Start) {
        let found = self.lib.recorder.get(&key).zip(self.recording_source(&key));
        let Some((r, source)) = found else {
            self.status = "That recording can't be reached. Is its drive connected, or its device in the network on?".into();
            return;
        };
        self.play(key.clone(), r.title, false, source, start);
        if let Some(p) = &mut self.playing {
            p.length = self.lib.recorder.length(&key);
        }
    }

    /// The entries of the menu for a channel.
    pub(crate) fn record_menu(&self, ui: &mut Ui, n: usize, acts: &mut Vec<Act>) {
        let records = self.lib.recorder.records(&self.key_of(Row::Item(n)));
        if records && ui.button("Stop recording").clicked() {
            acts.push(Act::StopRecording);
        }
        ui.menu_button(if records { "Record until…" } else { "Record" }, |ui| self.record_ends(ui, n, records, acts));
    }

    fn record_ends(&self, ui: &mut Ui, n: usize, records: bool, acts: &mut Vec<Act>) {
        let ends: Ends = self.lib.record_ends(&self.guide, n);
        for (name, until, title) in ends {
            if ui.button(name).clicked() {
                acts.push(if records { Act::RecordUntil(until) } else { Act::Record(n, title, until) });
                ui.close();
            }
        }
        if !records && ui.button("At another time…").clicked() {
            acts.push(Act::PlanTime(n));
            ui.close();
        }
    }

    /// What the button in the player opens.
    pub(crate) fn record_popup(&self, ui: &mut Ui, n: usize, acts: &mut Vec<Act>) {
        let records = self.lib.recorder.records(&self.key_of(Row::Item(n)));
        ui.weak(if records { "It is being recorded" } else { "Record" });
        if records {
            if ui.button("Stop recording").clicked() {
                acts.push(Act::StopRecording);
                ui.close();
            }
            ui.separator();
        }
        self.record_ends(ui, n, records, acts);
    }

    /// The running one, above the list and in the line at the bottom.
    pub(crate) fn recording_text(&self) -> Option<(Recording, String)> {
        let (r, s) = self.lib.recorder.running()?;
        let text = status_of(&r, &s);
        Some((r, text))
    }

    pub(crate) fn running_recording(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let look = self.look;
        let Some((r, text)) = self.recording_text() else { return };
        egui::Frame::NONE.fill(look.panel).corner_radius(9).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let name = if r.title == r.name { r.name.clone() } else { format!("{}: {}", r.name, r.title) };
            ui.add(Label::new(RichText::new(name).font(bold(14.5))).truncate());
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.0, look.alert);
                // It can be long when something is wrong.
                ui.add(Label::new(RichText::new(text).weak()).wrap());
            });
            ui.horizontal(|ui| {
                if look::small_button(ui, &look, "Stop recording").clicked() {
                    acts.push(Act::StopRecording);
                }
                if let Some(n) = self.find(&r.channel) {
                    let button = look::small_button(ui, &look, "Record until…");
                    egui::Popup::menu(&button).show(|ui| self.record_ends(ui, n, true, acts));
                }
            });
        });
    }

    /// The recording that a row stands for.
    pub(crate) fn recording_of(&self, row: Row) -> Option<Recording> {
        match row {
            Row::Rec(n) => self.lib.recordings.get(n).cloned(),
            _ => None,
        }
    }

    /// The menu of a recording in the list.
    pub(crate) fn recording_menu(&self, ui: &mut Ui, r: &Recording, acts: &mut Vec<Act>) {
        if r.there() && ui.button("Play").clicked() {
            acts.push(Act::PlayRecording(r.key.clone(), Start::Resume));
        }
        if let Some(file) = r.one_file().filter(|f| f.exists())
            && ui.button("Show in its folder").clicked()
        {
            browse::show_in_folder(&file);
        }
        if self.lib.recorder.is_running(&r.key) && ui.button("Stop recording").clicked() {
            acts.push(Act::StopRecording);
        }
        if ui.button("Delete the recording…").clicked() {
            acts.push(Act::DeleteRecording(r.key.clone(), r.title.clone()));
        }
    }

    /// What there is to tell about a recording that is chosen.
    pub(crate) fn about_recording(&mut self, ui: &mut Ui, r: &Recording, acts: &mut Vec<Act>) {
        let look = self.look;
        let running = r.how == How::Running;
        let mut facts = vec![r.name.clone(), when(r.start, "%A %d %B, %H:%M")];
        if !running {
            facts.extend([browse::length((r.length / 1000) as u32), recorder::size(r.size)]);
        }
        ui.weak(facts.join("  ·  "));
        if let How::Broken(why) = &r.how {
            ui.colored_label(look.alert, format!("It ended too soon: {why}."));
        }
        if !r.there() && !running {
            ui.weak(format!("It can't be reached now. It is in {}.", share::name(&r.folder)));
        } else if self.playing.as_ref().is_none_or(|p| p.key != r.key) {
            let resume = self.history.get(&r.key).and_then(Watched::resume);
            ui.horizontal_wrapped(|ui| {
                let text = resume.map_or("Play".to_string(), |ms| format!("Resume at {}", data::clock(ms)));
                if look::button(ui, &look, Some(crate::icons::Icon::Play), &text, true).clicked() {
                    acts.push(Act::PlayRecording(r.key.clone(), Start::Resume));
                }
                if resume.is_some() && look::button(ui, &look, None, "Start over", false).clicked() {
                    acts.push(Act::PlayRecording(r.key.clone(), Start::Beginning));
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            if running && look::small_button(ui, &look, "Stop recording").clicked() {
                acts.push(Act::StopRecording);
            }
            if look::small_button(ui, &look, "Delete the recording…").clicked() {
                acts.push(Act::DeleteRecording(r.key.clone(), r.title.clone()));
            }
        });
    }

    pub(crate) fn ask_to_delete(&mut self, key: String, title: String) {
        self.recordings.question = Some(Question::Delete(key, title));
    }

    fn delete_recording(&mut self, key: &str) {
        if self.playing.as_ref().is_some_and(|p| p.key == key) {
            self.close_player();
            // The engine keeps the file open until it has ended.
            let since = Instant::now();
            while self.player.as_ref().is_some_and(|p| p.status().state != State::Idle) && since.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        match self.lib.recorder.delete(key) {
            Ok(()) => {
                self.lib.forget(key);
                self.status = "The recording is deleted.".into();
            }
            Err(e) => self.status = e,
        }
        self.update_rows();
    }

    /// Asks what is waiting for an answer.
    pub(crate) fn recording_dialog(&mut self, ctx: &egui::Context) {
        let Some(question) = self.recordings.question.take() else { return };
        let look = self.look;
        let name = self.lib.recorder.running().map(|r| r.0.name);
        let once = "Most providers allow one stream at a time.";
        let (title, note, answers): (String, String, &[&str]) = match (&question, &name) {
            // It has ended while the question was open.
            (Question::Play { .. } | Question::Close, None) => (String::new(), String::new(), &[]),
            (Question::Play { .. }, Some(n)) => (format!("{n} is being recorded"), format!("{once} Playing something else could end the recording."), &["Go on recording", "Stop the recording and play this", "Try both"]),
            (Question::Close, Some(n)) => (format!("{n} is being recorded"), "Closing the app ends the recording. What is recorded so far is kept.".into(), &["Go on recording", "Stop it and close the app"]),
            (Question::Record(o), _) => (format!("Record {}?", o.name), format!("{once} What plays now would end."), &["Do not record", "Record it"]),
            (Question::Delete(_, title), _) => (format!("Delete {title}?"), "Its files are deleted from the disk.".into(), &["Keep it", "Delete it"]),
        };
        let mut chosen = if answers.is_empty() { Some(1) } else { None };
        if chosen.is_none() {
            let modal = egui::Modal::new(egui::Id::unique("recording")).show(ctx, |ui| {
                ui.set_width(460.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.add(Label::new(RichText::new(title).font(bold(17.0)).color(look.text)).wrap());
                ui.add(Label::new(RichText::new(note).weak()).wrap());
                ui.horizontal_wrapped(|ui| {
                    for (n, answer) in answers.iter().enumerate() {
                        if look::button(ui, &look, None, answer, n == 0).clicked() {
                            chosen = Some(n);
                        }
                    }
                });
            });
            if modal.should_close() {
                chosen = Some(0);
            }
        }
        match (chosen, question) {
            (None, question) => self.recordings.question = Some(question),
            (Some(0), _) => {}
            (Some(n), Question::Play { key, title, live, source, start }) => {
                if n == 2 { self.lib.recorder.allow_both() } else { self.stop_recording() }
                self.play(key, title, live, source, start);
            }
            (_, Question::Record(order)) => {
                self.begin_recording(order);
            }
            (_, Question::Delete(key, _)) => self.delete_recording(&key),
            (_, Question::Close) => {
                self.lib.schedule.give_up_running();
                self.recordings.closing = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    pub(crate) fn recordings_page(&mut self, ui: &mut Ui) {
        let look = self.look;
        let folder = self.record_folder();
        crate::settings::title(ui, &look, "Where recordings go");
        ui.add(Label::new(share::name(&folder)).wrap());
        // Asking a drive takes a moment when it sleeps.
        if self.room.as_ref().is_none_or(|(f, at, _)| *f != folder || place::far(f) || at.elapsed() > Duration::from_secs(10)) {
            self.room = Some((folder.clone(), Instant::now(), recorder::room(&folder)));
        }
        ui.weak(self.room.as_ref().map_or("", |r| &r.2));
        ui.horizontal(|ui| {
            if look::small_button(ui, &look, "Choose another folder…").clicked()
                && let Some(f) = crate::mine::pick_folder(self.window, "Recordings go into this folder")
            {
                self.settings.record_folder = f.display().to_string();
            }
            if look::small_button(ui, &look, "A folder in the network…").clicked() {
                self.ask_network();
            }
            if !self.settings.record_folder.is_empty() && look::small_button(ui, &look, "Use the usual one").clicked() {
                self.settings.record_folder.clear();
            }
        });
        if place::far(&folder) {
            crate::settings::note(ui, "If the network goes away during a recording, it goes on here on this computer, and is sent there when the network is back.");
        }
        if !self.settings.shares.is_empty() && look::small_button(ui, &look, "Forget the login for the network").on_hover_text("What was recorded there stays there, but can't be played here until you connect again").clicked() {
            self.settings.forget_shares();
        }
        crate::settings::note(ui, "Any folder of this computer, of a USB drive or in your network. The files are ordinary video files that other players open too. They are not encrypted.");
        crate::settings::title(ui, &look, "The end");
        ui.horizontal(|ui| {
            ui.label("Go on after the end of the programme for");
            let name = |m: u32| if m == 0 { "no longer".to_string() } else { format!("{m} minutes") };
            egui::ComboBox::from_id_salt("record more").width(130.0).selected_text(name(self.settings.record_more)).show_ui(ui, |ui| {
                for m in crate::store::RECORD_MORE {
                    ui.selectable_value(&mut self.settings.record_more, m, name(m));
                }
            });
        });
        crate::settings::note(ui, "Programmes often end later than the TV guide says.");
        self.plans_page(ui);
        crate::settings::title(ui, &look, "How to record");
        crate::settings::note(ui, "Right-click a channel and choose Record, or press the round button while it plays. The computer does not go to sleep by itself during a recording, but IPanaTV has to stay open until it ends. Most providers allow one stream at a time: then you can watch the channel that is recorded, your recordings and your downloads meanwhile.");
    }
}
