//! A person's yes to upload one version of one file, once, and what became of it.
//!
//! It is kept in `.betterstudio/imports/` in the person's home folder, outside the project, with a copy
//! of the very bytes the person said yes to. That copy is what they import, so a file that changes in
//! the project afterwards changes nothing in what is uploaded. The copy's name ends in a tag made for
//! this one yes. The person gives the model the same name in Studio's import window, which tells this
//! import from any other.
//!
//! This keeps an honest agent honest, and shows a person what they agree to. It can't stop a program
//! that runs as the person: `docs/upload-by-hand.md` names what one could do.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use betterstudio_adapter_studio::import::arrived::{Arrival, ArrivedResult, tag};
use betterstudio_model_file::{
    ItemKind, LeftOut, MAX_FILE_BYTES, ModelFile, ReadError, has_link, read_bytes,
};
use betterstudio_protocol::digest::sha256_hex;
use betterstudio_protocol::ids::escape_invisible;
use betterstudio_protocol::time::{has_rfc3339_shape, rfc3339};
use betterstudio_protocol::{ErrorCode, OperationError};
use betterstudio_skill_package::read_at_most;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::paths::ScopedPath;
use crate::project::{CONFIG_DIR, Project, write_via_temp};

const FOLDER: &str = "imports";
const RECORD: &str = "yes.json";
const ID_LETTERS: usize = 8;
const FORMAT_VERSION: u32 = 1;
/// The most letters of the file's own name that the copy keeps. Studio cuts long names, and the tag at
/// the end must not be lost.
const MOST_NAME: usize = 60;
/// The same in bytes, because systems take no file name over 255 bytes.
const MOST_NAME_BYTES: usize = 180;
/// Room for thousands of asset IDs.
const MOST_RECORD_BYTES: usize = 1024 * 1024;

/// The person's yeses on this computer.
#[derive(Debug, Clone)]
pub struct Yeses {
    /// `.betterstudio/` in their home folder. None if that isn't known.
    folder: Option<PathBuf>,
}

/// A yes as it is saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Yes {
    format_version: u32,
    /// The file in the project, for a person who looks in here.
    pub file: String,
    /// The checksum of the bytes the person said yes to.
    pub sha256: String,
    /// How many bytes that was.
    pub bytes: u64,
    /// When they said it.
    pub at: String,
    /// Eight hexadecimal letters that no other yes has, for the copy's name.
    id: String,
    /// The one import it is for, once the steps were given.
    pub import: Option<Import>,
    /// What is known of the imports for earlier yeses for this file, the oldest first. A new yes must not
    /// make the person forget any of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    earlier: Vec<Trace>,
    /// The person took it back, or its copy was found gone. It never counts again, whatever comes back
    /// at the copy's path.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    ended: bool,
}

/// An import by hand that a yes was used for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Import {
    /// The Studio it is to go in.
    pub studio_id: String,
    /// The place open there.
    pub place: String,
    /// What was left in Studio's memory, to know that place again.
    pub mark: String,
    /// The asset IDs of the meshes that were there before.
    pub known: Vec<String>,
    /// When the steps were first given.
    pub since: String,
    /// When they were last given: every check before the import gives them again. None in a note from an
    /// older version, which didn't keep it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_given: Option<String>,
    /// What was seen of it there. Only this import is noted, never another that looks like it.
    pub seen: Option<Seen>,
    /// When something was first there that could be this import, such as a model that fits the file but
    /// has another name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maybe: Option<String>,
}

/// An import that was found in the place. Until it was recognized as the whole file, it may be another
/// model that has its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seen {
    /// When it was first recognized as whole, or until then, when a model with its name was first found.
    /// A note from an older version always has the latter.
    pub at: String,
    /// Whether it was ever recognized as the whole file.
    pub whole: bool,
    /// The asset IDs of its meshes: only those that are in the file, once it was found whole.
    pub meshes: Vec<String>,
}

impl Seen {
    /// Notes a look that found this import. Something else can be in its model, and must never be taken
    /// for it later. So once it was found whole, only the meshes of a whole one are remembered.
    pub fn remember(&mut self, found: &Arrival) {
        let is_whole = found.result == ArrivedResult::Arrived;
        if self.whole && !is_whole {
            return;
        }
        if is_whole && !self.whole {
            self.meshes.clear();
            self.whole = true;
            self.at = rfc3339(SystemTime::now());
        }
        for part in &found.parts {
            if (part.object.is_some() || !is_whole) && !self.meshes.contains(&part.mesh_id) {
                self.meshes.push(part.mesh_id.clone());
            }
        }
    }
}

/// What is known of the import for one yes that got steps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Trace {
    /// The steps were given, and no import with its name was ever found.
    Steps {
        first: String,
        last: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        maybe: Option<String>,
    },
    /// Something with its name was found, but never recognized as the whole file.
    Name {
        first: String,
        last: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        maybe: Option<String>,
        seen: String,
    },
    /// It was found whole.
    Whole { seen: String },
    /// What was noted before that yes couldn't be read.
    Unreadable { yes: String },
}

impl Trace {
    fn of(import: &Import) -> Self {
        let first = import.since.clone();
        let last = import.last_given.clone();
        let maybe = import.maybe.clone();
        match &import.seen {
            None => Self::Steps { first, last, maybe },
            Some(Seen { at, whole, .. }) => {
                let seen = at.clone();
                match whole {
                    true => Self::Whole { seen },
                    false => Self::Name {
                        first,
                        last,
                        maybe,
                        seen,
                    },
                }
            }
        }
    }

    /// For the person. It says what was seen and what isn't known, and never that nothing happened.
    fn told(&self) -> String {
        match self {
            Self::Steps { first, last, maybe } => format!(
                "{}: BetterStudio never recognized an import from them, so it doesn't know whether the \
                 file was imported at any time since the steps were first given.{}",
                given(first, last.as_ref()),
                could_be(maybe.as_ref())
            ),
            Self::Name {
                first,
                last,
                maybe,
                seen,
            } => format!(
                "{}: a model with the name for that import was first in Studio at {}, and BetterStudio \
                 didn't recognize it as the whole file. It may be that import or another model, so \
                 BetterStudio doesn't know whether the file was imported at any time since the steps \
                 were first given.{}",
                given(first, last.as_ref()),
                shown_time(seen),
                could_be(maybe.as_ref())
            ),
            // A note from an older version has the time of the first model with that name.
            Self::Whole { seen } => format!(
                "Imported: the whole file was seen in Studio, at {} or later.",
                shown_time(seen)
            ),
            Self::Unreadable { yes } => format!(
                "Before the yes of {}: what was noted couldn't be read, so BetterStudio doesn't know \
                 whether the file was imported before that.",
                shown_time(yes)
            ),
        }
    }
}

impl Yes {
    /// What is known of the import for each yes that got steps, the oldest first.
    fn traces(&self) -> Vec<Trace> {
        let mut all = self.earlier.clone();
        all.extend(self.import.as_ref().map(Trace::of));
        all
    }

    /// Notes in the history what a check saw for the earlier yes `was` before this one was given. False if
    /// there is nothing to add to what is known of it.
    fn note_late(&mut self, was: &Yes, now: &Yes) -> bool {
        let (Some(was), Some(import)) = (&was.import, &now.import) else {
            return false;
        };
        let of_it = |trace: &&mut Trace| match trace {
            Trace::Steps { first, .. } => *first == was.since,
            Trace::Name { first, .. } => *first == was.since && import.seen.is_some(),
            Trace::Whole { .. } | Trace::Unreadable { .. } => false,
        };
        let is_news = import.seen.is_some() || import.maybe.is_some();
        match self.earlier.iter_mut().rfind(of_it) {
            Some(trace) if is_news => {
                *trace = Trace::of(import);
                true
            }
            _ => false,
        }
    }

    /// What a person has to know before they say yes again, if this file may have been imported. It says
    /// that it was only if it was seen whole.
    pub fn may_be_imported(&self) -> Option<String> {
        let traces = self.traces();
        if traces.is_empty() {
            return None;
        }
        let whole = |trace: &&Trace| matches!(trace, Trace::Whole { .. });
        let known = match traces.iter().filter(whole).count() {
            0 => "may have been imported already. If it was, importing",
            all if all == traces.len() => "was imported already. Importing",
            _ => "was imported already, and maybe more often than BetterStudio saw. Importing",
        };
        Some(format!(
            "This file, or an earlier version of it, {known} it again would be another upload."
        ))
    }

    /// What is known of the import for each yes that got steps, the latest first.
    pub fn each_import(&self) -> Vec<String> {
        self.traces().iter().rev().map(Trace::told).collect()
    }
}

/// When the steps were given, for the person.
fn given(first: &str, last: Option<&String>) -> String {
    let first = shown_time(first);
    match last.map(|last| shown_time(last)) {
        None => format!("Steps given at {first}, and maybe again later"),
        Some(last) if last == first => format!("Steps given at {first}"),
        Some(last) => format!("Steps first given at {first}, and last at {last}"),
    }
}

/// That something was there which could be the import, for the person.
fn could_be(maybe: Option<&String>) -> String {
    maybe.map_or(String::new(), |at| {
        format!(
            " At {}, something was in Studio that could be that import, and BetterStudio couldn't tell.",
            shown_time(at)
        )
    })
}

/// A noted time as a person reads it, such as `2026-12-16 09:30 UTC`.
pub fn shown_time(noted: &str) -> String {
    if !has_rfc3339_shape(noted) || !noted.ends_with('Z') {
        return "an unknown time".into();
    }
    format!("{} {} UTC", &noted[..10], &noted[11..16])
}

/// A model file as it was read, with its bytes.
#[derive(Debug)]
pub struct Model {
    /// What is in it.
    pub file: ModelFile,
    bytes: Vec<u8>,
}

/// Where the yes for one file of one project is.
#[derive(Debug)]
pub struct Spot {
    folder: PathBuf,
    key: String,
    /// The file's own name, without `.glb`.
    stem: String,
}

fn error(code: ErrorCode, reason: &str, message: impl Into<String>) -> OperationError {
    OperationError {
        code,
        message: message.into(),
        resource: None,
        details: Some(json!({ "reason": reason })),
        retriable: false,
    }
}

/// The yes isn't what it was when the call began.
pub fn yes_changed() -> OperationError {
    let message = "Another agent used the person's yes for this file or noted what it saw just now, or \
                   the person gave a new one or took it back. Run this again to see where the import \
                   stands.";
    OperationError {
        retriable: true,
        ..error(ErrorCode::CapabilityUnavailable, "yes_changed", message)
    }
}

fn failed(what: &str, err: &io::Error) -> OperationError {
    let message = format!(
        "{what} in {CONFIG_DIR}/{FOLDER}/ in this person's home folder: {err}. If another program has \
         the file open, close it there first"
    );
    error(ErrorCode::Internal, "io", message)
}

impl Model {
    /// Reads the model at `path`, once.
    pub fn read(path: &Path) -> Result<Self, ReadError> {
        let unreadable = |err: io::Error| ReadError::Unreadable(err.to_string());
        let bytes = read_at_most(path, MAX_FILE_BYTES as usize).map_err(unreadable)?;
        let bytes = bytes.ok_or(ReadError::FileTooBig)?;
        let file = read_bytes(&bytes)?;
        Ok(Self { file, bytes })
    }

    /// Whether it names anything that isn't in it.
    pub fn has_link(&self) -> bool {
        has_link(&self.bytes)
    }

    /// Why nobody could check afterwards what became of a picture in it, if there is one like that. A
    /// link is worse: what it leads to would be uploaded without the person having seen it here.
    pub fn picture_trouble(&self) -> Option<String> {
        let unread = |item: &&LeftOut| {
            item.kind == ItemKind::Image && self.file.images.iter().all(|i| i.index != item.index)
        };
        // The last entry about a picture says why it couldn't be read. Those before are about extras.
        let item = self.file.left_out.iter().rfind(unread)?;
        Some(format!("its picture {:?}: {}", item.name, item.detail))
    }

    /// How many pictures it has that no part shows as its color, normal, roughness or metalness.
    pub fn pictures_not_looked_for(&self) -> usize {
        let file = &self.file;
        let used: BTreeSet<usize> = (file.objects.iter())
            .filter_map(|object| object.mesh)
            .flat_map(|mesh| &file.meshes[mesh].pieces)
            .filter_map(|piece| piece.material.map(|at| &file.materials[at]))
            .flat_map(|m| [m.color_image, m.normal_image, m.metallic_roughness_image])
            .flatten()
            .collect();
        file.images.len() - used.len()
    }

    /// What Studio's importer uploads of it, in words.
    pub fn uploads(&self) -> String {
        let count = |many: usize, one: &str| match many {
            1 => format!("1 {one}"),
            many => format!("{many} {one}s"),
        };
        let left_out = |kind: ItemKind| {
            let all = self.file.left_out.iter().filter(|item| item.kind == kind);
            all.map(|item| item.index).collect::<BTreeSet<_>>()
        };
        let meshes = self.file.meshes.iter().map(|mesh| mesh.pieces.len()).sum();
        let mut parts = vec![
            count(meshes, "mesh").replace("meshs", "meshes"),
            count(self.file.images.len(), "picture"),
        ];
        let animations = left_out(ItemKind::Animation).len();
        if animations > 0 {
            parts.push(count(animations, "animation"));
        }
        parts.join(", ")
    }
}

impl Yeses {
    /// The person's own, in their home folder.
    pub fn in_home() -> Self {
        let home = std::env::home_dir().filter(|home| home.is_absolute());
        Self {
            folder: home.map(|home| home.join(CONFIG_DIR)),
        }
    }

    /// In another folder, for tests.
    pub fn in_folder(folder: PathBuf) -> Self {
        Self {
            folder: Some(folder),
        }
    }

    /// Where the yes for `file` is. Refuses a file whose name a person couldn't check or Studio couldn't
    /// open, and a home folder that agents may write in.
    pub fn spot(&self, project: &Project, file: &ScopedPath) -> Result<Spot, OperationError> {
        let refused = |reason, message: &str| error(ErrorCode::InvalidRequest, reason, message);
        let name = file.path().file_name().and_then(|name| name.to_str());
        let name = name.filter(|name| {
            escape_invisible(name) == **name
                && Path::new(name)
                    .extension()
                    .is_some_and(|end| end.eq_ignore_ascii_case("glb"))
        });
        let Some(name) = name else {
            return Err(refused(
                "bad_file_name",
                "The file's name must end in .glb and have no character that can't be seen. Rename \
                 it first.",
            ));
        };
        let Some(folder) = &self.folder else {
            return Err(refused(
                "no_home",
                "This account's home folder, where the person's yes is kept, isn't known. Set HOME, \
                 or USERPROFILE on Windows.",
            ));
        };
        let home = folder.parent().unwrap_or(folder);
        let home = fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
        if project.roots().folders().any(|root| home.starts_with(root)) {
            return Err(refused(
                "home_in_project",
                "The project folder holds this person's home folder, so agents may write where the \
                 yes is kept. Move the project to a folder of its own.",
            ));
        }
        let of = format!("{}\n{}", project.id(), file.path().display());
        Ok(Spot {
            folder: folder.clone(),
            key: sha256_hex(of.as_bytes())[..16].to_string(),
            stem: name[..name.len() - ".glb".len()].to_string(),
        })
    }
}

impl Yes {
    /// Whether an import by hand is under way with it: the steps were given, and it wasn't seen whole.
    pub fn is_under_way(&self) -> bool {
        let import = self.import.as_ref();
        import.is_some_and(|import| !import.seen.as_ref().is_some_and(|seen| seen.whole))
    }

    /// Whether an import could still be done with it.
    pub fn is_open(&self) -> bool {
        !self.ended && (self.import.is_none() || self.is_under_way())
    }
}

impl Spot {
    fn folder(&self) -> PathBuf {
        self.folder.join(FOLDER).join(&self.key)
    }

    /// What the person has to name the model in Studio's import window: the name of the copy for this
    /// yes, without `.glb`. Studio fills in another one.
    pub fn model_name(&self, yes: &Yes) -> String {
        let mut stem: String = self.stem.chars().take(MOST_NAME).collect();
        stem.truncate(stem.floor_char_boundary(MOST_NAME_BYTES));
        stem + &tag(&yes.id)
    }

    fn copy(&self, yes: &Yes) -> String {
        self.model_name(yes) + ".glb"
    }

    /// The copy to import, as a person can paste it in Studio's file window. It doesn't have the home
    /// folder's name in it, which is often the person's.
    pub fn shown(&self, yes: &Yes) -> String {
        let (home, by) = if cfg!(windows) {
            ("%USERPROFILE%", "\\")
        } else {
            ("~", "/")
        };
        [home, CONFIG_DIR, FOLDER, &self.key, &self.copy(yes)].join(by)
    }

    /// Notes a person's yes to exactly `model`, in place of an earlier one for this file. Never call it
    /// for anyone else.
    pub fn give(&self, file: &str, model: &Model) -> Result<Yes, OperationError> {
        let what = "the yes couldn't be saved";
        make_private(&self.folder()).map_err(|err| failed(what, &err))?;
        let _turn = self.turn()?;
        let at = rfc3339(SystemTime::now());
        let before = match self.folder().join(RECORD).exists() {
            true => Some(self.read()),
            false => None,
        };
        let earlier = match &before {
            None => Vec::new(),
            Some(Ok(before)) => before.traces(),
            Some(Err(_)) => vec![Trace::Unreadable { yes: at.clone() }],
        };
        let yes = Yes {
            format_version: FORMAT_VERSION,
            file: file.to_string(),
            sha256: model.file.sha256.clone(),
            bytes: model.file.bytes,
            at,
            id: uuid::Uuid::new_v4().simple().to_string()[..ID_LETTERS].to_string(),
            import: None,
            earlier,
            ended: false,
        };
        write_via_temp(&self.folder(), &self.copy(&yes), &model.bytes)
            .map_err(|err| failed(what, &err))?;
        self.write(&yes)?;
        if let Some(Ok(before)) = before {
            // It must not be imported any more. If it can't be deleted, the steps still name the new one.
            let _ = fs::remove_file(self.folder().join(self.copy(&before)));
        }
        Ok(yes)
    }

    /// The person's last yes for this file, if there is one.
    pub fn find(&self) -> Result<Option<Yes>, OperationError> {
        if !self.folder().join(RECORD).exists() {
            return Ok(None);
        }
        let _turn = self.turn()?;
        self.read().map(Some)
    }

    /// Notes what became of a yes. False if it isn't `was` any more: another agent used it or noted what
    /// it saw, or the person gave a new one or took it back. Then only what was seen for `was` is noted,
    /// and no newer yes is written over. That another check gave the same steps again, or saw something
    /// that could be the import, changes nothing: the latest and the earliest time are kept.
    pub fn change(&self, was: &Yes, now: &Yes) -> Result<bool, OperationError> {
        let _turn = self.turn()?;
        let mut current = self.read()?;
        if current.id != was.id {
            if current.note_late(was, now) {
                self.write(&current)?;
            }
            return Ok(false);
        }
        let ended = current.ended;
        if ended && was.import.is_none() {
            // It ended before any step was given.
            return Ok(false);
        }
        let same = |yes: &Yes| {
            let mut yes = yes.clone();
            yes.ended = false;
            let import = yes.import.as_mut();
            let times = import.map(|import| (import.last_given.take(), import.maybe.take()));
            (yes, times.unwrap_or_default())
        };
        let (current, (last, maybe)) = same(&current);
        if current != same(was).0 {
            return Ok(false);
        }
        let mut now = now.clone();
        now.ended = ended;
        if let Some(import) = &mut now.import {
            // No steps are given for a yes that has ended.
            import.last_given = match ended {
                true => last,
                false => import.last_given.take().max(last),
            };
            import.maybe = [import.maybe.take(), maybe].into_iter().flatten().min();
        }
        self.write(&now).map(|()| true)
    }

    /// The model the person said yes to. None if that yes has ended: a copy that is gone ends it for
    /// good, because deleting it is a way to take the yes back. Refuses a copy that isn't what they saw.
    pub fn model(&self, yes: &Yes) -> Result<Option<Model>, OperationError> {
        let _turn = self.turn()?;
        // As it is now, not as the caller knew it.
        let mut current = self.read()?;
        if current.id != yes.id {
            // The new yes replaced the copy, and must not end with the old one.
            return Err(yes_changed());
        }
        if current.ended {
            return Ok(None);
        }
        let copy = self.folder().join(self.copy(yes));
        // One that can't be read for a moment isn't gone.
        if fs::symlink_metadata(&copy).is_err_and(|err| err.kind() == io::ErrorKind::NotFound) {
            current.ended = true;
            self.write(&current)?;
            return Ok(None);
        }
        match Model::read(&copy) {
            Ok(model) if model.file.sha256 == yes.sha256 => Ok(Some(model)),
            _ => Err(error(
                ErrorCode::ApprovalRequired,
                "copy_changed",
                format!(
                    "{} isn't the file the person said yes to any more, so it must not be imported. \
                     Tell them, and ask for a new yes.",
                    self.shown(yes)
                ),
            )),
        }
    }

    /// Takes the person's yes back, and keeps what is known of its import. False if there is none that
    /// could still be used.
    pub fn take_back(&self) -> Result<bool, OperationError> {
        if !self.folder().join(RECORD).exists() {
            return Ok(false);
        }
        let _turn = self.turn()?;
        let mut yes = self.read()?;
        if !yes.is_open() {
            return Ok(false);
        }
        yes.ended = true;
        self.write(&yes)?;
        // The yes has ended also if this fails.
        let _ = fs::remove_file(self.folder().join(self.copy(&yes)));
        Ok(true)
    }

    /// One change or look at a time, from any program. The system lets go when the program ends.
    fn turn(&self) -> Result<File, OperationError> {
        let mut options = File::options();
        options.read(true).write(true).create(true);
        let open = options.open(self.folder().join("lock"));
        let file = open.and_then(|file| file.lock().map(|()| file));
        file.map_err(|err| failed("the yes couldn't be locked", &err))
    }

    fn read(&self) -> Result<Yes, OperationError> {
        let bytes = read_at_most(&self.folder().join(RECORD), MOST_RECORD_BYTES)
            .map_err(|err| failed("the yes couldn't be read", &err))?;
        let yes = bytes.and_then(|bytes| serde_json::from_slice::<Yes>(&bytes).ok());
        // The ID becomes a part of a file's name.
        let is_id = |id: &str| id.len() == ID_LETTERS && id.bytes().all(|b| b.is_ascii_hexdigit());
        yes.filter(|yes| yes.format_version == FORMAT_VERSION && is_id(&yes.id))
            .ok_or_else(|| {
                error(
                    ErrorCode::ApprovalRequired,
                    "yes_unreadable",
                    "What was noted about the person's yes is damaged, or from another version of \
                     BetterStudio, so it doesn't count. Before asking for a new one, ask them whether \
                     they imported the file already.",
                )
            })
    }

    fn write(&self, yes: &Yes) -> Result<(), OperationError> {
        let text = serde_json::to_vec_pretty(yes).expect("plain values serialize");
        write_via_temp(&self.folder(), RECORD, &text)
            .map_err(|err| failed("the yes couldn't be noted", &err))
    }
}

/// Makes a folder that only the person's own account may look into, where the system has that.
fn make_private(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/glb");

    fn model(name: &str) -> Model {
        Model::read(&Path::new(FIXTURES).join(name)).unwrap()
    }

    fn spot(folder: &Path) -> Spot {
        Spot {
            folder: folder.to_path_buf(),
            key: "key".into(),
            stem: "crate".into(),
        }
    }

    #[test]
    fn what_is_uploaded_is_counted() {
        assert_eq!(
            model("awkward_prop.glb").uploads(),
            "2 meshes, 3 pictures, 1 animation"
        );
    }

    #[test]
    fn a_yes_is_for_the_bytes_that_were_shown() {
        let dir = tempfile::tempdir().unwrap();
        let spot = spot(dir.path());
        assert_eq!(spot.find().unwrap(), None);
        let first = model("nested_parents.glb");
        let yes = spot.give("props/crate.glb", &first).unwrap();
        assert_eq!(spot.find().unwrap().as_ref(), Some(&yes));
        assert_eq!(
            spot.model(&yes).unwrap().unwrap().file.sha256,
            first.file.sha256
        );
        assert!(!spot.shown(&yes).contains(&dir.path().display().to_string()));

        fs::copy(
            Path::new(FIXTURES).join("lopsided_axes.glb"),
            spot.folder().join(spot.copy(&yes)),
        )
        .unwrap();
        let refused = spot.model(&yes).unwrap_err();
        assert_eq!(refused.details.unwrap()["reason"], "copy_changed");

        // With no earlier import there is nothing to say of one, and the note is as it always was.
        assert_eq!(yes.may_be_imported(), None);
        assert!(yes.each_import().is_empty());
        let note = fs::read_to_string(spot.folder().join(RECORD)).unwrap();
        assert!(!note.contains("earlier"), "{note}");

        // The next yes has a copy of its own, and the earlier one is gone.
        let next = spot.give("props/crate.glb", &first).unwrap();
        assert_ne!(spot.model_name(&next), spot.model_name(&yes));
        assert!(spot.model(&next).unwrap().is_some());
        assert!(!spot.folder().join(spot.copy(&yes)).exists());
    }

    #[test]
    fn a_name_of_any_letters_fits_in_a_file_name() {
        let dir = tempfile::tempdir().unwrap();
        for letter in ["a", "箱", "😀"] {
            let mut spot = spot(dir.path());
            spot.stem = letter.repeat(61);
            let yes = spot.give("a.glb", &model("nested_parents.glb")).unwrap();
            assert!(spot.model(&yes).unwrap().is_some());
            assert!(spot.model_name(&yes).ends_with(&tag(&yes.id)));
        }
    }

    #[test]
    fn a_yes_is_used_by_one_only() {
        let dir = tempfile::tempdir().unwrap();
        let spot = spot(dir.path());
        let yes = spot.give("a.glb", &model("nested_parents.glb")).unwrap();
        let used = |studio: &str| Yes {
            import: Some(Import {
                studio_id: studio.into(),
                place: "p".into(),
                mark: "m".into(),
                known: vec![],
                since: "now".into(),
                last_given: None,
                maybe: None,
                seen: None,
            }),
            ..yes.clone()
        };
        let won: Vec<bool> = std::thread::scope(|scope| {
            let all = ["1", "2", "3", "4"].map(|id| {
                let (spot, yes, used) = (&spot, &yes, used(id));
                scope.spawn(move || spot.change(yes, &used).unwrap())
            });
            all.map(|one| one.join().unwrap()).to_vec()
        });
        assert_eq!(won.iter().filter(|won| **won).count(), 1, "{won:?}");
    }

    /// A person compares these times with what they remember, so they must be told what they are.
    #[test]
    fn the_first_and_the_last_time_of_the_steps_are_told_in_utc() {
        let first = "2026-01-05T09:30:01.250Z";
        for (last, told) in [
            (
                None,
                "Steps given at 2026-01-05 09:30 UTC, and maybe again later: ",
            ),
            (Some(first), "Steps given at 2026-01-05 09:30 UTC: "),
            (
                Some("2026-01-09T23:59:59.999Z"),
                "Steps first given at 2026-01-05 09:30 UTC, and last at 2026-01-09 23:59 UTC: ",
            ),
        ] {
            let (first, last) = (first.to_string(), last.map(String::from));
            let steps = Trace::Steps {
                first: first.clone(),
                last: last.clone(),
                maybe: None,
            };
            let seen = "2026-01-06T00:00:00.000Z".to_string();
            let maybe = None;
            let name = Trace::Name {
                first,
                last,
                maybe,
                seen,
            };
            assert!(name.told().contains("Studio at 2026-01-06 00:00 UTC"));
            for said in [steps.told(), name.told()] {
                assert!(said.starts_with(told), "{said}");
                assert!(
                    said.contains("at any time since the steps were first given"),
                    "{said}"
                );
            }
        }
        // A note that somebody wrote by hand puts nothing else in the terminal.
        assert_eq!(shown_time("\u{1b}[2J"), "an unknown time");
    }

    /// A copy that can't be read isn't gone, and a yes ends as it is then, not as a caller knew it.
    #[test]
    fn only_a_copy_that_is_gone_ends_a_yes() {
        let dir = tempfile::tempdir().unwrap();
        let spot = spot(dir.path());
        let yes = spot.give("a.glb", &model("nested_parents.glb")).unwrap();
        let copy = spot.folder().join(spot.copy(&yes));
        let bytes = fs::read(&copy).unwrap();
        fs::remove_file(&copy).unwrap();
        // Something is there that can't be read as a file.
        fs::create_dir(&copy).unwrap();
        let refused = spot.model(&yes).unwrap_err();
        assert_eq!(refused.details.unwrap()["reason"], "copy_changed");
        fs::remove_dir(&copy).unwrap();
        fs::write(&copy, bytes).unwrap();
        assert!(spot.model(&yes).unwrap().is_some());

        // Another check gave the steps, and this caller doesn't know.
        let mut used = yes.clone();
        used.import = Some(Import {
            studio_id: "s".into(),
            place: "p".into(),
            mark: "m".into(),
            known: vec![],
            since: "1".into(),
            last_given: Some("1".into()),
            seen: None,
            maybe: None,
        });
        assert!(spot.change(&yes, &used).unwrap());
        fs::remove_file(&copy).unwrap();
        assert!(spot.model(&yes).unwrap().is_none());
        let kept = spot.find().unwrap().unwrap();
        assert!(kept.ended);
        assert_eq!(kept.import, used.import);
    }

    /// An older version refuses a field that it doesn't know, so there is none without need.
    #[test]
    fn a_note_has_no_empty_new_field() {
        let dir = tempfile::tempdir().unwrap();
        let spot = spot(dir.path());
        let yes = spot.give("a.glb", &model("nested_parents.glb")).unwrap();
        let import = |seen| Import {
            studio_id: "s".into(),
            place: "p".into(),
            mark: "m".into(),
            known: vec![],
            since: "1".into(),
            last_given: Some("1".into()),
            seen,
            maybe: None,
        };
        let seen = Seen {
            at: "2".into(),
            whole: false,
            meshes: vec![],
        };
        for seen in [None, Some(seen)] {
            let earlier = vec![Trace::of(&import(seen))];
            let note = serde_json::to_string(&Yes {
                earlier,
                ..yes.clone()
            })
            .unwrap();
            assert!(note.contains("earlier"), "{note}");
            for field in ["maybe", "ended"] {
                assert!(!note.contains(field), "{note}");
            }
            assert!(serde_json::from_str::<Yes>(&note).is_ok());
        }
    }

    /// A note from before the last time was kept.
    #[test]
    fn a_note_from_an_older_version_is_read() {
        let old = r#"{"studio_id":"s","place":"p","mark":"m","known":[],
            "since":"2026-01-05T09:30:01.250Z","seen":null}"#;
        let import: Import = serde_json::from_str(old).unwrap();
        assert_eq!(import.last_given, None);
        assert!(!serde_json::to_string(&import).unwrap().contains("last"));
    }

    /// Checks at the same moment only differ in when they gave the steps again.
    #[test]
    fn checks_at_the_same_moment_dont_get_in_each_others_way() {
        let dir = tempfile::tempdir().unwrap();
        let spot = spot(dir.path());
        let yes = spot.give("a.glb", &model("nested_parents.glb")).unwrap();
        let given = |last: &str| Yes {
            import: Some(Import {
                studio_id: "s".into(),
                place: "p".into(),
                mark: "m".into(),
                known: vec![],
                since: "1".into(),
                last_given: Some(last.into()),
                maybe: None,
                seen: None,
            }),
            ..yes.clone()
        };
        let first = given("1");
        assert!(spot.change(&yes, &first).unwrap());
        // Both read the first note. The later one is written first.
        assert!(spot.change(&first, &given("3")).unwrap());
        assert!(spot.change(&first, &given("2")).unwrap());
        assert_eq!(spot.find().unwrap(), Some(given("3")));

        // The same with something that could be the import, of which the earliest time counts.
        let maybe = |last: &str, at: Option<&str>| {
            let mut yes = given(last);
            yes.import.as_mut().unwrap().maybe = at.map(String::from);
            yes
        };
        assert!(spot.change(&first, &maybe("4", Some("4"))).unwrap());
        assert!(spot.change(&first, &maybe("5", Some("5"))).unwrap());
        assert!(spot.change(&first, &maybe("3", Some("3"))).unwrap());
        assert!(spot.change(&first, &maybe("2", None)).unwrap());
        assert_eq!(spot.find().unwrap(), Some(maybe("5", Some("3"))));

        // What another check saw, or a new yes, isn't written over.
        let mut seen = given("4");
        seen.import.as_mut().unwrap().seen = Some(Seen {
            at: "4".into(),
            whole: true,
            meshes: vec![],
        });
        assert!(spot.change(&first, &seen).unwrap());
        assert!(!spot.change(&first, &given("5")).unwrap());
        let mut kept = maybe("5", Some("3"));
        kept.import.as_mut().unwrap().seen = seen.import.unwrap().seen;
        assert_eq!(spot.find().unwrap(), Some(kept));
        let new = spot.give("a.glb", &model("nested_parents.glb")).unwrap();
        assert!(!spot.change(&first, &given("6")).unwrap());
        assert_eq!(spot.find().unwrap().as_ref(), Some(&new));
        // Its copy is gone because of the new yes, which doesn't end with it.
        let refused = spot.model(&first).unwrap_err();
        assert_eq!(refused.details.unwrap()["reason"], "yes_changed");
        assert!(spot.model(&new).unwrap().is_some());
        // One that was taken back gets no steps.
        assert!(spot.take_back().unwrap());
        assert!(!spot.change(&new, &given("7")).unwrap());
        assert!(spot.model(&new).unwrap().is_none());
    }

    #[test]
    fn a_damaged_or_newer_note_doesnt_count() {
        let dir = tempfile::tempdir().unwrap();
        let spot = spot(dir.path());
        let yes = spot.give("a.glb", &model("nested_parents.glb")).unwrap();
        let newer = Yes {
            format_version: 2,
            ..yes.clone()
        };
        let elsewhere = Yes {
            id: "../../ab".into(),
            ..yes
        };
        for text in [
            "{".to_string(),
            "{}".into(),
            serde_json::to_string(&newer).unwrap(),
            serde_json::to_string(&elsewhere).unwrap(),
        ] {
            fs::write(spot.folder().join(RECORD), text).unwrap();
            let refused = spot.find().unwrap_err();
            assert_eq!(refused.code, ErrorCode::ApprovalRequired);
            assert_eq!(refused.details.unwrap()["reason"], "yes_unreadable");
        }
        // Nobody knows any more whether it was imported, and that isn't forgotten after the next yeses.
        for _ in 0..2 {
            let next = spot.give("a.glb", &model("nested_parents.glb")).unwrap();
            let said = next.may_be_imported().unwrap();
            assert!(said.contains("may have been imported already"), "{said}");
            let each = next.each_import();
            assert!(each[0].contains("couldn't be read"), "{each:?}");
        }
    }
}
