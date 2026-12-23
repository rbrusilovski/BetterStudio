//! The run folder: asks every question, then has every answer marked. Both can be stopped and
//! started again; what is already there is kept and never asked twice.
//!
//! ```text
//! plan.json                 what was fixed when the run started
//! set.json                  a copy of the question set
//! calls.jsonl               every call made, with its cost and any failure
//! answers/with/1/q001.json  one answer: side, run, question
//! marks/with/1/q001.json    its mark
//! ```

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::model::{Failed, Lookup, Model, Reply, Request, Settings};
use crate::rules::{self, Answer, Mark};
use crate::set::{CheckedSet, Question};

/// Failed calls after which a command stops, so a lost sign-in doesn't run through every question.
const TOO_MANY_FAILURES: usize = 10;

/// With or without the lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// The model has the lookup.
    With,
    /// The same model, without it.
    Without,
}

impl Side {
    /// The folder's name, and the name in reports.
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

/// One line of `calls.jsonl`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    /// `answers` or `marks`.
    pub step: String,
    /// Which side.
    pub side: Side,
    /// Which run, from 1.
    pub run: u32,
    /// The question's ID.
    pub question: String,
    /// What it cost.
    pub cost_usd: f64,
    /// How often the lookup was used.
    pub lookups: u32,
    /// Why there is no usable reply, if there is none.
    pub failed: Option<String>,
}

/// How a command may spend.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Calls at the same time.
    pub jobs: usize,
    /// No new call starts once the whole folder has cost this much.
    pub max_usd: f64,
}

/// What a command got done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// Files there now.
    pub done: usize,
    /// Files there should be.
    pub wanted: usize,
    /// The last failure, if a call failed.
    pub failure: Option<String>,
    /// Whether it stopped because of the money limit.
    pub out_of_money: bool,
}

/// An open run folder.
#[derive(Debug)]
pub struct RunFolder {
    path: PathBuf,
    /// What was fixed at the start.
    pub plan: Plan,
    /// The questions.
    pub set: CheckedSet,
    /// Held while the folder is open for calls, so two commands can't ask the same question.
    _lock: Option<File>,
}

struct Item<'a> {
    side: Side,
    run: u32,
    question: &'a Question,
}

impl RunFolder {
    /// Starts a run, or goes on with the one in `path` when its plan is the same. The folder must
    /// be outside every Git repository, and so must a set that isn't a practice one.
    pub fn start(
        path: &Path,
        set_path: &Path,
        settings: Settings,
        runs: u32,
        lookup: Option<Lookup>,
    ) -> Result<Self, String> {
        let set = CheckedSet::read(set_path)?;
        if !set.set.practice && in_git(set_path)? {
            return Err("this question set is inside a Git repository; keep it outside".to_owned());
        }
        if in_git(path)? {
            return Err(
                "the run folder would be inside a Git repository; choose one outside".to_owned(),
            );
        }
        if runs == 0 {
            return Err("ask for at least one run".to_owned());
        }
        let plan = Plan {
            set_sha256: set.sha256.clone(),
            rules_sha256: rules::digest(),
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
                    "this folder holds a run with another question set, model, effort, number of \
                     runs, lookup or rules; use a new folder"
                        .to_owned(),
                );
            }
        } else {
            write_whole(&path.join("set.json"), &set.bytes)?;
            write_json(&plan_path, &plan)?;
        }
        Ok(Self {
            path: path.to_owned(),
            plan,
            set,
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
        let set = CheckedSet::read(&path.join("set.json"))?;
        if set.sha256 != plan.set_sha256 {
            return Err(
                "the question set in this folder has changed since the run began".to_owned(),
            );
        }
        if rules::digest() != plan.rules_sha256 {
            return Err(
                "the scoring rules have changed since this run began; use the version it began with"
                    .to_owned(),
            );
        }
        Ok(Self {
            path: path.to_owned(),
            plan,
            set,
            _lock: None,
        })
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

    fn file(&self, step: &str, side: Side, run: u32, id: &str) -> PathBuf {
        self.path
            .join(step)
            .join(side.name())
            .join(run.to_string())
            .join(format!("{id}.json"))
    }

    /// One answer, if it was given.
    pub fn answer(&self, side: Side, run: u32, id: &str) -> Result<Option<Answer>, String> {
        read_if_there(&self.file("answers", side, run, id))
    }

    /// One mark, if it was made.
    pub fn mark(&self, side: Side, run: u32, id: &str) -> Result<Option<Mark>, String> {
        read_if_there(&self.file("marks", side, run, id))
    }

    /// Every call made so far.
    pub fn calls(&self) -> Result<Vec<Call>, String> {
        let path = self.path.join("calls.jsonl");
        if !path.exists() {
            return Ok(Vec::new());
        }
        let text = std::fs::read_to_string(&path).map_err(|e| problem("read", &path, &e))?;
        text.lines()
            .map(|line| {
                serde_json::from_str(line)
                    .map_err(|_| format!("{} has a damaged line", path.display()))
            })
            .collect()
    }

    /// Asks every question that has no answer yet.
    pub fn ask(&self, model: &dyn Model, limits: Limits) -> Result<Progress, String> {
        self.work("answers", limits, |item, call| {
            let lookup = match item.side {
                Side::With => self.plan.lookup.as_ref(),
                Side::Without => None,
            };
            let reply = call(&rules::answer_request(item.question), lookup, model)?;
            let answer: Answer = serde_json::from_value(reply)
                .map_err(|_| "the answer isn't in the asked format".to_owned())?;
            to_json(&answer)
        })
    }

    /// Marks every answer that has no mark yet.
    pub fn mark_all(&self, model: &dyn Model, limits: Limits) -> Result<Progress, String> {
        self.work("marks", limits, |item, call| {
            let answer = self
                .answer(item.side, item.run, &item.question.id)?
                .ok_or("there is no answer to mark yet")?;
            to_json(&judge(item.question, &answer, |r| call(r, None, model))?)
        })
    }

    /// Runs `one` for every item without a file in `step`, several at a time, and saves what it
    /// returns. Every model call goes through the function it is handed, which logs it.
    fn work(
        &self,
        step: &str,
        limits: Limits,
        one: impl Fn(
            &Item<'_>,
            &dyn Fn(&Request, Option<&Lookup>, &dyn Model) -> Result<serde_json::Value, String>,
        ) -> Result<Vec<u8>, String>
        + Sync,
    ) -> Result<Progress, String> {
        let items = self.items();
        let wanted = items.len();
        let is_done = |i: &Item<'_>| self.file(step, i.side, i.run, &i.question.id).exists();
        let todo: Vec<_> = items.iter().filter(|i| !is_done(i)).collect();

        struct Shared {
            log: File,
            spent: f64,
            failures: usize,
            failure: Option<String>,
            out_of_money: bool,
            broken: Option<String>,
        }
        let log_path = self.path.join("calls.jsonl");
        let shared = Mutex::new(Shared {
            spent: self.calls()?.iter().map(|c| c.cost_usd).sum(),
            log: OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_path)
                .map_err(|e| problem("open", &log_path, &e))?,
            failures: 0,
            failure: None,
            out_of_money: false,
            broken: None,
        });
        // Only a panic in another thread poisons it, and that panic ends the command anyway.
        let locked = || shared.lock().unwrap_or_else(|e| e.into_inner());
        let next = AtomicUsize::new(0);

        std::thread::scope(|scope| {
            for _ in 0..limits.jobs.max(1).min(todo.len()) {
                scope.spawn(|| {
                    while let Some(item) = todo.get(next.fetch_add(1, Ordering::Relaxed)) {
                        {
                            let mut now = locked();
                            now.out_of_money |= now.spent >= limits.max_usd;
                            if now.out_of_money
                                || now.failures >= TOO_MANY_FAILURES
                                || now.broken.is_some()
                            {
                                return;
                            }
                        }
                        let call = |request: &Request,
                                    lookup: Option<&Lookup>,
                                    model: &dyn Model| {
                            let result = model.call(&self.plan.settings, request, lookup);
                            let (cost_usd, lookups, failed) = match &result {
                                Ok(Reply {
                                    cost_usd, lookups, ..
                                }) => (*cost_usd, *lookups, None),
                                Err(Failed { message, cost_usd }) => {
                                    (*cost_usd, 0, Some(message.clone()))
                                }
                            };
                            let line = Call {
                                step: step.to_owned(),
                                side: item.side,
                                run: item.run,
                                question: item.question.id.clone(),
                                cost_usd,
                                lookups,
                                failed,
                            };
                            let mut now = locked();
                            now.spent += cost_usd;
                            let saved = serde_json::to_string(&line)
                                .map_err(|e| e.to_string())
                                .and_then(|l| writeln!(now.log, "{l}").map_err(|e| e.to_string()));
                            if let Err(e) = saved {
                                now.broken = Some(format!("can't write calls.jsonl: {e}"));
                            }
                            result.map(|r| r.value).map_err(|f| f.message)
                        };
                        match one(item, &call) {
                            Ok(bytes) => {
                                let file = self.file(step, item.side, item.run, &item.question.id);
                                if let Err(e) = write_whole(&file, &bytes) {
                                    locked().broken = Some(e);
                                }
                            }
                            Err(message) => {
                                let mut now = locked();
                                now.failures += 1;
                                now.failure = Some(format!("{}: {message}", item.question.id));
                            }
                        }
                    }
                });
            }
        });

        let shared = shared.into_inner().unwrap_or_else(|e| e.into_inner());
        if let Some(broken) = shared.broken {
            return Err(broken);
        }
        Ok(Progress {
            done: items.iter().filter(|i| is_done(i)).count(),
            wanted,
            failure: shared.failure,
            out_of_money: shared.out_of_money,
        })
    }
}

/// Marks one answer. The marker is asked again, from nothing, when its marks can't be used.
pub fn judge(
    question: &Question,
    answer: &Answer,
    call: impl Fn(&Request) -> Result<serde_json::Value, String>,
) -> Result<Mark, String> {
    let request = match rules::marker_request(question, answer) {
        Ok(request) => request,
        Err(mark) => return Ok(mark),
    };
    let mut problem = String::new();
    for _ in 0..rules::MARKER_TRIES {
        match rules::read_marks(question, answer, &call(&request)?) {
            Ok(mark) => return Ok(mark),
            Err(e) => problem = e,
        }
    }
    Err(format!("the marker's marks can't be used: {problem}"))
}

/// Whether a path, which may not exist yet, is inside a Git repository.
fn in_git(path: &Path) -> Result<bool, String> {
    let full = std::path::absolute(path).map_err(|e| problem("find", path, &e))?;
    let there = full
        .ancestors()
        .find_map(|p| p.canonicalize().ok())
        .ok_or_else(|| format!("can't find {}", path.display()))?;
    Ok(there.ancestors().any(|p| p.join(".git").exists()))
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

fn to_json(value: &impl Serialize) -> Result<Vec<u8>, String> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    write_whole(path, &to_json(value)?)
}

/// Writes beside the file first, so a stop halfway never leaves half a file under its name.
fn write_whole(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| problem("create", folder, &e))?;
    }
    let part = path.with_extension("part");
    std::fs::write(&part, bytes).map_err(|e| problem("write", &part, &e))?;
    std::fs::rename(&part, path).map_err(|e| problem("write", path, &e))
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let bytes = std::fs::read(path).map_err(|e| problem("read", path, &e))?;
    // serde's own message can quote the file.
    serde_json::from_slice(&bytes).map_err(|_| format!("{} is damaged", path.display()))
}

fn read_if_there<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    if path.exists() {
        read_json(path).map(Some)
    } else {
        Ok(None)
    }
}
