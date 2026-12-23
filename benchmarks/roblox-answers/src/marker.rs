//! Tries the marker on answers whose right marks are known.

use std::path::Path;

use serde::Deserialize;

use crate::model::{Model, Settings};
use crate::rules::Answer;
use crate::run::{Judged, Purse, TOO_MANY_FAILURES, TOO_MANY_UNKNOWN, judge};
use crate::set::{CheckedSet, in_git};

/// An answer whose right mark is known.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KnownAnswer {
    /// The question's ID.
    pub question: String,
    /// The answer.
    pub answer: Answer,
    /// Whether it is right.
    pub right: bool,
}

/// Reads known answers, and checks that each is for a question in the set. Only a practice set's may
/// be inside a Git repository.
pub fn read_answers(path: &Path, set: &CheckedSet) -> Result<Vec<KnownAnswer>, String> {
    if !set.set.practice && in_git(path)? {
        return Err("these answers are inside a Git repository; keep them outside".to_owned());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
    let known: Vec<KnownAnswer> = serde_json::from_slice(&bytes)
        .map_err(|e| format!("the answers aren't in the format: line {}", e.line()))?;
    for (i, one) in known.iter().enumerate() {
        if !set.set.questions.iter().any(|q| q.id == one.question) {
            return Err(format!("answer {} is for no question in the set", i + 1));
        }
    }
    Ok(known)
}

/// What a trial found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trial {
    lines: Vec<String>,
    agreed: usize,
    of: usize,
    cost_usd: f64,
    unknown_costs: usize,
    unknown_usd: f64,
    /// Whether a call cost more than it should be able to.
    overspent: bool,
}

/// Has each answer marked once, one after the other, until the money runs out or too many calls
/// fail.
pub fn try_out(
    set: &CheckedSet,
    known: &[KnownAnswer],
    settings: &Settings,
    purse: &mut Purse,
    model: &dyn Model,
) -> Trial {
    let mut trial = Trial {
        of: known.len(),
        ..Trial::default()
    };
    // Set once a call cost more than it can.
    let mut passed = None;
    let mut failures = 0;
    for (i, one) in known.iter().enumerate() {
        let Some(question) = set.set.questions.iter().find(|q| q.id == one.question) else {
            continue;
        };
        let judged = judge(question, &one.answer, &[], |request, read| {
            let most_usd = model.most_usd(settings, request, None);
            let stop = passed.is_some() || trial.unknown_costs >= TOO_MANY_UNKNOWN;
            if stop || !purse.take(most_usd) {
                return Ok(None);
            }
            let result = model.call(settings, request, None);
            let cost = match &result {
                Ok(reply) => reply.cost_usd,
                Err(failed) => failed.cost_usd,
            };
            passed = purse.settle(most_usd, cost).err();
            trial.cost_usd += cost.unwrap_or(0.0);
            if cost.is_none() {
                trial.unknown_costs += 1;
                trial.unknown_usd += most_usd;
            }
            match result {
                Ok(reply) => Ok(Some(read(&reply.value))),
                Err(failed) => Err(failed.message),
            }
        });
        let name = format!("{} answer {}", question.id, i + 1);
        let mark = match judged {
            Ok(Judged::ByProgram(mark) | Judged::ByMarker(mark)) => mark,
            Ok(Judged::NoMoney) if passed.is_some() => break,
            Ok(Judged::NoMoney) if trial.unknown_costs >= TOO_MANY_UNKNOWN => {
                trial.lines.push(format!(
                    "Stopped: Claude Code didn't say all that {TOO_MANY_UNKNOWN} calls cost"
                ));
                break;
            }
            Ok(Judged::NoMoney) => {
                trial
                    .lines
                    .push(format!("{name}: stopped at the money limit"));
                break;
            }
            Err(message) => {
                trial.lines.push(format!("{name}: not marked, {message}"));
                failures += 1;
                if failures >= TOO_MANY_FAILURES {
                    trial
                        .lines
                        .push("Stopped: too many calls failed".to_owned());
                    break;
                }
                continue;
            }
        };
        let agrees = mark.right() == one.right;
        trial.agreed += usize::from(agrees);
        trial.lines.push(format!(
            "{name}: marked {}, {}",
            if mark.right() { "right" } else { "wrong" },
            if agrees {
                "as it should be"
            } else {
                "NOT AS IT SHOULD BE"
            }
        ));
    }
    trial.overspent = passed.is_some();
    trial.lines.extend(passed);
    trial
}

impl Trial {
    /// Whether every answer got the mark it should have, and no call cost too much.
    pub fn all_as_they_should_be(&self) -> bool {
        self.agreed == self.of && !self.overspent
    }

    /// The trial as text.
    pub fn text(&self) -> String {
        let unknown = match self.unknown_costs {
            0 => String::new(),
            n => format!(
                ", and {n} calls whose cost isn't known (count them as ${:.2})",
                self.unknown_usd
            ),
        };
        format!(
            "{}\n{} of {} as they should be. Cost: ${:.2}{unknown}\n",
            self.lines.join("\n"),
            self.agreed,
            self.of,
            self.cost_usd
        )
    }
}
