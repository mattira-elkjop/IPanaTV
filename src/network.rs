//! The dialog for a folder in the network that keeps recordings: a NAS, a router with a drive, or another
//! computer. The core asks the device beside the window.
use crate::App;
use crate::look::{self, bold};
use eframe::egui::{self, Key, Label, Margin, RichText, ScrollArea, TextEdit};
use ipanatv_core::share::{self, Visit};
use std::time::Duration;

#[derive(Default)]
pub struct Network {
    address: String,
    user: String,
    password: String,
    problem: String,
    /// The device that is asked, or has answered.
    visit: Option<Visit>,
    /// The keyboard is in the first field already.
    ready: bool,
}

impl App {
    /// With what is known of the folder that was used last.
    pub(crate) fn ask_network(&mut self) {
        let login = self.settings.shares.last().cloned();
        let (user, password) = login.map(|l| (l.user, l.password)).unwrap_or_default();
        self.network = Some(Network { address: self.settings.share_folder.trim_start_matches("smb://").into(), user, password, ..Default::default() });
    }

    pub(crate) fn network_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut n) = self.network.take() else { return };
        let look = self.look;
        let mut open = true;
        let modal = egui::Modal::new(egui::Id::unique("network folder")).show(ctx, |ui| {
            ui.set_width(480.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new("A folder in your network").font(bold(17.0)).color(look.text));
            let mut next = None;
            match n.visit.as_ref().map(|v| (v.clone(), v.found())) {
                None => {
                    ui.add(Label::new(RichText::new("A NAS, a router with a drive, or a computer that shares a folder. The user name and the password are those of that device. Leave both empty if it lets everybody in. They are kept encrypted on this computer, and go nowhere else.").weak()).wrap());
                    let field = |ui: &mut egui::Ui, text: &mut String, hint: &str, hidden: bool| ui.add(TextEdit::singleline(text).password(hidden).hint_text(hint).margin(Margin::symmetric(10, 8)).desired_width(f32::INFINITY));
                    let first = field(ui, &mut n.address, "Address, such as nas or 192.168.1.20/video", false);
                    let user = field(ui, &mut n.user, "User name", false);
                    let password = field(ui, &mut n.password, "Password", true);
                    if !std::mem::replace(&mut n.ready, true) {
                        // After a wrong one it is most likely the password.
                        if n.problem.is_empty() || n.password.is_empty() { &first } else { &password }.request_focus();
                    }
                    let left = first.lost_focus() | user.lost_focus() | password.lost_focus();
                    if !n.problem.is_empty() {
                        ui.add(Label::new(RichText::new(&n.problem).color(look.alert)).wrap());
                    }
                    let enter = left && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        if look::button(ui, &look, None, "Connect", true).clicked() || enter {
                            n.visit = Visit::begin(&n.address, &n.user, &n.password, false);
                            n.problem = if n.visit.is_none() { "Type the name of the device, or its number such as 192.168.1.20".into() } else { String::new() };
                        }
                        open &= !look::button(ui, &look, None, "Cancel", false).clicked();
                    });
                }
                Some((v, None)) => {
                    ui.weak(format!("Asking {}…", v.login.host));
                    open &= !look::button(ui, &look, None, "Cancel", false).clicked();
                    ctx.request_repaint_after(Duration::from_millis(150));
                }
                Some((_, Some(Err(why)))) => {
                    (n.problem, n.visit, n.ready) = (why, None, false);
                    ctx.request_repaint();
                }
                Some((v, Some(Ok(_)))) if v.takes => {
                    self.settings.use_share(&v);
                    self.room = None;
                    ctx.request_repaint();
                    open = false;
                }
                Some((v, Some(Ok(names)))) => {
                    ui.weak(if v.is_folder() { share::name(&v.at) } else { format!("Shared by {}", v.login.host) });
                    ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
                        for name in &names {
                            if ui.selectable_label(false, name).clicked() {
                                next = Some((v.inside(name), false));
                            }
                        }
                        if names.is_empty() {
                            ui.add(Label::new(if v.is_folder() { "No folders in this one" } else { "This device shows no shared folders. Go back, and add the name of one to the address, such as nas/video" }).wrap());
                        }
                    });
                    ui.horizontal(|ui| {
                        if v.is_folder() {
                            if look::button(ui, &look, None, "Record here", true).clicked() {
                                next = Some((v.at.clone(), true));
                            }
                            if !v.at.ends_with("IPanaTV") && !names.iter().any(|n| n == "IPanaTV") && look::button(ui, &look, None, "In a new folder “IPanaTV”", false).clicked() {
                                next = Some((v.inside("IPanaTV"), true));
                            }
                        }
                        if look::button(ui, &look, None, "Back", false).clicked() {
                            match v.above() {
                                Some(up) => next = Some((up, false)),
                                None => (n.visit, n.ready) = (None, false),
                            }
                        }
                        open &= !look::button(ui, &look, None, "Cancel", false).clicked();
                    });
                    if let Some((at, takes)) = next {
                        n.visit = Some(v.then(at, takes));
                    }
                }
            }
        });
        if open && !modal.should_close() {
            self.network = Some(n);
        } else {
            // What was only tried is forgotten.
            share::know(&self.settings.shares);
        }
    }
}
