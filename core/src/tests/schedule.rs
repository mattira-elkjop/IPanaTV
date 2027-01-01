//! Planned recordings. Nothing here waits for an evening: the time is only a number.
use super::{afresh, recording::{OK, channel, provider, until}};
use crate::recorder::{Fate, Recorder};
use crate::schedule::{Do, LEAD, Plan, Schedule, State, TRIAL, Word, step, trial_result};
use crate::{now, store};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

fn plan(id: i64, start: i64, stop: i64) -> Plan {
    Plan { id, account: "a".into(), channel: format!("a/live/{id}"), name: format!("Channel {id}"), title: format!("Film {id}"), start, stop, before: 120, after: 300, guided: true, ..Default::default() }
}

/// A device in made-up time.
#[derive(Default)]
struct Evening {
    plans: Vec<Plan>,
    /// What records now, with its plan, and what has become of the others.
    on: Option<(String, i64, i64)>,
    ended: Vec<(String, Fate)>,
    /// When what was recorded, by plan.
    done: Vec<(i64, i64, i64)>,
}

impl Evening {
    /// Goes on second by second. The provider is `there`, or not.
    fn go(&mut self, from: i64, to: i64, there: impl Fn(i64) -> bool) {
        for t in from..to {
            if let Some((key, id, begun)) = self.on.clone() {
                let end = self.plans.iter().find(|p| p.id == id).map_or(t, |p| p.ends);
                if t >= end {
                    self.end(&key, id, begun, t, Fate::Whole);
                } else if !there(t) {
                    self.end(&key, id, begun, t, Fate::Broken("the drive was full".into()));
                }
            }
            let running = self.on.as_ref().map(|o| (o.0.clone(), format!("Film {}", o.1)));
            let (on, ended) = (self.on.as_ref().map(|o| o.0.clone()), self.ended.clone());
            let fate = |k: &str| if on.as_deref() == Some(k) { Fate::Running } else { ended.iter().find(|e| e.0 == k).map_or(Fate::Gone, |e| e.1.clone()) };
            match step(&mut self.plans, t, running, fate) {
                Some(Do::Start(id)) => {
                    let end = crate::schedule::end_of(&self.plans, self.plans.iter().find(|p| p.id == id).unwrap());
                    let p = self.plans.iter_mut().find(|p| p.id == id).unwrap();
                    if there(t) {
                        let key = format!("a/rec/{t}");
                        (p.state, p.ends) = (State::Running(key.clone()), end);
                        self.on = Some((key, id, t));
                    } else {
                        (p.why, p.again) = ("no drive".into(), t + 20);
                    }
                }
                Some(Do::End(end)) => assert!(self.on.is_some() && end > 0),
                Some(Do::Trial(id)) => self.plans.retain(|p| p.id != id),
                None => {}
            }
        }
    }
    fn told(&self) -> Vec<String> {
        self.plans.iter().filter_map(|p| if let State::Missed(why) = &p.state { Some(format!("{}: {why}", p.title())) } else { None }).collect()
    }
    fn end(&mut self, key: &str, id: i64, begun: i64, t: i64, fate: Fate) {
        self.done.push((id, begun, t));
        self.ended.push((key.into(), fate));
        self.on = None;
    }
}

#[test]
fn plans_go_by_the_clock() {
    // One, with its minutes before and after.
    let mut e = Evening { plans: vec![plan(1, 10_000, 13_600)], ..Default::default() };
    e.go(9_000, 15_000, |_| true);
    assert_eq!((e.done, e.plans.len()), (vec![(1, 9_880, 13_900)], 0));

    // Two in a row: the first gives up the minutes after its programme, but nothing of the programme.
    let mut e = Evening { plans: vec![plan(2, 13_600, 15_000), plan(1, 10_000, 13_600)], ..Default::default() };
    e.go(9_000, 16_000, |_| true);
    assert_eq!(e.done, [(1, 9_880, 13_600), (2, 13_600, 15_300)]);
    // With a pause between them there is more of the first.
    let mut e = Evening { plans: vec![plan(1, 10_000, 13_600), plan(2, 13_800, 15_000)], ..Default::default() };
    e.go(9_000, 16_000, |_| true);
    assert_eq!(e.done, [(1, 9_880, 13_680), (2, 13_680, 15_300)]);
    // One that is planned while another runs shortens that as well.
    let mut e = Evening { plans: vec![plan(1, 10_000, 13_600)], ..Default::default() };
    e.go(9_000, 12_000, |_| true);
    e.plans.push(plan(2, 13_600, 14_000));
    e.go(12_000, 16_000, |_| true);
    assert_eq!(e.done, [(1, 9_880, 13_600), (2, 13_600, 14_300)]);

    // One that is wanted in place of another that runs already: that one ends in time for it.
    let mut e = Evening { plans: vec![plan(1, 10_000, 13_600), plan(3, 12_100, 12_900)], ..Default::default() };
    e.go(9_000, 11_000, |_| true);
    crate::schedule::give_way(&mut e.plans, &[1, 3], 11_880);
    e.plans.push(plan(2, 12_000, 13_000));
    e.go(11_000, 16_000, |_| true);
    assert_eq!((e.done, e.plans.len()), (vec![(1, 9_880, 11_880), (2, 11_880, 13_300)], 0));

    // Two at the same time: the rest of the second is recorded, or it is told why there is none.
    let mut e = Evening { plans: vec![plan(1, 10_000, 13_600), plan(2, 11_000, 15_000), plan(3, 11_000, 12_000)], ..Default::default() };
    e.go(9_000, 20_000, |_| true);
    assert_eq!(e.done, [(1, 9_880, 13_600), (2, 13_600, 15_300)]);
    assert_eq!(e.told(), ["Film 3: Film 1 was being recorded at that time"]);
    assert!(e.plans.len() == 1 && matches!(e.plans[0].state, State::Missed(_)));
    // That is on the list for two weeks.
    e.go(12_300 + 14 * 86_400 - 5, 12_300 + 14 * 86_400 + 5, |_| true);
    assert!(e.plans.is_empty());
}

#[test]
fn plans_survive_trouble() {
    // Broken off in the middle, it goes on as another part. Shortly before the end that is not worth it.
    let mut e = Evening { plans: vec![plan(1, 10_000, 13_600)], ..Default::default() };
    e.go(9_000, 15_000, |t| !(11_000..11_070).contains(&t));
    assert_eq!(e.done, [(1, 9_880, 11_000), (1, 11_080, 13_900)]);
    let mut e = Evening { plans: vec![plan(1, 10_000, 13_600)], ..Default::default() };
    e.go(9_000, 15_000, |t| t != 13_870);
    assert_eq!((e.done, e.plans.len()), (vec![(1, 9_880, 13_870)], 0));

    // Asleep until the middle: the rest is recorded. Until the end: it is told.
    let mut e = Evening { plans: vec![plan(1, 10_000, 13_600), plan(2, 20_000, 21_000)], ..Default::default() };
    e.go(12_000, 15_000, |_| true);
    assert_eq!(e.done, [(1, 12_000, 13_900)]);
    e.go(30_000, 30_002, |_| true);
    assert!(e.told().len() == 1 && e.told()[0].contains("the device was off or asleep"), "{:?}", e.told());
    // Never a drive: each try is quiet, and then the reason is told once.
    let mut e = Evening { plans: vec![plan(1, 10_000, 10_600)], ..Default::default() };
    e.go(9_000, 11_000, |_| false);
    assert_eq!((e.done.len(), e.told()), (0, vec!["Film 1: no drive".to_string()]));
    // The clock is put right by a day, forwards and back: nothing starts twice, and nothing panics.
    let mut e = Evening { plans: vec![plan(1, 100_000, 103_600)], ..Default::default() };
    e.go(10, 20, |_| true);
    e.go(99_000, 99_900, |_| true);
    e.go(5_000, 5_100, |_| true);
    e.go(99_900, 104_000, |_| true);
    assert_eq!(e.done.len(), 1);
}

#[test]
fn trials_tell_what_they_saw() {
    assert_eq!(trial_result(500, 3, Some(4)), "It works: the device was asleep and woke up in time");
    assert!(trial_result(2, 3, Some(4)).contains("never slept") && trial_result(-900, 3, Some(4)).contains("restarted"));
    assert!(trial_result(500, 3, Some(70)).ends_with("took 70 seconds") && trial_result(500, 3, None).contains("no connection"));
    assert!(trial_result(500, 300, Some(1)).contains("5 minutes too late"));
}

/// Part of the storage test, because only that one uses the data folder.
pub fn planned_for_real(dir: &Path) {
    afresh();
    let (first, second) = (dir.join("plan1"), dir.join("plan2"));
    let (server, asked) = provider(Box::new(|_, _, s| {
        let _ = s.write_all(OK);
        let mut t = 0;
        while s.write_all(&channel(t, t + 100, 5)).is_ok() {
            t += 100;
            std::thread::sleep(Duration::from_millis(5));
        }
    }));
    let all = Schedule::with(Recorder::open());
    let t = now();
    let secret = "/live/user/geheim/5.ts";
    let made = |start: i64, stop: i64| Plan { account: "a".into(), channel: "a/live/5".into(), name: "Five".into(), title: "News".into(), url: format!("{server}{secret}"), start, stop, folder: first.clone(), spare: second.clone(), guided: true, ..Default::default() };

    // It wakes the device before the start, and again and again until the end.
    let id = all.add(made(t + 5000, t + 6000));
    assert_eq!((all.wake_at(t), all.wake_at(t + 4900), all.wake_at(t + 5100), all.wake_at(t + 5900)), (Some(t + 5000 - LEAD), Some(t + 5000), Some(t + 5400), None));
    assert!(all.duty(t).is_none() && all.duty(t + 4890).unwrap().starts_with("News, "));
    assert_eq!((all.of("a/live/5", t + 5000), all.clashes(t + 5999, t + 7000).len(), all.clashes(t + 6000, t + 7000).len()), (Some(id), 1, 0));
    // Staying awake is only for a day.
    all.configure(&first, &second, true);
    assert!(all.duty(t).is_some() && all.duty(t - 90_000).is_none());
    all.configure(&first, &second, false);

    // It moves with the TV guide, and gets the address of the newest playlist.
    let new = format!("{server}/live/user/geheim/6.ts");
    all.follow("a", |k| (k == "a/live/5").then(|| new.clone()), |_, title, start| (title == "News" && start == t + 5000).then_some((t + 5600, t + 6600)));
    let p = all.get(id).unwrap();
    assert_eq!((p.start, p.stop, &p.url), (t + 5600, t + 6600, &new));
    assert!(all.take_news().unwrap().starts_with("News has a new time in the TV guide"));
    all.follow("b", |_| Some("x".into()), |_, _, _| Some((1, 2)));
    assert_eq!(all.get(id).unwrap(), p);

    // All of it is there after a start, and nobody else can read it.
    let sealed = std::fs::read(store::file("plans.dat")).unwrap();
    assert!(!sealed.windows(6).any(|w| w == b"geheim"));
    assert_eq!(Schedule::with(Recorder::open()).list(), all.list());
    all.remove(id);
    assert!(Schedule::with(Recorder::open()).list().is_empty() && !store::file("plans.last").exists());

    // Something else plays, and the provider allows one stream: it is told, then asked to make way.
    let id = all.add(made(t + 60, t + 4000));
    assert!(matches!(all.ask("a/live/9", true), Word::Soon(p, true) if p.id == id));
    assert_eq!(all.ask("a/live/9", true), Word::Nothing);
    all.change(id, |p| p.start = t - 10);
    std::thread::sleep(Duration::from_millis(50));
    all.tick(now());
    assert_eq!(all.ask("a/live/9", true), Word::MakeWay(id, false));
    assert_eq!(all.ask("a/live/5", true), Word::MakeWay(id, true));
    all.tick(now());
    assert!(asked.lock().unwrap().is_empty(), "never a second connection");
    all.made_way(id);
    until("the recording", 5, || { all.tick(now()); matches!(all.get(id).unwrap().state, State::Running(_)) });
    assert_eq!(all.take_news().unwrap(), "Recording News");
    until("some of it", 5, || all.recorder().running().is_some_and(|r| r.1.length > 10_000));
    assert!(all.recorder().running().unwrap().0.folder == first && all.recorder().running().unwrap().0.until == t + 4000);

    // The app is closed by force: it goes on after that, as another part.
    let again = Schedule::with(Recorder::open());
    assert!(again.get(id).unwrap().is_waiting());
    // The user ends it, and then it does not begin again.
    all.recorder().stop();
    assert!(all.recorder().await_end(Duration::from_secs(5)));
    all.tick(now());
    all.tick(now());
    assert!(all.list().is_empty() && all.recorder().running().is_none());

    // The chosen place can't be reached: it is recorded in the usual one, and that is told.
    std::fs::write(dir.join("file"), b"x").unwrap();
    all.ask("", true);
    // Only at the second try: a drive can be slow to wake up.
    let id = all.add(Plan { why: "no drive".into(), folder: dir.join("file").join("no"), ..made(t - 10, t + 4000) });
    until("the other place", 5, || { all.tick(now()); matches!(all.get(id).unwrap().state, State::Running(_)) });
    assert!(all.take_news().unwrap().ends_with("in the usual folder instead") && all.recorder().running().unwrap().0.folder == second);
    // Until the user stops it, it is a recording like any other.
    all.set_end(0);
    assert_eq!((all.list(), all.recorder().running().map(|r| (r.0.key, r.0.until)).unwrap().1), (vec![], 0));
    all.recorder().stop();
    assert!(all.recorder().await_end(Duration::from_secs(5)));

    // One that was missed while nobody looked is told when the app is open again, and only once.
    let id = all.add(made(t + 5000, t + 6000));
    all.change(id, |p| (p.start, p.stop) = (t - 900, t - 400));
    all.tick(now());
    let again = Schedule::with(Recorder::open());
    assert!(again.take_news().unwrap().starts_with("News was not recorded: the device was off"));
    assert!(again.take_news().is_none() && Schedule::with(Recorder::open()).take_news().is_none() && again.wakes(t).is_empty());
    all.remove(id);
    all.take_news();

    // The trial opens no stream.
    let before = asked.lock().unwrap().len();
    let id = all.try_waking(&format!("{server}{secret}"));
    assert!(all.get(id).unwrap().start >= t + TRIAL && all.clashes(0, i64::MAX).is_empty());
    all.tick(now() + TRIAL + 1);
    assert!(matches!(all.get(id).unwrap().state, State::Told(ref s) if s.contains("never slept")));
    assert!(asked.lock().unwrap()[before..].iter().all(String::is_empty), "no stream for the trial");
    all.add(made(t + 9000, t + 9900));
    all.remove_account("a");
    assert!(all.list().iter().all(|p| p.trial));
}

/// Part of the storage test. What a TV offers, with a remote control only.
pub fn planned_on_a_tv(dir: &Path) {
    use crate::accounts::Account;
    use crate::library::{Row, View};
    use crate::tv::{Deed, Place, Soon, Then, Tv};
    use crate::{data, when};
    afresh();
    let (server, _) = provider(Box::new(|_, _, s| {
        let _ = s.write_all(OK);
        let mut t = 0;
        while s.write_all(&channel(t, t + 100, 5)).is_ok() {
            t += 100;
            std::thread::sleep(Duration::from_millis(5));
        }
    }));
    let list = |host: &str| format!("#EXTM3U\n#EXTINF:-1 tvg-id=\"one\" group-title=\"News\",One\n{host}/live/u/p/1.ts\n#EXTINF:-1 tvg-id=\"two\" group-title=\"News\",Two\n{host}/live/u/p/2.ts\n");
    let mut tv = Tv::default();
    tv.lib.schedule = Schedule::with(Recorder::open());
    tv.lib.recorder = tv.lib.schedule.recorder().clone();
    tv.places = vec![("This device".into(), dir.join("planned")), ("USB drive".into(), dir.join("planned2"))];
    tv.use_account(Account { id: "a".into(), link: "x".into(), ..Default::default() }, data::parse_playlist(list("http://old.test")));
    let t = now();
    let guide = |late: i64| super::guide_of(&[("one", t - 600, t + 3600, "Today"), ("one", t + 3600 + late, t + 7200 + late, "A Film"), ("two", t + 3600, t + 7200, "A Match")]);
    tv.take_guide(guide(0));
    let pick = |tv: &mut Tv, name: &str| {
        let n = tv.menu().iter().position(|o| o.name.starts_with(name)).unwrap_or_else(|| panic!("no {name} in {:?}", tv.menu().iter().map(|o| &o.name).collect::<Vec<_>>()));
        tv.choose(n, 0)
    };

    // A programme of the guide, and then another at that time.
    assert_eq!(tv.press_programme(0, t + 3600), Then::Menu);
    pick(&mut tv, "Record");
    let film = tv.lib.schedule.list()[0].clone();
    assert_eq!((film.from(), film.until(), film.folder.clone(), film.guided), (t + 3480, t + 7500, dir.join("planned"), true));
    assert!(tv.status()[1].starts_with("A Film will be recorded "), "{:?}", tv.status());
    tv.press_programme(0, t + 3600);
    assert_eq!(tv.menu()[1].name, "Don't record");
    tv.press_programme(1, t + 3600);
    assert_eq!(pick(&mut tv, "Record"), Then::Menu);
    assert!(tv.menu()[0].name.starts_with("Record only A Film, "));
    pick(&mut tv, "Record only this one");
    assert_eq!(tv.lib.schedule.list().iter().map(|p| p.title()).collect::<Vec<_>>(), ["A Match"]);
    tv.press_programme(0, t + 3600);
    pick(&mut tv, "Record");
    pick(&mut tv, "Record both");
    assert_eq!(tv.lib.schedule.list().len(), 2);

    // The provider moves the film and has another address.
    tv.take(data::parse_playlist(list(&server)), "");
    tv.take_guide(guide(1200));
    let film = tv.lib.schedule.list().into_iter().find(|p| p.title == "A Film").unwrap();
    assert!(film.start == t + 4800 && film.url.starts_with(&server));

    // Any time, with a few presses.
    tv.menu_of_row(0);
    pick(&mut tv, "Record");
    assert_eq!(pick(&mut tv, "Choose a time"), Then::Menu);
    assert_eq!((tv.menu().len() / 2, tv.menu()[1].name.as_str()), (7, "Tomorrow"));
    pick(&mut tv, "Tomorrow");
    assert_eq!((tv.menu()[0].name.as_str(), tv.menu().len()), ("00:00", 24));
    pick(&mut tv, "21:00");
    pick(&mut tv, "21:35");
    assert!(tv.menu().iter().any(|o| o.name.ends_with("until 23:05")), "{:?}", tv.menu());
    let n = tv.menu().iter().position(|o| o.name.ends_with("until 23:05")).unwrap();
    tv.choose(n, 0);
    let own = tv.lib.schedule.list().pop().unwrap();
    assert_eq!((when(own.start, "%F %H:%M"), own.stop - own.start, own.before, own.after, own.title()), (when(t + 86_400, "%F 21:35"), 5400, 0, 0, "One"));

    // They have a list, above the recordings.
    tv.go(Place::Recordings);
    assert!(tv.side()[0].note == "3", "{:?}", tv.side());
    assert_eq!((tv.lib.view.clone(), &tv.lib.rows[..]), (View::Recordings, &[Row::Heading("Planned"), Row::Plan(0), Row::Plan(1), Row::Plan(2)][..]));
    assert_eq!((tv.line(1).unwrap().title, tv.line(3).unwrap().end), ("A Match".into(), "Tomorrow 21:35".into()));
    assert!(tv.about(2, true).text.contains("This device") && tv.about(2, true).title == "A Film");
    assert_eq!(tv.press(3), Some(Then::Menu));
    pick(&mut tv, "Don't record");
    assert_eq!(tv.lib.rows.len(), 3);
    // Another place counts for them too.
    let line = tv.settings().iter().position(|s| s.name == "Where to save recordings").unwrap();
    tv.change(line);
    pick(&mut tv, "USB drive");
    assert!(tv.lib.schedule.list().iter().all(|p| p.folder == dir.join("planned2")));

    // Shortly before, somebody watches the other channel: they are asked, once.
    tv.go(Place::Live);
    let (film, game) = (film.id, tv.lib.schedule.list()[0].id);
    tv.lib.schedule.remove(game);
    tv.lib.schedule.change(film, |p| p.start = now() + 180);
    tv.play(1, false);
    let Soon::Asks(text) = tv.planned("a/live/2") else { panic!("nothing asked") };
    assert!(text.starts_with("A Film on One will be recorded at ") && tv.menu().len() == 4, "{text}");
    assert_eq!(tv.planned("a/live/2"), Soon::Nothing);
    assert!(matches!(tv.menu()[1].what, Deed::Channel(0)) && pick(&mut tv, "Record") == Then::Lists(0));
    // No answer is a yes: the time comes, and the player has to let go.
    tv.lib.schedule.change(film, |p| p.start = now());
    // The clock does not jump like this otherwise, so the schedule may look only every 20 s by now.
    until("the question", 5, || { tv.lib.schedule.tick(now()); tv.planned("a/live/2") == Soon::MakeWay(film, false) });
    tv.lib.schedule.made_way(film);
    until("the recording", 5, || tv.recording().is_some());
    assert_eq!(tv.recording().unwrap().0, "One: A Film");
    // It is told a moment after it has begun.
    until("the news", 5, || { tv.planned(""); tv.status()[1] == "Recording A Film" });
    // That channel is watched from the recording, and stopping it is for good.
    assert!(tv.play(0, false).unwrap().url.starts_with("http://127.0.0.1:"));
    tv.menu_while_playing(0);
    pick(&mut tv, "Recording");
    pick(&mut tv, "Stop recording");
    std::thread::sleep(Duration::from_millis(1200));
    assert!(tv.recording().is_none() && tv.lib.schedule.list().is_empty());

    // Something is being recorded without an end when a planned one comes.
    tv.menu_of_row(1);
    pick(&mut tv, "Record");
    if pick(&mut tv, "Until I stop it") == Then::Menu {
        pick(&mut tv, "Record and stop");
    }
    assert!(tv.begin_recording(|| ()));
    let mut plan = tv.lib.plan(0, "Late", now() + 200, now() + 900, dir);
    plan.before = 120;
    let from = plan.from();
    let id = tv.lib.schedule.add(plan);
    let Soon::Asks(_) = tv.planned("") else { panic!("nothing asked") };
    // Another in its place at once has its number, and is asked about all the same.
    let mut plan = tv.lib.schedule.list()[0].clone();
    tv.lib.schedule.remove(id);
    plan.title = "Later".into();
    let again = tv.lib.schedule.add(plan);
    assert!(again - id < 2);
    let id = again;
    let Soon::Asks(text) = tv.planned("") else { panic!("nothing asked about the second") };
    assert!(text.contains("but A Match is still recording") || text.contains("but Two is still recording"), "{text}");
    pick(&mut tv, "Stop it at ");
    assert_eq!(tv.lib.recorder.running().unwrap().0.until, from);
    tv.lib.schedule.remove(id);
    tv.lib.stop_recording();
    assert!(tv.lib.recorder.await_end(Duration::from_secs(5)));

    // The trial, from the settings.
    let line = tv.settings().iter().position(|s| s.name.starts_with("Test wake-up")).unwrap();
    assert_eq!(tv.change(line), Then::Settings);
    assert!(tv.status()[1].starts_with("Turn the TV off now") && tv.lib.schedule.list()[0].trial);
}
