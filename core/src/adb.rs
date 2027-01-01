//! Talks to an Android TV the way Android's own tools do (ADB), to put the app on it. An older TV listens on
//! port 5555 and asks on its screen. A newer one has "wireless debugging": it is paired once with the six
//! digits that it shows, and encrypted from then on. One thing after the other: a command, or a file.
use aws_lc_rs::encoding::AsDer;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_SHA256};
use aws_lc_rs::{aead, hkdf};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

const CNXN: u32 = 0x4e58_4e43;
const AUTH: u32 = 0x4854_5541;
const STLS: u32 = 0x534c_5453;
const OPEN: u32 = 0x4e45_504f;
const OKAY: u32 = 0x5941_4b4f;
const WRTE: u32 = 0x4554_5257;
const CLSE: u32 = 0x4553_4c43;
/// The first version that no longer looks at the sums. They are sent all the same.
const VERSION: u32 = 0x0100_0001;
const MOST: usize = 256 * 1024;
/// A file goes in parts of this size, several of them in a message.
const PART: usize = 64 * 1024;
/// How long someone may take to get up and allow it on the TV.
const ALLOW: Duration = Duration::from_secs(120);
const WAIT: Duration = Duration::from_secs(20);

fn wrong(what: &str) -> Error {
    Error::new(ErrorKind::InvalidData, what)
}

// --- who this device is ---

/// The key that a TV remembers once the user has allowed it there.
pub struct Key {
    pair: KeyPair,
    pkcs8: Vec<u8>,
}

impl Key {
    pub fn new() -> Option<Self> {
        let pair = KeyPair::generate(KeySize::Rsa2048).ok()?;
        let pkcs8 = pair.as_der().ok()?.as_ref().to_vec();
        Some(Self { pair, pkcs8 })
    }

    pub fn read(pkcs8: &[u8]) -> Option<Self> {
        Some(Self { pair: KeyPair::from_pkcs8(pkcs8).ok()?, pkcs8: pkcs8.to_vec() })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.pkcs8
    }

    /// Its open half as Android writes it: the number, and what makes counting with it faster.
    pub fn open_half(&self) -> String {
        // Its public half is written in the usual way: nine bytes, the number with its 2048 bits, and 65537.
        let n = &self.pair.public_key().as_ref()[9..][..256];
        let little: Vec<u8> = n.iter().rev().copied().collect();
        let words: Vec<u32> = little.chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        // The number that undoes the lowest word, by Newton's way: each step doubles the right bits.
        let inverse = (0..5).fold(1u32, |x, _| x.wrapping_mul(2u32.wrapping_sub(words[0].wrapping_mul(x))));
        let mut all = (words.len() as u32).to_le_bytes().to_vec();
        all.extend(inverse.wrapping_neg().to_le_bytes());
        all.extend(&little);
        all.extend(square(&words).iter().flat_map(|w| w.to_le_bytes()));
        all.extend(65537u32.to_le_bytes());
        format!("{} IPanaTV", base64(&all))
    }

    /// As an older TV wants it: its question, signed.
    fn sign(&self, token: &[u8]) -> Option<Vec<u8>> {
        use aws_lc_sys as c;
        let mut out = vec![0; self.pair.public_modulus_len()];
        let mut n = 0;
        // SAFETY: every pointer is to something that lives until the end, and what is made is freed.
        unsafe {
            let mut from = std::mem::zeroed::<c::CBS>();
            c::CBS_init(&mut from, self.pkcs8.as_ptr(), self.pkcs8.len());
            let key = c::EVP_parse_private_key(&mut from);
            if key.is_null() {
                return None;
            }
            let rsa = c::EVP_PKEY_get1_RSA(key);
            let good = !rsa.is_null() && token.len() == 20 && c::RSA_sign(c::NID_sha1, token.as_ptr(), token.len(), out.as_mut_ptr(), &mut n, rsa) == 1;
            c::RSA_free(rsa);
            c::EVP_PKEY_free(key);
            good.then(|| out.truncate(n as usize))?;
        }
        Some(out)
    }

    /// A certificate that only carries the key. Nobody vouches for it, and the TV doesn't ask for that.
    fn certificate(&self) -> Option<CertificateDer<'static>> {
        let sha256_rsa = der(0x30, &[&[6, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 11], &[5, 0]]);
        let name = der(0x30, &[&der(0x31, &[&der(0x30, &[&[6, 3, 0x55, 4, 3], &der(0x0c, &[b"IPanaTV"])])])]);
        let times = der(0x30, &[&der(0x17, &[b"200101000000Z"]), &der(0x17, &[b"491231235959Z"])]);
        let public = self.pair.public_key().as_der().ok()?;
        let body = der(0x30, &[&[0xa0, 3, 2, 1, 2], &[2, 1, 1], &sha256_rsa, &name, &times, &name, public.as_ref()]);
        let mut signed = vec![0; self.pair.public_modulus_len()];
        self.pair.sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), &body, &mut signed).ok()?;
        Some(der(0x30, &[&body, &sha256_rsa, &der(3, &[&[0], &signed])]).into())
    }
}

/// 2 to the power of 4096, divided by this number, and what is left of it.
fn square(n: &[u32]) -> Vec<u32> {
    let less = |a: &[u32]| a.iter().rev().cmp(n.iter().rev()).is_lt();
    let mut a = vec![0u32; n.len()];
    a[0] = 1;
    for _ in 0..n.len() * 64 {
        let mut over = 0;
        for w in &mut a {
            (*w, over) = (*w << 1 | over, *w >> 31);
        }
        if over == 1 || !less(&a) {
            let mut lent = false;
            for (w, m) in a.iter_mut().zip(n) {
                let (x, one) = w.overflowing_sub(*m);
                let (x, two) = x.overflowing_sub(lent as u32);
                (*w, lent) = (x, one || two);
            }
        }
    }
    a
}

pub(crate) fn der(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let n: usize = parts.iter().map(|p| p.len()).sum();
    let mut all = vec![tag];
    match n {
        0..0x80 => all.push(n as u8),
        0x80..0x100 => all.extend([0x81, n as u8]),
        _ => all.extend([0x82, (n >> 8) as u8, n as u8]),
    }
    parts.iter().for_each(|p| all.extend(*p));
    all
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut all = String::new();
    for part in bytes.chunks(3) {
        let n = part.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - part.len()));
        for i in 0..4 {
            all.push(if i <= part.len() { SIGNS[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    all
}

// --- the encrypted way ---

/// Takes every certificate. The TV makes its own, and no one could vouch for it. When pairing, the six digits
/// prove that it is the right one.
#[derive(Debug)]
struct Anyone(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for Anyone {
    fn verify_server_cert(&self, _: &CertificateDer, _: &[CertificateDer], _: &ServerName, _: &[u8], _: rustls::pki_types::UnixTime) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer, d: &rustls::DigitallySignedStruct) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer, d: &rustls::DigitallySignedStruct) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

type Secure = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

fn secure(mut socket: TcpStream, key: &Key) -> Result<Secure> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let private = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.pkcs8.clone()));
    let config = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Anyone(provider)))
        .with_client_auth_cert(vec![key.certificate().ok_or_else(|| wrong("no certificate"))?], private)
        .map_err(Error::other)?;
    let name = ServerName::IpAddress(socket.peer_addr()?.ip().into());
    let mut tls = rustls::ClientConnection::new(Arc::new(config), name).map_err(Error::other)?;
    while tls.is_handshaking() {
        tls.complete_io(&mut socket)?;
    }
    Ok(rustls::StreamOwned::new(tls, socket))
}

// --- pairing ---

/// What both sides know of each other at the end of it: 8192 bytes, and the first says what they are.
const ABOUT: usize = 8192;

/// One side of proving to each other that both know the same few digits, without telling them (SPAKE2).
struct Proof(*mut aws_lc_sys::SPAKE2_CTX);

impl Proof {
    /// Returns what is to be sent, too.
    fn new(phone: bool, secret: &[u8]) -> Option<(Self, Vec<u8>)> {
        use aws_lc_sys as c;
        let (client, server) = (b"adb pair client\0", b"adb pair server\0");
        let (role, me, other) = if phone { (c::spake2_role_t_spake2_role_alice, client, server) } else { (c::spake2_role_t_spake2_role_bob, server, client) };
        let (mut out, mut n) = ([0u8; c::SPAKE2_MAX_MSG_SIZE as usize], 0);
        // SAFETY: the lengths are those of what is pointed to, and `Drop` frees what is made.
        unsafe {
            let it = c::SPAKE2_CTX_new(role, me.as_ptr(), me.len(), other.as_ptr(), other.len());
            if it.is_null() {
                return None;
            }
            let it = Self(it);
            (c::SPAKE2_generate_msg(it.0, out.as_mut_ptr(), &mut n, out.len(), secret.as_ptr(), secret.len()) == 1).then(|| (it, out[..n].to_vec()))
        }
    }

    fn cipher(self, theirs: &[u8]) -> Option<Cipher> {
        use aws_lc_sys as c;
        let (mut out, mut n) = ([0u8; c::SPAKE2_MAX_KEY_SIZE as usize], 0);
        // SAFETY: as above.
        let good = unsafe { c::SPAKE2_process_msg(self.0, out.as_mut_ptr(), &mut n, out.len(), theirs.as_ptr(), theirs.len()) } == 1;
        let mut key = [0u8; 16];
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, &[]).extract(&out[..n]);
        prk.expand(&[b"adb pairing_auth aes-128-gcm key"], &aead::AES_128_GCM).ok()?.fill(&mut key).ok()?;
        good.then(|| aead::UnboundKey::new(&aead::AES_128_GCM, &key).ok().map(|k| Cipher { key: aead::LessSafeKey::new(k), sent: 0, came: 0 }))?
    }
}

impl Drop for Proof {
    fn drop(&mut self) {
        // SAFETY: made by `new`, and freed only here.
        unsafe { aws_lc_sys::SPAKE2_CTX_free(self.0) }
    }
}

struct Cipher {
    key: aead::LessSafeKey,
    sent: u64,
    came: u64,
}

impl Cipher {
    fn nonce(n: &mut u64) -> aead::Nonce {
        let mut all = [0; 12];
        all[..8].copy_from_slice(&n.to_le_bytes());
        *n += 1;
        aead::Nonce::assume_unique_for_key(all)
    }

    fn seal(&mut self, text: &[u8]) -> Option<Vec<u8>> {
        let mut all = text.to_vec();
        self.key.seal_in_place_append_tag(Self::nonce(&mut self.sent), aead::Aad::empty(), &mut all).ok()?;
        Some(all)
    }

    fn open(&mut self, sealed: &[u8]) -> Option<Vec<u8>> {
        let mut all = sealed.to_vec();
        self.key.open_in_place(Self::nonce(&mut self.came), aead::Aad::empty(), &mut all).ok().map(|t| t.to_vec())
    }
}

fn say(to: &mut impl Write, kind: u8, body: &[u8]) -> Result<()> {
    let mut all = vec![1, kind];
    all.extend((body.len() as u32).to_be_bytes());
    all.extend(body);
    to.write_all(&all)?;
    to.flush()
}

fn hear(from: &mut impl Read, kind: u8) -> Result<Vec<u8>> {
    let mut head = [0; 6];
    from.read_exact(&mut head)?;
    let n = u32::from_be_bytes(head[2..].try_into().unwrap()) as usize;
    if head[0] != 1 || head[1] != kind || n == 0 || n > 2 * ABOUT {
        return Err(wrong("unknown answer"));
    }
    let mut body = vec![0; n];
    from.read_exact(&mut body)?;
    Ok(body)
}

/// Both sides do the same. `digits` are followed by something that only these two ends of this connection
/// know, so that nobody can stand between them. None if the other one has other digits.
fn prove(wire: &mut (impl Read + Write), phone: bool, digits: &str, shared: &[u8; 64], about: (u8, &[u8])) -> Result<Option<Vec<u8>>> {
    let secret = [digits.as_bytes(), shared].concat();
    let (proof, mine) = Proof::new(phone, &secret).ok_or_else(|| wrong("no proof"))?;
    say(wire, 0, &mine)?;
    let theirs = hear(wire, 0)?;
    let Some(mut cipher) = proof.cipher(&theirs) else { return Ok(None) };
    let mut all = vec![0; ABOUT];
    all[0] = about.0;
    all[1..][..about.1.len()].copy_from_slice(about.1);
    say(wire, 1, &cipher.seal(&all).ok_or_else(|| wrong("no cipher"))?)?;
    // A TV with other digits can't read that, and ends it.
    let Ok(sealed) = hear(wire, 1) else { return Ok(None) };
    Ok(cipher.open(&sealed))
}

/// Makes this key known to a TV that shows these digits. False if they are not the right ones.
pub fn pair(at: SocketAddr, digits: &str, key: &Key) -> Result<bool> {
    let socket = TcpStream::connect_timeout(&at, Duration::from_secs(6))?;
    socket.set_read_timeout(Some(WAIT))?;
    socket.set_write_timeout(Some(WAIT))?;
    let mut wire = secure(socket, key)?;
    let mut shared = [0; 64];
    wire.conn.export_keying_material(&mut shared, b"adb-label\0", None).map_err(Error::other)?;
    Ok(prove(&mut wire, true, digits, &shared, (0, key.open_half().as_bytes()))?.is_some_and(|a| a.len() == ABOUT))
}

// --- the connection ---

enum Wire {
    Plain(TcpStream),
    Secure(Box<Secure>),
}

impl Wire {
    fn socket(&self) -> &TcpStream {
        match self {
            Wire::Plain(s) => s,
            Wire::Secure(s) => &s.sock,
        }
    }
}

struct Frame {
    what: u32,
    a: u32,
    b: u32,
    body: Vec<u8>,
}

impl Frame {
    fn write(to: &mut impl Write, what: u32, a: u32, b: u32, body: &[u8]) -> Result<()> {
        let sum = body.iter().fold(0u32, |n, b| n.wrapping_add(*b as u32));
        let mut all: Vec<u8> = [what, a, b, body.len() as u32, sum, !what].iter().flat_map(|n| n.to_le_bytes()).collect();
        all.extend(body);
        to.write_all(&all)?;
        to.flush()
    }

    fn read(from: &mut impl Read) -> Result<Self> {
        let mut head = [0; 24];
        from.read_exact(&mut head)?;
        let n: Vec<u32> = head.chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        if n[5] != !n[0] || n[3] as usize > 4 * MOST {
            return Err(wrong("unknown answer"));
        }
        let mut body = vec![0; n[3] as usize];
        from.read_exact(&mut body)?;
        Ok(Self { what: n[0], a: n[1], b: n[2], body })
    }
}

pub enum Opened {
    Here(Box<Adb>),
    /// The TV doesn't know this key (any more), and wants to be paired.
    Unpaired,
    /// Nobody has allowed it on the TV.
    Refused,
}

pub struct Adb {
    wire: Wire,
    most: usize,
    last: u32,
}

/// Something that goes on on the TV.
struct Lane {
    id: u32,
    there: u32,
    taken: bool,
    over: bool,
    said: Vec<u8>,
}

impl Adb {
    /// `asks` is called when the TV asks its user.
    pub fn open(at: SocketAddr, key: &Key, asks: &dyn Fn()) -> Result<Opened> {
        let socket = TcpStream::connect_timeout(&at, Duration::from_secs(6))?;
        socket.set_nodelay(true)?;
        socket.set_read_timeout(Some(WAIT))?;
        socket.set_write_timeout(Some(WAIT))?;
        let mut it = Self { wire: Wire::Plain(socket), most: MOST, last: 0 };
        it.send(CNXN, VERSION, MOST as u32, b"host::\0")?;
        let mut asked = 0;
        loop {
            let f = match it.read() {
                Ok(f) => f,
                // It ends the connection when it doesn't like the certificate.
                Err(_) if matches!(it.wire, Wire::Secure(_)) => return Ok(Opened::Unpaired),
                Err(_) if asked == 2 => return Ok(Opened::Refused),
                Err(e) => return Err(e),
            };
            match f.what {
                CNXN => {
                    it.most = (f.b as usize).clamp(4096, MOST);
                    it.patience(WAIT)?;
                    return Ok(Opened::Here(Box::new(it)));
                }
                STLS => {
                    let Wire::Plain(s) = &it.wire else { return Err(wrong("unknown answer")) };
                    let s = s.try_clone()?;
                    it.send(STLS, 0x0100_0000, 0, &[])?;
                    it.wire = match secure(s, key) {
                        Ok(s) => Wire::Secure(Box::new(s)),
                        Err(_) => return Ok(Opened::Unpaired),
                    };
                }
                AUTH if f.a == 1 && asked == 0 => {
                    asked = 1;
                    let signed = key.sign(&f.body).ok_or_else(|| wrong("no signature"))?;
                    it.send(AUTH, 2, 0, &signed)?;
                }
                AUTH if f.a == 1 && asked == 1 => {
                    asked = 2;
                    asks();
                    it.patience(ALLOW)?;
                    it.send(AUTH, 3, 0, format!("{}\0", key.open_half()).as_bytes())?;
                }
                AUTH => return Ok(Opened::Refused),
                _ => return Err(wrong("unknown answer")),
            }
        }
    }

    fn patience(&self, time: Duration) -> Result<()> {
        self.wire.socket().set_read_timeout(Some(time))
    }

    fn send(&mut self, what: u32, a: u32, b: u32, body: &[u8]) -> Result<()> {
        match &mut self.wire {
            Wire::Plain(s) => Frame::write(s, what, a, b, body),
            Wire::Secure(s) => Frame::write(s, what, a, b, body),
        }
    }

    fn read(&mut self) -> Result<Frame> {
        match &mut self.wire {
            Wire::Plain(s) => Frame::read(s),
            Wire::Secure(s) => Frame::read(s),
        }
    }

    fn lane(&mut self, what: &str) -> Result<Lane> {
        self.last += 1;
        let mut lane = Lane { id: self.last, there: 0, taken: false, over: false, said: vec![] };
        self.send(OPEN, lane.id, 0, format!("{what}\0").as_bytes())?;
        while !lane.taken {
            if lane.over {
                return Err(wrong("refused"));
            }
            self.step(&mut lane)?;
        }
        Ok(lane)
    }

    /// Takes in one message. What still comes from an earlier lane is passed over.
    fn step(&mut self, lane: &mut Lane) -> Result<()> {
        let f = self.read()?;
        if f.b != lane.id {
            return Ok(());
        }
        match f.what {
            OKAY => (lane.there, lane.taken) = (f.a, true),
            WRTE => {
                lane.said.extend(&f.body);
                self.send(OKAY, lane.id, f.a, &[])?;
            }
            CLSE => {
                lane.over = true;
                self.send(CLSE, lane.id, f.a, &[])?;
            }
            _ => {}
        }
        Ok(())
    }

    fn tell(&mut self, lane: &mut Lane, bytes: &[u8]) -> Result<()> {
        for part in bytes.chunks(self.most) {
            if lane.over {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            lane.taken = false;
            self.send(WRTE, lane.id, lane.there, part)?;
            while !lane.taken && !lane.over {
                self.step(lane)?;
            }
        }
        Ok(())
    }

    /// What the TV answers to a command. Older ones write lines in the way of a typewriter.
    pub fn shell(&mut self, command: &str, wait: Duration) -> Result<String> {
        self.patience(wait)?;
        let mut lane = self.lane(&format!("shell:{command}"))?;
        while !lane.over {
            self.step(&mut lane)?;
            if lane.said.len() > 1_000_000 {
                return Err(wrong("too long"));
            }
        }
        self.patience(WAIT)?;
        Ok(String::from_utf8_lossy(&lane.said).replace('\r', "").trim().to_string())
    }

    /// Puts a file on the TV. `told` gets how many bytes are there, and ends it with false. The inner result
    /// is what the TV has against it.
    pub fn push(&mut self, from: &mut impl Read, path: &str, told: &mut dyn FnMut(u64) -> bool) -> Result<std::result::Result<(), String>> {
        fn part(id: &[u8; 4], n: u32, body: &[u8]) -> Vec<u8> {
            [id, &n.to_le_bytes()[..], body].concat()
        }
        self.patience(Duration::from_secs(60))?;
        let mut lane = self.lane("sync:")?;
        let name = format!("{path},33188");
        self.tell(&mut lane, &part(b"SEND", name.len() as u32, name.as_bytes()))?;
        let (mut sent, mut end) = (0u64, false);
        // It only speaks this early if it refuses.
        while !end && lane.said.is_empty() {
            let mut all = vec![];
            while !end && all.len() + PART + 8 <= self.most.max(PART + 8) {
                let mut body = Vec::with_capacity(PART);
                from.by_ref().take(PART as u64).read_to_end(&mut body)?;
                end = body.len() < PART;
                sent += body.len() as u64;
                if !body.is_empty() {
                    all.extend(part(b"DATA", body.len() as u32, &body));
                }
            }
            self.tell(&mut lane, &all)?;
            if !told(sent) {
                return Err(ErrorKind::Interrupted.into());
            }
        }
        if lane.said.is_empty() {
            self.tell(&mut lane, &part(b"DONE", crate::now() as u32, &[]))?;
        }
        while lane.said.len() < 8 {
            if lane.over {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            self.step(&mut lane)?;
        }
        let good = lane.said.starts_with(b"OKAY");
        let why = String::from_utf8_lossy(&lane.said[8..]).to_string();
        if !lane.over {
            self.send(CLSE, lane.id, lane.there, &[])?;
        }
        self.patience(WAIT)?;
        Ok(if good { Ok(()) } else { Err(why) })
    }
}

/// Whether wireless debugging answers at this address, and not something else.
pub fn is_one(at: SocketAddr) -> bool {
    let ask = || -> Result<bool> {
        let mut s = TcpStream::connect_timeout(&at, Duration::from_millis(800))?;
        s.set_read_timeout(Some(Duration::from_millis(1500)))?;
        Frame::write(&mut s, CNXN, VERSION, MOST as u32, b"host::\0")?;
        Ok(matches!(Frame::read(&mut s)?.what, STLS | AUTH | CNXN))
    };
    ask().unwrap_or(false)
}

#[cfg(test)]
#[path = "tests/adb.rs"]
pub mod tests;
