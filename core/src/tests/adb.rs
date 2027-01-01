//! A pretend TV, as Android answers, and everything that goes on between it and a phone.
use super::*;
use std::collections::BTreeMap;
use std::net::TcpListener;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

#[derive(Debug)]
struct AnyPhone(Arc<rustls::crypto::CryptoProvider>);

impl rustls::server::danger::ClientCertVerifier for AnyPhone {
    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] {
        &[]
    }
    fn verify_client_cert(&self, _: &CertificateDer, _: &[CertificateDer], _: rustls::pki_types::UnixTime) -> std::result::Result<rustls::server::danger::ClientCertVerified, rustls::Error> {
        Ok(rustls::server::danger::ClientCertVerified::assertion())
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

type Ours = rustls::StreamOwned<rustls::ServerConnection, TcpStream>;

fn serve(mut socket: TcpStream, key: &Key) -> Result<Ours> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_client_cert_verifier(Arc::new(AnyPhone(provider)))
        .with_single_cert(vec![key.certificate().unwrap()], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.pkcs8.clone())))
        .unwrap();
    let mut tls = rustls::ServerConnection::new(Arc::new(config)).unwrap();
    while tls.is_handshaking() {
        tls.complete_io(&mut socket)?;
    }
    Ok(rustls::StreamOwned::new(tls, socket))
}

/// What the pretend TV is, and what has happened to it.
#[derive(Default)]
pub struct State {
    /// The open halves of the keys that it takes.
    pub known: Mutex<Vec<String>>,
    /// An older one, which asks on its screen, and what the user answers there.
    pub older: bool,
    pub allows: AtomicBool,
    pub asked: AtomicBool,
    pub files: Mutex<BTreeMap<String, Vec<u8>>>,
    /// What it answers to commands that begin like this.
    pub answers: Mutex<Vec<(String, String)>>,
    pub heard: Mutex<Vec<String>>,
    /// The size of its messages.
    pub most: usize,
    /// So many connections break off while a file comes.
    pub breaks: std::sync::atomic::AtomicUsize,
    /// It has no room for files.
    pub full: bool,
}

pub struct Pretend {
    pub at: SocketAddr,
    pub pairs: SocketAddr,
    pub state: Arc<State>,
}

pub const DIGITS: &str = "314159";

pub fn pretend(state: State) -> Pretend {
    pretend_at(TcpListener::bind("127.0.0.1:0").unwrap(), state)
}

fn pretend_at(door: TcpListener, state: State) -> Pretend {
    let pairs = TcpListener::bind("127.0.0.1:0").unwrap();
    let it = Pretend { at: door.local_addr().unwrap(), pairs: pairs.local_addr().unwrap(), state: Arc::new(state) };
    let own = Arc::new(Key::new().unwrap());
    let (state, key) = (it.state.clone(), own.clone());
    thread::spawn(move || {
        for s in door.incoming().flatten() {
            let (state, key) = (state.clone(), key.clone());
            thread::spawn(move || serves(s, &state, &key));
        }
    });
    let state = it.state.clone();
    thread::spawn(move || {
        for s in pairs.incoming().flatten() {
            let _ = pairing(s, &state, &own);
        }
    });
    it
}

fn pairing(s: TcpStream, state: &State, key: &Key) -> Result<bool> {
    let mut wire = serve(s, key)?;
    let mut shared = [0; 64];
    wire.conn.export_keying_material(&mut shared, b"adb-label\0", None).unwrap();
    let Some(about) = prove(&mut wire, false, DIGITS, &shared, (1, b"pretend-tv"))? else { return Ok(false) };
    assert_eq!((about.len(), about[0]), (ABOUT, 0));
    let text = String::from_utf8(about[1..].iter().take_while(|b| **b != 0).copied().collect()).unwrap();
    state.known.lock().unwrap().push(text);
    wire.conn.send_close_notify();
    let _ = wire.flush();
    Ok(true)
}

/// The number that an open half says, as a certificate has it.
fn number(half: &str) -> Vec<u8> {
    let signs = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bits: Vec<u32> = half.split(' ').next().unwrap().bytes().filter_map(|b| signs.iter().position(|s| *s == b)).map(|n| n as u32).collect();
    let all: Vec<u8> = bits.chunks(4).flat_map(|c| (0..c.len() - 1).map(|i| ((c[i] << 6 | c[i + 1]) >> (4 - 2 * i)) as u8)).collect();
    all[8..264].iter().rev().copied().collect()
}

trait Both: Read + Write {}
impl<T: Read + Write> Both for T {}

fn serves(mut s: TcpStream, state: &State, key: &Key) -> Result<()> {
    let first = Frame::read(&mut s)?;
    assert!(first.what == CNXN && first.body.starts_with(b"host::"));
    let mut wire: Box<dyn Both> = if state.older {
        let token = [7u8; 20];
        loop {
            Frame::write(&mut s, AUTH, 1, 0, &token)?;
            let f = Frame::read(&mut s)?;
            assert_eq!(f.what, AUTH);
            if f.a == 3 {
                state.asked.store(true, Ordering::Relaxed);
                if !state.allows.load(Ordering::Relaxed) {
                    return Ok(());
                }
                state.known.lock().unwrap().push(String::from_utf8(f.body).unwrap().trim_end_matches('\0').into());
                break;
            }
            // Counts back what was signed, as Android does.
            let good = state.known.lock().unwrap().iter().any(|k| {
                let public = aws_lc_rs::rsa::PublicKeyComponents { n: number(k), e: vec![1, 0, 1] };
                // The question is taken for a sum already, so this looks at the signature by its own means.
                signed(&public, &token, &f.body)
            });
            if good {
                break;
            }
        }
        Box::new(s)
    } else {
        Frame::write(&mut s, STLS, 0x0100_0000, 0, &[])?;
        assert_eq!(Frame::read(&mut s)?.what, STLS);
        let tls = serve(s, key)?;
        let theirs = tls.conn.peer_certificates().unwrap()[0].to_vec();
        if !state.known.lock().unwrap().iter().any(|k| theirs.windows(256).any(|w| w == number(k))) {
            return Ok(());
        }
        Box::new(tls)
    };
    let most = if state.most == 0 { 1 << 20 } else { state.most };
    Frame::write(&mut wire, CNXN, VERSION, most as u32, b"device::ro.product.name=pretend;")?;
    loop {
        let f = Frame::read(&mut wire)?;
        if f.what != OPEN {
            continue;
        }
        let (there, what) = (f.a, String::from_utf8_lossy(&f.body).trim_end_matches('\0').to_string());
        let mine = there + 1000;
        Frame::write(&mut wire, OKAY, mine, there, &[])?;
        if what == "sync:" {
            sync(&mut wire, state, mine, there, most)?;
            continue;
        }
        let command = what.strip_prefix("shell:").unwrap().to_string();
        state.heard.lock().unwrap().push(command.clone());
        let answer = state.answers.lock().unwrap().iter().find(|(c, _)| command.starts_with(c.as_str())).map_or(String::new(), |(_, a)| a.clone());
        // In two pieces, and with the line ends of a typewriter.
        let answer = answer.replace('\n', "\r\n") + "\r\n";
        for half in [&answer[..answer.len() / 2], &answer[answer.len() / 2..]] {
            Frame::write(&mut wire, WRTE, mine, there, half.as_bytes())?;
            while Frame::read(&mut wire)?.what != OKAY {}
        }
        Frame::write(&mut wire, CLSE, mine, there, &[])?;
    }
}

fn signed(public: &aws_lc_rs::rsa::PublicKeyComponents<Vec<u8>>, token: &[u8], signature: &[u8]) -> bool {
    use aws_lc_sys as c;
    unsafe {
        let rsa = c::RSA_new();
        let (n, e) = (c::BN_bin2bn(public.n.as_ptr(), public.n.len() as _, std::ptr::null_mut()), c::BN_bin2bn(public.e.as_ptr(), public.e.len() as _, std::ptr::null_mut()));
        c::RSA_set0_key(rsa, n, e, std::ptr::null_mut());
        let good = c::RSA_verify(c::NID_sha1, token.as_ptr(), token.len(), signature.as_ptr(), signature.len(), rsa) == 1;
        c::RSA_free(rsa);
        good
    }
}

fn sync(wire: &mut Box<dyn Both>, state: &State, mine: u32, there: u32, most: usize) -> Result<()> {
    let (mut all, mut file, mut name) = (vec![], vec![], String::new());
    loop {
        let f = Frame::read(wire)?;
        match f.what {
            WRTE => {
                assert!(f.body.len() <= most, "a message of {}", f.body.len());
                Frame::write(wire, OKAY, mine, there, &[])?;
                all.extend(f.body);
                if all.len() > PART && state.breaks.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)).is_ok() {
                    return Err(ErrorKind::ConnectionReset.into());
                }
            }
            CLSE => return Ok(()),
            _ => continue,
        }
        while all.len() >= 8 {
            let n = u32::from_le_bytes(all[4..8].try_into().unwrap()) as usize;
            let id = all[..4].to_vec();
            if id != b"DONE" && all.len() < 8 + n {
                break;
            }
            match &id[..] {
                b"SEND" => name = String::from_utf8(all[8..8 + n].to_vec()).unwrap(),
                b"DATA" => {
                    assert!(n <= PART);
                    file.extend(&all[8..8 + n]);
                }
                b"DONE" => {
                    let path = name.strip_suffix(",33188").unwrap().to_string();
                    state.files.lock().unwrap().insert(path, std::mem::take(&mut file));
                    Frame::write(wire, WRTE, mine, there, b"OKAY\0\0\0\0")?;
                }
                other => panic!("{other:?}"),
            }
            if id == b"DATA" && state.full {
                let why = b"No space left on device";
                Frame::write(wire, WRTE, mine, there, &[b"FAIL", &(why.len() as u32).to_le_bytes()[..], why].concat())?;
                state.files.lock().unwrap().clear();
                // What is still on its way is taken and thrown away, as Android does.
                loop {
                    match Frame::read(wire)?.what {
                        WRTE => Frame::write(wire, OKAY, mine, there, &[])?,
                        CLSE => return Ok(()),
                        _ => {}
                    }
                }
            }
            all.drain(..if id == b"DONE" { 8 } else { 8 + n });
        }
    }
}

fn here(o: Result<Opened>) -> Box<Adb> {
    match o.unwrap() {
        Opened::Here(a) => a,
        Opened::Unpaired => panic!("not paired"),
        Opened::Refused => panic!("refused"),
    }
}

fn goes_through(tv: &Pretend, key: &Key) {
    tv.state.answers.lock().unwrap().push(("getprop".into(), "one\ntwo".into()));
    let mut adb = here(Adb::open(tv.at, key, &|| {}));
    assert_eq!(adb.shell("getprop", WAIT).unwrap(), "one\ntwo");
    for size in [0, 5, PART, 3 * PART + 7, 700_000] {
        let file: Vec<u8> = (0..size).map(|n| (n * 7 % 251) as u8).collect();
        let mut told = 0;
        adb.push(&mut &file[..], "/data/local/tmp/a", &mut |n| { told = n; true }).unwrap().unwrap();
        assert!(told == size as u64 && tv.state.files.lock().unwrap()["/data/local/tmp/a"] == file, "{size}");
        // The next one finds the way free.
        assert_eq!(adb.shell("getprop", WAIT).unwrap(), "one\ntwo");
    }
    assert!(adb.push(&mut &vec![1; 900_000][..], "/data/local/tmp/b", &mut |_| false).is_err());
}

/// The TV writes a key down just after the phone has gone.
fn knows(tv: &Pretend, many: usize) {
    for _ in 0..100 {
        if tv.state.known.lock().unwrap().len() >= many {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("the key never came");
}

#[test]
fn a_newer_tv_is_paired_once() {
    for most in [0, 4096, 100_000] {
        let tv = pretend(State { most, ..Default::default() });
        let key = Key::new().unwrap();
        assert!(matches!(Adb::open(tv.at, &key, &|| {}).unwrap(), Opened::Unpaired));
        assert!(!pair(tv.pairs, "271828", &key).unwrap());
        assert!(tv.state.known.lock().unwrap().is_empty());
        assert!(pair(tv.pairs, DIGITS, &key).unwrap());
        knows(&tv, 1);
        assert_eq!(*tv.state.known.lock().unwrap(), [key.open_half()]);
        goes_through(&tv, &Key::read(key.bytes()).unwrap());
        assert!(is_one(tv.at) && !is_one(tv.pairs));
        // Another phone is another one.
        assert!(matches!(Adb::open(tv.at, &Key::new().unwrap(), &|| {}).unwrap(), Opened::Unpaired));
    }
}

#[test]
fn an_older_tv_asks_on_its_screen() {
    let tv = pretend(State { older: true, ..Default::default() });
    let key = Key::new().unwrap();
    assert!(matches!(Adb::open(tv.at, &key, &|| {}).unwrap(), Opened::Refused));
    tv.state.allows.store(true, Ordering::Relaxed);
    let told = AtomicBool::new(false);
    here(Adb::open(tv.at, &key, &|| told.store(true, Ordering::Relaxed)));
    assert!(told.load(Ordering::Relaxed));
    // It knows the key from now on, and asks nobody.
    tv.state.asked.store(false, Ordering::Relaxed);
    goes_through(&tv, &key);
    assert!(!tv.state.asked.load(Ordering::Relaxed) && is_one(tv.at));
}

#[test]
fn a_full_tv_says_so() {
    let tv = pretend(State { full: true, ..Default::default() });
    let key = Key::new().unwrap();
    pair(tv.pairs, DIGITS, &key).unwrap();
    knows(&tv, 1);
    let mut adb = here(Adb::open(tv.at, &key, &|| {}));
    let why = adb.push(&mut &vec![1; 900_000][..], "/data/local/tmp/b", &mut |_| true).unwrap().unwrap_err();
    assert!(why.contains("No space"), "{why}");
}

/// A pretend TV for trying the page of the phone app by hand or by `android/test/run.py`. It tells its place for
/// pairing, and after a line of input what it has been sent, as a checksum, and the commands it was given.
#[test]
#[ignore]
fn waits_for_a_phone() {
    // An emulator listens somewhere too. So this one has the first port that is looked at.
    let door = (32768..).find_map(|n| TcpListener::bind(("127.0.0.1", n)).ok()).unwrap();
    let tv = pretend_at(door, State::default());
    for (command, answer) in [("getprop ro.build.version.sdk", "34"), ("getprop ro.serialno", "PRETEND"), ("settings get global device_name", "Pretend TV"), ("pm install", "Success")] {
        tv.state.answers.lock().unwrap().push((command.into(), answer.into()));
    }
    println!("PAIRS {}", tv.pairs.port());
    std::io::stdin().read_line(&mut String::new()).unwrap();
    for file in tv.state.files.lock().unwrap().values() {
        let sum = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, file);
        println!("FILE {}", sum.as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>());
    }
    println!("HEARD {}", tv.state.heard.lock().unwrap().join(" | "));
}

/// With Android's own `adb`, whose path is in ADB: what both sides compute has to be the same.
#[test]
#[ignore]
fn androids_own_tool_understands_it() {
    let adb = std::env::var("ADB").unwrap();
    let home = std::env::temp_dir().join(format!("adb-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let run = |words: &[&str]| {
        let out = std::process::Command::new(&adb).args(words).env("HOME", &home).env("ANDROID_ADB_SERVER_PORT", "5099").output().unwrap();
        String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).to_string()
    };
    // The open half of a key, as the tool writes it.
    let key = Key::new().unwrap();
    let pem = format!("-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n", base64(key.bytes()).as_bytes().chunks(64).map(|l| std::str::from_utf8(l).unwrap()).collect::<Vec<_>>().join("\n"));
    std::fs::write(home.join("key"), pem).unwrap();
    let said = run(&["pubkey", home.join("key").to_str().unwrap()]);
    assert_eq!(said.split(' ').next(), key.open_half().split(' ').next(), "{said}");
    // The tool pairs with the pretend TV, which is made of the same parts as the phone's side.
    for older in [false, true] {
        let tv = pretend(State { older, allows: true.into(), ..Default::default() });
        tv.state.answers.lock().unwrap().push(("".into(), "it works".into()));
        if !older {
            let said = run(&["pair", &tv.pairs.to_string(), "000000"]);
            assert!(!said.contains("Successfully"), "{said}");
            let said = run(&["pair", &tv.pairs.to_string(), DIGITS]);
            assert!(said.contains("Successfully paired"), "{said}");
        }
        let at = tv.at.to_string();
        // With an older TV it doesn't wait for the answer on the screen.
        let said = run(&["connect", &at]);
        assert!(older || said.contains("connected to"), "{said}");
        thread::sleep(Duration::from_millis(1500));
        let said = run(&["-s", &at, "shell", "anything"]);
        assert!(said.contains("it works"), "{said}");
    }
    run(&["kill-server"]);
    let _ = std::fs::remove_dir_all(&home);
}
