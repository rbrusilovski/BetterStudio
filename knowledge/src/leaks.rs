//! Looks for text copied from the snapshot in files, commits, a pull request, test output or an
//! evidence store (decision 0016: the repository is public, so a leak can't be taken back).
//!
//! It finds two things:
//!
//! - **Copied text:** [`RUN`] words in a row that are also in a fetched file. Case, punctuation,
//!   line breaks and comment marks don't matter.
//! - **Engine data** (row 3b): a function's name followed by its parameters and their types, or a
//!   member's full name followed by its type or security, in most ways of writing them down.
//!
//! What it can't find: reworded text, shorter quotes, anything compressed or in a picture, and a
//! single fact written as a sentence. It says how many files it couldn't look inside.
//!
//! A finding names the place and the record it matches, and never shows the text.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::error::{Error, ErrorKind, Result};
use crate::store::Snapshot;

/// How many words in a row make a copy.
pub const RUN: usize = 12;

/// How many different words, numbers aside, a run needs. Fewer is a table of numbers or a line of
/// code that anyone would write the same way.
const DIFFERENT_WORDS: usize = 7;

/// The words around engine data in YAML, JSON and code. They are skipped, so a fact is found
/// however it is laid out.
const FIELD_WORDS: [&str; 24] = [
    "name",
    "type",
    "types",
    "value",
    "default",
    "summary",
    "description",
    "parameters",
    "params",
    "returns",
    "return",
    "security",
    "read",
    "write",
    "tags",
    "property",
    "method",
    "function",
    "event",
    "callback",
    "none",
    "null",
    "true",
    "false",
];

/// Where and what was found. Never the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// The first line of it, from 1.
    pub line: usize,
    /// The last line of it.
    pub last_line: usize,
    /// The record or symbol it matches.
    pub matches: String,
    /// Whether it is row 3b, which may never be public. Otherwise it is copied text.
    pub engine_data: bool,
}

/// Everything in a snapshot that must not turn up elsewhere.
pub struct Index {
    /// Hashes of every run of [`RUN`] words, sorted, with the record each is from.
    runs: Vec<(u64, u32)>,
    /// Hashes of engine facts, sorted, with the symbol each is about.
    facts: Vec<(u64, u32)>,
    /// How many words each kind of fact has.
    fact_lengths: Vec<usize>,
    ids: Vec<String>,
}

pub(crate) fn hash(value: impl Hash) -> u64 {
    // Fixed keys: only this process compares these.
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// One word: its hash, its line and whether it has a letter in it.
#[derive(Clone, Copy)]
struct Word {
    hash: u64,
    line: usize,
    letters: bool,
}

/// Each word of a text. Escapes such as `\n` and `\"` in JSON count as white space.
struct Words {
    /// Every word.
    all: Vec<Word>,
    /// The same without [`FIELD_WORDS`].
    plain: Vec<Word>,
}

fn words(text: &str) -> Words {
    let fields: HashSet<u64> = FIELD_WORDS.iter().map(|word| hash(*word)).collect();
    let mut all = Vec::new();
    let mut word = String::new();
    let mut line = 1;
    let mut chars = text.chars().peekable();
    loop {
        let c = chars.next();
        match c {
            Some(c) if c.is_alphanumeric() || c == '_' => {
                word.extend(c.to_lowercase());
                continue;
            }
            _ => {}
        }
        if !word.is_empty() {
            all.push(Word {
                hash: hash(word.as_str()),
                line,
                letters: word.contains(char::is_alphabetic),
            });
            word.clear();
        }
        match c {
            None => break,
            Some('\n') => line += 1,
            Some('\\') => match chars.peek() {
                Some('n' | 'r' | 't') => {
                    chars.next();
                }
                Some('u') => {
                    chars.next();
                    for _ in 0..4 {
                        chars.next_if(char::is_ascii_hexdigit);
                    }
                }
                _ => {}
            },
            Some(_) => {}
        }
    }
    let plain = all
        .iter()
        .copied()
        .filter(|word| !fields.contains(&word.hash))
        .collect();
    Words { all, plain }
}

fn run_hash(run: &[Word]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for word in run {
        word.hash.hash(&mut hasher);
    }
    hasher.finish()
}

/// Whether a run has enough different words to be somebody's.
fn is_telling(run: &[Word]) -> bool {
    let different: HashSet<u64> = run
        .iter()
        .filter(|word| word.letters)
        .map(|word| word.hash)
        .collect();
    different.len() >= DIFFERENT_WORDS
}

fn find(list: &[(u64, u32)], wanted: u64) -> Option<u32> {
    let at = list.partition_point(|(hash, _)| *hash < wanted);
    list.get(at)
        .filter(|(hash, _)| *hash == wanted)
        .map(|(_, id)| *id)
}

impl Index {
    /// Reads the whole snapshot.
    pub fn new(snapshot: &Snapshot) -> Result<Self> {
        let mut index = Index {
            runs: Vec::new(),
            facts: Vec::new(),
            fact_lengths: Vec::new(),
            ids: Vec::new(),
        };
        index.read(snapshot).map_err(|err| {
            Error::new(
                ErrorKind::Damaged,
                format!("the knowledge snapshot can't be read: {err}"),
            )
        })?;
        if index.runs.is_empty() {
            return Err(Error::new(
                ErrorKind::Damaged,
                "the knowledge snapshot is empty",
            ));
        }
        for list in [&mut index.runs, &mut index.facts] {
            list.sort_unstable();
            list.dedup_by_key(|(hash, _)| *hash);
        }
        index.fact_lengths.sort_unstable();
        index.fact_lengths.dedup();
        Ok(index)
    }

    fn read(&mut self, snapshot: &Snapshot) -> rusqlite::Result<()> {
        let mut texts = snapshot.db().prepare(
            "SELECT id, coalesce(front_matter, '') || char(10) || text FROM record
             UNION ALL SELECT id, coalesce(summary, '') FROM symbol
             UNION ALL SELECT id, coalesce(description, '') FROM symbol
             UNION ALL SELECT id, coalesce(deprecation_message, '') FROM symbol
             UNION ALL SELECT id, parameter_text FROM symbol WHERE parameter_text <> '[]'
             UNION ALL SELECT id, return_text FROM symbol WHERE return_text <> '[]'",
        )?;
        let mut rows = texts.query([])?;
        while let Some(row) = rows.next()? {
            let id = self.id(row.get(0)?);
            let words = words(row.get_ref(1)?.as_str()?);
            for run in words.all.windows(RUN).filter(|run| is_telling(run)) {
                self.runs.push((run_hash(run), id));
            }
        }
        let mut facts = snapshot.db().prepare(
            "SELECT s.id, s.kind, s.name, o.name, d.field, d.value
             FROM engine_data d JOIN symbol s ON s.id = d.symbol
             JOIN symbol o ON o.record = s.record AND o.position = 0",
        )?;
        let mut rows = facts.query([])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let (kind, name, owner): (String, String, String) =
                (row.get(1)?, row.get(2)?, row.get(3)?);
            let (field, value): (String, String) = (row.get(4)?, row.get(5)?);
            let value: serde_json::Value = serde_json::from_str(&value).unwrap_or_default();
            let facts = facts_of(&kind, &name, &owner, &field, &value);
            if facts.is_empty() {
                continue;
            }
            let id = self.id(id);
            for (fact, at_least) in facts {
                let found = words(&fact).plain;
                if found.len() >= at_least {
                    // Long signatures count from their first few words.
                    let start = &found[..found.len().min(MAX_FACT)];
                    self.facts.push((run_hash(start), id));
                    if !self.fact_lengths.contains(&start.len()) {
                        self.fact_lengths.push(start.len());
                    }
                }
            }
        }
        Ok(())
    }

    fn id(&mut self, id: String) -> u32 {
        if self.ids.last() != Some(&id) {
            self.ids.push(id);
        }
        u32::try_from(self.ids.len() - 1).expect("far fewer records than that")
    }

    /// Whether the snapshot still has row 3b to compare with.
    pub fn knows_engine_data(&self) -> bool {
        !self.facts.is_empty()
    }

    /// Looks through one text.
    pub fn scan(&self, text: &str) -> Vec<Finding> {
        let words = words(text);
        let mut found = Vec::new();
        self.scan_for(&words.all, RUN, &self.runs, false, &mut found);
        for length in &self.fact_lengths {
            self.scan_for(&words.plain, *length, &self.facts, true, &mut found);
        }
        self.scan_entries(text, &mut found);
        found.sort_by_key(|finding| (finding.line, finding.last_line, finding.engine_data));
        found
    }

    /// Finds facts whose name and value are fields on lines of their own, with other fields such as
    /// a summary between them, as in the reference files themselves.
    fn scan_entries(&self, text: &str, found: &mut Vec<Finding>) {
        let (mut owner, mut name) = ("", "");
        for (at, line) in text.lines().enumerate() {
            let line = line.trim_start_matches(|c: char| !c.is_alphanumeric());
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            match key.trim_matches(['"', '\'', ' ']) {
                "name" => {
                    name = value;
                    if owner.is_empty() {
                        owner = value;
                    }
                }
                "type" | "value" | "security" | "read" | "write" => {
                    let written = [format!("{name} {value}"), format!("{owner} {name} {value}")];
                    let id = written.iter().find_map(|fact| {
                        let fact = words(fact).plain;
                        (fact.len() >= 3)
                            .then(|| find(&self.facts, run_hash(&fact)))
                            .flatten()
                    });
                    let line = at + 1;
                    let known =
                        |f: &Finding| f.engine_data && f.line <= line && line <= f.last_line;
                    if let Some(id) = id
                        && !found.iter().any(known)
                    {
                        found.push(Finding {
                            line,
                            last_line: line,
                            matches: self.ids[id as usize].clone(),
                            engine_data: true,
                        });
                    }
                }
                _ => {}
            }
        }
    }

    fn scan_for(
        &self,
        words: &[Word],
        length: usize,
        list: &[(u64, u32)],
        engine_data: bool,
        found: &mut Vec<Finding>,
    ) {
        // The end of the last finding, so one long copy is one finding.
        let mut open: Option<usize> = None;
        for (at, run) in words.windows(length).enumerate() {
            let Some(id) = find(list, run_hash(run)) else {
                continue;
            };
            let last_line = run[length - 1].line;
            if open.is_some_and(|end| at <= end)
                && let Some(finding) = found.last_mut()
            {
                finding.last_line = last_line;
            } else {
                found.push(Finding {
                    line: run[0].line,
                    last_line,
                    matches: self.ids[id as usize].clone(),
                    engine_data,
                });
            }
            open = Some(at + length);
        }
    }
}

/// The most words of a signature that are compared.
const MAX_FACT: usize = 6;

/// The ways one row 3b field could be written down, each with how many words it needs to be
/// telling. Shorter ones would match ordinary code.
fn facts_of(
    kind: &str,
    name: &str,
    owner: &str,
    field: &str,
    value: &serde_json::Value,
) -> Vec<(String, usize)> {
    let text = |value: &serde_json::Value, key: &str| {
        value
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string()
    };
    // `Part.Shape` and `Part:Resize` are written with their class already; an enum's items aren't.
    let member = name.rsplit(['.', ':']).next().unwrap_or(name);
    let full = if kind == "enum_item" {
        format!("{owner} {name}")
    } else {
        name.to_string()
    };
    match field {
        "parameters" => {
            let list: Vec<String> = value
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| format!("{} {}", text(p, "name"), text(p, "type")))
                .collect();
            vec![(format!("{member} {}", list.join(" ")), 5)]
        }
        // `Workshop.Lathe` being a `Lathe` tells nobody anything.
        "type" if value.as_str() != Some(member) => {
            vec![(format!("{full} {}", value.as_str().unwrap_or_default()), 3)]
        }
        "security" => {
            let levels = match value.as_str() {
                Some(level) => vec![level.to_string()],
                None => vec![text(value, "read"), text(value, "write")],
            };
            levels
                .into_iter()
                .filter(|level| level != "None")
                .map(|level| (format!("{full} {level}"), 3))
                .collect()
        }
        "value" => vec![(format!("{full} {}", value.as_str().unwrap_or_default()), 3)],
        "inherits" => value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|parent| parent.as_str())
            .map(|parent| (format!("{owner} inherits {parent}"), 3))
            .collect(),
        _ => Vec::new(),
    }
}
