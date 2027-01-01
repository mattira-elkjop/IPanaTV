//! Talks to a Samsung TV in developer mode the way Samsung's own tools do (sdb, port 26101), which is an older
//! form of Android's. One thing after the other: a command, or a file. The TV serves one device at a time.
use super::Trouble;
use std::collections::VecDeque;
use std::io::{BufReader, Error, ErrorKind, Read, Result, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

pub const CNXN: u32 = 0x4e58_4e43;
pub const AUTH: u32 = 0x4854_5541;
pub const OPEN: u32 = 0x4e45_504f;
pub const OKAY: u32 = 0x5941_4b4f;
pub const WRTE: u32 = 0x4554_5257;
pub const CLSE: u32 = 0x4553_4c43;
const PART: usize = 65_536;

/// One message: six numbers, and what belongs to them.
pub struct Frame {
    pub what: u32,
    pub a: u32,
    pub b: u32,
    pub body: Vec<u8>,
}

impl Frame {
    pub fn new(what: u32, a: u32, b: u32, body: &[u8]) -> Self {
        Self { what, a, b, body: body.into() }
    }

    pub fn bytes(&self) -> Vec<u8> {
        let sum = self.body.iter().map(|b| *b as u32).sum();
        let mut all: Vec<u8> = [self.what, self.a, self.b, self.body.len() as u32, sum, !self.what].iter().flat_map(|n| n.to_le_bytes()).collect();
        all.extend(&self.body);
        all
    }

    pub fn read(from: &mut impl Read) -> Result<Self> {
        let mut head = [0; 24];
        from.read_exact(&mut head)?;
        let n: Vec<u32> = head.chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        if n[5] != !n[0] || n[3] > 1_000_000 {
            return Err(Error::new(ErrorKind::InvalidData, "unknown answer"));
        }
        let mut body = vec![0; n[3] as usize];
        from.read_exact(&mut body)?;
        Ok(Self { what: n[0], a: n[1], b: n[2], body })
    }
}

pub struct Sdb {
    socket: TcpStream,
    from: BufReader<TcpStream>,
    most: usize,
    last: u32,
    abilities: Option<String>,
}

/// Something that goes on on the TV: what it says, and what it is told.
struct Lane<'a> {
    sdb: &'a mut Sdb,
    id: u32,
    there: u32,
    open: bool,
    over: bool,
    taken: bool,
    said: VecDeque<Vec<u8>>,
}

impl Lane<'_> {
    /// Takes in one message. What still comes from an earlier one is passed over.
    fn step(&mut self) -> Result<()> {
        let f = Frame::read(&mut self.sdb.from)?;
        if f.b != self.id {
            return Ok(());
        }
        match f.what {
            OKAY => (self.there, self.open, self.taken) = (f.a, true, true),
            WRTE => {
                self.said.push_back(f.body);
                self.sdb.send(OKAY, self.id, f.a, &[])?;
            }
            CLSE if !self.over => {
                self.over = true;
                self.sdb.send(CLSE, self.id, f.a, &[])?;
            }
            _ => {}
        }
        Ok(())
    }

    /// None at the end.
    fn hear(&mut self) -> Result<Option<Vec<u8>>> {
        while self.said.is_empty() && !self.over {
            self.step()?;
        }
        Ok(self.said.pop_front())
    }

    fn tell(&mut self, bytes: &[u8]) -> Result<()> {
        for part in bytes.chunks(self.sdb.most) {
            if self.over {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            self.taken = false;
            self.sdb.send(WRTE, self.id, self.there, part)?;
            while !self.taken && !self.over {
                self.step()?;
            }
        }
        Ok(())
    }

    fn part(&mut self, id: &[u8; 4], n: u32, body: &[u8]) -> Result<()> {
        self.tell(&[id, &n.to_le_bytes(), body].concat())
    }

    /// Waits for an answer of at least this length.
    fn fill(&mut self, answer: &mut Vec<u8>, n: usize) -> Result<()> {
        while answer.len() < n {
            answer.extend(self.hear()?.ok_or(ErrorKind::UnexpectedEof)?);
        }
        Ok(())
    }
}

impl Drop for Lane<'_> {
    fn drop(&mut self) {
        if !self.over {
            let _ = self.sdb.send(CLSE, self.id, self.there, &[]);
        }
    }
}

impl Sdb {
    /// The TV sometimes ends a new connection right after an earlier one, so it is tried again.
    pub fn connect(at: SocketAddr) -> Result<std::result::Result<Self, Trouble>> {
        let mut wrong = Error::from(ErrorKind::NotConnected);
        for n in 0..3 {
            if n > 0 {
                std::thread::sleep(Duration::from_millis(400));
            }
            match Self::greet(at) {
                Ok(done) => return Ok(done),
                Err(e) => wrong = e,
            }
        }
        Err(wrong)
    }

    fn greet(at: SocketAddr) -> Result<std::result::Result<Self, Trouble>> {
        let socket = TcpStream::connect_timeout(&at, Duration::from_secs(5))?;
        socket.set_read_timeout(Some(Duration::from_secs(10)))?;
        socket.set_write_timeout(Some(Duration::from_secs(30)))?;
        socket.set_nodelay(true)?;
        let mut sdb = Self { from: BufReader::new(socket.try_clone()?), socket, most: 4096, last: 0, abilities: None };
        sdb.send(CNXN, 0x0100_0000, 4096, b"host::sdb-net-client")?;
        let f = Frame::read(&mut sdb.from)?;
        match f.what {
            CNXN => {
                if f.b > 0 {
                    sdb.most = sdb.most.min(f.b as usize);
                }
                Ok(Ok(sdb))
            }
            // By what others report, TVs don't do this. Only computers that develop for watches and phones see it.
            AUTH => Ok(Err(Trouble::Other("This TV asks for a kind of sign-in that IPanaTV doesn't know yet. Please report your TV's model on the project's page.".into()))),
            _ => Err(Error::new(ErrorKind::InvalidData, "unknown answer")),
        }
    }

    fn send(&mut self, what: u32, a: u32, b: u32, body: &[u8]) -> Result<()> {
        self.socket.write_all(&Frame::new(what, a, b, body).bytes())
    }

    fn lane(&mut self, what: &str, wait: Duration) -> Result<Lane<'_>> {
        self.socket.set_read_timeout(Some(wait))?;
        self.last += 1;
        let id = self.last;
        self.send(OPEN, id, 0, format!("{what}\0").as_bytes())?;
        let mut lane = Lane { sdb: self, id, there: 0, open: false, over: false, taken: false, said: VecDeque::new() };
        while !lane.open {
            if lane.over {
                return Err(Error::new(ErrorKind::ConnectionRefused, "refused"));
            }
            lane.step()?;
        }
        Ok(lane)
    }

    fn all(&mut self, what: &str, wait: Duration, told: &mut dyn FnMut(&str)) -> Result<String> {
        let mut lane = self.lane(what, wait)?;
        let mut out = vec![];
        while let Some(more) = lane.hear()? {
            out.extend(more);
            told(&String::from_utf8_lossy(&out));
        }
        Ok(String::from_utf8_lossy(&out).into())
    }

    /// What the TV answers to a command. `told` gets all of it so far, each time that there is more.
    pub fn shell(&mut self, command: &str, wait: Duration, told: &mut dyn FnMut(&str)) -> Result<String> {
        self.all(&format!("shell:{command}"), wait, told)
    }

    /// What the TV says about itself, or nothing. Two bytes with the length come before it.
    pub fn capability(&mut self, name: &str) -> Result<String> {
        if self.abilities.is_none() {
            self.abilities = Some(self.all("capability:", Duration::from_secs(15), &mut |_| ())?);
        }
        let all = self.abilities.as_deref().unwrap_or("");
        let found = all.split_once(&format!("{name}:")).map_or("", |s| s.1);
        Ok(found.split(['\r', '\n', '\0']).next().unwrap_or("").trim().into())
    }

    /// Puts a file on the TV. `told` gets the percentage, and returns false to stop.
    pub fn push(&mut self, bytes: &[u8], path: &str, told: &mut dyn FnMut(usize) -> bool) -> Result<std::result::Result<(), Trouble>> {
        let mut lane = self.lane("sync:", Duration::from_secs(30))?;
        lane.part(b"SEND", path.len() as u32, path.as_bytes())?;
        let mut sent = 0;
        for body in bytes.chunks(PART) {
            // It only speaks this early if it refuses.
            if !lane.said.is_empty() {
                break;
            }
            lane.part(b"DATA", body.len() as u32, body)?;
            sent += body.len();
            if !told(sent * 100 / bytes.len()) {
                return Ok(Err(Trouble::Stopped));
            }
        }
        if lane.said.is_empty() {
            lane.part(b"DONE", crate::now() as u32, &[])?;
        }
        let mut answer = vec![];
        lane.fill(&mut answer, 8)?;
        if answer.starts_with(b"OKAY") {
            return Ok(Ok(()));
        }
        let n = u32::from_le_bytes(answer[4..8].try_into().unwrap()).min(500) as usize;
        let why = lane.fill(&mut answer, 8 + n).map_or(String::new(), |_| format!(" ({})", String::from_utf8_lossy(&answer[8..]).trim()));
        Ok(Err(Trouble::Other(format!("The TV didn't take the file{why}. Restart the TV by holding its power button, then try again."))))
    }
}
