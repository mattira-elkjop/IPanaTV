//! The core for Samsung TVs: what `core.js` calls. Every question and answer is text: the name of what is
//! wanted and what goes with it. The same as `android/native`, for the parts that this app has so far.
#![cfg(target_family = "wasm")]
use ipanatv_core::{accounts::{Account, Kind}, aside, data::Playlist, drive::Step, laps, media::{Flow, Help}, names, net, now, portal, secret::{self, Closed, Keeper}, store, tv::{About, Deed, Offer, Place, Play, Then, Tick, Tv}};
use std::cell::RefCell;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

#[link(wasm_import_module = "ipanatv")]
unsafe extern "C" {
    /// The key of this TV, which the system keeps: 32 bytes. Whether it is there.
    fn safe(to: *mut u8) -> i32;
}

/// Between fields that belong together, and between the entries of a list.
const APART: char = '\u{1f}';
const NEXT: &str = "\u{1e}";

#[derive(Default)]
struct App {
    tv: Tv,
    /// A newer playlist that waits to be shown.
    newer: Option<(String, Playlist)>,
    /// How a channel arrives while it plays.
    flow: Option<Flow>,
}

thread_local! {
    static APP: RefCell<App> = Default::default();
    static ASKED: RefCell<Vec<u8>> = Default::default();
    static ANSWER: RefCell<Vec<u8>> = Default::default();
}

/// Seals the key of everything saved with the TV's own.
struct Safe;

impl Safe {
    fn key() -> Option<[u8; 32]> {
        let mut key = [0; 32];
        (unsafe { safe(key.as_mut_ptr()) } == 1).then_some(key)
    }
}

impl Keeper for Safe {
    fn protect(&self, data: &[u8]) -> Option<Vec<u8>> {
        secret::seal_by(&Self::key()?, data)
    }
    fn unprotect(&self, sealed: &[u8]) -> Result<Vec<u8>, Closed> {
        secret::open_by(&Self::key().ok_or(Closed::ForNow)?, sealed).ok_or(Closed::ForGood)
    }
}

fn fields<const N: usize>(all: [&str; N]) -> String {
    all.map(|f| f.replace([APART, '\u{1e}'], " ")).join("\u{1f}")
}

fn yes(b: bool) -> &'static str {
    if b { "1" } else { "" }
}

fn about(a: About) -> String {
    let part = a.part.map_or(String::new(), |p| ((p * 1000.0) as i32).to_string());
    fields([&a.title, &a.facts, &a.text, yes(a.waiting), &part])
}

/// What to do now, and with which row. By name: the numbers of `android/native` say nothing.
fn then(what: Option<Then>) -> String {
    let (what, row) = match what {
        None => ("", 0),
        Some(Then::Lists(row)) => ("lists", row),
        Some(Then::Shut(row)) => ("shut", row),
        Some(Then::Menu) => ("menu", 0),
        Some(Then::Play(row, begin)) => (if begin { "begin" } else { "play" }, row),
        Some(Then::Opened(row)) => ("opened", row),
        Some(Then::Settings) => ("settings", 0),
        Some(Then::Begin) => ("anew", 0),
        Some(Then::Carry(n)) => ("carry", n),
        Some(Then::Ask) => ("ask", 0),
        Some(Then::Ready) => ("ready", 0),
        Some(Then::SignIn) => ("signin", 0),
        Some(Then::Backup) => ("backup", 0),
        Some(Then::Restore) => ("restore", 0),
        Some(Then::Record) => ("record", 0),
        Some(Then::Visit) => ("visit", 0),
    };
    fields([what, &row.to_string()])
}

fn menu(offers: &[Offer]) -> String {
    offers.iter().map(|o| fields([&o.name, yes(matches!(o.what, Deed::More(_))), o.button()])).collect::<Vec<_>>().join(NEXT)
}

fn play(tv: &Tv, p: Option<Play>) -> String {
    let Some(p) = p else { return String::new() };
    let s = &tv.lib.settings;
    let [audio, subtitle] = [&s.audio, &s.subtitle].map(|w| w.as_ref().map_or(String::new(), |w| format!("={w}")));
    let agent = net::called_at(&p.url).unwrap_or_default();
    fields([&p.row.to_string(), &p.key, &p.title, yes(p.live), &p.start.to_string(), &p.length.to_string(), &p.url, &p.next, yes(p.earlier), yes(s.next_episode), &audio, &subtitle, &agent, &p.from.map_or(String::new(), |f| f.to_string())])
}

/// What a web app can't do is left out of the settings, by its heading.
const NOT_HERE: [&str; 2] = ["Pause live TV", "Recordings"];
/// The same for single settings: the remote control is all there is, and the TV's player decides the rest.
const NOR: [&str; 4] = ["Reminders when closed", "Controls", "Skip intro button", "Match TV refresh rate to video"];

fn answer(app: &mut App, what: &str, with: &[&str]) -> String {
    let word = |n: usize| with.get(n).copied().unwrap_or("");
    let number = |n: usize| word(n).parse::<i64>().unwrap_or(0);
    let row = |n: usize| usize::try_from(number(n)).unwrap_or(0);
    let tv = &mut app.tv;
    match what {
        // Before anything else. "0" without a playlist, "1" with one, "2" if what is saved can't be opened now.
        "start" => {
            store::keep_in(word(0).into());
            secret::protect_with(Box::new(Safe));
            if !secret::ready(&store::folder()) {
                return "2".into();
            }
            tv.lib.country = word(1).into();
            (tv.open().is_some() as u8).to_string()
        }
        // Adds a playlist and shows it. Returns what is wrong, or nothing.
        "add" => {
            let portal = word(2).trim().is_empty() && portal::mac(word(1)).is_some();
            let mut new = Account::new(if portal { Kind::Portal } else if word(1).trim().is_empty() { Kind::M3u } else { Kind::Xtream });
            (new.link, new.user, new.password, new.guide) = (word(0).into(), word(1).into(), word(2).into(), word(3).into());
            let done = new.check().map_err(str::to_string).and_then(|_| {
                let new = tv.known_as(new);
                let list = net::fetch_playlist(&new)?;
                tv.use_account(new, list);
                Ok(())
            });
            done.err().unwrap_or_default()
        }
        "load" => {
            let account = tv.lib.account.clone();
            laps::begin();
            let list = net::read_playlist(&account).or_else(|_| net::fetch_playlist(&account));
            list.map(|l| tv.take(l, word(0))).err().unwrap_or_default()
        }
        // What the last opening was spent on, the longest first, in seconds.
        "laps" => laps::end().iter().filter(|l| l.1 >= 50).take(5).map(|(name, ms)| format!("{name} {:.1}", *ms as f32 / 1000.0)).collect::<Vec<_>>().join(", "),
        // The addresses that "fetch" or "guide" will ask first, one on each line, so that they can be
        // fetched while the lists go on. For a portal it is not one address.
        "links" => {
            let a = &tv.lib.account;
            if word(0) == "guide" { a.guide_links(&tv.lib.playlist.guide_link).join("\n") } else if portal::has(a) { String::new() } else { a.playlist_link() }
        }
        "other" => {
            let Some(account) = tv.next_account() else { return String::new() };
            let list = net::read_playlist(&account).or_else(|_| net::fetch_playlist(&account));
            list.map(|l| tv.use_account(account, l)).err().unwrap_or_default()
        }
        "due" => yes(tv.due(word(0) == "1")).into(),
        "fetch" => {
            let account = tv.lib.account.clone();
            // 2: another worker has just fetched and saved it. The end of the subscription is with it.
            let made = word(0) == "2";
            let problem = match if made { net::read_playlist(&account) } else { net::fetch_playlist(&account) } {
                Ok(list) => {
                    app.newer = Some((account.id.clone(), list));
                    String::new()
                }
                Err(e) => {
                    let e = format!("Couldn't refresh the playlist: {e}. The earlier copy is kept.");
                    tv.tell(e.clone());
                    e
                }
            };
            if let Some(end) = if made { serde_json::from_str(word(1)).ok() } else { net::fetch_expiry(&account) } {
                tv.expires(end);
            }
            problem
        }
        "take" => match app.newer.take() {
            Some((id, list)) if tv.lib.account.id == id => {
                tv.tell("The playlist is up to date.".into());
                tv.take(list, word(0)).to_string()
            }
            _ => "-1".into(),
        },
        "guideDue" => yes(tv.guide_due(word(0) == "1")).into(),
        "guide" => {
            let (account, links) = (tv.lib.account.clone(), tv.lib.account.guide_links(&tv.lib.playlist.guide_link));
            let got = if word(0) == "1" { net::fetch_guides(&account, &links) } else { net::read_guides(&account) };
            // 2: another worker has just fetched and saved it.
            got.map(|g| if word(0) == "0" { tv.take_saved_guide(g) } else { tv.take_guide(g) }).err().unwrap_or_default()
        }
        // The same in a worker of its own, which only makes the files: the id of the playlist, then the addresses.
        "makeGuide" => {
            store::keep_in(word(0).into());
            secret::protect_with(Box::new(Safe));
            if !secret::ready(&store::folder()) {
                return "the saved data can't be opened now".into();
            }
            let links: Vec<String> = (2..).map(word).take_while(|l| !l.is_empty()).map(str::to_string).collect();
            let Some(account) = store::Settings::load().accounts.into_iter().find(|a| a.id == word(1)) else { return "the playlist is gone".into() };
            net::fetch_guides(&account, &links).err().unwrap_or_default()
        }
        // The same for the playlist. Returns what is wrong, and when the subscription ends if that is known.
        "makeList" => {
            store::keep_in(word(0).into());
            secret::protect_with(Box::new(Safe));
            if !secret::ready(&store::folder()) {
                return fields(["the saved data can't be opened now", ""]);
            }
            let Some(account) = store::Settings::load().accounts.into_iter().find(|a| a.id == word(1)) else { return fields(["the playlist is gone", ""]) };
            let problem = net::fetch_playlist(&account).err().unwrap_or_default();
            let end = if problem.is_empty() { net::fetch_expiry(&account) } else { None };
            fields([&problem, &end.and_then(|e| serde_json::to_string(&e).ok()).unwrap_or_default()])
        }
        // It could not be fetched there either.
        "notFetched" => {
            let e = format!("Couldn't refresh the playlist: {}. The earlier copy is kept.", word(0));
            tv.tell(e.clone());
            e
        }
        // What to look for in the provider's lists: series that the playlist does not name. Or nothing.
        "nameless" => tv.nameless().map_or(String::new(), |w| serde_json::to_string(&w).unwrap_or_default()),
        "rowOf" => tv.row_of(word(0)).map_or("-1".into(), |r| r.to_string()),
        "namesLater" => {
            tv.names_later();
            String::new()
        }
        // Looks for them in a worker of its own: the id of the playlist, and what to look for. Slow.
        "makeNames" => {
            store::keep_in(word(0).into());
            secret::protect_with(Box::new(Safe));
            if !secret::ready(&store::folder()) {
                return String::new();
            }
            let account = store::Settings::load().accounts.into_iter().find(|a| a.id == word(1));
            let (Some(account), Ok((wanted, known))) = (account, serde_json::from_str::<(Vec<names::Wanted>, _)>(word(2))) else { return String::new() };
            let found = names::search(&account, names::Names::load(&account), wanted, &known, &AtomicBool::new(false));
            serde_json::to_string(&found).unwrap_or_default()
        }
        // Shows what was found for the playlist with this id. The last is the title that is chosen now:
        // returns its row, or -1 if nothing has changed.
        "named" => match serde_json::from_str(word(1)) {
            Ok(found) if tv.lib.account.id == word(0) => tv.take_names(found, word(2)).map_or("-1".into(), |r| r.to_string()),
            _ => "-1".into(),
        },
        "account" => tv.lib.account.id.clone(),
        "unknown" => yes(tv.unknown().is_some()).into(),
        "episodes" => {
            let Some(ids) = tv.unknown() else { return "-1".into() };
            let fetched = ipanatv_core::episodes::fetch(&tv.lib.account.clone(), &ids);
            tv.fill(fetched).map_or("-1".into(), |r| r.to_string())
        }
        "firstChannel" => { let p = tv.first_channel(); play(tv, p) }
        "colours" => {
            let c = tv.colours();
            let all = [c.bg, c.panel, c.raised, c.line, c.text, c.muted, c.accent, c.accent_line, c.ink, c.alert, c.on_picture(), c.soft];
            let all = all.map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"));
            all.into_iter().chain([((tv.size() * 100.0).round() as i32).to_string()]).collect::<Vec<_>>().join("\u{1f}")
        }
        "places" => std::iter::once(tv.place() as i32).chain(Place::EVERY.map(|p| tv.has(p) as i32)).map(|n| n.to_string()).collect::<Vec<_>>().join("\u{1f}"),
        "go" => Place::EVERY.get(row(0)).map_or(0, |p| tv.go(*p)).to_string(),
        "rest" => { tv.rest(row(0), word(1)); String::new() }
        "resume" => tv.resume().to_string(),
        "search" => { tv.search(word(0)); String::new() }
        // The name of the field that opens the search from the lists, or nothing, and whether a category is open that
        // it had found. While it is open also its name, the words, the heading of the titles and how many ticks
        // it has. Then those, and the categories that were found.
        "seek" => {
            let first = [tv.seeks(), yes(tv.is_sought()).into()];
            let Some(s) = tv.sought() else { return fields([&first[0], &first[1]]) };
            let head = fields([&first[0], &first[1], &s.name, &s.words, &s.heading, &s.ticks.len().to_string()]);
            let ticks = s.ticks.iter().map(|(tick, name, on)| fields([name, yes(*on), yes(matches!(tick, Tick::Only | Tick::Wide))]));
            std::iter::once(head).chain(ticks).chain(s.groups.iter().map(|g| fields([&g.name, &g.note, "", ["", "1", "2"][g.lock as usize]]))).collect::<Vec<_>>().join(NEXT)
        }
        "seekFrom" => { tv.seek(word(0) == "1", row(1), word(2)); String::new() }
        "seekWords" => { tv.seek_words(word(0)); String::new() }
        "seekTick" => { tv.seek_tick(row(0)); String::new() }
        "seekOpen" => tv.seek_open(row(0)).to_string(),
        "seekAgain" => { tv.seek_again(); String::new() }
        "seekEnd" => tv.seek_end().to_string(),
        "side" => tv.side().iter().map(|s| fields([&s.name, &s.note, yes(s.news), ["", "1", "2"][s.lock as usize]])).collect::<Vec<_>>().join(NEXT),
        "chooseSide" => tv.choose_side(row(0)).to_string(),
        "carry" => tv.carry(row(0), word(1) == "1").to_string(),
        // The place in the list of the entry beside it, for a series with seasons.
        "sideAt" => tv.side_at(row(0)).to_string(),
        // How many rows, whether they are covers, the entry beside them, the open series, the headings,
        // and whether they are channels with their programmes along the time.
        "list" => {
            let heads = tv.headings().iter().map(|n| n.to_string()).collect::<Vec<_>>().join(",");
            fields([&tv.lib.rows.len().to_string(), yes(tv.covers()), &tv.side_at(row(0)).to_string(), tv.show_name().unwrap_or(""), &heads, yes(tv.guides())])
        }
        // Rows from the first number up to the second.
        "rows" => (row(0)..row(1).min(tv.lib.rows.len())).map(|n| {
            let Some(l) = tv.line(n) else { return String::new() };
            let part = l.part.map_or(String::new(), |p| ((p * 1000.0) as i32).to_string());
            // Its address, and after a line break what to look for elsewhere without it.
            let logo = l.logo.as_deref().map_or(String::new(), |own| tv.picture(n, own));
            fields([&tv.key_at(n), &l.number, &l.title, &l.sub, &l.end, l.text.as_deref().unwrap_or(""), &part, yes(l.star == Some(true)), yes(l.new), yes(l.logo.is_some()), &logo, yes(l.done), &l.badge, yes(l.keeps), yes(tv.starts(n))])
        }).collect::<Vec<_>>().join(NEXT),
        // The programmes of the rows from the first number up to the second, between two times: title, start
        // and stop of each, one after the other.
        "programmes" => (row(0)..row(1).min(tv.lib.rows.len())).map(|n| {
            tv.programmes(n, number(2), number(3)).iter().map(|(title, start, stop)| fields([title, &start.to_string(), &stop.to_string()])).collect::<Vec<_>>().join("\u{1f}")
        }).collect::<Vec<_>>().join(NEXT),
        // The same as "about" for the programme of a row that starts at this time.
        "programme" => about(tv.programme(row(0), number(1))),
        "pressProgramme" => then(Some(tv.press_programme(row(0), number(1)))),
        "about" if number(0) < 0 => about(tv.about_opened(true)),
        "about" => { let r = tv.meant(row(0), word(1)); about(tv.about(r, true)) }
        "onNow" => about(tv.on_now(word(0))),
        "news" => tv.news().to_string(),
        "star" => { let r = tv.meant(row(0), word(1)); tv.star(r).to_string() }
        "leave" => tv.leave_show().map_or("-1".into(), |r| r.to_string()),
        "saw" => { tv.saw(row(0)..row(1)); String::new() }
        "press" => { let r = tv.meant(row(0), word(1)); then(tv.press(r)) }
        // The menu of a row and its key, or with a third field of an entry beside the list. With a fourth it
        // is that of the programme that starts then, and with a fifth that of a title that plays.
        "menu" => {
            if !word(2).is_empty() {
                menu(tv.menu_of_side(row(2)))
            } else {
                let r = if number(0) < 0 { usize::MAX } else { tv.meant(row(0), word(1)) };
                menu(if !word(4).is_empty() { tv.menu_while_playing(r) } else if number(3) > 0 { tv.menu_of_programme(r, number(3)) } else { tv.menu_of_row(r) })
            }
        }
        "more" => menu(tv.menu()),
        "buttons" => {
            let r = tv.meant(row(0), word(1));
            tv.buttons(r).iter().map(|(kind, name)| fields([kind, name])).collect::<Vec<_>>().join(NEXT)
        }
        "pressButton" => { let r = tv.meant(row(0), word(1)); then(Some(tv.press_button(r, word(2)))) }
        "choose" => then(Some(tv.choose(row(0), row(1)))),
        "play" => { let p = tv.play(row(0), word(1) == "1"); play(tv, p) }
        "ready" => { let p = tv.ready(); play(tv, p) }
        "step" => { let p = tv.step(word(0), word(1) == "1"); play(tv, p) }
        "beside" => { let p = tv.beside(word(0), word(1) == "1"); play(tv, p) }
        // A channel by its key, also if the list shows something else.
        "playChannel" => { let p = tv.play_channel(word(0)); play(tv, p) }
        // The row and name of the channel with this number in the list, or nothing.
        "number" => tv.number(row(0)).map_or(String::new(), |(row, name)| fields([&row.to_string(), &name])),
        // Copies of a channel that need less: the key and the quality of each.
        "lighter" => tv.lighter(word(0)).into_iter().map(|(key, name)| fields([&key, &name])).collect::<Vec<_>>().join("\u{1f}"),
        // Follows a channel. 0: another one begins. 1: it plays and is at this position, with so many
        // milliseconds fetched ahead. 2: a wait now is not its fault. 3: the connection was lost. Returns
        // nothing, or how much to fetch ahead from now on, or -1 if only a lighter channel is a help.
        "flow" => {
            let now = Instant::now();
            let flow = app.flow.get_or_insert_with(|| Flow::new(now));
            match row(0) {
                0 => *flow = Flow::new(now),
                1 => {
                    flow.playing(now, number(1));
                    match flow.help(now, number(2) as f32 / 1000.0) {
                        Help::Nothing => {}
                        Help::Larger(seconds) => return ((seconds * 1000.0) as i64).to_string(),
                        Help::Lighter => return "-1".into(),
                    }
                }
                2 => flow.interrupted(now),
                _ => flow.lost(now),
            }
            String::new()
        }
        // For a programme of the past: its address from another place in it and where that begins, what to
        // tell about a place, and whether it has played.
        "replayAt" => tv.replay_at(word(0), number(1), number(2)).map_or(String::new(), |(url, from)| fields([&url, &from.to_string()])),
        "aired" => ipanatv_core::past::aired(word(0), number(1), now()).map_or(String::new(), |a| fields([&a.note, &a.most.to_string(), &a.channel])),
        "replayed" => { tv.lib.replayed(word(0), word(1) == "1"); String::new() }
        "lastChannel" => { let p = tv.last_channel(); play(tv, p) }
        "source" => tv.source(word(0), word(1)),
        "prefer" => { tv.prefer(word(0) == "1", word(1)); String::new() }
        // Key, title, live, place and length: where something is being watched.
        "record" => { tv.record(word(0), word(1), word(2) == "1", number(3), number(4)); String::new() }
        "played" => tv.played(word(0), row(1)).to_string(),
        "settings" => {
            let mut left_out = false;
            tv.settings().iter().map(|s| {
                if s.value.is_none() {
                    left_out = NOT_HERE.contains(&s.name);
                }
                if left_out || NOR.contains(&s.name) { "\u{1f}".into() } else { s.value.as_ref().map_or(s.name.to_string(), |v| fields([s.name, v, s.help, s.more()])) }
            }).collect::<Vec<String>>().join(NEXT)
        }
        "change" => then(Some(tv.change(row(0)))),
        "removal" => menu(tv.removal()),
        "status" => {
            let [count, note, state] = tv.status();
            fields([&count, &note, &state, yes(tv.next_account().is_some()), &((tv.lib.settings.live_buffer * 1000.0) as i32).to_string(), yes(tv.lib.must_unlock()), yes(tv.is_shut()), yes(tv.lib.settings.update_check)])
        }
        // A backup from the phone: first its password is asked for, then the bytes are taken, which come as hex.
        "askRestore" => { tv.ask_restore(); String::new() }
        // A key that the web engine made from a password, which is much faster at it: the password, the salt,
        // how often it was worked through, and the key.
        "know" => {
            let bytes = |n: usize| -> Vec<u8> { word(n).as_bytes().chunks(2).filter_map(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()).collect() };
            if let (Ok(salt), Ok(key), Ok(rounds)) = (bytes(1).try_into(), bytes(3).try_into(), word(2).parse()) {
                secret::know(word(0), (salt, rounds, key));
            }
            String::new()
        }
        "restore" => {
            let bytes: Option<Vec<u8>> = word(0).as_bytes().chunks(2).map(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()).collect();
            match tv.restore(&bytes.unwrap_or_default(), word(1)) {
                Ok(list) => fields(["", yes(list)]),
                Err(e) => fields([&e, ""]),
            }
        }
        // The same as it was found in the last month, without asking anyone.
        "found" => match ipanatv_core::finder::About::from_text(word(0)).zip(tv.finds()).and_then(|(a, key)| ipanatv_core::finder::found(&a, &key)) {
            Some(link) => link.unwrap_or("0".into()),
            None => String::new(),
        },
        // The address of a missing cover, "0" if there surely is none, or nothing if it could not be asked.
        "find" => match ipanatv_core::finder::About::from_text(word(0)).zip(tv.finds()).map(|(a, key)| aside::attempt(word(0), || ipanatv_core::finder::find_and_keep(&a, &key))) {
            Some(Some(Ok(Some(link)))) => link,
            Some(Some(Ok(None))) => "0".into(),
            // It is on its way, and `core.js` asks again when it is there.
            Some(None) => "\u{1d}".into(),
            _ => String::new(),
        },
        "askPin" => { tv.ask_pin(); String::new() }
        "question" => {
            let q = tv.question();
            fields([q.title, q.text, yes(q.digits), yes(q.secret), &q.fields.join("\n"), &q.typed, &q.suggested])
        }
        "answer" => match tv.answer(word(0), row(1)) {
            Ok(next) => format!("{APART}{}", then(Some(next))),
            Err(e) => fields([&e, "", "0"]),
        },
        "lock" => yes(tv.lock()).into(),
        "sync" => {
            let (what, row) = tv.synced(word(0)).map_or((0, 0), |(c, row)| (c.lists as i32 + 2 * c.settings as i32 + 4 * c.accounts as i32, row));
            tv.share(|| ());
            fields([yes(tv.sync.waits() || tv.is_resumed()), &what.to_string(), &row.to_string()])
        }
        // The squares of a code for a phone's camera, row by row.
        "qr" => qrcode::QrCode::with_error_correction_level(word(0), qrcode::EcLevel::M).map_or(String::new(), |c| c.to_colors().into_iter().map(|c| if c == qrcode::Color::Dark { '1' } else { '0' }).collect()),
        "signing" => match tv.signing() {
            None => String::new(),
            Some(Step::Asking) => "asking".into(),
            Some(Step::Code { code, page, link }) => fields(["code", &code, &page, &link]),
            Some(Step::Done(_)) => "done".into(),
            Some(Step::Failed(e)) => fields(["failed", &e]),
        },
        // Gets the playlists from the user's other devices.
        "getShared" => if !ipanatv_core::drive::possible() { "0" } else if tv.get_shared() { "1" } else { "2" }.into(),
        "getting" => yes(tv.is_getting() && tv.sync.is_signing()).into(),
        "looked" => tv.looked().map_or(String::new(), |r| r.map_or_else(|e| e, |_| "ask".into())),
        // The salts in hexadecimal and the rounds of the keys that this password needs.
        "locks" => tv.locks(word(0)).iter().map(|(salt, rounds)| fields([&salt.iter().map(|b| format!("{b:02x}")).collect::<String>(), &rounds.to_string()])).collect::<Vec<_>>().join(NEXT),
        "stopSigning" => { tv.stop_signing(); String::new() }
        "tell" => { tv.tell(word(0).into()); String::new() }
        "reminder" => tv.reminder().map_or(String::new(), |r| fields([&r.key, &r.channel, &r.title, &r.start.to_string()])),
        "now" => now().to_string(),
        _ => format!("?{what}"),
    }
}

/// Where to write a question of this length.
#[unsafe(no_mangle)]
extern "C" fn question(length: usize) -> *mut u8 {
    ASKED.with_borrow_mut(|a| {
        *a = vec![0; length];
        a.as_mut_ptr()
    })
}

/// Answers it. Returns how long the answer is, and `answer_at` where.
#[unsafe(no_mangle)]
extern "C" fn ask() -> usize {
    let asked = String::from_utf8(ASKED.take()).unwrap_or_default();
    let mut words = asked.split(APART);
    let what = words.next().unwrap_or("");
    let with: Vec<&str> = words.collect();
    let said = APP.with_borrow_mut(|app| answer(app, what, &with));
    ANSWER.with_borrow_mut(|a| {
        *a = said.into_bytes();
        a.len()
    })
}

#[unsafe(no_mangle)]
extern "C" fn answer_at() -> *const u8 {
    ANSWER.with_borrow(|a| a.as_ptr())
}

/// Does one piece of what waits, such as a description. 1 if there may be more.
#[unsafe(no_mangle)]
extern "C" fn go_on() -> i32 {
    aside::go_on() as i32
}
