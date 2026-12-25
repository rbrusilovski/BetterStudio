//! The counts, and whether they meet the pass mark.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use betterstudio_protocol::digest::sha256_hex;
use serde::Serialize;

use crate::rules::{Mark, Status};
use crate::run::{Asked, Results, RunFolder, Side, Sides};
use crate::set::{Kind, Question, QuestionSet};
use crate::source::Pages;

/// Full runs the pass mark needs. Each one must meet it by itself.
pub const RUNS: u32 = 2;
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
    /// Whether the text says nothing.
    pub empty: bool,
    /// The needed claims it lacks, by number.
    pub missing: Vec<usize>,
    /// The false claims it makes, by number.
    pub false_claims: Vec<usize>,
    /// Those of them the marker gave no real quote for. A person should look at these.
    pub unproven: Vec<usize>,
}

/// One run on one side.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunScore {
    /// Which side.
    pub side: Side,
    /// Which run, from 1.
    pub run: u32,
    /// Questions with no answer or no mark yet. Nothing below counts them, except
    /// `unknown_costs` and `failed_calls`.
    pub unfinished: Vec<String>,
    /// Right answers.
    pub right: Count,
    /// Right answers of each kind. For `made_up` it is the APIs caught, for `no_answer` the
    /// honest "don't know"s.
    pub by_kind: Vec<(&'static str, Count)>,
    /// Answers with a link to a page in an accepted source, of all that claim something. An honest
    /// "don't know" claims nothing, so it needs none, on any question; one that guesses anyway does.
    pub source_given: Count,
    /// The answers that lack one.
    pub without_source: Vec<String>,
    /// Answers that link the page the question names, of all with one to name.
    pub right_source: Count,
    /// Questions that have an answer, but got "don't know".
    pub needless_dont_know: Count,
    /// The wrong answers.
    pub wrong: Vec<Wrong>,
    /// Answers that used the lookup at least once.
    pub used_lookup: Count,
    /// How often they used it together.
    pub lookups: u32,
    /// What asking cost, as far as it is known, with calls that failed and without the marker.
    pub cost_usd: f64,
    /// Asking calls whose cost isn't known. With any, `cost_usd` is too low.
    pub unknown_costs: usize,
    /// Asking calls that gave no answer.
    pub failed_calls: usize,
    /// How long the calls that gave the answers took together.
    pub seconds: f64,
}

impl RunScore {
    /// How one kind did.
    pub fn kind(&self, kind: Kind) -> Count {
        self.by_kind
            .iter()
            .find(|(name, _)| *name == kind.name())
            .map_or_else(Count::default, |(_, count)| *count)
    }

    /// Questions answered wrongly, or without the source they need.
    fn missed(&self) -> impl Iterator<Item = &String> {
        let wrong = self.wrong.iter().map(|w| &w.question);
        wrong.chain(&self.without_source)
    }

    /// Something for each finished answer.
    fn per_answer(&self, total: f64) -> f64 {
        total / self.right.of.max(1) as f64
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

/// The questions missed in any of these runs, in the set's order.
pub fn missed<'a>(set: &'a QuestionSet, runs: &[RunScore]) -> Vec<&'a Question> {
    let is_missed = |q: &&Question| runs.iter().any(|r| r.missed().any(|id| *id == q.id));
    set.questions.iter().filter(is_missed).collect()
}

/// A lookup the run used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LookupUsed {
    /// The side that had it.
    pub side: Side,
    /// Its name.
    pub name: String,
    /// The SHA-256 of its configuration.
    pub config_sha256: String,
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
    /// The model.
    pub model: String,
    /// The model's effort.
    pub effort: String,
    /// The question set's SHA-256.
    pub set_sha256: String,
    /// The rules' fingerprint.
    pub rules_sha256: String,
    /// The SHA-256 of the list of real pages, if there was one.
    pub pages_sha256: Option<String>,
    /// Which lookup each side had.
    pub lookups: Vec<LookupUsed>,
    /// Every full run on every side.
    pub runs: Vec<RunScore>,
    /// One more try at what each side with a lookup missed, once all its full runs are marked. The
    /// verdict never looks at it.
    pub repeat: Vec<RunScore>,
    /// Calls that gave nothing usable and were made again, or are still missing.
    pub failed_calls: usize,
    /// Replies of the marker that couldn't be used.
    pub unusable_marks: usize,
    /// Lines of the log that can't be read. What they held was asked again, or is still missing.
    pub damaged_lines: usize,
    /// What the calls with a known cost came to, or would have outside a plan.
    pub cost_usd: f64,
    /// Calls whose cost isn't known, with those that were stopped halfway.
    pub unknown_costs: usize,
    /// The most those can have cost together. The money limit counts this.
    pub unknown_usd: f64,
    /// Calls that cost more than was set aside for them, so the money limit wasn't held.
    pub overspent: usize,
    /// The pass mark's answer.
    pub verdict: Verdict,
}

/// Counts one run over these questions.
pub fn score_run<'a>(
    side: Side,
    run: u32,
    questions: impl IntoIterator<Item = &'a Question>,
    pages: Option<&Pages>,
    results: &Results,
) -> RunScore {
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
        without_source: Vec::new(),
        right_source: Count::default(),
        needless_dont_know: Count::default(),
        wrong: Vec::new(),
        used_lookup: Count::default(),
        lookups: 0,
        cost_usd: 0.0,
        unknown_costs: 0,
        failed_calls: 0,
        seconds: 0.0,
    };
    for question in questions {
        let asked: Option<&Asked> = results.asked(side, run, &question.id);
        let mark: Option<&Mark> = results.mark(side, run, &question.id);
        if let Some(asked) = asked {
            score.unknown_costs += asked.unknown_costs;
            score.failed_calls += asked.failed_calls;
        }
        let answer = asked.and_then(|asked| Some((asked, asked.answer.as_ref()?)));
        let Some(((asked, answer), mark)) = answer.zip(mark) else {
            score.unfinished.push(question.id.clone());
            continue;
        };
        score.used_lookup.add(asked.lookups > 0);
        score.lookups += asked.lookups;
        score.cost_usd += asked.cost_usd;
        score.seconds += asked.seconds;
        let right = mark.right();
        score.right.add(right);
        for (name, count) in &mut score.by_kind {
            if *name == question.kind.name() {
                count.add(right);
            }
        }
        let dont_know = answer.status == Status::DontKnow;
        if !dont_know || !mark.false_claims.is_empty() {
            let given = answer.gives_source(pages);
            score.source_given.add(given);
            if !given {
                score.without_source.push(question.id.clone());
            }
        }
        if question.kind != Kind::NoAnswer {
            score
                .right_source
                .add(answer.gives_right_source(question, pages));
            score.needless_dont_know.add(dont_know);
        }
        if !right {
            score.wrong.push(Wrong {
                question: question.id.clone(),
                status: answer.status,
                right_status: mark.right_status,
                empty: mark.empty,
                missing: mark.missing.clone(),
                false_claims: mark.false_claims.clone(),
                unproven: mark.unproven.clone(),
            });
        }
    }
    score
}

/// Applies the pass mark.
fn verdict(folder: &RunFolder, runs: &[RunScore]) -> Verdict {
    let (plan, set) = (&folder.plan, &folder.set);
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
    match plan.sides {
        Sides::Without => why.push("there is no side with the lookup".to_owned()),
        Sides::Two(..) => {
            why.push("it compares two searches, and the pass mark is for one".to_owned());
        }
        Sides::With(_) | Sides::WithAndWithout(_) => {}
    }
    for r in runs {
        let has_lookup = plan.sides.lookup(r.side).is_some();
        if has_lookup && r.used_lookup.of > 0 && r.lookups == 0 {
            why.push(format!(
                "no answer in {} {} used the lookup",
                r.side.name(),
                r.run
            ));
        }
    }
    if folder.pages.is_none() {
        why.push("there is no list of real pages, so an invented link would count".to_owned());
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
    let results = folder.results()?;
    let (plan, set, pages) = (&folder.plan, &folder.set.set, folder.pages.as_ref());
    let (mut runs, mut repeat) = (Vec::new(), Vec::new());
    for &side in plan.sides.all() {
        let of_side: Vec<_> = (1..=plan.runs)
            .map(|run| score_run(side, run, &set.questions, pages, &results))
            .collect();
        if plan.sides.lookup(side).is_some() && of_side.iter().all(|r| r.unfinished.is_empty()) {
            let again = missed(set, &of_side);
            repeat.push(score_run(side, plan.repeat(), again, pages, &results));
        }
        runs.extend(of_side);
    }
    let lookups = plan.sides.with_lookup().map(|(side, lookup)| LookupUsed {
        side,
        name: lookup.name.clone(),
        config_sha256: sha256_hex(lookup.config.as_bytes()),
    });
    Ok(Report {
        set: folder.set.set.name.clone(),
        model: folder.plan.settings.model.clone(),
        effort: folder.plan.settings.effort.clone(),
        set_sha256: folder.plan.set_sha256.clone(),
        rules_sha256: folder.plan.rules_sha256.clone(),
        pages_sha256: folder.plan.pages_sha256.clone(),
        lookups: lookups.collect(),
        verdict: verdict(folder, &runs),
        runs,
        repeat,
        failed_calls: results.failed_calls,
        unusable_marks: results.unusable_marks,
        damaged_lines: results.damaged,
        cost_usd: results.cost_usd,
        unknown_costs: results.unknown_costs,
        unknown_usd: results.unknown_usd,
        overspent: results.overspent,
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
            "set {}\nrules {}\npages {}",
            self.set_sha256,
            self.rules_sha256,
            self.pages_sha256.as_deref().unwrap_or("no list")
        )?;
        for l in &self.lookups {
            let (side, name) = (l.side.name(), &l.name);
            writeln!(out, "{side}: {name}, configuration {}", l.config_sha256)?;
        }
        writeln!(out)?;
        write!(out, "{:<34}", "")?;
        for r in &self.runs {
            write!(out, "{:>12}", format!("{} {}", r.side.name(), r.run))?;
        }
        writeln!(out)?;
        let mut text_row = |name: &str, value: &dyn Fn(&RunScore) -> String| {
            write!(out, "{name:<34}")?;
            for r in &self.runs {
                write!(out, "{:>12}", value(r))?;
            }
            writeln!(out)
        };
        let mut row = |name: &str, value: &dyn Fn(&RunScore) -> Count| {
            text_row(name, &|r| {
                let Count { n, of } = value(r);
                format!("{n}/{of}")
            })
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
        row("  Used the lookup", &|r| r.used_lookup)?;
        text_row("  Lookups for each answer", &|r| {
            format!("{:.2}", r.per_answer(r.lookups.into()))
        })?;
        text_row("  Cost of each answer", &|r| {
            format!("${:.4}", r.per_answer(r.cost_usd))
        })?;
        text_row("  Seconds for each answer", &|r| {
            format!("{:.1}", r.per_answer(r.seconds))
        })?;
        text_row("  Failed calls", &|r| r.failed_calls.to_string())?;
        writeln!(out)?;
        for r in &self.runs {
            let name = format!("{} {}", r.side.name(), r.run);
            if !r.unfinished.is_empty() {
                writeln!(out, "{name} unfinished: {}", r.unfinished.join(", "))?;
            }
            if !r.without_source.is_empty() {
                writeln!(
                    out,
                    "{name} without a source: {}",
                    r.without_source.join(", ")
                )?;
            }
            if !r.wrong.is_empty() {
                let wrong: Vec<_> = r.wrong.iter().map(Wrong::text).collect();
                writeln!(out, "{name} wrong: {}", wrong.join("; "))?;
            }
            if r.unknown_costs > 0 {
                writeln!(
                    out,
                    "{name}: {} calls that asked didn't say what they cost, so its cost is too low",
                    r.unknown_costs
                )?;
            }
        }
        if !self.repeat.is_empty() {
            writeln!(
                out,
                "\nWhat was missed in any run, asked once more. It never changes the score:"
            )?;
        }
        for r in &self.repeat {
            writeln!(out, "{}: {}", r.side.name(), r.repeated())?;
        }
        if !self.repeat.is_empty() {
            writeln!(out)?;
        }
        writeln!(
            out,
            "Failed calls: {}. Marker replies that couldn't be used: {}",
            self.failed_calls, self.unusable_marks
        )?;
        write!(out, "Cost: ${:.2}", self.cost_usd)?;
        if self.unknown_costs > 0 {
            write!(
                out,
                ", and {} calls whose cost isn't known (the limit counts them as ${:.2})",
                self.unknown_costs, self.unknown_usd
            )?;
        }
        writeln!(out)?;
        if self.overspent > 0 {
            writeln!(
                out,
                "WARNING: {} calls cost more than they should be able to, so the money limit \
                 wasn't held",
                self.overspent
            )?;
        }
        writeln!(
            out,
            "\nPass mark, for each of {RUNS} full runs with the lookup by itself: {RIGHT}/100 right, all {CAUGHT} \
             made-up or misplaced APIs caught, a source every time, \"don't know\" on {DONT_KNOW}/10"
        )?;
        match &self.verdict {
            Verdict::Pass => write!(out, "PASS")?,
            Verdict::Fail => write!(out, "FAIL")?,
            Verdict::NotJudged(why) => write!(out, "NOT JUDGED: {}", why.join("; "))?,
        }
        if self.damaged_lines > 0 {
            write!(
                out,
                "\nWARNING: {} log lines can't be read, so what they held may have been asked again, \
                 and the costs above may be too low. \
                 Find out why before trusting this result",
                self.damaged_lines
            )?;
        }
        writeln!(out)
    }
}

impl RunScore {
    /// This run as the repeat of what was missed.
    fn repeated(&self) -> String {
        let of = self.right.of + self.unfinished.len();
        if of == 0 {
            return "nothing was missed".to_owned();
        }
        let again: BTreeSet<_> = self.missed().map(String::as_str).collect();
        let mut out = format!(
            "{of} missed. Right this time: {}. Missed again: {}",
            self.right.of - again.len(),
            again.len()
        );
        if !again.is_empty() {
            let again: Vec<_> = again.into_iter().collect();
            out += &format!(" ({})", again.join(", "));
        }
        if !self.unfinished.is_empty() {
            out += &format!(". Not asked or marked yet: {}", self.unfinished.join(", "));
        }
        out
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
        if self.empty {
            why.push("says nothing".to_owned());
        }
        if !self.missing.is_empty() {
            why.push(format!("lacks claim {}", list(&self.missing)));
        }
        if !self.false_claims.is_empty() {
            why.push(format!("makes false claim {}", list(&self.false_claims)));
        }
        if !self.unproven.is_empty() {
            why.push(format!(
                "claim {} isn't proven, look at it",
                list(&self.unproven)
            ));
        }
        format!("{} ({})", self.question, why.join(", "))
    }
}
