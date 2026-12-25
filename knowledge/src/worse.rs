//! Whether an update would make answers worse (roadmap 2G, check 3). Then it is never used, and no
//! option changes that.
//!
//! The rule was fixed before any update was judged by it. This BetterStudio asks the copy in use and
//! the one that waits the same questions, without a model or the internet, and compares which names
//! and pages they have. The update is worse when any of these is true:
//!
//! - more than [`MOST_QUESTIONS`] practice questions fewer get their right page, or rightly nothing
//! - one of our findings or listed disagreements no longer comes up when somebody asks about it
//! - more than [`MOST_GONE`] percent of the names, or of the pages, are gone. A page that lost more
//!   than half of its text counts as gone: its path and title are still found, and the questions
//!   look at nothing else
//! - more than [`MOST_EXACT`] of a fixed set of exact lookups and uses in right scripts get worse: a
//!   name isn't found any more, also where a class inherits it, nothing says its type, tags or
//!   security any more, or the script check calls a right use wrong or outdated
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
use crate::exact::Exact;
use crate::lookup::Reference;
use crate::search::{Findings, Fits, Question};
use crate::sources::RightLosses;
use crate::store::Snapshot;

/// How many questions fewer may be answered rightly.
pub const MOST_QUESTIONS: usize = 2;
/// How many of a hundred names, or pages, may be gone.
pub const MOST_GONE: usize = 2;
/// How many exact lookups and uses in scripts may get worse.
pub const MOST_EXACT: usize = 2;
/// How many names, pages or exact lookups a refusal names. `betterstudio knowledge changes --all` has all of them.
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
    /// Those that are gone or lost more than half of their text, without the ones that are right to.
    pub pages_lost: Vec<String>,
    /// Exact names that are found and uses in our scripts that are right, without those that are
    /// right to be lost.
    pub exact: Count,
    /// Each of those that got worse, with how.
    pub exact_lost: Vec<String>,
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
    let exact_lost = (old.exact).worse_in(&new.exact, |of| right.names.contains(of));
    let exact = Count {
        before: old.exact.right(),
        // The update can know a use that the copy in use took for none of Roblox's, and call it wrong.
        after: old.exact.right().saturating_sub(exact_lost.len()),
        of: old.exact.asked(),
    };
    let mut judged = Judged {
        names: changes.names,
        names_lost: without(&changes.names_gone, |name| right.names.contains(name)),
        pages: changes.pages,
        pages_lost: without(
            &[&*changes.pages_gone, &changes.pages_cut].concat(),
            |page| right.pages.contains(page),
        ),
        exact,
        exact_lost,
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
    exact: Exact,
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
            exact: Exact::of(&reference)?,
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
    /// some of the names, pages and exact lookups. `None` when it isn't worse.
    pub fn refusal(&self) -> Option<String> {
        let with_lost = |(says, lost): (String, Lost<'_>)| {
            let (lost, most): (Vec<String>, usize) = match lost {
                // Those are few.
                Lost::Ours(lost) => (lost.to_vec(), lost.len()),
                Lost::Exact(lost) => (lost.to_vec(), MOST_NAMED),
                Lost::Theirs(lost) => (lost.iter().map(|of| plain(of)).collect(), MOST_NAMED),
            };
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

    fn broken(&self) -> Vec<(String, Lost<'_>)> {
        let mut broken = Vec::new();
        // Each by itself: a copy with fewer pages finds nothing more often, and that must not make
        // up for the pages.
        let fewer = self.right_page.fewer() + self.right_nothing.fewer();
        if fewer > MOST_QUESTIONS {
            let lost = self.questions_lost.len();
            let others = if lost > fewer {
                format!(" ({lost} aren't right any more, but others are now)")
            } else {
                String::new()
            };
            let says = format!(
                "{fewer} practice questions fewer get their right page, or rightly nothing, and at \
                 most {MOST_QUESTIONS} may{others}"
            );
            broken.push((says, Lost::Ours(&self.questions_lost)));
        }
        if !self.ours_lost.is_empty() {
            let says = format!(
                "{} of BetterStudio's findings and listed disagreements no longer come up when \
                 asked about",
                self.ours_lost.len()
            );
            broken.push((says, Lost::Ours(&self.ours_lost)));
        }
        let too_many = |lost: &[String], of: usize| lost.len() * 100 > of * MOST_GONE;
        if too_many(&self.names_lost, self.names) {
            let says = format!(
                "{} of {} names are gone, and at most {MOST_GONE}% may be",
                self.names_lost.len(),
                self.names
            );
            broken.push((says, Lost::Theirs(&self.names_lost)));
        }
        if too_many(&self.pages_lost, self.pages) {
            let says = format!(
                "{} of {} pages are gone or lost more than half of their text, and at most \
                 {MOST_GONE}% may be",
                self.pages_lost.len(),
                self.pages
            );
            broken.push((says, Lost::Theirs(&self.pages_lost)));
        }
        if self.exact_lost.len() > MOST_EXACT {
            let says = format!(
                "{} exact lookups and uses in right scripts get worse, and at most {MOST_EXACT} may",
                self.exact_lost.len()
            );
            broken.push((says, Lost::Exact(&self.exact_lost)));
        }
        broken
    }
}

/// What an update lost, by whose words it is in.
enum Lost<'a> {
    Ours(&'a [String]),
    /// In our words too, but they can be many.
    Exact(&'a [String]),
    /// Names with their kinds, or ids of pages: other people's text.
    Theirs(&'a [String]),
}

/// `lost`, a name or a page's id, for a sentence of ours. Whatever isn't usual in one is a `?`. Without
/// a blank or a quote it can't end its own quoting, and nothing in it reads like a line of ours,
/// wherever a terminal breaks the sentence.
fn plain(lost: &str) -> String {
    let safe = |text: &str| -> String {
        let usual = |c: char| c.is_ascii_alphanumeric() || "_.:-/".contains(c);
        let letters = text.chars();
        letters.map(|c| if usual(c) { c } else { '?' }).collect()
    };
    // BetterStudio puts a name's kind behind it. A page's id has none.
    match lost.rsplit_once(" (") {
        Some((name, kind)) if is_kind(kind) => format!("{} ({kind}", safe(name)),
        _ => safe(lost),
    }
}

/// Whether `text` is the rest of a kind in brackets, which is one word.
fn is_kind(text: &str) -> bool {
    let word = text.strip_suffix(')');
    word.is_some_and(|word| word.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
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
        let cases: [(&str, Option<&str>, Lose); 14] = [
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
            ("two lookups", None, |of| of.exact_lost = lost(2)),
            ("three lookups", Some("3 exact lookups"), |of| {
                of.exact_lost = lost(3);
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
            exact_lost: lost("exact"),
            right_page: Count {
                before: 12,
                after: 0,
                of: 12,
            },
            ..same()
        };
        assert_eq!(judged.reasons().len(), 5);
        let refusal = judged.refusal().unwrap();
        for named in [
            "`question11`",
            "`ours11`",
            "`name9` and 2 more",
            "`page9`",
            "`exact9` and 2 more",
        ] {
            assert!(refusal.contains(named), "{named}: {refusal}");
        }
        assert!(!refusal.contains("`name10`"), "{refusal}");
    }
}
