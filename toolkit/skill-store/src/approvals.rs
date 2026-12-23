//! The packages a person said yes to on this computer.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use betterstudio_protocol::OperationError;
use betterstudio_protocol::time::rfc3339;
use betterstudio_skill_package::{Package, read_at_most};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::files;
use crate::problem::{failed, refused};

const FILE: &str = "approved-skills.json";
const FORMAT_VERSION: u64 = 1;
/// Thousands of approvals.
const MOST_BYTES: usize = 1024 * 1024;

/// `approved-skills.json`, in `.betterstudio/` in the person's home folder.
#[derive(Debug, Clone)]
pub struct Approvals {
    folder: PathBuf,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Content {
    format_version: u64,
    /// By checksum.
    approved: BTreeMap<String, Approved>,
}

/// For a person who looks into the file. Nothing here reads it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Approved {
    id: String,
    version: String,
    at: String,
}

impl Approvals {
    /// The person's own, in their home folder.
    pub fn in_home() -> Result<Self, OperationError> {
        match std::env::home_dir() {
            Some(home) if home.is_absolute() => Ok(Self::in_folder(home.join(".betterstudio"))),
            _ => Err(refused(
                "no_home",
                "this account's home folder, where approved skills are noted, isn't known. Set \
                 HOME, or USERPROFILE on Windows",
            )),
        }
    }

    /// In another folder.
    pub fn in_folder(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// Fails if a yes couldn't be noted, to be found out before a person is asked.
    pub(crate) fn check(&self) -> Result<(), OperationError> {
        self.read().map(|_| ())
    }

    /// Whether a person approved exactly this package here.
    pub fn has(&self, sha256: &str) -> Result<bool, OperationError> {
        Ok(self.read()?.approved.contains_key(sha256))
    }

    /// Notes a person's yes. Never call it for anyone else.
    pub fn add(&self, package: &Package) -> Result<(), OperationError> {
        let what = "the approval couldn't be saved";
        files::make_folder(&self.folder).map_err(|err| failed(what, &err))?;
        let _turn = files::turn(&self.folder.join("approved-skills.lock"), files::WAIT)?;
        let mut content = self.read()?;
        let m = package.manifest();
        let approved = Approved {
            id: m.id.to_string(),
            version: m.version.to_string(),
            at: rfc3339(SystemTime::now()),
        };
        if content.approved.contains_key(&package.checksum()) {
            return Ok(());
        }
        content.approved.insert(package.checksum(), approved);
        let text = serde_json::to_string_pretty(&content).expect("plain values serialize") + "\n";
        if text.len() > MOST_BYTES {
            return Err(refused(
                "approvals_full",
                format!(
                    "{} is full. Remove approvals you no longer need from it",
                    self.shown()
                ),
            ));
        }
        let temp = self.folder.join(format!("{FILE}.{}.tmp", Uuid::new_v4()));
        files::replace(temp, &self.file(), text.as_bytes()).map_err(|err| failed(what, &err))
    }

    /// A file that is damaged or from a newer BetterStudio is refused, and so never written over:
    /// it may hold approvals that would be lost.
    fn read(&self) -> Result<Content, OperationError> {
        let none = Content {
            format_version: FORMAT_VERSION,
            approved: BTreeMap::new(),
        };
        let what = "the list of approved skills couldn't be read";
        match files::is_there(&self.file()) {
            Ok(true) => {}
            Ok(false) => return Ok(none),
            Err(err) => return Err(failed(what, &err)),
        }
        let bytes = read_at_most(&self.file(), MOST_BYTES).map_err(|err| failed(what, &err))?;
        let value = bytes.and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
        let version = value.as_ref().and_then(|v| v["format_version"].as_u64());
        if version.is_some_and(|version| version > FORMAT_VERSION) {
            return Err(refused(
                "approvals_newer",
                format!(
                    "{} was written by a newer BetterStudio: update BetterStudio",
                    self.shown()
                ),
            ));
        }
        match value.map(serde_json::from_value) {
            Some(Ok(content)) if version == Some(FORMAT_VERSION) => Ok(content),
            _ => Err(refused(
                "approvals_broken",
                format!(
                    "{} is damaged, so no skill from a folder can be used. Repair it, or remove it \
                     and approve those skills again",
                    self.shown()
                ),
            )),
        }
    }

    fn file(&self) -> PathBuf {
        self.folder.join(FILE)
    }

    /// Without the home folder's name, which is often the person's.
    fn shown(&self) -> String {
        let folder = self.folder.file_name().map(Path::new);
        let folder = folder.unwrap_or(Path::new("")).display();
        format!("{folder}/{FILE} in this person's home folder")
    }
}
