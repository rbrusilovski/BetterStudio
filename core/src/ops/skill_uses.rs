//! Using a skill (roadmap 2B, decision 0019): `skills.use` starts a use and gives the entry page,
//! `skills.read` gives another part, and `skills.report` says what each page cost.
//!
//! They change nothing of the project's. BetterStudio notes in `.betterstudio/skill-uses/` which
//! versions a use began with and what it has read, so that its limits hold and an update meanwhile
//! doesn't change it.

use std::collections::BTreeMap;

use betterstudio_protocol::{DurationClass, OperationError, SideEffects};
use betterstudio_skill_package::{SkillId, SkillVersion};
use betterstudio_skill_store::{INSTRUCTION_TOKENS, OTHER_TOKENS, Page, UseReport};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ops::skills::{SkillInput, skill_id, with_store};
use crate::registry::{Context, Handler, OperationInfo, Outcome, Registry};
use crate::tools::refuse_field;

pub(super) fn register(registry: &mut Registry) {
    registry.add(SkillsUse);
    registry.add(SkillsRead);
    registry.add(SkillsReport);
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
            "Says which pages a use of a skill has read, about how many tokens each cost, how much \
             of the use's limits is left, and which versions it keeps.",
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
