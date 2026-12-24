//! `mesh.inspect`: what is in a `.blend` file, and what is wrong with its meshes (roadmap 2A, spec
//! §19.1).
//!
//! Blender measures the meshes and works out where everything is, with the script in
//! `toolkit/src/blender/mesh_inspect.py`, in a clean copy of the file ([`super::blend_files`]). The
//! rest, such as materials and pictures, is read from the file itself, without Blender.
//!
//! This is the daemon's side. It decides which files may be read, copies them, and runs the programs
//! that read them: [`super::reader`] and Blender. What they say of a file's inside goes on to the agent
//! without being taken apart here.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use betterstudio_protocol::text::one_line;
use betterstudio_protocol::{DurationClass, ErrorCode, OperationError};
#[cfg(feature = "test-support")]
use betterstudio_toolkit::blender::sandbox::Sandbox;
use betterstudio_toolkit::blender::{self, MESH_INSPECT};
use betterstudio_toolkit::process;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::json;
use serde_json::value::RawValue;

use super::blend_files::{
    Given, Hand, Handed, MOST_COPIED, Missing, Wanted, given_name, too_much_copied,
};
use super::blender::{BLENDER, Blenders, Found};
use super::mesh_report::{
    HandedOver, InspectedFile, MOST_FOUND, MeshReport, Report, Reported, Task, broke,
};
use super::reader::{self, LIGHTER, Reader, no_private_copy, too_much_memory};
use super::reuse::{self, Kept, Seen, Source};
use super::{Tool, ToolInfo, ToolRun, bad_value, ended_early, failure, is_about_the_sandbox};
use crate::paths::display_path;

/// The tool. Its default uses the Blender the person at this computer decided on.
#[derive(Debug)]
pub struct MeshInspect {
    blenders: Blenders,
    /// The program that reads files.
    reader: fn() -> io::Result<PathBuf>,
    limits: MeshLimits,
    kept: Kept<Answer>,
}

/// How much one run may take, besides the time and memory every tool has. [`Default`] is what counts;
/// a test can have less.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeshLimits {
    /// The memory of the program that reads files, in bytes. A file with 45,000 objects takes about a
    /// tenth of it.
    pub reader_memory: u64,
    /// All private copies together on the disk, in bytes.
    pub copied: u64,
}

impl Default for MeshLimits {
    fn default() -> Self {
        Self {
            reader_memory: 2 << 30,
            copied: MOST_COPIED,
        }
    }
}

impl Default for MeshInspect {
    fn default() -> Self {
        Self {
            blenders: Blenders::default(),
            reader: process::this_program,
            limits: MeshLimits::default(),
            kept: Kept::default(),
        }
    }
}

#[cfg(feature = "test-support")]
impl MeshInspect {
    /// Test-only: the tool on a computer whose person's choice is in the file `choice`, and which
    /// has the Blenders `installed` gives. `reader` gives the daemon's program, which a test isn't.
    pub fn on(
        choice: PathBuf,
        installed: fn() -> Vec<PathBuf>,
        reader: fn() -> io::Result<PathBuf>,
    ) -> Self {
        Self {
            blenders: Blenders {
                choice: Some(choice),
                installed,
                ..Blenders::default()
            },
            reader,
            limits: MeshLimits::default(),
            kept: Kept::default(),
        }
    }

    /// Test-only: the same with other limits.
    pub fn within(self, limits: MeshLimits) -> Self {
        Self { limits, ..self }
    }

    /// Test-only: the same on a system with another sandbox. It is asked for at each run.
    pub fn held_by(mut self, sandbox: fn() -> Sandbox) -> Self {
        self.blenders.sandbox = sandbox;
        self
    }
}

/// An answer as it is kept: with what the run warned about.
type Answer = (MeshAnswer, Vec<String>);

/// A [`MeshReport`] as JSON, as the reader wrote it. It can be long, so all who have it share it.
#[derive(Debug, Clone, JsonSchema)]
#[schemars(transparent)]
pub struct MeshAnswer(#[schemars(with = "MeshReport")] Arc<RawValue>);

impl Serialize for MeshAnswer {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

/// What to inspect.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MeshInput {
    /// The .blend file, relative to the project folder.
    pub file: String,
    /// Which scene to inspect, by name. Default: the one the file opens with.
    #[serde(default)]
    pub scene: Option<String>,
    /// Only these objects, by name. Default: every object in the scene.
    #[serde(default)]
    pub objects: Option<Vec<String>>,
    /// Also give the UV coordinates of every face corner. That makes a long answer: name a few
    /// objects with it.
    #[serde(default)]
    pub uv_coordinates: bool,
}

impl Tool for MeshInspect {
    type Input = MeshInput;
    type Output = MeshAnswer;

    fn info(&self) -> ToolInfo {
        ToolInfo {
            name: "mesh.inspect",
            version: 1,
            description: "Describes a .blend file's meshes (size, place, faces, materials, UVs) and \
                          their faults.",
            duration: DurationClass::Seconds,
            cost: "A few seconds of Blender. Free.",
            needs: &[BLENDER],
            changes: &[],
            time_seconds: 120,
            file_bytes: Some(200 * 1024 * 1024),
        }
    }

    fn check(&self, input: &MeshInput) -> Result<(), OperationError> {
        if input.objects.as_ref().is_some_and(Vec::is_empty) {
            return Err(bad_value(
                "objects",
                "is empty: name an object, or leave it out for all of them",
            ));
        }
        Ok(())
    }

    fn files<'i>(&self, input: &'i MeshInput) -> Vec<(&'static str, &'i str)> {
        vec![("file", &input.file)]
    }

    fn run(&self, run: &ToolRun<'_>, input: MeshInput) -> Result<MeshAnswer, OperationError> {
        let blender = self.blenders.find(run)?;
        // The same input can lead to another file: through a link that was changed, for one.
        let [program, version, sandbox] = blender.depends_on();
        let file = display_path(run.files()[0].path.path());
        let depends_on = [file, program, version, sandbox];
        let key = reuse::key(run, &input, &depends_on.each_ref().map(String::as_str))?;
        let (answer, warnings) = match self.kept.get(run, &key)? {
            Some(kept) => {
                run.is_from_blender(blender.sandbox.label());
                kept
            }
            None => {
                let (kept, sources) = self.inspect(run, &input, &blender)?;
                self.kept.keep(key, sources, &kept);
                kept
            }
        };
        for warning in &warnings {
            run.warn(warning);
        }
        Ok(answer)
    }
}

impl MeshInspect {
    /// Inspects the file, and gives the answer with the files it came from.
    fn inspect(
        &self,
        run: &ToolRun<'_>,
        input: &MeshInput,
        blender: &Found,
    ) -> Result<(Answer, Vec<Source>), OperationError> {
        let file = &run.files()[0].path;
        let no_folder = |err: io::Error| {
            no_private_copy(&format!("its private folder couldn't be made: {err}"))
        };
        // Two folders, so that Blender finds only clean copies beside its own.
        let reads_in = blender::private_folder().map_err(no_folder)?;
        let reads_in = reads_in.path();
        let script = blender::script(MESH_INSPECT).map_err(no_folder)?;
        let reads = Reader {
            program: (self.reader)().map_err(no_folder)?,
            memory: self.limits.reader_memory,
        };
        let path = run.ctx().project_session()?.project().roots().spelled(file);
        // Its project may have been opened by way of a link, which can lead somewhere else by now.
        if !matches!(run.ctx().resolve_path(&path), Ok(now) if now.path() == file.path()) {
            return Err(failure(
                ErrorCode::Internal,
                "the project's folder was opened through a link that now leads somewhere else, so \
                 nothing was read. Open the project again, in a new session"
                    .into(),
                json!({ "reason": "project_moved" }),
            ));
        }

        let mut files = Files::default();
        let into = reads_in.join(given_name(0));
        let seen = reuse::copy(run, Path::new(&path), &into)?;
        let Seen::File { bytes, sha256 } = seen.clone() else {
            return Err(changed("the file"));
        };
        files.add(path, seen);
        let mut hand = Hand {
            given: vec![files.given(0)],
            into: script.folder().to_path_buf(),
            blender: (blender.version.number.0, blender.version.number.1),
            blender_name: blender.version.name.clone(),
            copied: bytes,
            most_copied: self.limits.copied,
        };
        let scene = loop {
            let task = Task::HandOver(hand, input.scene.clone());
            let (found, _) = reader::ask(run, &reads, reads_in, &task)?;
            let Missing {
                files: wanted,
                copied: by_reader,
            } = match found {
                HandedOver::Ready(scene) => break scene,
                HandedOver::Wants(wanted) => wanted,
            };
            let Task::HandOver(asked, _) = task else {
                unreachable!("it was just made")
            };
            hand = asked;
            for library in wanted {
                let at = files.0.len();
                let into = reads_in.join(given_name(at));
                let seen = look_at_library(run, &library, &into)?;
                if let Seen::File { bytes, .. } = seen {
                    hand.copied += bytes;
                }
                if hand.copied + by_reader > hand.most_copied {
                    return Err(too_much_copied(hand.most_copied));
                }
                files.add(library.path, seen);
                hand.given.push(files.given(at));
            }
        };

        let request = json!({
            "file": Handed::copy(script.folder()),
            "scene": scene,
            "objects": input.objects,
            "uv_coordinates": input.uv_coordinates,
            "most_bytes": MOST_FOUND,
        });
        script.ask(&request).map_err(no_folder)?;
        let ran = match run.blender(blender, &script) {
            Err(err) if ended_early(&err) || is_about_the_sandbox(&err) => return Err(err),
            ran => ran.map_err(|err| crashed(err, input, blender)),
        };
        // What was copied has to be what is there still, or the answer is about something that is gone.
        files.are_the_same(run)?;
        let sandbox = ran?;

        let mut asked = Report {
            input: input.clone(),
            file: InspectedFile {
                path: file.relative_string(),
                bytes,
                sha256,
            },
            blender: blender.version.name.clone(),
            sandbox,
            ran_in: script.folder().to_path_buf(),
            pictures: Vec::new(),
        };
        loop {
            let task = Task::Report(asked);
            let (found, more) = reader::ask(run, &reads, reads_in, &task)?;
            let wanted = match found {
                Reported::Done(warnings) => {
                    let answer = String::from_utf8(more).map_err(io::Error::other);
                    let answer = answer.and_then(|answer| Ok(RawValue::from_string(answer)?));
                    let answer = answer.map_err(|err| broke("no_result", &err.to_string()))?;
                    return Ok(((MeshAnswer(answer.into()), warnings), files.0));
                }
                Reported::TooMuch { objects } => {
                    return Err(too_much(run, input, objects, &more));
                }
                Reported::Wants(wanted) => wanted,
            };
            let Task::Report(report) = task else {
                unreachable!("it was just made")
            };
            asked = report;
            for path in wanted {
                let seen = reuse::look(run, &path)?;
                asked.pictures.push((path.clone(), (&seen).into()));
                files.add(path, seen);
            }
        }
    }
}

/// The files an answer comes from: the one asked about, those it links to, and the pictures.
#[derive(Default)]
struct Files(Vec<Source>);

impl Files {
    fn add(&mut self, path: String, seen: Seen) {
        self.0.push(Source { path, seen });
    }

    fn given(&self, at: usize) -> Given {
        let file = &self.0[at];
        Given {
            path: file.path.clone(),
            is_there: matches!(file.seen, Seen::File { .. }),
        }
    }

    /// Looks at them once more: if one isn't what it was when it was copied, there is no answer.
    fn are_the_same(&self, run: &ToolRun<'_>) -> Result<(), OperationError> {
        for (at, file) in self.0.iter().enumerate() {
            if reuse::look(run, &file.path)? != file.seen {
                return Err(changed(match at {
                    0 => "the file",
                    _ => "a file it links to",
                }));
            }
        }
        Ok(())
    }
}

/// Refuses an answer that is over the limit, and says how to get one that isn't. `names` are those of
/// all the scene's objects, as JSON, if they are known.
fn too_much(
    run: &ToolRun<'_>,
    input: &MeshInput,
    objects: Option<usize>,
    names: &[u8],
) -> OperationError {
    let saved = match objects {
        Some(_) => run.save("json", names).ok(),
        None => None,
    };
    let (field, mut problem) = if input.uv_coordinates {
        (
            "uv_coordinates",
            "asks for an answer over 64 MB: leave it out, or name fewer `objects`".to_string(),
        )
    } else if input.objects.is_some() {
        (
            "objects",
            "asks for an answer over 64 MB: name fewer".to_string(),
        )
    } else {
        let count = objects.map_or("all".into(), |count| format!("all {count}"));
        (
            "objects",
            format!("is left out, and an answer about {count} objects is over 64 MB: name some"),
        )
    };
    if let Some(saved) = &saved {
        problem = format!("{problem}. The names of all objects are in {}", saved.path);
    }
    let mut err = bad_value(field, &problem);
    if let (Some(details), Some(saved)) = (&mut err.details, saved) {
        details["names"] = json!(saved);
    }
    err
}

/// Copies a library into `into`, if it is a file that may be read.
fn look_at_library(
    run: &ToolRun<'_>,
    library: &Wanted,
    into: &Path,
) -> Result<Seen, OperationError> {
    let by = library.by.as_ref();
    let by = by.map(|by| format!("{:?}", one_line(by)));
    let refuse = |code, reason: &str, why: &str| {
        let who = by.as_ref().map_or("`file`".to_string(), |by| {
            format!("{by}, which `file` links to,")
        });
        let mut details = json!({ "field": "file", "reason": reason });
        if let Some(by) = &library.by {
            details["linked_file"] = json!(one_line(by));
        }
        Err(failure(
            code,
            format!("{who} links to {:?}, {why}", one_line(&library.filepath)),
            details,
        ))
    };
    match reuse::look_and_copy(run, &library.path, into)? {
        Seen::Outside => refuse(
            ErrorCode::PathOutsideProject,
            "linked_file_outside",
            &format!(
                "which is outside the project or this session's scope, so it wasn't opened. Move it into \
                 the project, open {} in Blender and have it link to it there (in the Outliner, Blender \
                 File view: right-click the library, Relocate). Or open `file` and pack all it links to \
                 into it (File, External Data, Pack Linked Libraries)",
                by.as_deref().unwrap_or("`file`")
            ),
        ),
        Seen::TooBig => refuse(
            ErrorCode::InvalidRequest,
            "too_large",
            "which is over the tool's file size limit",
        ),
        Seen::Unreadable => refuse(
            ErrorCode::InvalidRequest,
            "linked_file_unreadable",
            "which is there but can't be read. Check who may read it",
        ),
        seen => Ok(seen),
    }
}

fn changed(what: &str) -> OperationError {
    OperationError {
        retriable: true,
        ..failure(
            ErrorCode::Internal,
            format!(
                "{what} changed while it was read, so there is no answer for either version; run it \
                 again"
            ),
            json!({ "reason": "file_changed" }),
        )
    }
}

/// Tells a Blender that broke down from one whose script failed: that one gives exit code 1.
fn crashed(err: OperationError, input: &MeshInput, blender: &Found) -> OperationError {
    let details = err.details.as_ref();
    if details.is_some_and(|details| details["reason"] == json!("too_much_memory")) {
        let one = input
            .objects
            .as_ref()
            .is_some_and(|objects| objects.len() == 1);
        let help = match (input.uv_coordinates, one) {
            (true, true) => "Leave `uv_coordinates` out".to_string(),
            (true, false) => "Leave `uv_coordinates` out, or name fewer `objects`".to_string(),
            (false, true) => LIGHTER.to_string(),
            (false, false) => format!("Name fewer `objects`. If that isn't enough: {LIGHTER}"),
        };
        return too_much_memory(err, "Blender's work on", &help);
    }
    let failed = details.is_some_and(|details| details["reason"] == json!("program_failed"));
    if !failed || details.is_some_and(|details| details["exit_code"] == json!(1)) {
        return err;
    }
    let mut details = details.cloned().unwrap_or_default();
    details["reason"] = json!("blender_crashed");
    failure(
        ErrorCode::Internal,
        format!(
            "Blender {} crashed while it read `file`. Running it again won't help. Something in the \
             file is likely damaged or made to break Blender, or this Blender has a mistake that the \
             file sets off. If the file is from a stranger, nobody should open it. If the person made \
             it or trusts who did, saving it again in Blender may help",
            blender.version.name
        ),
        details,
    )
}
