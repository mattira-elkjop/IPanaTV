//! The TV guide. Times and titles are kept in memory, packed closely. The descriptions are many times
//! larger, so they stay on the disk in encrypted blocks and are read when they come into view.
use crate::{aside, data, secret, store};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

const MARK: &[u8; 8] = b"IPanaTG1";
/// Descriptions are packed in blocks of this many bytes. One never lies in two blocks.
const BLOCK: usize = 1 << 15;
/// Longer descriptions are cut.
const LONGEST: usize = 1200;

/// Where the description of a programme is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TextAt {
    part: u32,
    at: u32,
    len: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct Programme<'a> {
    pub start: i64,
    pub stop: i64,
    pub title: &'a str,
    pub text: Option<TextAt>,
}

impl Programme<'_> {
    /// How much of it has been shown, from 0 to 1.
    pub fn part(&self, now: i64) -> f32 {
        ((now - self.start) as f32 / (self.stop - self.start).max(1) as f32).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Copy)]
struct Slot {
    start: u32,
    stop: u32,
    title: u32,
    text: u32,
    title_len: u16,
    text_len: u16,
}

/// One guide file: its titles, and where in the file the blocks of descriptions are.
struct Part {
    titles: String,
    texts: Arc<Texts>,
}

struct Texts {
    file: PathBuf,
    /// Tells whether the file is still the same one.
    stamp: u64,
    blocks: Vec<(u64, u32)>,
}

#[derive(Default)]
pub struct Guide {
    parts: Vec<Part>,
    channels: HashMap<String, (u32, Box<[Slot]>)>,
    pub end: i64,
}

impl Guide {
    pub fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }
    /// Adds the channels that are missing here.
    pub fn fill_from(&mut self, other: Guide) {
        let first = self.parts.len() as u32;
        self.parts.extend(other.parts);
        for (id, (part, list)) in other.channels {
            self.channels.entry(id).or_insert((first + part, list));
        }
        self.end = self.end.max(other.end);
    }
    fn list(&self, id: &str) -> (u32, &[Slot]) {
        self.channels.get(&id.to_lowercase()).map_or((0, &[]), |(part, list)| (*part, list))
    }
    fn programme(&self, part: u32, s: &Slot) -> Programme<'_> {
        let title = &self.parts[part as usize].titles[s.title as usize..s.title as usize + s.title_len as usize];
        let text = (s.text_len > 0).then_some(TextAt { part, at: s.text, len: s.text_len });
        Programme { start: s.start as i64, stop: s.stop as i64, title, text }
    }
    /// The programmes that end after a time, in order.
    pub fn upcoming(&self, id: &str, now: i64) -> impl Iterator<Item = Programme<'_>> + use<'_> {
        let (part, list) = self.list(id);
        // Programmes may overlap a little, so look at a few before the first that fits.
        let first = list.partition_point(|s| (s.start as i64) <= now).saturating_sub(8);
        list[first..].iter().filter(move |s| s.stop as i64 > now).map(move |s| self.programme(part, s))
    }
    pub fn on_now(&self, id: &str, now: i64) -> Option<Programme<'_>> {
        self.upcoming(id, now).take_while(|p| p.start <= now).next()
    }
    /// The programme that starts at this time.
    pub fn starting(&self, id: &str, start: i64) -> Option<Programme<'_>> {
        let (part, list) = self.list(id);
        list.iter().find(|s| s.start as i64 == start).map(|s| self.programme(part, s))
    }
    /// The programme before the one that starts at this time.
    pub fn before(&self, id: &str, start: i64) -> Option<Programme<'_>> {
        let (part, list) = self.list(id);
        list[..list.partition_point(|s| (s.start as i64) < start)].last().map(|s| self.programme(part, s))
    }
}

impl Guide {
    /// The names of all channels in it, in alphabetical order.
    pub fn ids(&self) -> Vec<&str> {
        let mut ids: Vec<&str> = self.channels.keys().map(String::as_str).collect();
        ids.sort_unstable();
        ids
    }

    /// The programmes of a channel whose titles have all the words, and that end after `from`.
    /// `known` keeps what was found out about a title, because most are used many times.
    fn titled<'a>(&'a self, id: &str, words: &'a [String], from: i64, known: &'a mut HashMap<(u32, u32), bool>) -> impl Iterator<Item = Programme<'a>> {
        let (part, list) = self.list(id);
        list.iter().filter(move |s| s.stop as i64 > from).filter_map(move |s| {
            let p = self.programme(part, s);
            known.entry((part, s.title)).or_insert_with(|| data::has_words(&p.title.to_lowercase(), words)).then_some(p)
        })
    }

    /// Looks for programmes in these channels.
    pub fn search<'a>(&'a self, channels: &[(usize, Tuned<'a>)], text: &str, from: i64) -> Vec<Found> {
        let words = data::words(text);
        if words.is_empty() {
            return vec![];
        }
        let (mut known, mut out) = (HashMap::new(), vec![]);
        for (item, t) in channels {
            out.extend(self.titled(&t.id, &words, from - t.shift, &mut known).map(|p| Found { item: *item, start: p.start + t.shift, stop: p.stop + t.shift, title: p.title.to_string() }));
        }
        out.sort_by_key(|f| f.start);
        out
    }

    /// For each of these channels the programme with these words that is on or comes next.
    pub fn next<'a>(&'a self, channels: &[(usize, Tuned<'a>)], text: &str, now: i64) -> Vec<Found> {
        let words = data::words(text);
        if words.is_empty() {
            return vec![];
        }
        let mut known = HashMap::new();
        channels.iter().filter_map(|(item, t)| {
            let p = self.titled(&t.id, &words, now - t.shift, &mut known).next()?;
            Some(Found { item: *item, start: p.start + t.shift, stop: p.stop + t.shift, title: p.title.to_string() })
        }).collect()
    }
}

/// A programme that was looked for, with the channel's number in the playlist.
#[derive(Clone, PartialEq, Debug)]
pub struct Found {
    pub item: usize,
    pub start: i64,
    pub stop: i64,
    pub title: String,
}

impl Found {
    /// How much of it has been shown, from 0 to 1.
    pub fn part(&self, now: i64) -> f32 {
        ((now - self.start) as f32 / (self.stop - self.start).max(1) as f32).clamp(0.0, 1.0)
    }
}

/// The guide as one channel uses it: under this name there, and with its times moved by so many seconds.
#[derive(Clone)]
pub struct Tuned<'a> {
    pub guide: &'a Guide,
    pub id: String,
    pub shift: i64,
}

impl<'a> Tuned<'a> {
    fn moved(p: Programme<'a>, by: i64) -> Programme<'a> {
        Programme { start: p.start + by, stop: p.stop + by, ..p }
    }
    pub fn upcoming(&self, now: i64) -> impl Iterator<Item = Programme<'a>> + use<'a> {
        let by = self.shift;
        self.guide.upcoming(&self.id, now - by).map(move |p| Self::moved(p, by))
    }
    pub fn on_now(&self, now: i64) -> Option<Programme<'a>> {
        self.guide.on_now(&self.id, now - self.shift).map(|p| Self::moved(p, self.shift))
    }
    /// When the same programme comes again after this time.
    pub fn again(&self, title: &str, after: i64) -> Vec<i64> {
        self.upcoming(after).filter(|p| p.start > after && p.title == title).map(|p| p.start).take(8).collect()
    }
    pub fn starting(&self, start: i64) -> Option<Programme<'a>> {
        self.guide.starting(&self.id, start - self.shift).map(|p| Self::moved(p, self.shift))
    }
    pub fn before(&self, start: i64) -> Option<Programme<'a>> {
        self.guide.before(&self.id, start - self.shift).map(|p| Self::moved(p, self.shift))
    }
}

fn pack(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut z = ZlibEncoder::new(vec![], Compression::fast());
    z.write_all(bytes).ok()?;
    secret::seal_large(&store::folder(), &z.finish().ok()?)
}

fn unpack(sealed: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = vec![];
    ZlibDecoder::new(&secret::open(&store::folder(), sealed)?[..]).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// Text that is still on its way to the file.
struct Writer {
    out: File,
    at: u64,
    block: Vec<u8>,
    blocks: Vec<(u64, u32)>,
    /// Many channels show the same, for example one in HD and one in SD. By hash and length.
    known: HashMap<(u64, u16), u32>,
}

impl Writer {
    fn put(&mut self, bytes: &[u8]) -> std::io::Result<(u64, u32)> {
        let sealed = pack(bytes).ok_or_else(|| std::io::Error::other("it could not be encrypted"))?;
        self.out.write_all(&sealed)?;
        let place = (self.at, sealed.len() as u32);
        self.at += sealed.len() as u64;
        Ok(place)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        if !self.block.is_empty() {
            let block = std::mem::take(&mut self.block);
            let place = self.put(&block)?;
            self.blocks.push(place);
        }
        Ok(())
    }
    fn add(&mut self, text: &str) -> std::io::Result<(u32, u16)> {
        if text.is_empty() {
            return Ok((0, 0));
        }
        let len = text.len() as u16;
        let id = (data::hash(text), len);
        if let Some(at) = self.known.get(&id) {
            return Ok((*at, len));
        }
        if self.block.len() + text.len() > BLOCK {
            self.flush()?;
        }
        let at = (self.blocks.len() * BLOCK + self.block.len()) as u32;
        self.block.extend_from_slice(text.as_bytes());
        self.known.insert(id, at);
        Ok((at, len))
    }
}

/// One line without breaks, and not longer than `max` bytes.
pub fn tidy(text: &str, max: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max));
    for w in text.split_whitespace() {
        if out.len() + w.len() + 4 > max {
            out.push('…');
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    out
}

/// The usual form, 20261228093000 or without the seconds. A guide has hundreds of thousands of them, and the way
/// that knows all forms takes several times as long.
fn quick_time(digits: &str) -> Option<i64> {
    let d = digits.as_bytes();
    if !matches!(d.len(), 12 | 14) || !d.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let n = |from: usize, to: usize| d.get(from..to).map_or(0, |p| p.iter().fold(0, |n, b| n * 10 + (b - b'0') as u32));
    let day = chrono::NaiveDate::from_ymd_opt(n(0, 4) as i32, n(4, 6), n(6, 8))?;
    Some(day.and_hms_opt(n(8, 10), n(10, 12), n(12, 14))?.and_utc().timestamp())
}

/// XMLTV time such as "20261228093000 +0100", as a Unix timestamp.
fn guide_time(text: &str) -> Option<i64> {
    let (digits, zone) = text.trim().split_once(' ').unwrap_or((text.trim(), ""));
    let time = match quick_time(digits) {
        Some(t) => t,
        None => {
            let digits = if digits.len() == 12 { format!("{digits}00") } else { digits.to_string() };
            chrono::NaiveDateTime::parse_from_str(&digits, "%Y%m%d%H%M%S").ok()?.and_utc().timestamp()
        }
    };
    let zone = zone.trim();
    let offset = match zone.as_bytes().first() {
        Some(s @ (b'+' | b'-')) if zone.len() == 5 => {
            let n: i64 = zone[1..].parse().ok()?;
            (n / 100 * 3600 + n % 100 * 60) * if *s == b'-' { -1 } else { 1 }
        }
        _ => 0,
    };
    Some(time - offset)
}

/// Reads an XMLTV guide and writes it to `target` in the app's own form, which opens much faster.
/// Programmes that ended before `since`, which is asked for each channel, are left out. The file is
/// not touched if this fails.
pub fn build(source: impl Read + 'static, target: &Path, since: impl Fn(&str) -> i64) -> Result<Guide, String> {
    let io = |e: std::io::Error| e.to_string();
    let mut source: Box<dyn BufRead> = Box::new(BufReader::with_capacity(1 << 16, source));
    // It may be compressed, and an earlier version of the app compressed that once more.
    for _ in 0..2 {
        if source.fill_buf().map_err(io)?.starts_with(&[0x1f, 0x8b]) {
            source = Box::new(BufReader::with_capacity(1 << 16, flate2::bufread::MultiGzDecoder::new(source)));
        }
    }
    std::fs::create_dir_all(store::folder()).map_err(io)?;
    let new = target.with_extension("new");
    let result = (|| {
        let mut out = File::create(&new).map_err(io)?;
        out.write_all(MARK).map_err(io)?;
        let mut writer = Writer { out, at: MARK.len() as u64, block: vec![], blocks: vec![], known: HashMap::new() };
        let (titles, lists) = read_xml(source, &since, &mut writer).map_err(io)?;
        if lists.is_empty() {
            return Err("there are no programmes in it".to_string());
        }
        writer.flush().map_err(io)?;
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        let index = write_index(stamp, &titles, &writer.blocks, &lists);
        let (at, len) = writer.put(&index).map_err(io)?;
        writer.out.write_all(&at.to_le_bytes()).and_then(|_| writer.out.write_all(&len.to_le_bytes())).and_then(|_| writer.out.sync_all()).map_err(io)?;
        let texts = Texts { file: target.into(), stamp, blocks: writer.blocks };
        drop(writer.out);
        std::fs::rename(&new, target).map_err(io)?;
        Ok(finished(titles, texts, lists))
    })();
    let _ = std::fs::remove_file(&new);
    result
}

fn finished(titles: String, texts: Texts, lists: HashMap<String, Vec<Slot>>) -> Guide {
    let end = lists.values().flatten().map(|s| s.stop as i64).max().unwrap_or(0);
    let channels = lists.into_iter().map(|(id, l)| (id, (0, l.into_boxed_slice()))).collect();
    Guide { parts: vec![Part { titles, texts: Arc::new(texts) }], channels, end }
}

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Title,
    Episode,
    Text,
}

fn read_xml(source: impl BufRead, since: &dyn Fn(&str) -> i64, writer: &mut Writer) -> std::io::Result<(String, HashMap<String, Vec<Slot>>)> {
    use quick_xml::events::Event;
    let mut xml = quick_xml::Reader::from_reader(source);
    let mut buf = Vec::new();
    let (mut titles, mut lists) = (String::new(), HashMap::<String, Vec<Slot>>::new());
    let mut known: HashMap<u64, (u32, u16)> = HashMap::new();
    let mut current: Option<(String, u32, u32)> = None;
    let mut fields = [String::new(), String::new(), String::new()];
    let mut field: Option<Field> = None;
    let named = |name: &str| match name {
        "title" => Some(Field::Title),
        "sub-title" => Some(Field::Episode),
        "desc" => Some(Field::Text),
        _ => None,
    };
    // A damaged file ends the loop early; whatever was readable is kept.
    while let Ok(event) = xml.read_event_into(&mut buf) {
        match event {
            Event::Start(e) if e.name().0 == "programme" => {
                let get = |key: &str| e.try_get_attribute(key).ok().flatten().and_then(|a| a.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok().map(|v| v.trim().to_string()));
                let times = get("start").and_then(|s| guide_time(&s)).zip(get("stop").and_then(|s| guide_time(&s)));
                let id = get("channel").map(|id| id.to_lowercase()).unwrap_or_default();
                let times = times.filter(|(start, stop)| !id.is_empty() && stop > start && *stop > since(&id)).and_then(|(a, b)| u32::try_from(a).ok().zip(u32::try_from(b).ok()));
                current = times.map(|(start, stop)| (id, start, stop));
                fields.iter_mut().for_each(String::clear);
                field = None;
            }
            // Only the first of each. Others are the same in another language.
            Event::Start(e) => field = named(e.name().0).filter(|f| current.is_some() && fields[*f as usize].is_empty()),
            Event::End(e) if e.name().0 == "programme" => {
                if let Some((id, start, stop)) = current.take() {
                    let title = tidy(&fields[0], 300);
                    let hash = data::hash(&title);
                    let same = known.get(&hash).copied().filter(|(at, len)| titles[*at as usize..*at as usize + *len as usize] == title);
                    let (at, len) = same.unwrap_or_else(|| {
                        let place = (titles.len() as u32, title.len() as u16);
                        titles.push_str(&title);
                        known.insert(hash, place);
                        place
                    });
                    let (episode, text) = (fields[1].trim(), fields[2].trim());
                    let whole = match (episode, text) {
                        (e, t) if e.is_empty() || t.starts_with(e) || *e == title => tidy(t, LONGEST),
                        (e, "") => tidy(e, LONGEST),
                        (e, t) => tidy(&format!("{}. {t}", e.trim_end_matches('.')), LONGEST),
                    };
                    let (text, text_len) = writer.add(&whole)?;
                    lists.entry(id).or_default().push(Slot { start, stop, title: at, title_len: len, text, text_len });
                }
            }
            Event::End(_) => field = None,
            Event::Eof => break,
            event => {
                let Some(f) = field else { continue };
                let to = &mut fields[f as usize];
                match event {
                    Event::Text(t) => to.push_str(&t.xml10_content()),
                    Event::CData(t) => to.push_str(&t.xml10_content()),
                    Event::GeneralRef(r) => match r.resolve_char_ref() {
                        Ok(Some(c)) => to.push(c),
                        _ => to.push_str(quick_xml::escape::resolve_predefined_entity(&r).unwrap_or("")),
                    },
                    // An empty element inside the text, such as a line break.
                    _ => {}
                }
            }
        }
        buf.clear();
    }
    for list in lists.values_mut() {
        list.sort_by_key(|s| s.start);
    }
    titles.shrink_to_fit();
    Ok((titles, lists))
}

fn write_index(stamp: u64, titles: &str, blocks: &[(u64, u32)], lists: &HashMap<String, Vec<Slot>>) -> Vec<u8> {
    let mut out = vec![];
    let mut number = |n: u64, size: usize| out.extend_from_slice(&n.to_le_bytes()[..size]);
    number(stamp, 8);
    number(blocks.len() as u64, 4);
    for (at, len) in blocks {
        number(*at, 8);
        number(*len as u64, 4);
    }
    number(titles.len() as u64, 4);
    out.extend_from_slice(titles.as_bytes());
    for (id, list) in lists {
        out.extend_from_slice(&(id.len() as u32).to_le_bytes());
        out.extend_from_slice(id.as_bytes());
        out.extend_from_slice(&(list.len() as u32).to_le_bytes());
        for s in list {
            for n in [s.start, s.stop, s.title, s.text] {
                out.extend_from_slice(&n.to_le_bytes());
            }
            for n in [s.title_len, s.text_len] {
                out.extend_from_slice(&n.to_le_bytes());
            }
        }
    }
    out
}

fn read_index(bytes: &[u8], file: &Path) -> Option<Guide> {
    struct Cut<'a>(&'a [u8]);
    impl<'a> Cut<'a> {
        fn take(&mut self, n: usize) -> Option<&'a [u8]> {
            let (a, b) = self.0.split_at_checked(n)?;
            self.0 = b;
            Some(a)
        }
        fn u64(&mut self) -> Option<u64> {
            Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
        }
        fn u32(&mut self) -> Option<u32> {
            Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
        }
        fn u16(&mut self) -> Option<u16> {
            Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
        }
    }
    let mut c = Cut(bytes);
    let stamp = c.u64()?;
    let blocks = (0..c.u32()?).map(|_| Some((c.u64()?, c.u32()?))).collect::<Option<Vec<_>>>()?;
    let len = c.u32()? as usize;
    let titles = std::str::from_utf8(c.take(len)?).ok()?.to_string();
    let mut lists = HashMap::new();
    while !c.0.is_empty() {
        let len = c.u32()? as usize;
        let id = std::str::from_utf8(c.take(len)?).ok()?.to_string();
        let count = c.u32()? as usize;
        let mut list = Vec::with_capacity(count.min(c.0.len() / 20));
        for _ in 0..count {
            let s = Slot { start: c.u32()?, stop: c.u32()?, title: c.u32()?, text: c.u32()?, title_len: c.u16()?, text_len: c.u16()? };
            titles.get(s.title as usize..s.title as usize + s.title_len as usize)?;
            list.push(s);
        }
        lists.insert(id, list);
    }
    Some(finished(titles, Texts { file: file.into(), stamp, blocks }, lists))
}

/// The guide in a file made by `build`. None if it is damaged or missing.
pub fn open(path: &Path) -> Option<Guide> {
    let index = index_of(&mut File::open(path).ok()?)?;
    crate::laps::lap("decrypting");
    let guide = read_index(&index, path).filter(|g| !g.is_empty());
    crate::laps::lap("index");
    guide
}

fn index_of(file: &mut File) -> Option<Vec<u8>> {
    let mut mark = [0; 8];
    file.read_exact(&mut mark).ok()?;
    let end = file.seek(SeekFrom::End(-12)).ok()?;
    let mut last = [0; 12];
    file.read_exact(&mut last).ok()?;
    let (at, len) = (u64::from_le_bytes(last[..8].try_into().ok()?), u32::from_le_bytes(last[8..].try_into().ok()?));
    if mark != *MARK || at.checked_add(len as u64)? != end {
        return None;
    }
    read_at(file, at, len)
}

fn read_at(file: &mut File, at: u64, len: u32) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut sealed = vec![0; len as usize];
    file.read_exact(&mut sealed).ok()?;
    unpack(&sealed)
}

impl Texts {
    /// A block, unless a newer guide has taken the file's place. Its blocks are elsewhere, and the
    /// chance that one fits both place and seal by accident is none: each is sealed separately.
    fn block(&self, n: usize) -> Option<Vec<u8>> {
        let (at, len) = *self.blocks.get(n)?;
        read_at(&mut File::open(&self.file).ok()?, at, len)
    }
}

type Wanted = aside::Wanted<(TextAt, Arc<Texts>)>;
type Block = (u64, usize, Vec<u8>);

/// Descriptions that are or were on screen. They are read by a thread of their own, so that a slow
/// disk never holds up the lists.
pub struct Reader {
    known: HashMap<TextAt, Option<Arc<str>>>,
    wanted: Wanted,
    inbox: mpsc::Receiver<(u64, TextAt, Arc<str>)>,
    /// The same for an app whose files are in the memory. There it is quicker to read one than to come back for it.
    near: VecDeque<Block>,
}

impl Reader {
    pub fn new(wake: impl Fn() + Send + 'static) -> Self {
        let wanted: Wanted = Default::default();
        let (out, inbox) = mpsc::channel();
        let list = Arc::downgrade(&wanted);
        // The blocks read last. Neighbours in the list often share one.
        let mut blocks: VecDeque<Block> = VecDeque::new();
        aside::work_off(wanted.clone(), || (), move |(at, texts): (TextAt, Arc<Texts>)| {
            let text = find(&mut blocks, &texts, at).unwrap_or_default();
            if out.send((texts.stamp, at, text.into())).is_err() {
                return false;
            }
            if list.upgrade().is_some_and(|l| l.0.lock().unwrap().is_empty()) {
                wake();
            }
            true
        });
        Self { known: HashMap::new(), wanted, inbox, near: VecDeque::new() }
    }

    /// Call it when there is another guide.
    pub fn clear(&mut self) {
        self.wanted.0.lock().unwrap().clear();
        self.known.clear();
    }

    /// The description, if it has been read. Otherwise it is on its way.
    pub fn get(&mut self, guide: &Guide, at: Option<TextAt>) -> Option<Arc<str>> {
        let at = at?;
        let texts = &guide.parts.get(at.part as usize)?.texts;
        if cfg!(target_family = "wasm") {
            return Some(find(&mut self.near, texts, at).unwrap_or_default().into());
        }
        while let Ok((stamp, at, text)) = self.inbox.try_recv() {
            // An answer about an earlier guide.
            if guide.parts.get(at.part as usize).is_some_and(|p| p.texts.stamp == stamp) {
                self.known.insert(at, Some(text));
            }
        }
        if let Some(known) = self.known.get(&at) {
            return known.clone();
        }
        let mut todo = self.wanted.0.lock().unwrap();
        if self.known.len() > 600 {
            self.known.clear();
            todo.clear();
        }
        self.known.insert(at, None);
        todo.push((at, texts.clone()));
        if todo.len() > 80 {
            // Scrolled past.
            self.known.remove(&todo.remove(0).0);
        }
        self.wanted.1.notify_one();
        None
    }
}

fn find(blocks: &mut VecDeque<Block>, texts: &Texts, at: TextAt) -> Option<String> {
    let n = at.at as usize / BLOCK;
    if !blocks.iter().any(|(s, b, _)| (*s, *b) == (texts.stamp, n)) {
        blocks.push_front((texts.stamp, n, texts.block(n)?));
        blocks.truncate(8);
    }
    let (_, _, block) = blocks.iter().find(|(s, b, _)| (*s, *b) == (texts.stamp, n))?;
    let from = at.at as usize % BLOCK;
    Some(std::str::from_utf8(block.get(from..from + at.len as usize)?).ok()?.to_string())
}

/// The text at once, for tests.
pub fn text_now(guide: &Guide, at: TextAt) -> Option<String> {
    find(&mut VecDeque::new(), &guide.parts[at.part as usize].texts, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_the_same_in_both_ways() {
        for t in ["20261228093000", "202612280930", "20240229235959", "20230229000000", "20261301000000", "20261228240000", "20261228093060", "2026122809300", "2026122809300x", "", "00000000000000", "99991231235959"] {
            let full = if t.len() == 12 { format!("{t}00") } else { t.to_string() };
            let slow = chrono::NaiveDateTime::parse_from_str(&full, "%Y%m%d%H%M%S").ok().map(|d| d.and_utc().timestamp());
            assert!(quick_time(t).is_none_or(|q| Some(q) == slow), "{t}");
            assert_eq!(guide_time(t), slow, "{t}");
        }
        assert_eq!(guide_time("20261228093000 +0130"), guide_time("20261228080000"));
    }
}
