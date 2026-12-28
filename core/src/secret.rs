//! Encryption for everything the app stores: AES-256-GCM with a random key. The system protects that
//! key, so that a copy of the files is of no use elsewhere: Windows by the user's account (DPAPI),
//! Android by its Keystore, through `protect_with`.
use crate::store;
use std::path::Path;
use std::sync::OnceLock;
use system::{aes, protect, random, unprotect};

pub use system::sha256;
#[cfg(not(windows))]
pub use system::{Keeper, protect_with};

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

pub fn seal(folder: &Path, data: &[u8]) -> Option<Vec<u8>> {
    let (nonce, mut tag) = (random::<12>(), [0; 16]);
    let body = aes(key(folder)?, &nonce, &mut tag, data, true)?;
    Some([MARK, &nonce, &tag, &body].concat())
}

/// None if the data is damaged, was changed, or belongs to another account.
pub fn open(folder: &Path, data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < HEAD || !data.starts_with(MARK) {
        return None;
    }
    let nonce = data[MARK.len()..MARK.len() + 12].try_into().ok()?;
    let mut tag = data[MARK.len() + 12..HEAD].try_into().ok()?;
    aes(key(folder)?, &nonce, &mut tag, &data[HEAD..], false)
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

    /// In hexadecimal.
    pub fn sha256(data: &[u8]) -> Option<String> {
        Some(Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect())
    }
}
