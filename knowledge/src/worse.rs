//! Whether an update would make answers worse (roadmap 2G, check 3). Then it is never used, and no
//! option changes that.
//!
//! The rule was fixed before any update was judged by it. This BetterStudio asks the copy in use and
//! the one that waits the same questions, without a model or the internet, and compares which names
//! and pages they have. The update is worse when any of these is true:
//!
//! - more than [`MOST_QUESTIONS`] practice questions fewer get their right page, or rightly nothing
//! - one of our findings or listed disagreements no longer comes up when somebody asks about it
//! - more than [`MOST_GONE`] percent of the names, or of the pages, are gone
//!
//! What a source was right to remove doesn't count once a person has written it beside the pins, in
//! `sources.json`.
//!
//! It can't see that a source now says something wrong. [`crate::compare`] shows what changed, and a
//! person looks.

use std::path::Path;

use serde::Deserialize;

use crate::compare::Changes;
use crate::error::Result;
use crate::lookup::Reference;
use crate::search::{Findings, Fits, Question};
use crate::sources::RightLosses;
use crate::store::Snapshot;

/// How many questions fewer may be answered rightly.
pub const MOST_QUESTIONS: usize = 2;
/// How many of a hundred names, or pages, may be gone.
pub const MOST_GONE: usize = 2;
/// How many names or pages a refusal names. `betterstudio knowledge changes --all` has all of them.
const MOST_NAMED: usize = 10;

/// The practice questions of the search. Never the scored ones: those aren't in the repository.
const QUESTIONS: &str = include_str!("../tests/practice-questions.json");

/// Each question, and what its right pages have in their id or title. Nothing when no page has the
/// answer.
type Asked = (String, Vec<String>);

#[derive(Deserialize)]
struct Practice {
    tuned: Vec<Asked>,
    fresh: Vec<Asked>,
    guides: Vec<Asked>,
}

/// How many are right in each copy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Count {
    /// In the copy in use.
    pub before: usize,
    /// In the update.
    pub after: usize,
    /// Of how many.
    pub of: usize,
}

impl Count {
    fn add(&mut self, before: bool, after: bool) {
        self.of += 1;
        self.before += usize::from(before);
        self.after += usize::from(after);
    }

    fn fewer(self) -> usize {
        self.before.saturating_sub(self.after)
    }
}

/// What the comparison found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Judged {
    /// Questions that get their right page.
    pub right_page: Count,
    /// Questions that no page answers, and that get "nothing found".
    pub right_nothing: Count,
    /// Every question that only the copy in use gets right.
    pub questions_lost: Vec<String>,
    /// Our findings and listed disagreements that come up.
    pub ours: Count,
    /// What those are about that come up only in the copy in use.
    pub ours_lost: Vec<String>,
    /// How many names the copy in use has.
    pub names: usize,
    /// Those that are gone, without the ones that are right to be.
    pub names_lost: Vec<String>,
    /// How many pages the copy in use has.
    pub pages: usize,
    /// Those that are gone, without the ones that are right to be.
    pub pages_lost: Vec<String>,
}

/// Judges `new` by `old`, the copy in use. Both must have been checked for damage, and `changes` is
/// what [`crate::compare::compare`] found between them.
pub fn judge(
    old: &Snapshot,
    new: &Snapshot,
    changes: &Changes,
    right: &RightLosses,
) -> Result<Judged> {
    let practice: Practice = serde_json::from_str(QUESTIONS).expect("a test reads this file too");
    let questions = [practice.tuned, practice.fresh, practice.guides].concat();
    let findings = Findings::ours();
    // At the same time, because each takes a few seconds.
    let ask = |copy: &Path| Answers::of(copy, &questions, &findings);
    let (old, new) = std::thread::scope(|scope| {
        let (old, new) = (old.folder(), new.folder());
        let old = scope.spawn(|| ask(old));
        let new = ask(new);
        (old.join().expect("it doesn't panic"), new)
    });
    let (old, new) = (old?, new?);
    let mut judged = Judged {
        names: changes.names,
        names_lost: without(&changes.names_gone, |name| right.names.contains(name)),
        pages: changes.pages,
        pages_lost: without(&changes.pages_gone, |page| right.pages.contains(page)),
        ..Judged::default()
    };
    let both = old.questions.into_iter().zip(new.questions);
    for ((question, wanted), (before, after)) in questions.iter().zip(both) {
        let count = if wanted.is_empty() {
            &mut judged.right_nothing
        } else {
            &mut judged.right_page
        };
        count.add(before, after);
        if before && !after {
            judged.questions_lost.push(question.clone());
        }
    }
    for ((about, before), (_, after)) in old.ours.into_iter().zip(new.ours) {
        judged.ours.add(before, after);
        if before && !after {
            judged.ours_lost.push(about);
        }
    }
    Ok(judged)
}

/// What one copy answers.
struct Answers {
    /// Whether each question is answered rightly.
    questions: Vec<bool>,
    /// Whether each of our findings and disagreements comes up, by what it is about.
    ours: Vec<(String, bool)>,
}

impl Answers {
    fn of(copy: &Path, questions: &[Asked], findings: &Findings) -> Result<Self> {
        let reference = Reference::to_compare(copy)?;
        let right = questions
            .iter()
            .map(|(question, wanted)| is_right(&reference, question, wanted, findings));
        Ok(Self {
            questions: right.collect::<Result<_>>()?,
            ours: reference.brought_up(findings)?,
        })
    }
}

fn without(all: &[String], is_right: impl Fn(&String) -> bool) -> Vec<String> {
    let lost = all.iter().filter(|lost| !is_right(lost));
    lost.cloned().collect()
}

/// Whether `question` gets one of the pages that are `wanted`, or nothing when none is.
fn is_right(
    reference: &Reference,
    question: &str,
    wanted: &[String],
    findings: &Findings,
) -> Result<bool> {
    let question = Question {
        question: question.into(),
        ..Question::default()
    };
    let answer = reference.search(&question, findings)?;
    if wanted.is_empty() {
        return Ok(answer.status == Fits::NothingFound);
    }
    Ok(answer.passages.iter().any(|passage| {
        let at = format!("{} {}", passage.source, passage.title);
        wanted.iter().any(|part| at.contains(part))
    }))
}

impl Judged {
    /// Each part of the rule that the update breaks, with the numbers. None when it isn't worse.
    pub fn reasons(&self) -> Vec<String> {
        self.broken().into_iter().map(|(says, _)| says).collect()
    }

    /// The same in one sentence, with what was lost: every question, finding and disagreement, and
    /// some of the names and pages. `None` when it isn't worse.
    pub fn refusal(&self) -> Option<String> {
        let with_lost = |(says, lost): (String, &[String])| {
            // Those are few, and in our own words.
            let ours = lost == self.questions_lost || lost == self.ours_lost;
            let most = if ours { lost.len() } else { MOST_NAMED };
            let named: Vec<String> = lost.iter().take(most).map(|of| format!("`{of}`")).collect();
            let more = match lost.len() - named.len() {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            format!("{says}: {}{more}", named.join(", "))
        };
        let reasons: Vec<String> = self.broken().into_iter().map(with_lost).collect();
        (!reasons.is_empty()).then(|| reasons.join("; "))
    }

    fn broken(&self) -> Vec<(String, &[String])> {
        let mut broken: Vec<(String, &[String])> = Vec::new();
        // Each by itself: a copy with fewer pages finds nothing more often, and that must not make
        // up for the pages.
        let fewer = self.right_page.fewer() + self.right_nothing.fewer();
        if fewer > MOST_QUESTIONS {
            let says = format!(
                "{fewer} practice questions fewer get their right page, or rightly nothing, and at \
                 most {MOST_QUESTIONS} may"
            );
            broken.push((says, &self.questions_lost));
        }
        if !self.ours_lost.is_empty() {
            let says = format!(
                "{} of BetterStudio's findings and listed disagreements no longer come up when \
                 asked about",
                self.ours_lost.len()
            );
            broken.push((says, &self.ours_lost));
        }
        for (what, lost, of) in [
            ("names", &self.names_lost, self.names),
            ("pages", &self.pages_lost, self.pages),
        ] {
            if lost.len() * 100 > of * MOST_GONE {
                let gone = lost.len();
                let says =
                    format!("{gone} of {of} {what} are gone, and at most {MOST_GONE}% may be");
                broken.push((says, lost));
            }
        }
        broken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy of 100 names and 100 pages that loses nothing.
    fn same() -> Judged {
        let count = |before, of| Count {
            before,
            after: before,
            of,
        };
        Judged {
            right_page: count(50, 65),
            right_nothing: count(14, 30),
            ours: count(36, 36),
            names: 100,
            pages: 100,
            ..Judged::default()
        }
    }

    /// Check 3's numbers, on both sides of each.
    #[test]
    fn the_rule_is_the_one_that_was_fixed_beforehand() {
        type Lose = fn(&mut Judged);
        fn lost(many: usize) -> Vec<String> {
            (0..many).map(|n| format!("lost {n}")).collect()
        }
        let cases: [(&str, Option<&str>, Lose); 12] = [
            ("nothing", None, |_| {}),
            ("two pages", None, |of| of.right_page.after = 48),
            ("three pages", Some("3 practice"), |of| {
                of.right_page.after = 47;
                of.questions_lost = lost(3);
            }),
            ("one page, two nothings", Some("3 practice"), |of| {
                (of.right_page.after, of.right_nothing.after) = (49, 12);
            }),
            // A copy without its pages rightly finds nothing more often.
            ("three pages for nothings", Some("3 practice"), |of| {
                (of.right_page.after, of.right_nothing.after) = (47, 30);
            }),
            ("five others are right now", None, |of| {
                of.questions_lost = lost(5);
            }),
            ("a finding", Some("1 of BetterStudio's findings"), |of| {
                of.ours_lost = lost(1);
            }),
            ("two names", None, |of| of.names_lost = lost(2)),
            ("three names", Some("3 of 100 names"), |of| {
                of.names_lost = lost(3);
            }),
            ("two names of 99", Some("2 of 99 names"), |of| {
                (of.names, of.names_lost) = (99, lost(2));
            }),
            ("two pages gone", None, |of| of.pages_lost = lost(2)),
            ("three pages gone", Some("3 of 100 pages"), |of| {
                of.pages_lost = lost(3);
            }),
        ];
        for (what, expected, lose) in cases {
            let mut judged = same();
            lose(&mut judged);
            let reasons = judged.reasons();
            assert_eq!(reasons.len(), usize::from(expected.is_some()), "{what}");
            let refusal = judged.refusal();
            assert_eq!(refusal.is_some(), expected.is_some(), "{what}");
            if let (Some(expected), Some(refusal)) = (expected, refusal) {
                assert!(refusal.starts_with(expected), "{what}: {refusal}");
            }
        }
    }

    #[test]
    fn a_refusal_names_all_that_is_ours_and_some_of_the_rest() {
        let lost = |what: &str| (0..12).map(|n| format!("{what}{n}")).collect();
        let judged = Judged {
            questions_lost: lost("question"),
            ours_lost: lost("ours"),
            names_lost: lost("name"),
            pages_lost: lost("page"),
            right_page: Count {
                before: 12,
                after: 0,
                of: 12,
            },
            ..same()
        };
        assert_eq!(judged.reasons().len(), 4);
        let refusal = judged.refusal().unwrap();
        for named in ["`question11`", "`ours11`", "`name9` and 2 more", "`page9`"] {
            assert!(refusal.contains(named), "{named}: {refusal}");
        }
        assert!(!refusal.contains("`name10`"), "{refusal}");
    }
}
