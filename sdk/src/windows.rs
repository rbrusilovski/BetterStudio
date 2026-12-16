//! Windows user identity: the current user's SID, which names the daemon's default pipe
//! (decision 0006 rule 2), and the user SID of the process serving a named pipe, which clients
//! check before they send anything (decision 0006 rule 3).
//!
//! The SDK client and the daemon (`betterstudio-core`, which depends on this crate on Windows
//! only) both use these functions, so the code lives once, here. Together with
//! `core/src/channel/windows.rs`, this is the only file in the workspace with `unsafe` code; each
//! block says why it is sound.

use std::io;
use std::os::windows::io::{AsHandle, AsRawHandle};
use std::ptr;

use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation,
};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, PSID, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Stops this process's standard input, output and error handles from being inherited by the
/// processes it starts from now on.
///
/// Windows hands every inheritable handle of a process to each process it starts with
/// `CreateProcess`, which `std::process::Command` calls with inheritance on. A process whose
/// standard output is a pipe from its parent holds that pipe's write end as an inheritable
/// handle, so a long-lived child it starts, such as an auto-started daemon (decision 0008
/// rule 7), would keep the pipe open after this process exits, and the parent reading it, such
/// as an MCP client, would never see it close. The handles the child should have (`Stdio::null`,
/// a log file) are passed separately, so they still reach it. Best effort: a handle that isn't
/// there or can't be changed is left as it is.
pub fn stop_standard_handles_inheriting() {
    let handles = [
        io::stdin().as_raw_handle(),
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ];
    for handle in handles {
        if handle.is_null() {
            continue;
        }
        // SAFETY: SetHandleInformation takes a handle value and two flags and changes only that
        // handle's inheritance flag; a handle that isn't valid makes it fail, which is ignored.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
    }
}

/// The current user's SID in string form, such as `S-1-5-21-…`, read from this process's token.
pub fn current_user_sid() -> io::Result<String> {
    // SAFETY: GetCurrentProcess returns a pseudo-handle for this process that needs no closing.
    process_token_user_sid(unsafe { GetCurrentProcess() })
}

/// The user SID of the process serving the named pipe whose client end is `pipe`, read from
/// that process's token (decision 0006 rule 3).
///
/// The server's process ID comes from `GetNamedPipeServerProcessId`. The process is opened with
/// `PROCESS_QUERY_LIMITED_INFORMATION` and then the ID is read again: while the process handle
/// is open its ID can't be reused, so if the ID is unchanged the opened process is the pipe's
/// server, not a newer process that took a freed ID. An error means the server couldn't be
/// identified; a caller checking the server treats that as a refusal, since a process of its
/// own user can always be opened this way.
pub fn pipe_server_user_sid(pipe: &impl AsHandle) -> io::Result<String> {
    let pipe = pipe.as_handle().as_raw_handle();
    let pid = pipe_server_process_id(pipe)?;
    // SAFETY: OpenProcess takes plain values; a non-null result is a handle closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return Err(io::Error::last_os_error());
    }
    let sid = pipe_server_process_id(pipe).and_then(|again| {
        if again != pid {
            return Err(io::Error::other(
                "the pipe's server process changed while it was checked",
            ));
        }
        process_token_user_sid(process)
    });
    // SAFETY: `process` is the open handle OpenProcess gave us, closed exactly once.
    unsafe { CloseHandle(process) };
    sid
}

/// The process ID of the server end of the pipe whose client end is `pipe`.
fn pipe_server_process_id(pipe: HANDLE) -> io::Result<u32> {
    let mut pid = 0u32;
    // SAFETY: `pipe` is borrowed from a live handle for this call; `pid` is a valid place for
    // the result.
    if unsafe { GetNamedPipeServerProcessId(pipe, &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(pid)
}

/// The user SID of the process `process`, a handle opened with at least
/// `PROCESS_QUERY_LIMITED_INFORMATION`.
fn process_token_user_sid(process: HANDLE) -> io::Result<String> {
    let mut token: HANDLE = ptr::null_mut();
    // SAFETY: `process` is an open process handle for this call; `token` is a valid place for
    // the new handle, which is closed below.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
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

    use tokio::net::windows::named_pipe::{ClientOptions, ServerOptions};

    #[tokio::test]
    async fn a_pipe_served_by_this_process_has_this_users_sid() {
        let name = format!(r"\\.\pipe\betterstudio-sdk-test-{}", std::process::id());
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&name)
            .unwrap();
        let client = ClientOptions::new().open(&name).unwrap();
        assert_eq!(
            pipe_server_user_sid(&client).unwrap(),
            current_user_sid().unwrap()
        );
        drop(server);
    }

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
