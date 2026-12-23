//! Looks for text copied from the snapshot in files, commits, a pull request, test output or an
//! evidence store (decision 0016: the repository is public, so a leak can't be taken back).
//!
//! It finds two things:
//!
//! - **Copied text:** [`RUN`] words in a row that are also in a fetched file. Case, punctuation,
//!   line breaks and comment marks don't matter, and web addresses are left out.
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
const FIELD_WORDS: [&str; 32] = [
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
    // Of a table in HTML.
    "td",
    "code",
];

/// The [`FIELD_WORDS`] that say that what follows is a fact about what came before, also on the
/// next line. `name` isn't one: a new entry starts there.
const LABELS: [&str; 7] = [
    "type", "types", "returns", "return", "security", "td", "code",
];

/// What a file's bytes hold, as far as this check can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contents {
    /// Every way of reading it that could show words. Search all of them.
    pub readings: Vec<String>,
    /// Whether that is all of it. Not for a picture, an archive or a file in two encodings:
    /// finding nothing there says nothing.
    pub understood: bool,
    /// Whether its lines are the ones Git counts.
    pub lines_as_in_git: bool,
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
        let as_utf8 = String::from_utf8_lossy(bytes).into_owned();
        let packed = PACKED.iter().any(|start| bytes.starts_with(start));
        // SQLite, such as an evidence store, keeps text as it is unless it is in UTF-16. So does
        // the log of changes beside it.
        let sqlite = (bytes.starts_with(b"SQLite format 3\0")
            && bytes.get(56..60) == Some(&[0, 0, 0, 1]))
            || bytes.starts_with(&[0x37, 0x7f, 0x06]);
        if packed || sqlite || !bytes.contains(&0) {
            return Self {
                understood: !packed && (sqlite || is_text(bytes, &as_utf8)),
                lines_as_in_git: !packed,
                readings: vec![as_utf8],
            };
        }
        // UTF-16 has a zero in nearly every pair of bytes. A file can be part UTF-16 and part
        // UTF-8, when two programs wrote to it, and then either part can start in the middle of
        // a pair. So it is read every way, and only counts as understood when all of it is one.
        let utf16 = |read: fn([u8; 2]) -> u16| {
            let units: Vec<u16> = bytes.as_chunks().0.iter().map(|b| read(*b)).collect();
            String::from_utf16_lossy(&units)
        };
        Self {
            understood: is_utf16(bytes),
            lines_as_in_git: false,
            readings: vec![
                as_utf8,
                utf16(u16::from_le_bytes),
                utf16(u16::from_be_bytes),
            ],
        }
    }
}

/// Whether bytes without a zero are text: UTF-8, or an old encoding with a few other letters.
fn is_text(bytes: &[u8], as_utf8: &str) -> bool {
    if std::str::from_utf8(bytes).is_ok() {
        return true;
    }
    let control = |c: char| c.is_control() && !"\t\n\r\u{c}\u{1b}".contains(c);
    let odd = as_utf8.matches('\u{fffd}').count();
    !as_utf8.contains(control) && odd * 4 <= bytes.len()
}

/// Whether bytes with a zero among them are UTF-16 from start to end.
fn is_utf16(bytes: &[u8]) -> bool {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return false;
    }
    let low_first = match pairs.first() {
        Some([0xff, 0xfe]) => true,
        Some([0xfe, 0xff]) => false,
        // Without a mark: mostly-English text has its zeros on one side. Packed or random bytes
        // don't.
        _ => {
            let mostly = |side: usize| {
                pairs.iter().filter(|pair| pair[side] == 0).count() * 10 >= pairs.len() * 8
            };
            match (mostly(1), mostly(0)) {
                (true, false) => true,
                (false, true) => false,
                _ => return false,
            }
        }
    };
    let read = if low_first {
        u16::from_le_bytes
    } else {
        u16::from_be_bytes
    };
    let units: Vec<u16> = pairs.iter().map(|b| read(*b)).collect();
    // UTF-8 text in it shows as pairs of two plain characters. So can a letter of another
    // script, but a few of those are enough for a person to have a look.
    let plain = |byte: u8| b"\t\r\n".contains(&byte) || (b' '..=b'~').contains(&byte);
    let mixed = pairs
        .windows(3)
        .any(|run| run.iter().flatten().all(|byte| plain(*byte)));
    // After a stray byte, plain characters have their zero on the other side. A row of one
    // character, such as a line drawn across a table, can look like that too.
    let shifted = pairs.windows(3).any(|run| {
        let swapped = |pair: &[u8; 2]| {
            let [zero, byte] = if low_first { *pair } else { [pair[1], pair[0]] };
            zero == 0 && plain(byte)
        };
        run.iter().all(swapped) && run.iter().any(|pair| *pair != run[0])
    });
    let control = |unit: u16| unit < 32 && !matches!(unit, 9 | 10 | 12 | 13 | 27);
    !mixed
        && !shifted
        && !units.iter().any(|unit| control(*unit))
        && String::from_utf16(&units).is_ok()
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
    /// Its name's hash. A class can have two members with one name.
    name: u64,
}

pub(crate) fn hash(value: impl Hash) -> u64 {
    // Fixed keys: only this process compares these.
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// One word of a text.
#[derive(Clone, Copy)]
struct Word {
    hash: u64,
    /// The hash with its capitals as written.
    exact: u64,
    line: usize,
    /// Whether it has a letter in it.
    letters: bool,
    /// Whether it is part of a web address, which anyone may give.
    link: bool,
    /// Whether nothing but a colon, spaces and quote marks stands between it and the word before.
    after_colon: bool,
    /// Whether it starts a value and so can't be a type: `Gizmo.new` and `function(`.
    is_value: bool,
    /// Whether one of [`LABELS`] was left out between it and the word before.
    labelled: bool,
}

/// Each word of a text. Escapes such as `\n` and `\"` in JSON count as white space.
struct Words {
    /// Every word.
    all: Vec<Word>,
    /// The same without [`FIELD_WORDS`].
    plain: Vec<Word>,
    /// Every word that isn't part of a web address.
    own: Vec<Word>,
}

fn words(text: &str) -> Words {
    static FIELDS: LazyLock<HashSet<u64>> =
        LazyLock::new(|| FIELD_WORDS.iter().map(|word| hash(*word)).collect());
    static LABELLING: LazyLock<HashSet<u64>> =
        LazyLock::new(|| LABELS.iter().map(|word| hash(*word)).collect());
    let mut all: Vec<Word> = Vec::new();
    // What stands between two words, as far as a colon goes.
    let (mut colons, mut other) = (0, false);
    // How much of a web address's `://` was seen. All of it, until the address ends.
    let mut link = String::new();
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
                link: link.ends_with("://"),
                after_colon: colons == 1 && !other,
                is_value: match c {
                    Some('.') => chars.peek().is_some_and(|c| c.is_alphabetic()),
                    Some('(') => word == "function",
                    _ => false,
                },
                labelled: false,
            });
            word.clear();
            (colons, other) = (0, false);
        }
        if !link.ends_with("://") {
            match c {
                Some(c @ (':' | '/')) => link.push(c),
                _ => link.clear(),
            }
            // `https` belongs to it too.
            if link.ends_with("://")
                && let Some(word) = all.last_mut()
            {
                word.link = true;
            }
        } else if c.is_none_or(|c| c.is_whitespace() || "\\\"'`<>()[]|,;".contains(c)) {
            link.clear();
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
    let mut plain = Vec::new();
    let mut labelled = false;
    for word in &all {
        if FIELDS.contains(&word.hash) {
            labelled |= LABELLING.contains(&word.hash);
        } else {
            plain.push(Word { labelled, ..*word });
            labelled = false;
        }
    }
    let own = all.iter().copied().filter(|word| !word.link).collect();
    Words { all, plain, own }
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
            for run in words.own.windows(RUN).filter(|run| is_telling(run)) {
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
                known.push(Pair {
                    class,
                    member: id,
                    name: hash(entry.member().to_lowercase()),
                });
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
        self.scan_for(&words.own, RUN, &self.runs, false, &mut found);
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
        self.scan_tables(&words.all, |_, _| true, &mut data);
        // The same without words such as `name` and `type`, as a list in JSON has them. There a
        // name can be followed by the end of its entry, as in a place file, so on another line
        // only a label makes it that name's type.
        let belongs = |name: &Word, kind: &Word| name.line == kind.line || kind.labelled;
        self.scan_tables(&words.plain, belongs, &mut data);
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
        let mut table = Vec::new();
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
                    if key.eq_ignore_ascii_case("name") {
                        names.retain(|(known, _)| *known < column);
                        names.push((column, value));
                        continue;
                    }
                    value
                }
                // An item of the list that `key` names.
                None => content,
            };
            if let Some((_, name)) = names.last() {
                self.pairs_in(&words(&format!("{name} {value}")).all, |_, pair| {
                    table.push((at, at + 1, pair));
                });
            }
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
        self.tables(table, TABLE_LINES, found);
    }

    /// Calls `hit` with the place of each short name that its type, security or so on follows.
    fn pairs_in(&self, words: &[Word], mut hit: impl FnMut(usize, Pair)) {
        for length in &self.pair_lengths {
            for (at, run) in words.windows(*length).enumerate() {
                if !run[length - 1].is_value {
                    let known = self.pairs.get(&run_hash(run)).into_iter().flatten();
                    known.for_each(|pair| hit(at, *pair));
                }
            }
        }
    }

    /// Finds a table or a list of one class's members by their short names, each with its type,
    /// security and so on. One such pair says nothing about a class; [`TABLE`] close together do.
    ///
    /// `belongs` says whether what follows a name can be about it.
    fn scan_tables(
        &self,
        words: &[Word],
        belongs: impl Fn(&Word, &Word) -> bool,
        found: &mut Vec<Finding>,
    ) {
        let mut hits = Vec::new();
        self.pairs_in(words, |at, pair| {
            if belongs(&words[at], &words[at + 1]) {
                hits.push((at, words[at].line, pair));
            }
        });
        self.tables(hits, TABLE_GAP, found);
    }

    /// The tables among `hits`: each one's place, line and names. `gap` is how many places apart
    /// two of a table can be.
    fn tables(&self, mut hits: Vec<(usize, usize, Pair)>, gap: usize, found: &mut Vec<Finding>) {
        hits.sort_unstable_by_key(|(at, _, pair)| (pair.class, *at));
        for group in hits.chunk_by(|a, b| a.2.class == b.2.class && b.0 - a.0 <= gap) {
            let members: HashSet<u64> = group.iter().map(|(_, _, pair)| pair.name).collect();
            if members.len() >= TABLE {
                let (first, last) = (group[0], group[group.len() - 1]);
                found.push(self.fact(first.1, last.1, first.2.member));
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
            let last = run[length - 1];
            // A longer signature is cut off there, so its last word can be anything.
            if engine_data && last.is_value && length < MAX_FACT {
                continue;
            }
            let last_line = last.line;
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
/// The same in lines, where each field has its own.
const TABLE_LINES: usize = 15;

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
        // `Gizmo.new(x, y)` is how anyone would call it.
        let telling_names = names.iter().any(|name| name.len() > 2);
        let (names, both, returns) = (names.join(" "), both.join(" "), self.returns());
        if !both.is_empty() {
            facts.push((format!("{member} {both}"), 5));
            facts.push((format!("{member} {both} {returns}"), 5));
            facts.push((format!("{full} {both}"), 4));
            if telling_names {
                facts.push((format!("{full} {names}"), 4));
                facts.push((format!("{full} {names} {returns}"), 4));
            }
        }
        facts.push((format!("{full} {returns}"), 3));
        for parent in self.list("inherits") {
            for word in PARENT_WORDS {
                facts.push((format!("{} {word} {parent}", self.owner), 3));
            }
        }
        // `Workshop.Lathe` being a `Lathe` tells nobody anything. A `Gizmo.large` that is a
        // `Gizmo` looks like any row of them in code: `Gizmo.large, Gizmo.small`.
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
