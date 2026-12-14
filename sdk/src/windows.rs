//! Windows user identity: the current user's SID, which names the daemon's default pipe
//! (decision 0006 rule 2).
//!
//! The SDK client and the daemon (`betterstudio-core`, which depends on this crate on Windows
//! only) both use these functions, so the code lives once, here. Together with
//! `core/src/channel/windows.rs`, this is the only file in the workspace with `unsafe` code; each
//! block says why it is sound.

use std::io;
use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, PSID, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// The current user's SID in string form, such as `S-1-5-21-…`, read from this process's token.
pub fn current_user_sid() -> io::Result<String> {
    let mut token: HANDLE = ptr::null_mut();
    // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no closing; `token` is a valid
    // place for the new handle, which is closed below.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let sid = token_user_sid(token);
    // SAFETY: `token` is the open handle OpenProcessToken gave us, closed exactly once.
    unsafe { CloseHandle(token) };
    sid
}

/// Reads the user SID out of a token handle opened with `TOKEN_QUERY`, as a string.
fn token_user_sid(token: HANDLE) -> io::Result<String> {
    let mut needed = 0u32;
    // SAFETY: a null buffer of length 0 asks only for the size needed, written to `needed`.
    unsafe { GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut needed) };
    if needed == 0 {
        return Err(io::Error::last_os_error());
    }
    // A u64 buffer so the TOKEN_USER at its start is aligned.
    let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
    // SAFETY: `buffer` holds at least `needed` bytes, as passed, and stays alive while read.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call succeeded, so the buffer starts with an initialised, aligned TOKEN_USER
    // whose SID points into the same buffer, which outlives this use.
    let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    // SAFETY: `sid` points into `buffer`, which is alive and unchanged for this call.
    unsafe { sid_to_string(sid) }
}

/// A SID as a string, such as `S-1-5-21-…`.
///
/// # Safety
///
/// `sid` must point to a valid SID that stays alive and unchanged for the length of the call.
pub unsafe fn sid_to_string(sid: PSID) -> io::Result<String> {
    let mut text: *mut u16 = ptr::null_mut();
    // SAFETY: the caller promises `sid` is a valid SID for this call; on success `text` points
    // to a NUL-terminated string that LocalAlloc made, freed below.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `text` is NUL-terminated, so every unit up to the NUL can be read.
    let units = unsafe {
        let mut len = 0;
        while *text.add(len) != 0 {
            len += 1;
        }
        std::slice::from_raw_parts(text, len)
    };
    let string = String::from_utf16_lossy(units);
    // SAFETY: `text` came from LocalAlloc inside ConvertSidToStringSidW and is freed once.
    unsafe { LocalFree(text.cast()) };
    Ok(string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_user_sid_is_a_sid_string() {
        let sid = current_user_sid().unwrap();
        assert!(sid.starts_with("S-1-"), "{sid}");
        assert!(
            sid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "{sid}"
        );
    }
}
