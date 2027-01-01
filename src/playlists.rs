//! The page of the settings for adding, editing and removing playlists.
use crate::App;
use crate::accounts::{Account, Kind};
use crate::look::{self, bold};
use eframe::egui::{self, Label, Margin, RichText, TextEdit, Ui};
use ipanatv_core::net;

const OTHER: &str = "Another name";

#[derive(Default)]
pub struct Window {
    edit: Option<Account>,
    show: bool,
    problem: String,
    /// The user types what the app calls itself.
    other: bool,
    /// Asked to remove this one; a second click does it.
    remove: Option<String>,
}

impl Window {
    /// A link or login is being typed.
    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }
}

fn field(ui: &mut Ui, label: &str, value: &mut String, hidden: bool, hint: &str) {
    ui.add_space(4.0);
    let label = ui.label(label);
    ui.add(TextEdit::singleline(value).password(hidden).hint_text(hint).margin(Margin::symmetric(10, 8)).desired_width(f32::INFINITY)).labelled_by(label.id);
}

impl App {
    pub(crate) fn playlists_page(&mut self, ui: &mut Ui, w: &mut Window) {
        match w.edit.take() {
            Some(account) => self.edit_account(ui, w, account),
            None => self.list_accounts(ui, w),
        }
    }

    fn list_accounts(&mut self, ui: &mut Ui, w: &mut Window) {
        let look = self.look;
        ui.add_space(10.0);
        if self.settings.accounts.is_empty() {
            ui.add(Label::new("Add your first playlist: an M3U link or file, an Xtream login or a portal from your provider.").wrap());
        }
        let (mut switch, mut remove) = (None, None);
        for a in &self.settings.accounts {
            let on = a.id == self.account.id;
            let line = egui::Stroke::new(if on { 2.0 } else { 1.0 }, if on { look.accent_line } else { look.line });
            egui::Frame::NONE.fill(look.panel).stroke(line).corner_radius(10).inner_margin(12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(Label::new(RichText::new(a.title()).font(bold(15.5)).color(look.text)).truncate());
                let mut facts = vec![match a.kind { Kind::Xtream => "Xtream login", Kind::Portal => "Portal", Kind::M3u => "M3U" }.to_string()];
                facts.extend(a.expires.map(|end| crate::subscription(end, crate::now()).0));
                facts.extend(on.then(|| "In use".to_string()));
                ui.weak(facts.join("  ·  "));
                ui.horizontal(|ui| {
                    if !on && look::small_button(ui, &look, "Use this").clicked() {
                        switch = Some(a.id.clone());
                    }
                    if look::small_button(ui, &look, "Edit").clicked() {
                        w.edit = Some(a.clone());
                    }
                    let sure = w.remove.as_ref() == Some(&a.id);
                    if look::small_button(ui, &look, if sure { "Remove with its watch history?" } else { "Remove" }).clicked() {
                        if sure { remove = Some(a.id.clone()) } else { w.remove = Some(a.id.clone()) }
                    }
                });
            });
        }
        if let Some(id) = switch.filter(|id| *id != self.account.id) {
            self.activate(&id, false);
        }
        if let Some(id) = remove {
            w.remove = None;
            if self.plays_from(&id) {
                self.close_player();
            }
            if self.lib.remove_account(&id) && id == self.account.id {
                self.activate("", false);
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let first = self.settings.accounts.is_empty();
            if look::button(ui, &look, None, "Add M3U link or file", first).clicked() {
                w.edit = Some(Account::new(Kind::M3u));
            }
            if look::button(ui, &look, None, "Add Xtream login", first).clicked() {
                w.edit = Some(Account::new(Kind::Xtream));
            }
            if look::button(ui, &look, None, "Add portal", first).clicked() {
                w.edit = Some(Account::new(Kind::Portal));
            }
            if first && ipanatv_core::drive::possible() && look::button(ui, &look, None, "Get it from Google Drive", false).on_hover_text("Needs Backup and sync on another device of yours, with playlist logins included").clicked() {
                let ctx = ui.ctx().clone();
                self.get_shared(&ctx);
            }
        });
        if self.settings.accounts.is_empty() && !self.status.is_empty() {
            ui.add_space(4.0);
            ui.add(Label::new(RichText::new(&self.status).color(look.accent_line)).wrap());
        }
        ui.add_space(6.0);
        for text in ["Links and logins are saved encrypted on this computer and sent only to your provider.", "IPanaTV is only a player. It includes no channels or other content and is not connected to any provider."] {
            ui.add(Label::new(RichText::new(text).weak()).wrap());
        }
    }

    fn edit_account(&mut self, ui: &mut Ui, w: &mut Window, mut a: Account) {
        let look = self.look;
        ui.add_space(10.0);
        ui.label(RichText::new(match a.kind { Kind::Xtream => "Xtream login", Kind::Portal => "Portal for TV boxes (Stalker, Ministra)", Kind::M3u => "M3U playlist" }).font(bold(15.5)).color(look.text));
        field(ui, "Name", &mut a.name, false, "For example the provider's name");
        if a.kind == Kind::Xtream {
            field(ui, "Server", &mut a.link, !w.show, "http://example.com:8080");
            field(ui, "Username", &mut a.user, !w.show, "");
            field(ui, "Password", &mut a.password, !w.show, "");
        } else if a.kind == Kind::Portal {
            field(ui, "Portal", &mut a.link, !w.show, "http://example.com:8080/c");
            field(ui, "MAC address registered with your provider", &mut a.user, !w.show, "00:1A:79:12:34:56");
        } else {
            field(ui, "Link, or the path to a file", &mut a.link, !w.show, "http://…");
        }
        field(ui, "Extra TV guide (EPG) links, separated by spaces", &mut a.guide, !w.show, "Optional. Your provider's own guide is found automatically");
        ui.add_space(4.0);
        // Portals let in only TV boxes, so the app is one there by itself.
        if a.kind != Kind::Portal {
            ui.label("App name your provider sees");
            let named = net::CALLED.iter().find(|c| c.1 == a.agent).map_or(OTHER, |c| if w.other { OTHER } else { c.0 });
            egui::ComboBox::from_id_salt("called").width(220.0).selected_text(named).show_ui(ui, |ui| {
                for (name, agent) in net::CALLED {
                    if ui.selectable_label(named == name, name).clicked() {
                        (a.agent, w.other) = (agent.into(), false);
                    }
                }
                w.other |= ui.selectable_label(named == OTHER, OTHER).clicked();
            });
            if named == OTHER {
                field(ui, "User-Agent", &mut a.agent, false, "Text from your provider");
            }
            ui.add(Label::new(RichText::new("Change only if your provider asks for it.").weak()).wrap());
            ui.add_space(4.0);
        }
        ui.checkbox(&mut w.show, "Show links and login");
        if !w.problem.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &w.problem);
        }
        ui.add_space(6.0);
        let mut done = false;
        ui.horizontal(|ui| {
            if look::button(ui, &look, None, "Save", true).clicked() {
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
                        (done, self.page) = (true, None);
                    }
                }
            }
            done |= look::button(ui, &look, None, "Cancel", false).clicked();
        });
        if done {
            (w.problem, w.show, w.other) = (String::new(), false, false);
        } else {
            w.edit = Some(a);
        }
    }
}
