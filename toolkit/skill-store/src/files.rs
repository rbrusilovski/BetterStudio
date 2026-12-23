//! Changing files so that stopping anywhere leaves the old or the new, never a mix.

use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use betterstudio_protocol::{ErrorCode, OperationError};

use crate::problem::{failed, problem};

/// Every change to the disk goes through here first, so that a test can stop or fail at each one.
fn step() -> io::Result<()> {
    #[cfg(feature = "test-support")]
    test_steps::take()?;
    Ok(())
}

/// Stops or fails a change at its nth step, for tests.
#[cfg(feature = "test-support")]
pub mod test_steps {
    use std::cell::Cell;
    use std::io;

    /// What happens at the chosen step.
    pub enum Then {
        /// The program is gone at once, as when it is killed.
        Abort,
        /// The disk is full.
        Fail,
        /// Something else happens just then.
        Do(Box<dyn FnOnce()>),
    }

    thread_local! {
        static LEFT: Cell<Option<(usize, Then)>> = const { Cell::new(None) };
    }

    /// Chooses a step of this thread's next changes: 0 is the first.
    pub fn at(nth: usize, then: Then) {
        LEFT.set(Some((nth, then)));
    }

    /// Chooses none, and says whether the chosen step was never reached.
    pub fn clear() -> bool {
        LEFT.take().is_some()
    }

    pub(super) fn take() -> io::Result<()> {
        match LEFT.take() {
            Some((0, Then::Abort)) => std::process::abort(),
            Some((0, Then::Fail)) => Err(io::ErrorKind::StorageFull.into()),
            Some((0, Then::Do(what))) => {
                what();
                Ok(())
            }
            Some((left, then)) => {
                LEFT.set(Some((left - 1, then)));
                Ok(())
            }
            None => Ok(()),
        }
    }
}

/// Whether something has this name. A link counts, wherever it leads.
pub(crate) fn is_there(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

/// Makes sure that `folder` is there and is a real folder: a link could lead outside the project.
pub(crate) fn make_folder(folder: &Path) -> io::Result<()> {
    if !is_there(folder)? {
        step()?;
        match private_folder().create(folder) {
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            made => made?,
        }
    }
    if fs::symlink_metadata(folder)?.is_dir() {
        return Ok(());
    }
    let name = folder.file_name().unwrap_or_default().display();
    Err(io::Error::other(format!("{name} isn't a real folder")))
}

/// Only the person's own account may look into folders made here, where the system has that.
fn private_folder() -> fs::DirBuilder {
    #[allow(unused_mut)]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
}

/// Writes a file that must not be there yet, and waits until the disk has it.
pub(crate) fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    step()?;
    let mut file = File::options().write(true).create_new(true).open(path)?;
    // Between the two, so a test can leave an empty file behind.
    step()?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Whether another program has the file open in a way that keeps us out, which only Windows does. A
/// virus scanner does so for a moment.
pub(crate) fn is_in_use(err: &io::Error) -> bool {
    /// Access denied, which a folder with an open file in it gives, a sharing violation and a lock
    /// violation.
    const CODES: [i32; 3] = [5, 32, 33];
    cfg!(windows) && err.raw_os_error().is_some_and(|code| CODES.contains(&code))
}

/// Gives a file or folder another name, over a file that has it. Waits up to a second for another
/// program that has one of them open.
pub(crate) fn rename(from: &Path, to: &Path) -> io::Result<()> {
    rename_if(from, to, || Some(true)).map(drop)
}

/// The same, but the other program may change the file while we wait for it. So `same` looks again
/// after each wait whether it is as before, or gives nothing if that can't be told yet. If it isn't,
/// nothing is done and the answer is `false`.
fn rename_if(from: &Path, to: &Path, same: impl Fn() -> Option<bool>) -> io::Result<bool> {
    step()?;
    let ends = Instant::now() + Duration::from_secs(1);
    let mut ready = true;
    let mut in_use = None;
    loop {
        if ready {
            match fs::rename(from, to) {
                Err(err) if is_in_use(&err) => in_use = Some(err),
                done => return done.map(|()| true),
            }
        }
        if Instant::now() >= ends {
            return Err(in_use.unwrap_or_else(|| io::ErrorKind::TimedOut.into()));
        }
        std::thread::sleep(Duration::from_millis(50));
        ready = match same() {
            Some(false) => return Ok(false),
            same => same.is_some(),
        };
    }
}

/// Something half made, which is removed again unless its [`Unfinished::finish`] works.
pub(crate) struct Unfinished {
    path: Option<PathBuf>,
}

impl Unfinished {
    /// `path` has a name nothing reads.
    pub fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    pub fn path(&self) -> &Path {
        self.path.as_deref().unwrap_or(Path::new(""))
    }

    pub fn finish(mut self, to: &Path) -> io::Result<()> {
        rename(self.path(), to)?;
        self.path = None;
        Ok(())
    }

    /// See [`rename_if`].
    pub fn finish_if(mut self, to: &Path, same: impl Fn() -> Option<bool>) -> io::Result<bool> {
        let done = rename_if(self.path(), to, same)?;
        if done {
            self.path = None;
        }
        Ok(done)
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        // What can't be removed now is removed by a later change.
        if let Some(path) = &self.path {
            remove(path);
        }
    }
}

/// Removes a file or a folder with all in it, as far as it can. A link is removed, not followed.
pub(crate) fn remove(path: &Path) {
    let _ = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        // Windows removes a link to a folder as a folder. That takes the link, never what it leads to.
        Ok(_) => fs::remove_file(path).or_else(|_| fs::remove_dir(path)),
        Err(_) => return,
    };
}

/// Replaces `target`, or makes it, in one step. `temp` is a new name on the same disk.
pub(crate) fn replace(temp: PathBuf, target: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = Unfinished::new(temp);
    write_new(temp.path(), bytes)?;
    temp.finish(target)
}

/// How long a change waits for another one.
pub(crate) const WAIT: Duration = Duration::from_secs(10);

/// Held while a change goes on, so that changes from any program go one at a time. The system lets
/// go of it when the program ends, however it ends.
pub(crate) struct Turn(#[allow(dead_code)] File);

/// Waits for the turn that the file `path` stands for. The file stays: removing it would let two in.
pub(crate) fn turn(path: &Path, wait: Duration) -> Result<Turn, OperationError> {
    let what = "changes to skills can't be kept apart";
    if is_there(path).map_err(|err| failed(what, &err))?
        && !fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
    {
        return Err(failed(what, &io::Error::other("their lock isn't a file")));
    }
    let open = || {
        step()?;
        let mut options = File::options();
        options.read(true).write(true).create(true).open(path)
    };
    let file = open().map_err(|err| failed(what, &err))?;
    let ends = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Turn(file)),
            Err(TryLockError::Error(err)) => return Err(failed(what, &err)),
            Err(TryLockError::WouldBlock) if Instant::now() < ends => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(TryLockError::WouldBlock) => {
                return Err(OperationError {
                    retriable: true,
                    ..problem(
                        ErrorCode::Timeout,
                        "busy",
                        format!(
                            "another change to skills was still going on after {} s, so this one \
                             did nothing. Try again",
                            wait.as_secs()
                        ),
                    )
                });
            }
        }
    }
}
