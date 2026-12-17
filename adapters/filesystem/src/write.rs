//! Writing one script file safely (decision 0009 rule 9, steps 1, 2 and 5).
//!
//! [`prepare_write`] resolves and checks the path, its mapping and the file's current revision
//! against `expected`, and writes nothing. [`PreparedWrite::commit`] checks again and writes
//! through a temporary file in the same folder and a rename, then reads the file back. Core runs
//! its Studio check and dry runs between the two, under its per-project lock; [`write_script`]
//! does both in one call.

use std::fmt;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use betterstudio_protocol::{
    ConflictReason, ConflictReport, ErrorCode, OperationError, ResourceId, ResourceKind,
    ResourceRef, Revision,
};
use serde_json::json;

use crate::mapping::{FileMapping, MappedScript, Mapping, UnmappedReason};
use crate::revision::file_revision;
use crate::roots::{PathRefusal, Resolved, RootCheck};

/// A checked write, ready to commit. Nothing has been written.
#[derive(Debug, Clone)]
pub struct PreparedWrite {
    input: String,
    resolved: Resolved,
    script: MappedScript,
    before: Option<Revision>,
    current: Option<Vec<u8>>,
}

impl PreparedWrite {
    /// The file, relative to the project folder, with `/`.
    pub fn path(&self) -> &str {
        &self.resolved.relative
    }

    /// The Studio script the file maps to.
    pub fn script(&self) -> &MappedScript {
        &self.script
    }

    /// The file's revision when it was checked; `None` when it doesn't exist yet.
    pub fn revision_before(&self) -> Option<&Revision> {
        self.before.as_ref()
    }

    /// The file's bytes when it was checked; `None` when it doesn't exist yet.
    pub fn current_bytes(&self) -> Option<&[u8]> {
        self.current.as_deref()
    }

    /// Writes `content`: checks the path and the revision again, writes a temporary file in the
    /// same folder (creating missing folders, which the root check showed are inside the roots),
    /// renames it over the file, and reads the file back. A failed write leaves no temporary
    /// file behind.
    pub fn commit(self, roots: &dyn RootCheck, content: &str) -> Result<WriteOutcome, WriteError> {
        let path = self.resolved.relative.clone();
        // Check again right before use: a link could have been swapped in since.
        let again = roots
            .resolve(&self.input)
            .map_err(|refusal| WriteError::Refused {
                input: self.input.clone(),
                refusal,
            })?;
        if again.path != self.resolved.path {
            return Err(WriteError::Stale {
                path,
                expected: self.before.clone(),
                current: None,
            });
        }
        let current = read_current(&self.resolved.path, &path)?;
        let now = current.as_deref().map(file_revision);
        if now != self.before {
            return Err(WriteError::Stale {
                path,
                expected: self.before,
                current: now,
            });
        }
        #[cfg(feature = "test-support")]
        test_support::hold_before_rename();
        let target = &self.resolved.path;
        let parent = target
            .parent()
            .ok_or_else(|| WriteError::Io {
                path: path.clone(),
                kind: io::ErrorKind::InvalidInput,
            })?
            .to_path_buf();
        fs::create_dir_all(&parent).map_err(|err| io_error(&path, err))?;
        let permissions = fs::metadata(target).ok().map(|m| m.permissions());
        let temp = temp_path(&parent, target);
        let written = write_new(&temp, content.as_bytes())
            .and_then(|()| match &permissions {
                Some(permissions) => fs::set_permissions(&temp, permissions.clone()),
                None => Ok(()),
            })
            .and_then(|()| rename(&temp, target));
        if let Err(err) = written {
            let _ = fs::remove_file(&temp);
            return Err(io_error(&path, err));
        }
        let created = self.before.is_none();
        match read_back(target) {
            Ok(bytes) if bytes == content.as_bytes() => Ok(WriteOutcome::Written {
                path,
                created,
                revision_before: self.before,
                revision_after: file_revision(&bytes),
            }),
            Ok(_) => Ok(WriteOutcome::Unknown {
                path,
                created,
                revision_before: self.before,
                reason: "the file held other bytes when it was read back".to_string(),
            }),
            Err(err) => Ok(WriteOutcome::Unknown {
                path,
                created,
                revision_before: self.before,
                reason: format!("the file couldn't be read back: {}", err.kind()),
            }),
        }
    }
}

/// What a committed write did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteOutcome {
    /// The file holds the new bytes, confirmed by reading it back: `written`.
    Written {
        /// Relative to the project folder.
        path: String,
        /// Whether the file was new.
        created: bool,
        /// Its revision before; `None` for a new file.
        revision_before: Option<Revision>,
        /// Its revision now.
        revision_after: Revision,
    },
    /// The rename was attempted but the result couldn't be confirmed, so the file may hold
    /// either text: `unknown` (decision 0009 rule 8).
    Unknown {
        /// Relative to the project folder.
        path: String,
        /// Whether the file was new.
        created: bool,
        /// Its revision before; `None` for a new file.
        revision_before: Option<Revision>,
        /// Why it couldn't be confirmed.
        reason: String,
    },
}

/// Why a write was refused or failed. Nothing was written, unless the error came from the
/// rename itself (then the temporary file was removed and the file is unchanged).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteError {
    /// The root check refused the path.
    Refused {
        /// The path as sent.
        input: String,
        /// Why.
        refusal: PathRefusal,
    },
    /// The path isn't a script file the mapping covers.
    NotMapped {
        /// Relative to its root.
        path: String,
        /// Why it isn't mapped.
        reason: UnmappedReason,
    },
    /// The path is a folder.
    IsFolder {
        /// Relative to the project folder.
        path: String,
    },
    /// The file's revision isn't the one expected (or the file exists and none was given, or
    /// doesn't and one was): nothing is overwritten blind.
    Stale {
        /// Relative to the project folder.
        path: String,
        /// The revision the caller expected.
        expected: Option<Revision>,
        /// The file's revision now; `None` when it doesn't exist.
        current: Option<Revision>,
    },
    /// The file is read-only, or the OS refused.
    PermissionDenied {
        /// Relative to the project folder.
        path: String,
    },
    /// Another I/O failure.
    Io {
        /// Relative to the project folder.
        path: String,
        /// What the OS said.
        kind: io::ErrorKind,
    },
}

impl WriteError {
    /// The 0005 error code.
    pub fn code(&self) -> ErrorCode {
        match self {
            WriteError::Refused { refusal, .. } => refusal.code,
            WriteError::NotMapped { .. } | WriteError::IsFolder { .. } => ErrorCode::InvalidRequest,
            WriteError::Stale { .. } => ErrorCode::StaleRevision,
            WriteError::PermissionDenied { .. } => ErrorCode::PermissionDenied,
            WriteError::Io { .. } => ErrorCode::Internal,
        }
    }

    /// The 0005 error. `details` names the path and the reason; never the file's contents.
    pub fn to_operation_error(&self) -> OperationError {
        let details = match self {
            WriteError::Refused { input, refusal } => {
                return refusal.to_operation_error(input);
            }
            WriteError::NotMapped { path, reason } => {
                json!({ "path": path, "reason": reason.as_str() })
            }
            WriteError::IsFolder { path } => json!({ "path": path, "reason": "is_folder" }),
            WriteError::Stale {
                path,
                expected,
                current,
            } => {
                // The conflict report (decision 0010 rules 1–4): `file_changed`, settled by
                // `sync.read_script`. The caller adds the mapped Studio script and the Studio.
                return match file_resource(path) {
                    Some(resource) => ConflictReport::script(
                        ConflictReason::FileChanged,
                        resource,
                        path,
                        None,
                        None,
                    )
                    .with_expected(expected.clone())
                    .with_current(current.clone())
                    .into_error(self.to_string()),
                    None => OperationError {
                        code: ErrorCode::InvalidRequest,
                        message: format!("`{path}` can't name a resource"),
                        resource: None,
                        details: Some(json!({ "path": path, "reason": "bad_path" })),
                        retriable: false,
                    },
                };
            }
            WriteError::PermissionDenied { path } => {
                json!({ "path": path, "reason": "permission_denied" })
            }
            WriteError::Io { path, kind } => {
                json!({ "path": path, "reason": "io", "io_kind": kind.to_string() })
            }
        };
        OperationError {
            code: self.code(),
            message: self.to_string(),
            resource: None,
            details: Some(details),
            retriable: false,
        }
    }
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteError::Refused { refusal, .. } => f.write_str(&refusal.message),
            WriteError::NotMapped { path, reason } => write!(
                f,
                "`{path}` isn't a script file the project's mapping covers ({reason})"
            ),
            WriteError::IsFolder { path } => write!(f, "`{path}` is a folder"),
            WriteError::Stale { path, current, .. } => match current {
                Some(_) => write!(
                    f,
                    "`{path}` isn't at the expected revision; read it again (sync.check) before writing"
                ),
                None => write!(
                    f,
                    "`{path}` doesn't exist, so no expected revision can match; leave it out to create the file"
                ),
            },
            WriteError::PermissionDenied { path } => {
                write!(
                    f,
                    "`{path}` can't be written: permission denied or read-only"
                )
            }
            WriteError::Io { path, kind } => write!(f, "`{path}` can't be written: {kind}"),
        }
    }
}

impl std::error::Error for WriteError {}

/// A file as a resource: kind `file`, its path relative to the project folder.
fn file_resource(relative: &str) -> Option<ResourceRef> {
    Some(ResourceRef {
        kind: ResourceKind::parse("file").expect("a valid kind"),
        id: ResourceId::parse(relative).ok()?,
    })
}

/// Checks a write and writes nothing (decision 0009 rule 9, steps 1 and 2): the path is inside the
/// roots and maps to a script, and the file is at `expected` (absent file with no `expected`:
/// create; present file with no `expected`: stale).
pub fn prepare_write(
    roots: &dyn RootCheck,
    mapping: &Mapping,
    input: &str,
    expected: Option<&Revision>,
) -> Result<PreparedWrite, WriteError> {
    let resolved = roots
        .resolve(input)
        .map_err(|refusal| WriteError::Refused {
            input: input.to_string(),
            refusal,
        })?;
    let path = resolved.relative.clone();
    let script = match mapping.lookup_resolved(&resolved).mapping {
        FileMapping::Mapped(script) => script,
        FileMapping::Unmapped(reason) => return Err(WriteError::NotMapped { path, reason }),
    };
    let current = read_current(&resolved.path, &path)?;
    let before = current.as_deref().map(file_revision);
    if before.as_ref() != expected {
        return Err(WriteError::Stale {
            path,
            expected: expected.cloned(),
            current: before,
        });
    }
    Ok(PreparedWrite {
        input: input.to_string(),
        resolved,
        script,
        before,
        current,
    })
}

/// [`prepare_write`] then [`PreparedWrite::commit`].
pub fn write_script(
    roots: &dyn RootCheck,
    mapping: &Mapping,
    input: &str,
    content: &str,
    expected: Option<&Revision>,
) -> Result<WriteOutcome, WriteError> {
    prepare_write(roots, mapping, input, expected)?.commit(roots, content)
}

/// The file's bytes, or `None` when it doesn't exist; refuses a folder and a read-only file.
fn read_current(target: &Path, path: &str) -> Result<Option<Vec<u8>>, WriteError> {
    let metadata = match fs::metadata(target) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(io_error(path, err)),
    };
    if metadata.is_dir() {
        return Err(WriteError::IsFolder {
            path: path.to_string(),
        });
    }
    // A read-only file means its owner doesn't want it changed; a rename would replace it on
    // Unix all the same, so this is checked by hand.
    if metadata.permissions().readonly() {
        return Err(WriteError::PermissionDenied {
            path: path.to_string(),
        });
    }
    let bytes = fs::read(target).map_err(|err| io_error(path, err))?;
    Ok(Some(bytes))
}

fn io_error(path: &str, err: io::Error) -> WriteError {
    if err.kind() == io::ErrorKind::PermissionDenied {
        WriteError::PermissionDenied {
            path: path.to_string(),
        }
    } else {
        WriteError::Io {
            path: path.to_string(),
            kind: err.kind(),
        }
    }
}

/// A temporary file name next to `target` that no other write uses.
fn temp_path(parent: &Path, target: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(
        ".{name}.{}-{nanos}-{n}.betterstudio-tmp",
        std::process::id()
    ))
}

/// Writes a file that must not exist yet, and flushes it to disk.
fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Reads the file back after the rename. Test builds can make this fail or see other bytes, to
/// reach [`WriteOutcome::Unknown`].
fn read_back(target: &Path) -> io::Result<Vec<u8>> {
    #[cfg(test)]
    if let Some(failure) = tests::READ_BACK.with(|fail| fail.get()) {
        return test_support::fail_read_back(failure);
    }
    #[cfg(feature = "test-support")]
    if let Some(failure) = test_support::read_back_from_env() {
        return test_support::fail_read_back(failure);
    }
    fs::read(target)
}

/// Renames `from` over `to`, replacing it (on Windows too: `std::fs::rename` asks for that).
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(test)]
    if tests::FAIL_RENAME.with(|fail| fail.get()) {
        return Err(io::Error::other("test: rename fails"));
    }
    fs::rename(from, to)
}

/// The suffix every temporary file this module makes ends with, so tests can look for leftovers.
pub const TEMP_SUFFIX: &str = ".betterstudio-tmp";

/// Test-only failpoints in [`PreparedWrite::commit`], for tests that drive a daemon in another
/// process: they are read from that process's environment. Compiled only with the
/// `test-support` feature, which only test builds turn on, so a shipped daemon has none.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod test_support {
    use std::io;
    use std::time::Duration;

    /// Milliseconds a commit sleeps after its revision re-check and before its rename, so a test
    /// can prove a caller's lock keeps a second write's check out of that window.
    pub const WRITE_HOLD_MS_ENV: &str = "BETTERSTUDIO_TEST_WRITE_HOLD_MS";

    /// What the read-back after the rename sees: `fails` (an I/O error) or `differs` (other
    /// bytes), so the write ends [`super::WriteOutcome::Unknown`]. The rename itself happens.
    pub const WRITE_READ_BACK_ENV: &str = "BETTERSTUDIO_TEST_WRITE_READ_BACK";

    /// How a test makes the read-back go wrong.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ReadBackFailure {
        /// The read fails.
        Fails,
        /// The read sees other bytes than were written.
        Differs,
    }

    pub(super) fn hold_before_rename() {
        if let Some(ms) = std::env::var(WRITE_HOLD_MS_ENV)
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
        {
            std::thread::sleep(Duration::from_millis(ms));
        }
    }

    pub(super) fn read_back_from_env() -> Option<ReadBackFailure> {
        match std::env::var(WRITE_READ_BACK_ENV).ok()?.as_str() {
            "fails" => Some(ReadBackFailure::Fails),
            "differs" => Some(ReadBackFailure::Differs),
            _ => None,
        }
    }

    pub(super) fn fail_read_back(failure: ReadBackFailure) -> io::Result<Vec<u8>> {
        match failure {
            ReadBackFailure::Fails => Err(io::Error::other("test: read back fails")),
            ReadBackFailure::Differs => Ok(b"-- test: not the bytes written\n".to_vec()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    thread_local! {
        /// Makes this thread's next renames fail, to test the clean-up.
        pub(super) static FAIL_RENAME: Cell<bool> = const { Cell::new(false) };
        /// Makes this thread's next read-backs after a rename go wrong, to reach `Unknown`.
        pub(super) static READ_BACK: Cell<Option<test_support::ReadBackFailure>> =
            const { Cell::new(None) };
    }

    use super::*;
    use crate::mapping::Mapping;
    use crate::roots::Resolved;

    /// A root check that only accepts plain relative paths under one folder (no links, no `..`).
    struct Plain(PathBuf);

    impl RootCheck for Plain {
        fn resolve(&self, input: &str) -> Result<Resolved, PathRefusal> {
            Ok(Resolved {
                path: self.0.join(input),
                root_index: 0,
                relative: input.to_string(),
            })
        }
    }

    #[test]
    fn write_failed_rename_leaves_no_temporary_file_and_the_file_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        fs::create_dir_all(root.join(".betterstudio")).unwrap();
        fs::write(
            root.join(".betterstudio/sync.json"),
            r#"{ "format_version": 1, "tool": "script_sync",
                 "folders": [ { "dir": "src", "studio_path": "ServerScriptService" } ] }"#,
        )
        .unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/A.server.luau"), "old").unwrap();
        let roots = Plain(root.clone());
        let mapping = Mapping::load(&roots).unwrap();
        let expected = file_revision(b"old");
        FAIL_RENAME.with(|fail| fail.set(true));
        let err = write_script(
            &roots,
            &mapping,
            "src/A.server.luau",
            "new",
            Some(&expected),
        )
        .unwrap_err();
        FAIL_RENAME.with(|fail| fail.set(false));
        assert!(matches!(err, WriteError::Io { .. }), "{err:?}");
        assert_eq!(fs::read(root.join("src/A.server.luau")).unwrap(), b"old");
        let leftovers: Vec<_> = fs::read_dir(root.join("src"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(TEMP_SUFFIX))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    // PR 16 re-review nit: the rename happened but the read-back can't confirm it, so the write
    // is `Unknown`, not `Written`, and names why without the file's contents.
    #[test]
    fn write_an_unconfirmed_read_back_is_unknown() {
        use test_support::ReadBackFailure;
        for (failure, why) in [
            (ReadBackFailure::Fails, "couldn't be read back"),
            (ReadBackFailure::Differs, "held other bytes"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().to_path_buf();
            fs::create_dir_all(root.join(".betterstudio")).unwrap();
            fs::write(
                root.join(".betterstudio/sync.json"),
                r#"{ "format_version": 1, "tool": "script_sync",
                     "folders": [ { "dir": "src", "studio_path": "ServerScriptService" } ] }"#,
            )
            .unwrap();
            fs::create_dir_all(root.join("src")).unwrap();
            fs::write(root.join("src/A.server.luau"), "old").unwrap();
            let roots = Plain(root.clone());
            let mapping = Mapping::load(&roots).unwrap();
            let expected = file_revision(b"old");
            READ_BACK.with(|fail| fail.set(Some(failure)));
            let outcome = write_script(
                &roots,
                &mapping,
                "src/A.server.luau",
                "new",
                Some(&expected),
            );
            READ_BACK.with(|fail| fail.set(None));
            match outcome {
                Ok(WriteOutcome::Unknown {
                    path,
                    created,
                    revision_before,
                    reason,
                }) => {
                    assert_eq!(path, "src/A.server.luau");
                    assert!(!created);
                    assert_eq!(revision_before, Some(expected));
                    assert!(reason.contains(why), "{failure:?}: {reason}");
                    assert!(
                        !reason.contains("new"),
                        "no contents in the reason: {reason}"
                    );
                }
                other => panic!("{failure:?}: expected Unknown, got {other:?}"),
            }
            // The rename itself happened, and left no temporary file.
            assert_eq!(fs::read(root.join("src/A.server.luau")).unwrap(), b"new");
            let leftovers: Vec<_> = fs::read_dir(root.join("src"))
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(TEMP_SUFFIX))
                .collect();
            assert!(leftovers.is_empty(), "{leftovers:?}");
        }
    }
}
