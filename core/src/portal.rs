//! Portals for TV boxes (Stalker, Ministra): an address and the MAC of a box in place of a login. The
//! portal gives lists in pieces, and an address for a title only when it is about to play, for a short
//! while. So in the playlist a title has an address of its own that stays the same and is never asked:
//! ".../live/<MAC>/portal/12.ts#portal=<what the portal calls it>". `real` makes the true one of it.
use crate::accounts::{Account, Kind, escape, unescape};
use crate::episodes::Episode;
use crate::{data, net};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

/// Portals let in only those that call themselves so.
pub const AGENT: &str = "Mozilla/5.0 (QtEmbedded; U; Linux; C) AppleWebKit/533.3 (KHTML, like Gecko) MAG200 stbapp ver: 2 rev: 250 Safari/533.3";
const MARK: &str = "#portal=";
/// For numbers of episodes that a portal lists among its films, away from those of its series.
const AMONG_FILMS: u64 = 5_000_000_000_000_000;
const ODD: &str = "the portal gave an unexpected answer";
const REFUSED: &str = "the portal does not accept this MAC address";

/// The usual form of a MAC address, if it is one.
pub fn mac(typed: &str) -> Option<String> {
    let digits: String = typed.chars().filter(|c| !" :-.".contains(*c)).collect();
    let good = digits.len() == 12 && digits.bytes().all(|b| b.is_ascii_hexdigit());
    good.then(|| digits.to_uppercase().as_bytes().chunks(2).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join(":"))
}

/// The address without the page that boxes open.
pub fn tidy(link: &str) -> String {
    let mut link = link.split(['?', '#']).next().unwrap_or("").trim_end_matches('/').to_string();
    for page in ["/index.html", "/portal.php", "/server/load.php", "/c"] {
        if let Some(rest) = link.strip_suffix(page) {
            link = rest.trim_end_matches('/').to_string();
        }
    }
    link
}

pub fn is(url: &str) -> bool {
    url.contains(MARK)
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Portal {
    link: String,
    mac: String,
}

#[derive(Clone)]
struct Session {
    api: String,
    token: String,
}

static SESSIONS: LazyLock<Mutex<HashMap<Portal, Session>>> = LazyLock::new(Default::default);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// Portals disagree on whether numbers are written as text.
fn text(v: &Value) -> String {
    match v {
        Value::String(s) => data::without_codes(s).replace(['"', '\r', '\n'], " ").trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// A list, which can be the answer itself or in its "data".
fn list(v: &Value) -> &[Value] {
    v.as_array().or(v["data"].as_array()).map_or(&[], Vec::as_slice)
}

impl Portal {
    fn of(account: &Account) -> Self {
        Self { link: account.link.clone(), mac: account.user.clone() }
    }

    fn get(&self, api: &str, query: &str, token: &str) -> Result<Value, String> {
        let cookie = format!("mac={}; stb_lang=en; timezone=UTC", escape(&self.mac));
        let (page, bearer) = (format!("{}/c/", self.link), format!("Bearer {token}"));
        let mut headers = vec![("Cookie", cookie.as_str()), ("Referer", page.as_str()), ("X-User-Agent", "Model: MAG250; Link: WiFi"), ("Accept", "*/*")];
        if !token.is_empty() {
            headers.push(("Authorization", &bearer));
        }
        let bytes = net::fetch_with(&format!("{api}?{query}&JsHttpRequest=1-xml"), &net::called_at(&self.link).unwrap_or(AGENT.into()), &headers)?;
        let mut v: Value = serde_json::from_slice(&bytes).map_err(|_| ODD.to_string())?;
        v.get_mut("js").map(Value::take).ok_or(ODD.into())
    }

    fn enter(&self) -> Result<Session, String> {
        let base = &self.link;
        let ways = if base.ends_with("/stalker_portal") { vec!["/server/load.php", "/portal.php"] } else { vec!["/portal.php", "/server/load.php", "/stalker_portal/server/load.php"] };
        let mut problem = String::new();
        for way in ways {
            let api = format!("{base}{way}");
            match self.get(&api, "type=stb&action=handshake&token=", "") {
                Ok(js) => {
                    let token = text(&js["token"]);
                    if token.is_empty() {
                        problem = REFUSED.into();
                        continue;
                    }
                    // Some let nothing else through before this. A made-up number of the device could tie
                    // the subscription to this app and shut out the user's box, so none is told.
                    let _ = self.get(&api, "type=stb&action=get_profile&hd=1&stb_type=MAG250&num_banks=2&not_valid_token=0&auth_second_step=0", &token);
                    return Ok(Session { api, token });
                }
                Err(e) if problem.is_empty() => problem = e,
                Err(_) => {}
            }
        }
        Err(problem)
    }

    fn session(&self, not: Option<&str>) -> Result<Session, String> {
        // The others wait meanwhile, because a new session can end the one before.
        let mut all = lock(&SESSIONS);
        if let Some(s) = all.get(self).filter(|s| Some(s.token.as_str()) != not) {
            return Ok(s.clone());
        }
        all.remove(self);
        let s = self.enter()?;
        all.insert(self.clone(), s.clone());
        Ok(s)
    }

    /// Asks the portal, with a new session if the old one has ended.
    fn ask(&self, query: &str) -> Result<Value, String> {
        let s = self.session(None)?;
        match self.get(&s.api, query, &s.token) {
            Err(e) if e == ODD || e.contains("refused") => {
                let s = self.session(Some(&s.token))?;
                self.get(&s.api, query, &s.token)
            }
            other => other,
        }
    }

    /// All pages of a list. Films can be thousands of pages, so some are asked for at a time.
    fn pages(&self, kind: &str, category: &str) -> Result<Vec<Value>, String> {
        let page = |n: usize| {
            let query = format!("type={kind}&action=get_ordered_list&category={category}&genre={category}&sortby=added&p={n}");
            (0..3).find_map(|n| {
                std::thread::sleep(std::time::Duration::from_millis(n * 700));
                self.ask(&query).ok()
            }).ok_or(format!("the portal did not give all of its {}", if kind == "vod" { "films" } else { "series" }))
        };
        let first = page(1)?;
        let all = list(&first).to_vec();
        let number = |name: &str| text(&first[name]).parse::<usize>().unwrap_or(0);
        let (total, each) = (number("total_items"), number("max_page_items").max(all.len()));
        if all.is_empty() || total <= all.len() {
            return Ok(all);
        }
        let last = total.div_ceil(each).min(50_000);
        let (next, failed) = (AtomicUsize::new(2), AtomicBool::new(false));
        let rest: Mutex<Vec<(usize, Vec<Value>)>> = Default::default();
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    if n > last || failed.load(Ordering::Relaxed) {
                        return;
                    }
                    match page(n) {
                        Ok(v) => lock(&rest).push((n, list(&v).to_vec())),
                        Err(_) => failed.store(true, Ordering::Relaxed),
                    }
                });
            }
        });
        if failed.into_inner() {
            return Err("the portal did not give its whole list".into());
        }
        let mut rest = rest.into_inner().unwrap_or_default();
        rest.sort_by_key(|r| r.0);
        // What is added meanwhile moves the others to a later page.
        let mut seen = std::collections::HashSet::new();
        Ok(all.into_iter().chain(rest.into_iter().flat_map(|r| r.1)).filter(|e| seen.insert(text(&e["id"]))).collect())
    }

    fn names(&self, kind: &str, action: &str) -> HashMap<String, String> {
        let answer = self.ask(&format!("type={kind}&action={action}")).unwrap_or_default();
        list(&answer).iter().map(|c| (text(&c["id"]), text(&c["title"]))).filter(|c| c.0 != "*").collect()
    }

    /// The films or series, of all categories at once or else of each.
    fn titles(&self, kind: &str, groups: &HashMap<String, String>) -> Result<Vec<Value>, String> {
        let mut all = self.pages(kind, "*")?;
        if all.is_empty() {
            for id in groups.keys() {
                let mut some = self.pages(kind, &escape(id))?;
                some.iter_mut().filter(|e| e.is_object()).for_each(|e| e["category_id"] = id.clone().into());
                all.extend(some);
            }
        }
        Ok(all)
    }

    fn channels(&self) -> Result<Vec<Value>, String> {
        Ok(list(&self.ask("type=itv&action=get_all_channels")?).to_vec())
    }
}

/// How a channel is called in the TV guide.
fn guide_id(channel: &Value) -> String {
    Some(text(&channel["xmltv_id"])).filter(|x| !x.is_empty()).unwrap_or_else(|| format!("portal.{}", text(&channel["id"])))
}

fn picture(portal: &Portal, v: &Value) -> String {
    let at = text(v);
    if at.is_empty() || at.contains("://") { at } else if at.starts_with('/') { format!("{}{at}", portal.link.split('/').take(3).collect::<Vec<_>>().join("/")) } else { String::new() }
}

/// The address of a title in the playlist. `part` is the number of an episode for the portal, or 0.
fn address(account: &Account, section: &str, id: u64, cmd: &str, part: u32) -> String {
    let part = if part > 0 { format!("&part={part}") } else { String::new() };
    format!("{}{MARK}{}{part}", account.stream_link(section, &id.to_string(), if section == "live" { "ts" } else { "mp4" }), escape(cmd))
}

pub fn episode_link(account: &Account, e: &Episode) -> String {
    address(account, "series", e.id, &e.cmd, e.number as u32)
}

/// Channels, films and the names of series, written as a playlist so that the rest stays the same.
/// Without the films or series, `whole` is false.
pub fn playlist(account: &Account) -> Result<(String, bool), String> {
    let p = Portal::of(account);
    let (mut out, mut whole) = (String::from("#EXTM3U\n"), true);
    let mut line = |id: &str, logo: &str, group: &str, name: &str, link: &str| out += &format!("#EXTINF:-1 tvg-id=\"{id}\" tvg-logo=\"{logo}\" group-title=\"{group}\",{name}\n{link}\n");
    let channels = p.channels()?;
    let groups = p.names("itv", "get_genres");
    for c in &channels {
        let (Ok(id), cmd) = (text(&c["id"]).parse::<u64>(), text(&c["cmd"])) else { continue };
        if !cmd.is_empty() {
            line(&guide_id(c), &picture(&p, &c["logo"]), groups.get(&text(&c["tv_genre_id"])).map_or("", String::as_str), &text(&c["name"]), &address(account, "live", id, &cmd, 0));
        }
    }
    let groups = p.names("vod", "get_categories");
    let films = p.titles("vod", &groups).unwrap_or_else(|_| { whole = false; vec![] });
    for f in &films {
        let (Ok(id), cmd, mut name) = (text(&f["id"]).parse::<u64>(), text(&f["cmd"]), text(&f["name"])) else { continue };
        let group = groups.get(&text(&f["category_id"])).map_or("", String::as_str);
        let logo = picture(&p, &f["screenshot_uri"]);
        let parts: Vec<u32> = f["series"].as_array().into_iter().flatten().filter_map(|n| text(n).parse().ok()).collect();
        if cmd.is_empty() || name.is_empty() {
            continue;
        }
        for n in &parts {
            line("", &logo, group, &format!("{name} S01E{n:02}"), &address(account, "series", AMONG_FILMS + id * 10_000 + *n as u64, &cmd, *n));
        }
        if parts.is_empty() {
            let year: String = text(&f["year"]).chars().take(4).collect();
            if year.len() == 4 && year.parse::<u32>().is_ok_and(|y| y > 1880) && !name.contains(&year) {
                name += &format!(" ({year})");
            }
            line("", &logo, group, &name, &address(account, "movie", id, &cmd, 0));
        }
    }
    let groups = p.names("series", "get_categories");
    // Many portals have no series of this kind, and then there is nothing to miss.
    let series = if groups.is_empty() { vec![] } else { p.titles("series", &groups).unwrap_or_else(|_| { whole = false; vec![] }) };
    for s in &series {
        let (id, name) = (text(&s["id"]), text(&s["name"]));
        let Some(id) = id.split(':').next().and_then(|n| n.parse::<u64>().ok()).filter(|_| !name.is_empty()) else { continue };
        let changed: String = text(&s["added"]).chars().filter(char::is_ascii_digit).take(14).collect();
        let link = format!("{}{}{id},{}", account.stream_link("series", "0", "mp4"), data::STUB, changed.parse::<i64>().unwrap_or(0));
        line("", &picture(&p, &s["screenshot_uri"]), groups.get(&text(&s["category_id"])).map_or("", String::as_str), &name, &link);
    }
    Ok((out, whole))
}

/// The episodes of a series: the portal tells its seasons, each with the numbers of its episodes.
pub fn episodes(account: &Account, series: u64) -> Option<Vec<Episode>> {
    let p = Portal::of(account);
    let ask = |id: String| p.ask(&format!("type=series&action=get_ordered_list&movie_id={}&season_id=0&episode_id=0&p=1", escape(&id))).ok();
    let mut answer = ask(format!("{series}:{series}"))?;
    if list(&answer).is_empty() {
        answer = ask(series.to_string())?;
    }
    let mut all = vec![];
    for (n, s) in list(&answer).iter().enumerate() {
        let (cmd, name, id) = (text(&s["cmd"]), text(&s["name"]), text(&s["id"]));
        let told = |t: &str| t.rsplit(|c: char| !c.is_ascii_digit()).find(|d| !d.is_empty()).and_then(|d| d.parse::<u16>().ok());
        let season = told(&name).or(id.split_once(':').and_then(|(_, s)| told(s))).unwrap_or(n as u16 + 1);
        for e in s["series"].as_array().into_iter().flatten().filter_map(|e| text(e).parse::<u16>().ok()) {
            if !cmd.is_empty() {
                all.push(Episode { id: series * 10_000_000 + season as u64 % 1000 * 10_000 + e as u64 % 10_000, season, number: e, name: String::new(), kind: "mp4".into(), cmd: cmd.clone() });
            }
        }
    }
    all.sort_by_key(|e| (e.season, e.number));
    all.dedup_by_key(|e| e.id);
    Some(all)
}

/// The end of the subscription, in seconds since 1970, or 0 for none.
pub fn expiry(account: &Account) -> Option<i64> {
    let js = Portal::of(account).ask("type=account_info&action=get_main_info").ok()?;
    // Portals in front of another kind of server give the date where a phone number would be.
    ["end_date", "expire_billing_date", "phone"].iter().find_map(|k| date(&text(&js[*k])))
}

fn date(told: &str) -> Option<i64> {
    use chrono::NaiveDate;
    if told.to_lowercase().contains("unlimited") {
        return Some(0);
    }
    if told.len() == 10 && told.bytes().all(|b| b.is_ascii_digit()) {
        return told.parse().ok().filter(|t| *t > 1_000_000_000);
    }
    let day = told.get(..10).and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()).or_else(|| {
        let mut parts = told.split(',');
        NaiveDate::parse_from_str(&format!("{},{}", parts.next()?, parts.next()?), "%B %d, %Y").ok()
    })?;
    // Some write a day without meaning for one that never ends.
    (day > NaiveDate::from_ymd_opt(2000, 1, 1)?).then(|| day.and_hms_opt(0, 0, 0).map(|t| t.and_utc().timestamp()))?
}

/// The portal's TV guide in the usual form for one.
pub fn guide(account: &Account) -> Result<Vec<u8>, String> {
    let p = Portal::of(account);
    let ids: HashMap<String, String> = p.channels()?.iter().map(|c| (text(&c["id"]), guide_id(c))).collect();
    let js = p.ask("type=itv&action=get_epg_info&period=72")?;
    let all = js["data"].as_object().ok_or("the portal has no TV guide")?;
    let safe = |v: &Value| text(v).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut out = String::from("<tv>");
    for (channel, shows) in all {
        let Some(id) = ids.get(channel) else { continue };
        for s in list(shows) {
            let time = |name: &str| text(&s[name]).parse::<i64>().ok().and_then(|t| chrono::DateTime::from_timestamp(t, 0)).map(|t| t.format("%Y%m%d%H%M%S +0000").to_string());
            let (Some(from), Some(to)) = (time("start_timestamp"), time("stop_timestamp")) else { continue };
            out += &format!("<programme start=\"{from}\" stop=\"{to}\" channel=\"{}\"><title>{}</title><desc>{}</desc></programme>", safe(&Value::String(id.clone())), safe(&s["name"]), safe(&s["descr"]));
        }
    }
    Ok((out + "</tv>").into_bytes())
}

/// The address that a title has right now. Any other than a portal's is returned as it is.
pub fn real(url: &str) -> Result<String, String> {
    let Some((own, what)) = url.split_once(MARK) else { return Ok(url.into()) };
    let (cmd, part) = what.split_once("&part=").unwrap_or((what, ""));
    let cmd = unescape(cmd);
    // ".../live/<MAC>/portal/12.ts"
    let mut parts = own.rsplitn(5, '/');
    let (Some(_), Some(_), Some(mac), Some(section), Some(link)) = (parts.next(), parts.next(), parts.next(), parts.next(), parts.next()) else { return Err("the link is not valid".into()) };
    let p = Portal { link: link.into(), mac: unescape(mac) };
    let kind = if section == "live" { "itv" } else { "vod" };
    let answer = p.ask(&format!("type={kind}&action=create_link&cmd={}&series={}&forced_storage=0&disable_ad=0&download=0", escape(&cmd), if part.is_empty() { "0" } else { part }));
    // "ffmpeg http://…": the first word is the box's player.
    let link = |text: &str| text.split_whitespace().find(|w| data::is_web_link(w)).filter(|l| data::host(l) != "localhost").map(str::to_string);
    let found = match answer {
        // Some have an address that is good for ever, and make none.
        Ok(js) => link(&text(&js["cmd"])).or_else(|| link(&cmd)).ok_or("the portal gives no address for this title")?,
        Err(e) => link(&cmd).ok_or(e)?,
    };
    // Some forget to say which channel it is.
    let id: String = cmd.rsplit("/ch/").next().unwrap_or("").chars().take_while(char::is_ascii_digit).collect();
    let found = if id.is_empty() { found } else { found.replace("stream=&", &format!("stream={id}&")) };
    net::call_itself_too(&found, net::called_at(&p.link).unwrap_or(AGENT.into()));
    Ok(found)
}


/// Whether an account is one of these.
pub fn has(account: &Account) -> bool {
    account.kind == Kind::Portal
}
