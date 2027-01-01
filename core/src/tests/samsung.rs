//! The whole way from the click to the TV, with a pretend Samsung and a pretend TV, and everything that can go wrong on
//! it. Certificates come from openssl, which has to be there, and not from the code that is tested. All names are made up.
use super::certificates::from_base64;
use super::package::{AUTHOR as AUTHOR_XML, DISTRIBUTOR as DISTRIBUTOR_XML, about_it, sign, unzip, zip};
use super::sdb::*;
use super::*;
use std::collections::BTreeMap;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU16, AtomicU32};

const DUID: &str = "MADEUPTV0001";
/// How far the clock is moved, in days.
static MOVED: AtomicI64 = AtomicI64::new(0);

fn clock() -> i64 {
    crate::now() * 1000 + MOVED.load(Ordering::Relaxed) * DAY
}

fn openssl(at: &Path, args: &str) -> String {
    let out = Command::new("openssl").current_dir(at).args(args.split_whitespace()).output().unwrap();
    let said = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).to_string();
    assert!(out.status.success(), "openssl {args}: {said}");
    said
}

fn here() -> bool {
    Command::new("openssl").arg("version").output().is_ok_and(|o| o.status.success())
}

/// One that gives certificates.
struct Authority {
    at: PathBuf,
    count: AtomicU32,
    certificate: Certificate,
}

impl Authority {
    fn new(dir: &Path, name: &str) -> Self {
        let at = dir.join(name);
        std::fs::create_dir_all(&at).unwrap();
        // Of its own, because not every openssl has one that it finds.
        std::fs::write(at.join("c"), "[req]\ndistinguished_name=n\n[n]\n[v]\nbasicConstraints=CA:TRUE\n").unwrap();
        openssl(&at, &format!("req -config c -extensions v -x509 -newkey rsa:2048 -nodes -keyout ca.key -out root.pem -days 4000 -subj /O=Made/CN={name}Root"));
        openssl(&at, &format!("req -config c -newkey rsa:2048 -nodes -keyout mid.key -out mid.csr -subj /O=Made/CN={name}"));
        openssl(&at, "x509 -req -in mid.csr -CA root.pem -CAkey ca.key -set_serial 7 -out mid.pem -days 3000 -sha512");
        let certificate = Certificate::all(&std::fs::read(at.join("mid.pem")).unwrap()).remove(0);
        Self { at, count: AtomicU32::new(0), certificate }
    }

    /// With the names that were asked for, or with others.
    fn give(&self, asked: &str, days: i64, instead: Option<&str>) -> Vec<u8> {
        let n = self.count.fetch_add(1, Ordering::Relaxed) + 1;
        std::fs::write(self.at.join(format!("{n}.csr")), asked).unwrap();
        let said = openssl(&self.at, &format!("req -config c -verify -noout -text -nameopt RFC2253 -in {n}.csr"));
        let names: Vec<&str> = said.lines().map(str::trim).filter(|l| l.starts_with("URI:")).collect();
        std::fs::write(self.at.join("more"), match (instead, names.first()) {
            (Some(tv), _) => format!("subjectAltName=URI:{TV_NAME}{tv}"),
            (_, Some(names)) => format!("subjectAltName={names}"),
            _ => "basicConstraints=CA:FALSE".into(),
        }).unwrap();
        openssl(&self.at, &format!("x509 -req -in {n}.csr -CA mid.pem -CAkey mid.key -set_serial {} -extfile more -out {n}.pem -days {days} -sha256", 100 + n));
        std::fs::read(self.at.join(format!("{n}.pem"))).unwrap()
    }
}

const TV_NAME: &str = "URN:tizen:deviceid=";

/// What both pretend to be, and what they are told to do.
#[derive(Default)]
struct Pretend {
    // Samsung
    asked: Vec<(String, BTreeMap<String, String>)>,
    /// Says something else than usual.
    instead: Option<(u16, String)>,
    /// The distributor's certificate is for this TV.
    names: Option<String>,
    days: i64,
    hangs_up: String,
    // The TV
    mode: String,
    meant: String,
    number: String,
    tizen: String,
    /// How far its clock is off, in days.
    clock: i64,
    /// Ends connections right after the greeting, so many times.
    shy: u32,
    breaks: usize,
    dies: bool,
    says: Option<String>,
    asks: bool,
    most: usize,
    installed: Option<BTreeMap<String, Vec<u8>>>,
    author: Option<Certificate>,
    opened: u32,
    commands: Vec<String>,
}

struct Scene {
    authors: Authority,
    distributors: Authority,
    it: Mutex<Pretend>,
}

fn serve(what: impl Fn(TcpStream) + Send + Sync + 'static) -> u16 {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = socket.local_addr().unwrap().port();
    let what = Arc::new(what);
    std::thread::spawn(move || for s in socket.incoming().flatten() {
        let what = what.clone();
        std::thread::spawn(move || what(s));
    });
    port
}

fn head(from: &mut impl Read) -> Option<String> {
    let (mut head, mut one) = (vec![], [0]);
    while !head.ends_with(b"\r\n\r\n") {
        from.read_exact(&mut one).ok()?;
        head.push(one[0]);
    }
    String::from_utf8(head).ok()
}

fn service(scene: &Scene, mut s: TcpStream) {
    let Some(head) = head(&mut s) else { return };
    let size = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ").map(|n| n.parse::<usize>().unwrap())).unwrap();
    let mut body = vec![0; size];
    s.read_exact(&mut body).unwrap();
    let body = String::from_utf8(body).unwrap();
    let what = head.split(' ').nth(1).unwrap().rsplit('/').next().unwrap().to_string();
    assert!(head.contains("boundary=\"*****\"") && body.ends_with("--*****--\r\n"));
    let fields: BTreeMap<String, String> = body.trim_end_matches("--*****--\r\n").split("--*****\r\n").filter(|p| !p.is_empty()).map(|p| {
        let (head, text) = p.split_once("\r\n\r\n").unwrap();
        (head.split_once("name=").unwrap().1.split([';', '\r']).next().unwrap().into(), text.strip_suffix("\r\n").unwrap().into())
    }).collect();
    let (instead, names, days, hangs) = {
        let mut it = scene.it.lock().unwrap();
        it.asked.push((what.clone(), fields.clone()));
        (it.instead.clone(), it.names.clone(), it.days, it.hangs_up == what)
    };
    let (code, said) = match instead {
        Some((c, s)) => (c, s.into_bytes()),
        None if what == "authors" => (200, scene.authors.give(&fields["csr"], days, None)),
        None => (200, scene.distributors.give(&fields["csr"], days, names.as_deref())),
    };
    let _ = write!(s, "HTTP/1.1 {code} Made up\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", said.len());
    let _ = s.write_all(if hangs { &said[..said.len() / 2] } else { &said });
}

fn tells(scene: &Scene, mut s: TcpStream) {
    // One that only looks whether somebody is there says nothing.
    if head(&mut s).is_none() { return }
    let it = scene.it.lock().unwrap();
    let body = format!("{{\"device\":{{\"name\":\"Made-up &quot;TV&quot;\",\"modelName\":\"QE00MADEUP\",\"developerMode\":\"{}\",\"developerIP\":\"{}\"}},\"version\":\"2.0.25\"}}", it.mode, it.meant);
    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
}

fn plays_tv(scene: &Scene, s: TcpStream) -> std::io::Result<()> {
    let (mut from, mut to) = (s.try_clone()?, s);
    assert_eq!(Frame::read(&mut from)?.what, CNXN);
    let breaks = {
        let mut it = scene.it.lock().unwrap();
        if it.shy > 0 {
            it.shy -= 1;
            return Ok(());
        }
        let f = if it.asks { Frame::new(AUTH, 1, 0, &[0; 20]) } else { Frame::new(CNXN, 0x0100_0000, 4096, b"device::") };
        to.write_all(&f.bytes())?;
        it.breaks
    };
    let (mut own, mut pushed) = (100, vec![]);
    loop {
        let f = Frame::read(&mut from)?;
        if f.what != OPEN { continue }
        own += 1;
        let (theirs, what) = (f.a, String::from_utf8(f.body).unwrap().strip_suffix('\0').unwrap().to_string());
        scene.it.lock().unwrap().commands.push(what.clone());
        to.write_all(&Frame::new(OKAY, own, theirs, &[]).bytes())?;
        let mut say = |bytes: &[u8], from: &mut TcpStream| -> std::io::Result<()> {
            to.write_all(&Frame::new(WRTE, own, theirs, bytes).bytes())?;
            assert_eq!(Frame::read(from)?.what, OKAY);
            Ok(())
        };
        match what.as_str() {
            "sync:" => {
                let (mut all, mut at, mut ended) = (vec![], 0, false);
                while !ended {
                    let w = Frame::read(&mut from)?;
                    // Stopped in the middle of it.
                    if w.what == CLSE { return Ok(()) }
                    assert_eq!(w.what, WRTE);
                    let mut it = scene.it.lock().unwrap();
                    it.most = it.most.max(w.body.len());
                    all.extend(w.body);
                    if all.len() > breaks { return Ok(()) }
                    from.try_clone()?.write_all(&Frame::new(OKAY, own, theirs, &[]).bytes())?;
                    while all.len() >= at + 8 {
                        let n = u32::from_le_bytes(all[at + 4..at + 8].try_into().unwrap()) as usize;
                        if &all[at..at + 4] == b"DONE" {
                            ended = true;
                            break;
                        }
                        if all.len() < at + 8 + n { break }
                        let body = &all[at + 8..at + 8 + n];
                        match &all[at..at + 4] {
                            b"SEND" => assert_eq!(body, b"/made/up/tmp/IPanaTV.wgt"),
                            _ => pushed.extend(body),
                        }
                        at += 8 + n;
                    }
                }
                say(b"OKAY\0\0\0\0", &mut from)?;
            }
            "capability:" => {
                let tizen = scene.it.lock().unwrap().tizen.clone();
                say(format!("<\0secure_protocol:disabled\nplatform_version:{tizen}\nsdk_toolpath:/made/up/tmp\n").as_bytes(), &mut from)?;
            }
            "shell:0 getduid" => {
                let number = scene.it.lock().unwrap().number.clone();
                say(format!("{number}\n").as_bytes(), &mut from)?;
            }
            "shell:0 vd_appinstall iPanaTVapp.IPanaTV /made/up/tmp/IPanaTV.wgt" => {
                say(format!("app_id[{APP}] install start\n").as_bytes(), &mut from)?;
                say(format!("app_id[{APP}] installing[14]\n").as_bytes(), &mut from)?;
                let (dies, says) = { let it = scene.it.lock().unwrap(); (it.dies, it.says.clone()) };
                if dies { return Ok(()) }
                let wrong = says.or_else(|| judge(scene, unzip(&pushed).unwrap()));
                let said = wrong.map_or(format!("app_id[{APP}] installing[100]\ninstall completed\n"), |w| format!("app_id[{APP}] {w}\nspend time for wascmd is [3205]ms\ncmd_ret:0"));
                say(said.as_bytes(), &mut from)?;
            }
            "shell:0 was_execute iPanaTVapp.IPanaTV" => {
                let there = { let mut it = scene.it.lock().unwrap(); it.opened += it.installed.is_some() as u32; it.installed.is_some() };
                say(if there { b"app_id[1] launched" } else { b"app_id[1] launch failed[400]" }, &mut from)?;
            }
            other => panic!("{other}"),
        }
        to.write_all(&Frame::new(CLSE, own, theirs, &[]).bytes())?;
        while Frame::read(&mut from)?.what != CLSE {}
    }
}

/// As a TV would: both signatures over everything, the right authorities, this TV, the dates, and the same author as before.
fn judge(scene: &Scene, files: Vec<(String, Vec<u8>)>) -> Option<String> {
    let bad = |why: &str| Some(format!("install failed[118, -12], reason: Check certificate error : :{why}.:<-1>"));
    let all: BTreeMap<String, Vec<u8>> = files.into_iter().collect();
    let mut who = vec![];
    for (file, authority) in [(AUTHOR_XML, &scene.authors), (DISTRIBUTOR_XML, &scene.distributors)] {
        let chain = match verify(file, &all) {
            Ok(c) => c,
            Err(e) => return bad(&format!("Invalid signature {e}")),
        };
        if chain.len() != 2 || chain[1] != authority.certificate || !chain[0].is_from(&chain[1]) {
            return bad("Invalid certificate chain in signature");
        }
        who.push(chain[0].clone());
    }
    let mut it = scene.it.lock().unwrap();
    let now = clock() + it.clock * DAY;
    if who.iter().any(|c| c.begins > now) { return bad("Certificate in signature is not valid yet") }
    if who[1].ends < now { return bad("Certificate in signature is expired") }
    if !who[1].tvs.contains(&it.number) { return bad("Invalid format of certificate in signature") }
    if it.author.as_ref().is_some_and(|a| *a != who[0]) { return bad("Package with the same id and different certificate has been already installed") }
    (it.author, it.installed) = (Some(who.remove(0)), Some(all));
    None
}

/// Judges a signature from its text alone: every file is in it with the right sum, and the key has signed that.
fn verify(file: &str, all: &BTreeMap<String, Vec<u8>>) -> Result<Vec<Certificate>, String> {
    let text = String::from_utf8(all[file].clone()).unwrap();
    let between = |t: &str, a: &str, b: &str| t.split_once(a).and_then(|t| t.1.split_once(b)).map(|t| t.0.to_string()).ok_or(format!("no {a}"));
    let chain: Vec<Certificate> = text.split("<X509Certificate>").skip(1).map(|c| Certificate::read(&from_base64(c.split('<').next().unwrap()).unwrap()).unwrap()).collect();
    let signed = between(&text, "<SignedInfo>", "</SignedInfo>")?;
    let whole = format!("<SignedInfo xmlns=\"http://www.w3.org/2000/09/xmldsig#\">{signed}</SignedInfo>");
    if !chain[0].signed(whole.as_bytes(), &from_base64(&between(&text, "<SignatureValue>", "<")?).unwrap()) {
        return Err("signed by another".into());
    }
    let mut named = vec![];
    for r in signed.split("<Reference URI=\"").skip(1) {
        let (name, sum) = (r.split('"').next().unwrap().replace("%2F", "/"), from_base64(&between(r, "<DigestValue>", "<")?).unwrap());
        let bytes = if name == "#prop" {
            format!("<Object xmlns=\"http://www.w3.org/2000/09/xmldsig#\" Id=\"prop\">{}</Object>", between(&text, "<Object Id=\"prop\">", "</Object>")?).into_bytes()
        } else { all.get(&name).ok_or(format!("no {name}"))?.clone() };
        if aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA512, &bytes).as_ref() != sum {
            return Err(format!("{name} was changed"));
        }
        named.push(name);
    }
    named.sort();
    let mut should: Vec<String> = all.keys().filter(|k| *k != DISTRIBUTOR_XML && (file != AUTHOR_XML || *k != AUTHOR_XML)).cloned().chain(["#prop".to_string()]).collect();
    should.sort();
    if named == should { Ok(chain) } else { Err(format!("{named:?} are signed")) }
}

fn wgt(version: &str, id: &str, more: &[(&str, &str)]) -> Vec<u8> {
    let config = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<widget xmlns:tizen=\"http://tizen.org/ns/widgets\" xmlns=\"http://www.w3.org/ns/widgets\" id=\"https://example.com/made-up\" version=\"{version}\" viewmodes=\"maximized\">\n<tizen:application id=\"{id}\" package=\"{}\" required_version=\"5.5\"/><content src=\"index.html\"/><name>IPanaTV</name></widget>", id.split('.').next().unwrap());
    let big = (0..90_000).map(|n| n.to_string()).collect::<String>();
    let files = [("css/", ""), ("config.xml", &config), ("index.html", "<html>made up &amp; small</html>\r\n"), ("css/a.css", ""), ("js/app.js", &big), ("author-signature.xml", "old"), ("signature1.xml", "old")];
    zip(&files.iter().chain(more).map(|(n, t)| (n.to_string(), t.as_bytes().to_vec())).collect::<Vec<_>>()).unwrap()
}

fn percent(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Comes back from the sign-in as the browser does.
fn browse(port: u16, method: &str, path: &str, form: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let _ = if method == "GET" { write!(s, "GET {path}?{form} HTTP/1.1\r\nHost: localhost\r\n\r\n") } else { write!(s, "POST {path} HTTP/1.1\r\nHost: localhost\r\ncontent-LENGTH: {}\r\n\r\n{form}", form.len()) };
    let mut said = String::new();
    let _ = s.read_to_string(&mut said);
    said.split(' ').nth(1).unwrap_or("").into()
}

fn form(mail: &str) -> String {
    format!("state={STATE}&code={}", percent(&format!("{{\"access_token\":\"made-up-token\",\"userId\":\"u1\",\"inputEmailID\":\"{mail}\"}}")).replace("%2B", "+"))
}

/// Called from the one test that has the data folder.
pub fn a_samsung_tv_gets_the_app(dir: &Path) {
    if !here() {
        println!("Without openssl, the installer for Samsung TVs isn't tried");
        return;
    }
    let dir = dir.join("made up");
    std::fs::create_dir_all(&dir).unwrap();
    let (authors, distributors) = std::thread::scope(|s| {
        let d = s.spawn(|| Authority::new(&dir, "Distributors"));
        (Authority::new(&dir, "Authors"), d.join().unwrap())
    });
    let fresh = Pretend { days: 365, mode: "1".into(), meant: "127.0.0.1".into(), number: DUID.into(), tizen: "6.5".into(), breaks: usize::MAX, ..Default::default() };
    let scene = Arc::new(Scene { authors, distributors, it: Mutex::new(fresh) });
    let (a, b, c) = (scene.clone(), scene.clone(), scene.clone());
    let ports = Ports { info: serve(move |s| tells(&a, s)), sdb: serve(move |s| drop(plays_tv(&b, s))) };
    let door = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let authorities = vec![scene.authors.certificate.clone(), scene.distributors.certificate.clone()];
    let service_port = serve(move |s| service(&c, s));
    let mut world = World { ports, service: format!("http://127.0.0.1:{service_port}/apis/v3"), authorities, now: clock, door };
    let keys = Keys::at(&dir.join("keys"));
    let (course, signed_in, mail) = (Course::new(), AtomicU16::new(0), Mutex::new("some+body@example.com"));
    let set = |f: &dyn Fn(&mut Pretend)| f(&mut scene.it.lock().unwrap());
    let count = || signed_in.load(Ordering::Relaxed);
    let browser = || {
        signed_in.fetch_add(1, Ordering::Relaxed);
        let form = form(*mail.lock().unwrap());
        std::thread::spawn(move || browse(door, "POST", CALLBACK, &form));
    };
    let put = |world: &World, keys: &Keys, version: &str| install_in(world, keys, "127.0.0.1", &wgt(version, APP, &[]), &browser, &course);
    let fails = |world: &World, keys: &Keys, words: &[&str]| {
        let before = keys.give();
        let t = put(world, keys, "1.0.0").unwrap_err();
        words.iter().for_each(|w| assert!(t.text().contains(w), "{w}: {t:?}"));
        // Whatever it was: the key is the same as before, if there was one.
        assert!(before.is_none() || before == keys.give());
        t
    };

    // What to do on the TV comes first, before anyone has to sign in.
    set(&|t| t.mode = "0".into());
    fails(&world, &keys, &["Developer mode is off", "127.0.0.1"]);
    set(&|t| (t.mode, t.meant) = ("1".into(), "192.0.2.77".into()));
    fails(&world, &keys, &["192.0.2.77", "127.0.0.1", "restart"]);
    set(&|t| (t.meant, t.shy) = ("127.0.0.1".into(), 99));
    fails(&world, &keys, &["ends the connection", "127.0.0.1"]);
    set(&|t| (t.shy, t.tizen) = (2, "4.0".into()));
    fails(&world, &keys, &["Tizen 4.0", "Tizen 5.5"]);
    set(&|t| (t.tizen, t.asks) = ("6.5".into(), true));
    fails(&world, &keys, &["kind of sign-in"]);
    set(&|t| t.asks = false);
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    world.ports.sdb = closed;
    fails(&world, &keys, &["power button"]);
    world.ports.info = closed;
    fails(&world, &keys, &["doesn't answer"]);
    world.ports = ports;
    assert_eq!((count(), keys.found(), keys.tvs().len()), (0, Found::Nothing, 0));
    // Only IPanaTV itself is taken.
    for file in [vec![], b"no zip".to_vec(), wgt("1.0.0", APP, &[])[..600].to_vec(), wgt("1.0.0", "Another001.App", &[]), wgt("1", APP, &[("a b.txt", "")]), wgt("1", APP, &[("../a", "")]), wgt("1", APP, &[("a&b", "")]), wgt("1", APP, &[("index.html", "")])] {
        assert!(install_in(&world, &keys, "127.0.0.1", &file, &browser, &course).unwrap_err().text().contains("can't be installed"));
    }

    // Samsung says no, in several ways.
    *mail.lock().unwrap() = "";
    fails(&world, &keys, &["email"]);
    assert_eq!(keys.found(), Found::Here);
    std::fs::remove_dir_all(dir.join("keys")).unwrap();
    *mail.lock().unwrap() = "some+body@example.com";
    for (code, said, words) in [(401, "no", "sign in once more"), (200, "{\"status\":\"FAIL\",\"code\":\"made up\"}", "made up"), (500, "<html>made-up-token</html>", "500")] {
        set(&|t| t.instead = Some((code, said.into())));
        assert!(!fails(&world, &keys, &[words]).text().contains("made-up-token"));
    }
    // A certificate of somebody else's key, and one from an authority that isn't known.
    let stranger = ask_author(&Private::new().unwrap()).unwrap();
    let other = String::from_utf8(scene.authors.give(&stranger, 365, None)).unwrap();
    set(&|t| t.instead = Some((200, other.clone())));
    fails(&world, &keys, &["doesn't have your certificate"]);
    set(&|t| (t.instead, t.hangs_up) = (None, "authors".into()));
    fails(&world, &keys, &["couldn't be reached"]);
    world.authorities.remove(0);
    set(&|t| t.hangs_up.clear());
    fails(&world, &keys, &["Update IPanaTV"]);
    world.authorities.insert(0, scene.authors.certificate.clone());
    assert_eq!(keys.found(), Found::Nothing);

    // It is installed. What was asked for is what Samsung wants.
    set(&|t| t.asked.clear());
    let before = count();
    let done = put(&world, &keys, "1.0.0").unwrap();
    let mine = keys.give().unwrap();
    {
        let it = scene.it.lock().unwrap();
        assert_eq!((done.name.as_str(), count() - before, it.opened), ("Made-up \"TV\"", 1, 1));
        assert!(it.most <= 4096 && it.author == Some(keys.author().1.unwrap().chain[0].clone()));
        assert_eq!(it.asked.iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), ["authors", "distributors"]);
        let mut fields = it.asked[1].1.clone();
        let asked = fields.remove("csr").unwrap();
        let want = [("access_token", "made-up-token"), ("user_id", "u1"), ("privilege_level", "public"), ("developer_type", "Individual"), ("platform", "VD")];
        assert_eq!(fields, want.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect());
        std::fs::write(dir.join("asked"), asked).unwrap();
        let said = openssl(&dir, "req -config Authors/c -in asked -noout -text -nameopt RFC2253");
        assert!(said.contains("CN=TizenSDK") && said.contains("emailAddress=some+body@example.com") || said.contains("some\\+body"), "{said}");
        assert!(said.contains(&format!("URI:URN:tizen:packageid=, URI:URN:tizen:deviceid={DUID}")), "{said}");
        // Nothing of the sign-in is kept, and nothing lies there in the open.
        for f in std::fs::read_dir(dir.join("keys")).unwrap() {
            let sealed = std::fs::read(f.unwrap().path()).unwrap();
            assert!(!String::from_utf8_lossy(&sealed).contains("chain"));
            let open = secret::open(&store::folder(), &sealed).unwrap();
            assert!(!String::from_utf8_lossy(&open).contains("made-up-token"));
        }
    }
    // An update needs no sign-in, and a renewal keeps the author.
    let before = count();
    put(&world, &keys, "1.1.0").unwrap();
    assert_eq!((count() - before, keys.tvs().len(), keys.tvs()[0].version.as_str()), (0, 1, "1.1.0"));
    MOVED.store(340, Ordering::Relaxed);
    assert!(reminder(&keys.tvs(), clock()).contains("ends in 2") && keys.tvs()[0].is_due(clock()));
    set(&|t| t.days = 800);
    let renewed = put(&world, &keys, "1.1.0").unwrap();
    assert!(count() - before == 1 && renewed.ends > done.ends && keys.give().unwrap() == mine && reminder(&keys.tvs(), clock()).is_empty());
    assert_eq!(scene.it.lock().unwrap().installed.as_ref().unwrap()["signed.json"], format!("{{\"until\":{}}}", renewed.ends / 1000).into_bytes());
    MOVED.store(0, Ordering::Relaxed);

    // Another TV goes into the same certificate, and the first stays in it.
    set(&|t| (t.number, t.author) = ("MADEUPTV0002".into(), None));
    put(&world, &keys, "1.1.0").unwrap();
    assert_eq!((keys.distributor().unwrap().1, keys.tvs().len()), (vec!["MADEUPTV0002".to_string(), DUID.into()], 2));
    // Samsung names another TV than the one that was asked for.
    set(&|t| (t.number, t.names) = ("MADEUPTV0010".into(), Some("SOMEBODYELSES".into())));
    fails(&world, &keys, &["another TV"]);
    set(&|t| (t.number, t.names) = (DUID.into(), None));

    // The network breaks off, and it goes on from there.
    let before = count();
    set(&|t| t.breaks = 1000);
    fails(&world, &keys, &["broke off", "safe"]);
    set(&|t| (t.breaks, t.dies) = (usize::MAX, true));
    fails(&world, &keys, &["broke off"]);
    set(&|t| t.dies = false);
    put(&world, &keys, "1.1.0").unwrap();
    assert_eq!(count(), before);
    // One that the TV doesn't take is made again the next time.
    set(&|t| t.says = Some("install failed[118, -12], reason: Check certificate error : :Invalid format of certificate in signature.:<-2>".into()));
    assert!(matches!(fails(&world, &keys, &["internet", "watch history on the TV stays"]), Trouble::Certificate(_)));
    set(&|t| t.says = Some("something new".into()));
    set(&|t| t.installed = None);
    fails(&world, &keys, &["didn't say"]);
    set(&|t| t.says = None);
    put(&world, &keys, "1.1.0").unwrap();
    assert_eq!(count(), before + 1);
    // Clocks that go wrong.
    MOVED.store(-3, Ordering::Relaxed);
    fails(&world, &keys, &["minutes"]);
    MOVED.store(0, Ordering::Relaxed);
    set(&|t| t.clock = -40);
    fails(&world, &keys, &["behind"]);
    set(&|t| t.clock = 5000);
    fails(&world, &keys, &["sign in"]);
    fails(&world, &keys, &["ahead"]);
    set(&|t| t.clock = 0);
    put(&world, &keys, "1.1.0").unwrap();

    // It can be stopped, at the sign-in and while it sends.
    let (sending, over) = (Course::new(), AtomicBool::new(false));
    std::thread::scope(|s| {
        let (course, over) = (&sending, &over);
        s.spawn(move || while !over.load(Ordering::Relaxed) {
            if course.text().starts_with("Sending") { course.stop() }
        });
        set(&|t| t.installed = None);
        let long = "0123456789".repeat(400_000);
        // It would be packed to nothing otherwise.
        let noise: String = long.bytes().scan(7u32, |n, b| { *n = n.wrapping_mul(1_103_515_245).wrapping_add(b as u32); Some((b'!' + (*n >> 16) as u8 % 90) as char) }).collect();
        let result = install_in(&world, &keys, "127.0.0.1", &wgt("1", APP, &[("big", &noise)]), &browser, course);
        over.store(true, Ordering::Relaxed);
        assert_eq!(result.unwrap_err(), Trouble::Stopped);
    });
    assert!(scene.it.lock().unwrap().installed.is_none());
    let (stopping, new) = (Course::new(), Keys::at(&dir.join("stopped")));
    assert_eq!(install_in(&world, &new, "127.0.0.1", &wgt("1", APP, &[]), &|| stopping.stop(), &stopping).unwrap_err(), Trouble::Stopped);
    assert_eq!(new.found(), Found::Nothing);

    // Another device has another key: its app is never removed, and the key from the first one helps.
    let pc = Keys::at(&dir.join("pc"));
    let said = fails(&world, &pc, &["Restore the TV key", "watch history", "unless its sync is turned on"]);
    assert!(said.text().find("Restore") < said.text().find("delete"));
    assert_eq!((pc.holds(&mine), pc.take(&mine, false), pc.take(&mine, true), pc.take(&mine, false), pc.holds(&mine)), (false, Taken::Other, Taken::New, Taken::Same, true));
    assert!(dir.join("pc/author.before1.dat").exists());
    put(&world, &pc, "2.0.0").unwrap();
    assert!(!scene.it.lock().unwrap().commands.iter().any(|c| c.contains("uninstall")));
    // From the sync it is taken only where there is none.
    let lost = Keys::at(&dir.join("lost"));
    assert!(!lost.adopt(&["nonsense".into()]) && lost.adopt(&["nonsense".into(), mine.clone()]) && lost.holds(&mine) && !lost.adopt(&[mine.clone()]));
    // So is what the phone app writes, whose JSON may be in another order, with its signs for "/".
    let j: serde_json::Value = serde_json::from_str(&mine).unwrap();
    let turned = format!("{{\"key\":{},\"chain\":{}}}", j["key"], j["chain"]).replace('/', "\\/");
    assert_eq!(lost.take(&turned, false), Taken::Same);

    // The key file.
    let file = seal_key("a good password", &mine).unwrap();
    assert!(is_key_file(&file) && !is_key_file(b"IPanaTV") && open_key("another", &file).is_none() && open_key("a good password", &file[..300]).is_none());
    assert_eq!(open_key("a good password", &file).unwrap(), mine);

    // A damaged key stops everything before it does harm, and one good copy is enough.
    let both = pc.copies(AUTHOR);
    let good = std::fs::read(&both[0]).unwrap();
    both.iter().for_each(|f| std::fs::write(f, b"damaged!!").unwrap());
    let asked = scene.it.lock().unwrap().asked.len();
    assert!(put(&world, &pc, "2.0.0").unwrap_err().text().contains("is damaged"));
    assert_eq!(scene.it.lock().unwrap().asked.len(), asked);
    std::fs::write(&both[1], &good).unwrap();
    put(&world, &pc, "2.0.0").unwrap();
    assert!(std::fs::read(&both[0]).unwrap() == good && !pc.give_up());
    both.iter().for_each(|f| std::fs::write(f, b"damaged!!").unwrap());
    assert!(pc.give_up() && pc.found() == Found::Nothing && dir.join("pc/author.before2.dat").exists());

    // The list of TVs.
    let tv = look_at("127.0.0.1", ports).unwrap();
    assert_eq!((tv.model.as_str(), tv.lacks("127.0.0.1")), ("QE00MADEUP", None));
    let found = find_at("127.0.0.77", ports, &Course::new());
    assert_eq!(found.iter().map(|t| t.ip.as_str()).collect::<Vec<_>>(), ["127.0.0.1"]);
    lost.choose(&tv);
    lost.choose(&Television { ip: "192.0.2.9".into(), mark: "m".into(), ..tv.clone() });
    // One of that name is known by its address before.
    assert_eq!(lost.tvs().iter().map(|t| t.ip.as_str()).collect::<Vec<_>>(), ["127.0.0.1", "192.0.2.9"]);
    lost.forget(&lost.tvs()[0]);
    assert_eq!(lost.tvs().len(), 1);
}

/// Only this part of the storage test.
#[test]
#[ignore]
fn alone() {
    let dir = std::env::temp_dir().join(format!("ipanatv-samsung-{}", std::process::id()));
    crate::tests::keep_key();
    unsafe { std::env::set_var("IPANATV_DATA", &dir) };
    std::fs::create_dir_all(&dir).unwrap();
    a_samsung_tv_gets_the_app(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_sign_in_comes_back_to_this_device() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let door = Door::open(port).ok().unwrap();
    let good = form("some+body@example.com");
    assert_eq!(browse(port, "POST", "/somewhere", &good), "400");
    assert_eq!(browse(port, "POST", CALLBACK, &good.replace(STATE, "another")), "400");
    assert_eq!(browse(port, "POST", CALLBACK, &format!("state={STATE}&closedAction=cancelled")), "400");
    assert_eq!(browse(port, "GET", CALLBACK, "code=%zz"), "400");
    for method in ["POST", "GET"] {
        assert_eq!(browse(port, method, CALLBACK, &good), "200");
        let t = door.wait(&Course::new()).ok().unwrap();
        assert_eq!((t.access.as_str(), t.user.as_str(), t.mail.as_str()), ("made-up-token", "u1", "some+body@example.com"));
    }
    drop(door);
    // It is free again at once.
    Door::open(port).ok().unwrap();
    assert!(SIGN_IN.contains(&PORT.to_string()) && SIGN_IN.contains(STATE) && SIGN_IN.contains(&percent(CALLBACK)));
}

/// The part about the signature itself is the same in every package, so its sums can be compared with those in packages
/// that Tizen's own tools have signed.
#[test]
fn the_fixed_part_is_written_as_tizens_tools_write_it() {
    let sum = |id, role| {
        let text = format!("<Object xmlns=\"http://www.w3.org/2000/09/xmldsig#\" Id=\"prop\">{}</Object>", about_it(id, role));
        certificates::base64(aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA512, text.as_bytes()).as_ref())
    };
    assert_eq!(sum("AuthorSignature", "author"), "aXbSAVgmAz0GsBUeZ1UmNDRrxkWhDUVGb45dZcNRq429wX3X+x6kaXT3NdNDTSNVTU+ypkysPMGvQY10fG1EWQ==");
    assert_eq!(sum("DistributorSignature", "distributor"), "/r5npk2VVA46QFJnejgONBEh4BWtjrtu9x/IFeLksjWyGmB/cMWKSJWQl7aU3YRQRZ3AesG8gF7qGyvKX9Snig==");
}

#[test]
fn samsungs_own_certificates_can_be_read() {
    let all = world().authorities;
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|c| c.ends > 1_800_000_000_000 && c.begins < 1_760_000_000_000 && !c.is_from(c)));
}

#[test]
fn what_the_tv_may_answer() {
    let kind = |said: &str, fresh, over| wrong(&format!("app_id[{APP}] installing[8]\napp_id[{APP}] {said}\ncmd_ret:0"), fresh, over);
    let certificate = "install failed[118, -12], reason: Check certificate error : :";
    assert!(kind("installing[100]", true, false).is_none() && kind("install completed", true, false).is_none());
    assert!(kind("download failed[116]", true, false).unwrap().text().contains("no room"));
    for s in ["install failed[118012]", "install failed[118, -12]", "install failed[118, -11], reason: Author certificate not match :", "install failed[118, -22]", &format!("{certificate}Package with the same id and different certificate has been already installed")] {
        assert_eq!(kind(s, true, false).unwrap().text(), OTHER_KEY, "{s}");
    }
    for s in ["Invalid certificate chain in signature.:<-3>", "Certificate is revoked.:<-8>"] {
        assert!(matches!(kind(&format!("{certificate}{s}"), true, false), Some(Trouble::Certificate(_))));
    }
    assert!(matches!(kind(&format!("{certificate}Certificate in signature is expired.:<-6>"), false, false), Some(Trouble::Certificate(_))));
    assert!(kind(&format!("{certificate}Certificate in signature is expired.:<-6>"), true, true).unwrap().text().contains("your TV key has ended"));
    for (s, n) in [("install failed[118, -4], reason: Operation not allowed", "118, -4"), ("install failed[118, -19]", "118, -19"), ("install failed[118]", "(118)"), ("key[end] val[fail]", "no number"), ("download failed[99]", "(99)")] {
        assert!(kind(s, true, false).unwrap().text().contains(n), "{s}");
    }
}

/// For comparing with the phone app, which makes the same in Kotlin: reads `app.wgt`, `author.json` and
/// `distributor.json` in the folder SIGN, and writes `rust.wgt`.
#[test]
#[ignore]
fn signs_for_a_comparison() {
    let at = PathBuf::from(std::env::var("SIGN").unwrap());
    let who = |n: &str| Identity::read(&std::fs::read_to_string(at.join(n)).unwrap()).unwrap();
    let app = Package::read(&std::fs::read(at.join("app.wgt")).unwrap()).unwrap();
    std::fs::write(at.join("rust.wgt"), sign(&app, &who("author.json"), &who("distributor.json")).unwrap()).unwrap();
}
