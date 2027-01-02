//! What to watch next, series from the provider's own lists, age ratings and scores. Those that save
//! something are part of the storage test, because only that one uses the data folder.
use super::*;
use crate::finder::About;
use crate::info::{self, Info};
use crate::library::{Library, Row, View};
use crate::ratings::{self, Ask, Look, Rated, Ratings};
use crate::store::AllPicks;
use crate::sync::{self, FILE, Place as Where, Sync};
use crate::tv::{Place, Then, Tv};
use std::sync::Mutex;

fn show(lib: &Library, name: &str) -> usize {
    (0..lib.playlist.shows.len()).find(|n| lib.playlist.shows[*n].name == name).unwrap_or_else(|| panic!("no {name}"))
}

fn next(lib: &Library) -> Vec<String> {
    lib.picks.0.get(&lib.account.id).map_or(vec![], |p| p.next.iter().map(|f| f.key.split_once('/').unwrap().1.to_string()).collect())
}

fn watch(lib: &mut Library, rest: &str, position: i64) {
    let key = format!("{}/{rest}", lib.account.id);
    lib.record(Watched { key, title: "x".into(), position, length: 1_000_000, last: crate::now(), ..Default::default() });
}

pub fn what_to_watch_next() {
    afresh();
    let text = |first: u32| series(&[(first, "Alex S01E01"), (first + 1, "Alex S01E02"), (first + 2, "Alex S01E02 4K"), (first + 3, "Alex S01E03")]);
    let mut tv = Tv::default();
    tv.lib = library(&text(1));
    let item = |lib: &Library, rest: &str| lib.find(&format!("a/{rest}")).unwrap();
    for rest in ["series/2", "movie/7", "series/4"] {
        let n = item(&tv.lib, rest);
        assert!(tv.lib.toggle_next(n) && tv.lib.is_next(n));
    }
    assert_eq!(next(&tv.lib), ["series/2", "movie/7", "series/4"]);
    assert_eq!([Section::All, Section::Live, Section::Movies, Section::Series].map(|s| tv.lib.next_in(s)), [3, 0, 1, 2]);
    // It is no favourite, and no history.
    assert!(!tv.lib.is_favourite(Row::Item(item(&tv.lib, "series/2"))) && tv.lib.history.entries.is_empty());
    // Stopped before the end it stays, also in private mode, and until it was watched to the end.
    watch(&mut tv.lib, "series/2", 500_000);
    assert_eq!(next(&tv.lib).len(), 3);
    tv.lib.private = true;
    watch(&mut tv.lib, "series/2", 990_000);
    assert_eq!(next(&tv.lib).len(), 3);
    tv.lib.private = false;
    // Another copy of the same episode counts too.
    watch(&mut tv.lib, "series/3", 990_000);
    assert_eq!((next(&tv.lib), tv.lib.next_in(Section::Series)), (vec!["movie/7".into(), "series/4".to_string()], 1));
    // Watched before, and to be watched again: beginning it does not take it away, only its end does.
    tv.lib.toggle_next(item(&tv.lib, "series/3"));
    assert!(!tv.lib.tidy_next("a"));
    for (position, left) in [(0, true), (40_000, true), (600_000, true), (980_000, false)] {
        watch(&mut tv.lib, "series/3", position);
        assert_eq!(next(&tv.lib).contains(&"series/3".to_string()), left, "at {position}");
    }
    // Marking it by hand is watching it, and taking that back is not adding it.
    let n = item(&tv.lib, "series/4");
    tv.lib.mark(&[n], true);
    tv.lib.mark(&[n], false);
    assert_eq!(next(&tv.lib), ["movie/7"]);
    // It is saved, and found again under another number.
    tv.lib.toggle_next(n);
    tv.lib.picks = AllPicks::load();
    tv.lib.take(Some(data::parse_playlist(text(11))));
    assert_eq!((next(&tv.lib), tv.lib.next_in(Section::Series)), (vec!["movie/7".into(), "series/14".to_string()], 1));
    // One that the provider does not list for a while is not lost.
    tv.lib.take(Some(data::parse_playlist(series(&[(1, "Bea S01E01")]))));
    assert_eq!((next(&tv.lib).len(), tv.lib.next_in(Section::Series)), (2, 0));
    tv.lib.take(Some(data::parse_playlist(text(11))));

    // With the remote control.
    tv.go(Place::Series);
    let names = |tv: &Tv| tv.side().iter().map(|s| (s.name.clone(), s.note.clone())).collect::<Vec<_>>();
    assert_eq!(names(&tv)[1], ("Watch next".into(), "1".into()));
    tv.choose_side(1);
    assert_eq!((tv.lib.view.clone(), tv.lib.rows.len(), tv.covers()), (View::Next, 1, true));
    let line = tv.line(0).unwrap();
    assert_eq!((line.title.as_str(), line.text.as_deref(), line.end.as_str()), ("Alex", Some("Season 1, episode 3"), ""));
    let pick = |tv: &mut Tv, name: &str| {
        let n = tv.menu_of_row(0).iter().position(|o| o.name == name).unwrap_or_else(|| panic!("no {name}"));
        tv.choose(n, 0)
    };
    assert_eq!(pick(&mut tv, "Remove from Watch next"), Then::Lists(0));
    // The empty place stays while it is open, and then goes.
    assert!(tv.lib.rows.is_empty() && names(&tv).iter().any(|n| n.0 == "Watch next"));
    tv.go(Place::Movies);
    tv.go(Place::Series);
    assert!(!names(&tv).iter().any(|n| n.0 == "Watch next") && tv.lib.view == View::All);
    // From the episodes, where the row says so.
    let alex = show(&tv.lib, "Alex");
    tv.open_show(alex, 0);
    assert!(pick(&mut tv, "Add to Watch next") == Then::Lists(0) && tv.line(0).unwrap().end == "Watch next");
    // What waits for the PIN does not show there.
    tv.leave_show();
    assert!(tv.lib.set_pin("2468"));
    tv.lib.toggle_lock("Shows");
    tv.lib.lock();
    assert_eq!((tv.lib.next_in(Section::All), next(&tv.lib).len()), (1, 2));
}

pub fn next_between_devices(dir: &std::path::Path) {
    afresh();
    let folder = dir.join("next");
    std::fs::create_dir_all(&folder).unwrap();
    let (mut tv, mut pc) = (device("tv"), device("pc"));
    let (mut a, mut b) = (Sync::default(), Sync::default());
    a.turn_on(&mut tv, Where::Folder(folder.clone()), "a good password", false).unwrap();
    b.turn_on(&mut pc, Where::Folder(folder.clone()), "a good password", false).unwrap();
    let toggle = |lib: &mut Library, rest: &str| lib.toggle_next(lib.find(&format!("{}/{rest}", lib.account.id)).unwrap());
    let round = |a: &mut Sync, tv: &mut Library, b: &mut Sync, pc: &mut Library| {
        synced(a, tv);
        synced(b, pc);
        synced(a, tv);
    };
    toggle(&mut tv, "series/1");
    toggle(&mut pc, "movie/7");
    round(&mut a, &mut tv, &mut b, &mut pc);
    let all = ["movie/7", "series/1"];
    let sorted = |lib: &Library| { let mut n = next(lib); n.sort(); n };
    assert_eq!((sorted(&tv), sorted(&pc)), (all.map(String::from).to_vec(), all.map(String::from).to_vec()));
    pc.arrange();
    assert_eq!(pc.next_in(Section::All), 2);
    // A device that had version 1.14.0 has kept what it did not know. Its update must not delete that.
    let p = pc.own_picks();
    (p.next, p.knows) = (vec![], 0);
    round(&mut b, &mut pc, &mut a, &mut tv);
    assert_eq!((sorted(&tv).len(), sorted(&pc).len()), (2, 2));
    // Watched to the end on one of them, it goes on both.
    watch(&mut pc, "series/1", 990_000);
    round(&mut b, &mut pc, &mut a, &mut tv);
    assert_eq!((next(&tv), next(&pc)), (vec!["movie/7".to_string()], vec!["movie/7".to_string()]));
    // Watched on a device that did not know of it yet: only if that was after it was put there.
    let time = crate::now();
    toggle(&mut tv, "series/2");
    tv.own_picks().next.iter_mut().for_each(|f| f.added = time - 100);
    at(&mut pc, "series/2", 990_000, time - 200);
    synced(&mut a, &mut tv);
    synced(&mut b, &mut pc);
    assert_eq!(next(&pc).len(), 2);
    at(&mut pc, "series/2", 995_000, time - 50);
    round(&mut b, &mut pc, &mut a, &mut tv);
    assert_eq!((next(&tv), next(&pc)), (vec!["movie/7".to_string()], vec!["movie/7".to_string()]));
    // A backup brings it back.
    let saved = sync::backup(&tv, "a good password", false).unwrap();
    toggle(&mut tv, "movie/7");
    sync::restore(&mut tv, "a good password", &saved).unwrap();
    assert_eq!(next(&tv), ["movie/7"]);

    // The keys for film databases go along only with the logins, and one that is missing deletes none.
    pc.settings.tmdb_key = "abc123".into();
    round(&mut b, &mut pc, &mut a, &mut tv);
    assert_eq!(tv.settings.tmdb_key, "");
    b.set_logins(true);
    round(&mut b, &mut pc, &mut a, &mut tv);
    assert_eq!((tv.settings.tmdb_key.as_str(), pc.settings.tmdb_key.as_str()), ("abc123", "abc123"));
    tv.settings.tmdb_key.clear();
    round(&mut a, &mut tv, &mut b, &mut pc);
    assert_eq!(pc.settings.tmdb_key, "abc123");
    // Nor is one that was typed on a device without logins replaced there.
    tv.settings.tmdb_key = "own".into();
    round(&mut a, &mut tv, &mut b, &mut pc);
    assert_eq!((tv.settings.tmdb_key.as_str(), pc.settings.tmdb_key.as_str()), ("own", "abc123"));
    let text = |file: &[u8]| sync::text_of(file, "a good password");
    let file = folder.join(FILE);
    assert!(text(&std::fs::read(&file).unwrap()).contains("abc123"));
    // Without logins again, the key goes from the file, but not from the devices.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    b.set_logins(false);
    round(&mut b, &mut pc, &mut a, &mut tv);
    assert!(!text(&std::fs::read(&file).unwrap()).contains("abc123"));
    assert_eq!(pc.settings.tmdb_key, "abc123");
}

/// A server that answers each request, by its first line, with what `of` gives, or with a refusal.
fn answers(of: impl Fn(&str) -> Result<String, u16> + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", l.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(vec![]));
    let log = asked.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut b = [0; 4096];
            let n = s.read(&mut b).unwrap_or(0);
            let line = String::from_utf8_lossy(&b[..n]).split(' ').nth(1).unwrap_or("").to_string();
            log.lock().unwrap().push(line.clone());
            let (code, body) = of(&line).map_or_else(|c| (c, String::new()), |b| (200, b));
            let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    (server, asked)
}

pub fn series_without_a_playlist_file() {
    afresh();
    // Alex has two episodes, and a third one later.
    let later = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let more = later.clone();
    let (server, asked) = answers(move |line| {
        let more = more.load(Ordering::Relaxed);
        let action = line.split("action=").nth(1).unwrap_or(if line.contains("get.php") { "file" } else { "" }).to_string();
        Ok(match action.as_str() {
            "file" => return Err(404),
            "get_live_categories" => r#"[{"category_id":"1","category_name":"News"}]"#.into(),
            "get_live_streams" => r#"[{"name":"One","stream_id":1,"category_id":"1"}]"#.into(),
            "get_vod_streams" => r#"[{"name":"A Film (2020)","stream_id":7,"category_id":"9","container_extension":"mkv"}]"#.into(),
            "get_series_categories" => r#"[{"category_id":"4","category_name":"Shows"}]"#.into(),
            "get_series" => format!(r#"[{{"name":"Alex","series_id":21,"category_id":"4","cover":"http://h.test/a.png","last_modified":"{}"}},{{"name":"Bea \"B\" (2021)","series_id":"22","category_id":4,"last_modified":1600000000}},{{"name":"","series_id":23}}]"#, if more { 1_700_000_900 } else { 1_700_000_000 }),
            "get_series_info&series_id=21" => {
                let third = if more { r#",{"id":"103","episode_num":3,"title":"Alex - S01E03 - Three","container_extension":"mkv"}"# } else { "" };
                format!(r#"{{"info":{{"name":"Alex","plot":"P"}},"episodes":{{"1":[{{"id":"101","episode_num":"1","title":"Alex - S01E01 - The Key","container_extension":"mkv","added":"1700000000"}},{{"id":102,"episode_num":2,"season":1,"title":"Second"}}{third}],"2":[{{"id":"201","episode_num":1,"title":"Alex"}}]}}}}"#)
            }
            "get_series_info&series_id=22" => r#"{"info":[],"episodes":[]}"#.into(),
            _ => "[]".into(),
        })
    });
    let account = Account { id: "a".into(), kind: Kind::Xtream, link: server, user: "u".into(), password: "p".into(), ..Default::default() };
    let count = |what: &str| asked.lock().unwrap().iter().filter(|a| a.ends_with(what)).count();
    let mut tv = Tv::default();
    tv.lib.settings.accounts.push(account.clone());
    tv.use_account(account.clone(), net::fetch_playlist(&account).unwrap());
    // The names are there, and no episode was asked for.
    tv.go(Place::Series);
    assert_eq!((tv.lib.rows.len(), tv.lib.titles(Section::Series), count("series_id=21")), (2, 2, 0));
    let line = tv.line(0).unwrap();
    assert_eq!((line.title.as_str(), line.logo.as_deref(), line.end.as_str(), line.badge.as_str(), line.done), ("Alex", Some("http://h.test/a.png"), "", "", false));
    assert_eq!(tv.line(1).unwrap().title.split_whitespace().collect::<Vec<_>>(), ["Bea", "B", "(2021)"]);
    // Nothing of it can be played by mistake, and a search and the orders work.
    assert!(tv.play(0, false).is_none() && tv.lib.next_up(0).0.is_none());
    tv.lib.settings.sort = order::Sort::Added;
    tv.lib.settings.descending = true;
    tv.lib.update_rows();
    assert_eq!(tv.lib.title_of(tv.lib.rows[0]), "Alex");
    let alex = show(&tv.lib, "Alex");
    tv.lib.toggle_favourite(&tv.lib.key_of(Row::Show(alex)), "Alex");
    // Opening it asks for its episodes.
    assert_eq!(tv.press(0), Some(Then::Opened(0)));
    assert!(tv.lib.rows.is_empty());
    let ids = tv.unknown().unwrap();
    assert_eq!(ids, [(21, 1_700_000_000)]);
    assert!(crate::episodes::fetch(&account, &ids));
    assert_eq!(tv.fill(true), Some(1));
    let rows = |tv: &mut Tv| (0..tv.lib.rows.len()).map(|r| { let l = tv.line(r).unwrap(); format!("{} {}", l.number, l.title) }).collect::<Vec<_>>();
    assert_eq!(rows(&mut tv), [" Season 1", "1 The Key", "2 Second", " Season 2", "1 Episode 1"]);
    assert!(tv.unknown().is_none());
    let play = tv.play(1, false).unwrap();
    assert_eq!((play.key.as_str(), play.title.as_str(), play.url.rsplit('/').next()), ("a/series/101", "Alex S01E01 - The Key", Some("101.mkv")));
    assert_eq!(play.next, "Alex S01E02 - Second");
    tv.record(&play.key, &play.title, false, 990_000, 1_000_000);
    tv.played(&play.key, 1);
    // Filling again puts nothing there twice.
    tv.fill(true);
    assert_eq!((tv.lib.rows.len(), tv.lib.playlist.shows[alex].episodes.len()), (5, 3));
    tv.leave_show();
    assert_eq!((tv.lib.rows.len(), tv.lib.titles(Section::Series)), (2, 2));
    // After a new start everything is there without asking, also when the names are sorted out again.
    let before = asked.lock().unwrap().len();
    tv.lib.take(Some(net::read_playlist(&account).unwrap()));
    tv.lib.take(None);
    assert_eq!(asked.lock().unwrap().len(), before);
    let alex = show(&tv.lib, "Alex");
    assert_eq!((tv.lib.playlist.shows[alex].episodes.len(), tv.lib.find("a/series/102").is_some()), (3, true));
    assert_eq!(tv.lib.next_up(alex).0, tv.lib.find("a/series/102"));
    assert!(tv.lib.is_favourite(Row::Show(alex)));
    // One without episodes says so, and opening it is no fault.
    let bea = (0..2).find(|n| *n != alex).unwrap();
    tv.lib.view = View::All;
    tv.open_show(bea, 0);
    assert!(crate::episodes::fetch(&account, &tv.unknown().unwrap()));
    tv.fill(true);
    assert!(tv.lib.rows.is_empty() && tv.status()[1].contains("no episodes"));
    tv.leave_show();
    // A refresh asks only about what has changed, and the new episode is news.
    let before = (count("series_id=21"), count("series_id=22"));
    tv.lib.take(Some(net::fetch_playlist(&account).unwrap()));
    assert_eq!((count("series_id=21"), count("series_id=22")), before);
    later.store(true, Ordering::Relaxed);
    tv.lib.take(Some(net::fetch_playlist(&account).unwrap()));
    assert_eq!((count("series_id=21"), count("series_id=22")), (before.0 + 1, before.1));
    let alex = show(&tv.lib, "Alex");
    assert_eq!(tv.lib.news().iter().map(|(n, p)| (*n, p.new)).collect::<Vec<_>>(), [(alex, 1)]);
    let saved = std::fs::read(account.playlist_file()).unwrap();
    account.delete_files();
    assert!(!account.episodes_file().exists());
    // The rest of the storage test needs it.
    std::fs::write(account.playlist_file(), saved).unwrap();
}

pub fn episodes_put_right() {
    // Titles that leave the season out, or everything. Those that are clear stay as they are.
    let mut lib = library(&series(&[(1, "Alex S01E01"), (2, "Alex EP02"), (3, "Alex EP03"), (4, "Alex S02E01")]));
    let answer = r#"{"info":{"plot":"P"},"episodes":{"1":[{"id":1,"episode_num":9}],"2":[{"id":"2","season":2,"episode_num":"2"},{"id":3,"episode_num":3},{"id":4,"episode_num":1}]}}"#;
    let info: Info = info::read_series(answer.as_bytes()).unwrap();
    let names = lib.put_right(0, &info).unwrap();
    assert_eq!(names.places.iter().map(|(id, p)| (*id, *p)).collect::<Vec<_>>(), [(2, (2, 2)), (3, (2, 3))]);
    // What a search for names knew before does not take the places away.
    lib.names = names;
    lib.take(None);
    let ids = |lib: &Library| lib.playlist.shows[0].episodes.iter().map(|e| (e.season, e.number, info::number(&lib.key_of(Row::Item(e.item as usize))).unwrap())).collect::<Vec<_>>();
    assert_eq!(ids(&lib), [(1, 1, 1), (2, 1, 4), (2, 2, 2), (2, 3, 3)]);
    assert_eq!(lib.playlist.place(2).map(|p| (p.season, p.number)), Some((2, 2)));
    assert!(lib.put_right(0, &info).is_none());
    // The next one after the last clear one is right now.
    assert_eq!(lib.beside(4, true), Some(2));
}

#[test]
fn ages_and_scores_are_read() {
    let film = r#"{"id":5,"imdb_id":"tt5","release_dates":{"results":[{"iso_3166_1":"FI","release_dates":[{"certification":"","type":1},{"certification":"K-16","type":4},{"certification":"K-12","type":3}]},{"iso_3166_1":"US","release_dates":[{"certification":"PG-13","type":3}]},{"iso_3166_1":"SE","release_dates":[{"certification":"","type":3}]}]}}"#;
    let (ages, id) = ratings::read_ages(film.as_bytes()).unwrap();
    assert_eq!((ages.len(), ages["FI"].as_str(), id.as_str()), (2, "K-12", "tt5"));
    let tv = r#"{"external_ids":{"imdb_id":"tt9"},"content_ratings":{"results":[{"iso_3166_1":"DE","rating":"16"},{"iso_3166_1":"US","rating":"NR"}]}}"#;
    let (series, id) = ratings::read_ages(tv.as_bytes()).unwrap();
    assert_eq!((series.get("US"), series["DE"].as_str(), id.as_str()), (None, "16", "tt9"));
    let about = About { series: false, name: "A Film".into(), year: Some(2020) };
    let scores = r#"{"Title":"A Film","Year":"2020","imdbRating":"7.8","imdbID":"tt5","Ratings":[{"Source":"Internet Movie Database","Value":"7.8/10"},{"Source":"Rotten Tomatoes","Value":"91%"}],"Response":"True"}"#;
    assert_eq!(ratings::read_scores(scores.as_bytes(), Some(&about)), Some(("7.8".into(), "91%".into(), "tt5".into())));
    assert_eq!(ratings::read_scores(scores.replace("A Film", "Another").as_bytes(), Some(&about)), None);
    assert_eq!(ratings::read_scores(br#"{"Response":"False","Error":"Movie not found!"}"#, None), None);
    assert_eq!(ratings::read_scores(scores.replace("7.8", "N/A").as_bytes(), None).unwrap().0, "");
    let season = br#"{"Season":"1","Episodes":[{"Episode":"1","imdbRating":"8.1"},{"Episode":"2","imdbRating":"N/A"}]}"#;
    assert_eq!(ratings::read_season(season).unwrap().into_iter().collect::<Vec<_>>(), [(1, "8.1".to_string())]);
    // What is said about it.
    let mut rated = Rated::default();
    (rated.ages, rated.imdb, rated.tomatoes) = (ages, "7.8".into(), "91%".into());
    rated.seasons = [(1, [(1, "8.1".to_string())].into())].into();
    let look = Look { ages: true, scores: true, ..Default::default() };
    assert_eq!(rated.facts(&look, "FI", None, "PG"), ["Rated K-12", "IMDb 7.8", "Rotten Tomatoes 91 %"]);
    assert_eq!(rated.facts(&look, "NO", None, "")[0], "Rated PG-13 in the United States");
    assert_eq!(rated.facts(&look, "FI", Some((1, 1)), ""), ["Rated K-12 for the series", "IMDb 8.1", "IMDb 7.8 for the series"]);
    rated.episodes = [(1, [(1, ("TV-14".to_string(), 1)), (2, (String::new(), 1))].into())].into();
    assert_eq!(rated.facts(&look, "FI", Some((1, 1)), "")[..2], ["Rated TV-14 in the United States", "Rated K-12 for the series"]);
    assert_eq!(rated.facts(&look, "US", Some((1, 1)), "")[..2], ["Rated TV-14", "Rated PG-13 for the series"]);
    assert_eq!((ratings::read_age(br#"{"Rated":"TV-MA"}"#), ratings::read_age(br#"{"Rated":"N/A"}"#), ratings::read_age(b"?")), ("TV-MA".to_string(), String::new(), String::new()));
    // What is still looked for, wasn't found or couldn't be asked is told too, but nothing that is not wanted.
    let keyed = Look { omdb: "k".into(), ..look.clone() };
    let none = Rated::default();
    assert_eq!(none.sought(&keyed, None, "", true), ["Looking for age rating and scores…"]);
    assert_eq!(none.sought(&keyed, None, "", false), ["Couldn't look up age rating and scores"]);
    assert_eq!((none.sought(&look, None, "", true), none.sought(&look, None, "16", true)), (vec!["Looking for age rating…".to_string()], vec![]));
    assert!(none.sought(&Look::default(), None, "", true).is_empty() && rated.sought(&keyed, Some((1, 2)), "", true).is_empty());
    assert_eq!(rated.facts(&look, "FI", Some((1, 2)), "")[1..], ["IMDb 7.8 for the series"]);
    assert_eq!(Rated::default().facts(&look, "FI", None, "16"), ["Rated 16 by your provider"]);
    assert!(Rated::default().facts(&look, "FI", None, "N/A").is_empty() && rated.facts(&Look::default(), "FI", None, "16").is_empty());
    // What the provider tells beside its description.
    let i = info::read_film(br#"{"info":{"plot":"P","mpaa_rating":"PG-13","tmdb_id":"603"},"movie_data":{"added":"1700000000"}}"#).unwrap();
    assert_eq!((i.age.as_str(), i.tmdb, i.added), ("PG-13", 603, 1_700_000_000));
    assert!(ratings::COUNTRIES.windows(2).all(|w| w[0].1.trim_start_matches("the ") < w[1].1.trim_start_matches("the ")));
}

pub fn ages_and_scores_are_asked_for() {
    afresh();
    let (server, asked) = answers(|line| {
        if line.contains("api_key=bad") || line.contains("apikey=bad") {
            return Err(401);
        }
        Ok(match line {
            l if l.starts_with("/3/search/tv") => r#"{"results":[{"id":1,"name":"Alexandra"},{"id":4,"name":"Alex","first_air_date":"2019-01-01"}]}"#.into(),
            l if l.starts_with("/3/tv/4?") => r#"{"external_ids":{"imdb_id":"tt4"},"content_ratings":{"results":[{"iso_3166_1":"FI","rating":"12"}]}}"#.into(),
            l if l.starts_with("/3/tv/99?") => return Err(404),
            l if l.contains("i=tt4&Season=1&Episode=2") => r#"{"Rated":"TV-14","Response":"True"}"#.into(),
            l if l.contains("i=tt4&Season=1") => r#"{"Episodes":[{"Episode":"2","imdbRating":"8.4"}]}"#.into(),
            l if l.contains("i=tt4") => r#"{"Title":"Whatever","Year":"2019–","imdbRating":"7.1","imdbID":"tt4","Response":"True"}"#.into(),
            l if l.contains("t=Alex&type=series") => r#"{"Title":"Alex","Year":"2019–2022","imdbRating":"7.1","imdbID":"tt4","Response":"True"}"#.into(),
            _ => r#"{"Response":"False"}"#.into(),
        })
    });
    unsafe { std::env::set_var("IPANATV_FINDER", &server) };
    let ask = |tmdb: u64, place| Ask { about: About::show("Alex").unwrap(), tmdb, place };
    let look = |ages: &str, scores: &str| Look { ages: true, scores: true, tmdb: ages.into(), omdb: scores.into(), finnish: false };
    let mut r = Ratings::new(|| ());
    let get = |r: &mut Ratings, ask: &Ask, look: &Look, may: bool| {
        for _ in 0..500 {
            r.update();
            let (found, waits) = r.get(ask, look, may);
            // The first answer is what is on the disk.
            if !waits && !r.get(ask, look, may).1 {
                return found.unwrap_or_default();
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("no end");
    };
    // Without a key, or without staying on a title, nobody is asked.
    assert_eq!(r.get(&ask(0, None), &Look { ages: false, ..look("", "") }, true), (None, false));
    get(&mut r, &ask(0, None), &look("good", "good"), false);
    assert!(asked.lock().unwrap().is_empty());
    // The provider's number is wrong here, so the name is looked for.
    let found = get(&mut r, &ask(99, Some((1, 2))), &look("good", "good"), true);
    assert_eq!(found.facts(&look("good", "good"), "FI", Some((1, 2)), ""), ["Rated TV-14 in the United States", "Rated 12 for the series", "IMDb 8.4", "IMDb 7.1 for the series"]);
    // Each is asked once: the wrong number, the name, the title, its scores, the season and the episode.
    assert_eq!(asked.lock().unwrap().len(), 6, "{:?}", asked.lock().unwrap());
    get(&mut r, &ask(99, Some((1, 2))), &look("good", "good"), true);
    let mut again = Ratings::new(|| ());
    get(&mut again, &ask(0, Some((1, 2))), &look("good", "good"), true);
    assert_eq!(asked.lock().unwrap().len(), 6);
    // Nothing but the name and the user's own key goes out.
    assert!(asked.lock().unwrap().iter().all(|a| !a.contains("h.test") && !a.contains("password")));
    // With one of the two keys only, and with one that is refused.
    info::forget();
    let found = get(&mut Ratings::new(|| ()), &ask(0, None), &look("", "good"), true);
    assert_eq!(found.facts(&look("", "good"), "FI", None, ""), ["IMDb 7.1"]);
    info::forget();
    let mut r = Ratings::new(|| ());
    assert!(get(&mut r, &ask(0, None), &look("bad", ""), true).ages.is_empty() && r.problem.unwrap().contains("TMDB"));
    assert_eq!(get(&mut r, &ask(0, None), &look("bad", ""), true).sought(&look("bad", ""), None, "", false), ["Couldn't look up age rating"]);
    let before = asked.lock().unwrap().len();
    get(&mut r, &ask(0, None), &look("bad", ""), true);
    assert_eq!(asked.lock().unwrap().len(), before, "a refused key is tried again and again");
    get(&mut r, &ask(0, None), &look("", "bad"), true);
    assert!(r.problem.unwrap().contains("OMDb"));

    // On the TV, with the key typed there.
    let mut tv = Tv::default();
    tv.lib = library(&series(&[(1, "Alex S01E01"), (2, "Alex S01E02")]));
    tv.lib.country = "FI".into();
    tv.go(Place::Series);
    let line = tv.settings().iter().position(|s| s.name.starts_with("Show age ratings")).unwrap();
    let value = |tv: &Tv, name: &str| tv.settings().iter().find(|s| s.name.starts_with(name)).unwrap().value.clone().unwrap();
    // No key is needed for the ages, and a score can't be had without one.
    assert_eq!((value(&tv, "IMDb"), tv.change(line)), ("Needs a key".into(), Then::Settings));
    assert!(tv.lib.settings.ages);
    let key = tv.settings().iter().position(|s| s.name.starts_with("TMDB key")).unwrap();
    assert_eq!((value(&tv, "TMDB key"), tv.change(key)), ("Not entered".into(), Then::Ask));
    assert!(tv.answer("no key!", 0).is_err());
    assert!(tv.answer("eyJhbGciOi.eyJhdWQi.abc", 0).unwrap_err().contains("API Key"));
    assert_eq!((tv.answer(" good ", 0), tv.lib.settings.ages, tv.lib.settings.tmdb_key.as_str()), (Ok(Then::Settings), true, "good"));
    let region = &tv.settings()[line + 1];
    assert_eq!(region.value.as_deref(), Some("Same as this device: Finland"));
    let about = loop {
        let a = tv.about(0, false);
        if !a.waiting {
            break a;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!(about.facts.starts_with("Rated 12  ·  "), "{}", about.facts);
    assert_eq!(tv.change(line + 1), Then::Menu);
    tv.choose(ratings::COUNTRIES.iter().position(|c| c.0 == "DE").unwrap() + 1, 0);
    assert_eq!(tv.lib.region(), "DE");
    let facts = loop {
        let a = tv.about(0, false);
        if !a.waiting {
            break a.facts;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!(facts.starts_with("Rated 12 in Finland"), "{facts}");
    unsafe { std::env::remove_var("IPANATV_FINDER") };
    // Each key has one place, and taking it away leaves what works without it.
    let on = |tv: &Tv| (tv.lib.settings.find_covers, tv.lib.settings.ages, tv.lib.settings.scores);
    assert_eq!((tv.change(key), tv.answer("", 0), on(&tv)), (Then::Ask, Ok(Then::Settings), (false, true, false)));
    tv.lib.settings.ages = false;
    assert_eq!((tv.change(key), tv.answer("one", 0), on(&tv)), (Then::Ask, Ok(Then::Settings), (true, true, false)));
    let omdb = tv.settings().iter().position(|s| s.name.starts_with("OMDb key")).unwrap();
    assert_eq!((tv.change(omdb), tv.answer("three", 0), on(&tv)), (Then::Ask, Ok(Then::Settings), (true, true, true)));
}

#[test]
fn finnish_ages_are_read() {
    let read = |json: &str, about: Option<About>| crate::kavi::read(&serde_json::from_str::<Vec<serde_json::Value>>(json).unwrap(), &about.unwrap());
    let films = r#"[{"type":"movie","name":"A Girl Walks to the Lake 2","year":2014,"registrationDate":"2015-01-01","agelimit":16},
        {"type":"movie","name":"The Lake","nameFi":"Järvi","year":1990,"registrationDate":"1991-01-01","agelimit":12},
        {"type":"movie","name":"THE LAKE","nameFi":"Järvi","year":1990,"registrationDate":"2018-01-31","agelimit":7},
        {"type":"movie","name":"The Lake (director's cut)","year":1990,"registrationDate":"2019-01-31","agelimit":18},
        {"type":"movie","name":"The Lake 2 - Lost in the Fog","year":1992,"registrationDate":"1992-11-26","agelimit":7},
        {"type":"movie","name":"The Lake","year":2017,"registrationDate":"2017-09-01","agelimit":16},
        {"type":"movie","name":"The Pond","year":2020,"registrationDate":"2020-09-01"},
        {"type":"movie","name":"The Old Pond","year":1980,"registrationDate":"1980-09-01"}]"#;
    // Rated again, the newest counts. Without a year, the strictest of those with the same name.
    for (title, age) in [("The Lake (1990)", Some("7")), ("Järvi (1991)", Some("7")), ("The Lake (2017)", Some("16")), ("The Lake", Some("16")), ("The Lake (2005)", None), ("The Lake 2 (1992)", Some("7")),
        ("The Lake 2: Lost in the Fog", Some("7")), ("The Lake 2 (2014)", None), ("The Lake 3", None), ("The Pond", Some("for all ages")), ("The Old Pond", None)] {
        assert_eq!(read(films, About::film(title)).as_deref(), age, "{title}");
    }
    let shows = r#"[{"type":"series","name":"Alex","agelimit":16},{"type":"series","name":"Alex and Friends"}]"#;
    assert_eq!((read(shows, About::show("Alex (2019)")), read(shows, About::show("Alex and Friends"))), (Some("16".into()), Some("for all ages".into())));
    let episodes = r#"[{"type":"episode","name":"Ep. 1","series":"Alex","season":1,"episode":1,"agelimit":12},{"type":"episode","name":"Ep. 2","series":"Alex","season":1,"episode":2},
        {"type":"episode","name":"Alex","series":"Another","season":1,"episode":1,"agelimit":18},{"type":"episode","name":"Ep. x","series":"Alex","agelimit":18}]"#;
    let found = crate::kavi::read_episodes(&serde_json::from_str::<Vec<_>>(episodes).unwrap(), &About::show("Alex").unwrap());
    assert_eq!(found, [(1, [(1, "12".to_string()), (2, "for all ages".to_string())].into())].into());
    // They count before those of other countries, and only in Finland.
    let mut rated = Rated::default();
    rated.finnish = found;
    rated.ages.insert("FI".into(), "16".into());
    let look = Look { ages: true, finnish: true, ..Default::default() };
    assert_eq!(rated.facts(&look, "FI", Some((1, 1)), ""), ["Rated 12", "Rated 16 for the series"]);
    assert_eq!(rated.facts(&look, "FI", Some((2, 1)), ""), ["Rated 16 for the series"]);
    assert_eq!(rated.facts(&look, "DE", Some((1, 1)), ""), ["Rated 16 in Finland for the series"]);
}

pub fn finnish_ages_are_asked_for() {
    afresh();
    let (server, asked) = answers(|line| {
        Ok(match line {
            l if l.starts_with("/agelimit/alex?type=episode") => r#"[{"type":"episode","series":"Alex","season":1,"episode":2,"agelimit":12}]"#.into(),
            l if l.starts_with("/agelimit/%22alex%22?type=series") => r#"[{"type":"series","name":"Alex","agelimit":16}]"#.into(),
            l if l.starts_with("/agelimit/%22busy") => return Err(503),
            l if l.starts_with("/agelimit/") => "[]".into(),
            _ => return Err(429),
        })
    });
    unsafe { std::env::set_var("IPANATV_FINDER", &server) };
    let look = Look { ages: true, finnish: true, ..Default::default() };
    let get = |r: &mut Ratings, about: Option<About>, place| {
        let ask = Ask { about: about.unwrap(), tmdb: 0, place };
        for _ in 0..500 {
            r.update();
            let (found, waits) = r.get(&ask, &look, true);
            if !waits && !r.get(&ask, &look, true).1 {
                return found.unwrap_or_default();
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("no end");
    };
    let mut r = Ratings::new(|| ());
    // One question for the series and one for all its episodes, and nobody else is asked.
    assert_eq!(get(&mut r, About::show("Alex"), Some((1, 2))).facts(&look, "FI", Some((1, 2)), ""), ["Rated 12", "Rated 16 for the series"]);
    get(&mut r, About::show("Alex"), Some((1, 3)));
    assert_eq!(asked.lock().unwrap().len(), 2, "{:?}", asked.lock().unwrap());
    // What the register does not have is looked for elsewhere. If they are busy, that is no answer, and they
    // are left alone for a while.
    for name in ["Nothing Here", "Nothing There", "Busy"] {
        assert_eq!(get(&mut r, About::film(name), None).sought(&look, None, "", false), ["Couldn't look up age rating"]);
    }
    assert_eq!(asked.lock().unwrap().iter().filter(|a| a.contains("generator=search")).count(), 1);
    crate::wiki::rested();
    unsafe { std::env::remove_var("IPANATV_FINDER") };
}

pub fn covers_and_ages_without_a_key() {
    afresh();
    let (server, asked) = answers(|line| {
        Ok(match line {
            l if l.contains("generator=search") && l.contains("Kaleva") => r#"{"query":{"pages":[
                {"index":3,"title":"Kaleva","description":"Finnish newspaper","extract":"No."},
                {"index":2,"title":"Kaleva (2011 film)","description":"2011 film by A. Person","extract":"Another."},
                {"index":4,"title":"Kaleva (2021 film)","description":"2021 Finnish film","extract":"A film about a lake.","thumbnail":{"source":"https://upload.test/k.jpg","width":250},"pageprops":{"wikibase_item":"Q7"}},
                {"index":1,"title":"Kaleva (soundtrack)","description":"2021 film soundtrack"}]}}"#.into(),
            l if l.contains("props=claims&ids=Q7") => r#"{"entities":{"Q7":{"claims":{
                "P5152":[{"rank":"normal","mainsnak":{"datavalue":{"value":{"id":"Q12"}}}}],
                "P1981":[{"rank":"deprecated","mainsnak":{"datavalue":{"value":{"id":"Q99"}}}},{"rank":"normal","mainsnak":{"datavalue":{"value":{"id":"Q16"}}}}],
                "P1657":[{"rank":"normal","mainsnak":{"snaktype":"novalue"}}],"P31":[]}}}}"#.into(),
            l if l.contains("props=labels") && l.contains("Q12%7CQ16") => r#"{"entities":{"Q12":{"labels":{"en":{"value":"12"}}},"Q16":{"labels":{"en":{"value":"FSK 16"}}}}}"#.into(),
            l if l.starts_with("/search/shows") => "[]".into(),
            _ => "{}".into(),
        })
    });
    unsafe { std::env::set_var("IPANATV_FINDER", &server) };
    let film = About::film("SE - Kaleva (2021) 4K").unwrap();
    assert_eq!(crate::finder::find(&film, "").unwrap().as_deref(), Some("https://upload.test/k.jpg"));
    let plot = crate::finder::find_plot(&film, "").unwrap().unwrap();
    assert!(plot.starts_with("A film about a lake.") && plot.contains("Wikipedia, CC BY-SA"), "{plot}");
    let ages = crate::wiki::ages(&film).unwrap();
    assert_eq!(ages.iter().map(|(c, a)| format!("{c} {a}")).collect::<Vec<_>>(), ["DE 16", "FI 12"]);
    // A film of another year is another film, and a wrong cover is worse than none.
    assert_eq!(crate::finder::find(&About::film("Kaleva (1999)").unwrap(), "").unwrap(), None);
    // A series that the first one does not know is looked for at the second one, and is no film.
    assert_eq!(crate::finder::find(&About::show("Kaleva").unwrap(), "").unwrap(), None);
    assert_eq!(crate::finder::find(&About::film("Nothing").unwrap(), "").unwrap(), None);
    let asked = asked.lock().unwrap();
    assert!(asked.iter().any(|a| a.starts_with("/search/shows")) && !asked.iter().any(|a| a.contains("api_key")));
    for (label, short) in [("PG-13", "PG-13"), ("12A certificate", "12A"), ("For ages 15 and up", "15"), ("K-7", "K-7"), ("U", "U"), ("suitable for all", "for all ages")] {
        assert_eq!(crate::wiki::short(label).as_deref(), Some(short));
    }
    assert_eq!(crate::wiki::short("not known"), None);
    unsafe { std::env::remove_var("IPANATV_FINDER") };
}
pub fn the_tv_looks_for_missing_covers() {
    let mut tv = Tv::default();
    tv.lib = library(&series(&[(1, "Alex (2019) S01E01"), (2, "Alex (2019) S01E02")]));
    tv.go(Place::Series);
    assert_eq!((tv.picture(0, "https://img.test/a.jpg"), tv.picture(0, "")), ("https://img.test/a.jpg".into(), String::new()));
    let line = tv.settings().iter().position(|s| s.name.starts_with("Find missing covers")).unwrap();
    assert_eq!((tv.change(line), tv.lib.settings.find_covers, tv.lib.settings.ages), (Then::Settings, true, false));
    let both = tv.picture(0, "https://img.test/a.jpg");
    let (own, what) = both.split_once('\n').unwrap();
    assert!(own == "https://img.test/a.jpg" && what.starts_with("free\ttv\t"), "{both}");
    let about = About::from_text(what).unwrap();
    assert_eq!((about.series, about.name.as_str()), (true, "Alex"));
    assert_eq!(Some(about), About::show(&tv.lib.playlist.shows[0].name));
    // Another service may know what the first one did not, so that is another question. The key is not in it.
    tv.lib.settings.tmdb_key = "secret".into();
    let what = tv.picture(0, "");
    assert!(what.starts_with("\ntmdb\t") && !what.contains("secret"));
    // Films are looked for with and without a key, and channels never.
    for key in ["", "k"] {
        tv.lib.settings.tmdb_key = key.into();
        let settings = tv.lib.settings.clone();
        tv.lib = library("#EXTM3U\n#EXTINF:-1,The Film (2001)\nhttp://h.test/movie/u/p/1.mkv\n#EXTINF:-1,News\nhttp://h.test/live/u/p/2.ts\n");
        tv.lib.settings = settings;
        tv.go(Place::Movies);
        assert!(!tv.picture(0, "").is_empty());
        tv.go(Place::Live);
        assert_eq!(tv.picture(0, ""), "");
    }
    // Without pictures nothing is looked for either.
    tv.lib.settings.images = false;
    assert!(tv.finds().is_none());
    for bad in ["", "tmdb", "tmdb\ttv\tx\tAlex", "tmdb\ttv\t0\t"] {
        assert!(About::from_text(bad).is_none(), "{bad}");
    }
}

pub fn begins_with_the_last_channel() {
    afresh();
    let mut tv = Tv::default();
    tv.lib = library(&four_channels());
    let live: Vec<String> = tv.lib.playlist.items().filter(|i| i.is_live()).map(|i| data::key("a", i.url)).collect();
    for (n, last) in [(0, 10), (1, 30), (2, 20)] {
        tv.lib.record(Watched { key: live[n].clone(), title: "x".into(), live: true, last, ..Default::default() });
    }
    assert!(tv.first_channel().is_none());
    tv.lib.settings.start_last = true;
    assert_eq!(tv.first_channel().unwrap().key, live[1]);
    // Not one that is hidden or waits for the PIN.
    let group = tv.lib.playlist.groups[tv.lib.playlist.item(tv.lib.find(&live[1]).unwrap()).group].name.clone();
    tv.lib.own_picks().hidden.insert(group.clone());
    tv.lib.arrange();
    assert!(tv.first_channel().is_none());
    tv.lib.own_picks().hidden.clear();
    tv.lib.set_pin("2468");
    tv.lib.toggle_lock(&group);
    tv.lib.lock();
    assert!(tv.first_channel().is_none());
}

/// A touch chooses films and episodes first, and an opened series tells about itself.
pub fn what_a_touch_starts() {
    afresh();
    let mut tv = Tv::default();
    let list = format!("{}#EXTINF:-1 group-title=\"TV\",Channel\nhttp://h.test/live/u/p/9.ts\n", series(&[(1, "Alex S01E01"), (2, "Alex S01E02")]).trim_end().to_string() + "\n");
    tv.lib = library(&list);
    tv.go(Place::Series);
    assert!(!tv.starts(0) && tv.about_opened(false).title.is_empty());
    assert!(matches!(tv.press(0), Some(Then::Opened(_))));
    let at = tv.lib.rows.iter().position(|r| !r.is_heading()).unwrap();
    assert!(tv.starts(at) && !tv.starts(99));
    assert_eq!((tv.about_opened(false).title.as_str(), tv.about(at, false).title.as_str() != "Alex"), ("Alex", true));
    tv.leave_show();
    tv.go(Place::Live);
    assert!(!tv.lib.rows.is_empty() && !tv.starts(0));
    // Searching within a place: in all of it, whichever category is open, and only there.
    let list = "#EXTM3U\n#EXTINF:-1 group-title=\"Drama\",Winter Road (2020)\nhttp://h.test/movie/u/p/1.mkv\n#EXTINF:-1 group-title=\"Comedy\",Road Trip (2021)\nhttp://h.test/movie/u/p/2.mkv\n#EXTINF:-1 group-title=\"Comedy\",Other (2022)\nhttp://h.test/movie/u/p/3.mkv\n#EXTINF:-1 group-title=\"TV\",Road Channel\nhttp://h.test/live/u/p/9.ts\n";
    let mut tv = Tv::default();
    tv.lib = library(list);
    tv.go(Place::Movies);
    let comedy = tv.side_with("COM");
    assert_eq!(comedy.len(), 1);
    tv.choose_side(comedy[0]);
    let count = |tv: &Tv| tv.lib.rows.iter().filter(|r| !r.is_heading()).count();
    assert_eq!((count(&tv), tv.side_with("").len(), tv.side_with("nothing").len()), (2, tv.side().len(), 0));
    tv.find_here("road");
    assert_eq!((count(&tv), tv.place()), (2, Place::Movies));
    tv.find_here("road trip");
    assert_eq!(count(&tv), 1);
    // The category comes back, and what was searched for is not where the place opens again.
    tv.rest(0, "");
    tv.find_here("");
    assert_eq!((count(&tv), tv.side_at(0)), (2, comedy[0]));
    // Another category ends it, and so does another place.
    tv.find_here("winter");
    tv.choose_side(comedy[0]);
    assert_eq!((count(&tv), tv.lib.search.as_str()), (2, ""));
    tv.find_here("winter");
    tv.go(Place::Live);
    assert_eq!((count(&tv), tv.lib.search.as_str()), (1, ""));
    the_search_of_a_tv(list);
}

/// It is reached from the categories and from the titles, and begins with what was there.
fn the_search_of_a_tv(list: &str) {
    use crate::tv::{Place, Tick};
    let more = "#EXTINF:-1 group-title=\"Road shows\",Night Road (2019)\nhttp://h.test/movie/u/p/4.mkv\n#EXTINF:-1 group-title=\"Road sport\",Racing\nhttp://h.test/live/u/p/10.ts\n";
    let mut tv = Tv::default();
    tv.lib = library(&format!("{list}{more}"));
    let titles = |tv: &Tv| (0..tv.lib.rows.len()).map(|r| tv.lib.title_of(tv.lib.rows[r]).to_string()).collect::<Vec<_>>();
    let ticked = |tv: &Tv| tv.sought().unwrap().ticks.into_iter().filter(|t| t.2).map(|t| t.0).collect::<Vec<_>>();
    let groups = |tv: &Tv| tv.sought().unwrap().groups.into_iter().map(|g| (g.name, g.note)).collect::<Vec<_>>();
    tv.go(Place::Movies);
    assert_eq!(tv.seeks(), "Search all movies");
    // From all titles there is no category to stay in.
    tv.seek(false, 0, "");
    assert_eq!((ticked(&tv), tv.sought().unwrap().ticks.len(), titles(&tv).len()), (vec![Tick::Titles], 3, 0));
    assert_eq!((tv.seeks(), tv.seek_end(), tv.sought().is_none()), (String::new(), 0, true));
    let comedy = tv.side_with("comedy")[0];
    tv.choose_side(comedy);
    assert_eq!(tv.seeks(), "Search Comedy");
    let key = tv.key_at(1);
    let before = titles(&tv);
    tv.seek(false, 1, &key);
    // Nothing is searched for, so nothing is shown, and where it was left is not forgotten.
    assert_eq!((ticked(&tv), titles(&tv).len(), tv.place()), (vec![Tick::Titles, Tick::Only], 0, Place::Movies));
    tv.seek_words("road");
    assert_eq!((titles(&tv), tv.sought().unwrap().heading), (vec!["Road Trip (2021)".into()], "Titles in Comedy".into()));
    // One of the two is always looked for.
    tv.seek_tick(0);
    assert_eq!(ticked(&tv), [Tick::Titles, Tick::Only]);
    tv.seek_tick(1);
    assert_eq!(groups(&tv), [("Road shows".to_string(), "1".to_string())]);
    // Everywhere, and no longer only there. The categories of the other parts come after those of this one.
    tv.seek_tick(3);
    assert_eq!((ticked(&tv), titles(&tv).len(), tv.place()), (vec![Tick::Titles, Tick::Groups, Tick::Wide], 4, Place::Movies));
    assert_eq!(groups(&tv), [("Road shows".to_string(), "1".to_string()), ("Road sport".into(), "Live TV".into())]);
    tv.seek_tick(2);
    assert_eq!(ticked(&tv), [Tick::Titles, Tick::Groups, Tick::Only]);
    tv.seek_tick(3);
    tv.seek_tick(0);
    assert_eq!((titles(&tv).len(), ticked(&tv)), (0, vec![Tick::Groups, Tick::Wide]));
    // A newer playlist while it is open, and one that lacks the category.
    tv.lib.update_rows();
    // A category that was found opens in its own part, and leads back to what was found.
    tv.seek_open(1);
    assert_eq!((tv.place(), titles(&tv), tv.sought().is_none(), tv.seeks()), (Place::Live, vec!["Racing".into()], true, "Search Road sport".into()));
    assert!(tv.seek_again() && !tv.seek_again());
    assert_eq!((tv.place(), groups(&tv).len(), tv.sought().unwrap().words), (Place::Movies, 2, "road".into()));
    // In the end everything is where it was.
    assert_eq!((tv.seek_end(), titles(&tv), tv.place(), tv.side_at(0)), (1, before, Place::Movies, comedy));
    assert!(!tv.seek_again() && tv.lib.search.is_empty());
    // From the categories, and another place ends it.
    tv.seek(true, 0, "");
    assert_eq!(ticked(&tv), [Tick::Groups]);
    tv.seek_words("shows");
    tv.seek_open(0);
    tv.choose_side(0);
    assert!(!tv.seek_again());
    tv.seek(true, 0, "");
    tv.go(Place::Live);
    assert_eq!((tv.sought().is_none(), tv.seeks()), (true, "Search all channels".into()));
}

/// Called where the data folder is one for tests.
pub fn found_covers_are_kept() {
    use crate::finder::{About, found, keep};
    let film = About { series: false, name: "Made up".into(), year: Some(2020) };
    let show = About { series: true, ..film.clone() };
    let link = Some("https://i.test/a.jpg".to_string());
    assert_eq!(found(&film, ""), None);
    keep(&film, "", link.clone(), crate::now());
    keep(&show, "", None, crate::now() - 29 * 86_400);
    // By what it is and who was asked. That there is none is known too.
    assert_eq!((found(&film, ""), found(&film, "key"), found(&show, "")), (Some(link.clone()), None, Some(None)));
    keep(&film, "", link, crate::now() - 31 * 86_400);
    assert_eq!(found(&film, ""), None);
}

/// The key for Samsung TVs goes along only if the user wants that, and no other key ever takes its place.
pub fn a_tv_key_goes_along(dir: &std::path::Path) {
    use crate::sync::{self, FILE, Place, Sync};
    let folder = dir.join("tv key");
    std::fs::create_dir_all(&folder).unwrap();
    let (mut phone, mut pc, mut a, mut b) = (device("phone"), device("pc"), Sync::default(), Sync::default());
    let (one, two) = (r#"{"key":"made-up-one","chain":["Zmlyc3Q=","bWlk"]}"#, r#"{"chain":["c2Vjb25k","bWlk"],"key":"made-up-two"}"#);
    a.hold_tv_key(one);
    a.turn_on(&mut phone, Place::Folder(folder.clone()), "a good password", false).unwrap();
    b.turn_on(&mut pc, Place::Folder(folder.clone()), "a good password", false).unwrap();
    let round = |a: &mut Sync, phone: &mut Library, b: &mut Sync, pc: &mut Library| {
        synced(a, phone);
        synced(b, pc);
        synced(a, phone);
    };
    let file = folder.join(FILE);
    let says = |what: &str| sync::text_of(&std::fs::read(&file).unwrap(), "a good password").contains(what);
    round(&mut a, &mut phone, &mut b, &mut pc);
    assert!(a.has_tv_key() && !a.shares_tv_key() && !says("made-up") && !says("no_keys") && b.tv_keys().is_empty());
    a.share_tv_key(true);
    round(&mut a, &mut phone, &mut b, &mut pc);
    assert_eq!(b.tv_keys(), [one]);
    assert!(!b.shares_tv_key() && says("made-up-one"));
    // Neither is it a login, nor does it go with them.
    b.set_logins(true);
    round(&mut a, &mut phone, &mut b, &mut pc);
    b.set_logins(false);
    round(&mut a, &mut phone, &mut b, &mut pc);
    assert_eq!((b.tv_keys().len(), a.shares_tv_key()), (1, true));
    // A version that doesn't know it leaves it out, and the next newer device puts it back: here the phone is lost.
    let older = sync::as_older(&std::fs::read(&file).unwrap(), "a good password");
    std::fs::write(&file, &older).unwrap();
    assert!(!says("made-up"));
    synced(&mut b, &mut pc);
    assert!(says("made-up-one"));
    // A new device has it as soon as it is turned on, also without a playlist. One that made another meanwhile adds that.
    let (mut new, mut c) = (Library { part: crate::data::Section::All, ..Default::default() }, Sync::default());
    c.hold_tv_key(two);
    c.turn_on(&mut new, Place::Folder(folder.clone()), "a good password", false).unwrap();
    c.share_tv_key(true);
    synced(&mut c, &mut new);
    assert_eq!(c.tv_keys(), [one]);
    synced(&mut c, &mut new);
    synced(&mut b, &mut pc);
    let all = b.tv_keys();
    assert!(all.len() == 2 && all.contains(&one.to_string()) && all.contains(&two.to_string()), "{all:?}");
    // Going back to another day takes none away.
    let point = b.earlier()[0].1.clone();
    b.go_back(&mut pc, &point, true, || ());
    for _ in 0..3000 {
        b.take(&mut pc);
        if !b.waits() { break }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    synced(&mut b, &mut pc);
    assert_eq!(b.tv_keys().len(), 2);
    // Turned off on one device, it is gone from the file, the restore points and the other devices' ticks.
    a.share_tv_key(false);
    for _ in 0..2 {
        round(&mut a, &mut phone, &mut b, &mut pc);
        synced(&mut c, &mut new);
    }
    assert!(!says("made-up") && !c.shares_tv_key() && a.has_tv_key() && b.tv_keys().is_empty());
    for (_, id) in b.earlier() {
        assert!(!sync::text_of(&std::fs::read(folder.join(id)).unwrap(), "a good password").contains("made-up"));
    }
    // It can be turned on again, and what isn't a key is never written down.
    a.share_tv_key(true);
    round(&mut a, &mut phone, &mut b, &mut pc);
    assert_eq!(b.tv_keys(), [one]);
    c.hold_tv_key("nonsense");
    c.share_tv_key(true);
    synced(&mut c, &mut new);
    assert_eq!(c.tv_keys(), [one]);
}

/// Live TV, movies and series, each with a category of the same name.
const SAME_NAMES: &str = "#EXTM3U\n#EXTINF:-1 group-title=\"Kids\",One\nhttp://h.test/live/u/p/1.ts\n#EXTINF:-1 group-title=\"Kids\",A Film (2020)\nhttp://h.test/movie/u/p/2.mkv\n#EXTINF:-1 group-title=\"Kids\",A Show S01E01\nhttp://h.test/series/u/p/4.mkv\n#EXTINF:-1 group-title=\"Other\",B Film (2021)\nhttp://h.test/movie/u/p/3.mkv\n";
fn same_names(id: &str) -> Library {
    let mut lib = library(SAME_NAMES);
    lib.account = Account { id: id.into(), name: "Home".into(), link: "http://h.test".into(), user: "u".into(), password: "p".into(), kind: Kind::Xtream, ..Default::default() };
    lib.settings.accounts = vec![lib.account.clone()];
    lib.take(None);
    lib
}

/// In live TV, movies, series and all at once.
fn per_part<T>(f: impl Fn(Section) -> T) -> [T; 4] {
    [f(Section::Live), f(Section::Movies), f(Section::Series), f(Section::All)]
}

pub fn each_part_has_locks_of_its_own() {
    use crate::library::Lock;
    afresh();
    let mut lib = same_names("a");
    let kids = lib.playlist.groups.iter().position(|g| g.name == "Kids").unwrap();
    lib.set_pin("2468");
    lib.settings.section = Section::Movies;
    lib.toggle_lock("Kids");
    assert!(lib.is_locked("Kids"));
    assert_eq!(per_part(|s| lib.lock_of(kids, s)), [Lock::None, Lock::Open, Lock::None, Lock::Open]);
    lib.lock();
    assert_eq!(per_part(|s| lib.lock_of(kids, s)), [Lock::None, Lock::Closed, Lock::None, Lock::Closed]);
    assert_eq!(per_part(|s| lib.shuts(kids, s)), [false, true, false, false], "what is not locked can still be opened");
    assert_eq!((per_part(|s| lib.count_in(kids, s)), per_part(|s| lib.titles(s))), ([1, 0, 1, 2], [1, 1, 1, 3]));
    // Neither the category nor all titles at once show the film.
    let shown = |lib: &mut Library, s, view: &View| {
        (lib.settings.section, lib.view) = (s, view.clone());
        lib.update_rows();
        lib.rows.iter().map(|r| lib.title_of(*r).to_string()).collect::<Vec<_>>()
    };
    let group = View::Group("Kids".into());
    assert_eq!([Section::Live, Section::Movies, Section::Series, Section::All].map(|s| shown(&mut lib, s, &group).len()), [1, 0, 1, 2]);
    assert!(!shown(&mut lib, Section::All, &View::All).iter().any(|t| t.contains("A Film")));
    // A series in the same category stays open when everything is locked.
    lib.view = View::Show(0);
    lib.settings.section = Section::Series;
    lib.lock();
    assert_eq!(lib.view, View::Show(0));

    // Hiding goes by part as well, and both are still so after a start.
    lib.settings.section = Section::Series;
    lib.hide(&["Kids".into()], true);
    assert_eq!(per_part(|s| lib.hides(kids, s)), [false, false, true, false]);
    let picks = crate::store::AllPicks::load();
    let p = &picks.0["a"];
    assert_eq!((&p.locked_in["Kids"], &p.hidden_in["Kids"]), (&vec![Section::Movies], &vec![Section::Series]));
    assert!(p.locked.contains("Kids") && p.hidden.contains("Kids"), "an earlier version keeps it shut");
    lib.hide(&["Kids".into()], false);
    assert!(lib.own_picks().hidden.is_empty() && lib.own_picks().hidden_in.is_empty());
    lib.unlock("2468");
    lib.settings.section = Section::Movies;
    lib.toggle_lock("Kids");
    assert!(lib.own_picks().locked.is_empty() && lib.own_picks().locked_in.is_empty());

    // What an earlier version has locked or hidden stays so everywhere, until it is opened in one part.
    lib.own_picks().locked.insert("Kids".into());
    lib.own_picks().hidden.insert("Kids".into());
    lib.arrange();
    assert_eq!((per_part(|s| lib.lock_of(kids, s)), per_part(|s| lib.hides(kids, s))), ([Lock::Open; 4], [true; 4]));
    lib.toggle_lock("Kids");
    lib.hide(&["Kids".into()], false);
    assert_eq!(per_part(|s| lib.lock_of(kids, s)), [Lock::Open, Lock::None, Lock::Open, Lock::Open]);
    assert_eq!(per_part(|s| lib.hides(kids, s)), [true, false, true, false]);
    // Without a PIN there are no locks to see.
    lib.set_pin("");
    assert_eq!(per_part(|s| lib.lock_of(kids, s)), [Lock::None; 4]);

    // A category that is new in one part only is hidden there only.
    afresh();
    let mut lib = library("#EXTM3U\n");
    let list = |text: &str| Some(data::parse_playlist(text.into()));
    lib.take(list("#EXTM3U\n#EXTINF:-1 group-title=\"Kids\",One\nhttp://h.test/live/u/p/1.ts\n"));
    lib.settings.hide_new = true;
    lib.take(list(SAME_NAMES));
    let kids = lib.playlist.groups.iter().position(|g| g.name == "Kids").unwrap();
    assert_eq!(per_part(|s| lib.hides(kids, s)), [false, true, true, false]);
    // An earlier version knew the names only.
    lib.own_picks().known_in.clear();
    lib.hide(&["Kids".into()], false);
    lib.take(list(SAME_NAMES));
    lib.settings.section = Section::All;
    lib.hide(&["Kids".into()], false);
    lib.take(list(SAME_NAMES));
    assert_eq!(per_part(|s| lib.hides(kids, s)), [false; 4]);
}

pub fn locks_between_devices(dir: &std::path::Path) {
    afresh();
    let folder = dir.join("locks");
    std::fs::create_dir_all(&folder).unwrap();
    let (mut tv, mut pc) = (same_names("tv"), same_names("pc"));
    // Both are set up like that here, so that the locks can be seen.
    tv.set_pin("2468");
    pc.set_pin("1357");
    let kids = tv.playlist.groups.iter().position(|g| g.name == "Kids").unwrap();
    let locked = |lib: &Library| [Section::Live, Section::Movies, Section::Series].map(|s| lib.lock_of(kids, s) != crate::library::Lock::None);
    let hidden = |lib: &Library| [Section::Live, Section::Movies, Section::Series].map(|s| lib.hides(kids, s));
    let (mut a, mut b) = (Sync::default(), Sync::default());
    a.turn_on(&mut tv, Where::Folder(folder.clone()), "a good password", false).unwrap();
    b.turn_on(&mut pc, Where::Folder(folder), "a good password", false).unwrap();
    let toggle = |lib: &mut Library, s| {
        lib.settings.section = s;
        lib.toggle_lock("Kids");
    };
    toggle(&mut tv, Section::Movies);
    tv.settings.section = Section::Series;
    tv.hide(&["Kids".into()], true);
    synced(&mut a, &mut tv);
    synced(&mut b, &mut pc);
    pc.arrange();
    assert_eq!((locked(&pc), hidden(&pc)), ([false, true, false], [false, false, true]));
    // Each locks it in one more part before it hears of the other: both count.
    toggle(&mut tv, Section::Live);
    toggle(&mut pc, Section::Series);
    synced(&mut a, &mut tv);
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    tv.arrange();
    pc.arrange();
    assert_eq!((locked(&tv), locked(&pc)), ([true; 3], [true; 3]));
    // Opened in one part on one device, it is so on the other, and the rest stays shut.
    toggle(&mut pc, Section::Movies);
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    tv.arrange();
    assert_eq!(locked(&tv), [true, false, true]);

    // A device that had an earlier version until now knows the name only, and takes nothing away.
    pc.own_picks().locked_in.clear();
    pc.arrange();
    assert_eq!(locked(&pc), [true; 3]);
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    tv.arrange();
    pc.arrange();
    assert_eq!((locked(&tv), locked(&pc)), ([true, false, true], [true, false, true]));
    // An earlier version takes the whole lock away: then it is gone everywhere.
    pc.own_picks().locked.remove("Kids");
    pc.save_picks();
    synced(&mut b, &mut pc);
    synced(&mut a, &mut tv);
    tv.arrange();
    assert_eq!((locked(&tv), hidden(&tv)), ([false; 3], [false, false, true]));
}

/// Every way to a title that does not go through its category: none may show or play what is locked.
pub fn nothing_leads_round_a_lock() {
    afresh();
    let account = Account { link: "http://h.test".into(), user: "u".into(), password: "p".into(), ..Account::new(Kind::Xtream) };
    let channel = |n: u32, name: &str, group: &str| format!("#EXTINF:-1 tvg-id=\"c{n}\" group-title=\"{group}\",{name}\nhttp://h.test/live/u/p/{n}.ts\n");
    let text = ["#EXTM3U\n".to_string(), channel(1, "Plain FHD", "Open"), channel(2, "Secret One", "Shut"), channel(3, "Plain SD", "Shut"),
        "#EXTINF:-1 group-title=\"Shut\",Secret Film (2020)\nhttp://h.test/movie/u/p/4.mkv\n#EXTINF:-1 group-title=\"Open\",Open Film (2021)\nhttp://h.test/movie/u/p/5.mkv\n".into()].concat();
    let mut tv = Tv::default();
    tv.use_account(account, data::parse_playlist(text));
    tv.go(Place::Live);
    let key = |tv: &Tv, n: usize| tv.lib.key_of(Row::Item(n));
    let (plain, secret, film) = (key(&tv, 0), key(&tv, 1), key(&tv, 3));
    let t = crate::now() / 60 * 60;
    tv.take_guide(guide_of(&[("c2", t - 7200, t - 3600, "Secret Past"), ("c2", t - 600, t + 600, "Secret Now"), ("c2", t + 30, t + 900, "Secret Soon")]));
    tv.lib.kept.days.extend([(1, 2), (2, 2)]);
    tv.lib.set_pin("2468");
    for part in [Section::Live, Section::Movies] {
        tv.lib.settings.section = part;
        tv.lib.toggle_lock("Shut");
    }
    // While it is open, the user watches and saves things from it.
    assert_eq!(tv.lighter(&plain).len(), 1);
    let past = tv.lib.replay(1, "Secret Past", t - 7200, t - 3600, 0).unwrap().key;
    for (k, title) in [(&past, "Secret One: Secret Past"), (&film, "Secret Film"), (&format!("{}/movie/9", tv.lib.account.id), "Secret Gone")] {
        tv.record(k, title, false, 300_000, 3_600_000);
    }
    tv.lib.toggle_next(3);
    tv.lib.toggle_favourite(&secret, "Secret One");
    tv.lib.add_folder("Mine", Section::Live);
    tv.lib.toggle_in_folder("Mine", &secret, "Secret One");
    tv.lib.toggle_reminder(1, "Secret Soon", t + 30);
    tv.lib.toggle_reminder(0, "Plain Soon", t + 40);
    assert!(tv.play_channel(&secret).is_some() && tv.play_channel(&plain).is_some());
    assert!(tv.last_channel().is_some_and(|p| p.key == secret));
    // What plays is part of it, so the app has to end it.
    assert!(tv.lock());

    assert!(tv.last_channel().is_none_or(|p| p.key != secret), "the channel before");
    assert!(tv.play_channel(&secret).is_none() && tv.play_channel(&plain).is_some());
    assert!(!tv.lock(), "what plays now is open");
    assert!(tv.last_channel().is_none(), "the channel before, the other way");
    assert!(tv.lighter(&plain).is_empty(), "a lighter copy in the locked category");
    assert!(tv.lib.replay(1, "", t - 7200, t - 3600, 0).is_none() && tv.lib.replay_key(&past, "", 0).is_none(), "a programme of the past");
    assert_eq!([&plain, &secret, &past, &film].map(|k| tv.lib.is_key_open(k)), [true, false, false, false]);
    assert_eq!(tv.reminder().map(|r| r.title), Some("Plain Soon".into()), "a reminder would tell its name");
    assert!(tv.reminder().is_none());
    // No list, no search, and no number tells of it.
    for place in [Place::Search, Place::Live, Place::Movies] {
        tv.go(place);
        for n in 0..tv.side().len() {
            tv.choose_side(n);
            for words in ["", "secret", "plain", "film"] {
                tv.search(words);
                let shown: Vec<String> = (0..tv.lib.rows.len()).filter_map(|r| tv.line(r)).map(|l| format!("{} {:?}", l.title, l.text)).collect();
                assert!(!shown.iter().any(|t| t.contains("Secret") || t.contains("Plain SD")), "{place:?} {n} {words}: {shown:?}");
            }
            tv.search("");
        }
    }
    // With the PIN all of it is there again, and the reminder has waited.
    assert!(tv.lib.unlock("2468"));
    assert_eq!(tv.reminder().map(|r| r.title), Some("Secret Soon".into()));
    assert!(tv.lib.replay_key(&past, "", 0).is_some() && tv.play_channel(&secret).is_some());
}

/// A provider that renames a locked category, or splits it, does not open it.
pub fn a_lock_follows_a_renamed_category() {
    afresh();
    let list = |groups: [&str; 4]| data::parse_playlist(groups.iter().enumerate().map(|(n, g)| format!("#EXTINF:-1 group-title=\"{g}\",Film {n} (2020)\nhttp://h.test/movie/u/p/{n}.mkv\n")).collect());
    let mut lib = same_names("a");
    lib.take(Some(list(["Late", "Late", "Day", "Day"])));
    lib.settings.section = Section::Movies;
    lib.set_pin("2468");
    lib.toggle_lock("Late");
    lib.lock();
    let shut = |lib: &Library| lib.playlist.groups.iter().enumerate().filter(|(n, g)| g.count(Section::Movies) > 0 && lib.shuts(*n, Section::Movies)).map(|(_, g)| g.name.clone()).collect::<Vec<_>>();
    lib.take(Some(list(["Late night", "Late movies", "Day", "Day"])));
    let mut both = shut(&lib);
    both.sort();
    assert_eq!(both, ["Late movies", "Late night"]);
    // Titles that move to a category which was open before are the provider's choice, and it stays open.
    lib.take(Some(list(["Day", "Late movies", "Day", "Day"])));
    assert_eq!(shut(&lib), ["Late movies"]);
    lib.take(Some(list(["Late", "Late", "Day", "Day"])));
    assert_eq!(shut(&lib), ["Late"], "the old name is still locked");
}

/// A phone records into a folder in the network. The TV finds it there, by the files alone, and through the sync it
/// learns the folder, the channel and how far it was watched.
pub fn recordings_of_other_devices() {
    use crate::recorder::{How, Recording};
    use crate::share::Login;
    use crate::sync::Bundle;
    afresh();
    let dir = crate::store::folder().join("far recordings");
    std::fs::create_dir_all(&dir).unwrap();
    crate::place::tests::set(&dir, true);
    let start = crate::now() / 60 * 60 - 3 * 86_400 + 17;
    let name = |title: &str, at: i64, more: &str| format!("{title} {}{more}.ts", crate::when(at, "%Y-%m-%d %H.%M"));
    let put = |file: &str, size: usize| std::fs::write(dir.join(file), vec![0u8; size]).unwrap();
    let (mut phone, mut tv) = (device("phone"), device("tv"));
    let first = name("News_ late", start, "");
    put(&first, 188 * 20);
    phone.recorder.add(Recording { key: format!("phone/rec/{start}"), channel: "phone/live/11".into(), name: "Eleven".into(), title: "News: late".into(), start, folder: dir.clone(), parts: vec![first.clone()], length: 3_600_000, size: 188 * 20, how: How::Whole, ..Default::default() });
    // Another one in two files, one whose beginning is gone, and files that are none of the app's.
    put(&name("Film", start + 7200, ""), 188 * 30);
    put(&name("Film", start + 7200, " part 2"), 188 * 10);
    put(&name("Half", start + 9000, " part 2"), 3000);
    for other in ["holiday.ts", "2027-01-01 20.00.ts", "Notes 2027-01-01 20.00.txt"] {
        put(other, 100);
    }

    tv.recorder.look_at(&dir, "tv");
    let all = tv.recorder.list();
    assert_eq!(all.iter().map(|r| (&*r.title, r.parts.len(), r.size, r.found)).collect::<Vec<_>>(), [("News_ late", 1, 188 * 20, true), ("Film", 2, 188 * 40, true)]);
    assert_eq!(all[0].key, format!("tv/rec/{}", start / 60 * 60));
    // Once more changes nothing, and the phone does not take its own for another's.
    tv.recorder.take_changed();
    tv.recorder.look_at(&dir, "tv");
    assert!(!tv.recorder.take_changed() && tv.recorder.count() == 2);
    phone.recorder.look_at(&dir, "phone");
    assert_eq!(phone.recorder.list().iter().map(|r| (&*r.title, r.found)).collect::<Vec<_>>(), [("News: late", false), ("Film", true)]);

    // Of an unknown channel nobody knows whether it is a locked one.
    let shown = |lib: &mut Library| { lib.view = View::Recordings; lib.update_rows(); lib.rows.len() };
    tv.set_pin("2468");
    tv.toggle_lock("News 1");
    assert_eq!(shown(&mut tv), 2);
    tv.lock();
    assert_eq!(shown(&mut tv), 0);
    assert!(!tv.is_key_open(&all[0].key));

    // The folder and its login go along only with a tick of their own, and not with that for the other logins.
    phone.settings.share_folder = "smb://nas/video".into();
    phone.settings.record_folder = phone.settings.share_folder.clone();
    phone.settings.shares = vec![Login { host: "nas".into(), user: "me".into(), password: "secret word".into() }];
    let watched = |lib: &mut Library, key: &str, position: i64, last: i64| lib.history.record(Watched { last, length: 3_600_000, ..film(key, position) });
    watched(&mut phone, &format!("phone/rec/{start}"), 1_200_000, crate::now() - 50);
    let (mut a, mut b) = (Bundle::default(), Bundle::default());
    fn share(one: &mut Bundle, lib: &mut Library, other: &Bundle, logins: bool) -> bool {
        // With the tick for the folder in the network.
        let news = one.note(lib, true) | (logins && one.note_share(lib));
        one.join(other);
        one.put(lib, |_| true);
        one.put_share(lib, logins);
        news
    }
    share(&mut a, &mut phone, &b, false);
    share(&mut b, &mut tv, &a, false);
    assert!(tv.settings.share_folder.is_empty() && tv.settings.shares.is_empty());
    let r = tv.recorder.get(&all[0].key).unwrap();
    assert_eq!((&*r.channel, &*r.name, &*r.title, r.length), ("tv/live/11", "Eleven", "News: late", 3_600_000));
    assert_eq!(tv.history.get(&r.key).unwrap().position, 1_200_000);
    share(&mut a, &mut phone, &b, true);
    share(&mut b, &mut tv, &a, true);
    assert_eq!((&*tv.settings.share_folder, &tv.settings.shares), ("smb://nas/video", &phone.settings.shares));
    assert!(tv.settings.record_folder.is_empty(), "where it records to is its own choice");
    // Watched further on the TV, and then it is quiet: no device undoes what the other has written.
    watched(&mut tv, &all[0].key, 2_000_000, crate::now() - 10);
    for _ in 0..2 {
        share(&mut b, &mut tv, &a, true);
        share(&mut a, &mut phone, &b, true);
    }
    assert_eq!(phone.history.get(&format!("phone/rec/{start}")).unwrap().position, 2_000_000);
    assert!(!share(&mut b, &mut tv, &a, true) && !share(&mut a, &mut phone, &b, true));
    // Removed here, it does not come back.
    tv.settings.forget_shares();
    share(&mut b, &mut tv, &a, true);
    assert!(tv.settings.shares.is_empty() && !phone.settings.shares.is_empty());

    // While the folder is away, nothing is taken for deleted. What the phone deletes goes from the TV.
    crate::place::tests::set(&dir, false);
    tv.recorder.look_at(&dir, "tv");
    assert_eq!(tv.recorder.count(), 2);
    crate::place::tests::set(&dir, true);
    std::fs::remove_file(dir.join(&first)).unwrap();
    tv.recorder.look_at(&dir, "tv");
    assert_eq!(tv.recorder.list().iter().map(|r| &*r.title).collect::<Vec<_>>(), ["Film"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A short password may stay in use, but nothing that others could do harm with is added under it.
pub(super) fn passwords_for_the_sync() {
    use crate::sync::{Extra, Place, will_do};
    let words: Vec<String> = (0..50).map(|_| crate::secret::phrase()).collect();
    for w in &words {
        assert!(w.split(' ').count() == 4 && w.chars().all(|c| c.is_ascii_lowercase() || c == ' ') && will_do(w, true).is_ok(), "{w}");
    }
    assert!(words.iter().collect::<std::collections::HashSet<_>>().len() == 50);
    for (password, plain, logins) in [("short", false, false), ("eightlet", true, false), ("111111111111", true, false), ("a good password", true, true)] {
        assert_eq!((will_do(password, false).is_ok(), will_do(password, true).is_ok()), (plain, logins), "{password}");
    }
    let dir = std::env::temp_dir().join(format!("ipanatv-words-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut lib = Library::default();
    let mut sync = crate::sync::Sync::default();
    sync.turn_on(&mut lib, Place::Folder(dir.clone()), "eightlet", false).unwrap();
    assert!(!sync.is_strong_enough() && !sync.logins());
    assert!(sync.include_with(Extra::Logins, "eightle2").is_err() && !sync.logins());
    sync.include_with(Extra::Logins, &words[0]).unwrap();
    assert!(sync.logins() && sync.is_strong_enough() && sync.begin_anew("eightlet").is_err());
    // Who had logins under a short one before goes on, and a device that joins them may too.
    sync.turn_on(&mut lib, Place::Folder(dir.clone()), "eightlet", true).unwrap();
    assert!(sync.is_strong_enough() && sync.logins());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Reminders while the app is closed: what the system is told, and when.
pub fn reminders_without_the_app() {
    use crate::remind::{Call, due, keep, next, times};
    afresh();
    let mut lib = device("a");
    let t = crate::now();
    let wanted = |lib: &mut Library, n: usize, title: &str, start: i64| lib.toggle_reminder(n, title, start);
    wanted(&mut lib, 0, "Late", t + 7200);
    wanted(&mut lib, 1, "Soon", t + 1200);
    // It is off on a TV, until the user turns it on.
    keep(&lib, t);
    assert_eq!((next(), times()), (None, vec![]));
    lib.settings.remind_closed = Some(true);
    keep(&lib, t);
    assert_eq!(next(), Some(t + 1140), "a minute before");
    lib.settings.remind_early = 10;
    keep(&lib, t);
    assert_eq!((next(), times().len()), (Some(t + 600), 2));
    // The app is closed, and the time comes: once, with when it starts and where.
    assert!(due(t + 599).is_empty());
    let all = due(t + 600);
    let name = lib.name_of(1);
    assert_eq!(all.iter().map(Call::text).collect::<Vec<_>>(), [("Soon".to_string(), format!("Starts {} on {name}", crate::when(t + 1200, "%H:%M")))]);
    assert!(due(t + 601).is_empty());
    assert_eq!(crate::store::load_calls().len(), 1, "what was told is still on the disk");
    // Opened then, the app asks whether to watch it, and the system isn't told again.
    keep(&lib, t + 605);
    assert_eq!(next(), Some(t + 6600));
    assert_eq!(lib.take_reminder(t + 605).unwrap().title, "Soon");
    // One that nobody was told of in time is not told much later.
    assert!(due(t + 7200 + 901).is_empty() && next().is_none());
    // A locked channel tells nothing, whether the PIN was entered or not.
    keep(&lib, t);
    lib.set_pin("2468");
    let group = lib.playlist.groups[lib.playlist.item(0).group].name.clone();
    lib.settings.section = Section::Live;
    lib.toggle_lock(&group);
    for shut in [false, true] {
        if shut { lib.lock() } else { assert!(lib.unlock("2468")) }
        keep(&lib, t);
        let call = crate::store::load_calls().remove(0);
        assert_eq!((call.title.as_str(), call.channel.as_str(), call.start), ("", "", t + 7200));
        assert!(!call.text().0.contains("Late") && !call.text().1.contains(" on "));
    }
    assert_eq!((lib.take_reminder(t + 7000), lib.locked_reminder(t + 7000)), (None, Some(t + 7200)));
    lib.unlock("2468");
    assert_eq!((lib.locked_reminder(t + 7000), lib.take_reminder(t + 7000).unwrap().title.as_str()), (None, "Late"));
    // A PIN for the whole app hides the titles of every channel.
    lib.toggle_lock(&group);
    wanted(&mut lib, 1, "Evening", t + 9000);
    lib.settings.lock_app = true;
    keep(&lib, t);
    assert_eq!(crate::store::load_calls()[0].title, "");
    lib.settings.lock_app = false;
    keep(&lib, t);
    assert_eq!(crate::store::load_calls()[0].title, "Evening");
    // Turned off, nothing is left.
    lib.settings.remind_closed = Some(false);
    keep(&lib, t);
    assert!(next().is_none() && crate::store::load_calls().is_empty());
}

/// The guide that was saved is shown at once, and does not keep a newer one from coming.
pub fn a_saved_guide_is_refreshed() {
    afresh();
    let account = Account { link: "http://h.test".into(), user: "u".into(), password: "p".into(), ..Account::new(Kind::Xtream) };
    let list = || data::parse_playlist("#EXTM3U\n#EXTINF:-1 tvg-id=\"c1\" group-title=\"Day\",One\nhttp://h.test/live/u/p/1.ts\n".into());
    let t = crate::now();
    let file = account.guide_file(0);
    for hours in [12, 0, 24] {
        let mut tv = Tv::default();
        tv.use_account(account.clone(), list());
        tv.lib.settings.refresh_hours = hours;
        assert!(tv.guide_due(true), "there is none yet");
        std::fs::write(&file, b"made up").unwrap();
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 86_400)).unwrap();
        // Opened again some days later. Something plays at first, so the question comes later than usual.
        let mut tv = Tv::default();
        tv.use_account(account.clone(), list());
        tv.lib.settings.refresh_hours = hours;
        tv.take_saved_guide(guide_of(&[("c1", t - 600, t + 600, "Now")]));
        assert!(tv.guides() && tv.guide_due(false), "{hours}");
        assert!(!tv.guide_due(false), "not at once again");
        tv.take_guide(guide_of(&[("c1", t - 600, t + 600, "Now")]));
        assert!(!tv.guide_due(false) && !tv.guide_due(true));
        std::fs::remove_file(&file).unwrap();
    }
    // By hand stays by hand.
    std::fs::write(&file, b"made up").unwrap();
    let mut tv = Tv::default();
    tv.use_account(account, list());
    tv.lib.settings.refresh_hours = crate::store::BY_HAND;
    tv.take_saved_guide(guide_of(&[("c1", t - 600, t + 600, "Now")]));
    assert!(!tv.guide_due(true) && !tv.guide_due(false));
}
