//! `asset.import_by_hand` (roadmap 2E): a prop to keep goes to Roblox through Studio's own importer,
//! and a person does that by hand. BetterStudio never uploads. It asks for the person's yes, gives the
//! steps, and checks what arrived.
//!
//! The yes is given with `betterstudio asset approve-upload`, which only works for a person at a
//! terminal. No operation gives one ([`yes`]).

pub mod steps;
pub mod yes;

use std::time::SystemTime;

use betterstudio_adapter_studio::import::arrived::{Arrival, ArrivedResult, cant_import};
use betterstudio_model_file::{MAX_FILE_BYTES, ModelFile};
use betterstudio_protocol::time::rfc3339;
use betterstudio_protocol::{DurationClass, ErrorCode, OperationError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ops::asset::{NEEDS, unreadable, until_cancelled};
use crate::tools::{Tool, ToolInfo, ToolRun, refuse_field};
use steps::{ACCOUNT, SETTINGS, Setting};
use yes::{Import, Model, Spot, Yes, Yeses};

/// What the check can't see, for every answer that has one.
const NOT_COMPARED: &str = "Not compared: where the parts are and which way they face, what is in the \
    pictures, colors, and which account it went to. Look at the model.";

/// What `asset.import_by_hand` takes.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ByHandRequest {
    /// The Studio to import in, from `studio.probe`.
    pub studio_id: String,
    /// The .glb file, in the project.
    pub file: String,
}

/// Where an import by hand stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ByHandResult {
    /// The person said yes, and has the steps to do.
    WaitingForPerson,
    /// The same, and a look found nothing new in the place.
    NothingArrived,
    /// The file is in the place, and what was compared matches. Only this is done.
    Arrived,
    /// Something else arrived.
    NotThisFile,
    /// Only a part of the file arrived.
    PartlyArrived,
    /// Something of the right size arrived, but nobody can tell that it is this file.
    CantTell,
    /// Something had arrived, and isn't in the place any more.
    Gone,
}

/// The file the yes is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ByHandFile {
    /// The file in the project.
    pub project_file: String,
    /// The copy to import, which is exactly what the person said yes to.
    pub import_this: String,
    /// Its checksum.
    pub sha256: String,
    /// Its size.
    pub bytes: u64,
    /// When the person said yes.
    pub yes_at: String,
}

/// What `asset.import_by_hand` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ByHandAnswer {
    /// Whether the model is in the place, whole. False means that there is something left to do, or
    /// that something went wrong.
    pub done: bool,
    /// Where it stands.
    pub result: ByHandResult,
    /// The same in a few sentences, with what to do now.
    pub summary: String,
    /// The Studio.
    pub studio_id: String,
    /// The place that is open there.
    pub place: String,
    /// The file.
    pub file: ByHandFile,
    /// Where the person sees which account it goes to.
    pub account: &'static str,
    /// For the person: every click, in order. Only there while the import is waiting for them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    /// Every setting in Studio's import window.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<Setting>,
    /// What arrived, compared with the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub found: Option<Arrival>,
    /// What wasn't compared.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_compared: Option<&'static str>,
}

/// `asset.import_by_hand`: asks for a person's yes, gives them the steps, and checks what arrived.
#[derive(Debug, Clone)]
pub struct ImportByHand {
    yeses: Yeses,
}

impl ImportByHand {
    /// With the yeses kept there.
    pub fn new(yeses: Yeses) -> Self {
        Self { yeses }
    }
}

const NAME: &str = "asset.import_by_hand";

impl Tool for ImportByHand {
    type Input = ByHandRequest;
    type Output = ByHandAnswer;

    fn info(&self) -> ToolInfo {
        ToolInfo {
            name: NAME,
            version: 1,
            description: "Gets a .glb prop to keep onto Roblox by a person's own import in Studio, and \
                          checks what arrived. It uploads nothing itself. Without the person's yes for \
                          this version of this file it is refused with approval_required, which says \
                          what to show them; only they can give it, in a terminal. With it, the answer \
                          has the steps to pass on to them, and waits: end your turn. Run it again \
                          with the same input once they are done. Only `done: true` means that it \
                          arrived.",
            duration: DurationClass::Seconds,
            cost: "A few calls that read the meshes in the place. Waits its turn behind the live \
                   edits and imports in that Studio.",
            needs: NEEDS,
            changes: &[
                (
                    "import_note",
                    "What became of the person's yes, in .betterstudio/imports/ in their home folder, \
                     and a mark in Studio's memory by which the place is known again until it is closed.",
                ),
                (
                    "undo_waypoints",
                    "Whatever the person could still Redo in Studio may be lost. Nothing in the place \
                     changes.",
                ),
            ],
            time_seconds: 90,
            file_bytes: Some(MAX_FILE_BYTES),
        }
    }

    fn files<'i>(&self, input: &'i ByHandRequest) -> Vec<(&'static str, &'i str)> {
        vec![("file", &input.file)]
    }

    fn run(&self, run: &ToolRun<'_>, input: ByHandRequest) -> Result<ByHandAnswer, OperationError> {
        let ctx = run.ctx();
        let path = &run.files()[0].path;
        let model = Model::read(path.path()).map_err(|err| unreadable(&err))?;
        can_import(&model)?;
        run.check_time()?;
        let spot = self.yeses.spot(ctx.project_session()?.project(), path)?;
        let ask = |reason: &str, why: &str| Err(no_yes(&input.file, &model, reason, why));
        let Some(yes) = spot.find()? else {
            return ask("no_yes", "No person has said yes to this file yet.");
        };
        let same = yes.sha256 == model.file.sha256;
        let waiting = (yes.import.as_ref()).is_some_and(|import| import.arrived.is_none());
        if !same && !waiting {
            return ask(
                "file_changed",
                "The file has changed since the person said yes, and a yes is for one version of it.",
            );
        }
        let approved = spot.model(&yes)?;
        run.check_time()?;

        let host = ctx.daemon().studio();
        let adapter = host.adapter();
        let sid = &input.studio_id;
        if let Some(import) = &yes.import {
            check_studio(import, sid)?;
        }
        until_cancelled(ctx, NAME, adapter.refuse_import_early(sid))?;
        let turn = ctx.edit_turn(sid)?;
        let answer = match &yes.import {
            None => {
                let mark = uuid::Uuid::new_v4().to_string();
                let before = until_cancelled(ctx, NAME, adapter.before_import(sid, &mark))?;
                let import = Import {
                    studio_id: sid.clone(),
                    place: before.place,
                    mark,
                    known: before.ids,
                    since: rfc3339(SystemTime::now()),
                    arrived: None,
                };
                note(&spot, &yes, &import)?;
                waiting_answer(&input, &spot, &yes, &import, ByHandResult::WaitingForPerson)
            }
            Some(import) => {
                let look = adapter.arrived(sid, &import.mark, &import.known, &approved);
                let found = until_cancelled(ctx, NAME, look)?;
                match (found.result, &import.arrived) {
                    (ArrivedResult::NothingArrived, None) => {
                        waiting_answer(&input, &spot, &yes, import, ByHandResult::NothingArrived)
                    }
                    (_, None) => {
                        let mut import = import.clone();
                        import.arrived = Some(rfc3339(SystemTime::now()));
                        note(&spot, &yes, &import)?;
                        found_answer(&input, &spot, &yes, &import, found)
                    }
                    (_, Some(_)) => found_answer(&input, &spot, &yes, import, found),
                }
            }
        };
        if !same {
            run.warn(
                "The file in the project has changed since the person said yes. This import is still \
                 about the version they said yes to, not the new one, which needs a yes of its own.",
            );
        }
        if answer.found.as_ref().is_some_and(|found| found.twice) {
            run.warn(
                "The file is in the place more than once, so it seems to have been uploaded more than \
                 once. Tell the person.",
            );
        }
        if let Some(warning) = turn.warning() {
            run.warn(&warning.message);
        }
        Ok(answer)
    }
}

/// Refuses a file that isn't a prop, before anyone is asked to upload it.
pub fn can_import(model: &Model) -> Result<(), OperationError> {
    match cant_import(&model.file) {
        Some(why) => Err(refuse_field(
            "file",
            "not_a_prop",
            &format!(" can't be imported this way: {why}"),
        )),
        None => Ok(()),
    }
}

/// The command that asks the person for their yes. They paste it in a terminal, so a name with a sign
/// that means something there isn't put in it.
fn command(file: &str) -> String {
    let file = if cfg!(windows) {
        file.replace('\\', "/")
    } else {
        file.to_string()
    };
    let is_plain = |c: char| c.is_alphanumeric() || " ._-/()".contains(c);
    if file.starts_with('-') || !file.chars().all(is_plain) {
        return "betterstudio asset approve-upload <file>".into();
    }
    format!("betterstudio asset approve-upload \"{file}\"")
}

/// What an agent is told without a yes: what to show the person, and no step.
fn no_yes(file: &str, model: &Model, reason: &str, why: &str) -> OperationError {
    let ModelFile { sha256, bytes, .. } = &model.file;
    let uploads = model.uploads();
    let command = command(file);
    OperationError {
        code: ErrorCode::ApprovalRequired,
        message: format!(
            "{why} Importing it uploads it to Roblox, so ask them first, and show them this. File: \
             {file:?}, {bytes} bytes, SHA-256 {sha256}. Uploaded: {uploads}, and whatever else is in \
             the file. It can't be undone. Account: {ACCOUNT} To say yes, they run `{command}` in a \
             terminal in the project folder. You can't say yes for them. Nothing was uploaded, and \
             nothing was changed in Studio."
        ),
        resource: None,
        details: Some(json!({
            "reason": reason,
            "file": file,
            "sha256": sha256,
            "bytes": bytes,
            "uploads": uploads,
            "can_be_undone": false,
            "account": ACCOUNT,
            "command_for_the_person": command,
        })),
        retriable: false,
    }
}

/// Refuses any Studio but the one the steps were given for.
fn check_studio(import: &Import, studio_id: &str) -> Result<(), OperationError> {
    if import.studio_id == studio_id {
        return Ok(());
    }
    let mut refused = refuse_field(
        "studio_id",
        "another_studio",
        &format!(
            " isn't the Studio this import is for. That is {:?}, with the place {:?}. If it was closed, \
             nobody can tell any more what arrived in it: look on Roblox whether the model was uploaded. \
             Importing it again is another upload, and needs a new yes from the person",
            import.studio_id, import.place
        ),
    );
    if let Some(Value::Object(details)) = &mut refused.details {
        details.insert("import_studio_id".into(), json!(import.studio_id));
        details.insert("import_place".into(), json!(import.place));
    }
    Err(refused)
}

/// Notes what became of the yes, unless somebody else did meanwhile.
fn note(spot: &Spot, yes: &Yes, import: &Import) -> Result<(), OperationError> {
    let mut now = yes.clone();
    now.import = Some(import.clone());
    if spot.change(yes, &now)? {
        return Ok(());
    }
    Err(OperationError {
        code: ErrorCode::CapabilityUnavailable,
        message:
            "Another agent used the person's yes for this file just now, or the person gave a \
                  new one. Run this again to see where the import stands."
                .into(),
        resource: None,
        details: Some(json!({ "reason": "yes_changed" })),
        retriable: true,
    })
}

fn answer(
    input: &ByHandRequest,
    spot: &Spot,
    yes: &Yes,
    import: &Import,
    result: ByHandResult,
    summary: String,
) -> ByHandAnswer {
    ByHandAnswer {
        done: result == ByHandResult::Arrived,
        result,
        summary,
        studio_id: import.studio_id.clone(),
        place: import.place.clone(),
        file: ByHandFile {
            project_file: input.file.clone(),
            import_this: spot.shown(),
            sha256: yes.sha256.clone(),
            bytes: yes.bytes,
            yes_at: yes.at.clone(),
        },
        account: ACCOUNT,
        steps: Vec::new(),
        settings: Vec::new(),
        found: None,
        not_compared: None,
    }
}

/// The steps, and that it is the person's turn.
fn waiting_answer(
    input: &ByHandRequest,
    spot: &Spot,
    yes: &Yes,
    import: &Import,
    result: ByHandResult,
) -> ByHandAnswer {
    let summary = if result == ByHandResult::NothingArrived {
        format!(
            "Nothing new is in the place since {}, so this still waits for a person. It doesn't show \
             that nothing was uploaded: ask them first whether they pressed Import. If they did, they \
             must not do it again: it would be a second upload. If they didn't, the steps are below.",
            import.since
        )
    } else {
        "Waiting for a person: give them the steps and settings below, word for word, and end your \
         turn. Don't do the steps yourself. When they say they are done, run this again with the same \
         input."
            .into()
    };
    let mut answer = answer(input, spot, yes, import, result, summary);
    answer.steps = steps::steps(&import.place, &spot.shown());
    answer.settings = SETTINGS.to_vec();
    answer
}

/// What arrived.
fn found_answer(
    input: &ByHandRequest,
    spot: &Spot,
    yes: &Yes,
    import: &Import,
    found: Arrival,
) -> ByHandAnswer {
    const AGAIN: &str =
        "Don't import it again without a new yes from the person: that is another upload.";
    let place = match &found.path {
        Some(path) => format!("{path:?}"),
        None => "the place, outside any model".into(),
    };
    let (matched, all) = (found.parts_matched, found.parts_in_file);
    let (result, summary) = match found.result {
        ArrivedResult::Arrived => (
            ByHandResult::Arrived,
            format!(
                "Done: all {all} parts of the file are in {place}, with their meshes and pictures on \
                 Roblox. The yes is used up."
            ),
        ),
        ArrivedResult::PartlyArrived => (
            ByHandResult::PartlyArrived,
            format!(
                "Only a part of the file arrived in {place}: {matched} of {all} parts were found, and \
                 `differences` says what is missing. If Studio is still importing, wait and run this \
                 again. {AGAIN}"
            ),
        ),
        ArrivedResult::NotThisFile => (
            ByHandResult::NotThisFile,
            format!(
                "What arrived in {place} doesn't match this file: {matched} of {all} parts were found, \
                 and `differences` says what is wrong. It may be another file, another setting, or \
                 somebody changed it since. Tell the person. {AGAIN}"
            ),
        ),
        ArrivedResult::CantTell => (
            ByHandResult::CantTell,
            format!(
                "Something of the right size arrived in {place}, but under other names, and Studio \
                 didn't let its triangles be counted. So it may be this file or another. Ask the person \
                 to look. {AGAIN}"
            ),
        ),
        ArrivedResult::NothingArrived => (
            ByHandResult::Gone,
            format!(
                "Something arrived in this place, first seen at {}, but it isn't in Workspace, \
                 ServerStorage or ReplicatedStorage any more. Somebody moved or deleted it. It is still \
                 on Roblox. {AGAIN}",
                import.arrived.as_deref().unwrap_or("an unknown time")
            ),
        ),
    };
    let mut answer = answer(input, spot, yes, import, result, summary);
    if result != ByHandResult::Gone {
        answer.found = Some(found);
        answer.not_compared = Some(NOT_COMPARED);
    }
    answer
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_file_name_cant_run_anything_in_the_persons_terminal() {
        let command = |file| super::command(file);
        assert_eq!(
            command("props/Kiste (alt) 箱.glb"),
            "betterstudio asset approve-upload \"props/Kiste (alt) 箱.glb\""
        );
        for file in [
            "$(rm x).glb",
            "`x`.glb",
            "a\";x;\".glb",
            "a%x%.glb",
            "--json.glb",
            "a\nb.glb",
        ] {
            assert_eq!(command(file), "betterstudio asset approve-upload <file>");
        }
    }
}
