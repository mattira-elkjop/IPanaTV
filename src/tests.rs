//! Tests of the Windows app. Those of what every system shares are in `core/src/tests.rs`.
use crate::{data, overlay, skip, update, vlc::{self, Meter}};
use std::io::Write;

#[test]
fn links_to_files() {
    assert_eq!(crate::vlc::file_link(std::path::Path::new("C:\\My Subs\\Pä #1.srt")), "file:///C:/My%20Subs/P%C3%A4%20%231.srt");
}

#[test]
fn see_through_controls() {
    let [r, g, b] = overlay::BACKGROUND;
    let mut p = [[r, g, b, 255], [r, g, b, 0], [255, 255, 255, 255], [60, 60, 60, 255]].concat();
    assert!(overlay::see_through(&mut p, overlay::SOLID));
    // The background lets the picture through, white text and buttons are solid.
    assert!(p[3] < 200 && p[3] == p[7] && p[8..12] == [255; 4] && p[15] > p[3]);
    // Windows wants no colour brighter than its solidity.
    assert!(p.chunks(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]));
    // Something else than the controls was read.
    assert!(!overlay::see_through(&mut [0; 64], 175) && !overlay::see_through(&mut [200; 64], 175));
}

#[test]
fn speeds_of_a_stream() {
    use std::time::{Duration, Instant};
    let (start, mut m) = (Instant::now(), Meter::default());
    // 1 MB/s arrives and is used, with counters that wrap around.
    for s in 0..40u32 {
        let bytes = (u32::MAX - 5_000_000).wrapping_add(s * 1_000_000);
        m.add(start + Duration::from_secs(s as u64), bytes, bytes, 1000 + s as i64 * 1000);
    }
    assert!((m.arriving - 1e6).abs() < 1.0 && (m.needed() - 1e6).abs() < 1.0);
}

#[test]
fn updates() {
    for (a, b, is) in [("1.1.0", "1.0.0", true), ("v1.10.0", "1.9.3", true), ("1.0.0", "1.0.0", false), ("0.9", "1.0.0", false)] {
        assert_eq!(update::newer(a, b), is, "{a} {b}");
    }
    let json = r#"{"tag_name":"v2.0.0","assets":[{"name":"notes.txt"},{"name":"IPanaTV-2.0.0.zip","browser_download_url":"https://h.test/a.zip","digest":"sha256:AB"}]}"#;
    assert_eq!(update::read_release(json.as_bytes()).unwrap().version, "2.0.0");
    // Without a checksum it is not used.
    assert!(update::read_release(json.replace("sha256:", "").as_bytes()).is_none());
    assert_eq!(crate::secret::sha256(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");

    let zip = |files: &[(&str, &[u8], bool)]| {
        let (mut out, mut list) = (vec![], vec![]);
        for (name, data, pack) in files {
            let mut e = flate2::write::DeflateEncoder::new(vec![], flate2::Compression::fast());
            e.write_all(data).unwrap();
            let packed = if *pack { e.finish().unwrap() } else { data.to_vec() };
            let method = if *pack { 8u16 } else { 0 };
            let info = [&method.to_le_bytes()[..], &[0, 0, 0x21, 0x58], &[0; 4], &(packed.len() as u32).to_le_bytes(), &(data.len() as u32).to_le_bytes(), &(name.len() as u16).to_le_bytes(), &[0, 0]].concat();
            list.extend([b"PK\x01\x02\x14\0\x14\0\0\0", &info[..], &[0; 10], &(out.len() as u32).to_le_bytes(), name.as_bytes()].concat());
            out.extend([b"PK\x03\x04\x14\0\0\0", &info[..], name.as_bytes(), &packed].concat());
        }
        let n = (files.len() as u16).to_le_bytes();
        let end = [b"PK\x05\x06\0\0\0\0", &n[..], &n, &(list.len() as u32).to_le_bytes(), &(out.len() as u32).to_le_bytes(), &[0, 0]].concat();
        [out, list, end].concat()
    };
    let dir = std::env::temp_dir().join(format!("iptv-update-{}", std::process::id()));
    let (new, old) = (dir.join("new"), dir.join("old"));
    let long = vec![7u8; 100_000];
    update::unzip(&zip(&[("App/", b"", false), ("App/a.exe", &long, true), ("App\\vlc\\b.dll", b"new", false)]), &new).unwrap();
    assert_eq!((std::fs::read(new.join("a.exe")).unwrap(), std::fs::read(new.join("vlc/b.dll")).unwrap()), (long, b"new".to_vec()));
    for bad in ["App/../../x", "App/c:/x"] {
        assert!(update::unzip(&zip(&[(bad, b"x", false)]), &new).is_err());
    }
    std::fs::create_dir_all(old.join("vlc")).unwrap();
    std::fs::write(old.join("vlc/b.dll"), "old").unwrap();
    std::fs::write(old.join("keep.txt"), "mine").unwrap();
    update::replace(&new, &old).unwrap();
    assert_eq!((std::fs::read(old.join("vlc/b.dll")).unwrap(), std::fs::read(old.join("keep.txt")).unwrap()), (b"new".to_vec(), b"mine".to_vec()));
    assert!(!old.join("vlc/b.new").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn at_the_end_of_an_episode() {
    use crate::extras::{After, Extras, Sleep, after};
    let later = Sleep::At(std::time::Instant::now());
    assert_eq!(after(None, true, true, 0), After::Wait);
    assert_eq!(after(Some(later), true, true, 2), After::Wait);
    assert_eq!(after(None, true, true, 3), After::Ask);
    assert_eq!((after(None, false, true, 0), after(None, true, false, 9)), (After::Nothing, After::Nothing));
    assert_eq!((after(Some(Sleep::End), true, true, 0), after(Some(Sleep::End), false, false, 0)), (After::Stop, After::Stop));
    let mut x = Extras::default();
    x.channel("a");
    assert_eq!(x.last_channel(), None);
    // The same one again, as after a lost connection, changes nothing.
    x.channel("b");
    x.channel("b");
    assert_eq!(x.last_channel(), Some("a"));
    x.channel("a");
    assert_eq!(x.last_channel(), Some("b"));
}

/// Whatever two colours are chosen, everything can be read on every surface.
#[test]
fn every_colour_can_be_read() {
    const STEPS: [u8; 8] = [0, 51, 102, 119, 128, 153, 204, 255];
    let any = STEPS.iter().flat_map(|r| STEPS.iter().flat_map(move |g| STEPS.iter().map(move |b| [*r, *g, *b])));
    let own = crate::look::THEMES.iter().map(|t| (t.1, t.2));
    for (background, accent) in any.flat_map(|b| crate::look::ACCENTS.into_iter().chain([b, [0; 3], [255, 0, 0], [0, 0, 255]]).map(move |a| (b, a))).chain(own) {
        let look = crate::look::Look::new(background, accent);
        for surface in [look.bg, look.panel, look.raised] {
            for color in [look.text, look.muted, look.accent_line, look.alert] {
                let c = crate::look::contrast(color, surface);
                assert!(c >= 4.5, "{color:?} on {surface:?} has {c}, with {background:?} and {accent:?}");
            }
        }
        assert!(crate::look::contrast(look.ink, look.accent) >= 4.5, "{accent:?}");
    }
}

#[test]
fn titles_without_their_year() {
    let short = |t: &'static str| data::without_year(t, 2024);
    assert_eq!([short("Film (2024)"), short("Film [2024]"), short("Film - 2024"), short("Film 2024 ")], ["Film"; 4]);
    // Another year, or a title that is only a number, stays.
    assert_eq!([short("Film (2019)"), short("2024"), short("(2024)"), short("Film (2024) 4K")], ["Film (2019)", "2024", "(2024)", "Film (2024) 4K"]);
    assert_eq!([crate::look::count(7), crate::look::count(999), crate::look::count(1000), crate::look::count(1_234_567)], ["7", "999", "1,000", "1,234,567"]);
    assert_eq!([crate::browse::left(60_001), crate::browse::left(3_600_000), crate::browse::length(59), crate::browse::length(7080)], ["2 min left", "1 h 0 min left", "1 min", "1 h 58 min"]);
}

/// Milliseconds between two levels.
const BIT: f64 = 1024.0 / 48.0;

#[test]
fn places_of_levels() {
    // Two seconds at once, then one every second, as VLC does it. The clock goes in steps.
    let mut places = vlc::Places::default();
    let play = |places: &mut vlc::Places, from: i64, seconds: i64| {
        let mut told = places.add(vec![0.5; 94], 0, 48_000);
        let mut given = 94;
        for s in 1..seconds {
            let want = (((s + 2) * 1000) as f64 / BIT) as usize;
            told.extend(places.add(vec![0.5; want - given], from + s * 1000 - s * 37 % 250, 48_000));
            given = want;
        }
        told
    };
    places.open(0);
    let told = play(&mut places, 0, 60);
    let wrong = |told: &[(i64, f32)], from: f64| told.iter().enumerate().map(|(n, t)| (t.0 as f64 - from - n as f64 * BIT).abs()).fold(0.0, f64::max);
    assert!(told.len() > 2_500 && wrong(&told, 0.0) < 300.0, "{} {}", told.len(), wrong(&told, 0.0));
    // After a jump, and in another film that goes on in the middle.
    places.jump();
    assert!(wrong(&play(&mut places, 500_000, 30), 500_000.0) < 500.0);
    places.open(90_000);
    assert!(wrong(&play(&mut places, 90_000, 30), 90_000.0) < 500.0);
}

#[test]
fn chapters_that_are_intros() {
    let is = |name| skip::is_intro(name, 60_000, 95_000);
    assert!(["Intro", "OP", "Opening", "opening credits", "Main Titles", "Title Sequence", "Opening 1"].into_iter().all(is));
    assert!(!["Chapter 1", "Introduction", "Opening scene", "Prologue", "", "Operation", "Part 2", "End titles"].into_iter().any(is));
    assert!(!skip::is_intro("Intro", 0, 2_000) && !skip::is_intro("Opening", 0, 900_000));
}
