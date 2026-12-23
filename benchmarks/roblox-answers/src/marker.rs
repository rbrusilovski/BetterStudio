//! Tries the marker on answers whose right marks are known.

use std::path::Path;

use serde::Deserialize;

use crate::model::{Model, Settings};
use crate::rules::Answer;
use crate::run::{Judged, Purse, judge};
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
}

/// Has each answer marked once, one after the other, until the money runs out.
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
    for (i, one) in known.iter().enumerate() {
        let Some(question) = set.set.questions.iter().find(|q| q.id == one.question) else {
            continue;
        };
        let judged = judge(question, &one.answer, &[], |request, read| {
            if !purse.take() {
                return Ok(None);
            }
            let result = model.call(settings, request, None);
            let cost = match &result {
                Ok(reply) => reply.cost_usd,
                Err(failed) => failed.cost_usd,
            };
            purse.settle(cost);
            trial.cost_usd += cost.unwrap_or(0.0);
            trial.unknown_costs += usize::from(cost.is_none());
            match result {
                Ok(reply) => Ok(Some(read(&reply.value))),
                Err(failed) => Err(failed.message),
            }
        });
        let name = format!("{} answer {}", question.id, i + 1);
        let mark = match judged {
            Ok(Judged::ByProgram(mark) | Judged::ByMarker(mark)) => mark,
            Ok(Judged::NoMoney) => {
                trial
                    .lines
                    .push(format!("{name}: stopped at the money limit"));
                break;
            }
            Err(message) => {
                trial.lines.push(format!("{name}: not marked, {message}"));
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
    trial
}

impl Trial {
    /// Whether every answer got the mark it should have.
    pub fn all_as_they_should_be(&self) -> bool {
        self.agreed == self.of
    }

    /// The trial as text.
    pub fn text(&self) -> String {
        let unknown = match self.unknown_costs {
            0 => String::new(),
            n => format!(", and {n} calls whose cost isn't known"),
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
