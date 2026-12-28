//! The core for the Android app: what `Core.kt` calls, and Android's safe for the key.
#![cfg(target_os = "android")]
use ipanatv_core::{accounts::{Account, Kind}, data::{self, Playlist}, names::{self, Names}, net, secret::{self, Closed, Keeper}, store, tv::{About, Deed, Offer, Place, Play, Then, Tv}};
use jni::objects::{GlobalRef, JByteArray, JClass, JFloatArray, JLongArray, JObject, JObjectArray, JString, JValue};
use jni::sys::{jboolean, jbyteArray, jint, jintArray, jlong, jobjectArray, jstring};
use jni::{JNIEnv, JavaVM};
use std::sync::{Mutex, MutexGuard, TryLockError, atomic::{AtomicBool, Ordering}};
use std::time::Duration;

static TV: Mutex<Option<Tv>> = Mutex::new(None);
/// A newer playlist that waits to be shown.
static NEWER: Mutex<Option<(String, Playlist)>> = Mutex::new(None);
/// Names of series that were found, and wait for the same.
static NAMES: Mutex<Option<(String, Names)>> = Mutex::new(None);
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
        if let (Ok(vm), Ok(class)) = (env.get_java_vm(), env.new_global_ref(safe)) {
            store::keep_in(folder.into());
            secret::protect_with(Box::new(Safe { vm, class }));
        }
        if !secret::ready(&store::folder()) {
            return 2;
        }
        with(|tv| tv.open().is_some() as jint)
    }
}

export! {
    /// Adds a playlist and shows it, if it can be fetched. Returns what is wrong, or nothing.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_add(env, link: JString, user: JString, password: JString, guide: JString) -> jstring, or NOTHING, {
        let [link, user, password, guide] = [link, user, password, guide].map(|s| text(&mut env, &s));
        let mut new = Account::new(if user.trim().is_empty() { Kind::M3u } else { Kind::Xtream });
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
                with(|tv| if tv.lib.account.id == account.id { tv.take_guide(guide) });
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
    /// Lets go of what was fetched, to have the memory for a film. It is saved: `load` shows it later.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_drop(_env) -> (), or (), {
        *locked(&NEWER) = None;
    }
}

export! {
    /// The colours: background, panel, raised, line, text, muted, accent, accent as a line, on the accent, alert, accent over the picture. Then the size of everything in percent.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_colours(env) -> jintArray, or NOTHING, {
        let (c, size) = with(|tv| (tv.colours(), tv.size()));
        let all = [c.bg, c.panel, c.raised, c.line, c.text, c.muted, c.accent, c.accent_line, c.ink, c.alert, c.on_picture()];
        let all = all.map(|[r, g, b]| i32::from_be_bytes([255, r, g, b]));
        numbers(&env, &all.into_iter().chain([(size * 100.0).round() as i32]).collect::<Vec<_>>())
    }
}

export! {
    /// The place that is shown, and for every place whether it has anything.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_places(env) -> jintArray, or NOTHING, {
        let all = with(|tv| std::iter::once(tv.place() as i32).chain(Place::EVERY.map(|p| tv.has(p) as i32)).collect::<Vec<_>>());
        numbers(&env, &all)
    }
}

export! {
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_go(_env, place: jint) -> (), or (), {
        if let Some(place) = Place::EVERY.get(row_from(place)) {
            with(|tv| tv.go(*place));
        }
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
    /// What stands beside the list: name, note, and whether it has news.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_side(env) -> jobjectArray, or NOTHING, {
        let all: Vec<String> = with(|tv| tv.side()).iter().map(|s| fields([&s.name, &s.note, yes(s.news)])).collect();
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
    /// The list: how many rows, 1 if it shows covers, and which entry beside it is shown. Then the
    /// rows that are headings.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_list(env, row: jint) -> jintArray, or NOTHING, {
        let all = with(|tv| [tv.lib.rows.len(), tv.covers() as usize, tv.side_at(row_from(row))].into_iter().chain(tv.headings()).map(|n| n as i32).collect::<Vec<_>>());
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
    /// favourite, new, whether there is room for a picture, and its address. Null while the core is busy.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_row(env, n: jint) -> jstring, or NOTHING, {
        let row = quickly(|tv| {
            let l = tv.line(row_from(n))?;
            let part = l.part.map_or(String::new(), |p| ((p * 1000.0) as i32).to_string());
            let logo = l.logo.as_deref().unwrap_or("");
            let logo = if tv.may_load(logo) { logo } else { "" };
            Some(fields([&tv.key_at(row_from(n)), &l.number, &l.title, &l.sub, &l.end, l.text.as_deref().unwrap_or(""), &part, yes(l.star == Some(true)), yes(l.new), yes(l.logo.is_some()), logo]))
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
    /// What a title is about: title, facts, text, whether more is on its way, and how far a programme
    /// has come in thousandths. The provider may be asked, so only when the user stays on the title.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_about(env, row: jint, key: JString, whole: jboolean) -> jstring, or NOTHING, {
        let key = text(&mut env, &key);
        about(&env, with(|tv| { let row = tv.meant(row_from(row), &key); tv.about(row, whole != 0) }))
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
    }
}

export! {
    /// What pressing OK on a row does, as `choose`.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_press(env, row: jint, key: JString) -> jintArray, or NOTHING, {
        let key = text(&mut env, &key);
        numbers(&env, &then(with(|tv| tv.press(tv.meant(row_from(row), &key)))))
    }
}

fn menu(env: &mut JNIEnv, offers: &[Offer]) -> jobjectArray {
    let all: Vec<String> = offers.iter().map(|o| fields([&o.name, yes(matches!(o.what, Deed::More(_)))])).collect();
    strings(env, &all)
}

export! {
    /// Makes the menu of a row, or of an entry beside the list, or of neither for -1. Each: name, and
    /// whether it leads to another menu.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_menu(env, row: jint, key: JString, side: jint, playing: jboolean) -> jobjectArray, or NOTHING, {
        let key = text(&mut env, &key);
        let offers = with(|tv| {
            let row = if row < 0 { usize::MAX } else { tv.meant(row as usize, &key) };
            if side >= 0 {
                tv.menu_of_side(side as usize)
            } else if playing != 0 {
                tv.menu_while_playing(row)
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
    /// opened, 6 show the settings, 7 begin anew because the playlist is gone.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_choose(env, offer: jint, row: jint) -> jintArray, or NOTHING, {
        numbers(&env, &then(Some(with(|tv| tv.choose(row_from(offer), row_from(row))))))
    }
}

/// Plays what `find` finds.
fn play(env: &JNIEnv, find: impl FnOnce(&mut Tv) -> Option<Play>) -> jstring {
    STOP.store(true, Ordering::Relaxed);
    let p = with(|tv| {
        let p = find(tv)?;
        let s = &tv.lib.settings;
        let [audio, subtitle] = [&s.audio, &s.subtitle].map(|w| w.as_ref().map_or(String::new(), |w| format!("={w}")));
        Some(fields([&p.row.to_string(), &p.key, &p.title, yes(p.live), &p.start.to_string(), &p.length.to_string(), &p.url, &p.next, yes(p.earlier), yes(p.listen), yes(s.next_episode), &audio, &subtitle]))
    });
    give(env, &p.unwrap_or_default())
}

export! {
    /// What to play for a row: row, key, title, live, start and length in milliseconds, the address,
    /// the next episode, whether there is an earlier one, whether to tell `heard` how loud it is,
    /// whether the next one follows by itself, and the languages of sound and subtitles that were
    /// chosen last, with "=" before them.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_play(env, row: jint, begin: jboolean) -> jstring, or NOTHING, {
        play(&env, |tv| tv.play(row_from(row), begin != 0))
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
    /// been since the last call by time, and its chapters as name, start and end. Returns where a
    /// skip of the intro leads now, or -1, and 1 if that is new enough to show by itself.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_heard(env, position: jlong, busy: jboolean, times: JLongArray, peaks: JFloatArray, chapters: JObjectArray) -> jintArray, or NOTHING, {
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
        numbers(&env, &offer.map_or([-1, 0], |(to, new)| [to as i32, new as i32]))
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
    /// Name and value of every setting. Without a value it is a heading.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_settings(env) -> jobjectArray, or NOTHING, {
        let all: Vec<String> = with(|tv| tv.settings()).iter().map(|s| s.value.as_ref().map_or(s.name.to_string(), |v| fields([s.name, v]))).collect();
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
    /// title, which channels the TV guide shows, and whether to look for new versions.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_status(env) -> jobjectArray, or NOTHING, {
        let all = with(|tv| {
            let [count, note, state] = tv.status();
            let s = &tv.lib.settings;
            [count, note, state, yes(tv.next_account().is_some()).into(), ((s.live_buffer * 1000.0) as i32).to_string(), yes(!s.compact).into(), tv.guide_name(), yes(s.update_check).into()]
        });
        strings(&mut env, &all)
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
    /// A name for a file that tells nothing about the address.
    fn Java_io_github_mattira_1elkjop_ipanatv_Core_nameOf(env, url: JString) -> jstring, or NOTHING, {
        let url = text(&mut env, &url);
        give(&env, &format!("{:016x}", data::hash(&url)))
    }
}
