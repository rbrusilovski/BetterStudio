//! Where the snapshot lives: one folder per computer user, outside every project and repository,
//! and how one snapshot replaces another without a lookup ever finding half of one.
//!
//! `current.json` names the snapshot in use, and up to two more: the one that was in use before it,
//! and one that a person has fetched and not used yet. A new one is built in a folder of its own and
//! only then named there. Every change of what is what is one rename of that file, so it can't be
//! seen half done. Whatever isn't named there is left over and is deleted by the next change.
//!
//! An older BetterStudio reads and writes only the name of the one in use, and its fetch deletes
//! the other two. So a name whose folder is gone is no damage: that copy just isn't there any more.
//! Only when a whole copy without a name could be the one it means can the name be wrong: see
//! [`Place::check_names`].
//!
//! The folder can be set by hand, so it may hold other things. [`OURS`] marks one BetterStudio
//! made. Any other folder with something in it is refused before anything in it changes, and only
//! files a snapshot is made of are ever deleted.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::error::{Error, ErrorKind, Result};
use crate::store::{DATABASE, FETCH_AGAIN, MANIFEST, NOTICES, Snapshot, damaged, file_sha256};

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
/// The file a fetch downloads to, in the folder it builds in. It stays there, empty, until the next
/// `current.json` is written in the same folder: see [`UNFINISHED`].
pub(crate) const DOWNLOAD: &str = "download";
const CURRENT: &str = "current.json";
const LOCK: &str = "fetch.lock";
/// A folder with one of these in it never had a name, so nobody loses it. The rename that gives a
/// copy its name takes `current.json` out of the copy's folder, so there is no moment at which a
/// copy has both a name and such a file, or neither. An older BetterStudio knows them too, so it can
/// delete such a folder.
const UNFINISHED: [&str; 2] = [DOWNLOAD, CURRENT];
/// Present while row 3b must stay out, so that a later fetch doesn't bring it back.
const NO_ENGINE_DATA: &str = "no-engine-data";
/// Everything that can be in a snapshot's folder.
const SNAPSHOT_FILES: [&str; 5] = [DATABASE, NOTICES, MANIFEST, CURRENT, DOWNLOAD];
/// What macOS and Windows put in a folder by themselves.
const CLUTTER: [&str; 3] = [".DS_Store", "desktop.ini", "Thumbs.db"];

/// `current.json`. An older BetterStudio knows only `snapshot`, reads past the rest and leaves it
/// out when it writes. The rest can't make the one in use unreadable, whatever it holds.
#[derive(Serialize, Deserialize)]
struct Current {
    snapshot: String,
    /// As in [`Kept`].
    #[serde(default, skip_serializing_if = "Value::is_null")]
    passed: Value,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    before: Value,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    waiting: Value,
    /// Anything else is a name that somebody or something spoiled.
    #[serde(flatten)]
    unknown: serde_json::Map<String, Value>,
}

/// A copy that isn't in use, and the hash of its manifest when it was put aside. The manifest holds
/// the hashes of the other files, so nothing in the copy can change unseen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    snapshot: String,
    manifest_sha256: String,
    /// The content id with which it passed the comparison on this computer, if it did
    /// ([`crate::worse`]). It stands here and not in the copy, so that a copy gets it in the same step
    /// that puts it in use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    passed: Option<String>,
}

impl Kept {
    fn id(&self) -> Option<Uuid> {
        self.snapshot.parse().ok()
    }
}

/// The two copies that aren't in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spare {
    /// The one that was in use before.
    Before,
    /// The one that was fetched and not used yet, or that somebody went back from.
    Waiting,
}

/// What each copy on this computer is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Copies {
    in_use: Option<Uuid>,
    /// As in [`Kept`], of the one in use.
    passed: Option<String>,
    before: Option<Kept>,
    waiting: Option<Kept>,
    /// Something stands where another copy should be named, and nobody can tell which one.
    unclear: bool,
}

impl Copies {
    fn spare(&self, which: Spare) -> Option<&Kept> {
        match which {
            Spare::Before => self.before.as_ref(),
            Spare::Waiting => self.waiting.as_ref(),
        }
    }

    fn ids(&self) -> impl Iterator<Item = Uuid> {
        let spares = [&self.before, &self.waiting].into_iter().flatten();
        self.in_use.into_iter().chain(spares.filter_map(Kept::id))
    }
}

/// Nothing was fetched yet.
pub(crate) fn no_snapshot() -> Error {
    Error::new(
        ErrorKind::NoSnapshot,
        format!("this computer has no knowledge snapshot yet. {FETCH_AGAIN}"),
    )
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
        let Some(real) = follow_links(&root) else {
            return refuse("it goes back out of a folder that isn't there".into());
        };
        let home = std::env::home_dir().filter(|home| home.is_absolute());
        if let Some(folder) = projects_above(&root, &real, home.as_deref()).first() {
            return refuse(format!(
                "{} holds a project or repository",
                folder.display()
            ));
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
        self.look(|folder, _| Snapshot::open(folder))
    }

    /// Opens the snapshot in use and checks that nothing in it is damaged.
    pub fn open_checked(&self) -> Result<Snapshot> {
        self.look(|folder, _| {
            let snapshot = Snapshot::open(folder)?;
            snapshot.verify()?;
            Ok(snapshot)
        })
    }

    /// Opens the snapshot in use with `open`, looking again if a fetch replaces it meanwhile. `open`
    /// also gets the content id that passed the comparison, for [`Manifest::is_checked`].
    ///
    /// [`Manifest::is_checked`]: crate::store::Manifest::is_checked
    pub(crate) fn look<T>(
        &self,
        mut open: impl FnMut(&Path, Option<&str>) -> Result<T>,
    ) -> Result<T> {
        let mut last = None;
        for _ in 0..5 {
            let copies = self.copies()?;
            let Some(id) = copies.in_use else {
                return Err(no_snapshot());
            };
            match open(&self.snapshot(id), copies.passed.as_deref()) {
                Ok(opened) => return Ok(opened),
                Err(err) if self.current()? == Some(id) => return Err(err),
                Err(err) => last = Some(err),
            }
        }
        Err(last.expect("the loop ran"))
    }

    /// Opens a copy that isn't in use and checks that it is still what it was when it was put aside.
    /// `None` when there is none.
    pub fn open_spare(&self, which: Spare) -> Result<Option<Snapshot>> {
        let mut last = None;
        for _ in 0..5 {
            let copies = self.copies()?;
            let Some(kept) = copies.spare(which) else {
                return Ok(None);
            };
            match self.open_kept(kept) {
                Ok(opened) => return Ok(opened),
                // Another command changed what is what just now.
                Err(err) if self.copies()? != copies => last = Some(err),
                Err(err) => return Err(err),
            }
        }
        Err(last.expect("the loop ran"))
    }

    fn open_kept(&self, kept: &Kept) -> Result<Option<Snapshot>> {
        let Some(folder) = kept.id().map(|id| self.snapshot(id)) else {
            return Ok(None);
        };
        if !folder.exists() {
            return Ok(None);
        }
        let snapshot = Snapshot::open(&folder)?;
        snapshot.verify()?;
        if snapshot.manifest_sha256() != kept.manifest_sha256 {
            return Err(damaged(format!(
                "its {MANIFEST} was changed since it was put aside"
            )));
        }
        Ok(Some(snapshot))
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

    /// Which copy is in use, if any.
    pub(crate) fn current(&self) -> Result<Option<Uuid>> {
        Ok(self.copies()?.in_use)
    }

    /// What `current.json` says. Nothing in use when there is no such file.
    pub(crate) fn copies(&self) -> Result<Copies> {
        let text = match fs::read(self.root.join(CURRENT)) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Copies::default()),
            Err(err) => return Err(Error::io(format!("read {CURRENT}"), &err)),
        };
        // Only an id is ever joined to the folder, so the file can't point anywhere else.
        let read = serde_json::from_slice::<Current>(&text).ok();
        let named = read.and_then(|read| Some((read.snapshot.parse::<Uuid>().ok()?, read)));
        let Some((in_use, read)) = named else {
            return Err(Error::new(
                ErrorKind::Damaged,
                format!("the knowledge folder's {CURRENT} is damaged. {FETCH_AGAIN}"),
            ));
        };
        let mut unclear = !read.unknown.is_empty();
        let mut kept = |value: Value| {
            let named = !value.is_null();
            let kept = serde_json::from_value::<Kept>(value).ok();
            let kept = kept.filter(|kept| kept.id().is_some());
            unclear |= named && kept.is_none();
            kept
        };
        let (before, waiting) = (kept(read.before), kept(read.waiting));
        Ok(Copies {
            in_use: Some(in_use),
            passed: read.passed.as_str().map(String::from),
            before,
            waiting,
            unclear,
        })
    }

    /// Refuses when nobody can tell which copy is which: `current.json` can't be read, or it names a
    /// copy that isn't there while a whole one without a name could be it. Then nothing may be
    /// deleted, except by a fetch, which puts a new copy in place first, and by a removal of the
    /// engine data.
    pub fn check_names(&self) -> Result<()> {
        if self.names_are_clear()? {
            return Ok(());
        }
        Err(Error::new(
            ErrorKind::Damaged,
            format!(
                "the knowledge folder's {CURRENT} is missing or damaged, so nobody can tell which \
                 copy is which. Nothing was deleted. {FETCH_AGAIN}: it gets a new copy, and deletes \
                 those that have no name any more"
            ),
        ))
    }

    fn names_are_clear(&self) -> Result<bool> {
        let read = || match self.copies() {
            Err(err) if err.kind == ErrorKind::Damaged => Ok(None),
            copies => copies.map(Some),
        };
        let mut copies = read()?;
        for _ in 0..5 {
            let Some(named) = &copies else {
                return Ok(false);
            };
            let is_lost = |id| !self.snapshot(id).exists();
            let in_use_is_lost = named.in_use.is_none_or(is_lost);
            let lost: Vec<&Kept> = [&named.before, &named.waiting]
                .into_iter()
                .flatten()
                .filter(|kept| kept.id().is_some_and(is_lost))
                .collect();
            // A fetch by an older BetterStudio deletes the other two and changes their names only
            // when it is done. What it leaves when it is stopped is neither of them.
            let may_be_lost = |id: Uuid| {
                let manifest = file_sha256(&self.snapshot(id).join(MANIFEST));
                in_use_is_lost
                    || manifest.is_ok_and(|of| lost.iter().any(|kept| kept.manifest_sha256 == of))
            };
            let mut nameless = self.whole_copies()?;
            nameless.retain(|id| !named.ids().any(|named| named == *id));
            let clear = !named.unclear && !nameless.into_iter().any(may_be_lost);
            // Another command may have changed what is what since the names were read.
            let now = read()?;
            if clear || now == copies {
                return Ok(clear);
            }
            copies = now;
        }
        Ok(false)
    }

    /// The snapshots that were built to the end and may have had a name.
    fn whole_copies(&self) -> Result<Vec<Uuid>> {
        let entries = match fs::read_dir(&self.root) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries.map_err(|err| Error::io("look in the knowledge folder", &err))?,
        };
        let ids = entries
            .flatten()
            .filter_map(|entry| snapshot_id(&entry.file_name().to_string_lossy()));
        let whole = |id: &Uuid| {
            let has = |name| self.snapshot(*id).join(name).exists();
            has(MANIFEST) && has(DATABASE) && !UNFINISHED.into_iter().any(has)
        };
        Ok(ids.filter(whole).collect())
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
        change.clear_up();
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
    /// Clears up after a command that was cut off. A copy still open on Windows waits for next time.
    fn clear_up(&self) {
        let named: Vec<Uuid> = match self.place.copies() {
            Ok(copies) => copies.ids().collect(),
            Err(_) => Vec::new(),
        };
        // A copy with a name is finished, whatever put such a file there.
        for (id, name) in named
            .iter()
            .flat_map(|id| UNFINISHED.map(|name| (id, name)))
        {
            let _ = fs::remove_file(self.place.snapshot(*id).join(name));
        }
        if self.place.check_names().is_ok() {
            let _ = self.delete_unused();
            return;
        }
        // Whatever the names say, nobody loses a copy that never had one.
        for entry in fs::read_dir(&self.place.root)
            .into_iter()
            .flatten()
            .flatten()
        {
            let id = snapshot_id(&entry.file_name().to_string_lossy());
            let unnamed = id.is_some_and(|id| !named.contains(&id));
            let unfinished = |name| entry.path().join(name).exists();
            if unnamed && UNFINISHED.into_iter().any(unfinished) {
                let _ = delete_snapshot(&entry.path());
            }
        }
    }

    /// A new folder to build a snapshot in, marked as unfinished until the copy gets its name.
    pub fn build(&self) -> Result<Building> {
        let id = Uuid::new_v4();
        let folder = self.place.snapshot(id);
        let failed = |err: io::Error| Error::io("make a folder to build in", &err);
        fs::create_dir(&folder).map_err(failed)?;
        let building = Building { id, folder };
        File::create(building.folder.join(DOWNLOAD)).map_err(failed)?;
        Ok(building)
    }

    /// Makes `built` the snapshot in use, in place of the one that is, which is deleted. So is one
    /// that waits. The one from before stays. Returns whether nothing of what was replaced is left
    /// on disk.
    pub fn put_in_use(&self, built: Building) -> Result<bool> {
        let was = match self.place.copies() {
            Err(err) if err.kind == ErrorKind::Damaged => Copies::default(),
            was => was?,
        };
        let to = Copies {
            in_use: Some(built.id),
            // It says for which content, so it can't count for any other.
            passed: was.passed,
            before: was.before,
            ..Copies::default()
        };
        self.switch(&to, &built)?;
        std::mem::forget(built);
        Ok(self.delete_unused())
    }

    /// Keeps `built` beside the snapshot in use, as the one `which` says, in place of what was
    /// there. Returns whether nothing of what was replaced is left on disk.
    pub fn put_aside(&self, built: Building, which: Spare) -> Result<bool> {
        let kept = Some(Kept {
            snapshot: built.id.to_string(),
            manifest_sha256: file_sha256(&built.folder.join(MANIFEST))?,
            passed: None,
        });
        let mut to = self.place.copies()?;
        match which {
            Spare::Before => to.before = kept,
            Spare::Waiting => to.waiting = kept,
        }
        self.switch(&to, &built)?;
        std::mem::forget(built);
        Ok(self.delete_unused())
    }

    /// Whether there is a copy that isn't in use and that `which` says.
    pub fn has(&self, which: Spare) -> Result<bool> {
        let copies = self.place.copies()?;
        let id = copies.spare(which).and_then(Kept::id);
        Ok(id.is_some_and(|id| self.place.snapshot(id).exists()))
    }

    /// Uses the copy that `which` says. The one in use so far takes the other's place: it is the
    /// one before after an update, and waits after going back, unless `newer_waits`. It is deleted
    /// instead when it is damaged, which `in_use` being `None` says. Otherwise that is the hash of
    /// its manifest. `passed` is the content id of the copy to use, when it just passed the
    /// comparison. One that passed it before keeps that.
    pub fn use_spare(
        &self,
        which: Spare,
        in_use: Option<String>,
        newer_waits: bool,
        passed: Option<String>,
    ) -> Result<bool> {
        let was = self.place.copies()?;
        let left = in_use.zip(was.in_use).map(|(manifest_sha256, id)| Kept {
            snapshot: id.to_string(),
            manifest_sha256,
            passed: was.passed.clone(),
        });
        let (before, waiting) = match which {
            Spare::Waiting => (left.or(was.before.clone()), None),
            Spare::Before if newer_waits => (None, was.waiting.clone()),
            Spare::Before => (None, left),
        };
        let to = Copies {
            in_use: was.spare(which).and_then(Kept::id),
            passed: passed.or_else(|| was.spare(which)?.passed.clone()),
            before,
            waiting,
            unclear: false,
        };
        self.switch(&to, &self.build()?)?;
        Ok(self.delete_unused())
    }

    /// Deletes a copy that isn't in use, if there is one. Its files go first: on a full disk that
    /// makes the room that saying so takes. Returns whether nothing of it is left on disk.
    pub fn delete_spare(&self, which: Spare) -> Result<bool> {
        let mut to = match self.place.copies() {
            // Then no copy has a name any more. What the caller puts in place clears up.
            Err(err) if err.kind == ErrorKind::Damaged => return Ok(true),
            copies => copies?,
        };
        let gone = match which {
            Spare::Before => to.before.take(),
            Spare::Waiting => to.waiting.take(),
        };
        let Some(gone) = gone else {
            return Ok(true);
        };
        let deleted = match gone.id() {
            Some(id) if !to.ids().any(|kept| kept == id) => {
                delete_snapshot(&self.place.snapshot(id)).is_ok()
            }
            _ => true,
        };
        self.switch(&to, &self.build()?)?;
        Ok(deleted)
    }

    /// Writes `current.json` in one step: whoever reads it finds what was there or `to`. The new
    /// one is made in the folder of `from`: the copy that gets its name with this, or a folder just
    /// for this when none does. Not beside `current.json`, because an older BetterStudio refuses a
    /// folder with a file in it that it doesn't know, and not in a copy that has a name already:
    /// stopped here, that one would look [`UNFINISHED`].
    fn switch(&self, to: &Copies, from: &Building) -> Result<()> {
        let id = to.in_use.expect("a copy is in use whenever this is called");
        // A name that leads nowhere isn't written again. Beside a copy that couldn't be deleted it
        // would look like that one's.
        let is_there = |kept: &&Kept| {
            let folder = kept.id().map(|id| self.place.snapshot(id));
            folder.is_some_and(|folder| folder.try_exists().unwrap_or(true))
        };
        let value = |kept: &Option<Kept>| serde_json::json!(kept.as_ref().filter(is_there));
        let current = Current {
            snapshot: id.to_string(),
            passed: serde_json::json!(to.passed),
            before: value(&to.before),
            waiting: value(&to.waiting),
            unknown: serde_json::Map::new(),
        };
        let text = serde_json::to_string(&current).expect("ids always serialize");
        let folder = &from.folder;
        let new = folder.join(CURRENT);
        crate::store::write_new(&new, text.as_bytes())?;
        // From here on `current.json` marks the folder as unfinished.
        fs::remove_file(folder.join(DOWNLOAD))
            .map_err(|err| Error::io("finish the new copy", &err))?;
        // What is named must be on disk before its name is, also when the power goes.
        flush_folder(folder);
        flush_folder(&self.place.root);
        replace(&new, &self.place.root.join(CURRENT))
            .map_err(|err| Error::io("switch between the copies", &err))?;
        flush_folder(&self.place.root);
        Ok(())
    }

    /// Stops using every copy and deletes them. Returns whether nothing of them is left on disk.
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

    /// Whether there is a snapshot that was written to the end, named or not.
    pub fn any_copy(&self) -> Result<bool> {
        Ok(!self.place.whole_copies()?.is_empty())
    }

    /// Whether every snapshot on disk is one that `current.json` names.
    pub fn nothing_unused_left(&self) -> bool {
        self.delete_unused()
    }

    /// Deletes every snapshot folder that `current.json` doesn't name, all of them when it can't be
    /// read: see [`Place::check_names`]. Only folders named like one are touched.
    fn delete_unused(&self) -> bool {
        let kept: Vec<Uuid> = match self.place.copies() {
            Ok(copies) => copies.ids().collect(),
            // Then nothing can be read anyway, so every folder is unused.
            Err(err) if err.kind == ErrorKind::Damaged => Vec::new(),
            Err(_) => return false,
        };
        let Ok(entries) = fs::read_dir(&self.place.root) else {
            return false;
        };
        let mut all_gone = true;
        for entry in entries.flatten() {
            let id = snapshot_id(&entry.file_name().to_string_lossy());
            if id.is_some_and(|id| !kept.contains(&id)) {
                all_gone &= delete_snapshot(&entry.path()).is_ok();
            }
        }
        all_gone
    }
}

/// `path` with the links in the part that exists followed, so a link can't lead into a repository
/// unseen. `None` when the part that doesn't exist has `..` in it: once the missing folder is made,
/// that could lead anywhere.
fn follow_links(path: &Path) -> Option<PathBuf> {
    let (there, real) = path
        .ancestors()
        .find_map(|folder| Some((folder, fs::canonicalize(folder).ok()?)))
        .unwrap_or_else(|| (path, path.to_path_buf()));
    let missing = path.strip_prefix(there).unwrap_or(path);
    let goes_back = missing.components().any(|c| c == Component::ParentDir);
    (!goes_back).then(|| real.join(missing))
}

/// Every folder at or above `root` that holds a repository or a project, nearest first. `real` is
/// `root` with its links followed, and `home` the person's home folder.
fn projects_above(root: &Path, real: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let home = home.and_then(|home| fs::canonicalize(home).ok());
    real.ancestors()
        .chain(root.ancestors())
        .filter(|folder| folder.join(".git").exists() || holds_project(folder, home.as_deref()))
        .map(Path::to_path_buf)
        .collect()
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

/// Waits until the names in `folder` are on disk. Windows has no such thing for a folder, and a
/// system that refuses is no reason to stop.
fn flush_folder(folder: &Path) {
    if cfg!(unix) {
        let _ = File::open(folder).and_then(|folder| folder.sync_all());
    }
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

    /// A home folder with what BetterStudio keeps in it, inside a folder of the test's own.
    fn home() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap().join("me");
        fs::create_dir_all(home.join(".betterstudio/imports")).unwrap();
        fs::write(home.join(".betterstudio/approved-skills.json"), "{}").unwrap();
        (dir, home)
    }

    /// What [`Place::at`] would refuse `root` for if `home` were the home folder. Only what is in
    /// `dir` counts: on Windows the folder for temporary files is in the person's real home folder,
    /// which isn't the home folder here and may hold approvals too.
    fn above(dir: &tempfile::TempDir, root: &Path, home: Option<&Path>) -> Vec<PathBuf> {
        let real = follow_links(root).unwrap();
        let mut found = projects_above(root, &real, home);
        let ours = dir.path().canonicalize().unwrap();
        found.retain(|folder| folder.starts_with(&ours));
        found.dedup();
        found
    }

    const NOTHING: [&Path; 0] = [];

    #[test]
    fn approvals_in_the_home_folder_dont_make_it_a_project() {
        let (dir, home) = home();
        let usual = home.join("data/BetterStudio/knowledge");
        assert_eq!(above(&dir, &usual, Some(&home)), NOTHING);
        // Also once the folder is there.
        fs::create_dir_all(&usual).unwrap();
        assert_eq!(above(&dir, &usual, Some(&home)), NOTHING);
        #[cfg(unix)]
        {
            let link = home.with_file_name("link");
            std::os::unix::fs::symlink(&home, &link).unwrap();
            assert_eq!(above(&dir, &usual, Some(&link)), NOTHING);
            assert_eq!(above(&dir, &link.join("knowledge"), Some(&home)), NOTHING);
        }
    }

    #[test]
    fn a_project_or_repository_is_refused_whatever_the_home_folder_is() {
        let (dir, home) = home();
        let usual = home.join("data/BetterStudio/knowledge");
        let project = home.join("game");
        fs::create_dir_all(project.join(".betterstudio")).unwrap();
        let in_project = project.join("knowledge");
        // A project in the home folder, even one that has lost its project file.
        assert_eq!(above(&dir, &in_project, Some(&home)), [&*project]);
        // The home folder's own when another folder is the home folder, or nobody knows which.
        assert_eq!(above(&dir, &usual, Some(&project)), [&*home]);
        assert_eq!(above(&dir, &usual, None), [&*home]);
        // A project above the home folder.
        let outer = home.parent().unwrap();
        fs::create_dir(outer.join(".betterstudio")).unwrap();
        assert_eq!(above(&dir, &usual, Some(&home)), [outer]);
        fs::remove_dir(outer.join(".betterstudio")).unwrap();
        // A home folder that is a repository.
        fs::create_dir(home.join(".git")).unwrap();
        assert_eq!(above(&dir, &usual, Some(&home)), [&*home]);
    }

    #[test]
    fn a_project_given_as_the_home_folder_is_still_a_project() {
        let (dir, home) = home();
        let root = home.join("knowledge");
        let file = home.join(".betterstudio/project.json");
        fs::write(&file, "{}").unwrap();
        assert_eq!(above(&dir, &root, Some(&home)), [&*home]);
        // Also when the project file can't be read: here a link to nowhere, and a file in place of
        // the folder.
        #[cfg(unix)]
        {
            fs::remove_file(&file).unwrap();
            std::os::unix::fs::symlink("nowhere", &file).unwrap();
            assert_eq!(above(&dir, &root, Some(&home)), [&*home]);
            fs::remove_dir_all(home.join(".betterstudio")).unwrap();
            fs::write(home.join(".betterstudio"), "").unwrap();
            assert_eq!(above(&dir, &root, Some(&home)), [&*home]);
        }
    }
}
