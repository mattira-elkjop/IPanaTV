//! The core for the Android app: what `Core.kt` calls, and Android's safe for the key.
#![cfg(target_os = "android")]
use ipanatv_core::{accounts::{Account, Kind}, data::{Playlist, Section, filter}, net, secret::{self, Closed, Keeper}, store::{self, Settings}};
use jni::objects::{GlobalRef, JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jboolean, jint, jobjectArray, jstring};
use jni::{JNIEnv, JavaVM};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

#[derive(Default)]
struct State {
    list: Playlist,
    /// The titles on screen, by their number in the playlist.
    rows: Vec<usize>,
    /// How the playlist came, and how long it took.
    took: String,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<T>(work: impl FnOnce(&mut State) -> T) -> T {
    let mut state: MutexGuard<Option<State>> = STATE.lock().unwrap_or_else(|e| e.into_inner());
    work(state.get_or_insert_default())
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

fn section(n: jint) -> Section {
    match n {
        1 => Section::Movies,
        2 => Section::Series,
        _ => Section::Live,
    }
}

fn account() -> Option<Account> {
    let s = Settings::load();
    s.accounts.iter().find(|a| a.id == s.active).or(s.accounts.first()).cloned()
}

/// Before anything else. Whether there is a playlist already.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mattira_1elkjop_ipanatv_Core_start(mut env: JNIEnv, _: JObject, folder: JString, safe: JClass) -> jboolean {
    let folder = text(&mut env, &folder);
    if let (Ok(vm), Ok(class)) = (env.get_java_vm(), env.new_global_ref(safe)) {
        store::keep_in(folder.into());
        secret::protect_with(Box::new(Safe { vm, class }));
    }
    account().is_some() as jboolean
}

/// Adds a playlist in place of the earlier one, if it can be fetched. Returns what is wrong, or nothing.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mattira_1elkjop_ipanatv_Core_add(mut env: JNIEnv, _: JObject, link: JString, user: JString, password: JString) -> jstring {
    let [link, user, password] = [link, user, password].map(|s| text(&mut env, &s));
    let mut new = Account::new(if user.trim().is_empty() { Kind::M3u } else { Kind::Xtream });
    (new.link, new.user, new.password) = (link, user, password);
    let problem = new.check().map_err(str::to_string).and_then(|_| fetch(&new)).err();
    if problem.is_none() {
        let mut s = Settings::load();
        if let Some(old) = s.accounts.first() {
            let _ = std::fs::remove_file(old.playlist_file());
        }
        (s.active, s.accounts) = (new.id.clone(), vec![new]);
        s.save_after_delete();
    }
    give(&env, &problem.unwrap_or_default())
}

fn fetch(account: &Account) -> Result<(), String> {
    let start = Instant::now();
    let list = net::fetch_playlist(account)?;
    take(list, "Fetched", start);
    Ok(())
}

fn take(list: Playlist, how: &str, start: Instant) {
    let took = format!("{how} {} titles in {:.1} s", list.len(), start.elapsed().as_secs_f32());
    with(|s| *s = State { list, rows: vec![], took });
}

/// The playlist as saved, or from the provider. Returns what is wrong, or nothing.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mattira_1elkjop_ipanatv_Core_load(env: JNIEnv, _: JObject, refresh: jboolean) -> jstring {
    let start = Instant::now();
    let done = match account() {
        None => Err("There is no playlist yet.".into()),
        Some(a) if refresh != 0 => fetch(&a),
        Some(a) => net::read_playlist(&a).map(|list| take(list, "Opened", start)).or_else(|_| fetch(&a)),
    };
    give(&env, &done.err().unwrap_or_default())
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mattira_1elkjop_ipanatv_Core_took(env: JNIEnv, _: JObject) -> jstring {
    give(&env, &with(|s| s.took.clone()))
}

/// The categories of a section: number, name and how many titles, with tabs between.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mattira_1elkjop_ipanatv_Core_groups(mut env: JNIEnv, _: JObject, of: jint) -> jobjectArray {
    let of = section(of);
    let groups: Vec<String> = with(|s| s.list.groups.iter().enumerate().filter(|(_, g)| g.count(of) > 0).map(|(n, g)| format!("{n}\t{}\t{}", g.name, g.count(of))).collect());
    let make = |env: &mut JNIEnv| {
        let array = env.new_object_array(groups.len() as i32, "java/lang/String", JObject::null())?;
        for (n, g) in groups.iter().enumerate() {
            let g = env.new_string(g)?;
            env.set_object_array_element(&array, n as i32, &g)?;
            env.delete_local_ref(g)?;
        }
        Ok::<_, jni::errors::Error>(array.into_raw())
    };
    make(&mut env).unwrap_or(std::ptr::null_mut())
}

/// Shows a category, or all of the section for -1. Returns how many titles that is.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mattira_1elkjop_ipanatv_Core_show(mut env: JNIEnv, _: JObject, of: jint, group: jint, search: JString) -> jint {
    let search = text(&mut env, &search);
    with(|s| {
        s.rows = filter(&s.list, section(of), |g| group < 0 || g == group as usize, &search);
        s.rows.len() as jint
    })
}

fn row<T: Default>(n: jint, of: impl FnOnce(&Playlist, usize) -> T) -> T {
    with(|s| s.rows.get(n as usize).map(|i| of(&s.list, *i)).unwrap_or_default())
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mattira_1elkjop_ipanatv_Core_title(env: JNIEnv, _: JObject, n: jint) -> jstring {
    give(&env, &row(n, |l, i| l.item(i).title.to_string()))
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mattira_1elkjop_ipanatv_Core_link(env: JNIEnv, _: JObject, n: jint) -> jstring {
    give(&env, &row(n, |l, i| l.item(i).url.to_string()))
}
