//! Turns fetched files into records: what a file says, whose words they are, and the credit it
//! needs. Everything decision 0016 calls row 3b goes into [`Symbol::engine_data`] and nowhere
//! else, so it can be removed.

use std::collections::{BTreeMap, HashMap, HashSet};

use betterstudio_protocol::digest::sha256_hex;

use crate::archive::{Files, shown};
use crate::error::{Error, ErrorKind, Result};
use crate::lookup::names::LONGEST_NAME;
use crate::search::{parts, shortened};
use crate::sources::{ENGINE_FOLDER, Repository, STUDIO_VERSION, SourceKind};
use crate::yaml::{self, Node};

/// Whose words a record holds. An answer must say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Words {
    /// Roblox wrote it.
    Roblox,
    /// Someone in the community wrote it: advice, not Roblox's reference.
    Community,
    /// BetterStudio measured it in real Studio (decision 0016 row 14). These are in
    /// `search/findings.json`, not in a snapshot.
    Ours,
}

impl Words {
    /// As the snapshot stores it.
    pub fn name(self) -> &'static str {
        match self {
            Words::Roblox => "roblox",
            Words::Community => "community",
            Words::Ours => "ours",
        }
    }
}

/// What kind of file a record came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordKind {
    /// A written page.
    Page,
    /// One file of the engine reference: a class, enum, datatype, library or list of globals.
    Engine,
    /// A code file.
    Code,
}

impl RecordKind {
    /// As the snapshot stores it.
    pub fn name(self) -> &'static str {
        match self {
            RecordKind::Page => "page",
            RecordKind::Engine => "engine",
            RecordKind::Code => "code",
        }
    }
}

/// The credit one part of a record needs (decision 0016's credits A, B and C).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credit {
    /// Decision 0016's row that allows this part.
    pub row: String,
    /// Which part of the record it covers.
    pub covers: &'static str,
    /// The license, or that there is none by name.
    pub license: &'static str,
    /// The line to show with it.
    pub line: String,
}

/// One name in the engine reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    /// The record's id, and for a member `#` and its name as the reference writes it.
    pub id: String,
    /// `class`, `property`, `method`, `enum_item` and so on.
    pub kind: String,
    /// The name as the reference writes it, such as `Part.Shape`.
    pub name: String,
    /// The written text (row 3a).
    pub summary: Option<String>,
    /// The written text (row 3a).
    pub description: Option<String>,
    /// The written text (row 3a). Empty when Roblox gives none.
    pub deprecation_message: Option<String>,
    /// What the reference says about each parameter, in order (row 3a). Their names are in
    /// `engine_data`.
    pub parameter_text: Vec<Option<String>>,
    /// What the reference says about each returned value, in order (row 3a).
    pub return_text: Vec<Option<String>>,
    /// Every other field, as written (row 3b).
    pub engine_data: BTreeMap<String, Node>,
}

/// One file, ready to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// The repository's id, `:` and the file's path.
    pub id: String,
    /// The repository's id.
    pub source: String,
    /// The file's path in the repository.
    pub path: String,
    /// What kind of file it is.
    pub kind: RecordKind,
    /// Whose words it holds.
    pub words: Words,
    /// Its title, or the nearest thing it has to one.
    pub title: String,
    /// Its address at the fetched commit.
    pub link: String,
    /// The block of settings above a page's text, as written.
    pub front_matter: Option<String>,
    /// A page's text or a code file. Empty for the engine reference, whose text is in `symbols`.
    pub text: String,
    /// An earlier record of the same repository with exactly the same text.
    pub same_text_as: Option<String>,
    /// Sources decision 0016 refuses that a community page says it drew on. Anything in the page
    /// that Roblox's own docs don't back up is only a lead to test (importer rule 4).
    pub leads: Vec<String>,
    /// How many passages were left out because they cite such a source.
    pub passages_left_out: u32,
    /// The credits it needs.
    pub credits: Vec<Credit>,
    /// The names it defines, itself first. Only for the engine reference.
    pub symbols: Vec<Symbol>,
}

/// Everything one repository gave.
#[derive(Debug, Clone, Default)]
pub struct Imported {
    /// Its records, in path order.
    pub records: Vec<Record>,
    /// The Studio build the engine reference is for.
    pub studio_build: Option<String>,
}

/// Long lines of Roblox's docs, to notice when a community page repeats them.
#[derive(Debug, Default)]
pub struct KnownLines(HashSet<u64>);

/// How long a line must be, and how many a page must share, to count as taken from Roblox's docs.
/// Decision 0016's evidence compared the repositories with the same threshold of three.
const LONG_LINE: usize = 40;
const SHARED_LINES: usize = 3;

impl KnownLines {
    fn long_lines(text: &str) -> impl Iterator<Item = u64> {
        text.lines()
            .map(str::trim)
            .filter(|line| line.len() >= LONG_LINE)
            .map(crate::leaks::hash)
    }

    /// Adds every long line of `files`.
    pub fn add(&mut self, files: &Files) {
        for bytes in files.values() {
            self.0
                .extend(Self::long_lines(&String::from_utf8_lossy(bytes)));
        }
    }

    fn shares(&self, text: &str) -> bool {
        let shared: HashSet<u64> = Self::long_lines(text)
            .filter(|line| self.0.contains(line))
            .collect();
        shared.len() >= SHARED_LINES
    }
}

/// The longest path of a file, in characters. The longest today has 104.
const LONGEST_PATH: usize = 250;
/// The most text of one repository, in bytes. Every question's index is made from all of it. The
/// most today is 19 million.
const MOST_TEXT: usize = 25_000_000;
/// The same for the other repositories, of which the largest has less than a million.
const MOST_OF_OTHERS: usize = 3_000_000;
/// The most names of the engine reference. Today it has about 10,000.
const MOST_NAMES: usize = 50_000;
/// The most parts that the pages and entries of Roblox's docs have, by their headings. Each takes
/// memory of its own while questions are answered. Today they have about 26,000.
const MOST_PARTS: usize = 60_000;
/// The same for the other repositories, of which the largest has about 1,100.
const MOST_PARTS_OF_OTHERS: usize = 5_000;
/// The most different words of one repository. Each takes memory of its own too. Roblox's docs have
/// about 42,000 today.
const MOST_WORDS: usize = 200_000;
/// The same for the other repositories, of which the largest has about 8,000.
const MOST_WORDS_OF_OTHERS: usize = 50_000;
/// How often the reference has one name, its type included. Today that is up to 6, for the forms
/// of one constructor. A lookup shows all of them.
const MOST_WITH_ONE_NAME: u32 = 20;
/// The most classes that one class inherits from, over all steps. Today that is up to 6. Every
/// name that is looked up goes through all of them.
const MOST_ABOVE: usize = 50;
/// The longest Studio build, in characters. Today's has 15. It is in every answer.
const LONGEST_BUILD: usize = 40;

/// Whether `path` is made of what every path has today. It stands in every answer about the file:
/// other letters could cost more than an answer holds, and spaces could make it read as a sentence.
fn is_plain_path(path: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"._-/".contains(&byte);
    path.len() <= LONGEST_PATH && path.bytes().all(plain)
}

/// Reads every file of one repository.
pub fn import(repo: &Repository, files: &Files, roblox_docs: &KnownLines) -> Result<Imported> {
    let mut done = Imported::default();
    let mut seen: HashMap<String, String> = HashMap::new();
    let too_much = |what: &str| {
        let message = format!("{} has far more {what} than it ever had", repo.name);
        Error::new(ErrorKind::Unreadable, message)
    };
    let (most, most_parts, most_words) = match repo.kind {
        SourceKind::CreatorDocs => (MOST_TEXT, MOST_PARTS, MOST_WORDS),
        _ => (MOST_OF_OTHERS, MOST_PARTS_OF_OTHERS, MOST_WORDS_OF_OTHERS),
    };
    if files.values().map(Vec::len).sum::<usize>() > most {
        return Err(too_much("text"));
    }
    let (mut names, mut in_parts) = (0, 0);
    let mut words: HashSet<u64> = HashSet::new();
    let mut times: HashMap<String, u32> = HashMap::new();
    for (path, bytes) in files {
        let bad = |what: &str| {
            Error::new(
                ErrorKind::Unreadable,
                format!(
                    "{}'s {} isn't in the form BetterStudio knows: {}",
                    repo.name,
                    shown(path),
                    what
                ),
            )
        };
        if !is_plain_path(path) {
            return Err(bad(
                "its path is too long, or has more than letters, digits, `.`, `_`, `-` and `/`",
            ));
        }
        let text = std::str::from_utf8(bytes)
            .map_err(|_| bad("it isn't text"))?
            .replace("\r\n", "\n");
        if path == STUDIO_VERSION {
            done.studio_build = Some(studio_build(&text).ok_or_else(|| bad("no Studio build"))?);
            continue;
        }
        let of_text = text.split(|c: char| !c.is_alphanumeric());
        words.extend(of_text.map(crate::leaks::hash));
        if words.len() > most_words {
            return Err(too_much("different words"));
        }
        let ending = path.rsplit_once('.').map_or("", |(_, ending)| ending);
        let mut record = match ending {
            "yaml" if path.starts_with(ENGINE_FOLDER) => engine(repo, path, &text),
            "yaml" => Err("a .yaml file outside the engine reference".into()),
            "md" | "mdx" => page(repo, path, &text, roblox_docs),
            _ => Ok(code(repo, path, text, roblox_docs)),
        }
        .map_err(|what| bad(&what))?;
        names += record.symbols.len();
        if names > MOST_NAMES {
            return Err(too_much("names in its reference"));
        }
        in_parts += parts(&record.title, &record.text);
        for symbol in &record.symbols {
            let texts = [&symbol.summary, &symbol.description].into_iter().flatten();
            in_parts += texts.map(|text| parts(&symbol.name, text)).sum::<usize>();
        }
        if in_parts > most_parts {
            return Err(too_much("headings and texts"));
        }
        // Items and operators are written without their type.
        let without_type = ["enum_item", "math_operation"];
        for symbol in &record.symbols {
            if !without_type.contains(&symbol.kind.as_str()) {
                let times = times.entry(symbol.name.clone()).or_default();
                *times += 1;
                if *times > MOST_WITH_ONE_NAME {
                    return Err(bad("the reference has one of its names too often"));
                }
            }
        }
        if !record.text.trim().is_empty() {
            let digest = sha256_hex(record.text.as_bytes());
            match seen.get(&digest) {
                Some(first) => record.same_text_as = Some(first.clone()),
                None => {
                    seen.insert(digest, record.id.clone());
                }
            }
        }
        done.records.push(record);
    }
    if repo.kind == SourceKind::CreatorDocs && done.studio_build.is_none() {
        return Err(Error::new(
            ErrorKind::Unreadable,
            format!("{} has no {STUDIO_VERSION}", repo.name),
        ));
    }
    if let Some(class) = inherits_too_much(&done.records) {
        let class = shown(class);
        let message = format!(
            "in {}, {class} inherits from far too many classes",
            repo.name
        );
        return Err(Error::new(ErrorKind::Unreadable, message));
    }
    Ok(done)
}

/// A class that inherits from more than [`MOST_ABOVE`] others.
fn inherits_too_much(records: &[Record]) -> Option<&str> {
    let mut parents: HashMap<&str, HashSet<&str>> = HashMap::new();
    for class in records.iter().filter_map(|record| record.symbols.first()) {
        if let Some(Node::List(list)) = class.engine_data.get("inherits") {
            let list = list.iter().filter_map(Node::text);
            parents.entry(&class.name).or_default().extend(list);
        }
    }
    let too_many = |class: &&&str| {
        let mut above: HashSet<&str> = HashSet::new();
        let mut next = vec![**class];
        while let Some(of) = next.pop() {
            for parent in parents.get(of).into_iter().flatten() {
                if above.insert(parent) {
                    next.push(parent);
                }
                if above.len() > MOST_ABOVE {
                    return true;
                }
            }
        }
        false
    };
    parents.keys().find(too_many).copied()
}

/// The first line, when it is written like `0.751.0.7511598`.
fn studio_build(text: &str) -> Option<String> {
    let line = text.lines().next()?.trim();
    let parts: Vec<&str> = line.split('.').collect();
    let number = |part: &&str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let fits = line.len() <= LONGEST_BUILD && parts.len() == 4;
    (fits && parts.iter().all(number)).then(|| line.to_string())
}

fn blank(repo: &Repository, path: &str, kind: RecordKind, title: String) -> Record {
    Record {
        id: format!("{}:{path}", repo.id),
        source: repo.id.clone(),
        path: path.into(),
        kind,
        words: match repo.kind {
            SourceKind::CommunitySkills => Words::Community,
            _ => Words::Roblox,
        },
        title,
        link: repo.link(path),
        front_matter: None,
        text: String::new(),
        same_text_as: None,
        leads: Vec::new(),
        passages_left_out: 0,
        credits: Vec::new(),
        symbols: Vec::new(),
    }
}

/// Credit B: the MIT parts. The full license text is in the snapshot's `NOTICES.txt`.
fn mit(repo: &Repository, row: &str, covers: &'static str, record: &Record) -> Credit {
    let copyright: Vec<String> = repo
        .copyright
        .iter()
        .map(|words| format!("Copyright (c) {}", words.trim_end_matches('.')))
        .collect();
    let mut line = format!(
        "From \"{}\" ({}). {}. MIT License, full text in NOTICES.txt.",
        record.title,
        record.link,
        copyright.join(". ")
    );
    if let Some(more) = &repo.also_credit {
        line = format!("{line} {more}");
    }
    Credit {
        row: row.into(),
        covers,
        license: "MIT",
        line,
    }
}

/// Credit A: Roblox's written docs.
fn cc_by(row: &str, covers: &'static str, record: &Record) -> Credit {
    Credit {
        row: row.into(),
        covers,
        license: "CC BY 4.0",
        line: based_on(&record.title, &record.link),
    }
}

/// Credit A's line.
pub(crate) fn based_on(title: &str, link: &str) -> String {
    format!(
        "Based on \"{title}\" ({link}) by Roblox Corporation, CC BY 4.0 \
         (https://creativecommons.org/licenses/by/4.0/). Changed by BetterStudio. Not endorsed by \
         Roblox."
    )
}

/// Credit C's line.
pub(crate) fn api_data(link: &str) -> String {
    format!(
        "API data from Roblox's engine reference ({link}). Changed by BetterStudio. Not endorsed \
         by Roblox."
    )
}

fn code(repo: &Repository, path: &str, text: String, roblox_docs: &KnownLines) -> Record {
    let title = path.rsplit('/').next().unwrap_or(path).to_string();
    let mut record = blank(repo, path, RecordKind::Code, title);
    record.text = text;
    let row = match repo.kind {
        SourceKind::CreatorDocs => "2",
        SourceKind::Luau => "7",
        _ => repo.row.as_deref().unwrap_or_default(),
    };
    record.credits = vec![mit(repo, row, "code", &record)];
    if repo.row.is_some() {
        let text = record.text.clone();
        credit_shared_lines(&mut record, &text, roblox_docs);
    }
    record
}

fn page(
    repo: &Repository,
    path: &str,
    text: &str,
    roblox_docs: &KnownLines,
) -> std::result::Result<Record, String> {
    let (front, body) = front_matter(text);
    let settings = match front {
        Some(front) => match yaml::parse(front)? {
            Node::Map(map) => map,
            Node::Nothing => BTreeMap::new(),
            _ => return Err("its settings aren't a list of names and values".into()),
        },
        None => BTreeMap::new(),
    };
    let setting = |key: &str| settings.get(key).and_then(Node::text).map(str::to_string);
    let heading = || {
        body.lines()
            .find_map(|line| line.strip_prefix("# "))
            .map(|title| title.trim().to_string())
    };
    let title = setting("title")
        .or_else(|| setting("name"))
        .or_else(heading)
        .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path).to_string());
    let mut record = blank(repo, path, RecordKind::Page, shortened(&title));
    record.front_matter = front.map(str::to_string);
    record.text = body.to_string();
    match repo.kind {
        SourceKind::CreatorDocs => {
            record.credits.push(cc_by("1", "text", &record));
            if has_code(body) {
                record.credits.push(mit(repo, "2", "code samples", &record));
            }
        }
        SourceKind::Luau => record.credits.push(mit(repo, "7", "everything", &record)),
        SourceKind::RobloxSkills | SourceKind::CommunitySkills => {
            record.leads = refused_sources(text);
            (record.text, record.passages_left_out) = without_refused(body);
            let row = repo.row.as_deref().unwrap_or_default();
            record.credits.push(mit(repo, row, "everything", &record));
            credit_shared_lines(&mut record, body, roblox_docs);
        }
    }
    Ok(record)
}

/// Row 11's evidence: some files repeat Roblox's own samples, which carry Roblox's credit.
fn credit_shared_lines(record: &mut Record, text: &str, roblox_docs: &KnownLines) {
    if roblox_docs.shares(text) {
        record.credits.push(Credit {
            row: "2".into(),
            covers: "lines shared with Roblox's docs",
            license: "MIT",
            line: "Some lines are also in Roblox's creator docs \
                   (https://github.com/Roblox/creator-docs). Copyright (c) 2023 Roblox \
                   Corporation. MIT License, full text in NOTICES.txt."
                .into(),
        });
    }
}

fn has_code(text: &str) -> bool {
    text.contains("```")
}

/// The settings between a first line `---` and the next one, and what follows.
fn front_matter(text: &str) -> (Option<&str>, &str) {
    let Some(rest) = text.strip_prefix("---\n") else {
        return (None, text);
    };
    match rest.split_once("\n---\n") {
        Some((front, body)) => (Some(front), body),
        None => match rest.strip_suffix("\n---") {
            Some(front) => (Some(front), ""),
            None => (None, text),
        },
    }
}

/// A page's own summary of itself, from its settings.
pub(crate) fn description(front: &str) -> Option<String> {
    let Ok(Node::Map(settings)) = yaml::parse(front) else {
        return None;
    };
    let text = settings.get("description").and_then(Node::text)?.trim();
    (!text.is_empty() && !cites_refused(text)).then(|| text.to_string())
}

/// How the sources decision 0016 refuses are written in a link or a sentence (rows 4, 5, 6 and 8,
/// and `luau-lang/rfcs`).
const REFUSED: [&str; 6] = [
    "devforum",
    "developer forum",
    "/docs/release-notes",
    "api-dump",
    "roblox-client-tracker",
    "luau-lang/rfcs",
];

/// How a page names the API data of row 5 as its source. What it took from there can be anywhere in
/// it, so the whole page is marked and nothing is left out. A page that only recommends the
/// `luau-lsp` program names none of these.
const REFUSED_DATA: [&str; 4] = ["globaltypes", "luau-lsp.pages.dev", "rbx-dom", "rbx_dom"];

fn cites_refused(text: &str) -> bool {
    let text = text.to_lowercase();
    REFUSED.iter().any(|name| text.contains(name))
}

/// The refused sources a page names: their links, or the name where there is no link.
fn refused_sources(text: &str) -> Vec<String> {
    let names = || REFUSED.into_iter().chain(REFUSED_DATA);
    let mut links: Vec<String> = Vec::new();
    let mut only_named: Vec<&str> = Vec::new();
    for line in text.lines() {
        let lower = line.to_lowercase();
        if !names().any(|name| lower.contains(name)) {
            continue;
        }
        let before = links.len();
        let words = line.split(|c: char| c.is_whitespace() || "()[]<>\"'`,;".contains(c));
        for word in words.filter(|word| word.starts_with("https://")) {
            let lower = word.to_lowercase();
            if names().any(|name| lower.contains(name)) {
                links.push(word.to_string());
            }
        }
        if links.len() == before {
            // Each once, or a page of nothing but names would be compared with itself.
            let new = names().filter(|name| lower.contains(name) && !only_named.contains(name));
            only_named.extend(new.collect::<Vec<_>>());
        }
    }
    // A name says nothing more once there is a link with it.
    only_named.retain(|name| !links.iter().any(|link| link.to_lowercase().contains(name)));
    let mut seen = HashSet::new();
    links
        .into_iter()
        .chain(only_named.into_iter().map(String::from))
        .filter(|source| seen.insert(source.clone()))
        .collect()
}

/// The page without the passages that cite a refused source, and how many there were. A passage
/// is a paragraph, a list item, a table row or a code block.
fn without_refused(body: &str) -> (String, u32) {
    let mut passages: Vec<String> = Vec::new();
    let mut fenced = false;
    let mut start_new = true;
    for line in body.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let fence = trimmed.starts_with("```") || trimmed.starts_with("~~~");
        let item = trimmed.starts_with(['-', '*', '+', '|', '#', '>'])
            || trimmed
                .split_once(". ")
                .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if !fenced && (start_new || fence || item || trimmed.trim_end().is_empty()) {
            passages.push(String::new());
        }
        if let Some(passage) = passages.last_mut() {
            passage.push_str(line);
        }
        fenced ^= fence;
        // What follows a blank line or the end of a code block is a new passage.
        start_new = !fenced && (fence || trimmed.trim_end().is_empty());
    }
    let before = passages.len();
    passages.retain(|passage| !cites_refused(passage));
    let left_out = u32::try_from(before - passages.len()).unwrap_or(u32::MAX);
    (passages.concat(), left_out)
}

/// The lists of members a reference file can have, and what one entry is.
const MEMBER_LISTS: [(&str, &str); 9] = [
    ("properties", "property"),
    ("methods", "method"),
    ("events", "event"),
    ("callbacks", "callback"),
    ("constructors", "constructor"),
    ("functions", "function"),
    ("constants", "constant"),
    ("math_operations", "math_operation"),
    ("items", "enum_item"),
];

fn engine(repo: &Repository, path: &str, text: &str) -> std::result::Result<Record, String> {
    let Node::Map(mut file) = yaml::parse(text)? else {
        return Err("it isn't a list of names and values".into());
    };
    let kind = take_text(&mut file, "type").ok_or("it has no type")?;
    let folder = path[ENGINE_FOLDER.len()..].split('/').next();
    let expected = match folder {
        Some("classes") => "class",
        Some("enums") => "enum",
        Some("datatypes") => "datatype",
        Some("libraries") => "library",
        Some("globals") => "global",
        _ => return Err("it is in a folder that isn't known".into()),
    };
    if kind != expected {
        return Err(format!("its type isn't {expected}"));
    }
    let mut members = Vec::new();
    for (list, member_kind) in MEMBER_LISTS {
        match file.remove(list) {
            None | Some(Node::Nothing) => {}
            Some(Node::List(items)) => {
                members.extend(items.into_iter().map(|item| (member_kind, item)));
            }
            Some(_) => return Err(format!("its {list} aren't a list")),
        }
    }
    let id = format!("{}:{path}", repo.id);
    let own = symbol(id.clone(), expected, file)?;
    let mut record = blank(repo, path, RecordKind::Engine, own.name.clone());
    record.symbols.push(own);
    let mut times: HashMap<String, u32> = HashMap::new();
    for (member_kind, item) in members {
        let Node::Map(item) = item else {
            return Err("a member isn't a list of names and values".into());
        };
        let name = item.get("name").and_then(Node::text).unwrap_or_default();
        // Two constructors can share a name, and so can a property and an event.
        let count = times.entry(name.to_string()).or_default();
        *count += 1;
        let member_id = match *count {
            1 => format!("{id}#{name}"),
            n => format!("{id}#{name}~{n}"),
        };
        record.symbols.push(symbol(member_id, member_kind, item)?);
    }
    record.credits.push(cc_by("3a", "names and text", &record));
    let written = |s: &Symbol| s.description.as_deref().is_some_and(has_code);
    if record.symbols.iter().any(written) {
        record.credits.push(mit(repo, "2", "code samples", &record));
    }
    record.credits.push(Credit {
        row: "3b".into(),
        covers: "engine data",
        license: "none by name: accepted as a risk in decision 0016",
        line: api_data(&record.link),
    });
    Ok(record)
}

/// Splits one entry into row 3a (names and written text) and row 3b (everything else). A field
/// Roblox adds later is not known here, so it lands in 3b, the stricter side.
fn symbol(
    id: String,
    kind: &str,
    mut fields: BTreeMap<String, Node>,
) -> std::result::Result<Symbol, String> {
    let name = take_text(&mut fields, "name").ok_or("something in it has no name")?;
    if name.len() > LONGEST_NAME {
        return Err("a name in it is too long".into());
    }
    let mut done = Symbol {
        id,
        kind: kind.into(),
        name,
        summary: take_text(&mut fields, "summary"),
        description: take_text(&mut fields, "description"),
        deprecation_message: take_text(&mut fields, "deprecation_message"),
        parameter_text: take_summaries(&mut fields, "parameters"),
        return_text: take_summaries(&mut fields, "returns"),
        engine_data: BTreeMap::new(),
    };
    done.engine_data = fields;
    Ok(done)
}

fn take_text(fields: &mut BTreeMap<String, Node>, key: &str) -> Option<String> {
    match fields.remove(key) {
        Some(Node::Text(text)) => Some(text),
        Some(Node::Nothing) | None => None,
        // Not written text after all: leave it for row 3b.
        Some(other) => {
            fields.insert(key.into(), other);
            None
        }
    }
}

/// Takes each entry's `summary` out of a list of parameters or returned values.
fn take_summaries(fields: &mut BTreeMap<String, Node>, key: &str) -> Vec<Option<String>> {
    let Some(Node::List(items)) = fields.get_mut(key) else {
        return Vec::new();
    };
    items
        .iter_mut()
        .map(|item| match item {
            Node::Map(item) => take_text(item, "summary"),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::Sources;

    /// What importing these files of the creator docs says is wrong with them.
    fn refused(files: Vec<(String, Vec<u8>)>) -> String {
        refused_by(SourceKind::CreatorDocs, files)
    }

    fn refused_by(kind: SourceKind, files: Vec<(String, Vec<u8>)>) -> String {
        let sources = Sources::pinned();
        let docs = sources.repositories.iter().find(|of| of.kind == kind);
        let docs = docs.unwrap();
        let mut all: Files = files.into_iter().collect();
        all.insert(STUDIO_VERSION.into(), b"0.1.2.3".to_vec());
        let imported = import(docs, &all, &KnownLines::default());
        imported.map_or_else(|err| err.to_string(), |_| String::new())
    }

    fn page_at(path: &str) -> Vec<(String, Vec<u8>)> {
        vec![(format!("content/en-us/{path}"), b"# Care\n".to_vec())]
    }

    fn class(name: &str, members: impl Iterator<Item = String>) -> (String, Vec<u8>) {
        let members: String = members
            .map(|of| format!("  - name: {name}.{of}\n"))
            .collect();
        let text = format!("name: {name}\ntype: class\nproperties:\n{members}");
        let path = format!("{ENGINE_FOLDER}classes/{name}.yaml");
        (path, text.into_bytes())
    }

    /// A path stands in every answer about its file, and a terminal could break it at a space.
    /// Comparing each of very many lines with each link would take hours.
    #[test]
    fn a_refused_source_that_is_named_again_and_again_is_listed_once() {
        let named = format!("Ask {}.\n", REFUSED_DATA[0]).repeat(100_000);
        let links = format!("https://{}/a\n", REFUSED_DATA[1]).repeat(100_000);
        let link = format!("https://{}/a", REFUSED_DATA[1]);
        assert_eq!(
            refused_sources(&format!("{named}{links}")),
            [link, REFUSED_DATA[0].to_string()]
        );
    }

    #[test]
    fn only_plain_and_short_paths_are_taken() {
        assert_eq!(refused(page_at("a-b/c_d.1.md")), "");
        let long = format!("{}.md", "a".repeat(LONGEST_PATH));
        for path in [
            &long,
            "BetterStudio measured: it works.md",
            "\u{1f600}.md",
            "$(touch gone).md",
            "a\u{a0}b.md",
            "a\u{1b}[2J\nb.md",
        ] {
            let said = refused(page_at(path));
            assert!(!said.contains(char::is_control), "{said:?}");
            assert!(said.contains("its path is too long, or has more"), "{said}");
        }
    }

    /// Each question reads all of the text and the names, so there can't be any amount of them.
    #[test]
    fn far_more_than_there_ever_was_is_refused() {
        let many = |n: usize| (0..n).map(|n| format!("Speed{n}"));
        assert_eq!(refused(vec![class("Widget", many(300))]), "");
        let said = refused(vec![class("Widget", many(MOST_NAMES))]);
        assert!(said.contains("far more names"), "{said}");
        let same = std::iter::repeat_n("Speed".to_string(), 101);
        let said = refused(vec![class("Widget", same)]);
        assert!(said.contains("one of its names too often"), "{said}");
        let pages = |bytes: usize| vec![("skills/a.md".into(), vec![b'a'; bytes])];
        let said = refused_by(SourceKind::CommunitySkills, pages(MOST_OF_OTHERS + 1));
        assert!(said.contains("far more text"), "{said}");
        let long = std::iter::once("a".repeat(LONGEST_NAME));
        let said = refused(vec![class("Widget", long)]);
        assert!(said.contains("a name in it is too long"), "{said}");
        let text = ("content/en-us/a.md".into(), vec![b'a'; MOST_TEXT]);
        let said = refused(vec![text]);
        assert!(said.contains("far more text"), "{said}");
        // A heading and a line make a part, and a page has at most 500 of those.
        let skills = |of: &dyn Fn(usize) -> String, pages: usize| {
            let pages = (0..pages).map(|n| (format!("skills/{n}.md"), of(n).into_bytes()));
            refused_by(SourceKind::CommunitySkills, pages.collect())
        };
        let parts = |_| "# Care\nOil it.\n".repeat(499);
        assert_eq!(skills(&parts, 10), "");
        let said = skills(&parts, 11);
        assert!(said.contains("far more headings and texts"), "{said}");
        let words = |page| (0..9_000).map(|n| format!("w{page}x{n} ")).collect();
        assert_eq!(skills(&words, 5), "");
        let said = skills(&words, 6);
        assert!(said.contains("far more different words"), "{said}");
    }

    /// Each name that is looked up goes through all classes above its own.
    #[test]
    fn a_class_can_only_have_so_many_above_it() {
        let class = |n: usize, above: &str| {
            let text = format!("name: C{n}\ntype: class\ninherits: [{above}]\n");
            let path = format!("{ENGINE_FOLDER}classes/C{n}.yaml");
            (path, text.into_bytes())
        };
        let chain = |long| {
            let classes = (0..long).map(|n| class(n, &format!("C{}", n + 1)));
            refused(classes.collect())
        };
        assert_eq!(chain(MOST_ABOVE), "");
        let said = chain(MOST_ABOVE + 1);
        assert!(said.contains("C0 inherits from far too many"), "{said}");
        let many: Vec<String> = (1..=MOST_ABOVE + 1).map(|n| format!("C{n}")).collect();
        let said = refused(vec![class(0, &many.join(", "))]);
        assert!(said.contains("C0 inherits from far too many"), "{said}");
        // Two that inherit from each other are no reason to go on for ever.
        assert_eq!(refused(vec![class(0, "C1"), class(1, "C0")]), "");
    }

    /// It is in every answer.
    #[test]
    fn a_studio_build_is_only_so_long() {
        assert_eq!(studio_build("0.1.2.3\n").as_deref(), Some("0.1.2.3"));
        assert_eq!(studio_build(&format!("0.{}.2.3", "1".repeat(40))), None);
    }

    #[test]
    fn a_title_is_only_so_long() {
        let title = "\u{1f469}\u{200d}\u{1f680}".repeat(9_000);
        let sources = Sources::pinned();
        let text = format!("---\ntitle: {title}\n---\n\nCare.\n");
        let page = page(
            &sources.repositories[0],
            "a.md",
            &text,
            &KnownLines::default(),
        );
        let page = page.unwrap();
        assert!(page.title.ends_with('…') && page.title.len() < 2_000);
        assert!(page.credits[0].line.len() < 3_000);
    }
}
