//! The channel on macOS and Linux: a Unix domain socket that only the daemon's user can reach
//! (decision 0006 rules 2, 3 and 5).
//!
//! - The socket's folder is created with mode 0700. If it already exists, it must be a real
//!   folder (not a link), owned by this user, with mode 0700, or the daemon refuses to start.
//! - The socket itself gets mode 0600.
//! - Each accepted connection's peer UID is read with `peer_cred` and compared with
//!   [`peer_allowed`]; a stranger is closed without a reply.
//! - The daemon holds an exclusive lock on `<socket name>.lock` (`daemon.sock.lock` for the
//!   default address) in the socket's folder for its whole life, taken before it probes,
//!   removes or binds anything, so two daemons starting at once can't both take the address.
//!   A lock held by another process means another daemon is running.
//! - With the lock held, a socket file whose connection is refused (or that is gone) is stale
//!   and replaced; one somebody answers on means another daemon is running. A socket folder or socket file owned by another
//!   user, or a listener of another user, is reported as the address being held by another user
//!   (exit 1), never as "already running".
//! - The socket file is removed when the [`Listener`] is dropped, if it is still the one this
//!   daemon bound.

use std::fs::{self, File, TryLockError};
use std::future::poll_fn;
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use betterstudio_toolkit::process::one_at_a_time;
use tokio::net::{UnixListener, UnixStream};

use super::{BindError, peer_allowed};

/// The socket folder's mode.
pub const DIR_MODE: u32 = 0o700;
/// The socket's mode.
pub const SOCKET_MODE: u32 = 0o600;
/// How long a probe of an existing socket file may wait for a connection. One that doesn't
/// connect in time is a busy daemon, not a stale file.
pub const STALE_TIMEOUT: Duration = Duration::from_secs(1);

/// The lock file's mode.
pub const LOCK_MODE: u32 = 0o600;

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
    /// The lock file, locked for as long as this listener lives. Let go of after the socket
    /// file is removed. The file itself stays: removing it would let two daemons lock two files.
    lock: File,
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
        let lock = take_lock(path)?;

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
                match probe(path).await {
                    Probe::Answers(Some(uid)) if !peer_allowed(&own_uid, &uid) => {
                        return Err(BindError::HeldByAnotherUser(
                            "a process of another user answers at the daemon's address".into(),
                        ));
                    }
                    // This user's daemon, or one whose user can't be read: don't touch it.
                    Probe::Answers(_) | Probe::Busy => return Err(BindError::AlreadyRunning),
                    Probe::Failed(source) => {
                        return Err(BindError::Io {
                            action: "check whether a daemon answers at the address",
                            source,
                        });
                    }
                    Probe::Stale => {}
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
            lock,
        })
    }

    /// Waits for the next connection. `Ok(None)` when the peer was another user and was closed
    /// without a reply. Cancel-safe.
    pub async fn accept(&mut self) -> io::Result<Option<UnixStream>> {
        let Some(inner) = &self.inner else {
            return std::future::pending().await;
        };
        // macOS can't take a connection that is closed to other programs from the start.
        let (stream, _) = poll_fn(|cx| one_at_a_time(|| inner.poll_accept(cx))).await?;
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

/// A client's connection.
pub(super) type Stream = UnixStream;

/// Returns once closing `stream`, or exiting, can't lose what was written to it. On Unix it is in the
/// client's own buffer by then, where it stays until the client reads it.
pub(super) async fn delivered(_: &Stream) {}

/// Gives up on a client that doesn't read: there is nothing left to undo on Unix.
pub(super) fn cut_off(_: &Stream) {}

impl Drop for Listener {
    fn drop(&mut self) {
        self.inner = None;
        // Remove the file only if it is still ours: a later daemon may have replaced it.
        if let Ok(meta) = fs::symlink_metadata(&self.path)
            && (meta.dev(), meta.ino()) == self.identity
        {
            let _ = fs::remove_file(&self.path);
        }
        // Closing the lock file isn't enough: a program that another thread is starting right now
        // holds a copy of it for a moment, and with it the lock.
        let _ = self.lock.unlock();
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

/// The lock file's path for the socket at `path`: `<socket name>.lock` beside it.
pub fn lock_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".lock");
    path.with_file_name(name)
}

/// Opens (or creates, mode 0600) the lock file for the socket at `path` and locks it
/// exclusively without waiting. Held by another process: [`BindError::AlreadyRunning`].
fn take_lock(path: &Path) -> Result<File, BindError> {
    let lock_path = lock_path(path);
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(LOCK_MODE)
        .open(&lock_path)
        .map_err(BindError::io("open the daemon's lock file"))?;
    // The folder is this user's own with mode 0700, so nobody else can have put a link here;
    // still, lock only a regular file.
    let meta = fs::symlink_metadata(&lock_path).map_err(BindError::io("read the lock file"))?;
    if !meta.file_type().is_file() {
        return Err(BindError::Unsafe(
            "the daemon's lock file isn't a regular file; remove it or set \
             BETTERSTUDIO_DAEMON_ADDR"
                .into(),
        ));
    }
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(BindError::AlreadyRunning),
        Err(TryLockError::Error(source)) => Err(BindError::Io {
            action: "lock the daemon's lock file",
            source,
        }),
    }
}

/// What a probe of an existing socket file found.
enum Probe {
    /// Something accepted the connection; its UID, if that could be read.
    Answers(Option<u32>),
    /// The connection was refused or the file is gone: nobody listens. Safe to remove, since
    /// this daemon holds the lock.
    Stale,
    /// Nothing accepted the connection within [`STALE_TIMEOUT`]: a listener with a full
    /// backlog, so a live daemon, not a stale file.
    Busy,
    /// Connecting failed some other way; the file is left alone.
    Failed(io::Error),
}

/// Tries to connect to the socket at `path` (decision 0006 rule 5). Only `ECONNREFUSED` and
/// `ENOENT` count as stale.
async fn probe(path: &Path) -> Probe {
    match tokio::time::timeout(STALE_TIMEOUT, UnixStream::connect(path)).await {
        Ok(Ok(stream)) => Probe::Answers(stream.peer_cred().ok().map(|cred| cred.uid())),
        Ok(Err(err))
            if matches!(
                err.kind(),
                io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
            ) =>
        {
            Probe::Stale
        }
        Ok(Err(err)) => Probe::Failed(err),
        Err(_) => Probe::Busy,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use betterstudio_toolkit::process::LONGEST_TURN;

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
    async fn bind_refuses_while_another_listener_lives() {
        let base = short_dir();
        let path = base.path().join("d").join("s.sock");
        let first = Listener::bind(&path).await.unwrap();
        let err = Listener::bind(&path).await.unwrap_err();
        assert!(matches!(err, BindError::AlreadyRunning), "{err}");
        assert_eq!(err.exit_code(), 3);

        // A listener that stopped accepting but lives on still holds the lock, so its file
        // isn't taken for stale.
        let mut first = first;
        first.stop_accepting();
        let err = Listener::bind(&path).await.unwrap_err();
        assert!(matches!(err, BindError::AlreadyRunning), "{err}");
        assert!(path.exists());
        drop(first);
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn bind_replaces_a_socket_file_nobody_listens_on() {
        let base = short_dir();
        let path = base.path().join("d").join("s.sock");
        // A socket file with no listener, as a killed daemon leaves (its lock went with it).
        let dead = std::os::unix::net::UnixListener::bind({
            fs::DirBuilder::new()
                .mode(0o700)
                .create(path.parent().unwrap())
                .unwrap();
            &path
        })
        .unwrap();
        drop(dead);
        assert!(path.exists());
        let second = Listener::bind(&path).await.unwrap();
        assert!(UnixStream::connect(&path).await.is_ok());
        drop(second);
        assert!(!path.exists());
        assert!(lock_path(&path).exists(), "the lock file stays");
    }

    #[tokio::test]
    async fn the_lock_alone_means_already_running() {
        let base = short_dir();
        let path = base.path().join("d").join("s.sock");
        fs::DirBuilder::new()
            .mode(0o700)
            .create(path.parent().unwrap())
            .unwrap();
        let held = File::create(lock_path(&path)).unwrap();
        held.try_lock().unwrap();
        let err = Listener::bind(&path).await.unwrap_err();
        assert!(matches!(err, BindError::AlreadyRunning), "{err}");
        assert!(!path.exists(), "nothing was bound");
        drop(held);
        let listener = Listener::bind(&path).await.unwrap();
        drop(listener);
    }

    /// A program that another thread is starting holds a copy of the lock file until it runs.
    #[tokio::test]
    async fn a_copy_of_the_lock_file_doesnt_hold_the_address() {
        let base = short_dir();
        let path = base.path().join("d").join("s.sock");
        let first = Listener::bind(&path).await.unwrap();
        let copy = first.lock.try_clone().unwrap();
        drop(first);
        let second = Listener::bind(&path).await;
        drop(second.expect("the first let go of its lock"));
        drop(copy);
    }

    /// On macOS a program that starts just then would keep the connection.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn no_connection_is_taken_while_a_program_starts() {
        let base = short_dir();
        let path = base.path().join("d").join("s.sock");
        let mut listener = Listener::bind(&path).await.unwrap();
        let taking = tokio::task::spawn_blocking(move || {
            let since = Instant::now();
            one_at_a_time(|| {
                let client = std::os::unix::net::UnixStream::connect(&path).unwrap();
                let taking = tokio::spawn(async move { listener.accept().await });
                std::thread::sleep(LONGEST_TURN / 4);
                // Unless this thread was held up for so long that its turn was over.
                let taken = taking.is_finished() && since.elapsed() < LONGEST_TURN;
                assert!(!taken, "it was taken during a start");
                (taking, client)
            })
        });
        // macOS can't say whose a connection is once the client has gone.
        let (taking, _client) = taking.await.unwrap();
        assert!(taking.await.unwrap().unwrap().is_some());
    }

    /// A start can take long, as on a disk that has to wake up. Whoever wants the daemon to stop, or to
    /// know how it is, must get in all the same. This start goes on until a client has.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_connection_is_taken_during_a_slow_start() {
        let base = short_dir();
        let path = base.path().join("d").join("s.sock");
        let mut listener = Listener::bind(&path).await.unwrap();
        let (begun, wait) = tokio::sync::oneshot::channel();
        let (taken, done) = std::sync::mpsc::channel();
        let slow = tokio::task::spawn_blocking(move || {
            one_at_a_time(|| {
                begun.send(()).unwrap();
                done.recv_timeout(Duration::from_secs(30)).is_ok()
            })
        });
        wait.await.unwrap();
        let _client = UnixStream::connect(&path).await.unwrap();
        assert!(listener.accept().await.unwrap().is_some());
        // Fails if the start has given up.
        let _ = taken.send(());
        assert!(
            slow.await.unwrap(),
            "the client waited for the start to end"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_binds_leave_exactly_one_listener() {
        for round in 0..20 {
            let base = short_dir();
            let path = base.path().join("d").join("s.sock");
            let attempts: Vec<_> = (0..8)
                .map(|_| {
                    let path = path.clone();
                    tokio::spawn(async move { Listener::bind(&path).await })
                })
                .collect();
            let mut bound = Vec::new();
            for attempt in attempts {
                match attempt.await.unwrap() {
                    Ok(listener) => bound.push(listener),
                    Err(BindError::AlreadyRunning) => {}
                    Err(err) => panic!("round {round}: {err}"),
                }
            }
            assert_eq!(bound.len(), 1, "round {round}: exactly one binds");
            assert!(
                UnixStream::connect(&path).await.is_ok(),
                "round {round}: the winner's socket file is in place"
            );
        }
    }
}
