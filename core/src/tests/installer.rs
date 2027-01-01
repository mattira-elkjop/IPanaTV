//! The whole way from the tap to the TV, with the pretend TV, and what can go wrong on it.
use super::*;
use crate::adb::tests::{DIGITS, Pretend, State, pretend};

const CODE: i64 = 28;

fn answers(tv: &Pretend, all: &[(&str, &str)]) {
    *tv.state.answers.lock().unwrap() = all.iter().map(|(c, a)| (c.to_string(), a.to_string())).collect();
}

fn good(version: &str) -> Vec<(&'static str, String)> {
    vec![
        ("getprop ro.build.version.sdk", "34".into()),
        ("getprop ro.build.version.release", "7.1".into()),
        ("getprop ro.serialno", "SERIAL1".into()),
        ("settings get global device_name", "Living room".into()),
        ("dumpsys package", version.into()),
        ("pm install", "Success".into()),
    ]
}

fn set(tv: &Pretend, version: &str, other: &[(&str, &str)]) {
    let all = good(version);
    let all: Vec<(&str, &str)> = other.iter().copied().chain(all.iter().map(|(c, a)| (*c, a.as_str()))).collect();
    answers(tv, &all);
}

fn says(r: Result<Done, Trouble>) -> String {
    match r {
        Ok(d) => panic!("{} is there", d.version),
        Err(Trouble::Pair) => "pair".into(),
        Err(Trouble::Other(s)) => s,
    }
}

/// Called from the one test that has the data folder.
pub fn a_tv_gets_the_app(dir: &Path) {
    let file = dir.join("own.apk");
    let apk: Vec<u8> = (0..600_000u32).map(|n| (n * 31 % 253) as u8).collect();
    std::fs::write(&file, &apk).unwrap();
    let tv = pretend(State::default());
    let (port, course) = (tv.at.port(), Course::new());
    let put = || install("127.0.0.1", port, &file, CODE, "1.29.0", &course);
    set(&tv, "", &[]);
    assert_eq!(says(put()), "pair");
    assert!(pair("127.0.0.1", tv.pairs.port(), "12345").unwrap_err().contains("6 digits"));
    assert!(pair("127.0.0.1", tv.pairs.port(), "123456").unwrap_err().contains("wrong"));
    assert!(pair("192.168.1", 1, DIGITS).unwrap_err().contains("address") && pair("8.8.8.8", 1, DIGITS).unwrap_err().contains("address"));
    // As the TV shows it, with a space.
    pair("127.0.0.1", tv.pairs.port(), "314 159").unwrap();
    assert!(tvs().iter().any(|t| t.ip == "127.0.0.1" && t.version.is_empty()));
    let done = put().ok().unwrap();
    assert!(done.name == "Living room" && !done.already);
    assert_eq!(tvs(), [Television { id: "SERIAL1".into(), name: "Living room".into(), ip: "127.0.0.1".into(), port, version: "1.29.0".into() }]);
    assert_eq!(tv.state.files.lock().unwrap()[THERE], apk);
    let heard = tv.state.heard.lock().unwrap().join("\n");
    assert!(heard.contains(&format!("pm install -r {THERE}\nrm -f {THERE}\nam start -n {APP}/{APP}.MainActivity")), "{heard}");
    assert!(!heard.contains("uninstall") && !heard.contains("pm clear"));

    // The same once more sends nothing, an older one is replaced, and a newer one stays.
    tv.state.files.lock().unwrap().clear();
    set(&tv, "    versionCode=28 minSdk=26 targetSdk=36", &[]);
    assert!(put().ok().unwrap().already && tv.state.files.lock().unwrap().is_empty());
    set(&tv, "    versionCode=29 minSdk=26 targetSdk=36", &[]);
    assert!(says(put()).contains("newer IPanaTV") && tv.state.files.lock().unwrap().is_empty());
    // A recording is never ended by it.
    set(&tv, "    versionCode=27 minSdk=26 targetSdk=36", &[("dumpsys activity services", "* ServiceRecord{1 u0 x/.RecordService}")]);
    assert!(says(put()).contains("recording") && tv.state.files.lock().unwrap().is_empty());
    set(&tv, "    versionCode=27 minSdk=26 targetSdk=36", &[]);
    assert!(!put().ok().unwrap().already);

    set(&tv, "", &[("getprop ro.build.version.sdk", "25")]);
    assert!(says(put()).contains("this TV has Android 7.1"));
    for (answer, word) in [
        ("Failure [INSTALL_FAILED_INSUFFICIENT_STORAGE]", "no room"),
        ("Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: Package x signatures do not match]", "another key"),
        ("Failure [INSTALL_FAILED_VERIFICATION_FAILURE]", "Google's check"),
        ("Failure [INSTALL_FAILED_SOMETHING: with words]", "(INSTALL_FAILED_SOMETHING)"),
        ("", "(no answer)"),
    ] {
        set(&tv, "", &[("pm install", answer)]);
        let said = says(put());
        assert!(said.contains(word), "{answer}: {said}");
        assert!(tv.state.heard.lock().unwrap().last().unwrap().starts_with("rm -f"));
    }
    set(&tv, "", &[]);
    // The connection may break off twice, and the whole file is there in the end.
    tv.state.breaks.store(2, std::sync::atomic::Ordering::Relaxed);
    assert!(!put().ok().unwrap().already && tv.state.files.lock().unwrap()[THERE] == apk);
    tv.state.breaks.store(3, std::sync::atomic::Ordering::Relaxed);
    assert!(says(put()).contains("broke off ("));
    course.stop();
    assert!(says(put()).contains("Stopped"));
    course.begin();
    // It has forgotten this phone, as it does after some time.
    tv.state.known.lock().unwrap().clear();
    assert_eq!(says(put()), "pair");
    forget("SERIAL1");
    assert!(tvs().is_empty());
    // What is saved can't be read, and the key is still the same.
    let bytes = std::fs::read(dir.join("adb")).unwrap();
    assert!(!bytes.windows(4).any(|w| w == [0x30, 0x82, 4, 0xbd]) && !bytes.starts_with(b"["));
    assert_eq!(key().unwrap().open_half(), key().unwrap().open_half());
    let _ = std::fs::remove_file(file);
}

/// With a real Android: REAL is where it listens, APK a version of the app, and PAIR its address for pairing and the code.
#[test]
#[ignore]
fn a_real_android_gets_the_app() {
    let var = |n: &str| std::env::var(n).unwrap_or_default();
    let dir = std::env::temp_dir().join("ipanatv-real");
    std::fs::create_dir_all(&dir).unwrap();
    unsafe { std::env::set_var("IPANATV_DATA", &dir) };
    crate::tests::keep_key();
    if let Some((port, digits)) = var("PAIR").split_once(' ') {
        assert!(pair("127.0.0.1", port.parse().unwrap(), "000000").unwrap_err().contains("wrong"));
        // Nobody types a second code that soon, and Android needs a moment before it takes one.
        std::thread::sleep(std::time::Duration::from_secs(2));
        pair("127.0.0.1", port.parse().unwrap(), digits).unwrap();
        println!("paired");
    }
    let course = Course::new();
    let done = install("127.0.0.1", var("REAL").parse().unwrap(), Path::new(&var("APK")), var("CODE").parse().unwrap(), "test", &course);
    match done {
        Ok(d) => println!("on {}, already: {}", d.name, d.already),
        Err(e) => panic!("{e:?}, after: {}", course.text()),
    }
}
