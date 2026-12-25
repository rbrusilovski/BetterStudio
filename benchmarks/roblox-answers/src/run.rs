//! The run folder: asks every question, then has every answer marked. Both can be stopped and
//! started again.
//!
//! ```text
//! plan.json   what was fixed when the run started
//! set.json    a copy of the question set
//! pages.txt   a copy of the list of real pages, if there is one
//! log.jsonl   every call: that it started, then its answer or mark, its cost, or why it failed
//! ```
//!
//! This program only ever adds to the log, and keeps answers and marks nowhere else. It never asks a
//! question that has an answer again, or marks an answer that has a mark. A line taken out of the
//! middle, a second answer and a missing log are refused. That catches accidents, not someone who
//! sets out to change a run: a rewritten line, or an end that was cut off, doesn't show.
//!
//! A call is in the log before it starts, so stopping a command can't hide what it may have spent.

use std::collections::{BTreeMap, HashMap};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Instant;

use betterstudio_protocol::digest::sha256_hex;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::{Failed, Lookup, MOST_CALL_USD, Model, Reply, Request, Settings};
use crate::rules::{self, Answer, Mark};
use crate::score::{missed, score_run};
use crate::set::{CheckedSet, Question, in_git};
use crate::source::Pages;

/// Failed calls after which a command stops, so a lost sign-in doesn't run through every question.
pub(crate) const TOO_MANY_FAILURES: usize = 10;

/// The same for calls whose cost isn't known, because each counts as the most it can cost.
pub(crate) const TOO_MANY_UNKNOWN: usize = 3;

/// Where a person writes how many calls that cost too much they have looked into.
const CHECKED: &str = "overspend-checked.txt";

/// The most any command may be allowed to spend, in dollars: Rik's limit for 2D.
pub const MOST_USD: f64 = 100.0;

/// What the model has when it answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// The model has the lookup.
    With,
    /// The same model, without it.
    Without,
    /// Of two searches: the lookup with the first.
    First,
    /// Of two searches: the lookup with the second.
    Second,
}

impl Side {
    /// The name in reports.
    pub fn name(self) -> &'static str {
        match self {
            Side::With => "with",
            Side::Without => "without",
            Side::First => "first",
            Side::Second => "second",
        }
    }
}

/// The sides a run asks, each with its lookup.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sides {
    /// Only the model without the lookup.
    Without,
    /// With and without the lookup.
    WithAndWithout(Lookup),
    /// Only the model with the lookup.
    With(Lookup),
    /// The lookup with one search, and with another. Made by [`Sides::two`].
    Two(Lookup, Lookup),
}

impl Sides {
    /// Two searches to compare. Only what is behind the lookup may differ, so the model must see
    /// the same tools on both sides, and each side must ask a daemon of its own.
    pub fn two(first: Lookup, second: Lookup) -> Result<Self, String> {
        if first.tools != second.tools {
            return Err("both lookups must have the same tools".to_owned());
        }
        if first.config_json() == second.config_json() {
            return Err(
                "both lookups have the same configuration, so there is nothing to compare"
                    .to_owned(),
            );
        }
        if first.name == second.name {
            return Err(
                "give the two configuration files different names: the report calls each side by \
                 its file's name"
                    .to_owned(),
            );
        }
        if first.daemon()? == second.daemon()? {
            return Err(
                "both configurations name the same BETTERSTUDIO_DAEMON_ADDR, so both sides would \
                 get the same search; give each one its own"
                    .to_owned(),
            );
        }
        if first.apart_from_daemon().0 == second.apart_from_daemon().0 {
            return Err(
                "the two configurations differ only in their BETTERSTUDIO_DAEMON_ADDR, so both \
                 sides would get the same search; each needs its own build or copy of the sources"
                    .to_owned(),
            );
        }
        Ok(Self::Two(first, second))
    }

    /// The sides, in the order reports show them.
    pub fn all(&self) -> &'static [Side] {
        match self {
            Sides::Without => &[Side::Without],
            Sides::WithAndWithout(_) => &[Side::With, Side::Without],
            Sides::With(_) => &[Side::With],
            Sides::Two(..) => &[Side::First, Side::Second],
        }
    }

    /// The lookup one side has.
    pub fn lookup(&self, side: Side) -> Option<&Lookup> {
        match (self, side) {
            (Sides::WithAndWithout(lookup) | Sides::With(lookup), Side::With)
            | (Sides::Two(lookup, _), Side::First)
            | (Sides::Two(_, lookup), Side::Second) => Some(lookup),
            _ => None,
        }
    }

    /// The sides that have a lookup, with it.
    pub fn with_lookup(&self) -> impl Iterator<Item = (Side, &Lookup)> {
        let sides = self.all().iter();
        sides.filter_map(|&side| Some((side, self.lookup(side)?)))
    }

    /// The lookup's tools, the same for every side.
    fn tools(&self) -> &[String] {
        self.with_lookup()
            .next()
            .map_or(&[], |(_, lookup)| &lookup.tools)
    }
}

/// Everything fixed when a run starts. Going on with anything different is refused.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// The question set's SHA-256.
    pub set_sha256: String,
    /// The rules' fingerprint ([`rules::digest`]).
    pub rules_sha256: String,
    /// The SHA-256 of the list of real pages. Without one, links can't be checked, and there is no
    /// verdict.
    pub pages_sha256: Option<String>,
    /// The model that answers and marks.
    pub settings: Settings,
    /// How often every question is asked on each side.
    pub runs: u32,
    /// The sides, with their lookups.
    pub sides: Sides,
}

impl Plan {
    /// The number the log gives the repeat of what the full runs missed: the one after them.
    pub fn repeat(&self) -> u32 {
        self.runs + 1
    }
}

/// One line of the log.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    /// The line's number, from 0.
    line: usize,
    side: Side,
    run: u32,
    question: String,
    /// The line that says this call started. `None` when this is that line, or there was no call.
    started: Option<usize>,
    /// `None` when it can't be learned. Then all that was set aside for the call counts.
    cost_usd: Option<f64>,
    /// How often the lookup was used.
    lookups: u32,
    /// How long the call took.
    seconds: f64,
    result: Outcome,
}

/// What came of one call.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Nothing yet: the call is about to start. If no other line says how it ended, it was stopped,
    /// or is still running. It holds the most the call can cost, in dollars.
    Started(f64),
    /// An answer.
    Answer(Answer),
    /// A mark. The program decided it alone when no call started for it.
    Mark(Mark),
    /// Marks that can't be used, and why. The marker is asked again.
    UnusableMarks(String),
    /// No usable reply, and why.
    Failed(String),
}

/// Money that may still be spent. Every call takes out the most it can cost before it starts, and
/// puts back what it didn't use, so calls at the same time can't pass the limit together.
#[derive(Debug, Clone)]
pub struct Purse {
    left: f64,
    /// Taken out for calls that aren't settled.
    held: f64,
    /// Calls that took their money and aren't settled.
    open: usize,
}

impl Purse {
    /// A purse with a limit, less what is spent already.
    pub fn new(max_usd: f64, spent: f64) -> Result<Self, String> {
        if !(max_usd > 0.0 && max_usd <= MOST_USD) {
            return Err(format!(
                "the money limit must be more than 0 and at most {MOST_USD}"
            ));
        }
        Ok(Self {
            left: max_usd - spent,
            held: 0.0,
            open: 0,
        })
    }

    /// Takes out the most a call can cost, if there is that much.
    pub fn take(&mut self, most_usd: f64) -> bool {
        // Sums of cents aren't exact.
        let enough = most_usd > 0.0 && self.left + 1e-9 >= most_usd;
        if enough {
            self.left -= most_usd;
            self.held += most_usd;
            self.open += 1;
        }
        enough
    }

    /// Whether money may still come back from a call that isn't settled.
    fn may_grow(&self) -> bool {
        self.open > 0
    }

    /// Settles a call that took `most_usd`: an unknown cost keeps all of it. Says so when the call
    /// cost more, because then the limit can't be held and no other call may start.
    pub fn settle(&mut self, most_usd: f64, cost_usd: Option<f64>) -> Result<(), String> {
        let cost = cost_usd.unwrap_or(most_usd);
        self.left += most_usd - cost;
        self.held -= most_usd;
        self.open = self.open.saturating_sub(1);
        if cost > most_usd {
            return Err(format!(
                "a call cost ${cost:.2}, more than the ${most_usd:.2} it should be able to, so the \
                 money limit can't be held. Find out why before you make any other call"
            ));
        }
        Ok(())
    }
}

/// How a command may spend.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Calls at the same time.
    pub jobs: usize,
    /// What the whole folder may cost.
    pub max_usd: f64,
}

/// Why the money limit stopped a command, in dollars.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Short {
    /// What the limit counts so far.
    pub counted_usd: f64,
    /// The most the next call can cost.
    pub next_usd: f64,
}

/// What a command got done.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    /// How many there are now.
    pub done: usize,
    /// How many there should be.
    pub wanted: usize,
    /// The last failure, if a call failed.
    pub failure: Option<String>,
    /// Set when the money limit stopped it.
    pub out_of_money: Option<Short>,
}

type Key = (Side, u32, String);

/// What asking one question once came to. The marker's calls aren't in it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asked {
    /// The answer, if there is one.
    pub answer: Option<Answer>,
    /// How often the lookup was used for that answer.
    pub lookups: u32,
    /// How long the call that gave it took.
    pub seconds: f64,
    /// What asking cost, as far as it is known, with the calls that failed.
    pub cost_usd: f64,
    /// Calls whose cost isn't known.
    pub unknown_costs: usize,
    /// Calls that gave no answer.
    pub failed_calls: usize,
}

/// What the log holds.
#[derive(Debug, Default)]
pub struct Results {
    asked: HashMap<Key, Asked>,
    marks: HashMap<Key, Mark>,
    /// Lines in the log.
    lines: usize,
    /// Lines that can't be read, such as one a crash cut off. What they held is asked again.
    pub damaged: usize,
    /// Calls that gave nothing usable.
    pub failed_calls: usize,
    /// Replies of the marker that couldn't be used.
    pub unusable_marks: usize,
    /// The known costs together.
    pub cost_usd: f64,
    /// Calls whose cost isn't known, with those that started and never ended. A damaged line counts
    /// as one too, since it may have been one.
    pub unknown_costs: usize,
    /// The most those calls can have cost together.
    pub unknown_usd: f64,
    /// Calls that cost more than was set aside for them.
    pub overspent: usize,
}

impl Short {
    /// The smallest limit that is enough for the next call, in whole cents.
    pub fn needed_usd(&self) -> f64 {
        // Sums of cents aren't exact, so a hair over a cent isn't another one. `Purse::take` allows
        // for more than this hair.
        ((self.counted_usd + self.next_usd) * 100.0 - 1e-8).ceil() / 100.0
    }
}

impl Results {
    /// One answer, if it was given.
    pub fn answer(&self, side: Side, run: u32, id: &str) -> Option<&Answer> {
        self.asked(side, run, id)?.answer.as_ref()
    }

    /// What asking one question came to, if it was asked.
    pub fn asked(&self, side: Side, run: u32, id: &str) -> Option<&Asked> {
        self.asked.get(&(side, run, id.to_owned()))
    }

    /// One answer's mark, if it was made.
    pub fn mark(&self, side: Side, run: u32, id: &str) -> Option<&Mark> {
        self.marks.get(&(side, run, id.to_owned()))
    }

    /// What the money limit counts: an unknown cost is the most that call can cost.
    pub fn counted_usd(&self) -> f64 {
        self.cost_usd + self.unknown_usd
    }

    fn read(text: &str) -> Result<Self, String> {
        let changed = || "this run's log has been changed, so it can't be used".to_owned();
        let mut out = Self::default();
        // The lines of calls that started, until a line says how they ended: the most each can
        // cost, and which question it asked, unless it was the marker's.
        let mut open: BTreeMap<usize, (f64, Option<Key>)> = BTreeMap::new();
        for (line, text) in text.lines().enumerate() {
            out.lines += 1;
            let Ok(entry) = serde_json::from_str::<Entry>(text) else {
                out.damaged += 1;
                open.insert(line, (MOST_CALL_USD, None));
                continue;
            };
            if entry.line != line {
                return Err("lines are missing from this run's log, so it can't be used".to_owned());
            }
            let key = (entry.side, entry.run, entry.question);
            let has_answer = out.asked.get(&key).is_some_and(|a| a.answer.is_some());
            // What was set aside for the call this line ends, and whether it asked the question.
            let (mut held, mut asking) = (0.0, false);
            let fits = match (&entry.result, entry.started) {
                (Outcome::Started(most), None) => {
                    open.insert(line, (*most, (!has_answer).then(|| key.clone())));
                    *most > 0.0 && *most <= MOST_CALL_USD
                }
                (Outcome::Started(_), Some(_)) => false,
                (Outcome::Mark(_), None) => entry.cost_usd == Some(0.0),
                (_, None) => false,
                (_, Some(started)) => match open.remove(&started) {
                    Some((most, asked)) => {
                        (held, asking) = (most, asked.is_some());
                        true
                    }
                    None => false,
                },
            };
            if !fits || entry.seconds < 0.0 || entry.cost_usd.is_some_and(|cost| cost < 0.0) {
                return Err(changed());
            }
            match (&entry.result, entry.cost_usd) {
                (Outcome::Started(_), _) => {}
                (_, Some(cost)) => {
                    out.cost_usd += cost;
                    out.overspent += usize::from(cost > held);
                }
                (_, None) => {
                    out.unknown_costs += 1;
                    out.unknown_usd += held;
                }
            }
            if asking {
                let asked = out.asked.entry(key.clone()).or_default();
                asked.cost_usd += entry.cost_usd.unwrap_or(0.0);
                asked.unknown_costs += usize::from(entry.cost_usd.is_none());
                asked.failed_calls += usize::from(!matches!(entry.result, Outcome::Answer(_)));
            }
            let again = match entry.result {
                Outcome::Started(_) => false,
                Outcome::Answer(answer) => {
                    let asked = out.asked.entry(key).or_default();
                    asked.lookups = entry.lookups;
                    asked.seconds = entry.seconds;
                    asked.answer.replace(answer).is_some()
                }
                Outcome::Mark(mark) => !has_answer || out.marks.insert(key, mark).is_some(),
                Outcome::UnusableMarks(_) => {
                    out.unusable_marks += 1;
                    false
                }
                Outcome::Failed(_) => {
                    out.failed_calls += 1;
                    false
                }
            };
            if again {
                return Err(changed());
            }
        }
        out.unknown_costs += open.len();
        for (most, asked) in open.into_values() {
            out.unknown_usd += most;
            if let Some(key) = asked {
                let asked = out.asked.entry(key).or_default();
                asked.unknown_costs += 1;
                asked.failed_calls += 1;
            }
        }
        Ok(out)
    }
}

/// An open run folder.
#[derive(Debug)]
pub struct RunFolder {
    path: PathBuf,
    /// What was fixed at the start.
    pub plan: Plan,
    /// The questions.
    pub set: CheckedSet,
    /// The pages that really exist.
    pub pages: Option<Pages>,
    /// Called after each question with how many are done, how many there should be, and what the
    /// money limit counts, without the calls that are still running.
    pub on_progress: Option<fn(usize, usize, f64)>,
    /// Held while the folder is open for calls, so two commands can't ask the same question.
    _lock: Option<Lock>,
}

/// The turn to work in a run folder.
#[derive(Debug)]
struct Lock(File);

impl Drop for Lock {
    /// Closing the file isn't enough: a program that another thread is starting right now holds a copy
    /// of it for a moment, and with it the lock.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Ask,
    Mark,
}

struct Item<'a> {
    side: Side,
    run: u32,
    question: &'a Question,
}

struct Desk {
    state: Mutex<Shared>,
    /// Rung whenever a call is settled.
    settled: Condvar,
}

struct Shared {
    log: File,
    lines: usize,
    max_usd: f64,
    purse: Purse,
    /// Questions that are done.
    done: usize,
    failures: usize,
    /// Calls of this command whose cost isn't known.
    unknown: usize,
    /// Whether the last call to end had a known cost. Until then only one call runs at a time, so
    /// if none ever has, many jobs don't use up the limit together.
    known: bool,
    failure: Option<String>,
    /// Set when a call cost more than was set aside for it.
    overspent: Option<String>,
    out_of_money: Option<Short>,
    broken: Option<String>,
}

impl RunFolder {
    /// Starts a run, or goes on with the one in `path` when its plan is the same. The folder must
    /// be outside every Git repository. `pages` is a file with a link to every real page.
    pub fn start(
        path: &Path,
        set_path: &Path,
        pages: Option<&Path>,
        settings: Settings,
        runs: u32,
        sides: Sides,
    ) -> Result<Self, String> {
        let set = CheckedSet::read(set_path)?;
        if in_git(path)? {
            return Err(
                "the run folder would be inside a Git repository; choose one outside".to_owned(),
            );
        }
        if runs == 0 {
            return Err("ask for at least one run".to_owned());
        }
        let pages_text = pages.map(read_text).transpose()?;
        let pages = pages_text.as_deref().map(Pages::read).transpose()?;
        if let Some(pages) = &pages {
            let missing = pages.missing();
            if !set.set.practice && !missing.is_empty() {
                return Err(format!(
                    "the list of pages has nothing from {}: make it again as the README says, or \
                     right answers that link there would count as wrong",
                    missing.join(", ")
                ));
            }
            let unreal: Vec<_> = set
                .set
                .questions
                .iter()
                .filter(|q| q.sources.iter().any(|s| pages.real(s).is_none()))
                .map(|q| q.id.as_str())
                .collect();
            if !unreal.is_empty() {
                return Err(format!(
                    "these questions name a source that isn't on the list of pages: {}",
                    unreal.join(", ")
                ));
            }
        }
        let plan = Plan {
            set_sha256: set.sha256.clone(),
            rules_sha256: rules::digest(),
            pages_sha256: pages_text.as_ref().map(|t| sha256_hex(t.as_bytes())),
            settings,
            runs,
            sides,
        };
        std::fs::create_dir_all(path).map_err(|e| problem("create", path, &e))?;
        let lock = lock(path)?;
        let plan_path = path.join("plan.json");
        if plan_path.exists() {
            if read_plan(&plan_path)? != plan {
                return Err(
                    "this folder holds a run with another question set, list of pages, model, \
                     effort, number of runs, lookup or rules; use a new folder"
                        .to_owned(),
                );
            }
        } else {
            // Made before the plan, so a plan without a log means the log was taken away.
            let log = path.join("log.jsonl");
            if std::fs::metadata(&log).is_ok_and(|m| m.len() > 0) {
                return Err("this folder has a log but no plan; use a new folder".to_owned());
            }
            write_whole(&log, b"")?;
            write_whole(&path.join("set.json"), &set.bytes)?;
            if let Some(text) = &pages_text {
                write_whole(&path.join("pages.txt"), text.as_bytes())?;
            }
            let bytes = serde_json::to_vec_pretty(&plan).map_err(|e| e.to_string())?;
            write_whole(&plan_path, &bytes)?;
        }
        Ok(Self {
            path: path.to_owned(),
            plan,
            set,
            pages,
            on_progress: None,
            _lock: Some(lock),
        })
    }

    /// Opens a run to mark it.
    pub fn open_to_mark(path: &Path) -> Result<Self, String> {
        let mut folder = Self::open(path)?;
        folder._lock = Some(lock(path)?);
        Ok(folder)
    }

    /// Opens a run to read it.
    pub fn open(path: &Path) -> Result<Self, String> {
        let plan = read_plan(&path.join("plan.json"))?;
        let set = CheckedSet::read(&path.join("set.json"))?;
        let pages = match &plan.pages_sha256 {
            Some(_) => Some(read_text(&path.join("pages.txt"))?),
            None => None,
        };
        if set.sha256 != plan.set_sha256
            || pages.as_ref().map(|t| sha256_hex(t.as_bytes())) != plan.pages_sha256
        {
            return Err(
                "the question set or list of pages in this folder has changed since the run began"
                    .to_owned(),
            );
        }
        Ok(Self {
            path: path.to_owned(),
            plan,
            set,
            pages: pages.as_deref().map(Pages::read).transpose()?,
            on_progress: None,
            _lock: None,
        })
    }

    /// What the log holds so far.
    pub fn results(&self) -> Result<Results, String> {
        let path = self.path.join("log.jsonl");
        // A crash can cut a character in half, which only damages its own line.
        let bytes = std::fs::read(&path).map_err(|e| problem("read", &path, &e))?;
        Results::read(&String::from_utf8_lossy(&bytes))
    }

    fn items(&self) -> Vec<Item<'_>> {
        let mut out = Vec::new();
        // Side by side, so a run that stops early has about as many answers on each, and a slow or
        // dear hour hits both.
        for run in 1..=self.plan.runs {
            for (at, question) in (0..).zip(&self.set.set.questions) {
                let mut sides = self.plan.sides.all().to_vec();
                // The sides take turns at going first: the second call can be cheaper, because the
                // service may still hold what both begin with.
                if (at + run) % 2 == 0 {
                    sides.reverse();
                }
                out.extend(sides.into_iter().map(|side| Item {
                    side,
                    run,
                    question,
                }));
            }
        }
        out
    }

    /// What each side with a lookup missed in its full runs, to be asked once more.
    fn repeat_items(&self, results: &Results) -> Result<Vec<Item<'_>>, String> {
        if self.plan.sides.with_lookup().next().is_none() {
            return Err("this run has no side with the lookup, so nothing is repeated".to_owned());
        }
        let is_marked = |i: &Item<'_>| results.mark(i.side, i.run, &i.question.id).is_some();
        if !self.items().iter().all(is_marked) {
            return Err(
                "the full runs come first: finish `ask` and `mark`, then repeat what was missed"
                    .to_owned(),
            );
        }
        let (set, pages) = (&self.set.set, self.pages.as_ref());
        let mut out = Vec::new();
        for (side, _) in self.plan.sides.with_lookup() {
            let runs: Vec<_> = (1..=self.plan.runs)
                .map(|run| score_run(side, run, &set.questions, pages, results))
                .collect();
            out.extend(missed(set, &runs).into_iter().map(|question| Item {
                side,
                run: self.plan.repeat(),
                question,
            }));
        }
        // Mixed in time, as the full runs are.
        out.sort_by_key(|i| set.questions.iter().position(|q| q.id == i.question.id));
        Ok(out)
    }

    /// Asks every question that has no answer yet.
    pub fn ask(&self, model: &dyn Model, limits: Limits) -> Result<Progress, String> {
        self.work(Step::Ask, false, model, limits)
    }

    /// Marks every answer that has no mark yet.
    pub fn mark_all(&self, model: &dyn Model, limits: Limits) -> Result<Progress, String> {
        self.work(Step::Mark, false, model, limits)
    }

    /// Asks once more what the full runs missed, when those are all marked. It never changes the
    /// score.
    pub fn ask_repeat(&self, model: &dyn Model, limits: Limits) -> Result<Progress, String> {
        self.work(Step::Ask, true, model, limits)
    }

    /// Marks the answers of the repeat.
    pub fn mark_repeat(&self, model: &dyn Model, limits: Limits) -> Result<Progress, String> {
        self.work(Step::Mark, true, model, limits)
    }

    fn work(
        &self,
        step: Step,
        repeat: bool,
        model: &dyn Model,
        limits: Limits,
    ) -> Result<Progress, String> {
        let results = self.results()?;
        self.check_overspent(&results)?;
        let items = if repeat {
            self.repeat_items(&results)?
        } else {
            self.items()
        };
        let is_done = |results: &Results, i: &Item<'_>| match step {
            Step::Ask => results.answer(i.side, i.run, &i.question.id).is_some(),
            Step::Mark => results.mark(i.side, i.run, &i.question.id).is_some(),
        };
        let can_do = |i: &Item<'_>| {
            step == Step::Ask || results.answer(i.side, i.run, &i.question.id).is_some()
        };
        let todo: Vec<_> = items
            .iter()
            .filter(|i| !is_done(&results, i) && can_do(i))
            .collect();

        let shared = Desk {
            state: Mutex::new(Shared {
                purse: Purse::new(limits.max_usd, results.counted_usd())?,
                log: self.open_log()?,
                lines: results.lines,
                max_usd: limits.max_usd,
                done: items.iter().filter(|i| is_done(&results, i)).count(),
                failures: 0,
                unknown: 0,
                known: false,
                overspent: None,
                failure: None,
                out_of_money: None,
                broken: None,
            }),
            settled: Condvar::new(),
        };
        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..limits.jobs.max(1).min(todo.len()) {
                scope.spawn(|| {
                    while let Some(item) = todo.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let finished = match step {
                            Step::Ask => self.ask_one(item, model, &shared),
                            Step::Mark => {
                                let answer = results.answer(item.side, item.run, &item.question.id);
                                answer.map_or(Ok(false), |a| self.mark_one(item, a, model, &shared))
                            }
                        };
                        let mut now = shared.lock();
                        match finished {
                            Ok(done) => now.done += usize::from(done),
                            Err(message) => {
                                now.failures += 1;
                                now.failure = Some(format!("{}: {message}", item.question.id));
                            }
                        }
                        if let Some(show) = self.on_progress {
                            let counted = now.max_usd - now.purse.left - now.purse.held;
                            show(now.done, items.len(), counted);
                        }
                        if now.out_of_money.is_some() || now.must_stop() {
                            return;
                        }
                    }
                });
            }
        });

        let shared = shared.state.into_inner().unwrap_or_else(|e| e.into_inner());
        if let Some(broken) = shared.why_broken() {
            return Err(broken);
        }
        let results = self.results()?;
        if let Some(passed) = shared.overspent {
            let closed = self.check_overspent(&results).err().unwrap_or_default();
            return Err(format!("{passed}. {closed}"));
        }
        Ok(Progress {
            done: items.iter().filter(|i| is_done(&results, i)).count(),
            wanted: items.len(),
            failure: shared.failure,
            out_of_money: shared.out_of_money,
        })
    }

    /// Refuses to spend more after a call cost more than was set aside for it, until a person has
    /// looked into every such call.
    fn check_overspent(&self, results: &Results) -> Result<(), String> {
        let n = results.overspent;
        if n == 0 {
            return Ok(());
        }
        let mut wrong = "";
        if let Ok(mut bytes) = std::fs::read(self.path.join(CHECKED)) {
            // Some Windows programs save text with a mark in front, or two bytes for each letter.
            bytes.retain(|b| !matches!(b, 0 | 0xef | 0xbb | 0xbf | 0xff | 0xfe));
            let number = String::from_utf8_lossy(&bytes).trim().parse();
            if number == Ok(n) {
                return Ok(());
            }
            wrong = if number.is_ok() {
                ". The number there now is another one"
            } else {
                ". What is there now isn't a number"
            };
        }
        Err(format!(
            "{n} calls in this run cost more than they should be able to, so the money limit can't \
             be held and nothing more is asked. Once a person knows why, and it can't happen again, \
             they can write {n} in {CHECKED} in the run folder to go on{wrong}"
        ))
    }

    /// Opens the log to add to it. A line a crash cut off is closed first, so it stays one line.
    fn open_log(&self) -> Result<File, String> {
        let path = self.path.join("log.jsonl");
        let cut_off = std::fs::read(&path).is_ok_and(|b| b.last().is_some_and(|&b| b != b'\n'));
        let mut log = OpenOptions::new()
            .append(true)
            .open(&path)
            .map_err(|e| problem("open", &path, &e))?;
        if cut_off {
            log.write_all(b"\n")
                .map_err(|e| problem("write", &path, &e))?;
        }
        Ok(log)
    }

    /// Says whether there is an answer now.
    fn ask_one(&self, item: &Item<'_>, model: &dyn Model, shared: &Desk) -> Result<bool, String> {
        let lookup = self.plan.sides.lookup(item.side);
        let request = rules::answer_request(item.question);
        let read = |reply: &Value| match Answer::read(reply) {
            Ok(answer) => Outcome::Answer(answer),
            Err(message) => Outcome::Failed(message),
        };
        self.call(item, &request, lookup, model, shared, &read)
            .map(|outcome| outcome.is_some())
    }

    /// Says whether there is a mark now.
    fn mark_one(
        &self,
        item: &Item<'_>,
        answer: &Answer,
        model: &dyn Model,
        shared: &Desk,
    ) -> Result<bool, String> {
        // The same names for both sides, so they can't tell them apart.
        let tools = self.plan.sides.tools();
        let judged = judge(item.question, answer, tools, |request, read| {
            self.call(item, request, None, model, shared, read)
        })?;
        let done = judged != Judged::NoMoney;
        if let Judged::ByProgram(mark) = judged {
            let mut now = shared.lock();
            now.save(item, None, Some(0.0), 0, 0.0, Outcome::Mark(mark));
        }
        Ok(done)
    }

    /// Makes one call, and logs that it starts and what came of it. Every model call of a run goes
    /// through here, so none can start without its money or before it is in the log. `None` means
    /// there was no money for it, or the command is stopping.
    fn call(
        &self,
        item: &Item<'_>,
        request: &Request,
        lookup: Option<&Lookup>,
        model: &dyn Model,
        shared: &Desk,
        read: &dyn Fn(&Value) -> Outcome,
    ) -> Result<Option<Outcome>, String> {
        let settings = &self.plan.settings;
        let most_usd = model.most_usd(settings, request, lookup);
        let started = {
            let mut now = shared.lock();
            loop {
                // Once one call has no money, a cheaper one that waited doesn't start either.
                if now.must_stop() || now.out_of_money.is_some() {
                    return Ok(None);
                }
                let my_turn = now.known || !now.purse.may_grow();
                if my_turn && now.purse.take(most_usd) {
                    break;
                }
                if !now.purse.may_grow() {
                    now.out_of_money = Some(Short {
                        counted_usd: now.max_usd - now.purse.left,
                        next_usd: most_usd,
                    });
                    return Ok(None);
                }
                // Calls that are out rarely use all the money they hold.
                now = shared.settled.wait(now).unwrap_or_else(|e| e.into_inner());
            }
            let line = now.lines;
            now.save(item, None, None, 0, 0.0, Outcome::Started(most_usd));
            if now.broken.is_some() {
                now.purse.settle(most_usd, Some(0.0))?;
                shared.settled.notify_all();
                return Ok(None);
            }
            line
        };
        let call = || match model.call(settings, request, lookup) {
            Ok(Reply {
                value,
                cost_usd,
                lookups,
            }) => (cost_usd, lookups, read(&value)),
            Err(Failed { message, cost_usd }) => (cost_usd, 0, Outcome::Failed(message)),
        };
        // A crash here must not leave the other calls waiting for this one's money.
        let crashed = |_| (None, 0, Outcome::Failed("this program crashed".to_owned()));
        let began = Instant::now();
        let (cost_usd, lookups, outcome) =
            catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(crashed);
        let seconds = began.elapsed().as_secs_f64();
        {
            let mut now = shared.lock();
            let within = now.purse.settle(most_usd, cost_usd);
            now.save(
                item,
                Some(started),
                cost_usd,
                lookups,
                seconds,
                outcome.clone(),
            );
            if let Err(passed) = within {
                now.overspent.get_or_insert(passed);
            }
            now.known = cost_usd.is_some();
            if cost_usd.is_none() {
                now.unknown += 1;
                let id = &item.question.id;
                now.failure = Some(format!("{id}: Claude Code didn't say all that it cost"));
            }
            shared.settled.notify_all();
        }
        match outcome {
            Outcome::Failed(message) => Err(message),
            outcome => Ok(Some(outcome)),
        }
    }
}

impl Desk {
    /// Only a panic in another thread poisons it, and that panic ends the command anyway.
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Shared {
    fn must_stop(&self) -> bool {
        self.broken.is_some()
            || self.overspent.is_some()
            || self.failures >= TOO_MANY_FAILURES
            || self.unknown >= TOO_MANY_UNKNOWN
    }

    /// Why the log can't be written, if it can't. Without its line there, the folder can't know that
    /// a call cost too much, so this says that too.
    fn why_broken(&self) -> Option<String> {
        let broken = self.broken.as_ref()?;
        Some(match &self.overspent {
            Some(passed) => format!(
                "{broken}. Also, {passed}. That may not be in the log, so don't use this run \
                 folder again"
            ),
            None => broken.clone(),
        })
    }

    /// Adds a line to the log. After a line that couldn't be written, nothing more is: the next one
    /// would land on half a line.
    fn save(
        &mut self,
        item: &Item<'_>,
        started: Option<usize>,
        cost_usd: Option<f64>,
        lookups: u32,
        seconds: f64,
        result: Outcome,
    ) {
        if self.broken.is_some() {
            return;
        }
        let entry = Entry {
            line: self.lines,
            side: item.side,
            run: item.run,
            question: item.question.id.clone(),
            started,
            cost_usd,
            lookups,
            seconds,
            result,
        };
        let saved = serde_json::to_vec(&entry)
            .map_err(|e| e.to_string())
            .and_then(|mut line| {
                line.push(b'\n');
                self.log.write_all(&line).map_err(|e| e.to_string())
            });
        self.lines += 1;
        if let Err(e) = saved {
            self.broken = Some(format!("can't write the log: {e}"));
        }
    }
}

/// How an answer got its mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judged {
    /// The program alone.
    ByProgram(Mark),
    /// The marker.
    ByMarker(Mark),
    /// Not at all: the caller had no money for the call.
    NoMoney,
}

/// Marks one answer. The marker is asked again, from nothing, when its marks can't be used. `call`
/// makes one call and reads the reply with the function it is handed.
pub fn judge(
    question: &Question,
    answer: &Answer,
    tools: &[String],
    mut call: impl FnMut(&Request, &dyn Fn(&Value) -> Outcome) -> Result<Option<Outcome>, String>,
) -> Result<Judged, String> {
    let request = match rules::marker_request(question, answer, tools) {
        Ok(request) => request,
        Err(mark) => return Ok(Judged::ByProgram(mark)),
    };
    let read = |reply: &Value| match rules::read_marks(question, answer, tools, reply) {
        Ok(mark) => Outcome::Mark(mark),
        Err(problem) => Outcome::UnusableMarks(problem),
    };
    let mut problem = String::new();
    for _ in 0..rules::MARKER_TRIES {
        match call(&request, &read)? {
            None => return Ok(Judged::NoMoney),
            Some(Outcome::Mark(mark)) => return Ok(Judged::ByMarker(mark)),
            Some(Outcome::UnusableMarks(why)) => problem = why,
            Some(_) => return Err("the marker didn't give marks".to_owned()),
        }
    }
    Err(format!("the marker's marks can't be used: {problem}"))
}

fn lock(folder: &Path) -> Result<Lock, String> {
    let path = folder.join("lock");
    let file = File::create(&path).map_err(|e| problem("open", &path, &e))?;
    file.try_lock()
        .map_err(|_| "another command is working in this run folder".to_owned())?;
    Ok(Lock(file))
}

fn problem(what: &str, path: &Path, error: &std::io::Error) -> String {
    format!("can't {what} {}: {error}", path.display())
}

fn read_text(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| problem("read", path, &e))
}

/// Writes beside the file first, so a stop halfway never leaves half a file under its name.
fn write_whole(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let part = path.with_extension("part");
    std::fs::write(&part, bytes).map_err(|e| problem("write", &part, &e))?;
    std::fs::rename(&part, path).map_err(|e| problem("write", path, &e))
}

/// Reads a plan, and refuses one from a version with other rules. Such a plan may have other fields
/// too, so its rules are looked at first.
fn read_plan(path: &Path) -> Result<Plan, String> {
    let plan: Value = read_json(path)?;
    if plan["rules_sha256"].is_string() && plan["rules_sha256"] != rules::digest() {
        return Err(
            "the scoring rules have changed since this run began; read it with the version it \
             began with (see \"Older run folders\" in the README), or begin a new folder"
                .to_owned(),
        );
    }
    Plan::deserialize(plan).map_err(|_| format!("{} is damaged", path.display()))
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let bytes = std::fs::read(path).map_err(|e| problem("read", path, &e))?;
    // serde's own message can quote the file.
    serde_json::from_slice(&bytes).map_err(|_| format!("{} is damaged", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program that another thread is starting holds a copy of the lock file until it runs.
    #[test]
    fn a_copy_of_the_lock_file_doesnt_keep_the_folder_busy() {
        let dir = tempfile::tempdir().unwrap();
        let first = lock(dir.path()).unwrap();
        lock(dir.path()).unwrap_err();
        let copy = first.0.try_clone().unwrap();
        drop(first);
        lock(dir.path()).expect("the first let go of its lock");
        drop(copy);
    }

    /// After a line that couldn't be written, the next one could land on half of it.
    #[test]
    fn nothing_is_written_after_a_write_that_failed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.jsonl");
        std::fs::write(&path, "").unwrap();
        let question =
            serde_json::from_value(serde_json::json!({"id": "q001", "kind": "no_answer",
            "ask": "a?"}))
            .unwrap();
        let item = Item {
            side: Side::With,
            run: 1,
            question: &question,
        };
        let mut shared = Shared {
            // Opened only to read, so writing fails.
            log: File::open(&path).unwrap(),
            lines: 0,
            max_usd: 1.0,
            purse: Purse::new(1.0, 0.0).unwrap(),
            done: 0,
            failures: 0,
            unknown: 0,
            known: false,
            failure: None,
            overspent: None,
            out_of_money: None,
            broken: None,
        };
        shared.save(&item, None, None, 0, 0.0, Outcome::Started(1.0));
        assert!(shared.must_stop());
        assert!(!shared.why_broken().unwrap().contains("Also"));
        shared.overspent = Some("a call cost $9.00".to_owned());
        let why = shared.why_broken().unwrap();
        assert!(why.contains("a call cost $9.00") && why.contains("don't use this run folder"));
        shared.log = OpenOptions::new().append(true).open(&path).unwrap();
        shared.save(&item, None, None, 0, 0.0, Outcome::Started(1.0));
        assert_eq!(std::fs::read(&path).unwrap(), b"");
    }
}
