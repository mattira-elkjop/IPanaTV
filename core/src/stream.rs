//! A channel's stream (MPEG transport stream) as it is written into a recording. Picture and sound stay
//! as they come. Only the clock inside is made to run on evenly, also where the provider's jumped or the
//! connection was lost: players know the length then, and can go to any place.

pub const PACKET: usize = 188;
/// What the clock of every recording begins at, in ticks of which there are 90,000 in a second.
/// Not 0, because the first sound may be a little before the first tick.
const START: u64 = 10 * 90_000;
const TICKS: u64 = 1 << 33;
const SECOND: i64 = 90_000;
/// So much is kept back at most until the clock is known.
const HELD: usize = 4 << 20;

/// How far it is from one time to another, also when the clock has begun anew after 26 hours.
fn between(from: u64, to: u64) -> i64 {
    let d = (to + TICKS - from) % TICKS;
    if d > TICKS / 2 { d as i64 - TICKS as i64 } else { d as i64 }
}

fn pid(p: &[u8]) -> u16 {
    (p[1] as u16 & 0x1f) << 8 | p[2] as u16
}

/// The time that a packet tells, if it does.
fn clock(p: &[u8]) -> Option<u64> {
    (p[3] & 0x20 != 0 && p[4] >= 7 && p[5] & 0x10 != 0).then(|| (p[6] as u64) << 25 | (p[7] as u64) << 17 | (p[8] as u64) << 9 | (p[9] as u64) << 1 | (p[10] as u64) >> 7)
}

fn set_clock(p: &mut [u8], t: u64) {
    p[6..10].copy_from_slice(&((t >> 1) as u32).to_be_bytes());
    p[10] = p[10] & 0x7f | ((t & 1) as u8) << 7;
}

/// Where the head of a piece of picture or sound begins in a packet, if it has one.
fn head(p: &[u8]) -> Option<usize> {
    let payload = p[3] & 0x10 != 0 && p[3] & 0xc0 == 0 && p[1] & 0x40 != 0;
    let at = if p[3] & 0x20 != 0 { 5 + p[4] as usize } else { 4 };
    (payload && at + 14 <= PACKET && p[at..at + 3] == [0, 0, 1]).then_some(at)
}

fn move_time(b: &mut [u8], by: u64) {
    let t = (b[0] as u64 >> 1 & 7) << 30 | (b[1] as u64) << 22 | (b[2] as u64 >> 1) << 15 | (b[3] as u64) << 7 | b[4] as u64 >> 1;
    let t = (t + by) % TICKS;
    b[0] = b[0] & 0xf1 | ((t >> 30) as u8 & 7) << 1;
    b[1] = (t >> 22) as u8;
    b[2] = ((t >> 15) as u8) << 1 | 1;
    b[3] = (t >> 7) as u8;
    b[4] = (t as u8) << 1 | 1;
}

/// Moves all times in a packet.
fn shift(p: &mut [u8], by: u64) {
    if by == 0 {
        return;
    }
    if let Some(t) = clock(p) {
        set_clock(p, (t + by) % TICKS);
    }
    let Some(at) = head(p) else { return };
    // These kinds have no time.
    if [0xbc, 0xbe, 0xbf, 0xf0, 0xf1, 0xf2, 0xf8, 0xff].contains(&p[at + 3]) || p[at + 6] & 0xc0 != 0x80 {
        return;
    }
    let times = p[at + 7] >> 6;
    if times & 2 != 0 {
        move_time(&mut p[at + 9..at + 14], by);
    }
    if times == 3 && at + 19 <= PACKET {
        move_time(&mut p[at + 14..at + 19], by);
    }
}

/// Whether a player can begin with this packet: it has a whole picture.
fn whole_picture(p: &[u8]) -> bool {
    let Some(at) = head(p).filter(|at| p[at + 3] & 0xf0 == 0xe0) else { return false };
    let marked = p[3] & 0x20 != 0 && p[4] > 0 && p[5] & 0x40 != 0;
    // Not every provider marks them, but what describes the picture comes just before: in H.264, HEVC and MPEG-2.
    marked || p[at + 9..].windows(4).any(|w| w[..3] == [0, 0, 1] && [0x67, 0x27, 0x47, 0x40, 0x42, 0xb3].contains(&w[3]))
}

#[derive(Default)]
pub struct Stream {
    /// Less than a packet, or what is not known to be one yet.
    rest: Vec<u8>,
    /// Packets from before the first tick of a connection.
    held: Vec<u8>,
    /// What tells the time in this connection.
    teller: Option<u16>,
    /// Bytes since that did so.
    silent: usize,
    /// The last tick as it came, and as it was written.
    came: u64,
    out: u64,
    by: u64,
    begun: bool,
    /// Another connection goes on, and may send again what is there already.
    again: bool,
    /// What came was no such stream.
    pub junk: usize,
}

impl Stream {
    /// The connection was lost. Call it before the first bytes of the next one.
    pub fn reconnected(&mut self) {
        self.rest.clear();
        self.held.clear();
        (self.teller, self.silent, self.again) = (None, 0, self.begun);
    }

    /// Milliseconds since the beginning.
    pub fn length(&self) -> i64 {
        if self.begun { between(START, self.out) / 90 } else { 0 }
    }

    /// Takes what came, and appends whole packets to `out`. Returns the places in it where a player can begin.
    pub fn take(&mut self, bytes: &[u8], out: &mut Vec<u8>) -> Vec<usize> {
        self.rest.extend_from_slice(bytes);
        let rest = std::mem::take(&mut self.rest);
        let (mut at, mut begins) = (0, vec![]);
        while at + PACKET <= rest.len() {
            // The next one has to follow, or it was just a byte that looks like a beginning.
            if rest[at] != 0x47 || rest.get(at + PACKET).is_some_and(|b| *b != 0x47) {
                at += 1;
                self.junk += 1;
                continue;
            }
            self.packet(&rest[at..at + PACKET], out, &mut begins);
            at += PACKET;
        }
        self.rest = rest[at..].to_vec();
        begins
    }

    fn packet(&mut self, p: &[u8], out: &mut Vec<u8>, begins: &mut Vec<usize>) {
        self.silent += PACKET;
        let told = clock(p).filter(|_| self.teller.is_none_or(|t| t == pid(p)) || self.silent > HELD);
        if let Some(t) = told {
            let first = self.teller != Some(pid(p));
            let gone = between(self.came, t);
            if !self.begun {
                self.by = (START + TICKS - t) % TICKS;
                self.begun = true;
            } else if self.again && gone <= 0 && gone > -60 * SECOND {
                // The provider begins a little before the place where it stopped.
                self.held.clear();
                return;
            } else if if first { !(0..=SECOND).contains(&gone) } else { !(0..=5 * SECOND).contains(&gone) } {
                // It goes on right after what is there, whatever the provider's clock says.
                self.by = (self.out + 3600 + TICKS - t) % TICKS;
            }
            (self.teller, self.silent, self.again) = (Some(pid(p)), 0, false);
            (self.came, self.out) = (t, (t + self.by) % TICKS);
            for h in std::mem::take(&mut self.held).chunks_exact(PACKET) {
                self.write(h, out, begins);
            }
        } else if self.teller.is_none() && self.held.len() < HELD {
            return self.held.extend_from_slice(p);
        } else if self.teller.is_none() {
            // It never tells the time. Better so than not at all.
            (self.teller, self.again) = (Some(u16::MAX), false);
            for h in std::mem::take(&mut self.held).chunks_exact(PACKET) {
                self.write(h, out, begins);
            }
        }
        self.write(p, out, begins);
    }

    fn write(&self, p: &[u8], out: &mut Vec<u8>, begins: &mut Vec<usize>) {
        let at = out.len();
        out.extend_from_slice(p);
        if whole_picture(p) {
            begins.push(at);
        }
        shift(&mut out[at..], self.by);
    }
}

/// The moments in a piece of a recording that begins with a whole packet: the byte and the time, in
/// milliseconds from the beginning of the recording.
pub fn moments(piece: &[u8]) -> impl Iterator<Item = (usize, i64)> {
    piece.chunks_exact(PACKET).enumerate().filter(|(_, p)| p[0] == 0x47).filter_map(|(n, p)| Some((n * PACKET, between(START, clock(p)?) / 90)))
}

/// The byte at which a moment begins, in a recording of `size` bytes. `read` gives at most `piece`
/// bytes from a place on, both whole packets.
pub fn find_moment(ms: i64, size: u64, piece: u64, read: impl Fn(u64) -> Option<Vec<u8>>) -> Option<u64> {
    let whole = PACKET as u64;
    let (mut from, mut to) = (0, size);
    while to - from > piece {
        let middle = (from + (to - from) / 2) / whole * whole;
        let time = moments(&read(middle)?).next();
        if time.is_some_and(|(_, t)| t <= ms) { from = middle } else { to = middle }
    }
    let last = moments(&read(from)?).take_while(|(_, t)| *t <= ms).last();
    Some(from + last.map_or(0, |(byte, _)| byte as u64))
}

/// The last whole picture before this byte, or else the first of all, if it is not too far: a player that begins
/// anywhere else shows nothing until the next one comes, which can take ten seconds.
pub fn picture_before(byte: u64, piece: u64, read: impl Fn(u64) -> Option<Vec<u8>>) -> Option<u64> {
    // A recording mostly begins between two, so there is none before its first moments.
    let first = |b: Vec<u8>| b.chunks_exact(PACKET).position(|p| p[0] == 0x47 && whole_picture(p));
    let mut to = byte;
    // In 4K so much is about ten seconds.
    while to > 0 && byte - to < 40_000_000 {
        let from = to.saturating_sub(piece);
        let b = read(from)?;
        let b = &b[..b.len().min((to - from) as usize)];
        if let Some(n) = b.chunks_exact(PACKET).rposition(|p| p[0] == 0x47 && whole_picture(p)) {
            return Some(from + (n * PACKET) as u64);
        }
        to = from;
    }
    let mut from = 0;
    while to == 0 && from < 40_000_000 {
        let b = read(from)?;
        if b.is_empty() {
            break;
        }
        if let Some(n) = first(b) {
            return Some(from + (n * PACKET) as u64);
        }
        from += piece;
    }
    None
}

/// How long a recording is, in milliseconds, by the last tick near its end.
pub fn length(end: &[u8]) -> Option<i64> {
    let first = (0..PACKET.min(end.len())).find(|n| end[*n..].iter().step_by(PACKET).all(|b| *b == 0x47))?;
    end[first..].chunks_exact(PACKET).rev().find_map(clock).map(|t| (between(START, t) / 90).max(0))
}
