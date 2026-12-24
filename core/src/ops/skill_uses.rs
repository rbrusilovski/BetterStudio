//! Using a skill (roadmap 2B, decision 0019): `skills.use` starts a use and gives the entry page,
//! `skills.read` gives another part, and `skills.report` says what each page cost. `skills.run` and
//! `skills.run_change` run the tools that a skill declares.
//!
//! Only `skills.run_change` changes anything of the project's. BetterStudio notes in
//! `.betterstudio/skill-uses/` which versions a use began with, what it has read and which tools
//! it called, so that its limits hold and an update meanwhile doesn't change it.

use std::collections::BTreeMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use betterstudio_protocol::{
    DurationClass, Operation, OperationError, SKILLS_RUN, SKILLS_RUN_CHANGE, SideEffects,
    ToolFacts, Warning,
};
use betterstudio_skill_package::{SkillId, SkillVersion, tokens};
use betterstudio_skill_store::{
    AllowedTool, Approvals, INSTRUCTION_TOKENS, OTHER_TOKENS, Page, Shelf, Store, UseReport,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::deadline;
use crate::ops::skills::{SkillInput, computer, skill_id, with_store};
use crate::registry::{Context, Handler, OperationInfo, Outcome, Registry};
use crate::tools::{MOST_SECONDS, STOP_SECONDS, ToolInfo, refuse_field};

pub(super) fn register(registry: &mut Registry) {
    registry.add(SkillsUse);
    registry.add(SkillsRead);
    registry.add(SkillsReport);
    registry.add(SkillsRun);
    registry.add(SkillsRunChange);
}

const COST: &str = "Reads the files of the skill and of those it needs, and notes in \
                    .betterstudio/skill-uses/ what was sent.";

fn info(name: &'static str, description: &'static str) -> OperationInfo {
    OperationInfo {
        name,
        version: 1,
        description,
        side_effects: SideEffects::ReadOnly,
        duration: DurationClass::Instant,
        cost: COST,
        needs_editor: false,
        deadline_seconds: Some(30),
    }
}

/// Refuses a key: a repeat would get the first answer, which isn't checked again and isn't counted.
fn takes_no_key(ctx: &Context<'_>) -> Result<(), OperationError> {
    match ctx.request().idempotency_key {
        None => Ok(()),
        Some(_) => Err(refuse_field(
            "idempotency_key",
            "not_taken",
            " can't be given here: a repeat would get the first answer, which isn't checked again \
             and isn't counted",
        )),
    }
}

/// `skills.use`: starts a use of a skill.
#[derive(Debug, Clone, Copy)]
pub struct SkillsUse;

/// `skills.read`: another part of a use's skill.
#[derive(Debug, Clone, Copy)]
pub struct SkillsRead;

/// `skills.report`: what a use has read.
#[derive(Debug, Clone, Copy)]
pub struct SkillsReport;

/// `skills.run`: runs a read-only tool for a use's skill.
#[derive(Debug, Clone, Copy)]
pub struct SkillsRun;

/// `skills.run_change`: runs a tool that changes something for a use's skill.
#[derive(Debug, Clone, Copy)]
pub struct SkillsRunChange;

/// Which tool to run, and for which skill.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillsRunInput {
    /// The use's ID, from `skills.use`.
    #[serde(rename = "use")]
    pub use_id: String,
    /// The ID of a skill that this one needs, if that one declares the tool. Left out for the skill
    /// the use is of.
    #[serde(default)]
    pub skill: Option<String>,
    /// The tool's name, as the skill's page gives it.
    pub tool: String,
    /// The tool's own input. `describe_operation` or `betterstudio tool describe` gives its schema.
    pub input: Map<String, Value>,
}

/// Which part to read.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillsReadInput {
    /// The use's ID, from `skills.use`.
    #[serde(rename = "use")]
    pub use_id: String,
    /// The ID of a skill that this one needs, to read one of its parts. Left out for the skill the
    /// use is of.
    #[serde(default)]
    pub skill: Option<String>,
    /// The part's path, as the skill's pages write it, such as `knowledge/mesh-faults.md`.
    pub path: String,
}

/// Which use.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillsReportInput {
    /// The use's ID, from `skills.use`.
    #[serde(rename = "use")]
    pub use_id: String,
}

/// One exact version of a skill.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct UsedSkill {
    /// Its ID.
    pub id: String,
    /// Its version.
    pub version: String,
}

/// What `skills.use` and `skills.read` return: one page.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SkillPageOutput {
    /// The use's ID, for `skills.read` and `skills.report`.
    #[serde(rename = "use")]
    pub use_id: String,
    /// The skill the page is from.
    pub skill: UsedSkill,
    /// The page's path in the skill's package.
    pub path: String,
    /// About how many tokens `text` costs an agent.
    pub tokens: usize,
    /// The page, after a few lines from BetterStudio. It is the skill's text, or the project's own
    /// text for it.
    pub text: String,
}

/// What `skills.report` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SkillsReportOutput {
    /// The use's ID.
    #[serde(rename = "use")]
    pub use_id: String,
    /// The skill it is of.
    pub skill: UsedSkill,
    /// The skills that one needs, each in the version that this use keeps.
    pub needs: Vec<UsedSkill>,
    /// Every page that was sent, in order. One that was read twice is here twice.
    pub pages: Vec<PageCost>,
    /// The entry pages and workflows together.
    pub instructions: TokensUsed,
    /// All other parts together.
    pub other_parts: TokensUsed,
    /// The tools it called.
    pub tools: Vec<ToolCost>,
}

/// What one page cost.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PageCost {
    /// The skill it is from.
    pub skill: String,
    /// Its path in the package.
    pub path: String,
    /// What kind of page it is, such as `entry`, `workflow` or `knowledge`.
    pub kind: String,
    /// About how many tokens it cost.
    pub tokens: usize,
}

/// What `skills.run` and `skills.run_change` return. A run that failed, timed out or was cancelled
/// has it too.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SkillRunOutput {
    /// The use's ID.
    #[serde(rename = "use")]
    pub use_id: String,
    /// The skill that the tool ran for.
    pub skill: UsedSkill,
    /// The tool.
    pub tool: UsedTool,
    /// What the tool gives as its own `output`. Left out if it gave none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
}

/// The tool that ran.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct UsedTool {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: u32,
    /// Whether the skill was tested with that version. If not, the tool's author says that it still
    /// fits.
    pub tested: bool,
}

/// What a tool's answers cost.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ToolCost {
    /// The skill it was called for.
    pub skill: String,
    /// The tool's name.
    pub tool: String,
    /// Its version.
    pub version: u32,
    /// How many times it was called and answered. A dry run counts, and so does a call that the tool
    /// itself refused, because each answer costs tokens.
    pub calls: usize,
    /// About how many tokens its answers cost together, as compact JSON. No limit counts them.
    pub tokens: usize,
}

/// How much of a limit was used.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TokensUsed {
    /// About how many tokens were sent.
    pub used: usize,
    /// The most that one use may read.
    pub limit: usize,
}

fn used_skill(id: &SkillId, version: SkillVersion) -> UsedSkill {
    UsedSkill {
        id: id.to_string(),
        version: version.to_string(),
    }
}

impl From<Page> for SkillPageOutput {
    fn from(page: Page) -> Self {
        Self {
            use_id: page.use_id,
            skill: used_skill(&page.skill, page.version),
            path: page.path,
            tokens: page.tokens,
            text: page.text,
        }
    }
}

impl SkillsReportOutput {
    fn of(use_id: String, report: UseReport) -> Self {
        let (own, needs): (BTreeMap<_, _>, BTreeMap<_, _>) =
            (report.skills.iter()).partition(|(id, _)| **id == report.skill);
        let limit = |instructions, limit| TokensUsed {
            used: report.used(instructions),
            limit,
        };
        Self {
            use_id,
            skill: used_skill(&report.skill, *own[&report.skill]),
            needs: (needs.into_iter())
                .map(|(id, version)| used_skill(id, *version))
                .collect(),
            pages: (report.pages.iter())
                .map(|page| PageCost {
                    skill: page.skill.to_string(),
                    path: page.path.clone(),
                    kind: page.kind.word().into(),
                    tokens: page.tokens,
                })
                .collect(),
            instructions: limit(true, INSTRUCTION_TOKENS),
            other_parts: limit(false, OTHER_TOKENS),
            tools: (report.called.iter())
                .map(|called| ToolCost {
                    skill: called.skill.to_string(),
                    tool: called.tool.to_string(),
                    version: called.version.get(),
                    calls: called.calls,
                    tokens: called.tokens,
                })
                .collect(),
        }
    }
}

impl Handler for SkillsUse {
    type Input = SkillInput;
    type Output = SkillPageOutput;

    fn info(&self) -> OperationInfo {
        info(
            "skills.use",
            "Starts using one of the project's skills for a job: gives its entry page, which says \
             what to do and which parts to read when, and the use's ID. The use keeps this exact \
             version until 7 days after its last command.",
        )
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: SkillInput,
    ) -> Result<Outcome<SkillPageOutput>, OperationError> {
        takes_no_key(ctx)?;
        let id = skill_id(&input.id)?;
        let page = with_store(ctx, |store| store.start_use(&id))?;
        Ok(Outcome::output(page.into()))
    }
}

impl Handler for SkillsRead {
    type Input = SkillsReadInput;
    type Output = SkillPageOutput;

    fn info(&self) -> OperationInfo {
        info(
            "skills.read",
            "Gives one more part of a skill in use, such as a workflow. One use may read 4,000 \
             tokens of entry pages and workflows and 6,000 of other parts, and each reading counts.",
        )
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: SkillsReadInput,
    ) -> Result<Outcome<SkillPageOutput>, OperationError> {
        takes_no_key(ctx)?;
        let skill = input.skill.as_deref().map(skill_id).transpose()?;
        let page = with_store(ctx, |store| {
            store.read_page(&input.use_id, skill.as_ref(), &input.path)
        })?;
        Ok(Outcome::output(page.into()))
    }
}

impl Handler for SkillsReport {
    type Input = SkillsReportInput;
    type Output = SkillsReportOutput;

    fn info(&self) -> OperationInfo {
        info(
            "skills.report",
            "Says which pages a use of a skill has read and which tools it called, about how many \
             tokens each cost, how much of the use's limits is left, and which versions it keeps.",
        )
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: SkillsReportInput,
    ) -> Result<Outcome<SkillsReportOutput>, OperationError> {
        takes_no_key(ctx)?;
        let report = with_store(ctx, |store| store.report_use(&input.use_id))?;
        let output = SkillsReportOutput::of(input.use_id, report);
        Ok(Outcome::output(output))
    }
}

/// How `skills.run` and `skills.run_change` run: as a tool does, for as long as any tool may.
const fn runs(name: &'static str, description: &'static str) -> ToolInfo {
    ToolInfo {
        name,
        version: 1,
        description,
        duration: DurationClass::Minutes,
        cost: "What the tool costs, and reading the files of the skill and of those it needs.",
        needs: &[],
        changes: &[],
        time_seconds: MOST_SECONDS,
        file_bytes: None,
    }
}

const RUN: ToolInfo = runs(
    SKILLS_RUN,
    "Runs a read-only tool for a skill in use, and names the skill and its version with the \
     tool's own answer. Only a tool that the skill declares, with all that the tool needs and \
     can leave behind. Both can be more than is said here: see the tool's own description.",
);

const RUN_CHANGE: ToolInfo = runs(
    SKILLS_RUN_CHANGE,
    "Runs a tool that changes the open place, such as asset.import, for a skill in use. Only a \
     tool that the skill declares, with all that the tool needs and changes, and never one that \
     leads to an upload or can't be undone. What the tool needs and leaves behind can be more than \
     is said here, and its own rules hold: read its description first. If the outcome is unknown, \
     look at what is there as after the tool itself.",
);

fn info_of(tool: ToolInfo, side_effects: SideEffects) -> OperationInfo {
    // Every tool that changes something changes the open place so far. One that only reads may need
    // no Studio.
    let needs_editor = side_effects != SideEffects::ReadOnly;
    OperationInfo {
        name: tool.name,
        version: tool.version,
        description: tool.description,
        side_effects,
        duration: tool.duration,
        cost: tool.cost,
        needs_editor,
        deadline_seconds: Some(tool.time_seconds + STOP_SECONDS),
    }
}

/// Runs a tool for a use's skill. All that can be refused about the skill comes before the tool.
fn run(
    ctx: &Context<'_>,
    input: SkillsRunInput,
    changes: bool,
) -> Result<Outcome<SkillRunOutput>, OperationError> {
    let ends = Instant::now() + Duration::from_secs(MOST_SECONDS.into());
    let skill = input.skill.as_deref().map(skill_id).transpose()?;
    let tool = with_store(ctx, |store| {
        store.allow_tool(&input.use_id, skill.as_ref(), &input.tool, changes)
    })?;
    let operation = Operation {
        name: tool.name.clone(),
        version: tool.choice.version,
    };
    let answer = |result| SkillRunOutput {
        use_id: input.use_id.clone(),
        skill: used_skill(&tool.skill, tool.version),
        tool: UsedTool {
            name: tool.name.to_string(),
            version: tool.choice.version.get(),
            tested: tool.choice.tested,
        },
        result,
    };
    let if_given_up = serde_json::to_value(answer(None)).expect("plain values serialize");
    let ran = deadline::within(ends, || {
        ctx.run_another(operation, Value::Object(input.input), if_given_up)
    });
    // The tool has ended, so neither a cancel nor the time limit takes its answer away any more
    // (decision 0017 rule 6).
    ctx.gate.send();
    // A refusal is the tool's own too, and the answer says for which skill it was asked.
    let mut outcome = ran.unwrap_or_else(|error| Outcome {
        errors: vec![error],
        ..Outcome::empty()
    });
    for draft in &mut outcome.evidence {
        if let Some(state) = &mut draft.state_in_output {
            state.insert_str(0, "/result");
        }
    }
    if !note(ctx, &input.use_id, &tool, cost(&outcome)) {
        // Not why: that is about the note, and could be read as if it were about the tool.
        outcome.warnings.push(Warning {
            message: "skills.report may not have this call, because it couldn't be noted. That \
                      changes nothing about the tool's answer, so don't call it again for this"
                .into(),
            resource: None,
        });
    }
    let result = outcome.output.take();
    Ok(outcome.with_output(Some(answer(result))))
}

/// How long an answer that is there waits to be noted for `skills.report`.
const NOTE_WAIT: Duration = Duration::from_secs(2);

/// Notes that a use called a tool, and says whether that worked. It goes on by itself after
/// [`NOTE_WAIT`]: another command may have the use, or the project's drive may not answer.
fn note(ctx: &Context<'_>, use_id: &str, tool: &AllowedTool, cost: usize) -> bool {
    let Ok(session) = ctx.project_session() else {
        return false;
    };
    let folder = session.project().folder().to_owned();
    let computer = computer(ctx.registry());
    let (use_id, tool) = (use_id.to_owned(), tool.clone());
    let (done, noted) = mpsc::channel();
    let work = move || {
        let approvals = Approvals::in_home();
        let store = Store::new(&folder, Shelf::released(), approvals, &computer);
        let _ = done.send(store.count_call(&use_id, &tool, cost).is_ok());
    };
    let started = std::thread::Builder::new().name("skill-use-note".into());
    started.spawn(work).is_ok() && noted.recv_timeout(NOTE_WAIT).unwrap_or(false)
}

/// About how many tokens a tool's answer costs an agent.
fn cost(outcome: &Outcome<Value>) -> usize {
    let warnings = outcome.warnings.iter().map(|warning| &warning.message);
    let errors = outcome.errors.iter().map(|error| &error.message);
    let texts = warnings.chain(errors).map(|text| tokens::count(text));
    let output = outcome.output.as_ref().map(Value::to_string);
    texts.sum::<usize>() + tokens::count(&output.unwrap_or_default())
}

impl Handler for SkillsRun {
    type Input = SkillsRunInput;
    type Output = SkillRunOutput;

    fn info(&self) -> OperationInfo {
        info_of(RUN, SideEffects::ReadOnly)
    }

    fn tool(&self) -> Option<ToolFacts> {
        Some(RUN.facts())
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: SkillsRunInput,
    ) -> Result<Outcome<SkillRunOutput>, OperationError> {
        takes_no_key(ctx)?;
        run(ctx, input, false)
    }
}

impl Handler for SkillsRunChange {
    type Input = SkillsRunInput;
    type Output = SkillRunOutput;

    fn info(&self) -> OperationInfo {
        info_of(RUN_CHANGE, SideEffects::ChangesProject)
    }

    fn tool(&self) -> Option<ToolFacts> {
        Some(RUN_CHANGE.facts())
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: SkillsRunInput,
    ) -> Result<Outcome<SkillRunOutput>, OperationError> {
        run(ctx, input, true)
    }
}

#[cfg(test)]
mod tests {
    use betterstudio_sdk::frontdoor::mcp_family;
    use betterstudio_skill_package::why_no_skill_runs;

    use super::*;

    /// A new tool fails this until someone has decided about it here. No skill may run one that
    /// uploads, that can't be undone or that leads a person to an upload: for the last kind, add it to
    /// `LEADS_TO_AN_UPLOAD` in the skill package's `check.rs`.
    #[test]
    fn someone_decided_for_every_tool_whether_a_skill_may_run_it() {
        let decided = BTreeMap::from([
            ("asset.check", true),
            ("asset.import", true),
            // It prepares a person's own import, which uploads.
            ("asset.import_by_hand", false),
            ("knowledge.check", true),
            ("mesh.inspect", true),
            ("rig.inspect", true),
            ("studio.capture", true),
        ]);
        let list = crate::daemon::registry().list();
        let tools: Vec<_> = list.iter().filter(|d| d.is_a_tool()).collect();
        let found = tools
            .iter()
            .map(|d| (d.name.as_str(), why_no_skill_runs(d).is_none()));
        assert_eq!(found.collect::<BTreeMap<_, _>>(), decided);
        // `skills.run_change` is in the family of the tools that it runs, so that whoever allows it
        // there allows nothing else.
        let run_change = list.iter().find(|d| d.name.as_str() == SKILLS_RUN_CHANGE);
        for tool in tools {
            if tool.side_effects != SideEffects::ReadOnly {
                assert_eq!(
                    mcp_family(tool),
                    mcp_family(run_change.unwrap()),
                    "{}",
                    tool.name
                );
            }
        }
    }
}
