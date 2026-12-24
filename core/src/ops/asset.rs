//! `asset.import` and `asset.check` (roadmap 2E, decision 0018): a model file built in the open
//! test place, and what is there compared with the file. Nothing is uploaded.
//!
//! `asset.import` changes the place, so it is a [`Handler`] of its own that gives a tool's facts;
//! `asset.check` only looks, so it is a [`Tool`].

use std::time::{Duration, Instant};

use betterstudio_adapter_studio::import::{
    Checked, Difference, ImportPlan, ImportRequest, LeftOutItem, ModelReport, ModelResult,
    SourceFile,
};
use betterstudio_adapter_studio::read::instance_resource;
use betterstudio_adapter_studio::revisions::InstanceKey;
use betterstudio_model_file::{MAX_FILE_BYTES, ReadError, read_file};
use betterstudio_protocol::{
    Acknowledgement, Change, ChangeKind, ChangeState, DurationClass, ErrorCode, EvidenceCheck,
    EvidenceKind, EvidenceResult, OperationError, ResourceRef, SideEffects, Tested, ToolFacts,
    Warning,
};
use betterstudio_toolkit::process::Stop;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::json;

use crate::evidence::EvidenceDraft;
use crate::ops::by_hand::{ImportByHand, yes::Yeses};
use crate::project::Project;
use crate::registry::{Context, Handler, OperationInfo, Outcome, Registry};
use crate::tools::{
    self, CheckedFile, DAEMON_STOPPING, Runs, STOP_SECONDS, STUDIO, SavedFile, Tool, ToolInfo,
    ToolRun, refuse_field,
};

/// Adds the `asset.*` operations to `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry.add(AssetImport {
        runs: registry.runs(),
    });
    registry.add_tool(AssetCheck);
    registry.add_tool(ImportByHand::new(Yeses::in_home()));
}

/// How long an import may take: the most any tool may. Of it, up to a third may go to waiting for
/// the Studio's edit turn, and the last 35 s are kept for the add and for reading back.
const IMPORT_SECONDS: u32 = tools::MOST_SECONDS;

pub(super) const NEEDS: &[(&str, &str)] = &[(
    STUDIO,
    "A copy of BetterStudio's fixture place, open in Edit mode.",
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
    /// The file that holds the whole report, when it was too long to give here: then `objects` is
    /// only there, and so is the rest of a list that has fewer things than its `total`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved: Option<SavedFile>,
}

/// How many differences, and how many things left out, an answer names. The saved file has them all.
const MOST_LISTED: usize = 20;

/// How long a text from a file or from Studio may be in a shortened answer, in characters.
const TEXT_CHARS: usize = 300;

impl ModelAnswer {
    /// `report`, or the start of it with the whole saved in a file, if it is too long. `errors` go
    /// in the same result. Whatever became of the import is said here in any case.
    fn new(
        project: &Project,
        tool: &str,
        mut report: ModelReport,
        errors: &[OperationError],
        warnings: &mut Vec<Warning>,
    ) -> Self {
        let long = report.differences.total.max(report.left_out.total) > MOST_LISTED;
        if !long && tools::fits(&(&report, errors), warnings) {
            return Self {
                report,
                saved: None,
            };
        }
        let whole = serde_json::to_vec_pretty(&report).expect("a report is plain data");
        let saved = tools::save(project, tool, "json", &whole)
            .or_else(|_| {
                // The same without the indents, which are most of it when it is a long list.
                let whole = serde_json::to_vec(&report).expect("a report is plain data");
                tools::save(project, tool, "json", &whole)
            })
            .map_err(|err| {
                warnings.push(Warning {
                    message: format!("A part of the report is left out: {}", err.message),
                    resource: None,
                });
            })
            .ok();
        let file = saved.as_ref().map(|file| file.path.clone());
        report.objects.clear();
        report.path = report.path.map(shorten);
        report.file.made_with = report.file.made_with.map(shorten);
        let mut most = MOST_LISTED;
        report.differences.shorten(most, file.as_deref());
        report.left_out.shorten(most, file.as_deref());
        for Difference {
            object,
            expected,
            found,
            ..
        } in &mut report.differences.first
        {
            for text in [expected, found] {
                if let serde_json::Value::String(text) = text {
                    *text = shorten(std::mem::take(text));
                }
            }
            *object = shorten(std::mem::take(object));
        }
        for LeftOutItem { detail, .. } in &mut report.left_out.first {
            *detail = shorten(std::mem::take(detail));
        }
        while most > 0 && !tools::fits(&(&report, errors), warnings) {
            most /= 2;
            report.differences.shorten(most, file.as_deref());
            report.left_out.shorten(most, file.as_deref());
        }
        Self { report, saved }
    }
}

fn shorten(text: String) -> String {
    if text.chars().count() <= TEXT_CHARS {
        return text;
    }
    text.chars()
        .take(TEXT_CHARS)
        .chain("\u{2026}".chars())
        .collect()
}

/// The file an input names, read and planned. `go_on` can end it between two steps.
fn plan(
    file: &CheckedFile,
    request: &ImportRequest,
    mut go_on: impl FnMut() -> Result<(), OperationError>,
) -> Result<(ImportPlan, SourceFile), OperationError> {
    let model = read_file(file.path.path()).map_err(|err| unreadable(&err))?;
    go_on()?;
    let name = request.model_name()?;
    let plan = ImportPlan::new(&model, name, request.options(), &mut go_on)?;
    let source = SourceFile {
        path: request.file.clone(),
        sha256: model.sha256,
        bytes: model.bytes,
        made_with: model.made_with,
    };
    Ok((plan, source))
}

/// Why a model file that was refused was, as an error.
pub fn unreadable(err: &ReadError) -> OperationError {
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
#[derive(Debug, Clone)]
pub struct AssetImport {
    runs: Runs,
}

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
        let project_id = ctx.project_session()?.project_id();
        let _place = self.runs.take(project_id, ends, ctx.stop)?;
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
    // All that can be refused, or takes long here, comes before the Studio is held up. It may also
    // have been cancelled while it waited for the connection's earlier requests.
    let go_on = || match (ctx.stop.asked(), crate::deadline::current()) {
        (Some(why), _) => Err(tools::cancelled(IMPORT.name, why, true)),
        (None, Some(end)) if Instant::now() >= end => Err(tools::out_of_time(&IMPORT, true)),
        _ => Ok(()),
    };
    go_on().map_err(nothing_added)?;
    let (plan, source) = plan(&file, input, go_on).map_err(nothing_added)?;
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
        until_cancelled(ctx, IMPORT.name, adapter.refuse_import_early(sid))
            .map_err(nothing_added)?;
        turn = Some(ctx.edit_turn(sid).map_err(nothing_added)?);
    }
    let held = Instant::now();
    let stop = cancelled(ctx.stop, IMPORT.name);
    let may_add = || ctx.sends_change();
    let done = host.run(adapter.import_model(&plan, sid, source, ctx.dry_run(), stop, may_add))?;
    let mut warnings = done.warnings;
    let seen = matches!(
        done.report.result,
        ModelResult::Matches | ModelResult::Differs | ModelResult::Empty
    );
    if done
        .change
        .is_some_and(|state| state != ChangeState::Planned)
        && let Some(why) = ctx.stop.asked()
    {
        let what = if why == DAEMON_STOPPING {
            "The daemon was told to stop"
        } else {
            "The cancel came too late"
        };
        // Only for a model that was seen: with nothing there, an undo takes back something else.
        let undo = if seen {
            " One undo in Studio removes the model, if nothing was done there since."
        } else {
            ""
        };
        warnings.push(Warning {
            message: format!(
                "{what}: the model was already being added, so the import went on to its end.{undo}"
            ),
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
        &outcome.errors,
        &mut warnings,
    ));
    outcome.warnings = warnings;
    Ok(outcome)
}

/// Says that an import that was cancelled or ran out of time before it had anything ready to add
/// changed nothing. Every other error at that point is a refusal, which says so itself.
fn nothing_added(mut error: OperationError) -> OperationError {
    if matches!(error.code, ErrorCode::Cancelled | ErrorCode::Timeout) {
        error.message = format!(
            "{}. Nothing was added to the place.",
            error.message.trim_end_matches('.')
        );
    }
    error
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
pub(super) fn until_cancelled<T>(
    ctx: &Context<'_>,
    tool: &str,
    work: impl Future<Output = Result<T, OperationError>>,
) -> Result<T, OperationError> {
    let host = ctx.daemon().studio();
    let cut_short = async { Err(cancelled(ctx.stop, tool).await) };
    host.run(host.adapter().unless(cut_short, work))?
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
                          from, or settles an asset.import that came back unknown. Changes nothing \
                          in the place. Takes the same input as asset.import. Says whether the \
                          model matches, differs, is empty (its meshes are gone, as after the place \
                          is saved and reopened) or isn't there.",
            duration: DurationClass::Seconds,
            cost: "A few calls that read the model in Studio, more for a large one. Waits its turn \
                   behind the live edits and imports in that Studio.",
            needs: NEEDS,
            changes: &[(
                "undo_waypoints",
                "Whatever the person could still Redo in Studio is lost. The undo history may get an \
                 \"Assistant\" step that changes nothing: on a Mac there was none, or one for \
                 a whole series of calls. On Windows nobody has counted.",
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
        let (plan, source) = plan(&run.files()[0], &input, || run.check_time())?;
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
        let answer = ModelAnswer::new(project, "asset.check", report, &[], &mut warnings);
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

    /// A cancel is heeded all the way through planning, not only before and after it.
    #[test]
    fn a_cancel_ends_the_planning_at_any_step() {
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/glb");
        let roots = crate::paths::ProjectRoots::new(fixtures.as_ref(), &[]).unwrap();
        let file = CheckedFile {
            path: roots.resolve("multi_material_prop.glb").unwrap(),
            bytes: 0,
        };
        let request = json!({ "studio_id": "s", "file": "multi_material_prop.glb" });
        let request: ImportRequest = serde_json::from_value(request).unwrap();
        // Planned until the cancel comes at the nth step; gives the steps it took.
        let steps = |nth: usize| {
            let mut asked = 0;
            let go_on = || {
                asked += 1;
                match asked < nth {
                    true => Ok(()),
                    false => Err(tools::cancelled(IMPORT.name, "cancel_requested", true)),
                }
            };
            let code = plan(&file, &request, go_on).map(|_| ()).map_err(|e| e.code);
            (asked, code)
        };
        let (all, planned) = steps(usize::MAX);
        assert_eq!(planned, Ok(()));
        assert!(all > 4, "{all}");
        for nth in 1..=all {
            assert_eq!(steps(nth), (nth, Err(ErrorCode::Cancelled)));
        }
    }
}
