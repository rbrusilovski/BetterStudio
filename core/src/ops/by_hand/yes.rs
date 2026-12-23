//! A person's yes to upload one version of one file, once, and what became of it.
//!
//! It is kept in `.betterstudio/imports/` in the person's home folder, outside the project, with a copy
//! of the very bytes the person said yes to. That copy is what they import, so a file that changes in
//! the project afterwards changes nothing in what is uploaded.
//!
//! This keeps an honest agent honest, and shows a person what they agree to. It can't stop a program
//! that runs as the person: `docs/upload-by-hand.md` names what one could do.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use betterstudio_model_file::{ItemKind, MAX_FILE_BYTES, ModelFile, ReadError, read_bytes};
use betterstudio_protocol::digest::sha256_hex;
use betterstudio_protocol::ids::escape_invisible;
use betterstudio_protocol::time::rfc3339;
use betterstudio_protocol::{ErrorCode, OperationError};
use betterstudio_skill_package::read_at_most;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::paths::ScopedPath;
use crate::project::{CONFIG_DIR, Project, write_via_temp};

const FOLDER: &str = "imports";
const RECORD: &str = "yes.json";
const FORMAT_VERSION: u32 = 1;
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
    /// The one import it is for, once the steps were given.
    pub import: Option<Import>,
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
    /// When something new was first seen there.
    pub arrived: Option<String>,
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
    /// The file's own name, which its copy keeps: Studio names the model after it.
    name: String,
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

    /// What Studio's importer uploads of it, in words.
    pub fn uploads(&self) -> String {
        let count = |many: usize, one: &str| match many {
            1 => format!("1 {one}"),
            many => format!("{many} {one}s"),
        };
        let left_out = |kind: ItemKind| {
            let all = self.file.left_out.iter().filter(|item| item.kind == kind);
            all.map(|item| item.index)
                .collect::<std::collections::BTreeSet<_>>()
        };
        let mut pictures = left_out(ItemKind::Image);
        pictures.extend(self.file.images.iter().map(|image| image.index));
        let meshes = self.file.meshes.iter().map(|mesh| mesh.pieces.len()).sum();
        let mut parts = vec![
            count(meshes, "mesh").replace("meshs", "meshes"),
            count(pictures.len(), "picture"),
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
            name: name.to_string(),
        })
    }
}

impl Spot {
    fn folder(&self) -> PathBuf {
        self.folder.join(FOLDER).join(&self.key)
    }

    /// The copy to import, as a person can paste it in Studio's file window. It doesn't have the home
    /// folder's name in it, which is often the person's.
    pub fn shown(&self) -> String {
        let (home, by) = if cfg!(windows) {
            ("%USERPROFILE%", "\\")
        } else {
            ("~", "/")
        };
        [home, CONFIG_DIR, FOLDER, &self.key, &self.name].join(by)
    }

    /// Notes a person's yes to exactly `model`, in place of an earlier one for this file. Never call it
    /// for anyone else.
    pub fn give(&self, file: &str, model: &Model) -> Result<Yes, OperationError> {
        let what = "the yes couldn't be saved";
        let yes = Yes {
            format_version: FORMAT_VERSION,
            file: file.to_string(),
            sha256: model.file.sha256.clone(),
            bytes: model.file.bytes,
            at: rfc3339(SystemTime::now()),
            import: None,
        };
        make_private(&self.folder()).map_err(|err| failed(what, &err))?;
        let _turn = self.turn()?;
        write_via_temp(&self.folder(), &self.name, &model.bytes)
            .map_err(|err| failed(what, &err))?;
        self.write(&yes)?;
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

    /// Notes what became of a yes. False, and nothing is noted, if it isn't `was` any more: another
    /// agent used it, or the person gave a new one.
    pub fn change(&self, was: &Yes, now: &Yes) -> Result<bool, OperationError> {
        let _turn = self.turn()?;
        if self.read()? != *was {
            return Ok(false);
        }
        self.write(now).map(|()| true)
    }

    /// The model the person said yes to. Refuses a copy that isn't what they saw.
    pub fn model(&self, yes: &Yes) -> Result<ModelFile, OperationError> {
        let _turn = self.turn()?;
        match Model::read(&self.folder().join(&self.name)) {
            Ok(model) if model.file.sha256 == yes.sha256 => Ok(model.file),
            _ => Err(error(
                ErrorCode::ApprovalRequired,
                "copy_changed",
                format!(
                    "{} isn't the file the person said yes to any more, so it must not be imported. \
                     Tell them, and ask for a new yes.",
                    self.shown()
                ),
            )),
        }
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
        yes.filter(|yes| yes.format_version == FORMAT_VERSION)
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
            name: "crate.glb".into(),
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
        assert_eq!(spot.model(&yes).unwrap().sha256, first.file.sha256);
        assert!(!spot.shown().contains(&dir.path().display().to_string()));

        fs::copy(
            Path::new(FIXTURES).join("lopsided_axes.glb"),
            spot.folder().join("crate.glb"),
        )
        .unwrap();
        let refused = spot.model(&yes).unwrap_err();
        assert_eq!(refused.details.unwrap()["reason"], "copy_changed");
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
                arrived: None,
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

    #[test]
    fn a_damaged_or_newer_note_doesnt_count() {
        let dir = tempfile::tempdir().unwrap();
        let spot = spot(dir.path());
        let yes = spot.give("a.glb", &model("nested_parents.glb")).unwrap();
        let newer = Yes {
            format_version: 2,
            ..yes
        };
        for text in [
            "{".to_string(),
            "{}".into(),
            serde_json::to_string(&newer).unwrap(),
        ] {
            fs::write(spot.folder().join(RECORD), text).unwrap();
            let refused = spot.find().unwrap_err();
            assert_eq!(refused.code, ErrorCode::ApprovalRequired);
            assert_eq!(refused.details.unwrap()["reason"], "yes_unreadable");
        }
    }
}
