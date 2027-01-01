//! The app for Samsung TVs as a file (`.wgt`, which is a zip file), and its two signatures.
use super::certificates::{Identity, base64, lines};
use flate2::{Compression, Crc, read::DeflateDecoder, write::DeflateEncoder};
use std::io::{Read, Write};

pub const PACKAGE: &str = "iPanaTVapp";
pub const APP: &str = "iPanaTVapp.IPanaTV";
pub const AUTHOR: &str = "author-signature.xml";
pub const DISTRIBUTOR: &str = "signature1.xml";
/// Tells the TV app when the certificate ends, in seconds since 1970, so that it reminds of that by itself.
pub const NOTE: &str = "signed.json";
const MOST: usize = 200_000_000;

const DSIG: &str = "http://www.w3.org/2000/09/xmldsig#";
const SHA512: &str = "http://www.w3.org/2001/04/xmlenc#sha512";
const PROPERTIES: &str = "http://www.w3.org/2009/xmldsig-properties";
const WIDGETS: &str = "http://www.w3.org/ns/widgets-digsig#";

pub type Files = Vec<(String, Vec<u8>)>;

/// The files in a zip file, without its folders.
pub fn unzip(zip: &[u8]) -> Option<Files> {
    let n = |at: usize, len: usize| Some(zip.get(at..at + len)?.iter().rev().fold(0usize, |n, b| n << 8 | *b as usize));
    let end = zip.windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let (count, mut at, mut all) = (n(end + 10, 2)?, n(end + 16, 4)?, 0);
    let mut out = vec![];
    for _ in 0..count {
        if n(at, 4)? != 0x0201_4b50 {
            return None;
        }
        let (method, sum, packed, size) = (n(at + 10, 2)?, n(at + 16, 4)?, n(at + 20, 4)?, n(at + 24, 4)?);
        let (name, more, local) = (n(at + 28, 2)?, n(at + 30, 2)? + n(at + 32, 2)?, n(at + 42, 4)?);
        let path = String::from_utf8(zip.get(at + 46..at + 46 + name)?.to_vec()).ok()?;
        at += 46 + name + more;
        if path.ends_with('/') {
            continue;
        }
        all += size;
        if all > MOST {
            return None;
        }
        let start = local + 30 + n(local + 26, 2)? + n(local + 28, 2)?;
        let data = zip.get(start..start + packed)?;
        let mut file = vec![];
        match method {
            0 => file.extend(data),
            8 => drop(DeflateDecoder::new(data).take(size as u64 + 1).read_to_end(&mut file).ok()?),
            _ => return None,
        }
        if file.len() != size || crc(&file) as usize != sum {
            return None;
        }
        out.push((path, file));
    }
    Some(out)
}

fn crc(bytes: &[u8]) -> u32 {
    let mut c = Crc::new();
    c.update(bytes);
    c.sum()
}

pub fn zip(files: &[(String, Vec<u8>)]) -> Option<Vec<u8>> {
    let (mut out, mut list) = (vec![], vec![]);
    for (name, bytes) in files {
        let mut z = DeflateEncoder::new(vec![], Compression::default());
        z.write_all(bytes).ok()?;
        let packed = z.finish().ok()?;
        // Version, flags, deflated, and the first day that such files can have.
        let mut head = vec![20, 0, 0, 0, 8, 0, 0, 0, 0x21, 0];
        head.extend([crc(bytes), packed.len() as u32, bytes.len() as u32].iter().flat_map(|n| n.to_le_bytes()));
        head.extend((name.len() as u16).to_le_bytes());
        head.extend([0, 0]);
        list.extend(b"PK\x01\x02\x14\x00");
        list.extend(&head);
        list.extend([0; 10]);
        list.extend((out.len() as u32).to_le_bytes());
        list.extend(name.as_bytes());
        out.extend(b"PK\x03\x04");
        out.extend(&head);
        out.extend(name.as_bytes());
        out.extend(packed);
    }
    let (at, count) = (out.len() as u32, (files.len() as u16).to_le_bytes());
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([count, count].concat());
    out.extend([list.len() as u32, at].iter().flat_map(|n| n.to_le_bytes()));
    out.extend([0, 0]);
    Some(out)
}

/// The app for the TV without its old signatures.
#[derive(Debug)]
pub struct Package {
    pub files: Files,
    pub version: String,
    /// The oldest system that it runs on.
    pub needs: String,
}

impl Package {
    /// Only IPanaTV itself is taken, and only what can be signed without doubt. Says why not.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let mut files = unzip(bytes).ok_or("it is damaged")?;
        let old = |n: &str| n == AUTHOR || n.strip_prefix("signature").and_then(|n| n.strip_suffix(".xml")).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        files.retain(|(n, _)| !old(n));
        for (i, (name, _)) in files.iter().enumerate() {
            if files[..i].iter().any(|f| f.0 == *name) {
                return Err(format!("{name} is in it twice"));
            }
            // Names stand in the signature too. Other signs would have to be written in a way that TVs may read differently.
            let good = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
            if !name.split('/').all(good) || name.contains("..") {
                return Err(format!("the name \"{name}\" in it can't be signed"));
            }
        }
        let config = &files.iter().find(|f| f.0 == "config.xml").ok_or("it isn't an app for Samsung TVs")?.1;
        let (version, app) = about(config).ok_or("its config.xml can't be read")?;
        let [id, package, needs] = app;
        if id != APP || package != PACKAGE {
            return Err("it is another app".into());
        }
        Ok(Self { files, version, needs })
    }
}

/// The version, and the number, package and oldest system of the app.
fn about(config: &[u8]) -> Option<(String, [String; 3])> {
    use quick_xml::events::Event;
    let mut xml = quick_xml::Reader::from_reader(config);
    let (mut version, mut app, mut buffer) = (None, None, vec![]);
    loop {
        match xml.read_event_into(&mut buffer).ok()? {
            Event::Start(e) | Event::Empty(e) => {
                let get = |key: &str| e.try_get_attribute(key).ok().flatten().map(|a| a.value.trim().to_string()).unwrap_or_default();
                if version.is_none() {
                    version = Some(get("version"));
                }
                if e.local_name().as_ref() == "application" && app.is_none() {
                    app = Some([get("id"), get("package"), get("required_version")]);
                }
            }
            Event::DocType(_) => return None,
            Event::Eof => break,
            _ => {}
        }
        buffer.clear();
    }
    Some((version?, app?))
}

fn digest(bytes: &[u8]) -> String {
    let sum = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA512, bytes);
    format!("<DigestMethod Algorithm=\"{SHA512}\"></DigestMethod><DigestValue>{}</DigestValue>", base64(sum.as_ref()))
}

/// The part about the signature itself.
pub fn about_it(id: &str, role: &str) -> String {
    let one = |name: &str, what: String| format!("<SignatureProperty Id=\"{name}\" Target=\"#{id}\">{what}</SignatureProperty>");
    format!("<SignatureProperties xmlns:dsp=\"{PROPERTIES}\">{}{}{}</SignatureProperties>",
        one("profile", format!("<dsp:Profile URI=\"{WIDGETS}profile\"></dsp:Profile>")),
        one("role", format!("<dsp:Role URI=\"{WIDGETS}role-{role}\"></dsp:Role>")),
        one("identifier", "<dsp:Identifier></dsp:Identifier>".into()))
}

/// The form is W3C's "XML Digital Signatures for Widgets". A signature is only worth something if both sides write
/// the signed part of it in exactly the same way. So it is made in that canonical form right away: no spaces,
/// attributes in their order, no short tags. Names of files have "%2F" for "/", as Tizen's own tools write them.
pub fn signature(id: &str, role: &str, files: &[(String, Vec<u8>)], who: &Identity) -> Option<String> {
    let mut signed = String::from("<CanonicalizationMethod Algorithm=\"http://www.w3.org/2001/10/xml-exc-c14n#\"></CanonicalizationMethod>");
    signed += "<SignatureMethod Algorithm=\"http://www.w3.org/2001/04/xmldsig-more#rsa-sha512\"></SignatureMethod>";
    for (name, bytes) in files {
        signed += &format!("<Reference URI=\"{}\">{}</Reference>", name.replace('/', "%2F"), digest(bytes));
    }
    let about = about_it(id, role);
    signed += "<Reference URI=\"#prop\"><Transforms><Transform Algorithm=\"http://www.w3.org/2006/12/xml-c14n11\"></Transform></Transforms>";
    signed += &format!("{}</Reference>", digest(format!("<Object xmlns=\"{DSIG}\" Id=\"prop\">{about}</Object>").as_bytes()));
    // A part that stands alone names the namespace that the whole has at its top.
    let value = who.key.sign(format!("<SignedInfo xmlns=\"{DSIG}\">{signed}</SignedInfo>").as_bytes())?;
    let chain: String = who.chain.iter().map(|c| format!("<X509Certificate>\n{}\n</X509Certificate>", lines(&base64(&c.bytes), 76))).collect();
    Some(format!("<Signature xmlns=\"{DSIG}\" Id=\"{id}\"><SignedInfo>{signed}</SignedInfo><SignatureValue>{}</SignatureValue><KeyInfo><X509Data>{chain}</X509Data></KeyInfo><Object Id=\"prop\">{about}</Object></Signature>", base64(&value)))
}

/// Signs the app: first as its author, then as the one who hands it out, whose signature covers the author's too.
pub fn sign(app: &Package, author: &Identity, distributor: &Identity) -> Option<Vec<u8>> {
    let note = format!("{{\"until\":{}}}", distributor.ends() / 1000).into_bytes();
    let mut files: Files = app.files.iter().filter(|f| f.0 != NOTE).cloned().chain([(NOTE.to_string(), note)]).collect();
    let first = signature("AuthorSignature", "author", &files, author)?;
    files.insert(0, (AUTHOR.into(), first.into()));
    let second = signature("DistributorSignature", "distributor", &files, distributor)?;
    files.insert(1, (DISTRIBUTOR.into(), second.into()));
    zip(&files)
}
