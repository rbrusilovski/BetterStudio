//! Changing files so that stopping anywhere leaves the old or the new, never a mix.

use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use betterstudio_protocol::{ErrorCode, OperationError};
use betterstudio_skill_package::read_at_most;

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
    step()?;
    wait_while_in_use(|_| fs::rename(from, to))
}

/// Tries again for up to a second while another program is in the way. `attempt` is told whether it
/// is the last.
fn wait_while_in_use<T>(attempt: impl Fn(bool) -> io::Result<T>) -> io::Result<T> {
    let ends = Instant::now() + Duration::from_secs(1);
    loop {
        let last = Instant::now() >= ends;
        match attempt(last) {
            Err(err) if is_in_use(&err) && !last => std::thread::sleep(Duration::from_millis(50)),
            done => return done,
        }
    }
}

/// While the result is kept, no program can write into the file, and we can still replace it. It is
/// "in use" if a program has it open for writing already. Only Windows can do this.
fn keep_from_writing(path: &Path) -> io::Result<Option<File>> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        const FILE_SHARE_DELETE: u32 = 4;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        let mut options = File::options();
        options
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        match options.open(path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            opened => opened.map(Some),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Ok(None)
    }
}

/// How [`Unfinished::finish_if`] went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Finish {
    Done,
    /// Something else had changed the file, and it is as that left it.
    Changed,
    /// Something else changed it at the very same moment, and something it wrote couldn't be put back.
    /// That is kept in this file.
    Unknown(PathBuf),
}

/// Whether the file has exactly these bytes, or isn't there if they are none.
fn has(path: &Path, bytes: Option<&[u8]>) -> io::Result<bool> {
    let Some(bytes) = bytes else {
        return is_there(path).map(|there| !there);
    };
    if !is_there(path)? {
        return Ok(false);
    }
    // More than it should have is a change too.
    let now = read_at_most(path, bytes.len())?;
    Ok(now.as_deref() == Some(bytes))
}

/// Gives `new` the name `to`, which nothing has.
fn make(new: &Path, to: &Path) -> io::Result<Finish> {
    // Unlike a rename, this never replaces a file that something else made just now.
    match fs::hard_link(new, to) {
        Ok(()) => Ok(Finish::Done),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(Finish::Changed),
        // Some disks have no links.
        Err(_) => fs::rename(new, to).map(|()| Finish::Done),
    }
}

/// How long another program gets to go on with a save that it had begun.
#[cfg(any(target_os = "linux", target_os = "macos"))]
const HALFWAY: Duration = Duration::from_millis(20);

/// Puts `new`, with the bytes `ours`, in the place of `to`, which was seen to have the bytes
/// `before`. Another program can still change it after that look, so the two files are swapped in one
/// step, and what came out is looked at. If it is a change of someone's, it goes back. What then
/// comes out is looked at too, because they may have written once more, over ours.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn swap(new: &Path, to: &Path, before: &[u8], ours: &[u8]) -> io::Result<Finish> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use rustix::io::Errno;

    let swap = || renameat_with(CWD, new, CWD, to, RenameFlags::EXCHANGE);
    match swap() {
        Ok(()) => {}
        Err(Errno::NOENT) => return Ok(Finish::Changed),
        // Not every disk can do it.
        Err(err)
            if [Errno::INVAL, Errno::NOSYS, Errno::NOTSUP, Errno::OPNOTSUPP].contains(&err) =>
        {
            return fs::rename(new, to).map(|()| Finish::Done);
        }
        Err(err) => return Err(err.into()),
    }
    let mut looked = step().and_then(|()| has(new, Some(before)));
    if let Ok(true) = looked {
        // A program that is halfway through saving the file goes on writing into the one that came
        // out. We may have read just the first half ourselves.
        std::thread::sleep(HALFWAY);
        looked = step().and_then(|()| has(new, Some(before)));
    }
    if let Ok(true) = looked {
        return Ok(Finish::Done);
    }
    if swap().is_err() || !matches!(has(new, Some(ours)), Ok(true)) {
        return Ok(Finish::Unknown(new.into()));
    }
    looked.map(|_| Finish::Changed)
}

/// The same for Windows, where [`keep_from_writing`] keeps other programs out, and for any system
/// that can't swap.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn swap(new: &Path, to: &Path, _before: &[u8], _ours: &[u8]) -> io::Result<Finish> {
    fs::rename(new, to).map(|()| Finish::Done)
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

    /// Replaces the file `to`, which must have the bytes `before`, or not be there if that is none.
    /// If something else changed it, that stays. `ours` is what was written here.
    pub fn finish_if(
        mut self,
        to: &Path,
        before: Option<&[u8]>,
        ours: &[u8],
    ) -> io::Result<Finish> {
        // It looks again at each attempt, because the program we wait for may change the file.
        let finish = wait_while_in_use(|last| {
            // Some disks, such as many USB sticks, replace no file that is open, even by us. And a
            // program may keep the file open for writing and still let us replace it. So the last
            // attempt goes without.
            let _kept = if last { None } else { keep_from_writing(to)? };
            if !has(to, before)? {
                return Ok(Finish::Changed);
            }
            step()?;
            match before {
                None => make(self.path(), to),
                Some(before) => swap(self.path(), to, before, ours),
            }
        })?;
        if let Finish::Unknown(theirs) = &finish {
            // Under a name that no later change removes.
            let kept = theirs.with_file_name(format!(".kept-{}", uuid::Uuid::new_v4()));
            let kept = match fs::rename(theirs, &kept) {
                Ok(()) => kept,
                Err(_) => theirs.clone(),
            };
            self.path = None;
            return Ok(Finish::Unknown(kept));
        }
        Ok(finish)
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

/// How the name of something half made starts.
const NEW: &str = ".new-";

/// A name in `folder` for something half made, which nothing reads.
pub(crate) fn new_name(folder: &Path) -> PathBuf {
    folder.join(format!("{NEW}{}", uuid::Uuid::new_v4()))
}

/// Starts a change in `folder`, which is in a folder of ours: makes both, waits for its turn and
/// removes what a stopped change left. `what` names the folder in a message.
pub(crate) fn start(folder: &Path, what: &str) -> Result<Turn, OperationError> {
    let made = folder.parent().map_or(Ok(()), make_folder);
    made.and_then(|()| make_folder(folder))
        .map_err(|err| failed(&format!("{what} can't be used"), &err))?;
    let turn = turn(&folder.join(".lock"), WAIT)?;
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(NEW) {
            remove(&entry.path());
        }
    }
    Ok(turn)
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

/// Lets the same people use `new` as the file `old`, if that is there. Windows has that from the
/// folder.
pub(crate) fn copy_mode(old: &Path, new: &Path) -> io::Result<()> {
    if cfg!(unix) && is_there(old)? {
        let meta = fs::symlink_metadata(old)?;
        if meta.is_file() {
            fs::set_permissions(new, meta.permissions())?;
        }
    }
    Ok(())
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
