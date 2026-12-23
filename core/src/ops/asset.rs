//! `asset.import` and `asset.check` (roadmap 2E, decision 0018): a model file built in the open
//! test place, and what is there compared with the file. Nothing is uploaded.
//!
//! `asset.import` changes the place, so it is a [`Handler`] of its own that gives a tool's facts;
//! `asset.check` only looks, so it is a [`Tool`].

use std::time::{Duration, Instant};

use betterstudio_adapter_studio::import::{
    Checked, ImportPlan, ImportRequest, ModelReport, SourceFile,
};
use betterstudio_adapter_studio::read::instance_resource;
use betterstudio_adapter_studio::revisions::InstanceKey;
use betterstudio_model_file::{MAX_FILE_BYTES, ReadError, read_file};
use betterstudio_protocol::{
    Acknowledgement, Change, ChangeKind, ChangeState, DurationClass, EvidenceCheck, EvidenceKind,
    EvidenceResult, OperationError, ResourceRef, SideEffects, Tested, ToolFacts, Warning,
};
use betterstudio_toolkit::process::Stop;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::json;

use crate::evidence::EvidenceDraft;
use crate::project::Project;
use crate::registry::{Context, Handler, OperationInfo, Outcome, Registry};
use crate::tools::{
    self, CheckedFile, STOP_SECONDS, STUDIO, SavedFile, Tool, ToolInfo, ToolRun, refuse_field,
};

/// Adds the `asset.*` operations to `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry.add(AssetImport);
    registry.add_tool(AssetCheck);
}

/// How long an import may take: the most any tool may. Of it, up to a third may go to waiting for
/// the Studio's edit turn, and the last 35 s are kept for the add and for reading back.
const IMPORT_SECONDS: u32 = tools::MOST_SECONDS;

const NEEDS: &[(&str, &str)] = &[(
    STUDIO,
    "Roblox Studio with a copy of BetterStudio's fixture place open, in Edit mode.",
)];

/// The import as a tool.
const IMPORT: ToolInfo = ToolInfo {
    name: "asset.import",
    version: 1,
    description: "Builds a .glb file's model in the open test place, reads it back and compares names, \
                  parents, positions, sizes, triangles, collision and materials with the file. Only \
                  adds: it never replaces, changes or deletes anything. Nothing is uploaded: the \
                  model is local, has no Roblox asset ID, and loses its meshes and textures once \
                  the place is saved and reopened.",
    duration: DurationClass::Minutes,
    cost: "Holds that Studio's edit turn until it ends, usually seconds and at most 120 s; other \
           agents' edits there fail after waiting 20 s. One undo removes the model. Empties \
           Studio's Redo.",
    needs: NEEDS,
    changes: &[
        ("model", "The new model in Workspace."),
        (
            "studio_memory",
            "What a run that stopped early had prepared, until the next import or the place is \
             closed.",
        ),
    ],
    time_seconds: IMPORT_SECONDS,
    file_bytes: Some(MAX_FILE_BYTES),
};

/// What `asset.import` and `asset.check` return.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ModelAnswer {
    /// What is in Studio, and how it compares with the file.
    #[serde(flatten)]
    pub report: ModelReport,
    /// The file that holds the whole report, when `objects` was too long to give here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved: Option<SavedFile>,
}

impl ModelAnswer {
    /// `report`, with its list of objects saved in a file instead if it is too long. Whatever
    /// became of the import is said here in any case.
    fn new(
        project: &Project,
        tool: &str,
        mut report: ModelReport,
        warnings: &mut Vec<Warning>,
    ) -> Self {
        if tools::fits(&report, warnings) {
            return Self {
                report,
                saved: None,
            };
        }
        let whole = serde_json::to_vec_pretty(&report).expect("a report is plain data");
        let saved = tools::save(project, tool, "json", &whole)
            .map_err(|err| {
                warnings.push(Warning {
                    message: format!("The list of objects is left out: {}", err.message),
                    resource: None,
                });
            })
            .ok();
        report.objects.clear();
        for item in &mut report.left_out.first {
            shorten(&mut item.detail);
        }
        Self { report, saved }
    }
}

/// A sentence about one thing in a file can be made as long as the file likes.
fn shorten(text: &mut String) {
    if text.chars().count() > 300 {
        *text = text.chars().take(300).chain("…".chars()).collect();
    }
}

/// The file an input names, read and planned.
fn plan(
    file: &CheckedFile,
    request: &ImportRequest,
) -> Result<(ImportPlan, SourceFile), OperationError> {
    let model = read_file(file.path.path()).map_err(|err| unreadable(&err))?;
    let plan = ImportPlan::new(&model, request.model_name()?, request.options())?;
    let source = SourceFile {
        path: request.file.clone(),
        sha256: model.sha256,
        bytes: model.bytes,
        made_with: model.made_with,
    };
    Ok((plan, source))
}

fn unreadable(err: &ReadError) -> OperationError {
    let reason = match err {
        ReadError::Unreadable(_) => "unreadable",
        ReadError::Changed => "file_changed",
        ReadError::FileTooBig => "too_large",
        ReadError::NotGlb(_) => "not_glb",
        ReadError::Broken(_) => "broken",
        ReadError::Unsupported(_) => "unsupported",
        ReadError::MeshTooBig(_) => "mesh_too_big",
        ReadError::TooMuch(_) => "too_much",
    };
    let mut refused = refuse_field("file", reason, "");
    refused.message = format!("`file`: {err} Nothing was changed in Studio.");
    refused.retriable = matches!(err, ReadError::Changed);
    refused
}

/// `asset.import`: builds a model file in the open test place.
#[derive(Debug, Clone, Copy)]
pub struct AssetImport;

impl Handler for AssetImport {
    type Input = ImportRequest;
    type Output = ModelAnswer;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: IMPORT.name,
            version: IMPORT.version,
            description: IMPORT.description,
            side_effects: SideEffects::ChangesProject,
            duration: IMPORT.duration,
            cost: IMPORT.cost,
            needs_editor: true,
            deadline_seconds: Some(IMPORT.time_seconds + STOP_SECONDS),
        }
    }

    fn tool(&self) -> Option<ToolFacts> {
        Some(IMPORT.facts())
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: ImportRequest,
    ) -> Result<Outcome<ModelAnswer>, OperationError> {
        let ends = Instant::now() + Duration::from_secs(IMPORT.time_seconds.into());
        crate::deadline::within(ends, || import(ctx, &input))
    }
}

fn import(
    ctx: &Context<'_>,
    input: &ImportRequest,
) -> Result<Outcome<ModelAnswer>, OperationError> {
    let project = ctx.project_session()?.project();
    if ctx.request().expected_revision.is_some() {
        return Err(refuse_field(
            "expected_revision",
            "not_taken",
            " can't be given to asset.import: it adds something new, so there is no revision to \
             compare it with",
        ));
    }
    let file = tools::check_file(ctx, &IMPORT, "file", &input.file)?;
    // All that can be refused, or takes long here, comes before the Studio is held up.
    let (plan, source) = plan(&file, input)?;
    // It may have been cancelled meanwhile, or while it waited for the connection's earlier requests.
    if let Some(why) = ctx.stop.asked() {
        return Err(tools::cancelled(IMPORT.name, why, true));
    }
    let sid = &input.studio_id;
    let resource = instance_resource(
        sid,
        &InstanceKey::PathClass {
            path: format!("Workspace.{}", plan.name()),
            class: "Model".into(),
        },
    )?;
    let host = ctx.daemon().studio();
    let adapter = host.adapter();
    let mut turn = None;
    if !ctx.dry_run() {
        until_cancelled(ctx, IMPORT.name, adapter.refuse_import_early(sid))?;
        turn = Some(ctx.edit_turn(sid)?);
    }
    let held = Instant::now();
    let stop = cancelled(ctx.stop, IMPORT.name);
    let done = host.run(adapter.import_model(&plan, sid, source, ctx.dry_run(), stop))?;
    let mut warnings = done.warnings;
    if done
        .change
        .is_some_and(|state| state != ChangeState::Planned)
        && ctx.stop.asked().is_some()
    {
        warnings.push(Warning {
            message: "The cancel came too late: the model was already being added, so the import \
                      went on to its end. One undo in Studio removes the model."
                .into(),
            resource: None,
        });
    }
    if let Some(turn) = turn {
        warnings.extend(turn.warning());
        if held.elapsed() > Duration::from_secs(20) {
            warnings.push(Warning {
                message: format!(
                    "This held the Studio's edit turn for {} s, so other agents' edits there may \
                     have failed with timeout. They can be sent again.",
                    held.elapsed().as_secs()
                ),
                resource: None,
            });
        }
    }
    let mut outcome = Outcome::empty();
    if let Some(state) = done.change {
        outcome.changes.push(Change {
            resource: resource.clone(),
            kind: ChangeKind::Created,
            state,
            evidence_ids: Vec::new(),
        });
        if state != ChangeState::Planned {
            let draft = draft(&resource, sid, plan.name(), &done.checks);
            outcome.evidence.push(draft);
        }
        outcome.acknowledgement = match state {
            ChangeState::Verified => Acknowledgement::Readback,
            ChangeState::Synced => Acknowledgement::Destination,
            _ => Acknowledgement::None,
        };
    }
    outcome.errors = done.errors;
    outcome.output = Some(ModelAnswer::new(
        project,
        IMPORT.name,
        done.report,
        &mut warnings,
    ));
    outcome.warnings = warnings;
    Ok(outcome)
}

/// Done once the tool's run is cancelled, with the error that says so.
async fn cancelled(stop: &Stop, tool: &str) -> OperationError {
    loop {
        if let Some(why) = stop.asked() {
            return tools::cancelled(tool, why, true);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Runs a part of a tool's work that changes nothing in the place, until it is done or the run is
/// cancelled.
fn until_cancelled<T>(
    ctx: &Context<'_>,
    tool: &str,
    work: impl Future<Output = Result<T, OperationError>>,
) -> Result<T, OperationError> {
    ctx.daemon().studio().run(async {
        tokio::select! {
            biased;
            error = cancelled(ctx.stop, tool) => Err(error),
            done = work => done,
        }
    })?
}

/// The evidence for the added model: one check for each kind of thing that was compared.
fn draft(resource: &ResourceRef, studio_id: &str, name: &str, checks: &[Checked]) -> EvidenceDraft {
    let mut found: Vec<EvidenceCheck> = checks
        .iter()
        .map(|check| EvidenceCheck {
            name: check.name.into(),
            result: check.result,
            expected: Some(json!(check.expected)),
            measured: Some(json!(check.matched)),
            note: Some("how many comparisons were to match, and how many did".into()),
        })
        .collect();
    if found.is_empty() {
        found.push(EvidenceCheck {
            name: "read_back".into(),
            result: EvidenceResult::Inconclusive,
            expected: None,
            measured: None,
            note: Some("the model wasn't read back".into()),
        });
    }
    EvidenceDraft {
        change: resource.clone(),
        kind: EvidenceKind::Readback,
        tested: vec![Tested {
            resource: resource.clone(),
            revision: None,
            studio_id: Some(studio_id.to_string()),
            path: Some(format!("Workspace.{name}")),
        }],
        checks: found,
        state_in_output: Some("/state".into()),
    }
}

/// `asset.check`: compares a model in the open test place with its file.
#[derive(Debug, Clone, Copy)]
pub struct AssetCheck;

impl Tool for AssetCheck {
    type Input = ImportRequest;
    type Output = ModelAnswer;

    fn info(&self) -> ToolInfo {
        ToolInfo {
            name: "asset.check",
            version: 1,
            description: "Compares a model in the open test place with the .glb file it was built \
                          from, and changes nothing. Takes the same input as asset.import. Says \
                          whether it matches, differs, is empty (its meshes are gone, as after the \
                          place is saved and reopened) or isn't there, and settles an asset.import \
                          whose outcome is unknown.",
            duration: DurationClass::Seconds,
            cost: "A few calls that read the model in Studio, more for a large one. Waits its turn \
                   behind the live edits and imports in that Studio.",
            needs: NEEDS,
            changes: &[(
                "redo",
                "Studio's Redo is emptied, as by any script that runs there.",
            )],
            time_seconds: 90,
            file_bytes: IMPORT.file_bytes,
        }
    }

    fn check(&self, input: &ImportRequest) -> Result<(), OperationError> {
        input.model_name().map(|_| ())
    }

    fn files<'i>(&self, input: &'i ImportRequest) -> Vec<(&'static str, &'i str)> {
        vec![("file", &input.file)]
    }

    fn run(&self, run: &ToolRun<'_>, input: ImportRequest) -> Result<ModelAnswer, OperationError> {
        let ctx = run.ctx();
        let (plan, source) = plan(&run.files()[0], &input)?;
        let host = ctx.daemon().studio();
        let adapter = host.adapter();
        let name = AssetCheck.info().name;
        until_cancelled(ctx, name, adapter.refuse_import_early(&input.studio_id))?;
        // It runs Luau in the edit data model, and would see an import half way.
        let turn = ctx.edit_turn(&input.studio_id)?;
        let check = adapter.check_model(&plan, &input.studio_id, source);
        let (report, mut warnings) = until_cancelled(ctx, name, check)?;
        warnings.extend(turn.warning());
        let project = ctx.project_session()?.project();
        let answer = ModelAnswer::new(project, "asset.check", report, &mut warnings);
        for warning in &warnings {
            run.warn(&warning.message);
        }
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use betterstudio_protocol::ErrorCode;

    use super::*;

    #[test]
    fn a_name_comes_from_the_file_unless_one_is_given() {
        let named = |file: &str, name: Option<&str>| {
            let input = json!({ "studio_id": "s", "file": file, "name": name });
            let request: ImportRequest = serde_json::from_value(input).unwrap();
            request.model_name().map_err(|e| e.code)
        };
        assert_eq!(
            named("props/Old crate.v2.glb", None).unwrap(),
            "Old crate.v2"
        );
        assert_eq!(named(r"props\Kiste.glb", None).unwrap(), "Kiste");
        assert_eq!(named("a.glb", Some("Caisse n° 1")).unwrap(), "Caisse n° 1");
        for name in ["", "  ", "a\nb", &"x".repeat(101)] {
            assert_eq!(named("a.glb", Some(name)), Err(ErrorCode::InvalidRequest));
        }
    }
}
