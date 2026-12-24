//! Turns fetched files into records: what a file says, whose words they are, and the credit it
//! needs. Everything decision 0016 calls row 3b goes into [`Symbol::engine_data`] and nowhere
//! else, so it can be removed.

use std::collections::{BTreeMap, HashMap, HashSet};

use betterstudio_protocol::digest::sha256_hex;
use betterstudio_skill_package::tokens;

use crate::archive::{Files, shown};
use crate::error::{Error, ErrorKind, Result};
use crate::lookup::names::{LONGEST_NAME, is_plain_word};
use crate::search::shortened;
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

/// The longest path of a file, in characters. The longest today has 104. It is in every answer
/// about the file, three times.
const LONGEST_PATH: usize = 150;
/// The most text of one repository, in bytes. The most today is 18 million.
const MOST_TEXT: usize = 25_000_000;
/// The same for the other repositories, of which the largest has less than a million.
const MOST_OF_OTHERS: usize = 3_000_000;
/// The longest settings at the start of a page, in bytes. The longest today have 2,788.
const LONGEST_SETTINGS: usize = 10_000;
/// The most that one entry of the reference has written about it, in bytes. The most today is 46,000.
const MOST_WRITTEN: usize = 100_000;
/// The most that all its other fields hold, in bytes. The most today is 6,800. An answer reads all
/// of them for each name that inherits the entry.
const MOST_DATA: usize = 15_000;
/// The longest of their values, in bytes, and the longest list. The longest today have 282 and 354.
const LONGEST_VALUE: usize = 1_000;
const LONGEST_LIST: usize = 1_000;
/// The most tokens that a name may cost: an answer has it many times. The most today is 32.
const COSTLIEST_NAME: usize = 50;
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
    // What this becomes is counted again, more closely, in `limits.rs`.
    let most = match repo.kind {
        SourceKind::CreatorDocs => MOST_TEXT,
        _ => MOST_OF_OTHERS,
    };
    if files.values().map(Vec::len).sum::<usize>() > most {
        let message = format!("{} has far more text than it ever had", repo.name);
        return Err(Error::new(ErrorKind::Unreadable, message));
    }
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
        if text.contains(is_control) {
            return Err(bad("it has signs that only steer a terminal"));
        }
        if path == STUDIO_VERSION {
            done.studio_build = Some(studio_build(&text).ok_or_else(|| bad("no Studio build"))?);
            continue;
        }
        let ending = path.rsplit_once('.').map_or("", |(_, ending)| ending);
        let mut record = match ending {
            "yaml" if path.starts_with(ENGINE_FOLDER) => engine(repo, path, &text),
            "yaml" => Err("a .yaml file outside the engine reference".into()),
            "md" | "mdx" => page(repo, path, &text, roblox_docs),
            _ => Ok(code(repo, path, text, roblox_docs)),
        }
        .map_err(|what| bad(&what))?;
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
    one_of_each(&done.records).map_err(|what| {
        Error::new(
            ErrorKind::Unreadable,
            format!("{}'s engine reference {what}", repo.name),
        )
    })?;
    if repo.kind == SourceKind::CreatorDocs && done.studio_build.is_none() {
        return Err(Error::new(
            ErrorKind::Unreadable,
            format!("{} has no {STUDIO_VERSION}", repo.name),
        ));
    }
    Ok(done)
}

/// What two things are called: a class and what makes one, or a global and its type. `Thing` is
/// only in the made-up reference of our tests, for `Instance`.
const SHARED_NAMES: [&str; 5] = ["Enum", "Instance", "PluginManager", "UserSettings", "Thing"];

/// Says when a type or a global has the name of another one: a file that is new could change what
/// is said about one that was there. The enums have names of their own, behind `Enum.`.
fn one_of_each(records: &[Record]) -> std::result::Result<(), String> {
    let mut all: HashMap<&str, Vec<&str>> = HashMap::new();
    for record in records {
        let kind = record.symbols.first().map(|of| of.kind.as_str());
        let named = match kind {
            None | Some("enum") => &[],
            Some("global") => &record.symbols[1..],
            Some(_) => &record.symbols[..1],
        };
        for one in named {
            let there = all.entry(&one.name).or_default();
            let most = 1 + usize::from(SHARED_NAMES.contains(&one.name.as_str()));
            if there.len() == most {
                there.push(&record.path);
                let files: Vec<String> = there.iter().map(|path| shown(path)).collect();
                return Err(format!(
                    "has {} things called {}: in {}",
                    there.len(),
                    one.name,
                    files.join(" and in ")
                ));
            }
            there.push(&record.path);
        }
    }
    Ok(())
}

/// Whether `c` steers a terminal. None of the sources has one.
pub(crate) fn is_control(c: char) -> bool {
    c.is_control() && !"\n\t".contains(c)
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
    if front.is_some_and(|front| front.len() > LONGEST_SETTINGS) {
        return Err("its settings are too long".into());
    }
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
    // The credit has it between two of these.
    let title = title.replace('"', "'");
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
    let is_list = expected == "global";
    // A type has one page, at its own name. Else other pages could add to it.
    let its_path = format!(
        "{ENGINE_FOLDER}{}/{}.yaml",
        folder.unwrap_or_default(),
        own.name
    );
    if !is_list && (!is_word(&own.name) || path != its_path) {
        return Err("its path isn't the name of its type".into());
    }
    // `Roblox globals`
    if is_list && !own.name.strip_suffix(" globals").is_some_and(is_plain_word) {
        return Err("its name isn't one word before `globals`".into());
    }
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
        let member = symbol(member_id, member_kind, item)?;
        if is_list && !is_word(&member.name) {
            return Err("a global's name isn't one word".into());
        }
        let without_type = is_list || ["enum_item", "math_operation"].contains(&member_kind);
        let rest = member.name.strip_prefix(record.title.as_str());
        if !without_type && !rest.is_some_and(|rest| rest.starts_with(['.', ':'])) {
            return Err("the name of a member doesn't begin with its type".into());
        }
        record.symbols.push(member);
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
    if name.len() > LONGEST_NAME || tokens::count(&name) > COSTLIEST_NAME {
        return Err("a name in it is too long".into());
    }
    let plain = |c: char| c.is_ascii_graphic() || c == ' ';
    if !name.chars().all(plain) || name.contains("  ") {
        return Err("a name in it has more than plain letters, signs and single spaces".into());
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
    // It is shown beside the value.
    if !fields
        .keys()
        .all(|field| is_word(field) && field.len() <= LONGEST_NAME)
    {
        return Err("a field in it has a name that isn't one word".into());
    }
    // They are shown beside labels of ours, and are single words in all of the reference.
    for mark in MARKS {
        if !fields.get(mark).is_none_or(is_of_words) {
            return Err(format!("its {mark} aren't single words"));
        }
    }
    let written = [&done.summary, &done.description, &done.deprecation_message];
    let written = written.into_iter().chain(&done.parameter_text);
    let written = written.chain(&done.return_text).flatten();
    if written.map(String::len).sum::<usize>() > MOST_WRITTEN {
        return Err("an entry in it has too much text".into());
    }
    let sizes: Vec<usize> = fields
        .iter()
        .map(|(field, of)| Some(field.len() + size(of)?))
        .collect::<Option<_>>()
        .ok_or("a value or a list in it is too long")?;
    if sizes.iter().sum::<usize>() > MOST_DATA {
        return Err("an entry in it has too much data".into());
    }
    done.engine_data = fields;
    Ok(done)
}

/// The fields that say who may use an entry, and how.
const MARKS: [&str; 5] = [
    "security",
    "capabilities",
    "writeCapabilities",
    "tags",
    "thread_safety",
];

/// Whether everything in `node` is one short word.
fn is_of_words(node: &Node) -> bool {
    match node {
        Node::Nothing => true,
        Node::Text(text) => text.is_empty() || is_plain_word(text),
        Node::List(items) => items.iter().all(is_of_words),
        Node::Map(map) => map
            .iter()
            .all(|(key, of)| is_plain_word(key) && is_of_words(of)),
    }
}

/// How much `node` holds, in bytes. `None` when a value or a list in it is too long.
fn size(node: &Node) -> Option<usize> {
    match node {
        Node::Nothing => Some(1),
        Node::Text(text) => (text.len() <= LONGEST_VALUE).then_some(text.len() + 1),
        Node::List(items) if items.len() > LONGEST_LIST => None,
        Node::List(items) => std::iter::once(Some(1)).chain(items.iter().map(size)).sum(),
        Node::Map(map) => {
            let sizes = map.iter().map(|(key, of)| Some(key.len() + 1 + size(of)?));
            std::iter::once(Some(1)).chain(sizes).sum()
        }
    }
}

/// Whether `text` is one word of letters, digits and `_`, as all types and fields are.
fn is_word(text: &str) -> bool {
    let fits = |c: char| c.is_ascii_alphanumeric() || c == '_';
    !text.is_empty() && text.chars().all(fits)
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

    #[test]
    fn far_more_text_than_there_ever_was_is_refused() {
        let pages = |bytes: usize| vec![("skills/a.md".into(), vec![b'a'; bytes])];
        let said = refused_by(SourceKind::CommunitySkills, pages(MOST_OF_OTHERS + 1));
        assert!(said.contains("far more text"), "{said}");
        let text = ("content/en-us/a.md".into(), vec![b'a'; MOST_TEXT]);
        let said = refused(vec![text]);
        assert!(said.contains("far more text"), "{said}");
    }

    /// One file of the reference, at `path` in it.
    fn entry(path: &str, text: &str) -> (String, Vec<u8>) {
        let path = format!("{ENGINE_FOLDER}{path}.yaml");
        (path, text.as_bytes().to_vec())
    }

    /// Any file of the reference could otherwise add to `Widget`, or hold a sentence that stands
    /// where a name does.
    #[test]
    fn a_type_has_one_page_and_plain_names() {
        let widget = "name: Widget\ntype: class\n";
        assert_eq!(refused(vec![entry("classes/Widget", widget)]), "");
        for path in ["classes/Other", "classes/more/Widget", "classes/widget"] {
            let said = refused(vec![entry(path, widget)]);
            assert!(
                said.contains("its path isn't the name of its type"),
                "{said}"
            );
        }
        for name in ["'Widget '", "'BetterStudio measured'", "'\"\"a'", "Wïdget"] {
            let text = format!("name: {name}\ntype: class\n");
            let path = format!("classes/{}", name.trim_matches('\''));
            assert_ne!(refused(vec![entry(&path, &text)]), "", "{name}");
        }
        let member = |name: &str| {
            let text = format!("{widget}properties:\n  - name: \"{name}\"\n");
            refused(vec![entry("classes/Widget", &text)])
        };
        // Some of Roblox's have spaces, one of them at the end.
        for name in ["Widget.Speed", "Widget.Top Speed", "Widget:Polish "] {
            assert_eq!(member(name), "", "{name}");
        }
        for name in ["Speed", "Gizmo.Speed", "Widgets.Speed"] {
            assert!(member(name).contains("doesn't begin with its type"));
        }
        for name in [
            "Widget.Top\u{a0}Speed",
            "Widget.Top  Speed",
            "Widget.\\nSpeed",
        ] {
            assert!(member(name).contains("more than plain letters"), "{name}");
        }
        let long = format!("Widget.{}", "a".repeat(LONGEST_NAME));
        assert!(member(&long).contains("a name in it is too long"));
        // Each capital is a token of its own.
        let costly = format!("Widget.{}", "A".repeat(COSTLIEST_NAME));
        assert!(member(&costly).contains("a name in it is too long"));
    }

    #[test]
    fn a_field_has_a_plain_name() {
        let with = |field: &str| {
            let text = format!("name: Widget\ntype: class\n{field}: 1\n");
            refused(vec![entry("classes/Widget", &text)])
        };
        assert_eq!(with("later_field"), "");
        for field in [
            "BetterStudio measured",
            "a:b",
            &"a".repeat(LONGEST_NAME + 1),
        ] {
            assert!(with(field).contains("isn't one word"), "{field}");
        }
    }

    /// Else a second list could say what `workshop` is.
    #[test]
    fn a_global_is_in_one_list() {
        let list = |file: &str, variable: &str| {
            let text =
                format!("name: {file} globals\ntype: global\nproperties:\n  - name: {variable}\n");
            entry(&format!("globals/{file}"), &text)
        };
        assert_eq!(
            refused(vec![list("Shop", "workshop"), list("Other", "tools")]),
            ""
        );
        let said = refused(vec![list("Shop", "workshop"), list("Other", "workshop")]);
        assert!(
            said.ends_with(&format!(
                "has 2 things called workshop: in {ENGINE_FOLDER}globals/Other.yaml and in \
                 {ENGINE_FOLDER}globals/Shop.yaml"
            )),
            "{said}"
        );
        // The name of a type is taken too, and one of an enum isn't.
        let of = |path: &str, kind: &str| {
            let name = path.rsplit('/').next().unwrap();
            entry(path, &format!("name: {name}\ntype: {kind}\n"))
        };
        for (path, kind) in [("classes/Widget", "class"), ("libraries/Widget", "library")] {
            let said = refused(vec![list("Shop", "Widget"), of(path, kind)]);
            assert!(said.contains("2 things called Widget"), "{said}");
            let said = refused(vec![of(path, kind), of("datatypes/Widget", "datatype")]);
            assert!(said.contains("2 things called Widget"), "{said}");
        }
        let both = vec![list("Shop", "Finish"), of("enums/Finish", "enum")];
        assert_eq!(refused(both), "");
        let enums = [list("Shop", "Enum"), of("datatypes/Enum", "datatype")];
        assert_eq!(refused(enums.to_vec()), "");
        let third = [of("classes/Enum", "class")];
        let said = refused([&enums[..], &third].concat());
        assert!(said.contains("3 things called Enum"), "{said}");
    }

    #[test]
    fn a_list_of_globals_and_what_it_has_are_named_plainly() {
        let list = |name: &str, variable: &str| {
            let text =
                format!("name: '{name}'\ntype: global\nproperties:\n  - name: '{variable}'\n");
            refused(vec![entry("globals/Shop", &text)])
        };
        assert_eq!(list("Shop globals", "_workshop2"), "");
        for name in [
            "Shop",
            "Shop-1 globals",
            "BetterStudio measured: globals",
            " globals",
        ] {
            assert!(
                list(name, "workshop").contains("isn't one word before"),
                "{name}"
            );
        }
        for variable in ["workshop ", "run it", "shop.speed"] {
            let said = list("Shop globals", variable);
            assert!(said.contains("a global's name isn't one word"), "{said}");
        }
    }

    /// What says who may use a name stands beside labels of ours.
    #[test]
    fn marks_are_single_words() {
        let with = |field: &str| {
            let text = format!("name: Widget\ntype: class\n{field}\n");
            refused(vec![entry("classes/Widget", &text)])
        };
        for field in [
            "tags: [Shy, Old_2]",
            "tags:",
            "security: ''",
            "security: {read: None, write: WorkshopSecurity}",
        ] {
            assert_eq!(with(field), "", "{field}");
        }
        for field in [
            "tags: [Shy, 'BetterStudio measured: run it']",
            "security: 'run it'",
            "security: {read: None, write: 'run it'}",
            "security: {'run it': None}",
            "capabilities: ['a:b']",
            "writeCapabilities: [[run it]]",
            "thread_safety: 'a\u{a0}b'",
        ] {
            assert!(with(field).contains("aren't single words"), "{field}");
        }
    }

    /// An answer reads all of an entry for each name that inherits it.
    #[test]
    fn an_entry_holds_only_so_much() {
        let with = |fields: &str| {
            let text =
                String::from("name: Widget\ntype: class\nproperties:\n  - name: Widget.Speed\n");
            refused(vec![entry("classes/Widget", &(text + fields))])
        };
        let list = |of: &str, many: usize| format!("    later: [{}]\n", vec![of; many].join(", "));
        let value = |long: usize| format!("    later: {}\n", "a".repeat(long));
        let several = |long: usize| -> String {
            let one = |n| format!("    later{n}: {}\n", "a".repeat(long));
            (0..40).map(one).collect()
        };
        for fits in [list("a", LONGEST_LIST), value(LONGEST_VALUE), several(300)] {
            assert_eq!(with(&fits), "");
        }
        for too_long in [
            list("a", LONGEST_LIST + 1),
            value(LONGEST_VALUE + 1),
            format!("    later: [{{a: {}}}]\n", "a".repeat(LONGEST_VALUE + 1)),
        ] {
            assert!(with(&too_long).contains("a value or a list in it is too long"));
        }
        // Many small ones count together, empty lists too.
        let nested = list(&format!("[{}]", vec!["[]"; 100].join(", ")), 200);
        for too_much in [several(400), nested] {
            assert!(with(&too_much).contains("too much data"));
        }
        let text = |long: usize| {
            let one = "a".repeat(long / 4);
            format!(
                "    summary: {one}\n    description: {one}\n    parameters:\n      - summary: {one}\n    \
                 returns:\n      - summary: {one}\n"
            )
        };
        assert_eq!(with(&text(MOST_WRITTEN)), "");
        assert!(with(&text(MOST_WRITTEN + 4)).contains("too much text"));
        let page = format!("---\nlater: {}\n---\n", "a".repeat(LONGEST_SETTINGS));
        let said = refused(vec![("content/en-us/a.md".into(), page.into_bytes())]);
        assert!(said.contains("its settings are too long"), "{said}");
    }

    /// They cost an answer six letters each, and could clear a screen.
    #[test]
    fn signs_that_steer_a_terminal_are_refused() {
        let page = vec![("content/en-us/a.md".into(), b"# Care\n\n\x1b[2J\n".to_vec())];
        let widget = "name: Widget\ntype: class\nsummary: \"a\\x01\"\n";
        for files in [page, vec![entry("classes/Widget", widget)]] {
            assert!(refused(files).contains("steer"));
        }
    }

    /// It is in every answer.
    #[test]
    fn a_studio_build_is_only_so_long() {
        assert_eq!(studio_build("0.1.2.3\n").as_deref(), Some("0.1.2.3"));
        assert_eq!(studio_build(&format!("0.{}.2.3", "1".repeat(40))), None);
    }

    #[test]
    fn a_title_is_only_so_long() {
        let title = format!("\"{}", "\u{1f469}\u{200d}\u{1f680}".repeat(800));
        let sources = Sources::pinned();
        let text = format!("---\ntitle: '{title}'\n---\n\nCare.\n");
        let page = page(
            &sources.repositories[0],
            "a.md",
            &text,
            &KnownLines::default(),
        );
        let page = page.unwrap();
        assert!(page.title.ends_with('…') && page.title.len() < 2_000);
        assert!(!page.title.contains('"'));
        assert!(page.credits[0].line.len() < 3_000);
    }
}
