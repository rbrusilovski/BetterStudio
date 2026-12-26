//! The channel on Windows: a named pipe that only the daemon's user can open (decision 0006
//! rules 2, 3 and 5).
//!
//! - Every pipe instance is created with a security descriptor whose DACL holds one entry,
//!   allowing the current user's SID, and no other (not the default pipe DACL, which also lets
//!   Everyone and anonymous users read). The DACL is protected, so nothing is inherited.
//! - `PIPE_REJECT_REMOTE_CLIENTS` turns away clients on other machines.
//! - The first instance is created with `FILE_FLAG_FIRST_PIPE_INSTANCE`, so if the name is taken
//!   the daemon doesn't start. It then opens the pipe as a client and checks the user SID of the
//!   process serving it: its own user's is another daemon (exit 3), another user's is the name
//!   held by another user (exit 1), who may be posing as the daemon.
//! - A named pipe disappears with its process, so there is no stale file to clean up.
//!
//! This is the only file in the crate with `unsafe` code; each block says why it is sound. The
//! user SID code it needs is in `betterstudio_sdk::windows`, shared with the SDK client.

use std::ffi::{OsStr, c_void};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsHandle;
use std::ptr;
use std::time::Duration;

use betterstudio_sdk::windows::pipe_server_user_sid;
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions};
use tokio::time::Instant;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};

use super::{BindError, peer_allowed};

/// The current user's SID in string form (`S-1-5-21-…`). Shared with the SDK client, which
/// computes the same default pipe name (decision 0006 rule 2).
pub use betterstudio_sdk::windows::current_user_sid;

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
    /// the daemon opens it as a client and checks who serves it, as a client would: this user's
    /// process is another daemon, [`BindError::AlreadyRunning`]; another user's process, or a
    /// pipe this user isn't allowed to open, is [`BindError::HeldByAnotherUser`].
    pub async fn bind(name: &str) -> Result<Self, BindError> {
        let sid = current_user_sid().map_err(BindError::io("read the current user's SID"))?;
        let descriptor = SecurityDescriptor::owner_only(&sid)
            .map_err(BindError::io("build the pipe's security descriptor"))?;
        // The holder may stop between a failed create and the probe; then try again, a few
        // times.
        let mut attempts = 3;
        let first = loop {
            attempts -= 1;
            match create_instance(name, true, &descriptor) {
                Ok(first) => break first,
                Err(source) if source.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
                    match holder(name, &sid).await {
                        Holder::Gone if attempts > 0 => continue,
                        Holder::Gone => return Err(BindError::AlreadyRunning),
                        Holder::Known(err) => return Err(err),
                    }
                }
                Err(source) => {
                    return Err(BindError::Io {
                        action: "create the named pipe",
                        source,
                    });
                }
            }
        };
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

/// A client's connection.
pub(super) type Stream = NamedPipeServer;

/// Returns once closing `stream`, or exiting, can't lose what was written to it: once the client has
/// read it all, or has gone. A pipe's last write finishes in the background, and ends with the
/// process.
pub(super) async fn delivered(stream: &Stream) {
    // A second handle to the same pipe, because the wait blocks its thread. [`cut_off`] ends it.
    if let Ok(pipe) = stream.as_handle().try_clone_to_owned() {
        let flushed = move || std::fs::File::from(pipe).sync_all();
        let _ = tokio::task::spawn_blocking(flushed).await;
    }
}

/// Gives up on a client that doesn't read, and on what it hasn't read, which ends [`delivered`]'s
/// wait. Otherwise the daemon would wait for that thread when it exits.
pub(super) fn cut_off(stream: &Stream) {
    let _ = stream.disconnect();
}

/// How long the daemon keeps trying to open a pipe whose every instance is busy before it takes
/// the holder for a busy daemon of this user, as on Unix (decision 0006 rule 5).
const PROBE_TIMEOUT: Duration = Duration::from_secs(1);

/// Who holds a pipe name the daemon couldn't create.
#[derive(Debug)]
enum Holder {
    /// The pipe is gone: its holder stopped, so creating it may work now.
    Gone,
    /// What to report: another daemon of this user, or the name held by another user.
    Known(BindError),
}

/// Opens the pipe `name` as a client and works out who serves it (decision 0006 rule 5).
async fn holder(name: &str, own_sid: &str) -> Holder {
    let deadline = Instant::now() + PROBE_TIMEOUT;
    loop {
        match ClientOptions::new().open(name) {
            Ok(pipe) => {
                return Holder::Known(holder_from_sid(own_sid, pipe_server_user_sid(&pipe)));
            }
            Err(err) => match err.raw_os_error().map(|code| code as u32) {
                // This user's daemon lets this user open its pipe, so it isn't this user's.
                Some(ERROR_ACCESS_DENIED) => {
                    return Holder::Known(BindError::HeldByAnotherUser(
                        "the named pipe exists and doesn't let this user open it".into(),
                    ));
                }
                Some(ERROR_FILE_NOT_FOUND) => return Holder::Gone,
                Some(ERROR_PIPE_BUSY) if Instant::now() < deadline => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                // Busy for a whole second: a busy daemon, as on Unix.
                Some(ERROR_PIPE_BUSY) => return Holder::Known(BindError::AlreadyRunning),
                _ => {
                    return Holder::Known(BindError::Io {
                        action: "check who holds the named pipe",
                        source: err,
                    });
                }
            },
        }
    }
}

/// What a held pipe name means, given the user SID of the process serving it (or why it
/// couldn't be read): this user's own daemon is [`BindError::AlreadyRunning`], anything else
/// [`BindError::HeldByAnotherUser`]. A process of this user can always be identified, so one
/// that can't be isn't this user's.
fn holder_from_sid(own_sid: &str, server_sid: io::Result<String>) -> BindError {
    match server_sid {
        Ok(server_sid) if peer_allowed(own_sid, server_sid.as_str()) => BindError::AlreadyRunning,
        Ok(_) => BindError::HeldByAnotherUser(
            "the process serving the named pipe runs as another user".into(),
        ),
        Err(err) => BindError::HeldByAnotherUser(format!(
            "couldn't tell which user serves the named pipe ({err})"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use betterstudio_protocol::channel::{
        AddressEnv, AddressOs, AddressUser, PIPE_PREFIX, resolve_address,
    };
    use betterstudio_sdk::windows::sid_to_string;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::HANDLE;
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

    /// The SDK client's default address is the daemon's: both read the same SID and the same
    /// `BETTERSTUDIO_DAEMON_ADDR` (decision 0006 rule 2).
    #[tokio::test]
    async fn the_sdk_default_address_is_the_daemons() {
        let daemon = crate::channel::daemon_address().unwrap();
        let client = betterstudio_sdk::client::default_address().await.unwrap();
        assert_eq!(client, daemon);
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
        // SAFETY: `sid` points into the DACL, alive while `descriptor` is, for this call.
        let sid = unsafe { sid_to_string(sid) }.unwrap();
        assert_eq!(sid, current_user_sid().unwrap());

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
    fn a_pipe_held_by_another_sid_is_not_already_running() {
        let own = "S-1-5-21-3623811015-3361044348-30300820-1013";
        let err = holder_from_sid(own, Ok(own.to_string()));
        assert!(matches!(err, BindError::AlreadyRunning), "{err}");
        assert_eq!(err.exit_code(), 3);
        let err = holder_from_sid(
            own,
            Ok("S-1-5-21-3623811015-3361044348-30300820-1014".to_string()),
        );
        assert!(matches!(err, BindError::HeldByAnotherUser(_)), "{err}");
        assert_eq!(err.exit_code(), 1);
        let unreadable = io::Error::from_raw_os_error(ERROR_ACCESS_DENIED as i32);
        let err = holder_from_sid(own, Err(unreadable));
        assert!(matches!(err, BindError::HeldByAnotherUser(_)), "{err}");
        assert_eq!(err.exit_code(), 1);
    }

    #[test]
    fn owner_only_refuses_a_non_sid() {
        for bad in ["", "Everyone", "S-1-5)(A;;GA;;;WD", "S-1-5;x"] {
            assert!(SecurityDescriptor::owner_only(bad).is_err(), "{bad:?}");
        }
    }
}
