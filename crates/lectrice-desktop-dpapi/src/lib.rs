//! A small secret wrapped with Windows DPAPI (`CryptProtectData`, user scope): only the same Windows user on the same
//! machine can unwrap it, so a copy of the file (a backup, another account, the disk read from another system) is
//! useless. A program already running as the user can still unwrap it; that isn't what this defends against.
//!
//! This is the only crate in the workspace with `unsafe` (the others forbid it). It is two Win32 calls; keep it that
//! small. On other systems the crate is empty.
#![cfg(windows)]

use std::io;
use std::ptr;

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};

/// The secrets this is for are keys of a few dozen bytes; anything bigger is refused before Windows is asked.
pub const MAX_BYTES: usize = 64 * 1024;

/// Wraps `plain` for the signed-in user. `purpose` is mixed in, so a blob made for one purpose doesn't unwrap as
/// another.
pub fn protect(plain: &[u8], purpose: &[u8]) -> io::Result<Vec<u8>> {
    transform(plain, purpose, Direction::Protect)
}

/// Unwraps what [`protect`] made with the same `purpose`, as the same user on the same machine.
pub fn unprotect(wrapped: &[u8], purpose: &[u8]) -> io::Result<Vec<u8>> {
    transform(wrapped, purpose, Direction::Unprotect)
}

#[derive(Clone, Copy)]
enum Direction {
    Protect,
    Unprotect,
}

fn blob(bytes: &[u8]) -> io::Result<CRYPT_INTEGER_BLOB> {
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "too large for DPAPI here"));
    }
    // The length fits: it is at most MAX_BYTES. Windows only reads through the pointer (the input parameters are
    // `const` in the API; the struct's field type is `*mut` for every use of it).
    Ok(CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() })
}

fn transform(input: &[u8], purpose: &[u8], direction: Direction) -> io::Result<Vec<u8>> {
    let input_blob = blob(input)?;
    let purpose_blob = blob(purpose)?;
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: ptr::null_mut() };
    let succeeded = match direction {
        // SAFETY: `input_blob` and `purpose_blob` point at `input` and `purpose`, which outlive the call and are only
        // read; `output` is a valid place for the result; the other pointers may be null by the API's contract
        // (no description, nothing reserved, no prompt), and UI_FORBIDDEN means no window is ever shown.
        Direction::Protect => unsafe {
            CryptProtectData(&input_blob, ptr::null(), &purpose_blob, ptr::null(), ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        },
        // SAFETY: as above; the description out-pointer may be null (the description isn't wanted).
        Direction::Unprotect => unsafe {
            CryptUnprotectData(&input_blob, ptr::null_mut(), &purpose_blob, ptr::null(), ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        },
    };
    if succeeded == 0 {
        return Err(io::Error::last_os_error());
    }
    if output.pbData.is_null() {
        return Err(io::Error::other("DPAPI gave no data"));
    }
    let length = output.cbData as usize;
    let copied = if length <= MAX_BYTES {
        // SAFETY: on success Windows allocated `cbData` bytes at `pbData` (non-null, checked above) and they stay
        // valid until `LocalFree` below; they are copied out here and not used afterwards.
        Ok(unsafe { std::slice::from_raw_parts(output.pbData, length) }.to_vec())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidData, "DPAPI gave more data than expected"))
    };
    // SAFETY: `pbData` was allocated by the call above with `LocalAlloc` (the API's contract) and is freed exactly
    // once, after the last use.
    unsafe { LocalFree(output.pbData.cast()) };
    copied
}

#[cfg(test)]
mod tests {
    use super::*;

    const PURPOSE: &[u8] = b"lectrice test";

    #[test]
    fn a_secret_round_trips_and_isnt_stored_as_it_is() {
        let secret = [7u8; 32];

        let wrapped = protect(&secret, PURPOSE).unwrap();

        assert!(wrapped.len() > secret.len());
        assert!(!wrapped.windows(secret.len()).any(|window| window == secret));
        assert_eq!(unprotect(&wrapped, PURPOSE).unwrap(), secret);
    }

    #[test]
    fn another_purpose_or_a_changed_blob_doesnt_unwrap() {
        let mut wrapped = protect(&[7u8; 32], PURPOSE).unwrap();

        assert!(unprotect(&wrapped, b"another purpose").is_err());
        let last = wrapped.len() - 1;
        wrapped[last] ^= 1;
        assert!(unprotect(&wrapped, PURPOSE).is_err());
        assert!(unprotect(b"not a blob", PURPOSE).is_err());
    }

    #[test]
    fn oversized_input_is_refused() {
        assert!(protect(&vec![0u8; MAX_BYTES + 1], PURPOSE).is_err());
    }
}
