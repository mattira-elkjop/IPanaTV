//! The core for the Android app: what `Core.kt` calls, and Android's safe for the key.
#![cfg(target_os = "android")]
use ipanatv_core::{accounts::{Account, Kind}, data::{self, Playlist}, drive::Step, finder, installer::{self, Course, Trouble}, media::{Details, Flow, Help}, names::{self, Names}, net, phone::{Kind as Field, Phone}, portal, rates, recorder::Recorder, rewind::{self, Mode, Rewind}, schedule::Schedule, secret::{self, Closed, Keeper}, store, takeover, tv::{self, About, Deed, Offer, Place, Play, Soon, Then, Tick, Tv}, now};
use jni::objects::{GlobalRef, JByteArray, JClass, JFloatArray, JLongArray, JObject, JObjectArray, JString, JValue};
use jni::sys::{jboolean, jbyteArray, jfloat, jint, jintArray, jlong, jobjectArray, jstring};
use jni::{JNIEnv, JavaVM};
use std::sync::{Mutex, MutexGuard, TryLockError, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

static TV: Mutex<Option<Tv>> = Mutex::new(None);
/// A newer playlist that waits to be shown.
static NEWER: Mutex<Option<(String, Playlist)>> = Mutex::new(None);
/// Names of series that were found, and wait for the same.
static NAMES: Mutex<Option<(String, Names)>> = Mutex::new(None);
/// How the channel plays that is watched. It has a lock of its own, because the screen asks all the time.
static FLOW: Mutex<Option<Flow>> = Mutex::new(None);
/// Something plays, so the search for names has to end.
static STOP: AtomicBool = AtomicBool::new(false);

fn locked<T>(m: &'static Mutex<Option<T>>) -> MutexGuard<'static, Option<T>> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn with<T>(work: impl FnOnce(&mut Tv) -> T) -> T {
    work(locked(&TV).get_or_insert_default())
}

/// For what the screen asks while it draws: nothing, if something slow is going on.
fn quickly<T>(work: impl FnOnce(&mut Tv) -> T) -> Option<T> {
    for _ in 0..8 {
        match TV.try_lock() {
            Ok(mut tv) => return Some(work(tv.get_or_insert_default())),
            Err(TryLockError::Poisoned(e)) => return Some(work(e.into_inner().get_or_insert_default())),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(2)),
        }
    }
    None
}

/// `Safe.kt`, which uses Android's Keystore.
struct Safe {
    vm: JavaVM,
    class: GlobalRef,
}

impl Safe {
    fn call(&self, method: &str, data: &[u8]) -> Option<Vec<u8>> {
        let mut env = self.vm.attach_current_thread().ok()?;
        let input = env.byte_array_from_slice(data).ok()?;
        let class: &JClass = self.class.as_obj().into();
        let out = env.call_static_method(class, method, "([B)[B", &[JValue::Object(&input)]).and_then(|v| v.l());
        let Ok(out) = out else {
            let _ = env.exception_clear();
            return None;
        };
        if out.is_null() {
            return None;
        }
        env.convert_byte_array(JByteArray::from(out)).ok()
    }
}

impl Keeper for Safe {
    fn protect(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.call("protect", key).filter(|k| !k.is_empty())
    }
    fn unprotect(&self, sealed: &[u8]) -> Result<Vec<u8>, Closed> {
        // Nothing: not now. Empty: never again.
        match self.call("unprotect", sealed) {
            None => Err(Closed::ForNow),
            Some(k) if k.is_empty() => Err(Closed::ForGood),
            Some(k) => Ok(k),
        }
    }
}

fn text(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(Into::into).unwrap_or_default()
}

fn give(env: &JNIEnv, s: &str) -> jstring {
    env.new_string(s).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

fn strings(env: &mut JNIEnv, all: &[String]) -> jobjectArray {
    let make = |env: &mut JNIEnv| {
        let array = env.new_object_array(all.len() as i32, "java/lang/String", JObject::null())?;
        for (n, s) in all.iter().enumerate() {
            let s = env.new_string(s)?;
            env.set_object_array_element(&array, n as i32, &s)?;
            env.delete_local_ref(s)?;
        }
        Ok::<_, jni::errors::Error>(array.into_raw())
    };
    make(env).unwrap_or(std::ptr::null_mut())
}

fn numbers(env: &JNIEnv, all: &[i32]) -> jintArray {
    let make = || {
        let array = env.new_int_array(all.len() as i32)?;
        env.set_int_array_region(&array, 0, all)?;
        Ok::<_, jni::errors::Error>(array.into_raw())
    };
    make().unwrap_or(std::ptr::null_mut())
}

/// Fields that belong together, with this between them. Titles never contain it: it is taken out.
const APART: char = '\u{1f}';

fn fields<const N: usize>(all: [&str; N]) -> String {
    all.map(|f| f.replace(APART, " ")).join("\u{1f}")
}

fn yes(b: bool) -> &'static str {
    if b { "1" } else { "" }
}

fn row_from(n: jint) -> usize {
    usize::try_from(n).unwrap_or(0)
}

/// Declares a function that `Core.kt` calls. A mistake in the core must not take the app down in the
/// middle of a film, so a panic is answered with what `$none` says.
macro_rules! export {
    ($(#[$doc:meta])* fn $name:ident($env:ident $(, $arg:ident: $kind:ty)*) -> $out:ty, or $none:expr, $body:block) => {
        $(#[$doc])*
        #[unsafe(no_mangle)]
        #[allow(unused_mut)]
        extern "system" fn $name(mut $env: JNIEnv, _: JObject $(, $arg: $kind)*) -> $out {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| $body)).unwrap_or($none)
        }
    };
}

const NOTHING: *mut jni::sys::_jobject = std::ptr::null_mut();

export! {
    /// Before anything else. 0 without a playlist, 1 with one, and 2 if what is saved can't be opened now.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_start(env, folder: JString, safe: JClass) -> jint, or 2, {
        let folder = text(&mut env, &folder);
        if !prepare(&mut env, folder, safe) {
            return 2;
        }
        with(|tv| tv.open().is_some() as jint)
    }
}

/// Whether what is saved can be read now.
fn prepare(env: &mut JNIEnv, folder: String, safe: JClass) -> bool {
    if let (Ok(vm), Ok(class)) = (env.get_java_vm(), env.new_global_ref(safe)) {
        store::keep_in(folder.into());
        secret::protect_with(Box::new(Safe { vm, class }));
    }
    secret::ready(&store::folder())
}

export! {
    /// Only what planned recordings need: the device may have woken up just for one, without a screen.
    /// They begin by themselves from then on. Before this nothing else about recordings may be asked.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_schedule(env, folder: JString, safe: JClass) -> jboolean, or 0, {
        let folder = text(&mut env, &folder);
        let good = prepare(&mut env, folder, safe);
        if good {
            Schedule::the();
        }
        good as jboolean
    }
}

export! {
    /// When the device has to be awake next, in seconds, or 0.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_wakeAt(_env) -> jlong, or 0, {
        Schedule::the().wake_at(now()).unwrap_or(0)
    }
}

export! {
    /// At the start: whether this is a phone or tablet.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_isPhone(_env, on: jboolean) -> (), or (), {
        ipanatv_core::store::IS_PHONE.store(on != 0, std::sync::atomic::Ordering::Relaxed);
    }
}

export! {
    /// Keeps what has to be told while the app is closed. Only with the lists open.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_keepReminders(_env) -> (), or (), {
        with(|tv| ipanatv_core::remind::keep(&tv.lib, now()));
    }
}

export! {
    /// When the next reminder is due while the app is closed, in seconds, or 0.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_remindAt(_env) -> jlong, or 0, {
        ipanatv_core::remind::next().unwrap_or(0)
    }
}

export! {
    /// What is due now, two lines of text each: a title, and when it starts. It is told once.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_reminders(env) -> jstring, or NOTHING, {
        let all: Vec<String> = ipanatv_core::remind::due(now()).iter().map(|c| { let (title, when) = c.text(); fields([&title, &when]) }).collect();
        give(&env, &all.join("\u{1e}"))
    }
}

export! {
    /// Whether the user wants reminders while the app is closed.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_remindsClosed(_env) -> jboolean, or 0, {
        with(|tv| tv.lib.settings.remind_closed()) as jboolean
    }
}

export! {
    /// What the device has to stay awake for although nothing is being recorded, or nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_duty(env) -> jstring, or NOTHING, {
        give(&env, &Schedule::the().duty(now()).unwrap_or_default())
    }
}

export! {
    /// Whether something that is planned needs the screen, which tells what plays. First the seconds
    /// until the next question, then: nothing, or `ask` with the heading of a menu that is ready, or
    /// `way` or `same` with a number: let go of the connection and call `madeWay`. With `same` the
    /// channel goes on from the recording.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_planned(env, playing: JString) -> jstring, or NOTHING, {
        let playing = text(&mut env, &playing);
        let soon = with(|tv| tv.planned(&playing));
        let wait = Schedule::the().patience().to_string();
        let (what, more) = match soon {
            Soon::Nothing => ("", String::new()),
            Soon::Asks(heading) => ("ask", heading),
            Soon::MakeWay(id, same) => (if same { "same" } else { "way" }, id.to_string()),
        };
        give(&env, &fields([&wait, what, &more]))
    }
}

export! {
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_madeWay(_env, id: jlong) -> (), or (), {
        Schedule::the().made_way(id)
    }
}

export! {
    /// Adds a playlist and shows it, if it can be fetched. Returns what is wrong, or nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_add(env, link: JString, user: JString, password: JString, guide: JString) -> jstring, or NOTHING, {
        let [link, user, password, guide] = [link, user, password, guide].map(|s| text(&mut env, &s));
        // A MAC address without a password is for a portal.
        let portal = password.trim().is_empty() && portal::mac(&user).is_some();
        let mut new = Account::new(if portal { Kind::Portal } else if user.trim().is_empty() { Kind::M3u } else { Kind::Xtream });
        (new.link, new.user, new.password, new.guide) = (link, user, password, guide);
        let done = new.check().map_err(str::to_string).and_then(|_| {
            let new = with(|tv| tv.known_as(new));
            let list = net::fetch_playlist(&new)?;
            with(|tv| tv.use_account(new, list));
            Ok(())
        });
        give(&env, &done.err().unwrap_or_default())
    }
}

export! {
    /// Shows the playlist as it is saved, or fetches it if that can't be. Returns what is wrong, or nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_load(env, key: JString) -> jstring, or NOTHING, {
        let key = text(&mut env, &key);
        let account = with(|tv| tv.lib.account.clone());
        let list = net::read_playlist(&account).or_else(|_| net::fetch_playlist(&account));
        give(&env, &list.map(|l| with(|tv| tv.take(l, &key))).err().unwrap_or_default())
    }
}

export! {
    /// Goes to the next of several playlists. Returns what is wrong, or nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_other(env) -> jstring, or NOTHING, {
        let Some(account) = with(|tv| tv.next_account()) else { return give(&env, "") };
        let list = net::read_playlist(&account).or_else(|_| net::fetch_playlist(&account));
        give(&env, &list.map(|l| with(|tv| tv.use_account(account, l))).err().unwrap_or_default())
    }
}

export! {
    /// Whether the playlist should be fetched again now.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_due(_env, starting: jboolean) -> jboolean, or 0, {
        with(|tv| tv.due(starting != 0)) as jboolean
    }
}

export! {
    /// Fetches the playlist again, beside whatever else goes on. `take` shows it then. Returns
    /// what is wrong, or nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_fetch(env) -> jstring, or NOTHING, {
        let account = with(|tv| tv.lib.account.clone());
        let problem = match net::fetch_playlist(&account) {
            Ok(list) => {
                *locked(&NEWER) = Some((account.id.clone(), list));
                String::new()
            }
            Err(e) => {
                let e = format!("Could not refresh the playlist: {e}. The earlier copy is kept.");
                with(|tv| tv.tell(e.clone()));
                e
            }
        };
        if let Some(end) = net::fetch_expiry(&account) {
            with(|tv| if tv.lib.account.id == account.id { tv.expires(end) });
        }
        give(&env, &problem)
    }
}

export! {
    /// Shows what was fetched. `key` is the title that is chosen now: returns its row, or -1 if there was nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_take(env, key: JString) -> jint, or -1, {
        let key = text(&mut env, &key);
        let Some((id, list)) = locked(&NEWER).take() else { return -1 };
        with(|tv| {
            if tv.lib.account.id != id {
                return -1;
            }
            tv.tell("The playlist is up to date.".into());
            tv.take(list, &key) as jint
        })
    }
}

export! {
    /// Whether the TV guide should be fetched again now.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_guideDue(_env, starting: jboolean) -> jboolean, or 0, {
        with(|tv| tv.guide_due(starting != 0)) as jboolean
    }
}

export! {
    /// Takes the saved TV guide into use, or with `fetch` a new one. This is slow, beside whatever
    /// else goes on. Returns what is wrong, or nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_guide(env, fetch: jboolean) -> jstring, or NOTHING, {
        let (account, links) = with(|tv| (tv.lib.account.clone(), tv.lib.account.guide_links(&tv.lib.playlist.guide_link)));
        let got = if fetch != 0 { net::fetch_guides(&account, &links) } else { net::read_guides(&account) };
        let problem = match got {
            Ok(guide) => {
                with(|tv| if tv.lib.account.id == account.id { if fetch != 0 { tv.take_guide(guide) } else { tv.take_saved_guide(guide) } });
                String::new()
            }
            Err(e) => e,
        };
        give(&env, &problem)
    }
}

export! {
    /// Looks for the names of series that have none, in the provider's lists. Slow. Whether there
    /// may be some for `named`.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_findNames(_env) -> jboolean, or 0, {
        STOP.store(false, Ordering::Relaxed);
        let Some((account, had, (wanted, known))) = with(|tv| tv.nameless().map(|w| (tv.lib.account.clone(), tv.lib.names.clone(), w))) else { return 0 };
        let found = names::search(&account, had.clone(), wanted, &known, &STOP);
        let new = found != had;
        if new {
            *locked(&NAMES) = Some((account.id, found));
        }
        new as jboolean
    }
}

export! {
    /// Shows those names. `key` is the title that is chosen now: returns its row, or -1 if nothing has changed.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_named(env, key: JString) -> jint, or -1, {
        let key = text(&mut env, &key);
        let Some((id, names)) = locked(&NAMES).take() else { return -1 };
        with(|tv| if tv.lib.account.id == id { tv.take_names(names, &key).map_or(-1, |r| r as jint) } else { -1 })
    }
}

export! {
    /// The country that the device is in, as "FI", or nothing. Its time zone tells that.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_country(env, code: JString) -> (), or (), {
        let code = text(&mut env, &code);
        with(|tv| tv.lib.country = code);
    }
}

export! {
    /// Whether the provider has to be asked for the episodes of the open series.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_unknown(_env) -> jboolean, or 0, {
        with(|tv| tv.unknown().is_some()) as jboolean
    }
}

export! {
    /// Asks for them, which takes a while. Whether they could be fetched.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_fetchEpisodes(_env) -> jboolean, or 0, {
        let Some((account, ids)) = with(|tv| Some((tv.lib.account.clone(), tv.unknown()?))) else { return 0 };
        ipanatv_core::episodes::fetch(&account, &ids) as jboolean
    }
}

export! {
    /// Shows them. Returns the row to choose, or -1 if another list is open.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_filled(_env, fetched: jboolean) -> jint, or -1, {
        with(|tv| tv.fill(fetched != 0)).map_or(-1, |r| r as jint)
    }
}

export! {
    /// The channel to begin with, if the user wants that, or nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_firstChannel(env) -> jstring, or NOTHING, {
        play(&env, |tv| tv.first_channel())
    }
}

export! {
    /// Lets go of what was fetched, to have the memory for a film. It is saved: `load` shows it later.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_drop(_env) -> (), or (), {
        *locked(&NEWER) = None;
    }
}

export! {
    /// The colours: background, panel, raised, line, text, muted, accent, accent as a line, on the accent, alert, accent over the picture. Then the size of everything in percent, how it is used, and less important texts over the picture.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_colours(env) -> jintArray, or NOTHING, {
        let (c, size, hand) = with(|tv| (tv.colours(), tv.size(), tv.lib.settings.hand));
        let all = [c.bg, c.panel, c.raised, c.line, c.text, c.muted, c.accent, c.accent_line, c.ink, c.alert, c.on_picture()];
        let whole = |[r, g, b]: [u8; 3]| i32::from_be_bytes([255, r, g, b]);
        numbers(&env, &all.map(whole).into_iter().chain([(size * 100.0).round() as i32, hand as i32, whole(c.soft)]).collect::<Vec<_>>())
    }
}

export! {
    /// The place that is shown, and for every place whether it has anything: 2 if that is news.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_places(env) -> jintArray, or NOTHING, {
        let all = with(|tv| std::iter::once(tv.place() as i32).chain(Place::EVERY.map(|p| tv.has(p) as i32 + (p == Place::Series && (!tv.lib.news().is_empty() || tv.lib.favourite_news())) as i32)).collect::<Vec<_>>());
        numbers(&env, &all)
    }
}

export! {
    /// Goes to a place as it was left, and returns the row to choose.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_go(_env, place: jint) -> jint, or 0, {
        Place::EVERY.get(row_from(place)).map_or(0, |place| with(|tv| tv.go(*place) as jint))
    }
}

export! {
    /// Remembers this row, before another place is opened or the app is left.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_rest(env, row: jint, key: JString) -> (), or (), {
        let key = text(&mut env, &key);
        with(|tv| tv.rest(row_from(row), &key));
    }
}

export! {
    /// Opens the lists where they were left, once. Returns the row to choose.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_resume(_env) -> jint, or 0, {
        with(|tv| tv.resume() as jint)
    }
}

export! {
    /// Looks for titles with these words.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_search(env, words: JString) -> (), or (), {
        let words = text(&mut env, &words);
        with(|tv| tv.search(&words));
    }
}

export! {
    /// Looks for titles with these words in the place that is open. Without words the lists are as before.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_findHere(env, words: JString) -> (), or (), {
        let words = text(&mut env, &words);
        with(|tv| tv.find_here(&words));
    }
}

export! {
    /// Which entries beside the list have these words, by their numbers with commas between them.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_sideWith(env, words: JString) -> jstring, or NOTHING, {
        let words = text(&mut env, &words);
        let all: Vec<String> = with(|tv| tv.side_with(&words)).iter().map(usize::to_string).collect();
        give(&env, &all.join(","))
    }
}

export! {
    /// The name of the field that opens the search from the lists, or nothing, and whether a category is open that
    /// it had found. While it is open also its name, the words, the heading of the titles, how many ticks it has,
    /// those, and the categories that were found.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_seek(env) -> jobjectArray, or NOTHING, {
        let all = with(|tv| {
            let mut all = vec![tv.seeks(), yes(tv.is_sought()).into()];
            if let Some(s) = tv.sought() {
                all.extend([s.name, s.words, s.heading, s.ticks.len().to_string()]);
                all.extend(s.ticks.iter().map(|(tick, name, on)| fields([name, yes(*on), yes(matches!(tick, Tick::Only | Tick::Wide))])));
                all.extend(s.groups.iter().map(|g| fields([&g.name, &g.note, "", ["", "1", "2"][g.lock as usize]])));
            }
            all
        });
        strings(&mut env, &all)
    }
}

export! {
    /// Opens it from the categories or from the titles, with the title that is chosen.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_seekFrom(env, groups: jboolean, row: jint, key: JString) -> (), or (), {
        let key = text(&mut env, &key);
        with(|tv| tv.seek(groups != 0, row_from(row), &key));
    }
}

export! {
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_seekWords(env, words: JString) -> (), or (), {
        let words = text(&mut env, &words);
        with(|tv| tv.seek_words(&words));
    }
}

export! {
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_seekTick(_env, n: jint) -> (), or (), {
        with(|tv| tv.seek_tick(row_from(n)));
    }
}

export! {
    /// Opens a category that was found. `seekAgain` leads back to what was found.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_seekOpen(_env, n: jint) -> jint, or 0, {
        with(|tv| tv.seek_open(row_from(n)) as jint)
    }
}

export! {
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_seekAgain(_env) -> (), or (), {
        with(|tv| tv.seek_again());
    }
}

export! {
    /// Closes the search. Returns the row that was chosen before it.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_seekEnd(_env) -> jint, or 0, {
        with(|tv| tv.seek_end() as jint)
    }
}

export! {
    /// What stands beside the list: name, note, and whether it has news.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_side(env) -> jobjectArray, or NOTHING, {
        let all: Vec<String> = with(|tv| tv.side()).iter().map(|s| fields([&s.name, &s.note, yes(s.news), ["", "1", "2"][s.lock as usize]])).collect();
        strings(&mut env, &all)
    }
}

export! {
    /// Shows what an entry beside the list stands for, and returns the row to choose.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_chooseSide(_env, n: jint) -> jint, or 0, {
        with(|tv| tv.choose_side(row_from(n)) as jint)
    }
}

export! {
    /// Moves an entry beside the list up or down. Returns where it is then.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_carry(_env, n: jint, down: jboolean) -> jint, or n, {
        with(|tv| tv.carry(row_from(n), down != 0) as jint)
    }
}

export! {
    /// The list: how many rows, 1 if it shows covers or 2 for channels along the time, and which entry beside it is shown. Then the
    /// rows that are headings.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_list(env, row: jint) -> jintArray, or NOTHING, {
        let all = with(|tv| [tv.lib.rows.len(), tv.covers() as usize + 2 * tv.guides() as usize, tv.side_at(row_from(row))].into_iter().chain(tv.headings()).map(|n| n as i32).collect::<Vec<_>>());
        numbers(&env, &all)
    }
}

export! {
    /// The entry beside the list that goes with a row, while a series is open.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_sideAt(_env, row: jint) -> jint, or -1, {
        quickly(|tv| tv.side_at(row_from(row)) as jint).unwrap_or(-1)
    }
}

export! {
    /// What a row says: key, number, title, beside it, at the right, below, how far in thousandths,
    /// favourite, new, whether there is room for a picture, its address, watched to the end, and what
    /// its cover says at the corner, whether the provider keeps what it shows, and whether it starts a film,
    /// an episode or a recording. Null while the core is busy.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_row(env, n: jint) -> jstring, or NOTHING, {
        let row = quickly(|tv| {
            let l = tv.line(row_from(n))?;
            let part = l.part.map_or(String::new(), |p| ((p * 1000.0) as i32).to_string());
            let logo = l.logo.as_deref().map_or(String::new(), |own| tv.picture(row_from(n), own));
            Some(fields([&tv.key_at(row_from(n)), &l.number, &l.title, &l.sub, &l.end, l.text.as_deref().unwrap_or(""), &part, yes(l.star == Some(true)), yes(l.new), yes(l.logo.is_some()), &logo, yes(l.done), &l.badge, yes(l.keeps), yes(tv.starts(row_from(n)))]))
        });
        match row {
            Some(row) => give(&env, &row.unwrap_or_default()),
            None => NOTHING,
        }
    }
}

fn about(env: &JNIEnv, a: About) -> jstring {
    let part = a.part.map_or(String::new(), |p| ((p * 1000.0) as i32).to_string());
    give(env, &fields([&a.title, &a.facts, &a.text, yes(a.waiting), &part]))
}

export! {
    /// What a title is about, or the open series if the row is less than nothing: title, facts, text,
    /// whether more is on its way, and how far a programme has come in thousandths. The provider may be asked, so only when the user stays on the title.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_about(env, row: jint, key: JString, whole: jboolean) -> jstring, or NOTHING, {
        let key = text(&mut env, &key);
        about(&env, with(|tv| if row < 0 { tv.about_opened(whole != 0) } else { let row = tv.meant(row_from(row), &key); tv.about(row, whole != 0) }))
    }
}

export! {
    /// Changes when rows may say something new.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_news(_env) -> jint, or 0, {
        with(|tv| tv.news()) as jint
    }
}

export! {
    /// The programmes of a channel in the TV guide: title, start and stop in seconds. Null while the
    /// core is busy.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_programmes(env, row: jint, from: jlong, to: jlong) -> jobjectArray, or NOTHING, {
        match quickly(|tv| tv.programmes(row_from(row), from, to)) {
            Some(all) => {
                let all: Vec<String> = all.iter().map(|(title, start, stop)| fields([title, &start.to_string(), &stop.to_string()])).collect();
                strings(&mut env, &all)
            }
            None => NOTHING,
        }
    }
}

export! {
    /// The same as `about` for a programme in the TV guide.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_programme(env, row: jint, start: jlong) -> jstring, or NOTHING, {
        about(&env, with(|tv| tv.programme(row_from(row), start)))
    }
}

export! {
    /// The same for what is on now on the channel that plays. Without a title if that is not known.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_onNow(env, key: JString) -> jstring, or NOTHING, {
        let key = text(&mut env, &key);
        about(&env, with(|tv| tv.on_now(&key)))
    }
}

export! {
    /// The name of the open series, or nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_series(env) -> jstring, or NOTHING, {
        give(&env, &with(|tv| tv.show_name().unwrap_or("").to_string()))
    }
}

export! {
    /// Whether the title of a row, or the open series, is a favourite. -1 if it can't be one.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_starred(_env, row: jint) -> jint, or -1, {
        with(|tv| tv.starred(row_from(row)).map_or(-1, |on| on as jint))
    }
}

export! {
    /// Makes it a favourite, or no longer one. Returns the row to choose.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_star(env, row: jint, key: JString) -> jint, or row, {
        let key = text(&mut env, &key);
        with(|tv| { let row = tv.meant(row_from(row), &key); tv.star(row) as jint })
    }
}

export! {
    /// Leaves the open series. Returns the row to choose, or -1 if none was open.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_leave(_env) -> jint, or -1, {
        with(|tv| tv.leave_show().map_or(-1, |r| r as jint))
    }
}

export! {
    /// These rows have been on screen for a while.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_saw(_env, first: jint, end: jint) -> (), or (), {
        with(|tv| tv.saw(row_from(first)..row_from(end)))
    }
}

/// What to do now, and with which row.
fn then(what: Option<Then>) -> [i32; 2] {
    match what {
        None => [0, 0],
        Some(Then::Lists(row)) => [1, row as i32],
        Some(Then::Menu) => [2, 0],
        Some(Then::Play(row, begin)) => [if begin { 4 } else { 3 }, row as i32],
        Some(Then::Opened(row)) => [5, row as i32],
        Some(Then::Settings) => [6, 0],
        Some(Then::Begin) => [7, 0],
        Some(Then::Carry(n)) => [8, n as i32],
        Some(Then::Ask) => [9, 0],
        Some(Then::Ready) => [10, 0],
        Some(Then::SignIn) => [11, 0],
        Some(Then::Backup) => [12, 0],
        Some(Then::Restore) => [13, 0],
        Some(Then::Record) => [14, 0],
        Some(Then::Visit) => [15, 0],
        Some(Then::Shut(row)) => [16, row as i32],
    }
}

export! {
    /// What pressing OK on a row does, as `choose`.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_press(env, row: jint, key: JString) -> jintArray, or NOTHING, {
        let key = text(&mut env, &key);
        numbers(&env, &then(with(|tv| tv.press(tv.meant(row_from(row), &key)))))
    }
}

export! {
    /// The same for the programme of the TV guide that starts at this time, or 0 for the channel.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_pressProgramme(env, row: jint, start: jlong) -> jintArray, or NOTHING, {
        numbers(&env, &then(with(|tv| Some(tv.press_programme(row_from(row), start)))))
    }
}

fn menu(env: &mut JNIEnv, offers: &[Offer]) -> jobjectArray {
    let all: Vec<String> = offers.iter().map(|o| fields([&o.name, yes(matches!(o.what, Deed::More(_))), o.button()])).collect();
    strings(env, &all)
}

export! {
    /// Makes the menu of a row, or of an entry beside the list, or of neither for -1. `start` tells
    /// which programme of the TV guide is meant, or 0. Each: name, whether it leads to another menu, and which
    /// button below the picture it is, if it is one.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_menu(env, row: jint, key: JString, side: jint, start: jlong, playing: jboolean) -> jobjectArray, or NOTHING, {
        let key = text(&mut env, &key);
        let offers = with(|tv| {
            let row = if row < 0 { usize::MAX } else { tv.meant(row as usize, &key) };
            if side >= 0 {
                tv.menu_of_side(side as usize)
            } else if playing != 0 {
                tv.menu_while_playing(row)
            } else if start > 0 {
                tv.menu_of_programme(row, start)
            } else {
                tv.menu_of_row(row)
            }
            .to_vec()
        });
        menu(&mut env, &offers)
    }
}

export! {
    /// The menu that followed.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_more(env) -> jobjectArray, or NOTHING, {
        let offers = with(|tv| tv.menu().to_vec());
        menu(&mut env, &offers)
    }
}

export! {
    /// Does what the menu offers. Returns what is to be done then, and the row that goes with it:
    /// 0 nothing, 1 draw the lists, 2 show the next menu, 3 play, 4 play from the beginning, 5 a series was
    /// opened, 6 show the settings, 7 begin anew because the playlist is gone, 8 the arrows move an entry,
    /// 9 ask `question`, 10 play what is `ready`, 11 show the code of `signing`, 12 write a backup, 13 read one.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_choose(env, offer: jint, row: jint) -> jintArray, or NOTHING, {
        numbers(&env, &then(Some(with(|tv| tv.choose(row_from(offer), row_from(row))))))
    }
}

export! {
    /// The core's buttons below the picture: which one, and its name with how it is now.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_buttons(env, row: jint, key: JString) -> jobjectArray, or NOTHING, {
        let key = text(&mut env, &key);
        let all: Vec<String> = with(|tv| { let row = tv.meant(row_from(row), &key); tv.buttons(row) }).iter().map(|(kind, name)| fields([*kind, name])).collect();
        strings(&mut env, &all)
    }
}

export! {
    /// Does what one of them is for. Returns the same as `choose`.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_pressButton(env, row: jint, key: JString, button: JString) -> jintArray, or NOTHING, {
        let (key, button) = (text(&mut env, &key), text(&mut env, &button));
        numbers(&env, &then(Some(with(|tv| { let row = tv.meant(row_from(row), &key); tv.press_button(row, &button) }))))
    }
}

/// Plays what `find` finds.
fn play(env: &JNIEnv, find: impl FnOnce(&mut Tv) -> Option<Play>) -> jstring {
    STOP.store(true, Ordering::Relaxed);
    let p = with(|tv| {
        let p = find(tv)?;
        let s = &tv.lib.settings;
        let [audio, subtitle] = [&s.audio, &s.subtitle].map(|w| w.as_ref().map_or(String::new(), |w| format!("={w}")));
        Some(fields([&p.row.to_string(), &p.key, &p.title, yes(p.live), &p.start.to_string(), &p.length.to_string(), &p.url, &p.next, yes(p.earlier), yes(p.listen), yes(s.next_episode), &audio, &subtitle, &p.volume.to_string(), &p.from.map_or(String::new(), |f| f.to_string())]))
    });
    give(env, &p.unwrap_or_default())
}

export! {
    /// Where this device can keep recordings, the usual place first: the name of each, and its folder.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_recordPlaces(env, all: JObjectArray) -> (), or (), {
        let all: Vec<String> = (0..env.get_array_length(&all).unwrap_or(0)).filter_map(|n| { let s = env.get_object_array_element(&all, n).ok()?; Some(text(&mut env, &s.into())) }).collect();
        let places = all.chunks_exact(2).map(|p| (p[0].clone(), p[1].clone().into())).collect();
        with(|tv| {
            tv.places = places;
            tv.settle_plans();
            // What is paused is kept there too, if nothing else was chosen.
            tv.lib.pause_place = tv.places.first().map(|p| p.1.clone()).unwrap_or_default();
            // Something is left from before if the app was ended while it kept a channel.
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| tv.lib.clean_pause());
        })
    }
}

/// The page for typing on a phone, and the title of what it asks for. It has nothing to do with the
/// lists, so the screen never waits for them.
static PHONE: Mutex<Option<(String, Phone)>> = Mutex::new(None);

export! {
    /// Lets the user type on a phone what this asks for, and returns the link for the QR code. One that is
    /// open for the same stays, with its address: what was wrong can be sent again. Each name of a field
    /// has a letter in front: l for a link, s for a secret, and t for other text.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_phone(env, address: JString, title: JString, about: JString, names: JObjectArray) -> jstring, or NOTHING, {
        let [address, title, about] = [address, title, about].map(|s| text(&mut env, &s));
        let names: Vec<String> = (0..env.get_array_length(&names).unwrap_or(0)).filter_map(|n| { let s = env.get_object_array_element(&names, n).ok()?; Some(text(&mut env, &s.into())) }).collect();
        let fields: Vec<(&str, Field)> = names.iter().map(|n| (n.get(1..).unwrap_or(""), match n.as_bytes().first() { Some(b'l') => Field::Link, Some(b's') => Field::Secret, _ => Field::Text })).collect();
        let mut now = locked(&PHONE);
        if now.as_ref().is_none_or(|p| p.0 != title) {
            *now = None;
            *now = Phone::open(&title, &about, &fields).map(|p| (title, p));
        }
        give(&env, &now.as_ref().map_or(String::new(), |p| p.1.link(&address)))
    }
}

export! {
    /// What was typed there since the last call, or nothing at all.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_phoneTook(env) -> jobjectArray, or NOTHING, {
        let typed = locked(&PHONE).as_ref().and_then(|p| p.1.take());
        strings(&mut env, &typed.unwrap_or_default())
    }
}

export! {
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_phoneClose(_env) -> (), or (), {
        *locked(&PHONE) = None;
    }
}

export! {
    /// A QR code, row by row: 1 is dark. As many rows as columns, and without the empty edge.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_qr(env, what: JString) -> jintArray, or NOTHING, {
        let what = text(&mut env, &what);
        let code = qrcode::QrCode::with_error_correction_level(what, qrcode::EcLevel::M).map(|c| c.to_colors()).unwrap_or_default();
        numbers(&env, &code.into_iter().map(|c| (c == qrcode::Color::Dark) as i32).collect::<Vec<_>>())
    }
}

export! {
    /// What the player has to do before `recordStart`, as `Tv::makes_way`.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_makesWay(env, playing: JString) -> jint, or 0, {
        let playing = text(&mut env, &playing);
        with(|tv| tv.makes_way(&playing))
    }
}

export! {
    /// Begins the recording that was chosen in the menu. Whether that worked: the bottom line says more.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_recordStart(_env) -> jboolean, or 0, {
        with(|tv| tv.begin_recording(|| ())) as jboolean
    }
}

export! {
    /// What is being recorded and how that goes on, or nothing. This never waits for the lists.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_recording(env) -> jstring, or NOTHING, {
        give(&env, &Recorder::the().running().map_or(String::new(), |(r, s)| fields([&r.name, &r.title, &tv::status_of(&r, &s)])))
    }
}

export! {
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_recordStop(_env) -> (), or (), {
        Schedule::the().give_up_running();
        Recorder::the().stop()
    }
}

export! {
    /// The address of a channel now: from the recording, or from its provider.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_source(env, key: JString, url: JString) -> jstring, or NOTHING, {
        let [key, url] = [key, url].map(|s| text(&mut env, &s));
        give(&env, &with(|tv| tv.source(&key, &url)))
    }
}

export! {
    /// Whether channels can be paused: 0 no, 1 from the pause on, 2 they are always kept.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_pauses(_env) -> jint, or 0, {
        with(|tv| match tv.lib.settings.rewind { Mode::Off => 0, Mode::Pause => 1, Mode::Both => 2 })
    }
}

export! {
    /// Why this channel can't be paused, or nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_canHold(env, key: JString) -> jstring, or NOTHING, {
        let key = text(&mut env, &key);
        give(&env, &with(|tv| tv.lib.can_hold(&key).err().unwrap_or_default()))
    }
}

export! {
    /// Keeps a paused channel from now on. The player must have let go of the connection. Returns what is wrong.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_hold(env, key: JString, url: JString) -> jstring, or NOTHING, {
        let [key, url] = [key, url].map(|s| text(&mut env, &s));
        give(&env, &with(|tv| tv.hold(&key, &url).err().unwrap_or_default()))
    }
}

export! {
    /// The address of a channel at the live moment, after it was paused.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_toLive(env, key: JString, url: JString) -> jstring, or NOTHING, {
        let [key, url] = [key, url].map(|s| text(&mut env, &s));
        give(&env, &with(|tv| tv.to_live(&key, &url)))
    }
}

export! {
    /// What is kept of a channel while this moment of it is watched: the live moment, the first that is
    /// there, how long it can be paused, all in milliseconds, what to tell when it is paused, how far
    /// behind it is, or 0, and that in words. Nothing if it is not kept. It never waits for the lists.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_kept(env, key: JString, position: jlong) -> jstring, or NOTHING, {
        let key = text(&mut env, &key);
        let now = Rewind::the().now(&key, position);
        give(&env, &now.map_or(String::new(), |n| {
            let behind = n.behind(position);
            fields([&n.length.to_string(), &n.oldest.to_string(), &n.left.to_string(), &n.paused(), &behind.unwrap_or(0).to_string(), &behind.map_or(String::new(), rewind::behind_text)])
        }))
    }
}

export! {
    /// The address for another moment of what is kept, and which one that is. Or nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_keptAt(env, key: JString, at: jlong, to: jlong) -> jstring, or NOTHING, {
        let key = text(&mut env, &key);
        give(&env, &Rewind::the().jump(&key, at, to).map_or(String::new(), |p| fields([&p.url, &p.from.to_string()])))
    }
}

export! {
    /// The moment that an address begins with, or -1 if it does not lead to what is kept.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_begins(env, url: JString) -> jlong, or -1, {
        let url = text(&mut env, &url);
        Rewind::the().begins(&url).unwrap_or(-1)
    }
}

export! {
    /// The channel was left: nothing of it is kept.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_letGo(_env) -> (), or (), {
        Rewind::the().end()
    }
}

export! {
    /// Follows a channel. 0: another one begins. 1: it plays, and is at this position, with so many
    /// milliseconds fetched ahead. `empty` is how often VLC has run empty, or -1 for Media3. 2: a wait now is not its fault. 3: the connection was lost.
    /// Returns 0, or how much to fetch ahead from now on, or -1 if only a lighter channel is a help.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_flow(_env, what: jint, position: jlong, ahead: jlong, empty: jint) -> jlong, or 0, {
        let now = Instant::now();
        let mut flow = locked(&FLOW);
        let flow = flow.get_or_insert_with(|| Flow::new(now));
        match what {
            0 => *flow = Flow::new(now),
            1 => {
                let buffer = ahead as f32 / 1000.0;
                match u32::try_from(empty) {
                    Ok(empty) => flow.playing_vlc(now, position, empty, buffer),
                    Err(_) => flow.playing(now, position),
                }
                match flow.help(now, buffer) {
                    Help::Nothing => {}
                    Help::Larger(seconds) => return (seconds * 1000.0) as jlong,
                    Help::Lighter => return -1,
                }
            }
            2 => flow.interrupted(now),
            _ => flow.lost(now),
        }
        0
    }
}

static COURSE: Course = Course::new();

export! {
    /// The Android TVs that this device has put the app on, or that were chosen: number, name, address,
    /// port and version of each. The last one is the chosen one.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_androids(env) -> jobjectArray, or NOTHING, {
        let all: Vec<String> = installer::tvs().iter().map(|t| fields([&t.id, &t.name, &t.ip, &t.port.to_string(), &t.version])).collect();
        strings(&mut env, &all)
    }
}

export! {
    /// Takes in this device's key for Samsung TVs, or nothing if it has none, so that it can go along with the sync.
    /// Returns whether it does ("" without a sync, then "0" or "1"), and after that all that the devices have shared.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_tvKeys(env, own: JString) -> jobjectArray, or NOTHING, {
        let own = text(&mut env, &own);
        let all = with(|tv| {
            tv.sync.hold_tv_key(&own);
            let state = if !tv.sync.on() { "" } else if tv.sync.shares_tv_key() { "1" } else { "0" };
            std::iter::once(state.to_string()).chain(tv.sync.tv_keys()).collect::<Vec<_>>()
        });
        strings(&mut env, &all)
    }
}

export! {
    /// Lets the key for Samsung TVs go along with the sync, or takes it out again.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_shareTvKey(_env, on: jboolean) -> (), or (), {
        with(|tv| tv.sync.share_tv_key(on != 0));
    }
}

export! {
    /// Older Android TVs in the network of this address: address and name of each. Slow.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_androidFind(env, own: JString) -> jobjectArray, or NOTHING, {
        let own = text(&mut env, &own);
        COURSE.begin();
        let all: Vec<String> = installer::find(&own, &COURSE).iter().map(|(ip, name)| fields([ip, name])).collect();
        strings(&mut env, &all)
    }
}

export! {
    /// The name of the TV at this address.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_androidName(env, ip: JString) -> jstring, or NOTHING, {
        let ip = text(&mut env, &ip);
        give(&env, &installer::name_of(&ip))
    }
}

export! {
    /// Chooses an older one, which needs no code.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_androidChoose(env, ip: JString) -> (), or (), {
        installer::choose(&text(&mut env, &ip));
    }
}

export! {
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_androidForget(env, id: JString) -> (), or (), {
        installer::forget(&text(&mut env, &id));
    }
}

export! {
    /// Pairs with a newer one by the code that it shows. Returns what is wrong, or nothing. Slow.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_androidPair(env, ip: JString, port: jint, code: JString) -> jstring, or NOTHING, {
        let (ip, code) = (text(&mut env, &ip), text(&mut env, &code));
        let wrong = installer::pair(&ip, u16::try_from(port).unwrap_or(0), &code).err();
        give(&env, &wrong.unwrap_or_default())
    }
}

export! {
    /// Puts this file of the app on the TV. Slow: `androidCourse` tells how it goes on. First `done`, `pair`
    /// if the TV wants that first, or `wrong`. Then the name of the TV and whether it was there, or what is wrong.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_androidInstall(env, ip: JString, port: jint, file: JString, code: jlong, version: JString) -> jstring, or NOTHING, {
        let (ip, file, version) = (text(&mut env, &ip), text(&mut env, &file), text(&mut env, &version));
        COURSE.begin();
        let all = match installer::install(&ip, u16::try_from(port).unwrap_or(0), file.as_ref(), code, &version, &COURSE) {
            Ok(d) => fields(["done", &d.name, yes(d.already)]),
            Err(Trouble::Pair) => fields(["pair", "", ""]),
            Err(Trouble::Other(s)) => fields(["wrong", &s, ""]),
        };
        give(&env, &all)
    }
}

export! {
    /// What goes on at the moment. With `stop` it ends soon.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_androidCourse(env, stop: jboolean) -> jstring, or NOTHING, {
        if stop != 0 {
            COURSE.stop();
        }
        give(&env, &COURSE.text())
    }
}

export! {
    /// Counts how often VLC was needed. 0: something begins to play. 1: VLC takes over by itself, because
    /// of this. 2: the user chose VLC. 3: VLC plays what it took over, described so. 4: it can't either.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_tally(env, what: jint, live: jboolean, why: JString) -> (), or (), {
        let words = text(&mut env, &why);
        match what {
            0 => takeover::begins(),
            1 => takeover::takes_over(live != 0, &words),
            2 => takeover::chosen(),
            3 => takeover::ended(takeover::End::Played, &words),
            _ => takeover::ended(takeover::End::Failed, &words),
        }
    }
}

export! {
    /// What was counted: a few words, and then the lines of the log.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_tallied(env) -> jobjectArray, or NOTHING, {
        strings(&mut env, &takeover::told())
    }
}

export! {
    /// Copies of a channel that need less: the key and the quality of each.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_lighter(env, key: JString) -> jstring, or NOTHING, {
        let key = text(&mut env, &key);
        let all = with(|tv| tv.lighter(&key));
        give(&env, &all.into_iter().flat_map(|(key, name)| [key, name]).collect::<Vec<_>>().join("\u{1f}"))
    }
}

export! {
    /// Which of these rates the screen should take for video with so many pictures a second, or -1 to stay.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_rate(env, video: jfloat, now: jfloat, rates: JFloatArray) -> jint, or -1, {
        if !with(|tv| tv.lib.settings.match_rate) {
            return -1;
        }
        let mut all = vec![0f32; env.get_array_length(&rates).unwrap_or(0) as usize];
        let _ = env.get_float_array_region(&rates, 0, &mut all);
        rates::best(video, now, &all).map_or(-1, |n| n as jint)
    }
}

export! {
    /// What a player is to open for this address.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_address(env, url: JString) -> jstring, or NOTHING, {
        let url = text(&mut env, &url);
        give(&env, &Recorder::the().for_player(&url))
    }
}

export! {
    /// What a player has to call itself at this address, or nothing for its own name.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_agent(env, url: JString, vlc: jboolean) -> jstring, or NOTHING, {
        let url = text(&mut env, &url);
        let name = net::called_at(&url).unwrap_or_default();
        give(&env, &if vlc != 0 { net::for_vlc(&name) } else { name })
    }
}

export! {
    /// How many pictures a second there are, from their moments in microseconds, or 0.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_pictures(env, times: JLongArray) -> jfloat, or 0.0, {
        let mut all = vec![0i64; env.get_array_length(&times).unwrap_or(0) as usize];
        let _ = env.get_long_array_region(&times, 0, &mut all);
        rates::measured(&all)
    }
}

export! {
    /// At which byte of a recording a moment is, or with -1 how many bytes it has.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_byteAt(env, key: JString, position: jlong) -> jlong, or 0, {
        let key = text(&mut env, &key);
        // Reading can take a moment, and nobody else shall wait for it.
        let recorder = with(|tv| tv.lib.recorder.clone());
        if position < 0 { recorder.bytes(&key) as jlong } else { recorder.byte_at(&key, position).map_or(-1, |b| b.0 as jlong) }
    }
}

export! {
    /// How long a recording is by now, if that is more than was played of it, or else 0.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_grown(env, key: JString, position: jlong) -> jlong, or 0, {
        let key = text(&mut env, &key);
        with(|tv| tv.grown(&key, position))
    }
}

export! {
    /// What to play for a row: row, key, title, live, start and length in milliseconds, the address,
    /// the next episode, whether there is an earlier one, whether to tell `heard` how loud it is,
    /// whether the next one follows by itself, the languages of sound and subtitles that were chosen
    /// last, with "=" before them, and how loud in percent. For a programme of the past also how far
    /// into it the address begins.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_play(env, row: jint, begin: jboolean) -> jstring, or NOTHING, {
        play(&env, |tv| tv.play(row_from(row), begin != 0))
    }
}

export! {
    /// What a deed has made ready to be played.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_ready(env) -> jstring, or NOTHING, {
        play(&env, Tv::ready)
    }
}

export! {
    /// A channel by its key, also if the list shows something else.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_playChannel(env, key: JString) -> jstring, or NOTHING, {
        let key = text(&mut env, &key);
        play(&env, |tv| tv.play_channel(&key))
    }
}

export! {
    /// The address for a programme of the past from another place in it, and where that begins. Or nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_replayAt(env, key: JString, at: jlong, to: jlong) -> jstring, or NOTHING, {
        let key = text(&mut env, &key);
        let found = with(|tv| tv.replay_at(&key, at, to));
        give(&env, &found.map_or(String::new(), |(url, from)| fields([&url, &from.to_string()])))
    }
}

export! {
    /// What to tell about this place in a programme of the past, the last place that can be gone to, and
    /// the key of its channel. Nothing for anything else. It never waits, as it is asked while drawing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_aired(env, key: JString, at: jlong) -> jstring, or NOTHING, {
        let key = text(&mut env, &key);
        let a = ipanatv_core::past::aired(&key, at, ipanatv_core::now());
        give(&env, &a.map_or(String::new(), |a| fields([&a.note, &a.most.to_string(), &a.channel])))
    }
}

export! {
    /// Whether a programme of the past has played, or the provider sent nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_replayed(env, key: JString, played: jboolean) -> (), or (), {
        let key = text(&mut env, &key);
        with(|tv| tv.lib.replayed(&key, played != 0))
    }
}

export! {
    /// The channel with this number in the list: its row and name, or nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_number(env, n: jint) -> jstring, or NOTHING, {
        let found = with(|tv| tv.number(row_from(n)));
        give(&env, &found.map_or(String::new(), |(row, name)| fields([&row.to_string(), &name])))
    }
}

export! {
    /// How loud this channel is, in percent.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_volume(env, key: JString) -> jint, or 100, {
        let key = text(&mut env, &key);
        with(|tv| tv.lib.volume_of(&key))
    }
}

export! {
    /// What a stream consists of, in words. `speed` is in bytes per second.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_describe(env, video: JString, width: jint, height: jint, frames: jni::sys::jfloat, audio: JString, channels: jint, speed: jlong) -> jstring, or NOTHING, {
        let [video, audio] = [video, audio].map(|s| text(&mut env, &s));
        let [width, height, channels] = [width, height, channels].map(|n| u32::try_from(n).unwrap_or(0));
        give(&env, &Details { video, width, height, frames, audio, channels, rate: 0 }.text(speed as f64))
    }
}

export! {
    /// A programme to be reminded of now: the channel's key and name, the title, and the start in seconds. Or nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_reminder(env) -> jstring, or NOTHING, {
        let r = with(|tv| tv.reminder());
        give(&env, &r.map_or(String::new(), |r| fields([&r.key, &r.channel, &r.title, &r.start.to_string()])))
    }
}

export! {
    /// The next or the earlier channel.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_step(env, key: JString, forward: jboolean) -> jstring, or NOTHING, {
        let key = text(&mut env, &key);
        play(&env, |tv| tv.step(&key, forward != 0))
    }
}

export! {
    /// The next or the earlier episode, also if the list shows something else.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_beside(env, key: JString, forward: jboolean) -> jstring, or NOTHING, {
        let key = text(&mut env, &key);
        play(&env, |tv| tv.beside(&key, forward != 0))
    }
}

export! {
    /// The channel that played before this one.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_lastChannel(env) -> jstring, or NOTHING, {
        play(&env, Tv::last_channel)
    }
}

export! {
    /// Remembers a language that was chosen for the sound or the subtitles, or nothing for none.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_prefer(env, subtitles: jboolean, name: JString) -> (), or (), {
        let name = text(&mut env, &name);
        with(|tv| tv.prefer(subtitles != 0, &name));
    }
}

export! {
    /// Follows a film or episode while it plays: the place, whether a jump goes on, how loud it has
    /// been since the last call by time, and its chapters as name, start and end. Returns nothing, or
    /// where a skip leads now, or -1 for the next episode, whether that is new enough to show by
    /// itself, and what it is called.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_heard(env, position: jlong, busy: jboolean, times: JLongArray, peaks: JFloatArray, chapters: JObjectArray) -> jstring, or NOTHING, {
        let count = env.get_array_length(&times).unwrap_or(0).min(env.get_array_length(&peaks).unwrap_or(0)) as usize;
        let (mut t, mut p) = (vec![0i64; count], vec![0f32; count]);
        let read = env.get_long_array_region(&times, 0, &mut t).is_ok() && env.get_float_array_region(&peaks, 0, &mut p).is_ok();
        let levels = if read { t.into_iter().zip(p).collect() } else { vec![] };
        let mut marks = vec![];
        for n in 0..env.get_array_length(&chapters).unwrap_or(0) {
            let Ok(s) = env.get_object_array_element(&chapters, n) else { break };
            let s = text(&mut env, &JString::from(s));
            let f: Vec<&str> = s.split(APART).collect();
            if let [name, start, end] = f[..] {
                marks.push((name.to_string(), start.parse().unwrap_or(0), end.parse().unwrap_or(0)));
            }
        }
        let offer = with(|tv| tv.heard(position, busy != 0, levels, &marks));
        give(&env, &offer.map_or(String::new(), |(to, new, name)| fields([&to.to_string(), yes(new), name])))
    }
}

export! {
    /// Writes down where something is being watched. When it returns, that is on the disk.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_record(env, key: JString, title: JString, live: jboolean, position: jlong, length: jlong) -> (), or (), {
        let [key, title] = [key, title].map(|s| text(&mut env, &s));
        with(|tv| tv.record(&key, &title, live != 0, position, length));
    }
}

export! {
    /// Brings the lists up to date after playing. Returns the row of that title.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_played(env, key: JString, row: jint) -> jint, or 0, {
        let key = text(&mut env, &key);
        with(|tv| tv.played(&key, row_from(row)) as jint)
    }
}

export! {
    /// Name, value, help and more about every setting. Without a value it is a heading.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_settings(env) -> jobjectArray, or NOTHING, {
        let all: Vec<String> = with(|tv| tv.settings()).iter().map(|s| s.value.as_ref().map_or(s.name.to_string(), |v| fields([s.name, v, s.help, s.more()]))).collect();
        strings(&mut env, &all)
    }
}

export! {
    /// Pressing a setting. What to do then, as `choose`.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_change(env, n: jint) -> jintArray, or NOTHING, {
        numbers(&env, &then(Some(with(|tv| tv.change(row_from(n))))))
    }
}

export! {
    /// The menu that asks whether the playlist in use shall go.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_removal(env) -> jobjectArray, or NOTHING, {
        let offers = with(|tv| tv.removal().to_vec());
        menu(&mut env, &offers)
    }
}

export! {
    /// How many titles, what there is to tell, the state of the playlist, whether there are several
    /// playlists, how many milliseconds a channel is fetched ahead, whether to tell about the chosen
    /// title, which channels the TV guide shows, whether to look for new versions, whether the app
    /// waits for the PIN, and whether the open category does.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_status(env) -> jobjectArray, or NOTHING, {
        let all = with(|tv| {
            let [count, note, state] = tv.status();
            let s = &tv.lib.settings;
            [count, note, state, yes(tv.next_account().is_some()).into(), ((s.live_buffer * 1000.0) as i32).to_string(), yes(!s.compact).into(), String::new(), yes(s.update_check).into(), yes(tv.lib.must_unlock()).into(), yes(tv.is_shut()).into()]
        });
        strings(&mut env, &all)
    }
}

export! {
    /// Makes ready to ask for something: 0 the PIN, 1 a password for a backup, 2 the password of a backup,
    /// 3 a password for a backup with the playlists' logins.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_ask(_env, what: jint) -> (), or (), {
        with(|tv| match what {
            0 => tv.ask_pin(),
            1 | 3 => tv.ask_backup(what == 3),
            _ => tv.ask_restore(),
        });
    }
}

export! {
    /// What the user has to type: title, text, whether only digits, whether to hide it, the names of several fields, what was typed before, and a password to suggest.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_question(env) -> jstring, or NOTHING, {
        let q = with(|tv| tv.question());
        give(&env, &fields([q.title, q.text, yes(q.digits), yes(q.secret), &q.fields.join("\n"), &q.typed, &q.suggested]))
    }
}

export! {
    /// What a device in the network has said, once it has: a line for the user, and what to do then.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_visited(env) -> jstring, or NOTHING, {
        let said = with(|tv| tv.visited());
        give(&env, &said.map_or(String::new(), |(text, next)| { let [what, row] = then(Some(next)); fields([&text, &what.to_string(), &row.to_string()]) }))
    }
}

export! {
    /// Takes what was typed. Returns what is wrong with it, or nothing and what to do then, as `choose`.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_answer(env, typed: JString, row: jint) -> jstring, or NOTHING, {
        let typed = text(&mut env, &typed);
        let done = match with(|tv| tv.answer(&typed, row_from(row))) {
            Ok(next) => {
                let [what, row] = then(Some(next));
                fields(["", &what.to_string(), &row.to_string()])
            }
            Err(e) => fields([&e, "0", "0"]),
        };
        give(&env, &done)
    }
}

export! {
    /// Whether the whole app waits for the PIN.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_mustUnlock(_env) -> jboolean, or 0, {
        with(|tv| tv.lib.must_unlock()) as jboolean
    }
}

export! {
    /// Ends that locked categories are open, because the user has left the app. Whether the whole app is.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_lock(_env) -> jboolean, or 0, {
        with(|tv| {
            tv.lock();
            tv.lib.must_unlock()
        }) as jboolean
    }
}

export! {
    /// Shares with other devices, if it is time for that, and never waits. `key` is the title that is
    /// chosen now. Returns whether it goes on, what has come in (1 lists, 2 settings, 4 playlists),
    /// and the row of that title then.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_sync(env, key: JString) -> jintArray, or NOTHING, {
        let key = text(&mut env, &key);
        let all = with(|tv| {
            let (what, row) = tv.synced(&key).map_or((0, 0), |(c, row)| (c.lists as i32 + 2 * c.settings as i32 + 4 * c.accounts as i32, row as i32));
            tv.share(|| ());
            [(tv.sync.waits() || tv.is_resumed()) as i32, what, row]
        });
        numbers(&env, &all)
    }
}

export! {
    /// Shares what was done last, before Android may end the app. This waits a moment for it.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_lastCall(_env) -> (), or (), {
        Rewind::the().end_now(Duration::from_secs(1));
        with(|tv| if tv.sync.on() { tv.sync.last_call(&mut tv.lib, Duration::from_secs(3)) });
    }
}

export! {
    /// How the sign-in goes on: nothing, "asking", "code" with the code, the page to enter it on, and a link to it with the code,
    /// "done", or "failed" with the reason.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_signing(env) -> jstring, or NOTHING, {
        let step = with(|tv| tv.signing());
        give(&env, &match step {
            None => String::new(),
            Some(Step::Asking) => "asking".into(),
            Some(Step::Code { code, page, link }) => fields(["code", &code, &page, &link]),
            Some(Step::Done(_)) => "done".into(),
            Some(Step::Failed(e)) => fields(["failed", &e]),
        })
    }
}

export! {
    /// Gets the playlists from the user's other devices: 0 not in this build, 1 `signing` tells how the sign-in
    /// goes, 2 `looked` tells how it goes.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_getShared(_env) -> jint, or 0, {
        if !ipanatv_core::drive::possible() { 0 } else if with(|tv| tv.get_shared()) { 1 } else { 2 }
    }
}

export! {
    /// Whether a sign-in for that is open, maybe from before the app was closed.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_getting(_env) -> jboolean, or 0, {
        with(|tv| tv.is_getting() && tv.sync.is_signing()) as jboolean
    }
}

export! {
    /// Nothing as long as it is looked for, "ask" when `question` asks for the password, or what is wrong.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_looked(env) -> jstring, or NOTHING, {
        give(&env, &with(|tv| tv.looked()).map_or(String::new(), |r| r.map_or_else(|e| e, |_| "ask".into())))
    }
}

export! {
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_stopSigning(_env) -> (), or (), {
        with(|tv| tv.stop_signing());
    }
}

export! {
    /// Everything as an encrypted file, after its password was asked for. Without one, `status` tells why.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_backup(env) -> jbyteArray, or NOTHING, {
        match with(|tv| tv.backup()) {
            Ok(bytes) => env.byte_array_from_slice(&bytes).map_or(NOTHING, |b| b.into_raw()),
            Err(e) => {
                with(|tv| tv.tell(e));
                NOTHING
            }
        }
    }
}

export! {
    /// Brings a backup in. Returns what is wrong, and whether a playlist came with it.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_restore(env, bytes: JByteArray, key: JString) -> jstring, or NOTHING, {
        let key = text(&mut env, &key);
        let bytes = env.convert_byte_array(bytes).unwrap_or_default();
        give(&env, &match with(|tv| tv.restore(&bytes, &key)) {
            Ok(came) => fields(["", yes(came)]),
            Err(e) => fields([&e, ""]),
        })
    }
}

export! {
    /// Something that the bottom line should tell, or nothing any more.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_tell(env, note: JString) -> (), or (), {
        let note = text(&mut env, &note);
        with(|tv| tv.tell(note));
    }
}

export! {
    /// A cover or logo. This waits for its server.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_image(env, url: JString) -> jbyteArray, or NOTHING, {
        let url = text(&mut env, &url);
        let bytes = net::image(&url).unwrap_or_default();
        env.byte_array_from_slice(&bytes).map_or(NOTHING, |b| b.into_raw())
    }
}

export! {
    /// A cover from a public film database, of what `Tv::picture` says to look for. A single byte if there
    /// surely is none, and nothing if it could not be asked. This waits for the servers.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_find(env, what: JString) -> jbyteArray, or NOTHING, {
        let what = finder::About::from_text(&text(&mut env, &what));
        let Some((about, key)) = what.zip(with(|tv| tv.finds())) else { return NOTHING };
        let bytes = match finder::find(&about, &key) {
            Ok(Some(link)) => net::image(&link).unwrap_or_default(),
            Ok(None) => vec![0],
            Err(_) => vec![],
        };
        env.byte_array_from_slice(&bytes).map_or(NOTHING, |b| b.into_raw())
    }
}

export! {
    /// A name for a file that tells nothing about the address.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_nameOf(env, url: JString) -> jstring, or NOTHING, {
        let url = text(&mut env, &url);
        give(&env, &format!("{:016x}", data::hash(&url)))
    }
}
