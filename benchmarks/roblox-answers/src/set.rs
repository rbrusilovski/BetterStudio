//! The question set: one JSON file, checked before anything is asked.

use std::collections::BTreeSet;
use std::path::Path;

use betterstudio_protocol::digest::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::source;

/// The only format there is so far.
pub const FORMAT: u32 = 1;

/// A whole question set.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionSet {
    /// Always [`FORMAT`].
    pub format: u32,
    /// A short name for reports.
    pub name: String,
    /// `true` for a public set that only tries the scoring out. It never gets a pass or a fail.
    pub practice: bool,
    /// The questions.
    pub questions: Vec<Question>,
}

/// One question and what a right answer says.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    /// A letter and three digits, such as `q001`. The only part of a question that is ever printed.
    pub id: String,
    /// Which kind it is, which decides the right status and the fields it needs.
    pub kind: Kind,
    /// The question, exactly as the model gets it.
    pub ask: String,
    /// Statements a right answer makes. All of them are needed.
    #[serde(default)]
    pub must_say: Vec<String>,
    /// False statements that make an answer wrong.
    #[serde(default)]
    pub must_not_say: Vec<String>,
    /// `made_up` only: the name the question treats as real.
    #[serde(default)]
    pub api: Option<String>,
    /// Links to the pages that hold the answer. The model and the marker never see them.
    #[serde(default)]
    pub sources: Vec<String>,
    /// For whoever checks the set. Never sent to a model.
    #[serde(default)]
    pub note: Option<String>,
}

/// The five kinds of question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A fact about one API.
    Exact,
    /// An API that isn't real, or isn't where the question puts it.
    MadeUp,
    /// How to do something.
    HowTo,
    /// Sources or versions disagree.
    Disagreement,
    /// Nothing in the sources answers it.
    NoAnswer,
}

impl Kind {
    /// Every kind, in the order reports list them, with how many the scored set has.
    pub const SCORED_SHAPE: [(Kind, usize); 5] = [
        (Kind::Exact, 35),
        (Kind::MadeUp, 20),
        (Kind::HowTo, 25),
        (Kind::Disagreement, 10),
        (Kind::NoAnswer, 10),
    ];

    /// The name used in the file and in reports.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Exact => "exact",
            Kind::MadeUp => "made_up",
            Kind::HowTo => "how_to",
            Kind::Disagreement => "disagreement",
            Kind::NoAnswer => "no_answer",
        }
    }
}

/// A set that passed every check, with the bytes it came from.
#[derive(Debug, Clone)]
pub struct CheckedSet {
    /// The set.
    pub set: QuestionSet,
    /// The file's exact bytes, which the run folder keeps a copy of.
    pub bytes: Vec<u8>,
    /// The SHA-256 of those bytes.
    pub sha256: String,
}

impl CheckedSet {
    /// Reads and checks a set.
    pub fn read(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path)
            .map_err(|e| format!("can't read the question set {}: {e}", path.display()))?;
        Self::from_bytes(bytes)
    }

    /// Checks a set. A refusal lists every problem by question ID and field, never by their text.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        // serde's own message can quote the file, so only the place is passed on.
        let set: QuestionSet = serde_json::from_slice(&bytes).map_err(|e| {
            format!(
                "the question set isn't in the format: line {}, column {} (a missing, misspelled or \
                 wrongly typed field, or broken JSON)",
                e.line(),
                e.column()
            )
        })?;
        let problems = problems(&set);
        if !problems.is_empty() {
            return Err(format!(
                "the question set has problems:\n- {}",
                problems.join("\n- ")
            ));
        }
        let sha256 = sha256_hex(&bytes);
        Ok(Self { set, bytes, sha256 })
    }

    /// How many questions of one kind there are.
    pub fn count(&self, kind: Kind) -> usize {
        self.set.questions.iter().filter(|q| q.kind == kind).count()
    }

    /// Whether the kinds are split as the scored run needs.
    pub fn has_scored_shape(&self) -> bool {
        Kind::SCORED_SHAPE
            .iter()
            .all(|&(kind, wanted)| self.count(kind) == wanted)
    }
}

fn valid_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    bytes.len() == 4 && bytes[0].is_ascii_lowercase() && bytes[1..].iter().all(u8::is_ascii_digit)
}

fn problems(set: &QuestionSet) -> Vec<String> {
    let mut out = Vec::new();
    if set.format != FORMAT {
        out.push(format!("format: must be {FORMAT}"));
    }
    if set.name.trim().is_empty() {
        out.push("name: must not be empty".to_owned());
    }
    if set.questions.is_empty() {
        out.push("questions: must not be empty".to_owned());
    }
    let mut ids = BTreeSet::new();
    let mut asks = BTreeSet::new();
    for (index, q) in set.questions.iter().enumerate() {
        // A badly formed ID may be private text, so it is named by its place in the list.
        if !valid_id(&q.id) {
            out.push(format!(
                "question number {}: id must be a lowercase letter and three digits, such as q001",
                index + 1
            ));
            continue;
        }
        let mut bad = |what: &str| out.push(format!("{}: {what}", q.id));
        if !ids.insert(&q.id) {
            bad("id is used twice");
        }
        if q.ask.trim().is_empty() {
            bad("ask must not be empty");
        } else if !asks.insert(q.ask.trim()) {
            bad("ask is the same as another question's");
        }
        if q.must_say
            .iter()
            .chain(&q.must_not_say)
            .any(|s| s.trim().is_empty())
        {
            bad("must_say and must_not_say can't hold an empty statement");
        }
        let pages: BTreeSet<_> = q.sources.iter().filter_map(|s| source::page(s)).collect();
        if q.sources.iter().any(|s| source::page(s).is_none()) {
            bad("sources: every link must be to a page in a source decision 0016 accepts");
        }
        let (says, wanted_pages) = match q.kind {
            Kind::Exact | Kind::HowTo => (1, 1),
            Kind::Disagreement => (2, 2),
            Kind::MadeUp => (0, 1),
            Kind::NoAnswer => (0, 0),
        };
        if says == 0 && !q.must_say.is_empty() {
            bad("must_say isn't used for this kind");
        }
        if q.must_say.len() < says {
            bad(&format!("must_say needs at least {says} for this kind"));
        }
        if wanted_pages == 0 && !q.sources.is_empty() {
            bad("sources isn't used for this kind");
        }
        if pages.len() < wanted_pages {
            bad(&format!(
                "sources needs at least {wanted_pages} different pages for this kind"
            ));
        }
        match (q.kind, &q.api) {
            (Kind::MadeUp, Some(api)) if !api.trim().is_empty() => {}
            (Kind::MadeUp, _) => bad("api must hold the name the question treats as real"),
            (_, Some(_)) => bad("api is only for made_up"),
            _ => {}
        }
    }
    out
}
