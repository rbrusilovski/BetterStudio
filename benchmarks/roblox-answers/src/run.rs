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
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};

use betterstudio_protocol::digest::sha256_hex;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::{Failed, Lookup, MOST_CALL_USD, Model, Reply, Request, Settings};
use crate::rules::{self, Answer, Mark};
use crate::set::{CheckedSet, Question, in_git};
use crate::source::Pages;

/// Failed calls after which a command stops, so a lost sign-in doesn't run through every question.
const TOO_MANY_FAILURES: usize = 10;

/// The most any command may be allowed to spend, in dollars: Rik's limit for all of 2D.
pub const MOST_USD: f64 = 100.0;

/// With or without the lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// The model has the lookup.
    With,
    /// The same model, without it.
    Without,
}

impl Side {
    /// The name in reports.
    pub fn name(self) -> &'static str {
        match self {
            Side::With => "with",
            Side::Without => "without",
        }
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
    /// The lookup. Without one, only the "without" side is asked.
    pub lookup: Option<Lookup>,
}

impl Plan {
    /// The sides this plan asks.
    pub fn sides(&self) -> &'static [Side] {
        if self.lookup.is_some() {
            &[Side::With, Side::Without]
        } else {
            &[Side::Without]
        }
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
            open: 0,
        })
    }

    /// Takes out the most a call can cost, if there is that much.
    pub fn take(&mut self, most_usd: f64) -> bool {
        let enough = most_usd > 0.0 && self.left >= most_usd;
        if enough {
            self.left -= most_usd;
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
        self.open = self.open.saturating_sub(1);
        if cost > most_usd {
            return Err(format!(
                "a call cost ${cost:.2}, more than the ${most_usd:.2} it can cost, so the money \
                 limit can't be held. Don't go on before that is explained"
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

/// What the log holds.
#[derive(Debug, Default)]
pub struct Results {
    answers: HashMap<Key, Answer>,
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
    /// Answers that had the lookup and used it.
    pub used_lookup: usize,
}

impl Results {
    /// One answer, if it was given.
    pub fn answer(&self, side: Side, run: u32, id: &str) -> Option<&Answer> {
        self.answers.get(&(side, run, id.to_owned()))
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
        // The lines of calls that started and the most each can cost, until a line says how they
        // ended.
        let mut open = BTreeMap::new();
        for (line, text) in text.lines().enumerate() {
            out.lines += 1;
            let Ok(entry) = serde_json::from_str::<Entry>(text) else {
                out.damaged += 1;
                open.insert(line, MOST_CALL_USD);
                continue;
            };
            if entry.line != line {
                return Err("lines are missing from this run's log, so it can't be used".to_owned());
            }
            // What was set aside for the call this line ends.
            let mut held = 0.0;
            let fits = match (&entry.result, entry.started) {
                (Outcome::Started(most), None) => {
                    open.insert(line, *most);
                    *most > 0.0 && *most <= MOST_CALL_USD
                }
                (Outcome::Started(_), Some(_)) => false,
                (Outcome::Mark(_), None) => entry.cost_usd == Some(0.0),
                (_, None) => false,
                (_, Some(started)) => match open.remove(&started) {
                    Some(most) => {
                        held = most;
                        true
                    }
                    None => false,
                },
            };
            if !fits || entry.cost_usd.is_some_and(|cost| cost < 0.0) {
                return Err(changed());
            }
            match (&entry.result, entry.cost_usd) {
                (Outcome::Started(_), _) => {}
                (_, Some(cost)) => out.cost_usd += cost,
                (_, None) => {
                    out.unknown_costs += 1;
                    out.unknown_usd += held;
                }
            }
            let key = (entry.side, entry.run, entry.question);
            let again = match entry.result {
                Outcome::Started(_) => false,
                Outcome::Answer(answer) => {
                    out.used_lookup += usize::from(entry.lookups > 0);
                    out.answers.insert(key, answer).is_some()
                }
                Outcome::Mark(mark) => {
                    !out.answers.contains_key(&key) || out.marks.insert(key, mark).is_some()
                }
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
        out.unknown_usd += open.values().sum::<f64>();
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
    /// Held while the folder is open for calls, so two commands can't ask the same question.
    _lock: Option<File>,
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
    failures: usize,
    failure: Option<String>,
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
        lookup: Option<Lookup>,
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
            lookup,
        };
        std::fs::create_dir_all(path).map_err(|e| problem("create", path, &e))?;
        let lock = lock(path)?;
        let plan_path = path.join("plan.json");
        if plan_path.exists() {
            if read_json::<Plan>(&plan_path)? != plan {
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
        let plan: Plan = read_json(&path.join("plan.json"))?;
        if rules::digest() != plan.rules_sha256 {
            return Err(
                "the scoring rules have changed since this run began; use the version it began with"
                    .to_owned(),
            );
        }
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
        // Side by side, so a run that stops early has about as many answers on each.
        for run in 1..=self.plan.runs {
            for question in &self.set.set.questions {
                for &side in self.plan.sides() {
                    out.push(Item {
                        side,
                        run,
                        question,
                    });
                }
            }
        }
        out
    }

    /// Asks every question that has no answer yet.
    pub fn ask(&self, model: &dyn Model, limits: Limits) -> Result<Progress, String> {
        self.work(Step::Ask, model, limits)
    }

    /// Marks every answer that has no mark yet.
    pub fn mark_all(&self, model: &dyn Model, limits: Limits) -> Result<Progress, String> {
        self.work(Step::Mark, model, limits)
    }

    fn work(&self, step: Step, model: &dyn Model, limits: Limits) -> Result<Progress, String> {
        let results = self.results()?;
        let items = self.items();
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
                failures: 0,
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
                        let failed = match step {
                            Step::Ask => self.ask_one(item, model, &shared),
                            Step::Mark => {
                                let answer = results.answer(item.side, item.run, &item.question.id);
                                answer.map_or(Ok(()), |a| self.mark_one(item, a, model, &shared))
                            }
                        };
                        let mut now = shared.lock();
                        if let Err(message) = failed {
                            now.failures += 1;
                            now.failure = Some(format!("{}: {message}", item.question.id));
                        }
                        if now.out_of_money.is_some()
                            || now.failures >= TOO_MANY_FAILURES
                            || now.broken.is_some()
                        {
                            return;
                        }
                    }
                });
            }
        });

        let shared = shared.state.into_inner().unwrap_or_else(|e| e.into_inner());
        if let Some(broken) = shared.broken {
            return Err(broken);
        }
        let results = self.results()?;
        Ok(Progress {
            done: items.iter().filter(|i| is_done(&results, i)).count(),
            wanted: items.len(),
            failure: shared.failure,
            out_of_money: shared.out_of_money,
        })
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

    fn ask_one(&self, item: &Item<'_>, model: &dyn Model, shared: &Desk) -> Result<(), String> {
        let lookup = match item.side {
            Side::With => self.plan.lookup.as_ref(),
            Side::Without => None,
        };
        let request = rules::answer_request(item.question);
        let read = |reply: &Value| match Answer::read(reply) {
            Ok(answer) => Outcome::Answer(answer),
            Err(message) => Outcome::Failed(message),
        };
        self.call(item, &request, lookup, model, shared, &read)
            .map(|_| ())
    }

    fn mark_one(
        &self,
        item: &Item<'_>,
        answer: &Answer,
        model: &dyn Model,
        shared: &Desk,
    ) -> Result<(), String> {
        // The same names for both sides, so they can't tell them apart.
        let tools = self.plan.lookup.as_ref().map_or(&[][..], |l| &l.tools);
        let judged = judge(item.question, answer, tools, |request, read| {
            self.call(item, request, None, model, shared, read)
        })?;
        if let Judged::ByProgram(mark) = judged {
            let mut now = shared.lock();
            now.save(item, None, Some(0.0), 0, Outcome::Mark(mark));
        }
        Ok(())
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
                if now.broken.is_some() || now.failures >= TOO_MANY_FAILURES {
                    return Ok(None);
                }
                if now.purse.take(most_usd) {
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
            now.save(item, None, None, 0, Outcome::Started(most_usd));
            if now.broken.is_some() {
                now.purse.settle(most_usd, Some(0.0))?;
                shared.settled.notify_all();
                return Ok(None);
            }
            line
        };
        let result = model.call(settings, request, lookup);
        let (cost_usd, lookups, outcome) = match result {
            Ok(Reply {
                value,
                cost_usd,
                lookups,
            }) => (cost_usd, lookups, read(&value)),
            Err(Failed { message, cost_usd }) => (cost_usd, 0, Outcome::Failed(message)),
        };
        {
            let mut now = shared.lock();
            let within = now.purse.settle(most_usd, cost_usd);
            now.save(item, Some(started), cost_usd, lookups, outcome.clone());
            if let Err(passed) = within {
                now.broken.get_or_insert(passed);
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
    /// Adds a line to the log. After a line that couldn't be written, nothing more is: the next one
    /// would land on half a line.
    fn save(
        &mut self,
        item: &Item<'_>,
        started: Option<usize>,
        cost_usd: Option<f64>,
        lookups: u32,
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

fn lock(folder: &Path) -> Result<File, String> {
    let path = folder.join("lock");
    let file = File::create(&path).map_err(|e| problem("open", &path, &e))?;
    file.try_lock()
        .map_err(|_| "another command is working in this run folder".to_owned())?;
    Ok(file)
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

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let bytes = std::fs::read(path).map_err(|e| problem("read", path, &e))?;
    // serde's own message can quote the file.
    serde_json::from_slice(&bytes).map_err(|_| format!("{} is damaged", path.display()))
}
