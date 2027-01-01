//! Planned recordings: their dialogs, what the player has to do for them, and waking the computer. The
//! core decides when something is recorded.
use crate::look::{self, bold};
use crate::player_page::Start;
use crate::{Act, App, Row, View, now, when};
use eframe::egui::{self, ComboBox, Label, RichText, Ui, ViewportCommand};
use ipanatv_core::library::{LENGTHS, coming_days, hours_from, length, minutes_from};
use ipanatv_core::remind;
use ipanatv_core::schedule::{Plan, State, Word, moment};
use std::time::{Duration, Instant};

/// A time of the user's own, while it is being chosen.
struct Time {
    item: usize,
    day: i64,
    /// Seconds from the start of the day.
    hour: i64,
    minute: i64,
    /// In minutes.
    long: i64,
}

/// Something that has to be answered, or it is recorded.
struct Ask {
    title: String,
    note: String,
    answers: Vec<(String, Option<Act>)>,
}

#[derive(Default)]
pub struct Plans {
    time: Option<Time>,
    ask: Option<Ask>,
    asked: Option<Instant>,
    /// The player lets go of the connection for this plan, and whether the same channel goes on after.
    way: Option<(i64, bool, Instant)>,
    /// That channel is opened again when it is being recorded.
    again: Option<(String, Instant)>,
    /// What Windows was told.
    wakes: Option<Vec<(i64, i64)>>,
    calls: Option<Vec<(i64, i64)>>,
    /// Windows has opened the app for a recording, and nobody has used it yet.
    pub quiet: Option<Instant>,
}

impl App {
    /// Also runs while the window is hidden.
    pub(crate) fn follow_plans(&mut self, ctx: &egui::Context) {
        if self.plans.quiet.is_some() {
            self.stay_quiet(ctx);
        }
        self.look_for_reminder(ctx);
        let schedule = self.lib.schedule.clone();
        if let Some((id, same, since)) = self.plans.way {
            let idle = self.player.as_ref().is_none_or(|p| p.status().state == crate::vlc::State::Idle) && self.download.is_none();
            if !idle && since.elapsed() < Duration::from_secs(4) {
                return ctx.request_repaint_after(Duration::from_millis(50));
            }
            self.plans.way = None;
            schedule.made_way(id);
            self.plans.again = self.playing.as_ref().filter(|_| same).map(|p| (p.key.clone(), Instant::now()));
        }
        if let Some((key, since)) = &self.plans.again {
            // If it can't be recorded, the channel goes on as before.
            if self.lib.recorder.records(key) || since.elapsed() > Duration::from_secs(8) {
                let here = self.playing.as_ref().is_some_and(|p| p.key == *key);
                self.plans.again = None;
                if here {
                    self.open();
                }
            } else {
                return ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
        if self.plans.asked.is_some_and(|t| t.elapsed() < Duration::from_millis(900)) {
            return;
        }
        self.plans.asked = Some(Instant::now());
        if self.plans.quiet.is_none() && let Some(news) = schedule.take_news() {
            self.status = format!("{news}.");
        }
        if schedule.take_changed() && self.view == View::Recordings {
            self.keep_selection(|_| ());
        }
        let wakes = schedule.wakes(now());
        if self.plans.wakes.as_ref() != Some(&wakes) {
            // Without any there may be one from before, but that ends by itself.
            if !wakes.is_empty() || self.plans.wakes.is_some() {
                crate::wake::set(crate::wake::For::Recordings, wakes.clone());
            }
            self.plans.wakes = Some(wakes);
        }
        // While the app is open it tells by itself.
        remind::keep(&self.lib, now());
        remind::due(now());
        let calls = remind::times();
        if self.plans.calls.as_ref() != Some(&calls) {
            if !calls.is_empty() || self.plans.calls.is_some() {
                crate::wake::set(crate::wake::For::Reminders, calls.clone());
            }
            self.plans.calls = Some(calls);
        }
        if let Some(problem) = crate::wake::take_problem() {
            self.status = format!("The computer can't wake up for recordings or reminders: {problem}. Leave it on with IPanaTV open.");
        }
        let used = self.playing.as_ref().filter(|p| p.is_from_provider()).map(|p| p.key.clone()).or(self.download.as_ref().map(|d| d.key.clone())).unwrap_or_default();
        match schedule.ask(&used, self.account.connections < 2) {
            Word::Nothing => ctx.request_repaint_after(Duration::from_secs(schedule.patience() as u64)),
            // What is kept of it lets go of the connection by itself.
            Word::MakeWay(id, true) if self.playing.as_ref().is_some_and(|p| ipanatv_core::rewind::Rewind::the().holds(&p.key)) => schedule.made_way(id),
            Word::MakeWay(id, same) => {
                if same {
                    self.send_stop();
                } else {
                    if self.playing.as_ref().is_some_and(|p| p.is_from_provider()) {
                        self.close_player();
                    }
                    if let Some(d) = &self.download {
                        d.stop();
                    }
                }
                self.plans.ask = None;
                self.plans.way = Some((id, same, Instant::now()));
                ctx.request_repaint();
            }
            Word::Soon(plan, ends) => self.warn(ctx, &plan, ends),
        }
    }

    fn warn(&mut self, ctx: &egui::Context, plan: &Plan, ends: bool) {
        let at = when(plan.from(), "%H:%M");
        let answer = |text: &str, act| (text.to_string(), act);
        let running = self.lib.recorder.running().filter(|r| !self.lib.schedule.is_planned(&r.0.key));
        let ask = if let Some((r, _)) = running {
            Ask {
                title: format!("{} should be recorded at {at}", plan.title()),
                note: format!("{} is recording now, and only one recording can run at a time. If you do nothing, the other starts when it ends.", r.title),
                answers: vec![answer("Finish this one first", None), (format!("Stop it at {at}"), Some(Act::RecordUntil(plan.from()))), answer("Don't record the other", Some(Act::Unplan(plan.id)))],
            }
        } else if ends {
            let mut answers = vec![answer("Record", None)];
            if let Some(n) = self.lib.find(&plan.channel) {
                answers.push((format!("Watch {} now", plan.name), Some(Act::PlayItem(n, Start::Resume))));
            }
            answers.extend([answer("Don't record", Some(Act::Unplan(plan.id))), answer("Try both", Some(Act::PlanBoth(plan.id)))]);
            Ask {
                title: format!("{} will be recorded at {at}", plan.title()),
                note: format!("It is on {}. Many providers allow only one stream, so what you watch or download will stop then. You can watch {0} while it records.", plan.name),
                answers,
            }
        } else {
            self.status = format!("{} will be recorded at {at}.", plan.title());
            return;
        };
        if self.fullscreen() {
            self.set_fullscreen(false);
        }
        self.plans.ask = Some(ask);
        ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        ctx.request_repaint();
    }

    /// Opened by Windows for a recording: out of the way, and gone again afterwards.
    fn stay_quiet(&mut self, ctx: &egui::Context) {
        let Some(since) = self.plans.quiet else { return };
        let seen = ctx.input(|i| i.viewport().focused == Some(true) && i.viewport().minimized != Some(true));
        if since.elapsed() > Duration::from_secs(4) && seen || self.playing.is_some() {
            self.plans.quiet = None;
            return;
        }
        let busy = self.lib.recorder.running().is_some() || self.lib.schedule.duty(now()).is_some();
        if !busy && since.elapsed() > Duration::from_secs(20) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        ctx.request_repaint_after(Duration::from_secs(2));
    }

    /// Something waits for the user.
    pub(crate) fn has_plan_question(&self) -> bool {
        self.plans.ask.is_some() || self.plans.time.is_some()
    }

    pub(crate) fn plan(&mut self, n: usize, title: &str, start: i64, stop: i64, sure: bool) {
        let others = self.lib.schedule.clashes(start, stop);
        if !sure && let Some(first) = others.first() {
            let more = if others.len() > 1 { format!(" and {} more", others.len() - 1) } else { String::new() };
            let again = || Act::Plan(n, title.into(), start, stop, true);
            self.plans.ask = Some(Ask {
                title: format!("{}{more} is planned for that time", first.title()),
                note: format!("{} to {}. Only one recording can run at a time. With both, the second starts when the first ends.", when(first.start, "%A %H:%M"), when(first.stop, "%H:%M")),
                answers: vec![
                    ("Record only the first".into(), None),
                    ("Record only this one".into(), Some(Act::PlanInstead(others.iter().map(|p| p.id).collect(), Box::new(again())))),
                    ("Record both".into(), Some(again())),
                ],
            });
            return;
        }
        let plan = self.lib.plan(n, title, start, stop, &self.usual_folder());
        self.status = format!("{} will be recorded {}.", plan.title(), moment(start, now()));
        if let Some(warning) = self.lib.schedule.room_for(&plan) {
            self.status += &format!(" {warning}.");
        }
        self.lib.schedule.add(plan);
        self.keep_selection(|_| ());
    }

    pub(crate) fn unplan(&mut self, id: i64) {
        self.lib.schedule.remove(id);
        self.status = "Planned recording removed.".into();
        self.keep_selection(|_| ());
    }

    pub(crate) fn choose_time(&mut self, item: usize) {
        // The next full hour.
        let first = coming_days(now())[0].1;
        let day = coming_days(first + 3600)[0].1;
        self.plans.time = Some(Time { item, day, hour: day, minute: 0, long: 60 });
    }

    pub(crate) fn plan_dialogs(&mut self, ctx: &egui::Context) {
        let look = self.look;
        if let Some(ask) = &self.plans.ask {
            let mut chosen = None;
            let modal = egui::Modal::new(egui::Id::unique("plan question")).show(ctx, |ui| {
                ui.set_width(520.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.add(Label::new(RichText::new(&ask.title).font(bold(17.0)).color(look.text)).wrap());
                ui.add(Label::new(RichText::new(&ask.note).weak()).wrap());
                ui.horizontal_wrapped(|ui| {
                    for (n, (text, _)) in ask.answers.iter().enumerate() {
                        if look::button(ui, &look, None, text, n == 0).clicked() {
                            chosen = Some(n);
                        }
                    }
                });
            });
            if modal.should_close() {
                chosen = Some(0);
            }
            if let Some(n) = chosen {
                let act = self.plans.ask.take().and_then(|mut a| a.answers.swap_remove(n).1);
                act.into_iter().for_each(|a| self.act(a));
            }
        }
        let Some(mut t) = self.plans.time.take() else { return };
        let (mut open, mut act) = (true, None);
        let modal = egui::Modal::new(egui::Id::unique("plan a time")).show(ctx, |ui| {
            ui.set_width(520.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            let time = now();
            ui.add(Label::new(RichText::new(format!("Record {}", self.name_of(t.item))).font(bold(17.0)).color(look.text)).wrap());
            let start = t.hour + t.minute * 60;
            ui.horizontal(|ui| {
                let days = coming_days(time);
                let of = |all: &[(String, i64)], t: i64| all.iter().find(|d| d.1 == t).map_or(String::new(), |d| d.0.clone());
                if !days.iter().any(|d| d.1 == t.day) {
                    // It was opened before midnight or the full hour.
                    t.day = days[0].1;
                }
                let before = t.day;
                ComboBox::from_id_salt("plan day").width(190.0).height(360.0).selected_text(of(&days, t.day)).show_ui(ui, |ui| {
                    days.iter().for_each(|(name, d)| drop(ui.selectable_value(&mut t.day, *d, name)));
                });
                let hours = hours_from(t.day);
                if t.day != before || !hours.iter().any(|h| h.1 == t.hour) {
                    // The same hour of the other day, if it has that.
                    let same = when(t.hour, "%H:00");
                    t.hour = hours.iter().find(|h| h.0 == same).unwrap_or(&hours[0]).1;
                }
                ComboBox::from_id_salt("plan hour").width(80.0).height(360.0).selected_text(when(t.hour, "%H")).show_ui(ui, |ui| {
                    hours.iter().for_each(|(name, h)| drop(ui.selectable_value(&mut t.hour, *h, &name[..2])));
                });
                ComboBox::from_id_salt("plan minute").width(80.0).height(360.0).selected_text(format!("{:02}", t.minute)).show_ui(ui, |ui| {
                    for (_, m) in minutes_from(t.hour, 0) {
                        let m = (m - t.hour) / 60;
                        ui.selectable_value(&mut t.minute, m, format!("{m:02}"));
                    }
                });
                ComboBox::from_id_salt("plan length").width(100.0).height(360.0).selected_text(length(t.long as u32 * 60)).show_ui(ui, |ui| {
                    LENGTHS.iter().for_each(|m| drop(ui.selectable_value(&mut t.long, *m, length(*m as u32 * 60))));
                });
            });
            let coming = start > time;
            ui.weak(if coming { format!("Recording {} until {}", moment(start, time), when(start + t.long * 60, "%H:%M")) } else { "That time has passed.".into() });
            ui.horizontal(|ui| {
                if ui.add_enabled_ui(coming, |ui| look::button(ui, &look, None, "Record", true)).inner.clicked() {
                    act = Some(Act::Plan(t.item, String::new(), start, start + t.long * 60, false));
                }
                open &= !look::button(ui, &look, None, "Cancel", false).clicked();
            });
        });
        match act {
            Some(act) => self.act(act),
            None if open && !modal.should_close() => self.plans.time = Some(t),
            None => {}
        }
    }

    pub(crate) fn plan_of(&self, row: Row) -> Option<&Plan> {
        if let Row::Plan(n) = row { self.lib.plans.get(n) } else { None }
    }

    /// What there is to tell about one that is chosen.
    pub(crate) fn about_plan(&self, ui: &mut Ui, p: &Plan, acts: &mut Vec<Act>) {
        let look = self.look;
        let mut facts = vec![format!("{}, {} to {}", when(p.start, "%A %d %B"), when(p.start, "%H:%M"), when(p.stop, "%H:%M"))];
        if !p.trial {
            facts.insert(0, p.name.clone());
        }
        ui.weak(facts.join("  ·  "));
        let wrapped = |ui: &mut Ui, text: String| drop(ui.add(Label::new(text).wrap()));
        match &p.state {
            State::Missed(why) => drop(ui.colored_label(look.alert, format!("It was not recorded: {why}."))),
            State::Told(what) => wrapped(ui, format!("{what}.")),
            _ if p.trial => wrapped(ui, "Put the computer to sleep before that time. If it wakes up by itself, planned recordings work while it sleeps. Nothing is recorded in this test.".into()),
            _ => {
                wrapped(ui, format!("Recording from {} to {}. The computer can sleep and IPanaTV can be closed, but don't shut the computer down.", when(p.from(), "%H:%M"), when(p.until(), "%H:%M")));
                ui.weak(format!("Saved in {}", ipanatv_core::share::name(&p.folder)));
            }
        }
        self.plan_menu(ui, p, acts);
    }

    pub(crate) fn plan_menu(&self, ui: &mut Ui, p: &Plan, acts: &mut Vec<Act>) {
        let name = if !p.is_open() { "Remove from the list" } else if p.trial { "Cancel test" } else { "Don't record" };
        if ui.button(name).clicked() {
            acts.push(Act::Unplan(p.id));
        }
        if let Some(n) = self.lib.find(&p.channel)
            && ui.button("Watch the channel").clicked()
        {
            acts.push(Act::PlayItem(n, Start::Resume));
        }
    }

    pub(crate) fn plans_page(&mut self, ui: &mut Ui) {
        let look = self.look;
        crate::settings::title(ui, &look, "Planned recordings");
        crate::settings::note(ui, "The computer can sleep and IPanaTV can be closed, but don't shut the computer down.");
        crate::settings::more(ui, "To plan one, right-click a coming programme in the TV guide and choose Record, or a channel and choose Record, Choose a time.");
        ui.horizontal(|ui| {
            ui.label("Extra time before recordings");
            let name = |m: u32| match m { 0 => "None".to_string(), 1 => "1 minute".into(), m => format!("{m} minutes") };
            ComboBox::from_id_salt("record before").width(130.0).selected_text(name(self.settings.record_before)).show_ui(ui, |ui| {
                for m in crate::store::RECORD_BEFORE {
                    ui.selectable_value(&mut self.settings.record_before, m, name(m));
                }
            });
        });
        ui.checkbox(&mut self.settings.record_awake, "Stay awake for recordings");
        crate::settings::note(ui, "Turn on if the computer doesn't wake up for planned recordings. It then stays awake from a day before, while IPanaTV is open.");
        if look::small_button(ui, &look, "Test wake-up for recordings").clicked() && self.playlist.len() > 0 {
            let url = self.playlist.item(0).url.to_string();
            self.lib.schedule.try_waking(&url);
            self.status = "Put the computer to sleep now. It should wake up by itself after ten minutes. See the result under Recordings.".into();
        }
        crate::settings::note(ui, "Takes ten minutes. Nothing is recorded.");
        // What was chosen counts for what is planned already.
        self.lib.schedule.configure(&self.record_folder(), &self.usual_folder(), self.settings.record_awake);
    }
}
