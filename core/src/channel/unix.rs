//! The channel on macOS and Linux: a Unix domain socket that only the daemon's user can reach
//! (decision 0006 rules 2, 3 and 5).
//!
//! - The socket's folder is created with mode 0700. If it already exists, it must be a real
//!   folder (not a link), owned by this user, with mode 0700, or the daemon refuses to start.
//! - The socket itself gets mode 0600.
//! - Each accepted connection's peer UID is read with `peer_cred` and compared with
//!   [`peer_allowed`]; a stranger is closed without a reply.
//! - A socket file nobody answers on within one second is stale and replaced; one somebody
//!   answers on means another daemon is running. A socket folder or socket file owned by another
//!   user, or a listener of another user, is reported as the address being held by another user
//!   (exit 1), never as "already running".
//! - The socket file is removed when the [`Listener`] is dropped, if it is still the one this
//!   daemon bound.

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::net::{UnixListener, UnixStream};

use super::{BindError, peer_allowed};

/// The socket folder's mode.
pub const DIR_MODE: u32 = 0o700;
/// The socket's mode.
pub const SOCKET_MODE: u32 = 0o600;
/// How long a connection to an existing socket file may take before it counts as stale.
pub const STALE_TIMEOUT: Duration = Duration::from_secs(1);

/// This process's effective user ID, read as the peer credentials of one end of a socket pair
/// this process holds both ends of (std has no safe `geteuid`). Needs a tokio runtime.
pub fn current_uid() -> io::Result<u32> {
    let (ours, _other) = UnixStream::pair()?;
    Ok(ours.peer_cred()?.uid())
}

/// A bound socket, open only to this user.
#[derive(Debug)]
pub struct Listener {
    inner: Option<UnixListener>,
    path: PathBuf,
    own_uid: u32,
    /// The socket file's device and inode, so only this daemon's file is removed.
    identity: (u64, u64),
}

impl Listener {
    /// Binds the socket at `path` (decision 0006 rules 3 and 5): makes or checks its folder,
    /// replaces a stale socket file, refuses if a daemon answers there, binds, sets mode 0600.
    pub async fn bind(path: &Path) -> Result<Self, BindError> {
        let own_uid = current_uid().map_err(BindError::io("read this process's user ID"))?;
        let dir = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .ok_or_else(|| BindError::Unsafe("the socket path has no folder".into()))?;
        prepare_dir(dir, own_uid)?;

        match fs::symlink_metadata(path) {
            Ok(meta) => {
                if !meta.file_type().is_socket() {
                    return Err(BindError::Unsafe(
                        "something that isn't a socket is at the daemon's address".into(),
                    ));
                }
                if meta.uid() != own_uid {
                    return Err(BindError::HeldByAnotherUser(
                        "the socket file belongs to another user; remove it or set \
                         BETTERSTUDIO_DAEMON_ADDR"
                            .into(),
                    ));
                }
                match answers(path).await {
                    Some(Some(uid)) if !peer_allowed(&own_uid, &uid) => {
                        return Err(BindError::HeldByAnotherUser(
                            "a process of another user answers at the daemon's address".into(),
                        ));
                    }
                    // This user's daemon, or one whose user can't be read: don't touch it.
                    Some(_) => return Err(BindError::AlreadyRunning),
                    None => {}
                }
                match fs::remove_file(path) {
                    Ok(()) => {}
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(source) => {
                        return Err(BindError::Io {
                            action: "remove a stale socket file",
                            source,
                        });
                    }
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(BindError::Io {
                    action: "read the daemon's address",
                    source,
                });
            }
        }

        let inner = UnixListener::bind(path).map_err(|source| {
            if source.kind() == io::ErrorKind::AddrInUse {
                BindError::AlreadyRunning
            } else {
                BindError::Io {
                    action: "bind the socket",
                    source,
                }
            }
        })?;
        fs::set_permissions(path, fs::Permissions::from_mode(SOCKET_MODE))
            .map_err(BindError::io("set the socket's mode"))?;
        let meta = fs::symlink_metadata(path).map_err(BindError::io("read the socket"))?;
        Ok(Self {
            inner: Some(inner),
            path: path.to_path_buf(),
            own_uid,
            identity: (meta.dev(), meta.ino()),
        })
    }

    /// Waits for the next connection. `Ok(None)` when the peer was another user and was closed
    /// without a reply. Cancel-safe.
    pub async fn accept(&mut self) -> io::Result<Option<UnixStream>> {
        let Some(inner) = &self.inner else {
            return std::future::pending().await;
        };
        let (stream, _) = inner.accept().await?;
        match stream.peer_cred() {
            Ok(cred) if peer_allowed(&self.own_uid, &cred.uid()) => Ok(Some(stream)),
            // Dropping the stream closes it without a word.
            _ => Ok(None),
        }
    }

    /// Stops accepting connections; the socket file stays until the listener is dropped.
    pub fn stop_accepting(&mut self) {
        self.inner = None;
    }

    /// The socket's path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.inner = None;
        // Remove the file only if it is still ours: a later daemon may have replaced it.
        if let Ok(meta) = fs::symlink_metadata(&self.path)
            && (meta.dev(), meta.ino()) == self.identity
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Makes the socket's folder with mode 0700, or checks the one that's there: a real folder,
/// owned by `own_uid`, mode 0700 (decision 0006 rule 3).
fn prepare_dir(dir: &Path, own_uid: u32) -> Result<(), BindError> {
    match fs::DirBuilder::new().mode(DIR_MODE).create(dir) {
        Ok(()) => {
            // The umask may have taken bits away; it can't have added any. Set it exactly.
            fs::set_permissions(dir, fs::Permissions::from_mode(DIR_MODE))
                .map_err(BindError::io("set the socket folder's mode"))?;
        }
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
        Err(source) => {
            return Err(BindError::Io {
                action: "create the socket folder",
                source,
            });
        }
    }
    let meta = fs::symlink_metadata(dir).map_err(BindError::io("read the socket folder"))?;
    check_dir(&meta, own_uid)
}

/// Whether a socket folder is safe: a real folder (not a link), owned by `own_uid`, mode 0700.
/// A folder of another user is [`BindError::HeldByAnotherUser`]; anything else wrong is
/// [`BindError::Unsafe`].
pub fn check_dir(meta: &fs::Metadata, own_uid: u32) -> Result<(), BindError> {
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(BindError::Unsafe(
            "the socket folder isn't a real folder (it may be a link); remove it or set \
             BETTERSTUDIO_DAEMON_ADDR"
                .into(),
        ));
    }
    if meta.uid() != own_uid {
        return Err(BindError::HeldByAnotherUser(
            "the socket folder belongs to another user; remove it or set \
             BETTERSTUDIO_DAEMON_ADDR"
                .into(),
        ));
    }
    let mode = meta.mode() & 0o7777;
    if mode != DIR_MODE {
        return Err(BindError::Unsafe(format!(
            "the socket folder has mode {mode:o}, not 700, so other users may reach it; \
             run chmod 700 on it or set BETTERSTUDIO_DAEMON_ADDR"
        )));
    }
    Ok(())
}

/// Whether something accepts a connection at `path` within [`STALE_TIMEOUT`]: `None` if
/// nothing does, otherwise `Some` with its UID if that can be read.
async fn answers(path: &Path) -> Option<Option<u32>> {
    match tokio::time::timeout(STALE_TIMEOUT, UnixStream::connect(path)).await {
        Ok(Ok(stream)) => Some(stream.peer_cred().ok().map(|cred| cred.uid())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_allowed_refuses_another_uid() {
        assert!(peer_allowed(&501_u32, &501_u32));
        assert!(!peer_allowed(&501_u32, &502_u32));
        assert!(!peer_allowed(&501_u32, &0_u32), "not even root");
    }

    #[tokio::test]
    async fn current_uid_owns_new_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        fs::write(&file, "x").unwrap();
        assert_eq!(
            current_uid().unwrap(),
            fs::metadata(&file).unwrap().uid(),
            "the UID read from a socket pair is the one that owns this process's files"
        );
    }

    fn short_dir() -> tempfile::TempDir {
        // A short folder, so socket paths fit macOS's sun_path whatever TMPDIR is.
        tempfile::Builder::new()
            .prefix("bs")
            .tempdir_in("/tmp")
            .unwrap()
    }

    #[tokio::test]
    async fn bind_makes_a_0700_folder_and_a_0600_socket() {
        let base = short_dir();
        let path = base.path().join("d").join("s.sock");
        let listener = Listener::bind(&path).await.unwrap();
        let dir_mode = fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(dir_mode & 0o7777, 0o700);
        let socket_mode = fs::symlink_metadata(&path).unwrap().permissions().mode();
        assert_eq!(socket_mode & 0o7777, 0o600);
        drop(listener);
        assert!(!path.exists(), "the socket file is removed on drop");
    }

    #[tokio::test]
    async fn bind_refuses_an_unsafe_folder() {
        let base = short_dir();
        let uid = current_uid().unwrap();

        let open = base.path().join("open");
        fs::create_dir(&open).unwrap();
        fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();
        let err = Listener::bind(&open.join("s.sock")).await.unwrap_err();
        assert!(
            matches!(&err, BindError::Unsafe(reason) if reason.contains("mode 755")),
            "{err}"
        );
        assert_eq!(err.exit_code(), 1);

        let real = base.path().join("real");
        fs::create_dir(&real).unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o700)).unwrap();
        let link = base.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let err = Listener::bind(&link.join("s.sock")).await.unwrap_err();
        assert!(
            matches!(&err, BindError::Unsafe(reason) if reason.contains("link")),
            "{err}"
        );

        // Another owner can't be set up without root; check the function below instead.
        let meta = fs::symlink_metadata(&real).unwrap();
        assert!(check_dir(&meta, uid).is_ok());
        let other = check_dir(&meta, uid.wrapping_add(1)).unwrap_err();
        assert!(
            matches!(&other, BindError::HeldByAnotherUser(reason) if reason.contains("another user")),
            "{other}"
        );
        assert_eq!(
            other.exit_code(),
            1,
            "not exit 3: this user's daemon isn't running"
        );
        assert!(
            other.to_string().contains("held by another user"),
            "{other}"
        );
    }

    #[tokio::test]
    async fn bind_refuses_a_file_that_is_not_a_socket() {
        let base = short_dir();
        let dir = base.path().join("d");
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let path = dir.join("s.sock");
        fs::write(&path, "not a socket").unwrap();
        let err = Listener::bind(&path).await.unwrap_err();
        assert!(matches!(err, BindError::Unsafe(_)), "{err}");
        assert!(path.exists(), "a file that isn't a socket is never removed");
    }

    #[tokio::test]
    async fn bind_replaces_a_stale_socket_and_refuses_a_live_one() {
        let base = short_dir();
        let path = base.path().join("d").join("s.sock");
        let first = Listener::bind(&path).await.unwrap();
        let err = Listener::bind(&path).await.unwrap_err();
        assert!(matches!(err, BindError::AlreadyRunning), "{err}");
        assert_eq!(err.exit_code(), 3);

        // Leave the file behind as a crash would: nobody listens on it any more.
        let mut first = first;
        first.stop_accepting();
        std::mem::forget(first);
        assert!(path.exists());
        let second = Listener::bind(&path).await.unwrap();
        assert!(UnixStream::connect(&path).await.is_ok());
        drop(second);
        assert!(!path.exists());
    }
}
