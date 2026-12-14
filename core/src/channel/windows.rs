//! The channel on Windows: a named pipe that only the daemon's user can open (decision 0006
//! rules 2, 3 and 5).
//!
//! - Every pipe instance is created with a security descriptor whose DACL holds one entry,
//!   allowing the current user's SID, and no other (not the default pipe DACL, which also lets
//!   Everyone and anonymous users read). The DACL is protected, so nothing is inherited.
//! - `PIPE_REJECT_REMOTE_CLIENTS` turns away clients on other machines.
//! - The first instance is created with `FILE_FLAG_FIRST_PIPE_INSTANCE`, so if the name is taken
//!   (another daemon, or a process posing as one) the daemon doesn't start.
//! - A named pipe disappears with its process, so there is no stale file to clean up.
//!
//! This is the only file in the crate with `unsafe` code; each block says why it is sound.

use std::ffi::{OsStr, c_void};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::ptr;

use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::BindError;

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

/// Reads the user SID out of an open token handle, as a string.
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
    sid_to_string(sid)
}

/// A SID as a string, such as `S-1-5-21-…`.
fn sid_to_string(sid: PSID) -> io::Result<String> {
    let mut text: *mut u16 = ptr::null_mut();
    // SAFETY: `sid` is a valid SID for the length of this call; on success `text` points to a
    // NUL-terminated string that LocalAlloc made, freed below.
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

/// A self-relative security descriptor that LocalAlloc made, freed on drop.
#[derive(Debug)]
pub struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

// SAFETY: the descriptor is a block of memory this value owns alone and never changes after it
// is made; Windows only reads it. Moving it to another thread is as safe as moving a Box.
unsafe impl Send for SecurityDescriptor {}
// SAFETY: as above; shared references only ever lead to reads.
unsafe impl Sync for SecurityDescriptor {}

impl SecurityDescriptor {
    /// A descriptor whose DACL is protected and has exactly one entry: full access for `sid`
    /// (SDDL `D:P(A;;GA;;;<sid>)`). `sid` must be a SID string.
    pub fn owner_only(sid: &str) -> io::Result<Self> {
        let valid = sid.strip_prefix("S-").is_some_and(|rest| {
            !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit() || b == b'-')
        });
        if !valid {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a SID string",
            ));
        }
        let sddl = wide(OsStr::new(&format!("D:P(A;;GA;;;{sid})")));
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: `sddl` is NUL-terminated and outlives the call; on success `descriptor` points
        // to a LocalAlloc block this value owns and frees on drop.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        // SAFETY: the pointer came from LocalAlloc and is freed exactly once, here.
        unsafe { LocalFree(self.0) };
    }
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

/// Creates one instance of the pipe `name`, open only to the descriptor's user, refusing remote
/// clients; `first` asks Windows to fail if the pipe already exists.
pub fn create_instance(
    name: &str,
    first: bool,
    descriptor: &SecurityDescriptor,
) -> io::Result<NamedPipeServer> {
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    let mut options = ServerOptions::new();
    options
        .first_pipe_instance(first)
        .reject_remote_clients(true);
    // SAFETY: `attributes` is a valid SECURITY_ATTRIBUTES whose descriptor lives in
    // `descriptor`, borrowed for this call; CreateNamedPipeW copies what it needs and keeps
    // neither pointer.
    unsafe {
        options.create_with_security_attributes_raw(
            name,
            ptr::from_mut(&mut attributes).cast::<c_void>(),
        )
    }
}

/// A named pipe open only to this user, with the next instance waiting for a client.
#[derive(Debug)]
pub struct Listener {
    name: String,
    descriptor: SecurityDescriptor,
    next: Option<NamedPipeServer>,
}

impl Listener {
    /// Creates the pipe's first instance (decision 0006 rules 3 and 5). If the name is taken,
    /// another daemon (or something posing as one) has it: [`BindError::AlreadyRunning`].
    pub async fn bind(name: &str) -> Result<Self, BindError> {
        let sid = current_user_sid().map_err(BindError::io("read the current user's SID"))?;
        let descriptor = SecurityDescriptor::owner_only(&sid)
            .map_err(BindError::io("build the pipe's security descriptor"))?;
        let first = create_instance(name, true, &descriptor).map_err(|source| {
            if source.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
                BindError::AlreadyRunning
            } else {
                BindError::Io {
                    action: "create the named pipe",
                    source,
                }
            }
        })?;
        Ok(Self {
            name: name.to_string(),
            descriptor,
            next: Some(first),
        })
    }

    /// Waits for the next client. Never `Ok(None)`: the pipe's DACL already keeps other users
    /// out. Cancel-safe.
    pub async fn accept(&mut self) -> io::Result<Option<NamedPipeServer>> {
        let Some(waiting) = &self.next else {
            return std::future::pending().await;
        };
        let connected = waiting.connect().await;
        // Have the next instance ready before handing this one over, so a client never finds
        // no instance to open.
        let fresh = create_instance(&self.name, false, &self.descriptor)?;
        let current = self.next.replace(fresh);
        connected?;
        Ok(current)
    }

    /// Stops accepting connections: closes the waiting instance.
    pub fn stop_accepting(&mut self) {
        self.next = None;
    }

    /// The pipe's name.
    pub fn name(&self) -> &str {
        &self.name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::peer_allowed;
    use betterstudio_protocol::channel::{
        AddressEnv, AddressOs, AddressUser, PIPE_PREFIX, resolve_address,
    };
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
        DACL_SECURITY_INFORMATION, GetAce, GetAclInformation,
    };

    /// `ACCESS_ALLOWED_ACE_TYPE`, from `Win32_System_SystemServices`, a feature this crate
    /// doesn't otherwise need.
    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;

    fn test_pipe(tag: &str) -> String {
        format!(
            r"{PIPE_PREFIX}betterstudio-test-{tag}-{}",
            uuid::Uuid::new_v4()
        )
    }

    #[test]
    fn peer_allowed_refuses_another_sid() {
        let own = "S-1-5-21-3623811015-3361044348-30300820-1013";
        assert!(peer_allowed(own, own));
        assert!(!peer_allowed(
            own,
            "S-1-5-21-3623811015-3361044348-30300820-1014"
        ));
        assert!(!peer_allowed(own, "S-1-5-18"), "not even SYSTEM");
    }

    #[test]
    fn current_user_sid_names_the_default_pipe() {
        let sid = current_user_sid().unwrap();
        assert!(sid.starts_with("S-1-"), "{sid}");
        let address = resolve_address(
            AddressOs::Windows,
            &AddressEnv::default(),
            AddressUser::Sid(&sid),
        )
        .unwrap();
        let betterstudio_protocol::channel::Address::Pipe(name) = address else {
            panic!("expected a pipe");
        };
        assert!(name.starts_with(r"\\.\pipe\"), "{name}");
        assert_eq!(name, format!(r"\\.\pipe\betterstudio-{sid}"));
    }

    /// The pipe's DACL, read back from the live pipe with GetSecurityInfo, has exactly one
    /// entry: an allow entry for the current user's SID.
    #[tokio::test]
    async fn pipe_dacl_allows_only_the_current_user() {
        let name = test_pipe("dacl");
        let listener = Listener::bind(&name).await.unwrap();
        let pipe = listener.next.as_ref().unwrap();
        let handle = pipe.as_raw_handle() as HANDLE;

        let mut dacl: *mut ACL = ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: `handle` is the open pipe, alive while `listener` is; on success `dacl` points
        // into `descriptor`, a LocalAlloc block freed at the end of this test.
        let status = unsafe {
            GetSecurityInfo(
                handle,
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut dacl,
                ptr::null_mut(),
                &mut descriptor,
            )
        };
        assert_eq!(status, 0, "GetSecurityInfo failed with {status}");
        assert!(!dacl.is_null(), "the pipe has a DACL");

        let mut size = ACL_SIZE_INFORMATION {
            AceCount: 0,
            AclBytesInUse: 0,
            AclBytesFree: 0,
        };
        // SAFETY: `dacl` is valid while `descriptor` is; `size` is the struct this class fills.
        let ok = unsafe {
            GetAclInformation(
                dacl,
                ptr::from_mut(&mut size).cast(),
                std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        };
        assert_ne!(ok, 0, "GetAclInformation failed");
        assert_eq!(size.AceCount, 1, "exactly one entry");

        let mut ace: *mut c_void = ptr::null_mut();
        // SAFETY: index 0 exists (AceCount is 1); `ace` points into the DACL.
        let ok = unsafe { GetAce(dacl, 0, &mut ace) };
        assert_ne!(ok, 0, "GetAce failed");
        let ace = ace.cast::<ACCESS_ALLOWED_ACE>();
        // SAFETY: every ACE starts with an ACE_HEADER; this one is checked to be an
        // ACCESS_ALLOWED_ACE before its SID, which starts at SidStart, is read.
        let (ace_type, sid) = unsafe {
            (
                (*ace).Header.AceType,
                ptr::addr_of_mut!((*ace).SidStart).cast::<c_void>(),
            )
        };
        assert_eq!(ace_type, ACCESS_ALLOWED_ACE_TYPE, "an allow entry");
        assert_eq!(sid_to_string(sid).unwrap(), current_user_sid().unwrap());

        // SAFETY: `descriptor` came from GetSecurityInfo's LocalAlloc; nothing uses `dacl` after.
        unsafe { LocalFree(descriptor) };
        drop(listener);
    }

    #[tokio::test]
    async fn a_second_server_on_the_same_name_is_refused() {
        let name = test_pipe("first");
        let first = Listener::bind(&name).await.unwrap();
        let err = Listener::bind(&name).await.unwrap_err();
        assert!(matches!(err, BindError::AlreadyRunning), "{err}");
        assert_eq!(err.exit_code(), 3);
        drop(first);
        // Once the first is gone, the name is free again.
        let again = Listener::bind(&name).await.unwrap();
        drop(again);
    }

    #[test]
    fn owner_only_refuses_a_non_sid() {
        for bad in ["", "Everyone", "S-1-5)(A;;GA;;;WD", "S-1-5;x"] {
            assert!(SecurityDescriptor::owner_only(bad).is_err(), "{bad:?}");
        }
    }
}
