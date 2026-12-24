//! Where the snapshot lives: one folder per computer user, outside every project and repository,
//! and how one snapshot replaces another without a lookup ever finding half of one.
//!
//! `current.json` names the snapshot in use. A new one is built in a folder of its own and only
//! then named there, in one step. Whatever isn't named there is left over and is deleted by the
//! next fetch.
//!
//! The folder can be set by hand, so it may hold other things. [`OURS`] marks one BetterStudio
//! made. Any other folder with something in it is refused before anything in it changes, and only
//! files a snapshot is made of are ever deleted.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{Error, ErrorKind, Result};
use crate::store::{DATABASE, FETCH_AGAIN, MANIFEST, NOTICES, Snapshot};

/// Overrides the folder. It must be an absolute path.
pub const FOLDER_ENV: &str = "BETTERSTUDIO_KNOWLEDGE_DIR";

/// Written first in a new or empty folder. Without it, a folder isn't BetterStudio's to change.
const OURS: &str = "BetterStudio knowledge.txt";
const OURS_TEXT: &str = "BetterStudio keeps its copy of outside sources in this folder, and deletes \
     old copies from it.\nDon't keep anything else here, and never commit or share what is in \
     it.\n";
const IGNORE: &str = ".gitignore";
/// What a snapshot's folder is called, before its id.
const SNAPSHOT: &str = "snapshot-";
/// The file a fetch downloads to, in the folder it builds in.
pub(crate) const DOWNLOAD: &str = "download";
const CURRENT: &str = "current.json";
const LOCK: &str = "fetch.lock";
/// Present while row 3b must stay out, so that a later fetch doesn't bring it back.
const NO_ENGINE_DATA: &str = "no-engine-data";
/// Everything that can be in a snapshot's folder.
const SNAPSHOT_FILES: [&str; 5] = [DATABASE, NOTICES, MANIFEST, CURRENT, DOWNLOAD];
/// What macOS and Windows put in a folder by themselves.
const CLUTTER: [&str; 3] = [".DS_Store", "desktop.ini", "Thumbs.db"];

/// `current.json`.
#[derive(Serialize, Deserialize)]
struct Current {
    snapshot: String,
}

/// The snapshot folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    root: PathBuf,
}

impl Place {
    /// This user's folder: [`FOLDER_ENV`], or the usual place for an app's own data.
    pub fn of_this_user() -> Result<Self> {
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let usual = || {
            if cfg!(windows) {
                Some(var("LOCALAPPDATA")?.join("BetterStudio"))
            } else if cfg!(target_os = "macos") {
                Some(var("HOME")?.join("Library/Application Support/BetterStudio"))
            } else {
                let data = var("XDG_DATA_HOME").filter(|path| path.is_absolute());
                Some(
                    data.or_else(|| Some(var("HOME")?.join(".local/share")))?
                        .join("betterstudio"),
                )
            }
            .map(|folder| folder.join("knowledge"))
        };
        let root = var(FOLDER_ENV).or_else(usual).ok_or_else(|| {
            Error::new(
                ErrorKind::Place,
                format!("couldn't find your user folder. Set {FOLDER_ENV} to a folder for the knowledge snapshot"),
            )
        })?;
        Self::at(root)
    }

    /// A folder, refused when it isn't absolute or is inside a repository or a project: what is
    /// fetched must never be able to reach Git (decision 0016).
    pub fn at(root: PathBuf) -> Result<Self> {
        let home = std::env::home_dir().filter(|home| home.is_absolute());
        Self::with_home(root, home.as_deref())
    }

    /// [`Place::at`] with `home` standing for the person's home folder.
    fn with_home(root: PathBuf, home: Option<&Path>) -> Result<Self> {
        let refuse = |why: String| {
            Err(Error::new(
                ErrorKind::Place,
                format!(
                    "the knowledge snapshot can't be kept in {}: {why}. Set {FOLDER_ENV} to a \
                     folder outside every project",
                    root.display()
                ),
            ))
        };
        if !root.is_absolute() {
            return refuse("it isn't an absolute path".into());
        }
        // Follow links in the part that exists, so a link can't lead into a repository.
        let real = root
            .ancestors()
            .find_map(|folder| fs::canonicalize(folder).ok())
            .unwrap_or_else(|| root.clone());
        let home = home.and_then(|home| fs::canonicalize(home).ok());
        for folder in real.ancestors().chain(root.ancestors()) {
            if folder.join(".git").exists() || holds_project(folder, home.as_deref()) {
                return refuse(format!(
                    "{} holds a project or repository",
                    folder.display()
                ));
            }
        }
        Ok(Self { root })
    }

    /// The folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether row 3b must stay out of new snapshots.
    pub fn engine_data_refused(&self) -> bool {
        self.root.join(NO_ENGINE_DATA).exists()
    }

    /// Opens the snapshot in use. A fetch that replaces it at this very moment only means looking
    /// again.
    pub fn open(&self) -> Result<Snapshot> {
        self.look(Snapshot::open)
    }

    /// Opens the snapshot in use and checks that nothing in it is damaged.
    pub fn open_checked(&self) -> Result<Snapshot> {
        self.look(|folder| {
            let snapshot = Snapshot::open(folder)?;
            snapshot.verify()?;
            Ok(snapshot)
        })
    }

    /// Opens the snapshot in use with `open`, looking again if a fetch replaces it meanwhile.
    pub(crate) fn look<T>(&self, mut open: impl FnMut(&Path) -> Result<T>) -> Result<T> {
        let mut last = None;
        for _ in 0..5 {
            let Some(id) = self.current()? else {
                return Err(Error::new(
                    ErrorKind::NoSnapshot,
                    format!("this computer has no knowledge snapshot yet. {FETCH_AGAIN}"),
                ));
            };
            match open(&self.snapshot(id)) {
                Ok(opened) => return Ok(opened),
                Err(err) if self.current()? == Some(id) => return Err(err),
                Err(err) => last = Some(err),
            }
        }
        Err(last.expect("the loop ran"))
    }

    fn snapshot(&self, id: Uuid) -> PathBuf {
        self.root.join(format!("{SNAPSHOT}{id}"))
    }

    /// Refuses a folder that holds anything BetterStudio didn't put there.
    fn check_ours(&self) -> Result<()> {
        let entries = match fs::read_dir(&self.root) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            entries => entries.and_then(Iterator::collect::<io::Result<Vec<_>>>),
        }
        .map_err(|err| Error::io("look in the knowledge folder", &err))?;
        let ours = entries.iter().any(|entry| entry.file_name() == OURS);
        let other = entries.iter().find(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let known = [OURS, IGNORE, LOCK, CURRENT, NO_ENGINE_DATA].contains(&&*name)
                || snapshot_id(&name).is_some();
            !CLUTTER.contains(&&*name) && !(ours && known)
        });
        let Some(other) = other else {
            return Ok(());
        };
        Err(Error::new(
            ErrorKind::Place,
            format!(
                "{} holds something BetterStudio didn't put there ({}), so nothing in it was \
                 changed. Set {FOLDER_ENV} to a new or empty folder",
                self.root.display(),
                other.file_name().display()
            ),
        ))
    }

    /// Whatever is in a snapshot's folder that BetterStudio didn't put there, and so never
    /// deletes. It could be a copy of the snapshot. Names a folder that can't be looked in too.
    pub fn added_by_a_person(&self) -> Result<Vec<PathBuf>> {
        let look = |folder: &Path| -> io::Result<Vec<PathBuf>> {
            fs::read_dir(folder)?
                .map(|entry| Ok(entry?.path()))
                .collect()
        };
        let failed = |err: io::Error| Error::io("look in the knowledge folder", &err);
        let mut added = Vec::new();
        for folder in look(&self.root).map_err(failed)? {
            if snapshot_id(&name_of(&folder)).is_none() {
                continue;
            }
            let files = match look(&folder) {
                Ok(files) => files,
                // Another command deleted it just now.
                Err(_) if folder.symlink_metadata().is_err() => continue,
                Err(_) => vec![folder],
            };
            added.extend(files.into_iter().filter(|file| {
                let name = name_of(file);
                !SNAPSHOT_FILES
                    .iter()
                    .chain(&CLUTTER)
                    .any(|ours| *ours == name)
            }));
        }
        added.sort();
        Ok(added)
    }

    fn current(&self) -> Result<Option<Uuid>> {
        let text = match fs::read(self.root.join(CURRENT)) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(Error::io(format!("read {CURRENT}"), &err)),
        };
        // Only an id is ever joined to the folder, so the file can't point anywhere else.
        let id = serde_json::from_slice::<Current>(&text)
            .ok()
            .and_then(|current| current.snapshot.parse::<Uuid>().ok());
        match id {
            Some(id) => Ok(Some(id)),
            None => Err(Error::new(
                ErrorKind::Damaged,
                format!("the knowledge folder's {CURRENT} is damaged. {FETCH_AGAIN}"),
            )),
        }
    }

    /// Takes the one turn to change the folder, making it first if needed. Held until dropped,
    /// also by a crash.
    pub fn change(&self) -> Result<Change<'_>> {
        self.check_ours()?;
        let failed = |err: io::Error| Error::io("make the knowledge folder", &err);
        let mut make = fs::DirBuilder::new();
        make.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(&self.root).map_err(failed)?;
        fs::write(self.root.join(OURS), OURS_TEXT).map_err(failed)?;
        // If a repository is ever made around this folder, Git still leaves it alone.
        fs::write(self.root.join(IGNORE), "*\n").map_err(failed)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join(LOCK))
            .map_err(failed)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(Error::new(
                    ErrorKind::Busy,
                    "another BetterStudio is already changing the knowledge snapshot. Wait until it \
                     is done",
                ));
            }
            Err(TryLockError::Error(err)) => {
                return Err(Error::io("lock the knowledge folder", &err));
            }
        }
        let change = Change { place: self, lock };
        // Left over from a fetch that was cut off. One still open on Windows waits for next time.
        let _ = change.delete_unused();
        Ok(change)
    }
}

/// The turn to change the snapshot folder.
#[derive(Debug)]
pub struct Change<'a> {
    place: &'a Place,
    lock: File,
}

impl Drop for Change<'_> {
    /// Closing the file isn't enough. A program that another thread is starting right now holds a
    /// copy of the open file for a moment, and with it the lock.
    fn drop(&mut self) {
        let _ = self.lock.unlock();
    }
}

/// A folder a new snapshot is built in. Deleted unless it becomes the one in use.
#[derive(Debug)]
pub struct Building {
    id: Uuid,
    folder: PathBuf,
}

impl Building {
    /// The folder to build in.
    pub fn folder(&self) -> &Path {
        &self.folder
    }
}

impl Drop for Building {
    fn drop(&mut self) {
        let _ = delete_snapshot(&self.folder);
    }
}

impl Change<'_> {
    /// A new, empty folder to build a snapshot in.
    pub fn build(&self) -> Result<Building> {
        let id = Uuid::new_v4();
        let folder = self.place.snapshot(id);
        fs::create_dir(&folder).map_err(|err| Error::io("make a folder to build in", &err))?;
        Ok(Building { id, folder })
    }

    /// Makes `built` the snapshot in use, then deletes the one before it. Returns whether nothing
    /// of it is left on disk.
    pub fn put_in_use(&self, built: Building) -> Result<bool> {
        let current = Current {
            snapshot: built.id.to_string(),
        };
        let text = serde_json::to_string(&current).expect("an id always serializes");
        let new = built.folder.join(CURRENT);
        crate::store::write_new(&new, text.as_bytes())?;
        replace(&new, &self.place.root.join(CURRENT))
            .map_err(|err| Error::io("switch to the new snapshot", &err))?;
        std::mem::forget(built);
        Ok(self.delete_unused())
    }

    /// Stops using the snapshot and deletes it. Returns whether nothing of it is left on disk.
    pub fn delete_all(&self) -> Result<bool> {
        match fs::remove_file(self.place.root.join(CURRENT)) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => {
                Err(Error::io("delete the snapshot", &err))
            }
            _ => Ok(self.delete_unused()),
        }
    }

    /// Keeps row 3b out of every later snapshot, or lets it back in.
    pub fn refuse_engine_data(&self, refuse: bool) -> Result<()> {
        let mark = self.place.root.join(NO_ENGINE_DATA);
        let done = if refuse {
            fs::write(
                mark,
                "Removed with `betterstudio knowledge remove-engine-data`.\n",
            )
        } else {
            match fs::remove_file(mark) {
                Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
                _ => Ok(()),
            }
        };
        done.map_err(|err| Error::io("save the choice about engine data", &err))
    }

    /// Whether the only snapshot on disk is the one in use.
    pub fn nothing_unused_left(&self) -> bool {
        self.delete_unused()
    }

    /// Deletes every snapshot folder that isn't in use. Only folders named like one are touched.
    fn delete_unused(&self) -> bool {
        // With a damaged current.json nothing can be read anyway, so every folder is unused.
        let current = self.place.current().unwrap_or(None);
        let Ok(entries) = fs::read_dir(&self.place.root) else {
            return false;
        };
        let mut all_gone = true;
        for entry in entries.flatten() {
            let id = snapshot_id(&entry.file_name().to_string_lossy());
            if id.is_some() && id != current {
                all_gone &= delete_snapshot(&entry.path()).is_ok();
            }
        }
        all_gone
    }
}

/// Whether `folder` has a project's `.betterstudio`. The person's home folder (`home`, with its
/// links resolved) has one too, for what they approved and chose on this computer. That one only
/// counts with a `project.json` in it, without which no folder opens as a project (decision 0006
/// rule 6). Anywhere else, `.betterstudio` alone is enough.
fn holds_project(folder: &Path, home: Option<&Path>) -> bool {
    let config = folder.join(".betterstudio");
    if !config.exists() {
        return false;
    }
    let is_home = home.is_some() && fs::canonicalize(folder).ok().as_deref() == home;
    let no_project_file = || {
        fs::symlink_metadata(config.join("project.json"))
            .is_err_and(|err| err.kind() == io::ErrorKind::NotFound)
    };
    !(is_home && no_project_file())
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// The id in a snapshot folder's name.
fn snapshot_id(name: &str) -> Option<Uuid> {
    name.strip_prefix(SNAPSHOT)?.parse().ok()
}

/// Deletes a snapshot's own files and then its folder, which stays if a person put something in
/// it. Fails only when a file of the snapshot is still there.
fn delete_snapshot(folder: &Path) -> io::Result<()> {
    for name in SNAPSHOT_FILES.iter().chain(&CLUTTER) {
        match fs::remove_file(folder.join(name)) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
    }
    let _ = fs::remove_dir(folder);
    Ok(())
}

/// Renames over a file. On Windows a reader can hold the old one for a moment.
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..40 {
        match fs::rename(from, to) {
            Err(err) if cfg!(windows) && err.kind() == io::ErrorKind::PermissionDenied => {
                std::thread::sleep(Duration::from_millis(50));
            }
            done => return done,
        }
    }
    fs::rename(from, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_turn_ends_even_if_a_starting_program_still_holds_the_lock_file() {
        let dir = tempfile::tempdir().unwrap();
        let place = Place::at(dir.path().join("knowledge")).unwrap();
        let turn = place.change().unwrap();
        // The same open file, as a program that is just starting has it.
        let copy = turn.lock.try_clone().unwrap();
        assert_eq!(place.change().unwrap_err().kind, ErrorKind::Busy);
        drop(turn);
        place.change().unwrap();
        drop(copy);
    }

    /// A home folder with what BetterStudio keeps in it, and the usual place under it.
    fn home() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("me");
        fs::create_dir_all(home.join(".betterstudio/imports")).unwrap();
        fs::write(home.join(".betterstudio/approved-skills.json"), "{}").unwrap();
        let usual = home.join("data/BetterStudio/knowledge");
        (dir, home, usual)
    }

    #[test]
    fn approvals_in_the_home_folder_dont_make_it_a_project() {
        let (_dir, home, usual) = home();
        Place::with_home(usual.clone(), Some(&home)).unwrap();
        // Also once the folder is there.
        fs::create_dir_all(&usual).unwrap();
        Place::with_home(usual.clone(), Some(&home)).unwrap();
        #[cfg(unix)]
        {
            let link = home.with_file_name("link");
            std::os::unix::fs::symlink(&home, &link).unwrap();
            Place::with_home(usual, Some(&link)).unwrap();
            Place::with_home(link.join("knowledge"), Some(&home)).unwrap();
        }
    }

    #[test]
    fn a_project_or_repository_is_refused_whatever_the_home_folder_is() {
        let refused = |root: &Path, home: Option<&Path>| {
            let err = Place::with_home(root.into(), home).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Place, "{err}");
        };
        let (_dir, home, usual) = home();
        let project = home.join("game");
        fs::create_dir_all(project.join(".betterstudio")).unwrap();
        // A project in the home folder, even one that has lost its project file.
        refused(&project.join("knowledge"), Some(&home));
        // The same folder when it isn't the home folder, or nobody knows where that is.
        refused(&usual, Some(&project));
        refused(&usual, None);
        // A project above the home folder.
        let above = home.with_file_name(".betterstudio");
        fs::create_dir(&above).unwrap();
        refused(&usual, Some(&home));
        fs::remove_dir(&above).unwrap();
        // A project that is given as the home folder.
        fs::write(project.join(".betterstudio/project.json"), "{}").unwrap();
        refused(&project.join("knowledge"), Some(&project));
        // A home folder that is a repository.
        fs::create_dir(home.join(".git")).unwrap();
        refused(&usual, Some(&home));
    }
}
