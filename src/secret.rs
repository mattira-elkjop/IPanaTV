//! Encryption for everything the app stores. AES-256-GCM from Windows itself, with a random key that
//! Windows protects (DPAPI) so that only this Windows account on this computer can use it.
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::*;

const MARK: &[u8] = b"IPana";
const HEAD: usize = MARK.len() + 12 + 16;

fn random<const N: usize>() -> [u8; N] {
    let mut out = [0; N];
    let status = unsafe { BCryptGenRandom(null_mut(), out.as_mut_ptr(), N as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    assert!(status == 0, "Windows could not provide random numbers");
    out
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

/// The key, created on first use.
fn key(folder: &Path) -> Option<&'static [u8]> {
    static KEY: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    KEY.get_or_init(|| {
        let file = folder.join("key.dat");
        if let Some(k) = std::fs::read(&file).ok().and_then(|b| dpapi(&b, false)).filter(|k| k.len() == 32) {
            return Some(k);
        }
        // An unusable key comes from another account or computer: nothing here could be read with it anyway.
        let new = random::<32>().to_vec();
        std::fs::create_dir_all(folder).ok()?;
        std::fs::write(&file, dpapi(&new, true)?).ok()?;
        Some(new)
    })
    .as_deref()
}

fn aes(key: &[u8], nonce: &[u8; 12], tag: &mut [u8; 16], data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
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
