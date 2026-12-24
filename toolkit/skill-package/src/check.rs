//! What a version that is new to a project must pass besides its form.

use std::collections::BTreeSet;

use betterstudio_protocol::{OperationDescriptor, SideEffects};

use crate::ENTRY_FILE;
use crate::finding::{Finding, Findings, Refused};
use crate::manifest::PartKind;
use crate::package::Package;
use crate::text::{heading_lines, line_at};
use crate::tokens;
use crate::tree::Places;

/// The most tokens in `use_when`.
pub const USE_WHEN_TOKENS: usize = 40;
/// The most tokens in each of `not_when`, `description` and `outputs`, and in a source's title.
pub const OUTLINE_TOKENS: usize = 60;
/// The most tokens in a part's `summary`.
pub const SUMMARY_TOKENS: usize = 30;
/// The most tokens in a source's `credit`.
const CREDIT_TOKENS: usize = 200;
/// The most tokens in the entry page.
pub const ENTRY_TOKENS: usize = 1700;
/// The most tokens in a workflow.
pub const WORKFLOW_TOKENS: usize = 1500;
/// The most tokens in any other part.
pub const OTHER_TOKENS: usize = 2500;

/// The entry page's headings, in order.
pub const HEADINGS: [&str; 6] = [
    "When to use",
    "When not to use",
    "Before you start",
    "Steps",
    "What to hand back",
    "Done when",
];

impl PartKind {
    /// The most tokens a part of this kind may have.
    pub fn most_tokens(self) -> usize {
        match self {
            Self::Entry => ENTRY_TOKENS,
            Self::Workflow => WORKFLOW_TOKENS,
            Self::Knowledge | Self::Example | Self::Template | Self::Notice => OTHER_TOKENS,
        }
    }
}

impl Package {
    /// Checks what a version that is new to a lock file must pass: the token limits, the entry
    /// page's headings, and that its tools and the operations its pages name are declared.
    /// `operations` is every operation this BetterStudio has.
    ///
    /// Gives what is worth knowing but no reason to refuse, such as a tool this BetterStudio doesn't
    /// have. All of them are given, however many there are. Don't refuse a version the lock file
    /// already names for any of this (the format page, "Naming an operation").
    pub fn check(&self, operations: &[OperationDescriptor]) -> Result<Vec<Finding>, Refused> {
        let mut found = Findings::default();
        let notes = self.look(operations, &mut found);
        found.done()?;
        Ok(notes)
    }

    /// Everything [`Package::check`] would refuse and everything it would note, for a person who is
    /// asked about a version that the lock file names already: it isn't refused for this, but they
    /// have to know.
    pub fn flaws(&self, operations: &[OperationDescriptor]) -> (Vec<Finding>, Vec<Finding>) {
        let mut found = Findings::in_full();
        let notes = self.look(operations, &mut found);
        (found.into_list(), notes)
    }

    /// The operations that its pages name and it doesn't declare, of those in `operations`.
    pub fn undeclared<'a>(&self, operations: &'a [OperationDescriptor]) -> BTreeSet<&'a str> {
        let m = self.manifest();
        let declared: BTreeSet<_> = (m.tools.iter().map(|tool| tool.name.as_str()))
            .chain(m.mentions.iter().map(|name| name.as_str()))
            .collect();
        let named = |name: &&str| {
            let mut pages = m.parts.iter().filter_map(|part| self.text(&part.path));
            pages.any(|text| find_name(text, name).is_some())
        };
        let known = operations.iter().map(|op| op.name.as_str());
        known
            .filter(|name| !declared.contains(name))
            .filter(named)
            .collect()
    }

    fn look(&self, operations: &[OperationDescriptor], found: &mut Findings) -> Vec<Finding> {
        let mut notes = Vec::new();
        self.check_limits(found);
        self.check_headings(found);
        self.check_tools(operations, found, &mut notes);
        self.check_names(operations, found, &mut notes);
        self.note_unread_parts(&mut notes);
        notes
    }

    fn check_limits(&self, found: &mut Findings) {
        let m = self.manifest();
        let mut limit = |places: &Places, field: String, text: &str, most: usize| {
            if let Some(message) = over(text, most) {
                places.refuse(&field, message, found);
            }
        };
        let places = &self.places;
        limit(places, "use_when".into(), &m.use_when, USE_WHEN_TOKENS);
        limit(places, "not_when".into(), &m.not_when, OUTLINE_TOKENS);
        limit(places, "description".into(), &m.description, OUTLINE_TOKENS);
        limit(places, "outputs".into(), &m.outputs, OUTLINE_TOKENS);
        for (at, part) in m.parts.iter().enumerate() {
            limit(
                places,
                format!("parts[{at}].summary"),
                &part.summary,
                SUMMARY_TOKENS,
            );
        }
        for (at, source) in self.sources().iter().enumerate() {
            let places = &self.source_places;
            let title = format!("sources[{at}].title");
            limit(places, title, &source.title, OUTLINE_TOKENS);
            let credit = format!("sources[{at}].credit");
            limit(places, credit, &source.credit, CREDIT_TOKENS);
        }
        for part in &m.parts {
            let text = self.text(&part.path).unwrap_or_default();
            if let Some(message) = over(text, part.kind.most_tokens()) {
                found.file(&part.path, message);
            }
        }
    }

    fn check_headings(&self, found: &mut Findings) {
        let page = self.text(ENTRY_FILE).unwrap_or_default();
        // A page far over its limit can be made to keep the Markdown reader busy for seconds, and it
        // is refused for its length already.
        if tokens::count(page) > ENTRY_TOKENS {
            return;
        }
        let headings = heading_lines(page);
        let mut last = 0;
        for heading in HEADINGS {
            let is_it = |line: &str| line.strip_prefix("## ").map(str::trim) == Some(heading);
            let lines = (1..).zip(page.lines()).filter(|(_, line)| is_it(line));
            let (at, hidden): (Vec<_>, Vec<_>) = lines
                .map(|(number, _)| number)
                .partition(|number| headings.contains(number));
            match at[..] {
                [] if !hidden.is_empty() => {
                    let message = format!(
                        "has `## {heading}` only where it is no heading, as in a code block that \
                         isn't closed or a comment. Straight under a line of HTML such as \
                         `</details>` it is none either: leave an empty line above it"
                    );
                    found.line(ENTRY_FILE, hidden[0], message);
                }
                [] => found.file(ENTRY_FILE, format!("has no heading `## {heading}`")),
                [line] if line < last => {
                    let order = HEADINGS.join(", ");
                    let message =
                        format!("has `## {heading}` too late or too early: the order is {order}");
                    found.line(ENTRY_FILE, line, message);
                }
                [line] => last = line,
                [_, again, ..] => {
                    found.line(
                        ENTRY_FILE,
                        again,
                        format!("has `## {heading}` a second time"),
                    );
                }
            }
        }
    }

    /// The operations its pages name, against the ones it declares.
    fn check_names(
        &self,
        operations: &[OperationDescriptor],
        found: &mut Findings,
        notes: &mut Vec<Finding>,
    ) {
        let m = self.manifest();
        let known: BTreeSet<_> = operations.iter().map(|op| op.name.as_str()).collect();
        let undeclared = self.undeclared(operations);
        let pages = || {
            m.parts
                .iter()
                .filter_map(|part| Some((&part.path, self.text(&part.path)?)))
        };
        for (path, text) in pages() {
            // Only names BetterStudio has are looked for, so a message never repeats the page's own.
            for name in &undeclared {
                if let Some(at) = find_name(text, name) {
                    let message = format!(
                        "names `{name}`, which is in neither `[[tools]]` nor `mentions` of `skill.toml`"
                    );
                    found.line(path, line_at(text, at), message);
                }
            }
        }
        let is_named = |name: &str| pages().any(|(_, text)| find_name(text, name).is_some());
        for (at, tool) in m.tools.iter().enumerate() {
            if !is_named(tool.name.as_str()) {
                let message = "isn't named in any part, so no page says when to run it";
                self.places
                    .refuse(&format!("tools[{at}].name"), message, found);
            }
        }
        for (at, name) in m.mentions.iter().enumerate() {
            let field = format!("mentions[{at}]");
            if !known.contains(name.as_str()) {
                notes.push(self.places.finding(&field, UNKNOWN.into()));
            }
            if !is_named(name.as_str()) {
                let message = "isn't named in any part".into();
                notes.push(self.places.finding(&field, message));
            }
        }
    }

    /// Its tools, against what this BetterStudio says about them.
    fn check_tools(
        &self,
        operations: &[OperationDescriptor],
        found: &mut Findings,
        notes: &mut Vec<Finding>,
    ) {
        let m = self.manifest();
        for (at, tool) in m.tools.iter().enumerate() {
            let field = format!("tools[{at}].name");
            let mut here = operations
                .iter()
                .filter(|op| op.name == tool.name)
                .peekable();
            if here.peek().is_none() {
                notes.push(self.places.finding(&field, UNKNOWN.into()));
                continue;
            }
            let mut tested = false;
            let mut said = BTreeSet::new();
            for op in here {
                let Some(facts) = op.tool.as_ref().filter(|_| op.is_a_tool()) else {
                    let message = "isn't a tool that `betterstudio tool list` shows. If a page only \
                                   names it, put it in `mentions`";
                    if said.insert(message.to_owned()) {
                        self.places.refuse(&field, message, found);
                    }
                    tested = true;
                    continue;
                };
                if !tool.versions.contains(&op.version) {
                    continue;
                }
                tested = true;
                if let Some(why) = why_no_skill_runs(op) {
                    let message =
                        format!("{why}, so no skill can run it: name it in `mentions` instead");
                    notes.push(self.places.finding(&field, message));
                }
                let needs = facts.needs.iter().filter_map(|need| {
                    let name = &need.name;
                    if m.requires.contains(name) {
                        None
                    } else if !tool.optional {
                        Some(format!("needs `{name}`, which isn't in `requires`"))
                    } else if !m.optional.contains(name) {
                        Some(format!(
                            "needs `{name}`, which is in neither `requires` nor `optional`"
                        ))
                    } else {
                        None
                    }
                });
                let changes = facts
                    .changes
                    .iter()
                    .filter(|change| !m.changes.contains(&change.name));
                let changes = changes.map(|change| {
                    format!(
                        "can leave `{}` behind, which isn't in `changes`",
                        change.name
                    )
                });
                for message in needs.chain(changes) {
                    if said.insert(message.clone()) {
                        self.places.refuse(&field, message, found);
                    }
                }
            }
            if !tested {
                let message = "is a tool this BetterStudio has only in versions that aren't in `versions`, \
                               so its needs and changes weren't checked";
                notes.push(self.places.finding(&field, message.into()));
            }
        }
    }

    fn note_unread_parts(&self, notes: &mut Vec<Finding>) {
        let page = self.text(ENTRY_FILE).unwrap_or_default();
        for (at, part) in self.manifest().parts.iter().enumerate() {
            let read = matches!(part.kind, PartKind::Entry | PartKind::Notice);
            if !read && !page.contains(&part.path) {
                let message = "isn't named in `SKILL.md`, so an agent may never read it";
                let field = format!("parts[{at}].path");
                notes.push(self.places.finding(&field, message.into()));
            }
        }
    }
}

/// Tools that lead to an upload, though they upload nothing themselves.
const LEADS_TO_AN_UPLOAD: [&str; 1] = ["asset.import_by_hand"];

/// Why no skill may run this tool, whatever it declares, or none if one may. An agent can still run
/// it itself, under the tool's own rules.
pub fn why_no_skill_runs(tool: &OperationDescriptor) -> Option<&'static str> {
    if LEADS_TO_AN_UPLOAD.contains(&tool.name.as_str()) {
        return Some("leads to an upload to Roblox");
    }
    match tool.side_effects {
        SideEffects::ReadOnly | SideEffects::ChangesProject => None,
        _ => Some("does more than change the project, or can't be undone"),
    }
}

const UNKNOWN: &str = "isn't an operation this BetterStudio has";

/// What to say if `text` has more tokens than `most`.
pub(crate) fn over(text: &str, most: usize) -> Option<String> {
    let count = tokens::count(text);
    (count > most).then(|| format!("is about {count} tokens, and may have at most {most}"))
}

/// Where `text` names the operation `name` first, by the format page's rule. `name` is ASCII.
fn find_name(text: &str, name: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
    let mut hits = text.match_indices(name).map(|(at, _)| at);
    hits.find(|&at| {
        let before = at.checked_sub(1).map(|at| &bytes[at]);
        let after = &bytes[at + name.len()..];
        let runs_on = match after {
            [b'.', next, ..] => word(next),
            [next, ..] => word(next),
            [] => false,
        };
        !before.is_some_and(|b| word(b) || *b == b'.') && !runs_on
    })
}

#[cfg(test)]
mod tests {
    use super::find_name;

    #[test]
    fn an_operation_is_named_only_by_its_exact_name() {
        let named = |text| find_name(text, "studio.read").is_some();
        for yes in [
            "studio.read",
            "`studio.read`",
            "Run studio.read.",
            "studio.read. Then",
            "studio.read...",
            "(studio.read)",
            "studio.read-only",
            "-studio.read",
            "/studio.read",
            "éstudio.read",
            "studio.readé",
            "studio.reads, studio.read",
            "studio.read\n",
            "studio.read.-x",
        ] {
            assert!(named(yes), "{yes:?}");
        }
        for no in [
            "",
            "studio.reads",
            "studio.read_script",
            "studio.read2",
            "studio.readX",
            "studio.read.all",
            "my.studio.read",
            "xstudio.read",
            "_studio.read",
            "9studio.read",
            "Studio.read",
            "studio.Read",
            "studio .read",
            "studio.read._x",
        ] {
            assert!(!named(no), "{no:?}");
        }
    }
}
