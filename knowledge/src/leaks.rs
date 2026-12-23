//! Looks for text copied from the snapshot in files, commits, a pull request, test output or an
//! evidence store (decision 0016: the repository is public, so a leak can't be taken back).
//!
//! It finds two things:
//!
//! - **Copied text:** [`RUN`] words in a row that are also in a fetched file. Case, punctuation,
//!   line breaks and comment marks don't matter.
//! - **Engine data** (row 3b): a member's full name followed by its parameters, return type, type,
//!   security, tags, capabilities or thread safety, a class followed by its parent, and a table of
//!   one class's members with their types. `knowledge/README.md` lists what this misses.
//!
//! A finding names the place and the record it matches, and never shows the text.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::LazyLock;

use crate::error::{Error, ErrorKind, Result};
use crate::store::Snapshot;

/// How many words in a row make a copy.
pub const RUN: usize = 12;

/// How many different words, numbers aside, a run needs. Fewer is a table of numbers or a line of
/// code that anyone would write the same way.
const DIFFERENT_WORDS: usize = 7;

/// The words around engine data in YAML, JSON, code and sentences. They are skipped, so a fact is found
/// however it is laid out.
const FIELD_WORDS: [&str; 30] = [
    "a",
    "an",
    "the",
    "tag",
    "capability",
    "capabilities",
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

/// What a file's bytes hold, as far as this check can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Contents {
    /// Text, read properly.
    Text(String),
    /// Text in UTF-16, which older Windows programs write.
    Utf16(String),
    /// A picture, an archive or something else whose words can't be read. Whatever can be made of
    /// it is still worth a look, but finding nothing there says nothing.
    Unreadable(String),
}

impl Contents {
    /// Decides by the bytes, never by a file's name.
    pub fn of(bytes: &[u8]) -> Self {
        const PACKED: [&[u8]; 13] = [
            b"\x1f\x8b",         // gzip
            b"PK\x03\x04",       // zip, docx, xlsx
            b"\x28\xb5\x2f\xfd", // zstd, Blender files
            b"\xfd7zXZ",         // xz
            b"7z\xbc\xaf",       // 7z
            b"BZh",              // bzip2
            b"\x89PNG",          // png
            b"\xff\xd8\xff",     // jpeg
            b"GIF8",             // gif
            b"RIFF",             // webp, wav
            b"OggS",             // ogg
            b"%PDF",             // pdf
            b"<roblox!",         // rbxl and rbxm
        ];
        let lossy = || String::from_utf8_lossy(bytes).into_owned();
        let utf16 = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
            let units: Vec<u16> = bytes.as_chunks().0.iter().map(|b| read(*b)).collect();
            Contents::Utf16(String::from_utf16_lossy(&units))
        };
        if PACKED.iter().any(|start| bytes.starts_with(start)) {
            return Contents::Unreadable(lossy());
        }
        // SQLite, such as an evidence store, keeps text as it is unless it is in UTF-16. So does
        // the log of changes beside it.
        let sqlite =
            bytes.starts_with(b"SQLite format 3\0") && bytes.get(56..60) == Some(&[0, 0, 0, 1]);
        let sqlite_log = bytes.starts_with(&[0x37, 0x7f, 0x06]);
        if !bytes.contains(&0) || sqlite || sqlite_log {
            return Contents::Text(lossy());
        }
        match bytes {
            // UTF-32 starts like UTF-16.
            [0xff, 0xfe, 0, 0, ..] => Contents::Unreadable(lossy()),
            [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes),
            [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
            _ => {
                // Without a mark at the start: mostly-English UTF-16 has a zero in every pair.
                let zeros = |odd: usize| {
                    let every_other = bytes.iter().skip(odd).step_by(2);
                    every_other.filter(|b| **b == 0).count() * 10 >= bytes.len() * 4
                };
                match (zeros(1), zeros(0)) {
                    (true, false) => utf16(bytes, u16::from_le_bytes),
                    (false, true) => utf16(bytes, u16::from_be_bytes),
                    _ => Contents::Unreadable(lossy()),
                }
            }
        }
    }
}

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

/// Hashes with the entry of [`Index::ids`] each is about, sorted once complete.
type Hashes = Vec<(u64, u32)>;

/// Facts about members, by how they are looked for.
#[derive(Default)]
struct Facts {
    hashes: Hashes,
    /// How many words the facts have.
    lengths: Vec<usize>,
}

impl Facts {
    fn add(&mut self, fact: &[Word], id: u32) {
        // Long signatures count from their first few words.
        let start = &fact[..fact.len().min(MAX_FACT)];
        self.hashes.push((run_hash(start), id));
        if !self.lengths.contains(&start.len()) {
            self.lengths.push(start.len());
        }
    }
}

/// Everything in a snapshot that must not turn up elsewhere.
pub struct Index {
    /// Every run of [`RUN`] words.
    runs: Hashes,
    /// Engine facts, looked for with [`FIELD_WORDS`] left out.
    facts: Facts,
    /// Engine facts about members such as `Widget.Name`, which are too short without their
    /// field words, so they are looked for with every word.
    whole_facts: Facts,
    /// A class, then its parent, both with their capitals: `Widget: Gizmo`.
    parents: Hashes,
    /// A member's short name with its type and so on. One alone is ordinary code; see
    /// [`Index::scan_tables`].
    pairs: HashMap<u64, Vec<Pair>>,
    pair_lengths: Vec<usize>,
    ids: Vec<String>,
}

/// One short name in a class.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Pair {
    /// The class's place in [`Index::ids`].
    class: u32,
    /// The member's own.
    member: u32,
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
    /// The hash with its capitals as written.
    exact: u64,
    line: usize,
    letters: bool,
    /// Whether nothing but a colon, spaces and quote marks stands between it and the word before.
    after_colon: bool,
}

/// Each word of a text. Escapes such as `\n` and `\"` in JSON count as white space.
struct Words {
    /// Every word.
    all: Vec<Word>,
    /// The same without [`FIELD_WORDS`].
    plain: Vec<Word>,
}

fn words(text: &str) -> Words {
    static FIELDS: LazyLock<HashSet<u64>> =
        LazyLock::new(|| FIELD_WORDS.iter().map(|word| hash(*word)).collect());
    let mut all: Vec<Word> = Vec::new();
    // What stands between two words, as far as a colon goes.
    let (mut colons, mut other) = (0, false);
    let mut word = String::new();
    let mut line = 1;
    let mut chars = text.chars().peekable();
    loop {
        let c = chars.next();
        match c {
            Some(c) if c.is_alphanumeric() || c == '_' => {
                word.push(c);
                continue;
            }
            _ => {}
        }
        if !word.is_empty() {
            all.push(Word {
                hash: hash(word.to_lowercase().as_str()),
                exact: hash(word.as_str()),
                line,
                letters: word.contains(char::is_alphabetic),
                after_colon: colons == 1 && !other,
            });
            word.clear();
            (colons, other) = (0, false);
        }
        match c {
            Some(':') => colons += 1,
            Some(' ' | '\t' | '`' | '\'' | '"' | '*') | None => {}
            Some(_) => other = true,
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
        .filter(|word| !FIELDS.contains(&word.hash))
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
            facts: Facts::default(),
            whole_facts: Facts::default(),
            parents: Vec::new(),
            pairs: HashMap::new(),
            pair_lengths: Vec::new(),
            ids: Vec::new(),
        };
        index
            .read_texts(snapshot)
            .and_then(|()| index.read_engine_data(snapshot))
            .map_err(|err| {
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
        for list in [
            &mut index.runs,
            &mut index.facts.hashes,
            &mut index.whole_facts.hashes,
            &mut index.parents,
        ] {
            list.sort_unstable();
            list.dedup_by_key(|(hash, _)| *hash);
        }
        Ok(index)
    }

    fn read_texts(&mut self, snapshot: &Snapshot) -> rusqlite::Result<()> {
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
        Ok(())
    }

    fn read_engine_data(&mut self, snapshot: &Snapshot) -> rusqlite::Result<()> {
        let mut read = snapshot.db().prepare(
            "SELECT s.id, s.kind, s.name, o.name, d.field, d.value
             FROM engine_data d JOIN symbol s ON s.id = d.symbol
             JOIN symbol o ON o.record = s.record AND o.position = 0
             ORDER BY o.id, s.position",
        )?;
        let mut rows = read.query([])?;
        let mut entry: Option<(String, Entry)> = None;
        let mut class = (String::new(), 0);
        loop {
            let row = rows.next()?;
            let id: Option<String> = row.map(|row| row.get(0)).transpose()?;
            if entry.as_ref().map(|(id, _)| id) != id.as_ref()
                && let Some((id, done)) = entry.take()
            {
                if class.0 != done.owner {
                    class = (done.owner.clone(), class.1 + 1);
                }
                self.add_entry(id, &done, class.1);
            }
            let (Some(row), Some(id)) = (row, id) else {
                return Ok(());
            };
            if entry.is_none() {
                let entry_of = Entry {
                    kind: row.get(1)?,
                    name: row.get(2)?,
                    owner: row.get(3)?,
                    fields: BTreeMap::new(),
                };
                entry = Some((id, entry_of));
            }
            let value: String = row.get(5)?;
            if let Some((_, entry)) = &mut entry {
                let value = serde_json::from_str(&value).unwrap_or_default();
                entry.fields.insert(row.get(4)?, value);
            }
        }
    }

    fn add_entry(&mut self, id: String, entry: &Entry, class: u32) {
        let id = self.id(id);
        for (fact, at_least) in entry.facts() {
            let fact = words(&fact);
            if fact.plain.len() >= at_least {
                self.facts.add(&fact.plain, id);
            } else if fact.all.len() >= at_least {
                self.whole_facts.add(&fact.all, id);
            }
        }
        for parent in entry.list("inherits") {
            if let [class, parent] = words(&format!("{} {parent}", entry.owner)).all[..] {
                self.parents.push((hash((class.exact, parent.exact)), id));
            }
        }
        for value in entry.table_values() {
            let pair = words(&format!("{} {value}", entry.member())).all;
            if (2..=MAX_FACT).contains(&pair.len()) {
                if !self.pair_lengths.contains(&pair.len()) {
                    self.pair_lengths.push(pair.len());
                }
                let known = self.pairs.entry(run_hash(&pair)).or_default();
                known.push(Pair { class, member: id });
            }
        }
    }

    fn id(&mut self, id: String) -> u32 {
        if self.ids.last() != Some(&id) {
            self.ids.push(id);
        }
        u32::try_from(self.ids.len() - 1).expect("far fewer records than that")
    }

    /// Whether the snapshot still has row 3b to compare with.
    pub fn knows_engine_data(&self) -> bool {
        !self.facts.hashes.is_empty()
    }

    /// Looks through one text.
    pub fn scan(&self, text: &str) -> Vec<Finding> {
        let words = words(text);
        let mut found = Vec::new();
        self.scan_for(&words.all, RUN, &self.runs, false, &mut found);
        let mut data = Vec::new();
        for (facts, words) in [(&self.facts, &words.plain), (&self.whole_facts, &words.all)] {
            for length in &facts.lengths {
                self.scan_for(words, *length, &facts.hashes, true, &mut data);
            }
        }
        for pair in words.all.windows(2).filter(|pair| pair[1].after_colon) {
            if let Some(id) = find(&self.parents, hash((pair[0].exact, pair[1].exact))) {
                data.push(self.fact(pair[0].line, pair[1].line, id));
            }
        }
        self.scan_entries(text, &mut data);
        self.scan_tables(&words.all, &mut data);
        // One fact can be recognised in several ways, and a line can hold several facts. The line
        // is what a person needs.
        data.sort_by_key(|finding| (finding.line, finding.last_line));
        for finding in data {
            match found.last_mut() {
                Some(last) if last.engine_data && finding.line <= last.last_line => {
                    last.last_line = last.last_line.max(finding.last_line);
                }
                _ => found.push(finding),
            }
        }
        found.sort_by_key(|finding| (finding.line, finding.last_line, finding.engine_data));
        found
    }

    fn fact(&self, line: usize, last_line: usize, id: u32) -> Finding {
        Finding {
            line,
            last_line,
            matches: self.ids[id as usize].clone(),
            engine_data: true,
        }
    }

    /// Finds facts whose name and value are fields on lines of their own, with other fields such as
    /// a summary between them, as in the reference files themselves.
    fn scan_entries(&self, text: &str, found: &mut Vec<Finding>) {
        // The names the line is under, each with how far in it is written.
        let mut names: Vec<(usize, &str)> = Vec::new();
        let mut key = "";
        for (at, line) in text.lines().enumerate() {
            let content = line.trim_start_matches(|c: char| !c.is_alphanumeric());
            let column = line.len() - content.len();
            // Far longer lines are data in one line, which the other searches cover.
            if content.is_empty() || content.len() > 300 {
                continue;
            }
            let field = content.split_once(':').filter(|(key, _)| {
                key.trim_end_matches(['"', '\''])
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            });
            let value = match field {
                Some((name, value)) => {
                    key = name.trim_end_matches(['"', '\'']);
                    names.retain(|(known, _)| *known <= column);
                    if key == "name" {
                        names.retain(|(known, _)| *known < column);
                        names.push((column, value));
                        continue;
                    }
                    value
                }
                // An item of the list that `key` names.
                None => content,
            };
            for start in 0..names.len() {
                let name: Vec<&str> = names[start..].iter().map(|(_, name)| *name).collect();
                let name = name.join(" ");
                for fact in [format!("{name} {value}"), format!("{name} {key} {value}")] {
                    let fact = words(&fact);
                    let known = |facts: &Facts, words: &[Word]| {
                        (3..=MAX_FACT)
                            .contains(&words.len())
                            .then(|| find(&facts.hashes, run_hash(words)))
                            .flatten()
                    };
                    if let Some(id) =
                        known(&self.facts, &fact.plain).or(known(&self.whole_facts, &fact.all))
                    {
                        found.push(self.fact(at + 1, at + 1, id));
                    }
                }
            }
        }
    }

    /// Finds a table or a list of one class's members by their short names, each with its type,
    /// security and so on. One such pair says nothing about a class; [`TABLE`] close together do.
    fn scan_tables(&self, words: &[Word], found: &mut Vec<Finding>) {
        let mut hits: Vec<(usize, usize, Pair)> = Vec::new();
        for length in &self.pair_lengths {
            for (at, run) in words.windows(*length).enumerate() {
                for pair in self.pairs.get(&run_hash(run)).into_iter().flatten() {
                    hits.push((at, run[length - 1].line, *pair));
                }
            }
        }
        hits.sort_unstable_by_key(|(at, _, pair)| (pair.class, *at));
        for group in hits.chunk_by(|a, b| a.2.class == b.2.class && b.0 - a.0 <= TABLE_GAP) {
            let members: HashSet<u32> = group.iter().map(|(_, _, pair)| pair.member).collect();
            if members.len() >= TABLE {
                let (first, last) = (group[0], group[group.len() - 1]);
                found.push(self.fact(words[first.0].line, last.1, first.2.member));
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

/// How many of one class's members with their types make a table, and how many words apart two of
/// them can be.
const TABLE: usize = 4;
const TABLE_GAP: usize = 30;

/// The ways to say what a class's parent is. A colon has its own search, [`Index::parents`].
const PARENT_WORDS: [&str; 8] = [
    "inherits",
    "inherits from",
    "extends",
    "derives from",
    "subclass of",
    "is subclass of",
    "is a",
    "parent class",
];

/// The row 3b fields of one name in the reference.
struct Entry {
    kind: String,
    name: String,
    /// The class, enum and so on it is in.
    owner: String,
    fields: BTreeMap<String, serde_json::Value>,
}

impl Entry {
    /// The strings in a field, whether it is one, a list or a list by name.
    fn list(&self, field: &str) -> Vec<&str> {
        let values: Vec<&serde_json::Value> = match self.fields.get(field) {
            Some(serde_json::Value::Array(list)) => list.iter().collect(),
            Some(serde_json::Value::Object(map)) => map.values().collect(),
            Some(one) => vec![one],
            None => Vec::new(),
        };
        values.into_iter().filter_map(|v| v.as_str()).collect()
    }

    /// One part of every parameter or returned value.
    fn parts(&self, field: &str, part: &str) -> Vec<&str> {
        let list = self.fields.get(field).and_then(|v| v.as_array());
        list.into_iter()
            .flatten()
            .map(|p| p.get(part).and_then(|v| v.as_str()).unwrap_or_default())
            .collect()
    }

    fn returns(&self) -> String {
        self.parts("returns", "type").join(" ")
    }

    /// The security levels that say something.
    fn security(&self) -> impl Iterator<Item = &str> {
        self.list("security").into_iter().filter(|l| *l != "None")
    }

    /// `Shape` for `Part.Shape`.
    fn member(&self) -> &str {
        self.name.rsplit(['.', ':']).next().unwrap_or(&self.name)
    }

    /// The ways its fields could be written down, each with how many words it needs to be
    /// telling. Shorter ones would match ordinary code.
    fn facts(&self) -> Vec<(String, usize)> {
        let member = self.member();
        // `Part.Shape` and `Part:Resize` are written with their class already; an enum's items
        // aren't.
        let full = if self.kind == "enum_item" {
            format!("{} {}", self.owner, self.name)
        } else {
            self.name.clone()
        };
        let mut facts = Vec::new();
        let names = self.parts("parameters", "name");
        let types = self.parts("parameters", "type");
        let both: Vec<String> = names
            .iter()
            .zip(types)
            .map(|(name, kind)| format!("{name} {kind}"))
            .collect();
        let (names, both, returns) = (names.join(" "), both.join(" "), self.returns());
        if !both.is_empty() {
            facts.push((format!("{member} {both}"), 5));
            facts.push((format!("{member} {both} {returns}"), 5));
            facts.push((format!("{full} {both}"), 4));
            facts.push((format!("{full} {names}"), 4));
            facts.push((format!("{full} {names} {returns}"), 4));
        }
        facts.push((format!("{full} {returns}"), 3));
        for parent in self.list("inherits") {
            for word in PARENT_WORDS {
                facts.push((format!("{} {word} {parent}", self.owner), 3));
            }
        }
        // `Workshop.Lathe` being a `Lathe` tells nobody anything, and code is full of rows such as
        // `Vector3.zero, Vector3.one`.
        let owner = self.owner.as_str();
        let kind = self.list("type").into_iter();
        let kind = kind.filter(|kind| *kind != member && *kind != owner);
        let mut short: Vec<&str> = kind.chain(self.security()).collect();
        for field in ["value", "tags", "capabilities", "thread_safety"] {
            for value in self.list(field) {
                short.push(value);
                facts.push((format!("{full} {} {value}", field.replace('_', " ")), 3));
                facts.push((format!("{full} {field} {value}"), 3));
            }
        }
        facts.extend(
            short
                .into_iter()
                .map(|value| (format!("{full} {value}"), 3)),
        );
        facts
    }

    /// What a table of a class's members would have beside this one's short name.
    fn table_values(&self) -> Vec<String> {
        let mut values: Vec<String> = Vec::new();
        for field in ["type", "thread_safety"] {
            values.extend(self.list(field).into_iter().map(String::from));
        }
        values.extend(self.security().map(String::from));
        if !self.returns().is_empty() {
            values.push(self.returns());
        }
        values
    }
}
