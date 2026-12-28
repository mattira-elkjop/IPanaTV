//! The window for adding, editing and removing playlists.
use crate::App;
use crate::accounts::{Account, Kind};
use eframe::egui::{self, TextEdit, Ui};

#[derive(Default)]
pub struct Window {
    edit: Option<Account>,
    show: bool,
    problem: String,
    /// Asked to remove this one; a second click does it.
    remove: Option<String>,
}

fn field(ui: &mut Ui, label: &str, value: &mut String, hidden: bool, hint: &str) {
    ui.add_space(4.0);
    let label = ui.label(label);
    ui.add(TextEdit::singleline(value).password(hidden).hint_text(hint).desired_width(f32::INFINITY)).labelled_by(label.id);
}

impl App {
    pub(crate) fn playlists_window(&mut self, ctx: egui::Context) {
        let Some(mut w) = self.playlists.take() else { return };
        let mut open = true;
        egui::Modal::new(egui::Id::unique("playlists")).show(&ctx, |ui| {
            ui.set_width(680.0);
            match w.edit.take() {
                Some(account) => self.edit_account(ui, &mut w, account, &mut open),
                None => self.list_accounts(ui, &mut w, &mut open),
            }
        });
        if open {
            self.playlists = Some(w);
        }
    }

    fn list_accounts(&mut self, ui: &mut Ui, w: &mut Window, open: &mut bool) {
        ui.heading("Playlists");
        ui.add_space(6.0);
        if self.settings.accounts.is_empty() {
            ui.label("Add your first playlist: an M3U link or file, or an Xtream login from your provider.");
        }
        let (mut switch, mut remove) = (None, None);
        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
            for a in &self.settings.accounts {
                ui.horizontal(|ui| {
                    if ui.radio(a.id == self.account.id, a.title()).clicked() {
                        switch = Some(a.id.clone());
                    }
                    ui.weak(if a.kind == Kind::Xtream { "Xtream login" } else { "M3U" });
                    if let Some(end) = a.expires {
                        ui.weak(crate::subscription(end, crate::now()).0);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let sure = w.remove.as_ref() == Some(&a.id);
                        if ui.button(if sure { "Remove with its watch history?" } else { "Remove" }).clicked() {
                            if sure { remove = Some(a.id.clone()) } else { w.remove = Some(a.id.clone()) }
                        }
                        if ui.button("Edit").clicked() {
                            w.edit = Some(a.clone());
                        }
                    });
                });
            }
        });
        if let Some(id) = switch.filter(|id| *id != self.account.id) {
            self.activate(&id, false);
        }
        if let Some(id) = remove {
            w.remove = None;
            if self.plays_from(&id) {
                self.close_player();
            }
            if let Some(n) = self.settings.accounts.iter().position(|a| a.id == id) {
                self.settings.accounts.remove(n).delete_files();
                self.history.entries.retain(|e| e.key.split('/').next() != Some(&id));
                self.save_history_after_delete();
                self.picks.0.remove(&id);
                self.save_picks();
                self.settings.save_after_delete();
                if id == self.account.id {
                    self.activate("", false);
                }
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Add M3U link or file").clicked() {
                w.edit = Some(Account::new(Kind::M3u));
            }
            if ui.button("Add Xtream login").clicked() {
                w.edit = Some(Account::new(Kind::Xtream));
            }
        });
        ui.separator();
        if ui.checkbox(&mut self.settings.images, "Load covers and logos (from the image servers named in your playlist)").changed() {
            self.settings.save();
        }
        ui.weak("Links and logins are encrypted and stay on this computer. They are only sent to your own provider.");
        ui.weak("IPanaTV is only a player. It includes no channels or other content and is not connected to any provider.");
        ui.add_space(6.0);
        if ui.button("Close").clicked() {
            *open = false;
        }
    }

    fn edit_account(&mut self, ui: &mut Ui, w: &mut Window, mut a: Account, open: &mut bool) {
        ui.heading(if a.kind == Kind::Xtream { "Xtream login" } else { "M3U playlist" });
        field(ui, "Name", &mut a.name, false, "For example the provider's name");
        if a.kind == Kind::Xtream {
            field(ui, "Server", &mut a.link, !w.show, "http://example.com:8080");
            field(ui, "Username", &mut a.user, !w.show, "");
            field(ui, "Password", &mut a.password, !w.show, "");
        } else {
            field(ui, "Link, or the path to a file", &mut a.link, !w.show, "http://…");
        }
        field(ui, "Extra TV guide (EPG) links, separated by spaces", &mut a.guide, !w.show, "Optional: the provider's own guide is found automatically");
        ui.add_space(4.0);
        ui.checkbox(&mut w.show, "Show links and login");
        if !w.problem.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &w.problem);
        }
        ui.add_space(6.0);
        let mut done = false;
        ui.horizontal(|ui| {
            if ui.button("Save").clicked() {
                match a.check() {
                    Err(e) => w.problem = e.into(),
                    Ok(()) => {
                        // It may be another login now.
                        a.expires = None;
                        match self.settings.accounts.iter_mut().find(|b| b.id == a.id) {
                            Some(b) => *b = a.clone(),
                            None => self.settings.accounts.push(a.clone()),
                        }
                        self.settings.save();
                        self.activate(&a.id, true);
                        (done, *open) = (true, false);
                    }
                }
            }
            done |= ui.button("Cancel").clicked();
        });
        if done {
            (w.problem, w.show) = (String::new(), false);
        } else {
            w.edit = Some(a);
        }
    }
}
