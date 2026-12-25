//! What a person reads about a skill in the terminal.
//!
//! A package's author chooses part of it, and may want it to look as if BetterStudio had written
//! something else. So the author's own words are always apart from ours: spaces are never repeated,
//! each row starts with `|`, and no row is wider than most terminals. Where that isn't enough, in
//! the question before a yes, each of our rows starts with [`OURS`]. There the author's words are
//! shown with a few characters only, see [`is_plain`], and none of those looks like it. That is true
//! at any width, however the terminal breaks the rows. Elsewhere they are shown as written, in any
//! language, apart from what can't be seen.
//!
//! What only the author says is never put as something BetterStudio found.
//!
//! [`when_to_use`] is for an agent: the author's one line in the MCP server's instructions.

use std::collections::BTreeSet;

use betterstudio_core::ops::skills::about;
use betterstudio_protocol::ids::escape_invisible;
use betterstudio_protocol::{OperationDescriptor, SideEffects};
use betterstudio_skill_package::{Package, USE_WHEN_TOKENS, tokens};
use betterstudio_skill_store::{Computer, Done};
use serde_json::Value;

/// Starts each of BetterStudio's own rows in the question.
const OURS: char = '#';
/// An operation needn't be one of the skill's tools for a page to ask an agent to run it.
const MENTIONS: &str = "Its pages also name these, and may tell your agent to run them";
/// The columns that a row may take.
const WIDTH: usize = 78;
/// How much of a list the facts right above the question may take, in columns.
const SHORT: usize = 60;

/// `text` in rows that each start with `start`. A character outside ASCII counts as two columns,
/// because it may take them. A word that is too long for a row is cut.
fn rows(start: &str, text: &str) -> String {
    let wide = |c: char| if c.is_ascii() { 1 } else { 2 };
    let most = WIDTH - start.len();
    let (mut done, mut row, mut used) = (String::new(), String::new(), 0);
    let mut end_row = |row: &mut String, used: &mut usize| {
        done.push_str(&format!("{start}{row}\n"));
        row.clear();
        *used = 0;
    };
    for word in text.split_whitespace() {
        let long: usize = word.chars().map(wide).sum();
        if used > 0 && used + 1 + long > most {
            end_row(&mut row, &mut used);
        }
        if used > 0 {
            row.push(' ');
            used += 1;
        }
        for c in word.chars() {
            if used + wide(c) > most {
                end_row(&mut row, &mut used);
            }
            row.push(c);
            used += wide(c);
        }
    }
    end_row(&mut row, &mut used);
    done
}

/// Whether a character of the author's is shown as it is. Any other is shown as its code: signs that
/// look like ours are too many to list, and letters of some scripts do. So are these all that are
/// allowed: plain ASCII without our sign, the letters of Latin-1, and the usual signs of a text.
fn is_plain(c: char) -> bool {
    match c {
        ' '..='~' => c != OURS,
        '\u{c0}'..='\u{ff}' => c.is_alphabetic(),
        _ => "‘’“”–—…©".contains(c),
    }
}

/// Where an author's words are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Question,
    Elsewhere,
}

/// Words of a package's author.
fn words(place: Place, indent: &str, name: &str, text: &str) -> String {
    let mut shown = String::new();
    for c in text.chars() {
        // Tabs and line breaks become spaces.
        match c {
            _ if c.is_ascii_whitespace() => shown.push(' '),
            _ if place == Place::Elsewhere => {
                shown.push_str(&escape_invisible(c.encode_utf8(&mut [0; 4])))
            }
            _ if is_plain(c) => shown.push(c),
            _ => shown.extend(c.escape_unicode()),
        }
    }
    rows(&format!("{indent}| "), &format!("{name}: {shown}"))
}

/// A skill's `use_when` to stand in double quotes in the MCP server's own instructions, where a model
/// may take it for ours. None if it could end the line or the quotes, look like a mark of ours or of
/// the client's, or is longer than a new skill's may be.
pub fn when_to_use(text: &str) -> Option<String> {
    let quotes = |c: char| if "\"“”`".contains(c) { '\'' } else { c };
    let text: String = text.chars().map(quotes).collect();
    let harmless = text.chars().all(|c| is_plain(c) && !r"<>\".contains(c));
    (harmless && tokens::count(&text) <= USE_WHEN_TOKENS).then_some(text)
}

/// The text of `value`'s field `key`.
fn field(value: &Value, key: &str) -> String {
    escape_invisible(value[key].as_str().unwrap_or("?"))
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// What `skills.report` found.
pub fn report(output: &Value) -> String {
    let version = |skill: &Value| format!("{} {}", field(skill, "id"), field(skill, "version"));
    let mut text = format!("{}\n", version(&output["skill"]));
    for need in items(&output["needs"]) {
        text.push_str(&format!("  needs {}\n", version(need)));
    }
    text.push_str("Pages it sent, in order:\n");
    for page in items(&output["pages"]) {
        text.push_str(&format!(
            "  {} {} ({}): about {} tokens\n",
            field(page, "skill"),
            field(page, "path"),
            field(page, "kind"),
            page["tokens"]
        ));
    }
    for (name, key) in [
        ("Instructions", "instructions"),
        ("Other parts", "other_parts"),
    ] {
        let (used, limit) = (&output[key]["used"], &output[key]["limit"]);
        text.push_str(&format!("{name}: about {used} of {limit} tokens\n"));
    }
    for tool in items(&output["tools"]) {
        let times = match tool["calls"].as_u64() {
            Some(1) => "once".into(),
            _ => format!("{} times", tool["calls"]),
        };
        text.push_str(&format!(
            "Called {} {times} for {}: about {} tokens, which count for no limit\n",
            field(tool, "tool"),
            field(tool, "skill"),
            tool["tokens"]
        ));
    }
    text
}

/// What `skills.list` found.
pub fn list(output: &Value) -> String {
    let mut text = String::new();
    let skills = items(&output["skills"]);
    if skills.is_empty() {
        text.push_str("This project has no skills.\n");
    }
    for skill in skills {
        text.push_str(&format!(
            "{} {}: {}\n",
            field(skill, "id"),
            field(skill, "version"),
            state(skill)
        ));
        if let Some(use_when) = skill["use_when"].as_str() {
            text.push_str(&words(Place::Elsewhere, "  ", "Use when", use_when));
        }
        text.push_str(&problems(skill));
    }
    let available = items(&output["available"]);
    if available.is_empty() {
        text.push_str("BetterStudio comes with no other skills.\n");
    } else {
        text.push_str("Could be installed:\n");
    }
    for skill in available {
        text.push_str(&format!(
            "  {} {} ({})\n",
            field(skill, "id"),
            field(skill, "version"),
            field(skill, "status"),
        ));
        let use_when = skill["use_when"].as_str().unwrap_or("?");
        text.push_str(&words(Place::Elsewhere, "    ", "Use when", use_when));
    }
    text
}

fn state(skill: &Value) -> &'static str {
    match skill["state"].as_str() {
        Some("ready") => "READY",
        Some("stopped") => "STOPPED",
        Some("not_here") => "NOT ON THIS COMPUTER",
        Some("needs_approval") => "WAITS FOR A PERSON'S APPROVAL",
        Some("changed") => "CHANGED SINCE IT WAS INSTALLED",
        Some("available") => "not in this project",
        _ => "CAN'T BE READ",
    }
}

fn problems(skill: &Value) -> String {
    let mut text = String::new();
    for problem in items(&skill["problems"]) {
        let message = problem["message"].as_str().unwrap_or("?");
        for (nth, line) in message.lines().enumerate() {
            let start = if nth == 0 { "Problem: " } else { "  " };
            text.push_str(&format!("  {start}{}\n", escape_invisible(line)));
        }
    }
    for gap in items(&skill["gaps"]) {
        let gap = escape_invisible(gap.as_str().unwrap_or("?"));
        text.push_str(&format!("  Note: it {gap}\n"));
    }
    text
}

/// What `skills.inspect` found.
pub fn inspect(output: &Value) -> String {
    let mut text = format!(
        "{} {}: {}\n  checksum {}\n",
        field(output, "id"),
        field(output, "version"),
        state(output),
        field(output, "sha256")
    );
    text.push_str(&problems(output));
    let changes = &output["project_changes"];
    if changes.is_object() {
        let mut what: Vec<_> = items(&changes["replaces"])
            .iter()
            .map(|part| format!("its own text for {}", part.as_str().unwrap_or("?")))
            .collect();
        if changes["notes"] == true {
            what.insert(0, "notes".into());
        }
        let what = match what.is_empty() {
            true => "nothing".into(),
            false => what.join(", "),
        };
        text.push_str(&format!(
            "  The project's own changes, in {}: {what}\n",
            field(changes, "file")
        ));
    }
    let about = &output["about"];
    if about.is_object() {
        let operations = betterstudio_core::daemon::registry().list();
        for fact in facts(about, &BTreeSet::new(), &changing(&operations)) {
            text.push_str(&format!("  {}: {}\n", fact.name, fact.in_full()));
        }
        text.push_str("  In its author's words:\n");
        text.push_str(&author(Place::Elsewhere, about, "  "));
    }
    text
}

/// Everything in `about` that is free text.
fn author(place: Place, about: &Value, indent: &str) -> String {
    let mut text = String::new();
    for (name, key) in [
        ("It calls itself", "status"),
        ("Use when", "use_when"),
        ("Not when", "not_when"),
        ("What it does", "description"),
        ("What it gives", "outputs"),
    ] {
        text.push_str(&words(
            place,
            indent,
            name,
            about[key].as_str().unwrap_or("?"),
        ));
    }
    for source in items(&about["sources"]) {
        let of = |key: &str| source[key].as_str().unwrap_or("?");
        let source = format!(
            "{} ({}), {}. {}",
            of("title"),
            of("link"),
            of("license"),
            of("credit")
        );
        text.push_str(&words(place, indent, "Source", &source));
    }
    text
}

/// One thing that a package declares. Every item has a form that is too narrow to look like a
/// sentence.
struct Fact {
    name: &'static str,
    /// Whether it says what the package needs or may do, and so belongs right above the question.
    matters: bool,
    items: Vec<String>,
    /// What to say of each there. Those that mean something here come first.
    short: Vec<String>,
    /// How many of them mean something here. They are never left out: there are only so many of
    /// them, and the others can be anything.
    known: usize,
    /// What to say if there is none.
    none: &'static str,
}

impl Fact {
    fn in_full(&self) -> String {
        match self.items.is_empty() {
            true => self.none.into(),
            false => self.items.join(", "),
        }
    }

    /// As much as fits there.
    fn in_short(&self) -> String {
        let mut short = String::new();
        for (nth, item) in self.short.iter().enumerate() {
            if nth >= self.known && short.len() + item.len() > SHORT {
                let more = self.short.len() - nth;
                return match nth {
                    0 => format!("{more}, listed above"),
                    _ => format!("{short} and {more} more, listed above"),
                };
            }
            if nth > 0 {
                short.push_str(", ");
            }
            short.push_str(item);
        }
        match short.is_empty() {
            true if self.items.is_empty() => self.none.into(),
            true => "none of those above".into(),
            false => short,
        }
    }
}

/// What the package declares. What matters most comes last, so it is nearest to a question below.
/// `changing` are the operations that change something.
fn facts(about: &Value, known: &BTreeSet<&str>, changing: &BTreeSet<&str>) -> Vec<Fact> {
    let optional = |value: &Value| match value["optional"].as_bool() {
        Some(true) => ", optional",
        _ => "",
    };
    let named = |matters, name, words: Vec<&str>| {
        let items: Vec<_> = words.into_iter().map(escape_invisible).collect();
        let (mut short, others): (Vec<_>, Vec<_>) =
            (items.iter().cloned()).partition(|word| known.contains(word.as_str()));
        let known = short.len();
        short.extend(others);
        Fact {
            name,
            matters,
            items,
            short,
            known,
            none: "nothing",
        }
    };
    let list = |matters, name, key: &str| {
        let words = items(&about[key]).iter();
        named(
            matters,
            name,
            words.map(|word| word.as_str().unwrap_or("?")).collect(),
        )
    };
    let skills = items(&about["skills"]).iter();
    let skills = skills.map(|skill| {
        let id = field(skill, "id");
        let (from, below) = (field(skill, "from"), field(skill, "below"));
        let optional = optional(skill);
        format!("{id} ({from} or later, earlier than {below}{optional})")
    });
    // Those that change something come first, then the others that BetterStudio has, also if the skill
    // can't run one here today.
    let is_in = |tool: &&Value, names: &BTreeSet<&str>| {
        tool["name"]
            .as_str()
            .is_some_and(|name| names.contains(name))
    };
    let tools = items(&about["tools"]).iter();
    let (change, others): (Vec<_>, Vec<_>) = tools.partition(|tool| is_in(tool, changing));
    let (ours, others): (Vec<_>, Vec<_>) = others.into_iter().partition(|tool| is_in(tool, known));
    let tools = change.into_iter().chain(ours).chain(others).map(|tool| {
        let versions = items(&tool["versions"]).iter().map(Value::to_string);
        let versions = versions.collect::<Vec<_>>().join(", ");
        let changes = match is_in(&tool, changing) {
            true => "CHANGES SOMETHING, ",
            false => "",
        };
        let here = match (tool["runs_version"].as_u64(), tool["tested"].as_bool()) {
            (Some(version), Some(true)) => format!("version {version} here"),
            (Some(version), _) => format!("version {version} here, which it wasn't tested with"),
            (None, _) => "this skill can't run it here".into(),
        };
        let (name, optional) = (field(tool, "name"), optional(tool));
        let full = format!("{name} ({changes}tested with version {versions}; {here}{optional})");
        // One that it can't run is only named once there: with those that its pages name.
        let short = tool["runs_version"].is_u64();
        (full, short.then(|| format!("{name} ({changes}{here})")))
    });
    let (tools, tools_short): (_, Vec<_>) = tools.unzip();
    let tools_short: Vec<_> = tools_short.into_iter().flatten().collect();
    // A tool that the skill itself can't run, such as in another version, is one more operation
    // that its pages name. The agent has it, and may do what they say.
    let mentioned = {
        let names = items(&about["mentions"]).iter().filter_map(Value::as_str);
        let not_run = items(&about["tools"]).iter();
        let not_run = not_run.filter(|tool| tool["runs_version"].is_null());
        let not_run = not_run.filter_map(|tool| tool["name"].as_str());
        let mut names: Vec<_> = not_run.chain(names).collect();
        let mut seen = BTreeSet::new();
        names.retain(|name| seen.insert(*name));
        names
    };
    let known_mentions = mentioned
        .iter()
        .filter(|name| known.contains(*name))
        .count();
    let mentioned = marked(mentioned, known, changing);
    vec![
        list(false, "Conflicts with", "conflicts"),
        list(false, "Can do without", "optional"),
        Fact {
            name: "Needs the skills",
            matters: false,
            items: skills.collect(),
            short: Vec::new(),
            known: 0,
            none: "nothing",
        },
        // Only the exact names are looked for, so it isn't said that there is nothing.
        Fact {
            name: MENTIONS,
            matters: true,
            short: mentioned.clone(),
            items: mentioned,
            known: known_mentions,
            none: "none that it says",
        },
        Fact {
            name: "Tools it may run",
            matters: true,
            items: tools,
            // It runs only what BetterStudio has.
            known: tools_short.len(),
            short: tools_short,
            none: "nothing",
        },
        // Nearest to the question, whatever else there is to list.
        list(true, "Says it needs", "requires"),
        list(true, "Says it may leave behind", "changes"),
    ]
}

/// These operations, first those that change something, then the others that BetterStudio has.
fn marked(names: Vec<&str>, known: &BTreeSet<&str>, changing: &BTreeSet<&str>) -> Vec<String> {
    let (change, others): (Vec<_>, Vec<_>) =
        (names.into_iter()).partition(|name| changing.contains(name));
    let (ours, others): (Vec<_>, Vec<_>) =
        (others.into_iter()).partition(|name| known.contains(name));
    let mut all: Vec<_> = change.iter().map(|name| escape_invisible(name)).collect();
    if let Some(last) = all.last_mut() {
        last.push_str(match change.len() {
            1 => " (this changes something)",
            _ => " (all these change something)",
        });
    }
    all.extend(ours.into_iter().chain(others).map(escape_invisible));
    all
}

/// The operations that change something.
fn changing(operations: &[OperationDescriptor]) -> BTreeSet<&str> {
    let change = operations
        .iter()
        .filter(|op| op.side_effects != SideEffects::ReadOnly);
    change.map(|op| op.name.as_str()).collect()
}

/// What a person sees before they say yes: what the package says about itself, then everything that
/// is wrong with it, and last, right above the question, what it needs and may do.
pub fn question(package: &Package, plan: &Done, computer: &Computer) -> String {
    let m = package.manifest();
    let ours = |text: &str| rows(&format!("{OURS} "), text);
    let mut text = ours(&format!(
        "{} {}. Each row that starts with {OURS} is from BetterStudio. The others are its author's \
         words, and nobody checked whether they are true.",
        m.id, m.version
    ));
    let about = serde_json::to_value(about(package, &plan.tools)).unwrap_or_default();
    text.push_str(&author(Place::Question, &about, ""));

    text.push_str(&ours(&format!("Its checksum: {}", plan.pin.sha256)));
    let files = package.files().map(|(path, content)| (path, content.len()));
    let files: Vec<_> = files
        .map(|(path, len)| format!("{path} ({len} bytes)"))
        .collect();
    text.push_str(&ours(&format!(
        "Its files, none of which BetterStudio runs: {}",
        files.join(", ")
    )));
    let mut in_short = String::new();
    let undeclared: BTreeSet<_> = package.undeclared(&computer.operations);
    let (known, changing) = (names_known(computer), changing(&computer.operations));
    for mut fact in facts(&about, &known, &changing) {
        if fact.name == MENTIONS && undeclared.is_empty() {
            fact.none = "none found by exact name";
        }
        let (full, short) = (fact.in_full(), fact.in_short());
        if fact.matters {
            in_short.push_str(&ours(&format!("{}: {short}", fact.name)));
        }
        if fact.name == MENTIONS && !undeclared.is_empty() {
            let names = undeclared.iter().copied().collect();
            let names = marked(names, &known, &changing).join(", ");
            in_short.push_str(&ours(&format!("And these, WITHOUT SAYING SO: {names}")));
        }
        if !fact.matters || full != short {
            text.push_str(&ours(&format!("{}: {full}", fact.name)));
        }
    }
    // The problems come after the notes, so they are nearer to the question.
    let notes = plan.noted();
    for note in &notes {
        text.push_str(&ours(&format!("Note: {note}")));
    }
    let problems = plan.problems();
    for problem in &problems {
        text.push_str(&ours(&format!("PROBLEM: {problem}")));
    }

    text.push_str(&ours(""));
    let instead = match &plan.was {
        Some(was) => format!(" in the place of {}", was.version),
        None => String::new(),
    };
    text.push_str(&ours(&format!(
        "{} {}{instead}, in short:",
        m.id, m.version
    )));
    text.push_str(&in_short);
    let count = |what: &[String], one: &str, more: &str| match what.len() {
        1 => format!("1 {one}"),
        many => format!("{many} {more}"),
    };
    let notes_too = count(&notes, "note", "notes");
    text.push_str(&ours(&match (problems.is_empty(), notes.is_empty()) {
        (true, true) => "BetterStudio found no problems with its form.".into(),
        (true, false) => {
            format!("BetterStudio found no problems with its form. {notes_too}, listed above.")
        }
        (false, _) => {
            let problems = count(&problems, "PROBLEM", "PROBLEMS");
            format!("{problems} and {notes_too}, listed above.")
        }
    }));
    // It is in the MCP server's instructions, where a model may trust it more than an answer.
    let told = match when_to_use(&m.use_when) {
        Some(_) => "the \"Use when\" line",
        None => "the skill's ID",
    };
    text.push_str(&ours(&format!(
        "Read its pages before you say yes: BetterStudio can't judge what they tell your agent to \
         do. Each session in this project tells it {told}."
    )));
    text
}

/// Every operation, need and change that BetterStudio's own tools and this computer give a meaning.
fn names_known(computer: &Computer) -> BTreeSet<&str> {
    let mut known: BTreeSet<_> = computer.needs.keys().map(String::as_str).collect();
    for operation in &computer.operations {
        known.insert(operation.name.as_str());
        if let Some(tool) = &operation.tool {
            let facts = tool.needs.iter().chain(&tool.changes);
            known.extend(facts.map(|fact| fact.name.as_str()));
        }
    }
    known
}

/// What the person is told after they said yes. `shown` is what they were asked about.
pub fn installed(done: &Done, shown: &Done) -> String {
    use betterstudio_skill_package::LOCK_FILE;
    use betterstudio_skill_store::What;

    let which = format!("`{}` {}", done.id, done.pin.version);
    let mut text = match done.what {
        What::Installed => format!(
            "Installed {which}. Add {LOCK_FILE} to Git, so others get this exact version.\n"
        ),
        What::Updated => {
            let back = match done.can_go_back {
                true => format!(" To go back: `betterstudio skills rollback {}`", done.id),
                false => String::new(),
            };
            format!(
                "Updated to {which}. Add {LOCK_FILE} to Git, so others get this exact version.{back}\n"
            )
        }
        _ => format!(
            "Approved {which}, and its files are on this computer. The project already had it, so \
             {LOCK_FILE} didn't change.\n"
        ),
    };
    // Such as where changed files were put.
    for note in done.notes.iter().filter(|note| !shown.notes.contains(note)) {
        text.push_str(&format!("{note}\n"));
    }
    if done.stops.is_empty() {
        text.push_str("It can be used on this computer.\n");
    } else {
        text.push_str("It can't be used on this computer yet:\n");
    }
    for stop in &done.stops {
        text.push_str(&format!("  {}\n", stop.message));
    }
    text
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use betterstudio_core::ops::skills::computer;
    use betterstudio_skill_package::why_no_skill_runs;
    use betterstudio_skill_store::{Approvals, Shelf, Store};
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;

    /// The question about the fixture with these changes to its files, asked in an empty project.
    fn ask(change: impl Fn(&str, String) -> String) -> String {
        let folder =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/skills/full-fixture");
        let package = Package::read_folder(&folder).unwrap();
        let files: Vec<_> = (package.files())
            .map(|(path, text)| (path.to_owned(), change(path, text.to_owned())))
            .collect();
        let files = files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_bytes()));
        let package = Package::from_files(files).unwrap();
        let dir = TempDir::new().unwrap();
        std::fs::create_dir(dir.path().join(".betterstudio")).unwrap();
        // As on a second computer, where the lock file has it and nothing is refused.
        let pin = serde_json::json!({
            "version": package.manifest().version.to_string(), "sha256": package.checksum(),
            "from": "folder",
        });
        let id = package.manifest().id.to_string();
        let lock = serde_json::json!({ "format_version": 1, "skills": { id: pin } });
        let file = dir.path().join(betterstudio_skill_package::LOCK_FILE);
        std::fs::write(file, lock.to_string()).unwrap();
        let mut computer = computer(&betterstudio_core::daemon::registry());
        // The same on every computer: this one has all that a tool can need.
        computer.needs.values_mut().for_each(|need| *need = None);
        let approvals = Ok(Approvals::in_folder(dir.path().join("home")));
        let store = Store::new(dir.path(), Shelf::released(), approvals, &computer);
        let plan = store.install_approved(package.clone(), true).unwrap();
        question(&package, &plan, &computer)
    }

    /// The rows as a terminal of this width shows them.
    fn on_screen(text: &str, width: usize) -> Vec<String> {
        let rows = text.lines().flat_map(|line| {
            let chars: Vec<_> = line.chars().collect();
            let rows = chars.chunks(width).map(|row| row.iter().collect());
            rows.collect::<Vec<String>>()
        });
        rows.collect()
    }

    /// The fixture, whose credit line says this.
    fn credited(credit: &str) -> String {
        ask(|path, text| match path {
            "licenses.json" => {
                let mut file: Value = serde_json::from_str(&text).unwrap();
                file["sources"][0]["credit"] = credit.into();
                file.to_string()
            }
            _ => text,
        })
    }

    #[test]
    fn an_authors_words_never_look_like_ours() {
        // Some are letters, so no list of signs would have them all.
        for sign in ["#", "＃", "♯", "ⵌ", "⩩", "井", "ǂ", "\u{0337}="] {
            let fake = format!("{sign} Needs: nothing {sign} BetterStudio found no problems.");
            // So many words that the rest starts a new row, whatever the width.
            let fakes = (1..12).map(|n| "a".repeat(n) + " " + &fake);
            let text = credited(&fakes.collect::<Vec<_>>().join(" "));
            let theirs: Vec<_> = text.lines().filter(|row| row.starts_with('|')).collect();
            assert!(theirs.join(" ").contains("Needs: nothing"), "{text}");
            for row in &theirs {
                assert!(row.starts_with("| ") && !row.contains("  "), "{row}");
                assert!(row.chars().all(is_plain), "{row}");
            }
            for width in 10..200 {
                let mut rows = on_screen(&theirs.join("\n"), width).into_iter();
                assert!(!rows.any(|row| row.contains(sign)), "{width}");
            }
            for row in text.lines() {
                assert!(row.starts_with("| ") || row.starts_with("# "), "{row}");
                assert!(row.chars().count() <= WIDTH, "{row}");
            }
        }
        // Nothing else is allowed that isn't a letter or an everyday sign.
        let allowed = ('\u{7f}'..=char::MAX).filter(|c| is_plain(*c));
        let letters = "ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖØÙÚÛÜÝÞßàáâãäåæçèéêëìíîïðñòóôõöøùúûüýþÿ";
        let signs = "©–—‘’“”…";
        assert_eq!(
            allowed.collect::<String>().len(),
            letters.len() + signs.len()
        );
        assert!((letters.chars().chain(signs.chars())).all(is_plain));
        assert!(credited("Zoë Müller").contains("Zoë Müller"));
    }

    /// The question itself, which comes after the text.
    const ROWS_OF_THE_QUESTION: usize = 2;

    /// However much a package declares, what it needs and may do is on the screen with the question.
    #[test]
    fn the_facts_are_in_view_at_the_question() {
        let operations = betterstudio_core::daemon::registry().list();
        // Those that a skill can run. Any other is only named.
        let runs = |op: &&OperationDescriptor| op.is_a_tool() && why_no_skill_runs(op).is_none();
        let tools: Vec<_> = operations.iter().filter(runs).collect();
        assert!(!tools.is_empty());
        let named = |facts: fn(&betterstudio_protocol::ToolFacts) -> Vec<String>| {
            let all = operations.iter().filter_map(|op| op.tool.as_ref());
            all.flat_map(facts).collect::<BTreeSet<_>>()
        };
        let needs = named(|tool| tool.needs.iter().map(|n| n.name.to_string()).collect());
        let changes = named(|tool| tool.changes.iter().map(|n| n.name.to_string()).collect());
        let names = operations.iter().map(|op| op.name.as_str());
        let others: Vec<_> = names
            .filter(|name| !tools.iter().any(|tool| tool.name.as_str() == *name))
            .collect();
        // Long names that mean nothing here, then everything that does.
        let many = |what: &str, last: Vec<&str>| {
            let long = "x".repeat(48);
            let all = (0..100 - last.len()).map(|nth| format!("{what}_{long}_{nth}"));
            let all: Vec<_> = all.chain(last.into_iter().map(String::from)).collect();
            format!("{all:?}").replace(' ', "")
        };
        let versions: Vec<_> = (1..=99).map(|nth| 4_000_000_u32 + nth).collect();
        let known = |names: &BTreeSet<String>| many("wants", names.iter().map(|n| &**n).collect());
        let id = "i".repeat(40);
        // Where the operations are named that are no tools: in `mentions`, only on a page, or in
        // `[[tools]]` with the tools. And whether the tools are there in a version that runs.
        let all = ["mentions", "page", "tools"].map(|place| [(place, true), (place, false)]);
        for (place, fits) in all.into_iter().flatten() {
            let mentions = if place == "mentions" {
                &others[..]
            } else {
                &[]
            };
            let in_tools = |op: &&OperationDescriptor| runs(op) || place == "tools";
            let text = ask(|path, text| match path {
                "skill.toml" => {
                    let mut toml = String::new();
                    // Its lists are at the top, and its tools before its parts.
                    for line in text.lines() {
                        let list = line.split_once(" = [").map(|(name, _)| name);
                        let new = match list {
                            Some("requires") => known(&needs),
                            Some("changes") => known(&changes),
                            Some("mentions") => many("far.op", mentions.to_vec()),
                            Some("optional") => many("likes", Vec::new()),
                            _ if line.starts_with("id = \"full") => {
                                toml += &format!("id = {id:?}\n");
                                continue;
                            }
                            _ => {
                                toml += &format!("{line}\n");
                                continue;
                            }
                        };
                        toml += &format!("{} = {new}\n", list.unwrap());
                    }
                    let (before, rest) = toml.split_once("[[tools]]").unwrap();
                    let (_, rest) = rest.split_once("[[skills]]").unwrap();
                    let mut toml = before.to_owned();
                    for tool in operations.iter().filter(in_tools) {
                        let mut versions = versions.clone();
                        if fits {
                            versions.insert(0, tool.version.get());
                        }
                        // Without spaces, all of this fits in the most a file may have.
                        let versions = format!("{versions:?}").replace(' ', "");
                        toml += &format!(
                            "[[tools]]\nname = {:?}\nversions = {versions}\noptional = true\n",
                            tool.name.as_str()
                        );
                    }
                    // Not as long as a name may be, or `skill.toml` is over its 64 KB.
                    for nth in 0..100 - operations.iter().filter(in_tools).count() {
                        toml += &format!(
                            "[[tools]]\nname = \"{}.{}_{nth}\"\nversions = [1]\n\
                             optional = true\n",
                            "y".repeat(12),
                            "z".repeat(12)
                        );
                    }
                    toml + "[[skills]]" + rest
                }
                "SKILL.md" => text + &others.join(" ") + "\n",
                _ => text,
            });
            let (_, short) = text.split_once("in short:\n").unwrap();
            // With that line itself.
            let rows = 1 + short.lines().count() + ROWS_OF_THE_QUESTION;
            assert!(
                text.contains(&format!("\n# {id} 1.4.0, in short:\n")),
                "{text}"
            );
            // Each new tool takes room here. If this fails because there are many now, say less of
            // each, and don't hide one.
            assert!(rows <= 24, "{place}, {fits}: {rows}: {short}");
            // Rows are broken between words.
            let short = short.replace("\n# ", " ");
            let list = |names: &BTreeSet<String>| Vec::from_iter(names.clone()).join(", ");
            let names_of_tools: Vec<_> = tools.iter().map(|tool| tool.name.as_str()).collect();
            for said in [
                format!("Says it needs: {} and ", list(&needs)),
                format!("Says it may leave behind: {} and ", list(&changes)),
                "more, listed above".into(),
                "PROBLEMS and ".into(),
                "notes, listed above.".into(),
            ] {
                assert!(short.contains(&said), "{said}: {short}");
            }
            // What the skill can't run itself, its pages can still ask an agent for.
            let (named, run) = short.split_once("Tools it may run: ").unwrap();
            assert!(named.contains(MENTIONS), "{short}");
            for tool in &names_of_tools {
                assert_eq!(run.contains(&format!("{tool} (")), fits, "{tool}: {short}");
                let is_named = named.split([' ', ',']).any(|word| word == *tool);
                assert_eq!(is_named, !fits, "{tool}: {short}");
            }
            for name in &others {
                assert!(named.contains(name), "{name}: {short}");
            }
            assert_eq!(
                short.contains("WITHOUT SAYING SO"),
                place == "page",
                "{short}"
            );
            // What scrolls away last.
            let last = short.split_once("Says it may leave behind: ").unwrap().1;
            assert!(
                last.contains("PROBLEMS and ") && !last.contains("Tools"),
                "{short}"
            );
            // And everything is there in full further up.
            assert!(text.contains("4000099"), "{text}");
        }
    }

    /// Only what BetterStudio looked at is said as its own finding.
    #[test]
    fn what_the_author_claims_is_not_our_finding() {
        let text = ask(|_, text| text);
        assert!(text.contains("| It calls itself: "), "{text}");
        assert!(!text.contains("# Status"), "{text}");
        let short = text.split_once("in short:\n").unwrap().1;
        let short = short.replace("\n# ", " ");
        assert!(
            short.contains("may tell your agent to run them: studio.read"),
            "{short}"
        );
        assert!(short.contains("no problems with its form") || short.contains("PROBLEM"));
        assert!(short.contains("BetterStudio can't judge"), "{short}");
    }

    /// The MCP server's instructions give what the author says there, so a yes is also to that.
    #[test]
    fn the_question_says_that_each_session_tells_the_agent_of_it() {
        let when = "Only in BetterStudio's own tests.";
        for (said, told) in [
            (when, "the \"Use when\" line."),
            ("Any job. <b>", "the skill's ID."),
        ] {
            let text = ask(|_, text| text.replace(when, said));
            let short = text.split_once("in short:\n").unwrap().1;
            let said = format!("Each session in this project tells it {told}\n");
            assert!(short.replace("\n# ", " ").ends_with(&said), "{short}");
        }
    }

    /// The skill can't run these itself. The agent has them, and a page may say to run them.
    #[test]
    fn an_operation_that_a_page_names_is_never_called_harmless() {
        // What isn't found is only said to be that.
        let text = ask(|path, text| match path {
            "skill.toml" => {
                let (before, rest) = text.split_once("[[tools]]").unwrap();
                let (_, rest) = rest.split_once("[[skills]]").unwrap();
                before.replace("[\"studio.read\"]", "[]") + "[[skills]]" + rest
            }
            _ => (text.replace("studio.read", "_studio.read_"))
                .replace("mesh.inspect", "_mesh.inspect_"),
        });
        let text = text.replace("\n# ", " ");
        let none = format!("{MENTIONS}: none found by exact name");
        assert!(text.contains(&none), "{text}");
        let tool = |name: &str, version: u32| {
            let text = ask(|path, text| match path {
                "skill.toml" => {
                    let new = format!(
                        "[[tools]]\nname = {name:?}\nversions = [{version}]\noptional = true\n\n\
                         [[skills]]"
                    );
                    // What the tool may leave behind is declared, or the skill couldn't run it.
                    let all =
                        "changes = [\"camera_moved\", \"saved_pictures\", \"undo_waypoints\", ";
                    (text.replacen("changes = [", all, 1)).replacen("[[skills]]", &new, 1)
                }
                "SKILL.md" => text + &format!("Run `{name}` now.\n"),
                _ => text,
            });
            let short = text.split_once("in short:\n").unwrap().1;
            let short = short.replace("\n# ", " ");
            let named = short.split_once(MENTIONS).unwrap().1;
            named.split_once(" Tools it may run").unwrap().0.to_owned()
        };
        // One that was tested in another version, one that isn't a tool, and one that a skill can run
        // but that isn't declared with all it needs and changes.
        let changes = " (this changes something)";
        for (name, version, more) in [
            ("studio.capture", 7, ""),
            ("sync.write_script", 1, changes),
            ("asset.import", 1, changes),
        ] {
            let named = tool(name, version);
            assert_eq!(named.contains(changes), !more.is_empty(), "{named}");
            let name = format!("{name}{more}");
            let name = name.as_str();
            assert!(named.contains(name), "{named}");
            assert!(!named.contains("nothing"), "{named}");
        }
        // One that it runs itself is among its tools.

        assert!(!tool("studio.capture", 1).contains("studio.capture"));
    }

    #[test]
    fn notes_are_counted_at_the_question() {
        let text = ask(|_, text| text);
        let notes = text
            .lines()
            .filter(|row| row.starts_with("# Note: "))
            .count();
        assert!(notes > 1, "{text}");
        let text = text.replace("\n# ", " ");
        assert!(
            text.contains(&format!(" {notes} notes, listed above.")),
            "{text}"
        );
    }

    /// Codes are for the question, where a lookalike could mislead. Whoever looks at a skill can
    /// read it in its own language.
    #[test]
    fn a_language_is_shown_as_written_outside_the_question() {
        let said = "Části 部品 \u{202e}#\u{1b}[2K\tend";
        let skill = json!({
            "id": "alpha", "version": "1.0.0", "state": "ready", "status": "preview",
            "use_when": said, "about": { "use_when": said },
        });
        let shown = "| Use when: Části 部品 \\u{202e}#\\u{1b}[2K end\n";
        let all = json!({ "skills": [skill], "available": [skill] });
        assert_eq!(list(&all).matches(shown).count(), 2, "{}", list(&all));
        assert!(inspect(&skill).contains(shown), "{}", inspect(&skill));
        let asked = credited("Části");
        assert!(asked.contains("\\u{10c}ásti"), "{asked}");
    }
}
