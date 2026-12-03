//! Sealing small secrets (the device key) to the signed-in Windows user.
//!
//! On Windows this is DPAPI (`CryptProtectData`, current user, no UI): the
//! sealed bytes only open for the same user on the same machine, so a copy
//! of `%APPDATA%\GlassDeck` is useless elsewhere.
//!
//! Other systems are for development and tests only. They store the bytes
//! as they are, in a file only the owner can read. A sealed file carries its
//! kind in the first bytes, so a Windows deck never takes a plain file for a
//! sealed one, and the reverse.

use std::io;

const DPAPI: &[u8] = b"GDDPAPI1";
const PLAIN: &[u8] = b"GDPLAIN1";

/// Seals `plain` for the current user.
pub fn seal(plain: &[u8]) -> io::Result<Vec<u8>> {
    #[cfg(windows)]
    {
        Ok([DPAPI, &dpapi::protect(plain)?].concat())
    }
    #[cfg(not(windows))]
    {
        Ok([PLAIN, plain].concat())
    }
}

/// Opens what [`seal`] made, on the same machine and for the same user.
pub fn unseal(sealed: &[u8]) -> io::Result<Vec<u8>> {
    let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why.to_string());
    if let Some(body) = sealed.strip_prefix(DPAPI) {
        #[cfg(windows)]
        {
            return dpapi::unprotect(body);
        }
        #[cfg(not(windows))]
        {
            let _ = body;
            return Err(bad("This key was sealed by Windows and only opens there."));
        }
    }
    if let Some(body) = sealed.strip_prefix(PLAIN) {
        if cfg!(windows) {
            return Err(bad(
                "This key isn't sealed. A Windows deck only accepts a DPAPI-sealed key.",
            ));
        }
        return Ok(body.to_vec());
    }
    Err(bad("This isn't a GlassDeck key file."))
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod dpapi {
    //! The only `unsafe` in the deck: two documented Win32 calls.

    use std::io;
    use std::ptr;

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    /// Mixed into every seal, so a program that blindly unseals the user's
    /// DPAPI blobs doesn't get this one without knowing to ask for it.
    const ENTROPY: &[u8] = b"GlassDeck deck identity v1";

    fn blob(bytes: &[u8]) -> io::Result<CRYPT_INTEGER_BLOB> {
        let len = u32::try_from(bytes.len()).map_err(|_| io::Error::other("too large to seal"))?;
        Ok(CRYPT_INTEGER_BLOB {
            cbData: len,
            pbData: bytes.as_ptr().cast_mut(),
        })
    }

    /// Copies DPAPI's output and frees it.
    ///
    /// # Safety
    /// `out` must have been filled by a successful CryptProtectData/CryptUnprotectData.
    unsafe fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        // SAFETY: DPAPI allocated `cbData` bytes at `pbData` with LocalAlloc.
        let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
        // SAFETY: the buffer came from LocalAlloc and is freed exactly once.
        unsafe { LocalFree(out.pbData.cast()) };
        v
    }

    pub fn protect(plain: &[u8]) -> io::Result<Vec<u8>> {
        let input = blob(plain)?;
        let entropy = blob(ENTROPY)?;
        let mut out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };
        // SAFETY: every pointer is valid for the call; DPAPI only reads `input` and `entropy`.
        let ok = unsafe {
            CryptProtectData(
                &input,
                ptr::null(),
                &entropy,
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the call succeeded.
        Ok(unsafe { take(out) })
    }

    pub fn unprotect(sealed: &[u8]) -> io::Result<Vec<u8>> {
        let input = blob(sealed)?;
        let entropy = blob(ENTROPY)?;
        let mut out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };
        // SAFETY: as in `protect`.
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                &entropy,
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(io::Error::other(format!(
                "Windows couldn't open the deck's key ({}). Was it made by another user or on another PC?",
                io::Error::last_os_error()
            )));
        }
        // SAFETY: the call succeeded.
        Ok(unsafe { take(out) })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn round_trips() {
        let s = seal(b"secret").unwrap();
        assert_ne!(&s[..], b"secret");
        assert_eq!(unseal(&s).unwrap(), b"secret");
    }

    #[test]
    fn refuses_files_it_did_not_make() {
        assert!(unseal(b"-----BEGIN PRIVATE KEY-----").is_err());
        assert!(unseal(b"").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn windows_really_encrypts_and_refuses_plain_files() {
        let s = seal(b"secret-secret-secret").unwrap();
        assert!(s.starts_with(DPAPI));
        assert!(!s.windows(6).any(|w| w == b"secret"));
        assert!(unseal(&[PLAIN, b"x"].concat()).is_err());
        let mut tampered = s.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(unseal(&tampered).is_err());
    }
}
