//! The settings, as a page in the place of the lists. The video goes on beside it.
use crate::look::{self, ACCENTS, CONTRASTS, Rgb, THEMES, bold, plain};
use crate::playlists::Window;
use crate::{App, store, update};
use ipanatv_core::ratings;
use eframe::egui::{self, Align, Color32, Label, Layout, RichText, Sense, Stroke, StrokeKind, TextEdit, Ui, pos2, vec2};

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Appearance,
    Playback,
    Channels,
    Playlists,
    Pictures,
    Recordings,
    Devices,
    Install,
    Privacy,
    Updates,
    About,
}

const PAGES: [(Page, &str); 11] = [(Page::Appearance, "Appearance"), (Page::Playback, "Playback"), (Page::Channels, "Channels and guide"), (Page::Playlists, "Playlists"), (Page::Pictures, "Covers and descriptions"), (Page::Recordings, "Recordings"), (Page::Devices, "Backup and sync"), (Page::Install, "Install on a TV"), (Page::Privacy, "Privacy"), (Page::Updates, "Updates"), (Page::About, "About")];

/// How far the download of a new version is.
fn update_bar(ui: &mut Ui, look: &look::Look, got: u64, size: u64) {
    let mb = |b: u64| b as f64 / 1e6;
    let text = match size {
        0 => format!("{:.1} MB", mb(got)),
        s if got >= s => "Unpacking…".to_string(),
        s => format!("{:.1} of {:.1} MB", mb(got), mb(s)),
    };
    let part = if size > 0 { got as f32 / size as f32 } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().min(310.0), 4.0), Sense::hover());
    look::progress(ui.painter(), rect, part, look.accent_line, look.line);
    ui.weak(text);
}

pub fn title(ui: &mut Ui, look: &look::Look, text: &str) {
    ui.add_space(14.0);
    ui.label(RichText::new(text).font(bold(15.0)).color(look.text));
    ui.add_space(2.0);
}

/// A few words of explanation.
pub fn note(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).weak()).wrap());
}

/// What only some want to know, behind a word that opens it.
pub fn more(ui: &mut Ui, text: &str) {
    egui::CollapsingHeader::new(RichText::new("More").weak()).id_salt(text).show(ui, |ui| note(ui, text));
}

/// Opens a page in the user's own browser.
pub fn open_page(link: &str) {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    unsafe { windows_sys::Win32::UI::Shell::ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), wide(link).as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
}

fn of(rgb: Rgb) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

impl App {
    /// Gives everything the chosen colours.
    pub(crate) fn dress(&mut self) {
        let s = &self.lib.settings;
        self.look = look::Look::new(s.background, s.accent, s.contrast);
        self.over = look::Look::over_video(s.accent, s.contrast);
        let visuals = self.look.visuals();
        self.ctx.all_styles_mut(|style| style.visuals = visuals.clone());
        let theme = if self.look.dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light };
        self.ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(theme));
    }

    pub(crate) fn settings_pages(&mut self, ui: &mut Ui, page: Page) {
        let look = self.look;
        ui.spacing_mut().item_spacing.y = 2.0;
        self.heading(ui, "Settings", |_| ());
        for (p, name) in PAGES {
            if look::entry(ui, &look, name, "", p == page, 34.0).clicked() {
                self.page = Some(p);
            }
        }
    }

    pub(crate) fn settings_page(&mut self, ui: &mut Ui, page: Page) {
        let look = self.look;
        ui.horizontal(|ui| {
            let name = PAGES.iter().find(|p| p.0 == page).map_or("", |p| p.1);
            ui.label(RichText::new(name).font(bold(20.0)).color(look.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if look::button(ui, &look, None, "Done", !self.settings.accounts.is_empty()).on_hover_text("Esc").clicked() {
                    self.page = None;
                }
            });
        });
        let before = self.settings.clone();
        egui::ScrollArea::vertical().id_salt(page as u8).auto_shrink(false).show(ui, |ui| {
            ui.set_max_width((ui.available_width() - 14.0).min(640.0));
            ui.spacing_mut().item_spacing.y = 6.0;
            match page {
                Page::Appearance => self.appearance(ui),
                Page::Playback => self.playback(ui),
                Page::Channels => self.channels_page(ui),
                Page::Devices => self.devices_page(ui),
                Page::Install => self.install_page(ui),
                Page::Privacy => self.privacy_page(ui),
                Page::Playlists => {
                    let mut w: Window = std::mem::take(&mut self.playlists);
                    self.playlists_page(ui, &mut w);
                    self.playlists = w;
                }
                Page::Pictures => self.pictures(ui),
                Page::Recordings => self.recordings_page(ui),
                Page::Updates => self.update_page(ui),
                Page::About => self.about_page(ui),
            }
            ui.add_space(20.0);
        });
        if self.settings != before {
            self.unsaved = true;
            if (self.settings.background, self.settings.accent, self.settings.contrast) != (before.background, before.accent, before.contrast) {
                self.dress();
            }
        }
    }

    /// Saves changed settings, but not on every step of a slider or at every letter.
    pub(crate) fn save_settings_soon(&mut self) {
        if self.unsaved && !self.ctx.input(|i| i.pointer.any_down()) && !self.ctx.egui_wants_keyboard_input() {
            self.unsaved = false;
            self.settings.save();
        }
    }

    fn appearance(&mut self, ui: &mut Ui) {
        let look = self.look;
        title(ui, &look, "Colours");
        let chosen = (self.settings.background, self.settings.accent);
        // Each is shown in its own colours.
        let columns = ((ui.available_width() + 10.0) / 160.0).floor().clamp(2.0, 3.0);
        let size = vec2((ui.available_width() - 10.0 * (columns - 1.0)) / columns, 74.0);
        for line in THEMES.chunks(columns as usize) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for (name, background, accent) in line {
                    let on = chosen == (*background, *accent);
                    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
                    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
                    let own = look::Look::new(*background, *accent, self.settings.contrast);
                    let p = ui.painter();
                    let edge = if on { Stroke::new(2.0, look.accent_line) } else { Stroke::new(1.0, if r.hovered() { look.muted } else { look.line }) };
                    p.rect(rect, 10.0, own.bg, edge, StrokeKind::Inside);
                    look::line(p, rect.left_top() + vec2(14.0, 21.0), size.x - 24.0, name, bold(14.0), own.text);
                    let bar = egui::Rect::from_min_size(rect.left_top() + vec2(14.0, 38.0), vec2(size.x - 28.0, 22.0));
                    p.rect_filled(bar, 6.0, own.raised);
                    p.rect_filled(egui::Rect::from_min_size(bar.min + vec2(8.0, 9.0), vec2(bar.width() * 0.45, 4.0)), 2.0, own.muted);
                    p.rect_filled(egui::Rect::from_min_size(bar.right_top() + vec2(-32.0, 6.0), vec2(24.0, 10.0)), 5.0, own.accent);
                    if r.clicked() {
                        (self.settings.background, self.settings.accent) = (*background, *accent);
                    }
                }
            });
        }
        title(ui, &look, "Text contrast");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for (n, name) in CONTRASTS.iter().enumerate() {
                if look::chip(ui, &look, name, self.settings.contrast.min(2) as usize == n).clicked() {
                    self.settings.contrast = n as u8;
                }
            }
        });
        note(ui, "Makes grey texts, times and lines easier to see.");
        title(ui, &look, "Text and button size");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            // Also what Ctrl and + have set in between.
            let now = (self.ctx.zoom_factor() * 100.0).round() as u32;
            for z in store::ZOOMS {
                if look::chip(ui, &look, &format!("{z} %"), now == z).clicked() {
                    self.ctx.set_zoom_factor(z as f32 / 100.0);
                }
            }
        });
        note(ui, "You can also press Ctrl and + or −. Ctrl and 0 go back to 100 %.");
        title(ui, &look, "Accent");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for c in ACCENTS {
                let on = self.settings.accent == c;
                let (rect, r) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, "Accent colour"));
                ui.painter().circle(rect.center(), 11.0, of(c), Stroke::new(1.0, look.line));
                if on || r.hovered() {
                    ui.painter().circle_stroke(rect.center(), 15.0, Stroke::new(2.0, if on { look.accent_line } else { look.muted }));
                }
                if r.clicked() {
                    self.settings.accent = c;
                }
            }
        });
        title(ui, &look, "Your own colours");
        for (name, colour) in [("Background", &mut self.lib.settings.background), ("Accent", &mut self.lib.settings.accent)] {
            ui.horizontal(|ui| {
                look::label(ui, name, Some(110.0), 28.0);
                ui.color_edit_button_srgb(colour);
                ui.weak(format!("#{:02X}{:02X}{:02X}", colour[0], colour[1], colour[2]));
            });
        }
        note(ui, "The other colours adjust to these two, so that texts stay readable.");
        title(ui, &look, "Descriptions");
        ui.horizontal(|ui| {
            for (compact, name) in [(false, "Show descriptions"), (true, "Compact list")] {
                if look::chip(ui, &look, name, self.settings.compact == compact).clicked() {
                    self.settings.compact = compact;
                }
            }
        });
        title(ui, &look, "Show channels as");
        ui.horizontal(|ui| {
            for (guide, name) in [(false, "List"), (true, "TV guide")] {
                if look::chip(ui, &look, name, self.settings.guide_view == guide).clicked() {
                    self.settings.guide_view = guide;
                }
            }
        });
        title(ui, &look, "Show movies and series as");
        ui.horizontal(|ui| {
            for (list, name) in [(false, "Covers"), (true, "List")] {
                if look::chip(ui, &look, name, self.settings.film_list == list).clicked() {
                    self.settings.film_list = list;
                }
            }
        });
    }

    fn playback(&mut self, ui: &mut Ui) {
        let look = self.look;
        title(ui, &look, "Buffer");
        let settings = &mut self.settings;
        for (name, value, choices) in [("Live TV", &mut settings.live_buffer, store::LIVE_BUFFERS), ("Movies and episodes", &mut settings.film_buffer, store::FILM_BUFFERS)] {
            ui.horizontal_wrapped(|ui| {
                look::label(ui, name, Some(150.0), 28.0);
                for &s in choices {
                    if look::chip(ui, &look, &format!("{s} s"), *value == s).clicked() {
                        *value = s;
                    }
                }
            });
        }
        note(ui, "Raise this if the picture keeps stopping. Lower it to change channels faster.");
        more(ui, "The buffer is how many seconds of video are loaded in advance. 1 s suits a fast and steady connection, and 0.5 s may stop now and then. A large buffer doesn't help if your provider is always too slow. Changes apply from the next title you play.");
        self.pause_settings(ui);
        title(ui, &look, "Full screen");
        ui.checkbox(&mut self.settings.match_rate, "Match screen refresh rate to video");
        note(ui, "Makes motion smoother in full screen. The screen may go black for a moment.");
        title(ui, &look, "Other player");
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            if let Some(name) = self.other_player() {
                ui.label(name);
            }
            if look::small_button(ui, &look, if self.settings.other_player.is_empty() { "Choose a program…" } else { "Choose another…" }).clicked()
                && let Some(f) = crate::mine::pick(self.window, None, crate::mine::PROGRAMS)
            {
                self.settings.other_player = f.display().to_string();
            }
            if !self.settings.other_player.is_empty() && look::small_button(ui, &look, "Remove").clicked() {
                self.settings.other_player.clear();
            }
        });
        note(ui, "Adds a choice to the right-click menu to play a title in that program.");
        more(ui, "The program gets the title's link, which usually contains your login. What you watch there is not added to your watch history here.");
        title(ui, &look, "Start");
        ui.checkbox(&mut self.settings.start_last, "Start with last channel");
        note(ui, "Plays the channel you watched last when the app opens.");
        title(ui, &look, "Series");
        ui.checkbox(&mut self.settings.next_episode, "Autoplay next episode");
        title(ui, &look, "Intros, recaps and credits");
        ui.checkbox(&mut self.settings.skip_intro, "Skip intro button");
        note(ui, "Shows a button to skip intros. It can take two episodes to learn a new series.");
        more(ui, crate::tv::MORE_INTRO);
    }

    fn pictures(&mut self, ui: &mut Ui) {
        let look = self.look;
        title(ui, &look, "Covers and logos");
        ui.checkbox(&mut self.settings.images, "Show covers and logos");
        note(ui, "Loaded from the addresses in your playlist.");
        title(ui, &look, "Descriptions");
        ui.checkbox(&mut self.settings.descriptions, "Get descriptions from provider");
        note(ui, "Shows what the title you choose is about.");
        more(ui, "Each description is loaded once and saved encrypted on this computer. Missing series names are loaded the same way. Programme descriptions come with the TV guide.");
        if look::small_button(ui, &look, "Delete saved descriptions").clicked() {
            crate::info::forget();
            self.infos.clear();
            self.ratings.clear();
            self.status = "Saved descriptions deleted.".into();
        }
        title(ui, &look, "Missing information");
        note(ui, "Searches TVmaze, Wikipedia, Wikidata and, for Finnish age ratings, KAVI by title. No account needed.");
        more(ui, "Only the names and years of titles you look at are sent, never your playlist, links, login or watch history.");
        ui.checkbox(&mut self.settings.find_covers, "Find missing covers and descriptions");
        ui.checkbox(&mut self.settings.ages, "Show age ratings");
        if self.settings.ages {
            ui.horizontal(|ui| {
                look::label(ui, "Country", Some(110.0), 30.0);
                let own = if self.lib.country.is_empty() { "Same as Windows".to_string() } else { format!("Same as Windows: {}", ratings::country(&self.lib.country)) };
                let region = &mut self.lib.settings.region;
                egui::ComboBox::from_id_salt("region").width(240.0).selected_text(if region.is_empty() { own.clone() } else { ratings::country(region).to_string() }).show_ui(ui, |ui| {
                    ui.selectable_value(region, String::new(), own);
                    for (code, name) in ratings::COUNTRIES {
                        ui.selectable_value(region, code.into(), name);
                    }
                });
            });
            note(ui, "If a title has no rating in this country, another country's rating is shown with its name.");
        }
        title(ui, &look, "TMDB key (optional)");
        self.key_field(ui, true);
        note(ui, "Finds more covers, descriptions and age ratings. This product uses the TMDB API but is not endorsed or certified by TMDB.");
        title(ui, &look, "IMDb and Rotten Tomatoes scores");
        self.key_field(ui, false);
        let key = !self.settings.omdb_key.trim().is_empty();
        ui.add_enabled(key, egui::Checkbox::new(&mut self.settings.scores, "Show scores")).on_disabled_hover_text("Enter the key above first");
        note(ui, "Needs a free OMDb key, which you get by e-mail.");
        more(ui, "The free key is enough for 1,000 titles a day. Rotten Tomatoes scores are available for most movies, few series and no single episodes. IPanaTV is not connected to OMDb, IMDb or Rotten Tomatoes.");
        if let Some(problem) = self.ratings.problem.filter(|_| self.settings.ages || self.settings.scores) {
            ui.label(RichText::new(problem).color(look.accent_line));
        }
    }

    /// The only place where this key is entered, and the way to get one.
    fn key_field(&mut self, ui: &mut Ui, tmdb: bool) {
        let look = self.look;
        let s = &mut self.lib.settings;
        let (name, key, hint, page) = if tmdb { ("TMDB API key", &mut s.tmdb_key, "letters and digits", "https://www.themoviedb.org/settings/api") } else { ("OMDb API key", &mut s.omdb_key, "letters and digits", "https://www.omdbapi.com/apikey.aspx") };
        let before = key.trim().is_empty();
        ui.horizontal(|ui| {
            look::label(ui, name, Some(110.0), 30.0);
            ui.add(TextEdit::singleline(key).password(true).hint_text(hint).desired_width(240.0));
            if key.trim().is_empty() && look::small_button(ui, &look, "Get a free key").on_hover_text(page).clicked() {
                open_page(page);
            }
        });
        let now = key.trim().to_string();
        if tmdb && ratings::is_token(&now) {
            ui.label(RichText::new(ratings::TOKEN).color(look.accent_line));
        } else if tmdb && now.is_empty() {
            note(ui, "Make a free account there, then copy the “API Key” from Settings, API.");
        }
        // A key is entered for what stands below it.
        match (before, now.is_empty(), tmdb) {
            (true, false, true) if !s.find_covers && !s.ages => (s.find_covers, s.ages) = (true, true),
            (true, false, false) => s.scores = true,
            (false, true, false) => s.scores = false,
            _ => {}
        }
    }

    fn update_page(&mut self, ui: &mut Ui) {
        let look = self.look;
        title(ui, &look, "The app");
        ui.checkbox(&mut self.settings.update_check, "Check for updates automatically");
        ui.add_enabled(self.settings.update_check, egui::Checkbox::new(&mut self.settings.update_auto, "Install updates when I close the app"));
        ui.horizontal(|ui| {
            if look::small_button(ui, &look, "Check now").clicked() {
                self.updates.dismissed = false;
                self.look_for_update(true);
            }
            match self.updates.stage() {
                update::Stage::None => drop(ui.weak(format!("This is version {}.", update::VERSION))),
                update::Stage::UpToDate => drop(ui.weak("You have the latest version.")),
                update::Stage::Available(r) => drop(ui.label(format!("Version {} is available.", r.version))),
                update::Stage::Downloading(r, _) => drop(ui.label(format!("Downloading version {}…", r.version))),
                update::Stage::Ready(r) => drop(ui.label(format!("Version {} will be installed when you close the app.", r.version))),
                update::Stage::Failed(e) => drop(ui.weak(e)),
            }
        });
        let stage = self.updates.stage();
        if let update::Stage::Downloading(r, got) = &stage {
            update_bar(ui, &look, *got, r.size);
        }
        ui.horizontal_wrapped(|ui| self.update_buttons(ui, &stage));
        note(ui, "Updates come from GitHub. Nothing about you or your playlists is sent.");
        title(ui, &look, "Playlist and TV guide");
        ui.horizontal(|ui| {
            ui.label("Refresh automatically");
            egui::ComboBox::from_id_salt("refresh").width(210.0).selected_text(store::refresh_name(self.settings.refresh_hours)).show_ui(ui, |ui| {
                for h in store::REFRESH_HOURS {
                    ui.selectable_value(&mut self.settings.refresh_hours, h, store::refresh_name(h));
                }
            });
        });
        ui.horizontal(|ui| {
            for (n, name) in ["Refresh the playlist", "Refresh the TV guide"].into_iter().enumerate() {
                let free = !self.loading[n] && !self.account.link.is_empty();
                if ui.add_enabled_ui(free, |ui| look::small_button(ui, &look, name)).inner.clicked() {
                    if n == 0 { self.refresh_playlist() } else { self.refresh_guide() }
                }
            }
        });
        note(ui, "Never while something is playing.");
    }

    fn about_page(&mut self, ui: &mut Ui) {
        let look = self.look;
        ui.add_space(10.0);
        ui.label(RichText::new(format!("IPanaTV {}", update::VERSION)).font(bold(15.0)).color(look.text));
        note(ui, "IPanaTV is only a player. It includes no channels or other content and is not connected to any provider.");
        note(ui, "Your links, logins, watch history and favourites are saved encrypted on this computer. Links and logins are sent only to your provider.");
        if let [Some(window), list] = self.opened {
            let list = list.map_or(String::new(), |l| format!(", playlist after {l:.1} s"));
            note(ui, &format!("Opened in {window:.1} s{list}. If it felt longer, Windows was checking the program first."));
        }
        title(ui, &look, "Keyboard shortcuts");
        for (key, what) in [
            ("Enter", "Plays the chosen title, or opens a series"), ("Arrows", "Move in the lists"), ("Ctrl+K", "Search"), ("S", "Favourite"), ("W", "Watch next"),
            ("Backspace", "Back from a series"), ("F", "Full screen"), ("Space", "Pause"), ("← →", "10 seconds back, 30 forward"),
            ("M", "Mini player, above all other windows"), ("Page Up, Page Down", "Previous and next channel"), ("L", "The last channel"), ("1 2 3 …", "The channel with that number in the list"), ("I", "Skips the intro, recap or credits"), ("Esc", "Leaves full screen or stops"),
            ("In full screen: Enter", "The list over the picture"), ("In full screen: ↑ ↓", "Volume"),
        ] {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
            look::line(ui.painter(), rect.left_center(), 180.0, key, bold(13.5), look.text);
            look::line(ui.painter(), pos2(rect.left() + 190.0, rect.center().y), rect.width() - 190.0, what, plain(13.5), look.muted);
        }
    }

    /// Closes the app when the user has chosen to restart for an update that is ready. It opens again
    /// by itself. If something started to play meanwhile, it waits for that.
    pub(crate) fn restart_when_ready(&mut self, ctx: &egui::Context) {
        self.updates.streaming.store(self.playing.is_some(), std::sync::atomic::Ordering::Relaxed);
        if self.updates.now && self.playing.is_none() && self.lib.recorder.running().is_none() && matches!(self.updates.stage(), update::Stage::Ready(_)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// The choices for a new version: at once with a restart, or after the app has been closed.
    fn update_buttons(&mut self, ui: &mut Ui, stage: &update::Stage) {
        use update::Stage;
        let look = self.look;
        match stage {
            Stage::Available(r) if update::can_install() => {
                for (name, now, tip) in [("Update and restart", true, "Downloads and installs it, then opens the app again"), ("When I close the app", false, "Downloads it now and installs it when you close the app")] {
                    if look::button(ui, &look, None, name, now).on_hover_text(tip).clicked() {
                        self.updates.now = now;
                        let ctx = ui.ctx().clone();
                        self.updates.fetch(r.clone(), move || ctx.request_repaint());
                    }
                }
            }
            Stage::Available(_) => drop(ui.weak(format!("Get it from {}", update::PAGE))),
            Stage::Downloading(..) => {
                ui.checkbox(&mut self.updates.now, "Restart when it is ready").on_hover_text("Waits if something is playing");
            }
            Stage::Ready(_) if self.lib.recorder.running().is_some() => drop(ui.weak("Installed when you close the app, after the recording.")),
            Stage::Ready(_) if look::button(ui, &look, None, "Restart now", true).on_hover_text("Installs the update and opens the app again. Your place is kept").clicked() => {
                if self.playing.is_some() {
                    self.close_player();
                }
                self.updates.now = true;
            }
            _ => {}
        }
    }

    /// A small message in the corner away from the video. It never takes the keyboard.
    pub(crate) fn update_toast(&mut self, ctx: &egui::Context) {
        use update::Stage;
        let look = self.look;
        let stage = self.updates.stage();
        if self.updates.dismissed || self.page == Some(Page::Updates) {
            return;
        }
        let text = match &stage {
            Stage::Available(r) => format!("IPanaTV {} is available", r.version),
            Stage::Downloading(r, _) => format!("Downloading IPanaTV {}…", r.version),
            Stage::Ready(r) => format!("IPanaTV {} will be installed when you close the app", r.version),
            Stage::Failed(e) => e.clone(),
            Stage::None | Stage::UpToDate => return,
        };
        egui::Area::new(egui::Id::unique("update")).anchor(egui::Align2::LEFT_BOTTOM, [84.0, -40.0]).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(12).show(ui, |ui| {
                ui.set_max_width(330.0);
                ui.label(text);
                if let Stage::Downloading(r, got) = &stage {
                    update_bar(ui, &look, *got, r.size);
                }
                ui.horizontal_wrapped(|ui| {
                    self.update_buttons(ui, &stage);
                    self.updates.dismissed = look::button(ui, &look, None, if matches!(stage, Stage::Available(_)) { "Later" } else { "OK" }, false).clicked();
                });
            });
        });
    }
}
