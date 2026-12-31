//! Covers and channel logos: loaded only when they come into view, shrunk, and cached on disk.
use crate::accounts::Account;
use crate::finder::{self, About};
use crate::{data, net, store};
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use std::collections::HashMap;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, mpsc};

const WORKERS: usize = 6;
const SIZE: (u32, u32) = (240, 360);
/// Images kept in memory, and the size of the disk cache.
const KEEP: usize = 160;
const DISK: u64 = 200_000_000;

enum Image {
    Loading,
    Missing,
    Ready(TextureHandle, u64),
}

type Finds = Arc<(Mutex<Vec<(About, String)>>, Condvar)>;
type Queue = Arc<(Mutex<Vec<String>>, Condvar)>;

pub struct Images {
    ctx: egui::Context,
    known: HashMap<String, Image>,
    queue: Queue,
    inbox: mpsc::Receiver<(String, Option<ColorImage>)>,
    tick: u64,
    pub enabled: bool,
    finds: Finds,
    /// Look for missing covers elsewhere, with this TMDB key if there is one.
    find: Option<String>,
    /// Only used to make sure that no image request carries the login elsewhere.
    pub account: Account,
}

fn folder() -> PathBuf {
    store::folder().join("images")
}

/// A cover from a public database. That there is none is remembered for a month, as an empty file.
fn find(about: &About, key: &str) -> Option<ColorImage> {
    let id = about.id(key);
    let file = folder().join(format!("{:016x}", data::hash(&id)));
    if let Ok(m) = std::fs::metadata(&file) {
        let old = m.modified().ok().and_then(|t| t.elapsed().ok()).is_none_or(|age| age.as_secs() > 30 * 86_400);
        if m.len() > 0 {
            return load_as(&id, "");
        } else if !old {
            return None;
        }
    }
    // Both services limit how often they may be asked.
    std::thread::sleep(std::time::Duration::from_millis(600));
    match finder::find(about, key) {
        Ok(Some(link)) => load_as(&id, &link),
        Ok(None) => {
            let _ = std::fs::write(&file, b"");
            None
        }
        Err(_) => None,
    }
}

fn load(url: &str) -> Option<ColorImage> {
    load_as(url, url)
}

/// Loads an image and keeps it under the name `id`.
fn load_as(id: &str, url: &str) -> Option<ColorImage> {
    let file = folder().join(format!("{:016x}", data::hash(id)));
    let cached = std::fs::read(&file).ok().and_then(|b| decode(&b));
    let image = match cached {
        Some(i) => i,
        None => {
            let mut i = decode(&net::image(url)?)?;
            if i.width() > SIZE.0 || i.height() > SIZE.1 {
                i = i.thumbnail(SIZE.0, SIZE.1);
            }
            // Photos as JPEG, logos with transparency as PNG.
            let (i, format) = if i.color().has_alpha() { (DynamicImage::from(i.into_rgba8()), ImageFormat::Png) } else { (DynamicImage::from(i.into_rgb8()), ImageFormat::Jpeg) };
            let mut bytes = vec![];
            if i.write_to(&mut Cursor::new(&mut bytes), format).is_ok() {
                let _ = std::fs::write(&file, bytes);
            }
            i
        }
    };
    let size = [image.width() as usize, image.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, &image.into_rgba8()))
}

fn decode(bytes: &[u8]) -> Option<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(8000), Some(8000), Some(100_000_000));
    reader.limits(limits);
    // A malformed image must not take the app down.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reader.decode().ok())).ok()?
}

/// Removes the oldest images when the disk cache has grown too large.
fn tidy() {
    let _ = std::fs::create_dir_all(folder());
    let Ok(list) = std::fs::read_dir(folder()) else { return };
    let mut files: Vec<_> = list.flatten().filter_map(|f| f.metadata().ok().map(|m| (m.modified().ok(), m.len(), f.path()))).collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let mut total = 0;
    for (_, len, path) in files {
        total += len;
        if total > DISK {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Images {
    pub fn new(ctx: egui::Context) -> Self {
        let queue: Queue = Default::default();
        let (out, inbox) = mpsc::channel();
        std::thread::spawn(tidy);
        for _ in 0..WORKERS {
            let (queue, out, ctx) = (queue.clone(), out.clone(), ctx.clone());
            std::thread::spawn(move || {
                loop {
                    let url = {
                        let mut list = queue.0.lock().unwrap();
                        // Newest first: what is on screen now matters more than what scrolled past.
                        loop {
                            match list.pop() {
                                Some(u) => break u,
                                None => list = queue.1.wait(list).unwrap(),
                            }
                        }
                    };
                    let image = load(&url);
                    if out.send((url, image)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        // One at a time, so that a slow database never holds up the provider's own images.
        let finds: Finds = Default::default();
        let (todo, wake) = (finds.clone(), ctx.clone());
        std::thread::spawn(move || {
            loop {
                let (about, key) = {
                    let mut list = todo.0.lock().unwrap();
                    loop {
                        match list.pop() {
                            Some(f) => break f,
                            None => list = todo.1.wait(list).unwrap(),
                        }
                    }
                };
                let image = find(&about, &key);
                if out.send((about.id(&key), image)).is_err() {
                    return;
                }
                wake.request_repaint();
            }
        });
        Self { ctx, finds, find: None, known: HashMap::new(), queue, inbox, tick: 0, enabled: true, account: Account::default() }
    }

    /// Call once per frame.
    pub fn update(&mut self) {
        self.tick += 1;
        while let Ok((url, image)) = self.inbox.try_recv() {
            let state = image.map_or(Image::Missing, |i| Image::Ready(self.ctx.load_texture("cover", i, TextureOptions::LINEAR), self.tick));
            self.known.insert(url, state);
        }
        let mut ages: Vec<u64> = self.known.values().filter_map(|i| if let Image::Ready(_, t) = i { Some(*t) } else { None }).collect();
        if ages.len() > KEEP {
            ages.sort_unstable();
            let limit = ages[ages.len() - KEEP].min(self.tick - 1);
            self.known.retain(|_, i| !matches!(i, Image::Ready(_, t) if *t < limit));
        }
    }

    pub fn get(&mut self, url: &str) -> Option<TextureHandle> {
        if !self.enabled || !data::is_web_link(url) || self.account.leaks(url) {
            return None;
        }
        match self.known.get_mut(url) {
            Some(Image::Ready(texture, used)) => {
                *used = self.tick;
                Some(texture.clone())
            }
            Some(_) => None,
            None => {
                self.known.insert(url.into(), Image::Loading);
                let mut list = self.queue.0.lock().unwrap();
                list.push(url.into());
                if list.len() > 100 {
                    // Scrolled past long ago. Forget it, so it is asked for again if it returns.
                    self.known.remove(&list.remove(0));
                }
                self.queue.1.notify_one();
                None
            }
        }
    }

    /// Sets whether to look for missing covers elsewhere.
    pub fn set_find(&mut self, key: Option<&str>) {
        if self.find.as_deref() != key {
            self.find = key.map(str::to_string);
            self.finds.0.lock().unwrap().clear();
            self.known.retain(|k, _| !k.starts_with("find:"));
        }
    }

    /// The title's own image, or else one that is found by its name.
    fn cover(&mut self, url: &str, about: impl FnOnce() -> Option<About>) -> Option<TextureHandle> {
        if let Some(t) = self.get(url) {
            return Some(t);
        }
        let failed = !data::is_web_link(url) || matches!(self.known.get(url), Some(Image::Missing));
        let key = self.find.clone().filter(|_| self.enabled && failed)?;
        let about = about()?;
        let id = about.id(&key);
        match self.known.get_mut(&id) {
            Some(Image::Ready(texture, used)) => {
                *used = self.tick;
                Some(texture.clone())
            }
            Some(_) => None,
            None => {
                self.known.insert(id, Image::Loading);
                let mut list = self.finds.0.lock().unwrap();
                list.push((about, key));
                if list.len() > 60 {
                    let (old, key) = list.remove(0);
                    self.known.remove(&old.id(&key));
                }
                self.finds.1.notify_one();
                None
            }
        }
    }

    /// What became of looking for a cover elsewhere, if there is none.
    fn sought(&self, about: Option<About>) -> &'static str {
        let state = self.find.as_ref().zip(about).and_then(|(key, about)| self.known.get(&about.id(key)));
        match state {
            Some(Image::Loading) => "Looking for a cover…",
            Some(Image::Missing) => "No cover found",
            _ => "",
        }
    }

    /// Draws the image inside `rect`, or the first letter of the title while there is none.
    pub fn paint(&mut self, ui: &egui::Ui, look: &crate::look::Look, rect: egui::Rect, url: &str, title: &str, about: impl Fn() -> Option<About>) {
        match self.cover(url, &about) {
            Some(t) => {
                let size = t.resolution_vec2();
                let fit = size * (rect.width() / size.x).min(rect.height() / size.y);
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                let at = egui::Rect::from_center_size(rect.center(), fit);
                ui.painter().add(egui::epaint::RectShape::filled(at, 5.0, egui::Color32::WHITE).with_texture(t.id(), uv));
            }
            None => {
                ui.painter().rect_filled(rect, 6.0, if look.dark { look.raised } else { look.line });
                let letter = title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                let font = egui::FontId::proportional(rect.height().min(rect.width()) * 0.5);
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, letter, font, look.muted);
                if rect.width() >= 100.0 && rect.height() > rect.width() {
                    ui.painter().text(rect.center_bottom() - egui::vec2(0.0, 10.0), egui::Align2::CENTER_BOTTOM, self.sought(about()), egui::FontId::proportional(11.0), look.muted);
                }
            }
        }
    }
}
