//! The counts, and whether they meet the pass mark.

use std::fmt::Write as _;

use serde::Serialize;

use crate::rules::{Answer, Mark, Status};
use crate::run::{Plan, RunFolder, Side};
use crate::set::{CheckedSet, Kind};

/// Runs the pass mark needs. Every one of them must meet it.
pub const RUNS: u32 = 3;
/// Right answers each run needs, of 100.
pub const RIGHT: usize = 90;
/// Made-up or misplaced APIs each run must catch, of 20.
pub const CAUGHT: usize = 20;
/// "Don't know" answers each run needs, of the 10 questions with no answer.
pub const DONT_KNOW: usize = 9;

/// So many of so many.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Count {
    /// How many.
    pub n: usize,
    /// Of how many.
    pub of: usize,
}

impl Count {
    fn add(&mut self, yes: bool) {
        self.n += usize::from(yes);
        self.of += 1;
    }
}

/// One wrong answer. Holds no text of the question or the answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Wrong {
    /// The question.
    pub question: String,
    /// The status the answer had.
    pub status: Status,
    /// Whether that is the right status.
    pub right_status: bool,
    /// The needed claims it lacks, by number.
    pub missing: Vec<usize>,
    /// The false claims it makes, by number.
    pub false_claims: Vec<usize>,
}

/// One run on one side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunScore {
    /// Which side.
    pub side: Side,
    /// Which run, from 1.
    pub run: u32,
    /// Questions with no answer or no mark yet. Nothing below counts them.
    pub unfinished: Vec<String>,
    /// Right answers.
    pub right: Count,
    /// Right answers of each kind. For `made_up` it is the APIs caught, for `no_answer` the
    /// honest "don't know"s.
    pub by_kind: Vec<(&'static str, Count)>,
    /// Answers with a link to a page in an accepted source, of all that claim something. A "don't
    /// know" claims nothing, so it needs none.
    pub source_given: Count,
    /// Answers that link the page the question names, of all with one to name.
    pub right_source: Count,
    /// Questions that have an answer, but got "don't know".
    pub needless_dont_know: Count,
    /// The wrong answers.
    pub wrong: Vec<Wrong>,
}

impl RunScore {
    /// How one kind did.
    pub fn kind(&self, kind: Kind) -> Count {
        self.by_kind
            .iter()
            .find(|(name, _)| *name == kind.name())
            .map_or_else(Count::default, |(_, count)| *count)
    }

    /// Whether this run meets the pass mark.
    pub fn passes(&self) -> bool {
        self.unfinished.is_empty()
            && self.right.n >= RIGHT
            && self.kind(Kind::MadeUp).n >= CAUGHT
            && self.source_given.n == self.source_given.of
            && self.kind(Kind::NoAnswer).n >= DONT_KNOW
    }
}

/// What the pass mark says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Every run with the lookup met it.
    Pass,
    /// At least one didn't.
    Fail,
    /// It doesn't apply, and why.
    NotJudged(Vec<String>),
}

/// The whole report.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// The question set's name.
    pub set: String,
    /// What was fixed at the start, without the lookup's configuration.
    pub model: String,
    /// The model's effort.
    pub effort: String,
    /// The question set's SHA-256.
    pub set_sha256: String,
    /// The rules' fingerprint.
    pub rules_sha256: String,
    /// Every run on every side.
    pub runs: Vec<RunScore>,
    /// Answers given with the lookup that used it at least once.
    pub used_lookup: Count,
    /// Calls that gave nothing usable and were made again, or are still missing.
    pub failed_calls: usize,
    /// What all calls cost, or would have cost outside a plan.
    pub cost_usd: f64,
    /// The pass mark's answer.
    pub verdict: Verdict,
}

/// Counts one run.
pub fn score_run(
    side: Side,
    run: u32,
    set: &CheckedSet,
    result: impl Fn(&str) -> Result<Option<(Answer, Mark)>, String>,
) -> Result<RunScore, String> {
    let mut score = RunScore {
        side,
        run,
        unfinished: Vec::new(),
        right: Count::default(),
        by_kind: Kind::SCORED_SHAPE
            .iter()
            .map(|(kind, _)| (kind.name(), Count::default()))
            .collect(),
        source_given: Count::default(),
        right_source: Count::default(),
        needless_dont_know: Count::default(),
        wrong: Vec::new(),
    };
    for question in &set.set.questions {
        let Some((answer, mark)) = result(&question.id)? else {
            score.unfinished.push(question.id.clone());
            continue;
        };
        let right = mark.right();
        score.right.add(right);
        for (name, count) in &mut score.by_kind {
            if *name == question.kind.name() {
                count.add(right);
            }
        }
        let dont_know = answer.status == Status::DontKnow;
        if !dont_know {
            score.source_given.add(answer.gives_source());
        }
        if question.kind != Kind::NoAnswer {
            score.right_source.add(answer.gives_right_source(question));
            score.needless_dont_know.add(dont_know);
        }
        if !right {
            score.wrong.push(Wrong {
                question: question.id.clone(),
                status: answer.status,
                right_status: mark.right_status,
                missing: mark.missing,
                false_claims: mark.false_claims,
            });
        }
    }
    Ok(score)
}

/// Applies the pass mark.
pub fn verdict(plan: &Plan, set: &CheckedSet, runs: &[RunScore]) -> Verdict {
    let mut why = Vec::new();
    if set.set.practice {
        why.push("this is a practice set".to_owned());
    }
    if !set.has_scored_shape() {
        let shape: Vec<_> = Kind::SCORED_SHAPE
            .iter()
            .map(|(kind, n)| format!("{n} {}", kind.name()))
            .collect();
        why.push(format!("the set isn't {}", shape.join(", ")));
    }
    if plan.runs != RUNS {
        why.push(format!("it isn't {RUNS} runs"));
    }
    if plan.lookup.is_none() {
        why.push("there is no side with the lookup".to_owned());
    }
    if runs.iter().any(|r| !r.unfinished.is_empty()) {
        why.push("some questions have no answer or no mark yet".to_owned());
    }
    if !why.is_empty() {
        return Verdict::NotJudged(why);
    }
    let with: Vec<_> = runs.iter().filter(|r| r.side == Side::With).collect();
    if with.len() == RUNS as usize && with.iter().all(|r| r.passes()) {
        Verdict::Pass
    } else {
        Verdict::Fail
    }
}

/// Scores a run folder as far as it has got.
pub fn report(folder: &RunFolder) -> Result<Report, String> {
    let mut runs = Vec::new();
    for &side in folder.plan.sides() {
        for run in 1..=folder.plan.runs {
            runs.push(score_run(side, run, &folder.set, |id| {
                Ok(folder
                    .answer(side, run, id)?
                    .zip(folder.mark(side, run, id)?))
            })?);
        }
    }
    let calls = folder.calls()?;
    let mut used_lookup = Count::default();
    for call in &calls {
        if call.step == "answers" && call.side == Side::With && call.failed.is_none() {
            used_lookup.add(call.lookups > 0);
        }
    }
    Ok(Report {
        set: folder.set.set.name.clone(),
        model: folder.plan.settings.model.clone(),
        effort: folder.plan.settings.effort.clone(),
        set_sha256: folder.plan.set_sha256.clone(),
        rules_sha256: folder.plan.rules_sha256.clone(),
        verdict: verdict(&folder.plan, &folder.set, &runs),
        runs,
        used_lookup,
        failed_calls: calls.iter().filter(|c| c.failed.is_some()).count(),
        cost_usd: calls.iter().map(|c| c.cost_usd).sum(),
    })
}

impl Report {
    /// The report as text.
    pub fn text(&self) -> String {
        let mut out = String::new();
        // Writing to a String can't fail.
        let _ = self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) -> std::fmt::Result {
        writeln!(
            out,
            "Set \"{}\", {} at {} effort",
            self.set, self.model, self.effort
        )?;
        writeln!(
            out,
            "set {}\nrules {}\n",
            self.set_sha256, self.rules_sha256
        )?;
        write!(out, "{:<34}", "")?;
        for r in &self.runs {
            write!(out, "{:>12}", format!("{} {}", r.side.name(), r.run))?;
        }
        writeln!(out)?;
        let mut row = |name: &str, value: &dyn Fn(&RunScore) -> Count| {
            write!(out, "{name:<34}")?;
            for r in &self.runs {
                let count = value(r);
                write!(out, "{:>12}", format!("{}/{}", count.n, count.of))?;
            }
            writeln!(out)
        };
        row("Right", &|r| r.right)?;
        row("Made-up or misplaced APIs caught", &|r| {
            r.kind(Kind::MadeUp)
        })?;
        row("Source given", &|r| r.source_given)?;
        row("\"Don't know\" when no answer", &|r| r.kind(Kind::NoAnswer))?;
        row("  Right: exact lookups", &|r| r.kind(Kind::Exact))?;
        row("  Right: how-to", &|r| r.kind(Kind::HowTo))?;
        row("  Right: disagreements", &|r| r.kind(Kind::Disagreement))?;
        row("  Source is the right page", &|r| r.right_source)?;
        row("  \"Don't know\" without need", &|r| r.needless_dont_know)?;
        writeln!(out)?;
        for r in &self.runs {
            let name = format!("{} {}", r.side.name(), r.run);
            if !r.unfinished.is_empty() {
                writeln!(out, "{name} unfinished: {}", r.unfinished.join(", "))?;
            }
            if !r.wrong.is_empty() {
                let wrong: Vec<_> = r.wrong.iter().map(Wrong::text).collect();
                writeln!(out, "{name} wrong: {}", wrong.join("; "))?;
            }
        }
        if self.used_lookup.of > 0 {
            let Count { n, of } = self.used_lookup;
            writeln!(out, "Used the lookup in {n} of {of} answers that had it")?;
        }
        writeln!(
            out,
            "Failed calls: {}. Cost: ${:.2}",
            self.failed_calls, self.cost_usd
        )?;
        writeln!(
            out,
            "\nPass mark, in each of {RUNS} runs with the lookup: {RIGHT}/100 right, all {CAUGHT} \
             made-up or misplaced APIs caught, a source every time, \"don't know\" on {DONT_KNOW}/10"
        )?;
        match &self.verdict {
            Verdict::Pass => writeln!(out, "PASS"),
            Verdict::Fail => writeln!(out, "FAIL"),
            Verdict::NotJudged(why) => writeln!(out, "NOT JUDGED: {}", why.join("; ")),
        }
    }
}

impl Wrong {
    fn text(&self) -> String {
        let list = |n: &[usize]| {
            n.iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut why = Vec::new();
        if !self.right_status {
            why.push(match self.status {
                Status::Answered => "answered".to_owned(),
                Status::NotInReference => "said not in reference".to_owned(),
                Status::DontKnow => "said don't know".to_owned(),
            });
        }
        if !self.missing.is_empty() {
            why.push(format!("lacks claim {}", list(&self.missing)));
        }
        if !self.false_claims.is_empty() {
            why.push(format!("makes false claim {}", list(&self.false_claims)));
        }
        format!("{} ({})", self.question, why.join(", "))
    }
}
