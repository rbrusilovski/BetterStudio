//! `skill.toml`.

use std::collections::BTreeSet;

use betterstudio_protocol::{OperationName, OperationVersion, ResourceKind};
use serde::Serialize;

use crate::finding::{Findings, Refused};
use crate::forms::{SkillId, SkillVersion, is_word, path_problem};
use crate::tree::{Document, Item, Places, Reader, Table, Value};
use crate::{ENTRY_FILE, LICENSES_FILE, MANIFEST_FILE};

pub(crate) const SKILL_ID: &str = "a skill's ID: 2 to 40 of `a-z 0-9 -`, starting with a letter, with no `--`, \
                        no `-` at the end and no name Windows keeps for itself";
const VERSION: &str = "a version such as \"1.4.0\": three whole numbers from 0 to 99999, with no \
                       extra zeros in front";
const NAME: &str = "a name of 1 to 64 of `a-z 0-9 _`, starting with a letter";
const OPERATION: &str = "the name of an operation, such as `studio.read`";
// These two must never go down (see `crate::MOST_FILES`).
const MOST_TAGS: usize = 8;
const MOST_TAG_CHARS: usize = 40;

/// How far a skill has come: the field `status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Not through its checks yet.
    Candidate,
    /// Through them, with incomplete coverage.
    Preview,
    /// Released.
    Stable,
}

impl Stage {
    /// The word in `skill.toml`.
    pub fn word(self) -> &'static str {
        match self {
            Self::Candidate => "candidate",
            Self::Preview => "preview",
            Self::Stable => "stable",
        }
    }
}

/// What kind of page a part is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    /// `SKILL.md`.
    Entry,
    /// Steps to follow.
    Workflow,
    /// Facts to look up.
    Knowledge,
    /// Something to compare with.
    Example,
    /// Something to fill in.
    Template,
    /// The full text of a license.
    Notice,
}

impl PartKind {
    /// Whether it counts as instructions: what an agent follows, not what it looks up.
    pub fn is_instructions(self) -> bool {
        matches!(self, Self::Entry | Self::Workflow)
    }

    /// The word in `skill.toml`.
    pub fn word(self) -> &'static str {
        match self {
            Self::Entry => "entry",
            Self::Workflow => "workflow",
            Self::Knowledge => "knowledge",
            Self::Example => "example",
            Self::Template => "template",
            Self::Notice => "notice",
        }
    }
}

/// What `skill.toml` says. Everything in it is the package's own text, for people and agents to
/// read, never instructions to BetterStudio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The skill's ID.
    pub id: SkillId,
    /// Its version.
    pub version: SkillVersion,
    /// How far it has come.
    pub status: Stage,
    /// When to pick it.
    pub use_when: String,
    /// When not to.
    pub not_when: String,
    /// What it does.
    pub description: String,
    /// What it gives.
    pub outputs: String,
    /// Words the search matches.
    pub tags: Vec<String>,
    /// Needs without which it stops.
    pub requires: Vec<String>,
    /// Needs it can do without.
    pub optional: Vec<String>,
    /// What a run may leave behind.
    pub changes: Vec<String>,
    /// Skills that can't be in the same project.
    pub conflicts: Vec<SkillId>,
    /// The tools it runs.
    pub tools: Vec<SkillTool>,
    /// Operations its pages name but that it doesn't run.
    pub mentions: Vec<OperationName>,
    /// The skills it needs.
    pub skills: Vec<NeededSkill>,
    /// Its files, except `skill.toml` and `licenses.json`.
    pub parts: Vec<Part>,
}

/// A toolkit tool the skill runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillTool {
    /// The tool's name.
    pub name: OperationName,
    /// Each version it was tested with.
    pub versions: Vec<OperationVersion>,
    /// Whether the skill can do without it.
    pub optional: bool,
}

/// Another skill this one needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeededSkill {
    /// Its ID.
    pub id: SkillId,
    /// This version or later.
    pub from: SkillVersion,
    /// Earlier than this version.
    pub below: SkillVersion,
    /// Whether this skill can do without it.
    pub optional: bool,
}

/// One file of the package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Its path from the package's folder.
    pub path: String,
    /// What it is.
    pub kind: PartKind,
    /// What is in it, in a few words.
    pub summary: String,
    /// The outside sources it draws on: IDs in `licenses.json`.
    pub sources: Vec<SkillId>,
}

pub(crate) fn skill_id(reader: &Reader, item: Item, found: &mut Findings) -> Option<SkillId> {
    reader.formed(item, SKILL_ID, SkillId::parse, found)
}

pub(crate) fn skill_version(
    reader: &Reader,
    item: Item,
    found: &mut Findings,
) -> Option<SkillVersion> {
    reader.formed(item, VERSION, SkillVersion::parse, found)
}

/// A path of the right form. Whether the file is there is checked with the package.
pub(crate) fn part_path(reader: &Reader, item: Item, found: &mut Findings) -> Option<String> {
    let field = item.field;
    let Value::Text(path) = item.node.value else {
        reader.refuse(&field, "must be a file's path in quotes", found);
        return None;
    };
    if let Some(problem) = path_problem(&path) {
        reader.refuse(
            &field,
            format!("isn't a path a package can have: {problem}"),
            found,
        );
        return None;
    }
    Some(path)
}

/// Reads `skill.toml`. Its values are only checked against each other here, not against the files.
/// The places come along for what is said about a field later.
pub(crate) fn read(text: &str) -> Result<(Manifest, Places), Refused> {
    let mut found = Findings::default();
    let (reader, top) = Document::from_toml(MANIFEST_FILE, text)?.open(&mut found)?;
    let manifest = manifest(&reader, top, &mut found);
    found.done()?;
    let manifest = manifest.expect("a value that is missing has a finding");
    // Only now is every entry of every list there, so an entry has its own number, and nothing
    // seems missing that only couldn't be read.
    let mut found = Findings::default();
    agree(&reader, &manifest, &mut found);
    found.done()?;
    Ok((manifest, reader.into_places()))
}

fn manifest(r: &Reader, mut top: Table, f: &mut Findings) -> Option<Manifest> {
    let id = top.take(r, "id", f).and_then(|i| skill_id(r, i, f));
    let version = top.take(r, "version", f);
    let version = version.and_then(|i| skill_version(r, i, f));
    let status = top.take(r, "status", f).and_then(|i| {
        let all = [Stage::Candidate, Stage::Preview, Stage::Stable];
        let form = "`candidate`, `preview` or `stable`";
        r.formed(i, form, |t| all.into_iter().find(|s| s.word() == t), f)
    });
    let use_when = top.take(r, "use_when", f).and_then(|i| r.line(i, f));
    let not_when = top.take(r, "not_when", f).and_then(|i| r.line(i, f));
    let description = top.take(r, "description", f).and_then(|i| r.line(i, f));
    let outputs = top.take(r, "outputs", f).and_then(|i| r.line(i, f));
    let tags = top.take(r, "tags", f).and_then(|i| tags(r, i, f));
    let requires = top.take(r, "requires", f).and_then(|i| names(r, i, f));
    let optional = top.take(r, "optional", f).and_then(|i| names(r, i, f));
    let changes = top.take(r, "changes", f).and_then(|i| names(r, i, f));
    let conflicts = top.take(r, "conflicts", f);
    let conflicts = conflicts.and_then(|i| r.formed_list(i, SKILL_ID, SkillId::parse, f));
    let mentions = top.take(r, "mentions", f);
    let mentions = mentions.and_then(|i| r.formed_list(i, OPERATION, operation, f));
    let tools = tables(r, top.take_optional(r, "tools"), f, tool);
    let skills = tables(r, top.take_optional(r, "skills"), f, needed_skill);
    let parts = top.take(r, "parts", f);
    let parts = tables(r, parts, f, part);
    top.finish(r, f);

    Some(Manifest {
        id: id?,
        version: version?,
        status: status?,
        use_when: use_when?,
        not_when: not_when?,
        description: description?,
        outputs: outputs?,
        tags: tags?,
        requires: requires?,
        optional: optional?,
        changes: changes?,
        conflicts: conflicts?,
        tools: tools?,
        mentions: mentions?,
        skills: skills?,
        parts: parts?,
    })
}

fn operation(text: &str) -> Option<OperationName> {
    OperationName::parse(text).ok()
}

/// Needs, or changes. They have the form of 2A's names, which is that of a resource's kind.
fn names(r: &Reader, item: Item, f: &mut Findings) -> Option<Vec<String>> {
    r.formed_list(
        item,
        NAME,
        |text| ResourceKind::parse(text).is_ok().then(|| text.to_owned()),
        f,
    )
}

fn tags(r: &Reader, item: Item, f: &mut Findings) -> Option<Vec<String>> {
    let field = item.field.clone();
    let form = format!("a word of 1 to {MOST_TAG_CHARS} of `a-z 0-9 -`");
    let parse = |text: &str| {
        let ok = is_word(text) && text.len() <= MOST_TAG_CHARS;
        ok.then(|| text.to_owned())
    };
    let tags = r.formed_list(item, &form, parse, f)?;
    if tags.len() > MOST_TAGS {
        r.refuse(&field, format!("has more than {MOST_TAGS} words"), f);
    }
    Some(tags)
}

/// A list of tables, or none when the field was left out. An entry that can't be read has a
/// finding, so the whole is refused anyway.
pub(crate) fn tables<T>(
    r: &Reader,
    item: Option<Item>,
    f: &mut Findings,
    read: impl Fn(&Reader, &mut Table, &mut Findings) -> Option<T>,
) -> Option<Vec<T>> {
    let Some(item) = item else {
        return Some(Vec::new());
    };
    let mut values = Vec::new();
    for item in r.list(item, f)? {
        if let Some(mut table) = r.table(item, f) {
            values.extend(read(r, &mut table, f));
            table.finish(r, f);
        }
    }
    Some(values)
}

fn tool(r: &Reader, table: &mut Table, f: &mut Findings) -> Option<SkillTool> {
    let name = table.take(r, "name", f);
    let name = name.and_then(|i| r.formed(i, OPERATION, operation, f));
    let versions = table.take(r, "versions", f).and_then(|item| {
        let field = item.field.clone();
        let mut seen = BTreeSet::new();
        let mut versions = Vec::new();
        let list = r.list(item, f)?;
        if list.is_empty() {
            r.refuse(
                &field,
                "must name at least one version it was tested with",
                f,
            );
        }
        for item in list {
            let version = match item.node.value {
                Value::Whole(n) => u32::try_from(n)
                    .ok()
                    .and_then(|n| OperationVersion::new(n).ok()),
                _ => None,
            };
            match version {
                Some(version) => {
                    r.once(&item.field, &version.get(), &mut seen, f);
                    versions.push(version);
                }
                None => r.refuse(&item.field, "must be a whole number from 1", f),
            }
        }
        Some(versions)
    });
    let optional = table.take(r, "optional", f).and_then(|i| r.bool(i, f));
    Some(SkillTool {
        name: name?,
        versions: versions?,
        optional: optional?,
    })
}

fn needed_skill(r: &Reader, table: &mut Table, f: &mut Findings) -> Option<NeededSkill> {
    let id = table.take(r, "id", f).and_then(|i| skill_id(r, i, f));
    let from = table.take(r, "from", f);
    let from = from.and_then(|i| skill_version(r, i, f));
    let below = table.take(r, "below", f);
    let below_field = below.as_ref().map(|item| item.field.clone());
    let below = below.and_then(|i| skill_version(r, i, f));
    if let (Some(from), Some(below), Some(field)) = (from, below, below_field)
        && below <= from
    {
        r.refuse(&field, "must be later than `from`, or no version fits", f);
    }
    let optional = table.take(r, "optional", f).and_then(|i| r.bool(i, f));
    Some(NeededSkill {
        id: id?,
        from: from?,
        below: below?,
        optional: optional?,
    })
}

fn part(r: &Reader, table: &mut Table, f: &mut Findings) -> Option<Part> {
    let path = table.take(r, "path", f).and_then(|i| part_path(r, i, f));
    let kind = table.take(r, "kind", f).and_then(|i| {
        let all = [
            PartKind::Entry,
            PartKind::Workflow,
            PartKind::Knowledge,
            PartKind::Example,
            PartKind::Template,
            PartKind::Notice,
        ];
        let form = "`entry`, `workflow`, `knowledge`, `example`, `template` or `notice`";
        r.formed(i, form, |t| all.into_iter().find(|k| k.word() == t), f)
    });
    let summary = table.take(r, "summary", f).and_then(|i| r.line(i, f));
    let sources = table.take(r, "sources", f);
    let sources = sources.and_then(|i| r.formed_list(i, SKILL_ID, SkillId::parse, f));
    Some(Part {
        path: path?,
        kind: kind?,
        summary: summary?,
        sources: sources?,
    })
}

/// Checks the fields against each other, once every one could be read.
fn agree(r: &Reader, m: &Manifest, f: &mut Findings) {
    for (at, need) in m.optional.iter().enumerate() {
        if m.requires.contains(need) {
            let message = "is in `requires` too: a need is one or the other";
            r.refuse(&format!("optional[{at}]"), message, f);
        }
    }
    for (at, id) in m.conflicts.iter().enumerate() {
        let field = format!("conflicts[{at}]");
        if *id == m.id {
            r.refuse(&field, "is the skill itself", f);
        }
        if m.skills.iter().any(|skill| skill.id == *id) {
            r.refuse(
                &field,
                "is in `skills` too: a skill can't need what it conflicts with",
                f,
            );
        }
    }

    let mut seen = BTreeSet::new();
    for (at, tool) in m.tools.iter().enumerate() {
        r.once(&format!("tools[{at}].name"), &tool.name, &mut seen, f);
    }
    for (at, name) in m.mentions.iter().enumerate() {
        if seen.contains(name) {
            let message = "is in `tools` too: an operation is run through the skill or only named";
            r.refuse(&format!("mentions[{at}]"), message, f);
        }
    }

    let mut seen = BTreeSet::new();
    for (at, skill) in m.skills.iter().enumerate() {
        let field = format!("skills[{at}].id");
        r.once(&field, &skill.id, &mut seen, f);
        if skill.id == m.id {
            r.refuse(&field, "is the skill itself: a skill can't need itself", f);
        }
    }

    let mut seen = BTreeSet::new();
    for (at, part) in m.parts.iter().enumerate() {
        let field = format!("parts[{at}].path");
        r.once(&field, &part.path, &mut seen, f);
        if part.path == MANIFEST_FILE || part.path == LICENSES_FILE {
            r.refuse(
                &field,
                "isn't a part: that file is always there and never listed",
                f,
            );
        }
        if (part.kind == PartKind::Entry) != (part.path == ENTRY_FILE) {
            let message = "must be `entry` for `SKILL.md`, and only for it";
            r.refuse(&format!("parts[{at}].kind"), message, f);
        }
    }
    if !m.parts.iter().any(|part| part.path == ENTRY_FILE) {
        r.refuse("parts", "must list the entry page, `SKILL.md`", f);
    }
}
