//! The project's copies of its packages, in `.betterstudio/skills/`:
//!
//! - `<id>/<checksum>/` is one package, exactly the bytes its checksum is made from.
//! - `<id>/<checksum>.sha256` is its checksum list, which tells which file changed when one did.
//! - `.lock` keeps changes apart.
//! - A name that starts with `.new-` is something a stopped change left. The next change removes it.
//! - A name that starts with `changed-` is a copy that was changed and then installed again. It is
//!   kept, because someone may want what they wrote in it.
//!
//! Every name beside the skills' folders starts with a dot, which no skill's ID does, so none can
//! ever be taken for the other.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use betterstudio_protocol::OperationError;
use betterstudio_protocol::digest::sha256_hex;
use betterstudio_skill_package::{Package, Pin, Reason, SkillId, changed_files, read_at_most};
use uuid::Uuid;

use crate::files::{self, Turn, Unfinished};
use crate::problem::{failed, of, refused};

const CONFIG_DIR: &str = ".betterstudio";
const FOLDER: &str = "skills";
const NEW: &str = ".new-";
const LOCK: &str = ".lock";
/// More than 100 files with the longest paths.
const MOST_LIST_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub(crate) struct Copies {
    folder: PathBuf,
}

/// How a copy that can't be used is.
pub(crate) enum Bad {
    /// It isn't there.
    Gone,
    /// It isn't what was installed. The error names the files.
    Changed(OperationError),
    /// The computer couldn't read it.
    Unreadable(OperationError),
}

impl Copies {
    pub fn of(project: &Path) -> Self {
        Self {
            folder: project.join(CONFIG_DIR).join(FOLDER),
        }
    }

    fn copy(&self, id: &SkillId, sha256: &str) -> PathBuf {
        self.folder.join(id.as_str()).join(sha256)
    }

    /// A copy's folder, from the project's.
    pub fn name(id: &SkillId, pin: &Pin) -> String {
        format!("{CONFIG_DIR}/{FOLDER}/{id}/{}", pin.sha256)
    }

    fn list(&self, id: &SkillId, sha256: &str) -> PathBuf {
        self.folder
            .join(id.as_str())
            .join(format!("{sha256}.sha256"))
    }

    /// Starts a change: makes the folder, waits for its turn and removes what a stopped change left.
    pub fn turn(&self) -> Result<Turn, OperationError> {
        let made = self.folder.parent().map_or(Ok(()), files::make_folder);
        made.and_then(|()| files::make_folder(&self.folder))
            .map_err(|err| failed("the project's folder for skills can't be used", &err))?;
        let turn = files::turn(&self.folder.join(LOCK), files::WAIT)?;
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with(NEW) {
                files::remove(&entry.path());
            }
        }
        Ok(turn)
    }

    /// A name for something half made.
    pub fn new_name(&self) -> PathBuf {
        self.folder.join(format!("{NEW}{}", Uuid::new_v4()))
    }

    /// Whether nothing has the copy's name.
    pub fn is_gone(&self, id: &SkillId, pin: &Pin) -> bool {
        files::is_there(&self.copy(id, &pin.sha256)).is_ok_and(|there| !there)
    }

    /// Reads a copy and checks that it is the package the lock file names. `shipped` is the same
    /// package as BetterStudio has it, if it does.
    pub fn read(&self, id: &SkillId, pin: &Pin, shipped: Option<&Package>) -> Result<Package, Bad> {
        let copy = self.copy(id, &pin.sha256);
        let what = format!(
            "the copy of `{id}` {} in {}",
            pin.version,
            Self::name(id, pin)
        );
        match files::is_there(&copy) {
            Ok(true) => {}
            Ok(false) => return Err(Bad::Gone),
            Err(err) => {
                return Err(Bad::Unreadable(failed(
                    &format!("{what} can't be read"),
                    &err,
                )));
            }
        }
        let read = Package::read_copy(&copy).and_then(|p| pin.check(id, &p).map(|()| p));
        let why = match read {
            Ok(package) => return Ok(package),
            Err(why) => why,
        };
        // Which files changed, by a list that is itself the one installed. Without one, what the
        // reading said has to do.
        let kept = read_at_most(&self.list(id, &pin.sha256), MOST_LIST_BYTES);
        let kept = kept.ok().flatten().and_then(|b| String::from_utf8(b).ok());
        let list = kept
            .filter(|list| sha256_hex(list.as_bytes()) == pin.sha256)
            .or_else(|| shipped.map(Package::checksum_list));
        let why = match list.map(|list| changed_files(&copy, &list)) {
            Some(Err(changed)) => changed,
            _ => why,
        };
        if why.reason == Reason::Unreadable {
            return Err(Bad::Unreadable(of(&format!("{what} can't be read"), &why)));
        }
        let error = of(&format!("{what} was changed after it was installed"), &why);
        Err(Bad::Changed(OperationError {
            // The package's own form isn't the question here.
            details: refused("changed", "").details.map(|mut details| {
                details["findings"] = serde_json::json!(why.findings);
                details["more"] = serde_json::json!(why.more);
                details
            }),
            ..error
        }))
    }

    /// Writes the package's copy, unless a good one is there. A changed one is put aside and kept:
    /// gives its new name, from the project's folder. The caller has the turn.
    pub fn write(&self, id: &SkillId, pin: &Pin, package: &Package) -> Result<Put, OperationError> {
        if self.read(id, pin, None).is_ok() {
            return Ok(Put::default());
        }
        let own = self.folder.join(id.as_str());
        let copy = self.copy(id, &pin.sha256);
        let write = || -> io::Result<Option<String>> {
            files::make_folder(&own)?;
            // The list comes first: a copy without one can't say which file changed.
            files::replace(
                self.new_name(),
                &self.list(id, &pin.sha256),
                package.checksum_list().as_bytes(),
            )?;
            let new = Unfinished::new(self.new_name());
            files::make_folder(new.path())?;
            for (path, text) in package.files() {
                let mut folder = new.path().to_owned();
                let (folders, _) = path.rsplit_once('/').unwrap_or_default();
                for name in folders.split('/').filter(|name| !name.is_empty()) {
                    folder.push(name);
                    files::make_folder(&folder)?;
                }
                files::write_new(&new.path().join(path), text.as_bytes())?;
            }
            let mut aside = None;
            if files::is_there(&copy)? {
                let name = format!("changed-{}", Uuid::new_v4());
                files::rename(&copy, &own.join(&name))?;
                aside = Some(format!("{CONFIG_DIR}/{FOLDER}/{id}/{name}"));
            }
            new.finish(&copy)?;
            Ok(aside)
        };
        let what = format!(
            "the copy of `{id}` {} couldn't be written, so the project's skills stay as they were",
            pin.version
        );
        let aside = write().map_err(|err| failed(&what, &err))?;
        // The disk says what it has, not we.
        match self.read(id, pin, None) {
            Ok(_) => Ok(Put {
                written: true,
                aside,
            }),
            Err(Bad::Changed(err) | Bad::Unreadable(err)) => Err(err),
            Err(Bad::Gone) => Err(refused(
                "changed",
                "the copy was removed while it was written",
            )),
        }
    }
}

/// What [`Copies::write`] did.
#[derive(Debug, Default)]
pub(crate) struct Put {
    pub written: bool,
    /// Where the changed copy went, from the project's folder.
    pub aside: Option<String>,
}
