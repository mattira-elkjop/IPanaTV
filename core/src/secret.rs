//! Encryption for everything the app stores: AES-256-GCM with a random key. The system protects that
//! key, so that a copy of the files is of no use elsewhere: Windows by the user's account (DPAPI),
//! Android by its Keystore, through `protect_with`.
use crate::store;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use system::{aes, protect, random, unprotect};

pub use system::{sha256, stretch};
#[cfg(not(windows))]
pub use system::{Keeper, protect_with};
#[cfg(windows)]
pub use system::signed;

const MARK: &[u8] = b"IPana";
const HEAD: usize = MARK.len() + 12 + 16;

/// Why a protected key did not open.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Closed {
    /// It is damaged, or belongs to someone else. It will never open.
    ForGood,
    /// The system can't open it at the moment.
    ForNow,
}

/// The key, created on first use.
fn key(folder: &Path) -> Option<&'static [u8]> {
    static KEY: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    KEY.get_or_init(|| load_key(folder)).as_deref()
}

/// False while the key can't be read. Nothing stored can be judged or saved then.
pub fn ready(folder: &Path) -> bool {
    key(folder).is_some()
}

/// Without the key everything stored is lost, so there are two copies, and a new one is only made
/// when there is none or when neither can ever be opened here.
pub fn load_key(folder: &Path) -> Option<Vec<u8>> {
    let (file, copy) = (folder.join("key.dat"), folder.join("key.copy"));
    let mut locked = false;
    for f in [&file, &copy] {
        match store::read(f) {
            Ok(sealed) => match unprotect(&sealed) {
                Ok(k) if k.len() == 32 => {
                    for other in [&file, &copy] {
                        if other != f && std::fs::read(other).ok().as_ref() != Some(&sealed) {
                            let _ = store::write(other, &sealed);
                        }
                    }
                    return Some(k);
                }
                Ok(_) | Err(Closed::ForGood) => {}
                Err(Closed::ForNow) => locked = true,
            },
            Err(e) => locked |= e.kind() != std::io::ErrorKind::NotFound,
        }
    }
    if locked {
        // It may well be good: better to save nothing now than to replace it.
        return None;
    }
    if file.exists() {
        let _ = std::fs::rename(&file, folder.join("key.damaged"));
    }
    let new = random::<32>().to_vec();
    let sealed = protect(&new)?;
    store::write(&file, &sealed).ok()?;
    let _ = store::write(&copy, &sealed);
    Some(new)
}

/// A short name for something, from which nobody can tell what it is.
pub fn name_of(data: &[u8]) -> Option<String> {
    system::sha256(data).map(|s| s[..16].to_string())
}

pub fn seal(folder: &Path, data: &[u8]) -> Option<Vec<u8>> {
    seal_by(key(folder)?, data)
}

/// For what is large and can be fetched again, such as the guide. As safe as `seal`, and several times faster
/// on a TV whose processor has nothing of its own for AES, or whose web engine doesn't hand it on.
#[cfg(not(windows))]
pub fn seal_large(folder: &Path, data: &[u8]) -> Option<Vec<u8>> {
    let nonce = random::<12>();
    Some([LARGE, &nonce, &system::chacha(&large_key(folder)?, &nonce, data, true)?].concat())
}

#[cfg(windows)]
pub use seal as seal_large;

#[cfg(not(windows))]
const LARGE: &[u8] = b"IPanL";

/// A key of its own, made from the other one, because no key should serve two ways of encryption.
#[cfg(not(windows))]
fn large_key(folder: &Path) -> Option<[u8; 32]> {
    static KEY: OnceLock<Option<[u8; 32]>> = OnceLock::new();
    *KEY.get_or_init(|| stretch(key(folder)?, b"for large files", 1))
}

/// None if the data is damaged, was changed, or belongs to another account.
pub fn open(folder: &Path, data: &[u8]) -> Option<Vec<u8>> {
    #[cfg(not(windows))]
    if let Some((nonce, body)) = data.strip_prefix(LARGE).and_then(|d| d.split_first_chunk::<12>()) {
        return system::chacha(&large_key(folder)?, nonce, body, false);
    }
    open_by(key(folder)?, data)
}

/// The same with a key of 32 bytes that somebody else keeps.
pub fn seal_by(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let (nonce, mut tag) = (random::<12>(), [0; 16]);
    let body = aes(key, &nonce, &mut tag, data, true)?;
    Some([MARK, &nonce, &tag, &body].concat())
}

pub fn open_by(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < HEAD || !data.starts_with(MARK) {
        return None;
    }
    let nonce = data[MARK.len()..MARK.len() + 12].try_into().ok()?;
    let mut tag = data[MARK.len() + 12..HEAD].try_into().ok()?;
    aes(key, &nonce, &mut tag, &data[HEAD..], false)
}

const SHARED: &[u8] = b"IPanaTV backup 1\n";
/// How often a password is worked through before it is a key, which makes guessing slow.
const ROUNDS: u32 = 600_000;

static SALT: OnceLock<[u8; 16]> = OnceLock::new();

/// A key that was made from a password: its salt, how often it was worked through, and the key itself.
pub type Made = ([u8; 16], u32, [u8; 32]);
type Known = Vec<(String, Made)>;
static KNOWN: Mutex<Known> = Mutex::new(Vec::new());

/// The keys that were made from this password so far. They are as secret as the password.
pub fn made_from(password: &str) -> Vec<Made> {
    KNOWN.lock().map_or(vec![], |k| k.iter().filter(|k| k.0 == password).map(|k| k.1).collect())
}

/// Takes in a key that was made before, or by the system, which saves the slow part.
pub fn know(password: &str, made: Made) {
    if let Ok(mut known) = KNOWN.lock()
        && !known.iter().any(|k| k.0 == password && (k.1.0, k.1.1) == (made.0, made.1))
    {
        known.truncate(7);
        known.insert(0, (password.into(), made));
    }
}

/// What a key has to be made from before this file can be opened: the salt, and how often. None if the key is
/// known already, or if it is no such file.
pub fn needs(password: &str, sealed: &[u8]) -> Option<([u8; 16], u32)> {
    let rest = sealed.strip_prefix(SHARED)?;
    let (salt, rounds) = (rest.get(..16)?.try_into().ok()?, u32::from_le_bytes(rest.get(16..20)?.try_into().ok()?));
    ((1..=10_000_000).contains(&rounds) && !made_from(password).iter().any(|m| (m.0, m.1) == (salt, rounds))).then_some((salt, rounds))
}

/// What this device's files are encrypted with, from the last time on. It is only taken up before the first.
pub fn keep_salt(before: Option<[u8; 16]>) -> [u8; 16] {
    *SALT.get_or_init(|| before.unwrap_or_else(random::<16>))
}

/// Encrypts with a password instead of this device's key, for a file that other devices open too.
pub fn seal_with(password: &str, data: &[u8]) -> Option<Vec<u8>> {
    seal_as(SHARED, password, data)
}

/// The same for another kind of file, which its first bytes tell.
pub fn seal_as(mark: &[u8], password: &str, data: &[u8]) -> Option<Vec<u8>> {
    // The same salt for as long as the app runs, so that the slow part is done once.
    let salt = SALT.get_or_init(random::<16>);
    let (nonce, mut tag) = (random::<12>(), [0; 16]);
    let body = aes(&slow_key(password, salt, ROUNDS)?, &nonce, &mut tag, data, true)?;
    Some([mark, salt, &ROUNDS.to_le_bytes(), &nonce, &tag, &body].concat())
}

/// Whether this is a file of `seal_with` at all.
pub fn is_shared(data: &[u8]) -> bool {
    data.len() >= SHARED.len() + 48 && data.starts_with(SHARED)
}

/// None if the password is another one, or the data is damaged.
pub fn open_with(password: &str, data: &[u8]) -> Option<Vec<u8>> {
    open_as(SHARED, password, data)
}

pub fn open_as(mark: &[u8], password: &str, data: &[u8]) -> Option<Vec<u8>> {
    let data = data.strip_prefix(mark).filter(|d| d.len() >= 48)?;
    let (salt, rest) = data.split_at(16);
    let (rounds, rest) = rest.split_at(4);
    let (nonce, rest) = rest.split_at(12);
    let (tag, body) = rest.split_at(16);
    // A file made to keep the app busy for hours is refused.
    let rounds = Some(u32::from_le_bytes(rounds.try_into().ok()?)).filter(|r| (1..=10_000_000).contains(r))?;
    aes(&slow_key(password, salt.try_into().ok()?, rounds)?, nonce.try_into().ok()?, &mut tag.try_into().ok()?, body, false)
}

/// The key of a password. The last few are remembered while the app runs.
fn slow_key(password: &str, salt: &[u8; 16], rounds: u32) -> Option<[u8; 32]> {
    if let Some(k) = KNOWN.lock().ok()?.iter().find(|k| k.0 == password && (k.1.0, k.1.1) == (*salt, rounds)) {
        return Some(k.1.2);
    }
    let key = stretch(password.as_bytes(), salt, rounds)?;
    know(password, (*salt, rounds, key));
    Some(key)
}

/// A code such as a PIN, as it is saved. It can be compared, but not read back.
pub fn hide_code(code: &str) -> Option<String> {
    let salt = random::<16>();
    Some(format!("{}{}", hex(&salt), hex(&stretch(code.as_bytes(), &salt, 50_000)?)))
}

pub fn is_code(code: &str, hidden: &str) -> bool {
    let salt: Option<Vec<u8>> = (0..16).map(|n| u8::from_str_radix(hidden.get(n * 2..n * 2 + 2)?, 16).ok()).collect();
    let Some(salt) = salt.and_then(|s| <[u8; 16]>::try_from(s).ok()) else { return false };
    stretch(code.as_bytes(), &salt, 50_000).is_some_and(|k| hidden[32..] == hex(&k))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The large word list of the Electronic Frontier Foundation (CC BY 3.0 US), without the few that have a hyphen.
static WORDS: &str = include_str!("words.txt");

/// A password that can be remembered and typed, but not guessed: four words out of 7,772.
pub fn phrase() -> String {
    let all: Vec<&str> = WORDS.split(' ').collect();
    // What is left over at the end would make some words likelier than others.
    let fair = u16::MAX as usize / all.len() * all.len();
    let word = || loop {
        let n = u16::from_le_bytes(random::<2>()) as usize;
        if n < fair {
            return all[n % all.len()];
        }
    };
    [word(), word(), word(), word()].join(" ")
}

/// A word that nobody can guess.
pub fn word() -> String {
    random::<16>().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(windows)]
mod system {
    use super::Closed;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::*;

    pub fn random<const N: usize>() -> [u8; N] {
        let mut out = [0; N];
        let status = unsafe { BCryptGenRandom(null_mut(), out.as_mut_ptr(), N as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
        assert!(status == 0, "Windows could not provide random numbers");
        out
    }

    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        dpapi(data, true)
    }

    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, Closed> {
        dpapi(data, false).ok_or(Closed::ForGood)
    }

    fn dpapi(data: &[u8], protect: bool) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
        unsafe {
            let ok = if protect {
                CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            } else {
                CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            };
            if ok == 0 {
                return None;
            }
            let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData as _);
            Some(bytes)
        }
    }

    /// PBKDF2 with HMAC-SHA-256.
    pub fn stretch(password: &[u8], salt: &[u8], rounds: u32) -> Option<[u8; 32]> {
        let mut out = [0u8; 32];
        let status = unsafe {
            BCryptDeriveKeyPBKDF2(BCRYPT_HMAC_SHA256_ALG_HANDLE, password.as_ptr(), password.len() as u32, salt.as_ptr(), salt.len() as u32, rounds as u64, out.as_mut_ptr(), 32, 0)
        };
        (status == 0).then_some(out)
    }

    pub fn aes(key: &[u8], nonce: &[u8; 12], tag: &mut [u8; 16], data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
        let size = u32::try_from(data.len()).ok()?;
        let mut out = vec![0u8; data.len()];
        unsafe {
            let mut handle = null_mut();
            if BCryptGenerateSymmetricKey(BCRYPT_AES_GCM_ALG_HANDLE, &mut handle, null_mut(), 0, key.as_ptr(), key.len() as u32, 0) != 0 {
                return None;
            }
            let mut info: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO = std::mem::zeroed();
            info.cbSize = size_of_val(&info) as u32;
            info.dwInfoVersion = 1;
            (info.pbNonce, info.cbNonce) = (nonce.as_ptr() as _, 12);
            (info.pbTag, info.cbTag) = (tag.as_mut_ptr(), 16);
            let mut done = 0;
            let run = if encrypt { BCryptEncrypt } else { BCryptDecrypt };
            let status = run(handle, data.as_ptr(), size, &info as *const _ as _, null_mut(), 0, out.as_mut_ptr(), size, &mut done, 0);
            BCryptDestroyKey(handle);
            (status == 0).then_some(out)
        }
    }

    /// Whether the owner of this key (`modulus`, with the usual exponent) has signed the data: RSA with SHA-256,
    /// PKCS #1 v1.5.
    pub fn signed(modulus: &[u8], data: &[u8], signature: &[u8]) -> bool {
        const EXPONENT: [u8; 3] = [1, 0, 1];
        let head = BCRYPT_RSAKEY_BLOB { Magic: BCRYPT_RSAPUBLIC_MAGIC, BitLength: modulus.len() as u32 * 8, cbPublicExp: 3, cbModulus: modulus.len() as u32, cbPrime1: 0, cbPrime2: 0 };
        let head = unsafe { std::slice::from_raw_parts(&head as *const _ as *const u8, size_of_val(&head)) };
        let blob = [head, &EXPONENT, modulus].concat();
        let (mut hash, Ok(size)) = ([0u8; 32], u32::try_from(data.len())) else { return false };
        unsafe {
            if BCryptHash(BCRYPT_SHA256_ALG_HANDLE, null(), 0, data.as_ptr(), size, hash.as_mut_ptr(), 32) != 0 {
                return false;
            }
            let mut key = null_mut();
            if BCryptImportKeyPair(BCRYPT_RSA_ALG_HANDLE, null_mut(), BCRYPT_RSAPUBLIC_BLOB, &mut key, blob.as_ptr(), blob.len() as u32, 0) != 0 {
                return false;
            }
            let padding = BCRYPT_PKCS1_PADDING_INFO { pszAlgId: BCRYPT_SHA256_ALGORITHM };
            let status = BCryptVerifySignature(key, &padding as *const _ as _, hash.as_ptr(), 32, signature.as_ptr(), signature.len() as u32, BCRYPT_PAD_PKCS1);
            BCryptDestroyKey(key);
            status == 0
        }
    }

    /// In hexadecimal.
    pub fn sha256(data: &[u8]) -> Option<String> {
        let mut out = [0u8; 32];
        let size = u32::try_from(data.len()).ok()?;
        let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, null(), 0, data.as_ptr(), size, out.as_mut_ptr(), 32) };
        (status == 0).then(|| out.iter().map(|b| format!("{b:02x}")).collect())
    }
}

#[cfg(not(windows))]
mod system {
    use super::Closed;
    use aes_gcm::{AeadInPlace, Aes256Gcm, KeyInit};
    use sha2::{Digest, Sha256};
    use std::sync::OnceLock;

    /// The system's own safe for the key.
    pub trait Keeper: Send + Sync {
        fn protect(&self, key: &[u8]) -> Option<Vec<u8>>;
        /// Say `ForGood` only when it is certain: the key is replaced then, and with it goes
        /// everything that was saved.
        fn unprotect(&self, sealed: &[u8]) -> Result<Vec<u8>, Closed>;
    }

    static KEEPER: OnceLock<Box<dyn Keeper>> = OnceLock::new();

    /// Call it before anything is read. Without a keeper nothing is saved, rather than unprotected.
    pub fn protect_with(keeper: Box<dyn Keeper>) {
        let _ = KEEPER.set(keeper);
    }

    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        KEEPER.get()?.protect(data)
    }

    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, Closed> {
        KEEPER.get().ok_or(Closed::ForNow)?.unprotect(data)
    }

    pub fn random<const N: usize>() -> [u8; N] {
        let mut out = [0; N];
        getrandom::fill(&mut out).expect("the system could not provide random numbers");
        out
    }

    /// PBKDF2 with HMAC-SHA-256.
    pub fn stretch(password: &[u8], salt: &[u8], rounds: u32) -> Option<[u8; 32]> {
        let mut block = [0u8; 64];
        if password.len() > 64 {
            block[..32].copy_from_slice(&Sha256::digest(password));
        } else {
            block[..password.len()].copy_from_slice(password);
        }
        // Both halves begin the same way every time, so that part is done once.
        let [inner, outer] = [0x36, 0x5c].map(|pad| Sha256::new().chain_update(block.map(|b| b ^ pad)));
        let sign = |parts: &[&[u8]]| -> [u8; 32] {
            let first = parts.iter().fold(inner.clone(), |h, p| h.chain_update(p)).finalize();
            outer.clone().chain_update(first).finalize().into()
        };
        let mut last = sign(&[salt, &1u32.to_be_bytes()]);
        let mut out = last;
        for _ in 1..rounds {
            last = sign(&[&last]);
            out.iter_mut().zip(last).for_each(|(o, l)| *o ^= l);
        }
        Some(out)
    }

    pub fn aes(key: &[u8], nonce: &[u8; 12], tag: &mut [u8; 16], data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
        let cipher = Aes256Gcm::new_from_slice(key).ok()?;
        let mut out = data.to_vec();
        if encrypt {
            *tag = cipher.encrypt_in_place_detached(nonce.into(), &[], &mut out).ok()?.into();
        } else {
            cipher.decrypt_in_place_detached(nonce.into(), &[], &mut out, (&*tag).into()).ok()?;
        }
        Some(out)
    }

    /// ChaCha20-Poly1305, with the tag behind the text.
    pub fn chacha(key: &[u8; 32], nonce: &[u8; 12], data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
        use chacha20poly1305::{ChaCha20Poly1305, aead::Aead};
        let cipher = ChaCha20Poly1305::new(key.into());
        if encrypt { cipher.encrypt(nonce.into(), data) } else { cipher.decrypt(nonce.into(), data) }.ok()
    }

    /// In hexadecimal.
    pub fn sha256(data: &[u8]) -> Option<String> {
        Some(Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect())
    }
}
