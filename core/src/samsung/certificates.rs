//! The little of certificates that installing on a Samsung TV takes: asking for them, and reading what comes.
use aws_lc_rs::encoding::AsDer;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::{self, KeyPair as _, RSA_PKCS1_SHA256, RSA_PKCS1_SHA512, UnparsedPublicKey};

const MAIL: &str = "1.2.840.113549.1.9.1";
const COUNTRY: &str = "2.5.4.6";

pub fn base64(bytes: &[u8]) -> String {
    crate::adb::base64(bytes)
}

pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = vec![];
    let (mut bits, mut n) = (0u32, 0);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace()).take_while(|c| *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        (bits, n) = (bits << 6 | v as u32, n + 6);
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

/// The text in lines of this length.
pub fn lines(text: &str, n: usize) -> String {
    text.as_bytes().chunks(n).map(|c| std::str::from_utf8(c).unwrap_or("")).collect::<Vec<_>>().join("\n")
}

// --- writing ---

fn der(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    crate::adb::der(tag, parts)
}

fn seq(parts: &[&[u8]]) -> Vec<u8> {
    der(0x30, parts)
}

fn oid(dotted: &str) -> Vec<u8> {
    let n: Vec<u32> = dotted.split('.').filter_map(|n| n.parse().ok()).collect();
    let mut out = vec![(n[0] * 40 + n[1]) as u8];
    for v in &n[2..] {
        // Seven bits in each byte, and all but the last one marked.
        let groups = (1..5).take_while(|g| v >> (7 * g) > 0).count();
        (0..=groups).rev().for_each(|g| out.push((v >> (7 * g) & 0x7f) as u8 | if g > 0 { 0x80 } else { 0 }));
    }
    der(6, &[&out])
}

/// A key that certificates are for.
pub struct Private {
    pair: KeyPair,
    pkcs8: Vec<u8>,
}

impl Private {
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
    /// Its open half, as it stands in a certificate.
    fn open_half(&self) -> Option<Vec<u8>> {
        Some(self.pair.public_key().as_der().ok()?.as_ref().to_vec())
    }
    fn signed(&self, how: &'static dyn signature::RsaEncoding, what: &[u8]) -> Option<Vec<u8>> {
        let mut out = vec![0; self.pair.public_modulus_len()];
        self.pair.sign(how, &SystemRandom::new(), what, &mut out).ok()?;
        Some(out)
    }
    /// As the signatures of an app for a TV want it.
    pub fn sign(&self, what: &[u8]) -> Option<Vec<u8>> {
        self.signed(&RSA_PKCS1_SHA512, what)
    }
}

/// Country, state, place, organisation and unit stay empty, which Samsung accepts.
const PLACE: [&str; 5] = [COUNTRY, "2.5.4.8", "2.5.4.7", "2.5.4.10", "2.5.4.11"];

/// Asks for the certificate that says whose app it is. The name is the same for everyone: the key is what tells them apart.
pub fn ask_author(key: &Private) -> Option<String> {
    let names: Vec<(&str, &str)> = PLACE.iter().map(|p| (*p, "")).chain([("2.5.4.3", "IPanaTV")]).collect();
    request(key, &names, &[])
}

/// Asks for the one that names the TVs which may install it. Samsung wants the account's address in it.
pub fn ask_distributor(key: &Private, mail: &str, tvs: &[String]) -> Option<String> {
    let names: Vec<(&str, &str)> = [("2.5.4.3", "TizenSDK")].into_iter().chain(PLACE.iter().rev().map(|p| (*p, ""))).chain([(MAIL, mail)]).collect();
    let uris: Vec<String> = std::iter::once("URN:tizen:packageid=".to_string()).chain(tvs.iter().map(|t| format!("{TV}{t}"))).collect();
    request(key, &names, &uris)
}

/// A question for a certificate (PKCS#10), as Samsung wants it.
fn request(key: &Private, names: &[(&str, &str)], uris: &[String]) -> Option<String> {
    let subject: Vec<u8> = names.iter().flat_map(|(id, value)| {
        let kind = match *id { COUNTRY => 0x13, MAIL => 0x16, _ => 0x0c };
        der(0x31, &[&seq(&[&oid(id), &der(kind, &[value.as_bytes()])])])
    }).collect();
    let more = if uris.is_empty() { vec![] } else {
        let all: Vec<u8> = uris.iter().flat_map(|u| der(0x86, &[u.as_bytes()])).collect();
        seq(&[&oid("1.2.840.113549.1.9.14"), &der(0x31, &[&seq(&[&seq(&[&oid("2.5.29.17"), &der(4, &[&seq(&[&all])])])])])])
    };
    let asked = seq(&[&[2, 1, 0], &seq(&[&subject]), &key.open_half()?, &der(0xa0, &[&more])]);
    let signed = key.signed(&RSA_PKCS1_SHA256, &asked)?;
    let all = seq(&[&asked, &seq(&[&oid("1.2.840.113549.1.1.11"), &[5, 0]]), &der(3, &[&[0], &signed])]);
    Some(format!("-----BEGIN CERTIFICATE REQUEST-----\n{}\n-----END CERTIFICATE REQUEST-----\n", lines(&base64(&all), 64)))
}

// --- reading ---

/// The next thing in there: its tag, all of it, what is inside, and the rest.
fn next(from: &[u8]) -> Option<(u8, &[u8], &[u8], &[u8])> {
    let (tag, first) = (*from.first()?, *from.get(1)? as usize);
    let (head, n) = match first {
        0..=0x7f => (2, first),
        0x81..=0x83 => {
            let more = first - 0x80;
            (2 + more, from.get(2..2 + more)?.iter().fold(0, |n, b| n << 8 | *b as usize))
        }
        _ => return None,
    };
    Some((tag, from.get(..head + n)?, &from[head..head + n], &from[head + n..]))
}

/// A time as certificates have it, in milliseconds since 1970.
fn time(tag: u8, text: &[u8]) -> Option<i64> {
    let text = std::str::from_utf8(text).ok()?;
    let full = match tag {
        0x17 => format!("{}{text}", if text.get(..2)?.parse::<u32>().ok()? < 50 { 20 } else { 19 }),
        0x18 => text.into(),
        _ => return None,
    };
    Some(chrono::NaiveDateTime::parse_from_str(&full, "%Y%m%d%H%M%SZ").ok()?.and_utc().timestamp_millis())
}

#[derive(Clone, PartialEq, Debug)]
pub struct Certificate {
    pub bytes: Vec<u8>,
    pub begins: i64,
    pub ends: i64,
    /// The TVs that it names.
    pub tvs: Vec<String>,
    /// The part that is signed, by what, and the signature.
    body: Vec<u8>,
    how: Vec<u8>,
    signature: Vec<u8>,
    subject: Vec<u8>,
    issuer: Vec<u8>,
    key: Vec<u8>,
}

const TV: &str = "URN:tizen:deviceid=";
const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
const END: &str = "-----END CERTIFICATE-----";

impl Certificate {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let (0x30, whole, all, _) = next(bytes)? else { return None };
        let (_, body, inside, rest) = next(all)?;
        let (_, _, how, rest) = next(rest)?;
        let (3, _, signature, _) = next(rest)? else { return None };
        // The version may be missing.
        let mut at = if inside.first() == Some(&0xa0) { next(inside)?.3 } else { inside };
        at = next(next(at)?.3)?.3;
        let (_, issuer, _, at) = next(at)?;
        let (_, _, times, at) = next(at)?;
        let (_, subject, _, at) = next(at)?;
        let (_, key, _, mut at) = next(at)?;
        let (from, _, begins, until) = next(times)?;
        let (to, _, ends, _) = next(until)?;
        let mut tvs = vec![];
        while let Some((tag, _, more, rest)) = next(at) {
            at = rest;
            if tag == 0xa3 {
                let mut each = next(more)?.2;
                while let Some((_, _, one, rest)) = next(each) {
                    each = rest;
                    tvs.extend(names(one).unwrap_or_default());
                }
            }
        }
        Some(Self {
            bytes: whole.into(), begins: time(from, begins)?, ends: time(to, ends)?, tvs, body: body.into(),
            how: next(how)?.1.into(), signature: signature.get(1..)?.into(), subject: subject.into(), issuer: issuer.into(), key: key.into(),
        })
    }

    /// All certificates in an answer or a file, whatever stands around them.
    pub fn all(bytes: &[u8]) -> Vec<Self> {
        let text = String::from_utf8_lossy(bytes);
        if !text.contains(BEGIN) {
            return Self::read(bytes).into_iter().collect();
        }
        text.split(BEGIN).skip(1).filter_map(|part| Self::read(&from_base64(part.split(END).next()?)?)).collect()
    }

    /// Whether this one was given by the other one.
    pub fn is_from(&self, other: &Certificate) -> bool {
        let of = |id: &str| oid(id) == self.how;
        let how: &dyn signature::VerificationAlgorithm = match () {
            _ if of("1.2.840.113549.1.1.11") => &signature::RSA_PKCS1_2048_8192_SHA256,
            _ if of("1.2.840.113549.1.1.12") => &signature::RSA_PKCS1_2048_8192_SHA384,
            _ if of("1.2.840.113549.1.1.13") => &signature::RSA_PKCS1_2048_8192_SHA512,
            _ => return false,
        };
        self != other && self.issuer == other.subject && UnparsedPublicKey::new(how, &other.key).verify(&self.body, &self.signature).is_ok()
    }

    pub fn is_for(&self, key: &Private) -> bool {
        key.open_half().is_some_and(|k| k == self.key)
    }

    /// Whether the holder of its key has signed this.
    #[cfg(test)]
    pub fn signed(&self, what: &[u8], signature: &[u8]) -> bool {
        UnparsedPublicKey::new(&signature::RSA_PKCS1_2048_8192_SHA512, &self.key).verify(what, signature).is_ok()
    }
}

/// The TVs in one of the parts that a certificate may have beside the usual ones.
fn names(part: &[u8]) -> Option<Vec<String>> {
    let (_, id, _, mut at) = next(part)?;
    if id != oid("2.5.29.17") {
        return None;
    }
    // Whether it is important may stand before it.
    if at.first() == Some(&1) {
        at = next(at)?.3;
    }
    let mut each = next(next(at)?.2)?.2;
    let mut out = vec![];
    while let Some((tag, _, name, rest)) = next(each) {
        each = rest;
        let name = String::from_utf8_lossy(name);
        if tag == 0x86 && name.get(..TV.len()).is_some_and(|n| n.eq_ignore_ascii_case(TV)) && name.len() > TV.len() {
            out.push(name[TV.len()..].to_string());
        }
    }
    Some(out)
}

/// A key with its certificate, and after that the certificates of who gave it, without the root.
pub struct Identity {
    pub key: Private,
    pub chain: Vec<Certificate>,
}

impl Identity {
    /// Nothing unless key and certificate belong together.
    pub fn read(text: &str) -> Option<Self> {
        let j: serde_json::Value = serde_json::from_str(text).ok()?;
        let key = Private::read(&from_base64(j["key"].as_str()?)?)?;
        let chain = j["chain"].as_array()?.iter().map(|c| Certificate::read(&from_base64(c.as_str()?)?)).collect::<Option<Vec<_>>>()?;
        chain.first()?.is_for(&key).then_some(Self { key, chain })
    }

    /// As every version writes it, in the saved file, the key file and the sync.
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({ "key": base64(self.key.bytes()), "chain": self.chain.iter().map(|c| base64(&c.bytes)).collect::<Vec<_>>() })
    }

    pub fn ends(&self) -> i64 {
        self.chain[0].ends
    }
    pub fn begins(&self) -> i64 {
        self.chain[0].begins
    }
}
