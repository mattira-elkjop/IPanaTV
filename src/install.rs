//! The settings page that puts IPanaTV on a TV in the home network. The core does it, beside the window: `installer`
//! for Android TVs and `samsung` for Samsung TVs.
use crate::look::{self, Look, bold};
use crate::settings::{self, Page, more, note, title};
use crate::{App, mine};
use eframe::egui::{self, Label, Margin, RichText, TextEdit, Ui, vec2};
use ipanatv_core::installer::{self, Course, Newest, Trouble};
use ipanatv_core::near::{self, Seen};
use ipanatv_core::samsung::{self, Found, Keys, Known, Taken};
use std::sync::{Arc, mpsc};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Default)]
enum Kind {
    #[default]
    Android,
    Samsung,
}

/// What came of something that went on beside the window.
enum Came {
    Said(String),
    Androids(Vec<Seen>),
    Samsungs(Vec<samsung::Television>),
    /// A key from a file, or why not.
    Key(Option<String>),
}

/// What is saved about the TVs. Reading it again is cheap, but not for every frame.
struct Saved {
    androids: Vec<installer::Television>,
    samsungs: Vec<Known>,
    key: Found,
    own: String,
}

/// A question about the key for Samsung TVs.
enum Ask {
    Save(String, String),
    Open(Vec<u8>, String),
    /// Another key is here already.
    Instead(String),
}

#[derive(Default)]
pub struct Install {
    course: Arc<Course>,
    work: Option<mpsc::Receiver<Came>>,
    /// Which part it is about, and how it has ended.
    about: Kind,
    said: String,
    saved: Option<Saved>,
    seen: Option<Vec<Seen>>,
    found: Option<Vec<samsung::Television>>,
    address: String,
    code: String,
    samsung: String,
    /// The one that shows a code now.
    pairing: Option<Seen>,
    /// The browser was opened for the sign-in.
    signs: bool,
    ask: Option<Ask>,
    problem: String,
    /// What to tell about certificates that end.
    remind: String,
}

const KINDS: &str = "TV key of IPanaTV\0*.key\0All files\0*.*\0\0";
const FILES: &str = "IPanaTV for Samsung TVs\0*.wgt\0All files\0*.*\0\0";
const DEBUGGING: &str = "On the TV:\n\
    1. Open Settings, System, About. Go down to Android TV OS build and press OK on it seven times, until it says that you are a developer.\n\
    2. Go back to System and open Developer options.\n\
    3. Turn on Wireless debugging. Then press OK on it and choose Pair device with pairing code. The TV shows a code. Leave it there.\n\n\
    No Wireless debugging in the list? Then the TV is older. Turn on USB debugging or Network debugging instead. It shows no code.\n\n\
    When IPanaTV is on the TV, turn debugging off again. IPanaTV works without it.";

fn date(ms: i64) -> String {
    crate::when(ms / 1000, "%d %B %Y").trim_start_matches('0').into()
}

/// Goes through the TVs one after the other. What goes wrong with one doesn't keep the others from it.
fn one_by_one<T>(tvs: &[T], name: impl Fn(&T) -> String, work: impl Fn(&T) -> Result<String, (String, bool)>) -> String {
    let mut out = vec![];
    for tv in tvs {
        let front = if tvs.len() > 1 { format!("{}: ", name(tv)) } else { String::new() };
        match work(tv) {
            Ok(s) => out.push(s),
            Err((s, true)) => return s,
            Err((s, false)) => out.push(front + &s),
        }
    }
    out.join("\n\n")
}

fn on_android(ip: &str, course: &Course) -> Result<String, (String, bool)> {
    let stop = |s: String| (s, course.stopped());
    course.tell("Looking for the newest version…");
    let new = Newest::look("android").map_err(stop)?;
    let file = new.file(course).map_err(stop)?;
    let port = near::port_of(ip, course);
    match installer::install(ip, port, &file, new.code, &new.version, course) {
        Ok(d) => {
            installer::tidy();
            let there = if d.already { format!("{} has this version of IPanaTV already.", d.name) } else { format!("IPanaTV is on {}, and opens there now.", d.name) };
            Ok(format!("{there} You can turn debugging off on the TV now: Settings, System, Developer options. IPanaTV works without it and updates itself."))
        }
        Err(Trouble::Pair) => Err(stop("The TV wants a code first. Open Wireless debugging on the TV and choose Pair device with pairing code. Then find your TV again, in step 2.".into())),
        Err(Trouble::Other(s)) => Err(stop(s)),
    }
}

fn on_samsungs(tvs: &[Known], file: Option<Vec<u8>>, shared: &[String], course: &Course) -> String {
    let keys = Keys::default();
    // With a new key, TVs that have IPanaTV from another device would take no updates.
    keys.adopt(shared);
    let first = keys.found() == Found::Nothing;
    course.tell("Looking for the newest version…");
    let file = match file.map_or_else(|| Newest::look("tizen").and_then(|n| n.fetch(course)), Ok) {
        Ok(f) => f,
        Err(e) => return e,
    };
    let said = one_by_one(tvs, |t| t.name.clone(), |tv| {
        let done = samsung::install(&keys, &tv.ip, &file, &|| settings::open_page(samsung::SIGN_IN), course).map_err(|t| (t.text().to_string(), t == samsung::Trouble::Stopped))?;
        Ok(format!("IPanaTV {} is on {}. Its certificate lasts until {}, and this computer reminds you a month before.", done.version, done.name, date(done.ends)))
    });
    if first && keys.found() == Found::Here { format!("{said}\n\nNow choose \"Save the TV key\" below. Without that key, updates delete the TV's watch history.") } else { said }
}

fn text(ui: &mut Ui, text: &mut String, hint: &str, hidden: bool, width: f32) -> egui::Response {
    ui.add(TextEdit::singleline(text).password(hidden).hint_text(hint).margin(Margin::symmetric(10, 6)).desired_width(width))
}

impl App {
    fn beside(&mut self, about: Kind, work: impl FnOnce(&Course) -> Came + Send + 'static) {
        let i = &mut self.install;
        if i.work.is_some() {
            return;
        }
        let (send, work_) = mpsc::channel();
        i.course = Arc::new(Course::new());
        i.course.begin();
        (i.work, i.about, i.signs) = (Some(work_), about, false);
        i.said.clear();
        let (course, ctx) = (i.course.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = send.send(work(&course));
            ctx.request_repaint();
        });
    }

    /// Takes in what has come. Called with every frame, whatever page is open.
    pub(crate) fn take_installed(&mut self) {
        let i = &mut self.install;
        let Some(came) = i.work.as_ref().and_then(|w| match w.try_recv() {
            Err(mpsc::TryRecvError::Empty) => None,
            Ok(c) => Some(c),
            Err(_) => Some(Came::Said("Something unexpected went wrong. Try again. If it stays so, report it on the project's page.".into())),
        }) else { return };
        i.work = None;
        i.saved = None;
        match came {
            Came::Said(s) => i.said = s,
            Came::Androids(all) => {
                if all.is_empty() && !i.course.stopped() {
                    i.said = "No Android TV found. Is debugging on, as in step 1? You can also type the TV's address.".into();
                }
                i.seen = Some(all);
            }
            Came::Samsungs(all) => {
                if all.is_empty() && !i.course.stopped() {
                    i.said = "No Samsung TV found. Is it on? You can also type the TV's address.".into();
                }
                i.found = Some(all);
            }
            Came::Key(None) => {
                i.problem = "The password is wrong, or the file is damaged. Try again.".into();
                return;
            }
            Came::Key(Some(key)) => {
                i.ask = None;
                self.take_key(key, false);
            }
        }
        self.hold_key();
    }

    /// Tells the sync which key is here, in case the user lets it go along.
    fn hold_key(&mut self) {
        self.sync.hold_tv_key(&Keys::default().give().unwrap_or_default());
    }

    /// Once when the app has opened.
    pub(crate) fn begin_installs(&mut self) {
        if crate::store::folder().join("samsung").is_dir() {
            self.hold_key();
            self.install.remind = samsung::reminder(&Keys::default().tvs(), crate::now() * 1000);
        }
    }

    /// Certificates that end soon, once after each start.
    pub(crate) fn install_toast(&mut self, ctx: &egui::Context) {
        if self.install.remind.is_empty() || self.events.is_some() || self.reminder.is_some() || self.page == Some(Page::Install) {
            return;
        }
        let (look, mut done) = (self.look, false);
        egui::Area::new(egui::Id::unique("certificates")).anchor(egui::Align2::LEFT_BOTTOM, [84.0, -140.0]).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(12).show(ui, |ui| {
                ui.set_max_width(330.0);
                ui.add(Label::new(RichText::new(&self.install.remind).color(look.text)).wrap());
                ui.horizontal(|ui| {
                    if look::button(ui, &look, None, "Show", true).clicked() {
                        (self.page, done) = (Some(Page::Install), true);
                    }
                    done |= look::button(ui, &look, None, "Dismiss", false).clicked();
                });
            });
        });
        if done {
            self.install.remind.clear();
        }
    }

    fn take_key(&mut self, key: String, instead: bool) {
        let said = match Keys::default().take(&key, instead) {
            Taken::New => "TV key restored.",
            Taken::Same => "This computer has the same key already.",
            Taken::Other => {
                self.install.ask = Some(Ask::Instead(key));
                return;
            }
            Taken::Wrong => "This key is damaged. Try another copy of it.",
            Taken::Failed => "The key couldn't be saved. The old one is still there. Free up space on this computer, then try again.",
        };
        (self.install.said, self.install.about, self.install.saved) = (said.into(), Kind::Samsung, None);
        self.hold_key();
    }

    pub(crate) fn install_page(&mut self, ui: &mut Ui) {
        if self.install.saved.is_none() {
            let keys = Keys::default();
            // From the user's other devices, where this one has none.
            if keys.adopt(&self.sync.tv_keys()) {
                (self.install.about, self.install.said) = (Kind::Samsung, "This computer now has your TV key, from your sync.".into());
                self.hold_key();
            }
            self.install.saved = Some(Saved { androids: installer::tvs(), samsungs: keys.tvs(), key: keys.found(), own: near::own().unwrap_or_default() });
        }
        note(ui, "Puts IPanaTV on a TV in your home network, from this computer. Both have to be on the same network.");
        self.android_part(ui);
        ui.add_space(10.0);
        self.samsung_part(ui);
    }

    /// What goes on in this part, or how it has ended.
    fn goes_on(&mut self, ui: &mut Ui, kind: Kind) {
        let look = self.look;
        let i = &mut self.install;
        if i.about != kind {
            return;
        }
        if i.work.is_some() {
            let now = i.course.text();
            i.signs |= now.starts_with("Sign in");
            egui::Frame::new().fill(look.raised).corner_radius(8).inner_margin(12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(Label::new(RichText::new(&now).color(look.text)).wrap());
                ui.horizontal(|ui| {
                    if now.starts_with("Sign in") && look::small_button(ui, &look, "Open the page again").clicked() {
                        settings::open_page(samsung::SIGN_IN);
                    }
                    if look::small_button(ui, &look, "Stop").clicked() {
                        i.course.stop();
                    }
                });
            });
            ui.ctx().request_repaint_after(Duration::from_millis(200));
        } else if !i.said.is_empty() {
            egui::Frame::new().fill(look.raised).corner_radius(8).inner_margin(12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(Label::new(RichText::new(&i.said).color(look.accent_line)).wrap());
            });
        }
    }

    fn android_part(&mut self, ui: &mut Ui) {
        let (look, free) = (self.look, self.install.work.is_none());
        let androids = self.install.saved.as_ref().map(|s| s.androids.clone()).unwrap_or_default();
        heading(ui, &look, "Android TV and Google TV");
        note(ui, "For a TV or box with Android TV or Google TV. Needed once for each: it then updates itself.");
        title(ui, &look, "1. Turn on debugging");
        egui::CollapsingHeader::new("Show the steps").id_salt("debugging").show(ui, |ui| note(ui, DEBUGGING));
        title(ui, &look, "2. Find my TV");
        let (mut chosen, mut pair) = (None, None);
        ui.add_enabled_ui(free, |ui| {
            ui.horizontal_wrapped(|ui| {
                if look::small_button(ui, &look, if self.install.seen.is_some() { "Look again" } else { "Find my TV" }).clicked() {
                    self.install.seen = None;
                    self.install.pairing = None;
                    self.beside(Kind::Android, |course| {
                        course.tell("Looking for Android TVs in your network…");
                        match near::own() {
                            Some(own) => Came::Androids(near::find(&own, course)),
                            None => Came::Said("This computer isn't connected to your home network. Connect it, then try again.".into()),
                        }
                    });
                }
                for tv in self.install.seen.iter().flatten() {
                    if look::small_button(ui, &look, &tv.name).on_hover_text(&tv.ip).clicked() {
                        chosen = Some(tv.clone());
                    }
                }
            });
            if let Some(tv) = self.install.pairing.clone() {
                ui.label(format!("The 6 digits that {} shows now:", tv.name));
                ui.horizontal(|ui| {
                    let field = text(ui, &mut self.install.code, "Code", false, 110.0);
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if look::small_button(ui, &look, "Pair and install").clicked() || enter {
                        pair = Some((tv.ip.clone(), tv.pairing, self.install.code.clone()));
                    }
                });
            }
            egui::CollapsingHeader::new("Type the TV's address").id_salt("android address").show(ui, |ui| {
                note(ui, "The TV shows both on the page with the code. An older TV has no code: leave that empty, and take the address from the TV's network settings.");
                ui.horizontal(|ui| {
                    text(ui, &mut self.install.address, "For example 192.168.1.20:37123", false, 220.0);
                    text(ui, &mut self.install.code, "Code", false, 80.0);
                    if look::small_button(ui, &look, "Use this TV").clicked() {
                        let typed = self.install.address.trim().to_string();
                        let (ip, port) = typed.split_once(':').unwrap_or((&typed, ""));
                        let port: u16 = port.parse().unwrap_or(0);
                        self.install.about = Kind::Android;
                        self.install.said = match () {
                            _ if !installer::is_address(ip) => "This isn't an address. It has four numbers with dots between them.".into(),
                            _ if self.install.code.trim().is_empty() => {
                                chosen = Some(Seen { ip: ip.into(), name: String::new(), pairing: 0 });
                                String::new()
                            }
                            _ if port == 0 => "The number after the colon belongs to the address. The TV shows it with the code.".into(),
                            _ => {
                                pair = Some((ip.into(), port, self.install.code.clone()));
                                String::new()
                            }
                        };
                    }
                });
            });
        });
        if let Some(tv) = chosen {
            if tv.pairing > 0 {
                self.install.pairing = Some(tv);
                self.install.code.clear();
            } else {
                self.install.pairing = None;
                self.beside(Kind::Android, move |_| {
                    installer::choose(&tv.ip);
                    // If this computer isn't paired with it yet, that comes out at step 3.
                    Came::Said("The TV is chosen. Go on with step 3.".into())
                });
            }
        }
        if let Some((ip, port, code)) = pair {
            self.beside(Kind::Android, move |course| {
                course.tell("Pairing with the TV…");
                Came::Said(installer::pair(&ip, port, &code).map_or_else(|e| e, |()| on_android(&ip, course).unwrap_or_else(|e| e.0)))
            });
            (self.install.pairing, self.install.seen) = (None, None);
        }
        let tv = androids.last().cloned();
        title(ui, &look, "3. Install on the TV");
        ui.add_enabled_ui(free && tv.is_some(), |ui| {
            let name = match &tv {
                Some(t) if t.version.is_empty() => format!("Install on {}", t.name),
                Some(t) => format!("Update on {}", t.name),
                None => "Install on the TV".into(),
            };
            if look::button(ui, &look, None, &name, true).clicked() && let Some(tv) = tv {
                self.beside(Kind::Android, move |course| Came::Said(on_android(&tv.ip, course).unwrap_or_else(|e| e.0)));
            }
        });
        note(ui, "Gets the newest version from the project's page on GitHub. An IPanaTV that is there already keeps its watch history.");
        self.goes_on(ui, Kind::Android);
        for tv in androids.iter().filter(|t| !t.version.is_empty()) {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&tv.name).color(look.text));
                ui.weak(format!("Version {} came from this computer. The TV updates itself.", tv.version));
                if ui.add_enabled_ui(free, |ui| look::small_button(ui, &look, "Update")).inner.clicked() {
                    let ip = tv.ip.clone();
                    self.beside(Kind::Android, move |course| Came::Said(on_android(&ip, course).unwrap_or_else(|e| e.0)));
                }
                if look::small_button(ui, &look, "Remove from this list").on_hover_text("IPanaTV stays on the TV").clicked() {
                    installer::forget(&tv.id);
                    self.install.saved = None;
                }
            });
        }
    }

    fn samsung_part(&mut self, ui: &mut Ui) {
        let (look, free) = (self.look, self.install.work.is_none());
        let Some((tvs, key, own)) = self.install.saved.as_ref().map(|s| (s.samsungs.clone(), s.key, s.own.clone())) else { return };
        let now = crate::now() * 1000;
        heading(ui, &look, "Samsung TV");
        note(ui, "For Samsung TVs from 2020 or newer. Do the three steps for each TV.");
        title(ui, &look, "1. Turn on developer mode");
        egui::CollapsingHeader::new("Show the steps").id_salt("developer mode").show(ui, |ui| {
            if own.is_empty() {
                note(ui, "This computer isn't connected to your home network. Connect it, then come back here.");
                return;
            }
            note(ui, "On the TV:\n1. Open Apps. If it is part of the home screen, as on newer TVs, scroll all the way down and open App Settings.\n2. Type 12345 with the remote. If it has no numbers, open the numbers on the screen with its 123 button. A window for developer mode opens.\n3. Turn on Developer mode, and type this computer's address there:");
            ui.label(RichText::new(&own).font(bold(26.0)).color(look.text));
            note(ui, "4. Choose OK.\n5. Hold the power button on the remote until the TV restarts. Turning it off and on is not enough.\n\nLeave developer mode on afterwards: turning it off can remove the app from the TV. If this computer gets another address later, do this again with the new one. To install from your phone another time, type the phone's address there instead.");
        });
        title(ui, &look, "2. Find my TV");
        let mut chosen = None;
        ui.add_enabled_ui(free, |ui| {
            ui.horizontal_wrapped(|ui| {
                if look::small_button(ui, &look, if self.install.found.is_some() { "Look again" } else { "Find my TV" }).clicked() {
                    self.install.found = None;
                    let own = own.clone();
                    self.beside(Kind::Samsung, move |course| {
                        course.tell("Looking for Samsung TVs in your network…");
                        if own.is_empty() { Came::Said("This computer isn't connected to your home network. Connect it, then try again.".into()) } else { Came::Samsungs(samsung::find(&own, course)) }
                    });
                }
                for tv in self.install.found.iter().flatten() {
                    let name = if tv.model.is_empty() { tv.name.clone() } else { format!("{}, {}", tv.name, tv.model) };
                    if look::small_button(ui, &look, &name).on_hover_text(&tv.ip).clicked() {
                        chosen = Some(tv.ip.clone());
                    }
                }
            });
            egui::CollapsingHeader::new("Type the TV's address").id_salt("samsung address").show(ui, |ui| {
                note(ui, "The TV shows it in its settings: Connection, Network, Network status, IP settings.");
                ui.horizontal(|ui| {
                    text(ui, &mut self.install.samsung, "For example 192.168.1.20", false, 220.0);
                    if look::small_button(ui, &look, "Use this TV").clicked() {
                        let ip = self.install.samsung.trim().to_string();
                        if installer::is_address(&ip) {
                            chosen = Some(ip);
                        } else {
                            (self.install.about, self.install.said) = (Kind::Samsung, "This isn't an address. It has four numbers with dots between them.".into());
                        }
                    }
                });
            });
        });
        if let Some(ip) = chosen {
            self.beside(Kind::Samsung, move |_| {
                let Some(tv) = samsung::look(&ip) else { return Came::Said(format!("No Samsung TV answers at {ip}. Turn on the TV and check the address.")) };
                Keys::default().choose(&tv);
                Came::Said(samsung::own_address(&ip).and_then(|own| tv.lacks(&own)).unwrap_or(format!("{} is ready. Go on with step 3.", tv.name)))
            });
        }
        let tv = tvs.last().cloned();
        let (there, renew) = tv.as_ref().map_or((false, false), |t| (!t.version.is_empty(), t.is_due(now)));
        title(ui, &look, "3. Install on the TV");
        let mut start: Option<(Vec<Known>, Option<Vec<u8>>)> = None;
        ui.add_enabled_ui(free && tv.is_some(), |ui| {
            let what = if renew { "Renew and update" } else if there { "Update" } else { "Install" };
            let name = tv.as_ref().map_or("the TV", |t| t.name.as_str());
            ui.horizontal(|ui| {
                if look::button(ui, &look, None, &format!("{what} on {name}"), true).clicked() {
                    start = Some((tv.clone().into_iter().collect(), None));
                }
                if look::button(ui, &look, None, "Install from a file…", false).on_hover_text("Takes an IPanaTV file for Samsung TVs (.wgt)").clicked()
                    && let Some(file) = mine::pick(self.window, None, FILES)
                {
                    match crate::store::read(&file) {
                        Ok(b) => start = Some((tv.clone().into_iter().collect(), Some(b))),
                        Err(_) => (self.install.about, self.install.said) = (Kind::Samsung, "The file couldn't be read. Try another one.".into()),
                    }
                }
            });
        });
        note(ui, if there && !renew { "Keeps the watch history on the TV." } else if renew { "Makes a new certificate and keeps the TV's watch history. You sign in to Samsung once more." } else { "You sign in to Samsung once, in your browser. A free account is enough." });
        more(ui, "A Samsung TV only takes apps that are signed for it. IPanaTV asks Samsung for a certificate of your own, which lasts about a year. For that you sign in on Samsung's own page. IPanaTV doesn't read or keep your password, and forgets the sign-in when the certificate is there. Samsung learns the number of your TV and puts your email address into the certificate. The app comes from the project's page on GitHub.");
        self.goes_on(ui, Kind::Samsung);
        let mut installed: Vec<Known> = tvs.into_iter().filter(|t| !t.version.is_empty()).collect();
        installed.sort_by_key(|t| t.name.to_lowercase());
        for tv in &installed {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&tv.name).color(look.text));
                ui.weak(format!("Version {}, certificate {} {}", tv.version, if tv.ends > now { "until" } else { "ended on" }, date(tv.ends)));
                if ui.add_enabled_ui(free, |ui| look::small_button(ui, &look, if tv.is_due(now) { "Renew and update" } else { "Update" })).inner.clicked() {
                    start = Some((vec![tv.clone()], None));
                }
                if look::small_button(ui, &look, "Remove from this list").on_hover_text("IPanaTV stays on the TV").clicked() {
                    Keys::default().forget(tv);
                    self.install.saved = None;
                }
            });
        }
        if installed.len() > 1 && ui.add_enabled_ui(free, |ui| look::small_button(ui, &look, "Update all TVs")).inner.on_hover_text("One after the other. Turn them all on first").clicked() {
            start = Some((installed, None));
        }
        if let Some((tvs, file)) = start {
            let shared = self.sync.tv_keys();
            self.beside(Kind::Samsung, move |course| Came::Said(on_samsungs(&tvs, file, &shared, course)));
        }
        self.key_part(ui, key, free);
    }

    fn key_part(&mut self, ui: &mut Ui, key: Found, free: bool) {
        let look = self.look;
        title(ui, &look, "TV key");
        note(ui, if key == Found::Here { "Keep the key outside this computer too. If it is lost, updates delete the TV's watch history." } else { "If you have installed IPanaTV on your TV from another device, take the key from there first." });
        if key == Found::Here && self.sync.on() {
            let mut on = self.sync.shares_tv_key();
            if ui.checkbox(&mut on, "Include the TV key in your sync").on_hover_text("So you keep it if this computer is lost, and your other devices can update the TV too").changed() {
                self.sync.share_tv_key(on);
            }
        }
        ui.add_enabled_ui(free, |ui| ui.horizontal_wrapped(|ui| {
            if key == Found::Here && look::small_button(ui, &look, "Save the TV key…").clicked() {
                (self.install.ask, self.install.problem) = (Some(Ask::Save(String::new(), String::new())), String::new());
            }
            if look::small_button(ui, &look, "Restore the TV key…").on_hover_text("Takes the key from a file that you saved on this or another device").clicked()
                && let Some(file) = mine::pick(self.window, None, KINDS)
            {
                match crate::store::read(&file) {
                    Ok(b) if samsung::is_key_file(&b) => (self.install.ask, self.install.problem) = (Some(Ask::Open(b, String::new())), String::new()),
                    _ => (self.install.about, self.install.said) = (Kind::Samsung, format!("This file has no TV key in it. Choose the one named {}.", samsung::KEY_FILE)),
                }
            }
            // Those that are here already say nothing new.
            let keys = Keys::default();
            let others: Vec<String> = if self.install.saved.is_some() { self.sync.tv_keys() } else { vec![] };
            for (n, other) in others.iter().enumerate().filter(|(_, k)| key == Found::Here && others.len() < 4 && !keys.holds(k)) {
                let name = if others.len() > 2 { format!("Use key {} from your sync", n + 1) } else { "Use the key from your sync".into() };
                if look::small_button(ui, &look, &name).clicked() {
                    self.take_key(other.clone(), false);
                }
            }
            if key == Found::Damaged && look::small_button(ui, &look, "Make a new TV key").on_hover_text("Only if the old one is lost. Restore it from your file if you have one").clicked() {
                let done = Keys::default().give_up();
                self.install.said = if done { "Go on with step 3, which makes the new key. TVs with the old key take no updates from it." } else { "The old key is still there. Nothing has changed." }.into();
                (self.install.about, self.install.saved) = (Kind::Samsung, None);
            }
        }));
        more(ui, "One key is for all your TVs. It says that updates come from you. The TV takes an update only with the same key. With another one, IPanaTV has to be deleted on the TV first, and its watch history goes with it, unless the sync there is turned on. In the sync, the key is encrypted with your sync password. Whoever has both could sign apps for your TV. If you take it out of the sync, it stays on the devices that have it.");
    }

    pub(crate) fn install_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut ask) = self.install.ask.take() else { return };
        let (look, mut open) = (self.look, true);
        let busy = self.install.work.is_some();
        let modal = egui::Modal::new(egui::Id::unique("tv key")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            let (name, about, main) = match &ask {
                Ask::Save(..) => ("Password for the TV key", "At least 8 characters. Write it down: it can't be recovered.", "Save as…"),
                Ask::Open(..) => ("Password of the TV key", "The one that you chose when you saved it.", "Restore"),
                Ask::Instead(_) => ("This computer has another key", "TVs that were installed from this computer then take no more updates from it. The key that is here now is kept beside the new one.", "Use the other key"),
            };
            ui.label(RichText::new(name).font(bold(17.0)).color(look.text));
            note(ui, about);
            match &mut ask {
                Ask::Save(one, two) => {
                    text(ui, one, "Password", true, f32::INFINITY);
                    text(ui, two, "The same again", true, f32::INFINITY);
                }
                Ask::Open(_, one) => drop(text(ui, one, "Password", true, f32::INFINITY)),
                Ask::Instead(_) => {}
            }
            if !self.install.problem.is_empty() {
                ui.add(Label::new(RichText::new(&self.install.problem).color(look.alert)).wrap());
            }
            ui.horizontal(|ui| {
                if ui.add_enabled_ui(!busy, |ui| look::button(ui, &look, None, main, true)).inner.clicked() {
                    self.install.problem.clear();
                    match &mut ask {
                        Ask::Save(one, two) => match self.save_key(one, two) {
                            Ok(done) => open = !done,
                            Err(e) => self.install.problem = e,
                        },
                        Ask::Open(file, one) => {
                            let (file, password) = (file.clone(), one.clone());
                            self.beside(Kind::Samsung, move |course| {
                                course.tell("Opening the key…");
                                Came::Key(samsung::open_key(&password, &file))
                            });
                        }
                        Ask::Instead(key) => {
                            self.take_key(key.clone(), true);
                            open = false;
                        }
                    }
                }
                open &= !look::button(ui, &look, None, if matches!(ask, Ask::Instead(_)) { "Keep this one" } else { "Cancel" }, false).clicked();
            });
        });
        if open && !modal.should_close() && self.install.ask.is_none() {
            self.install.ask = Some(ask);
        }
    }

    fn save_key(&mut self, one: &str, two: &str) -> Result<bool, String> {
        if one.chars().count() < 8 {
            return Err("The password needs at least 8 characters.".into());
        }
        if one != two {
            return Err("The two passwords are not the same.".into());
        }
        let file = Keys::default().give().and_then(|k| samsung::seal_key(one, &k)).ok_or("The key can't be opened right now. Nothing is lost. Restart this computer, then try again.")?;
        let Some(to) = mine::pick(self.window, Some(samsung::KEY_FILE), KINDS) else { return Ok(false) };
        crate::store::write(&to, &file).map_err(|_| "The key couldn't be saved there. Try another place.")?;
        (self.install.about, self.install.said) = (Kind::Samsung, "TV key saved. Keep the file outside this computer too.".into());
        Ok(true)
    }
}

fn heading(ui: &mut Ui, look: &Look, text: &str) {
    ui.add_space(12.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0, look.line);
    ui.add_space(8.0);
    ui.label(RichText::new(text).font(bold(18.0)).color(look.text));
}
