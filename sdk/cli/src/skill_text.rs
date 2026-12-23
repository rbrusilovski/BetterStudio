//! What a person reads about a skill in the terminal.
//!
//! A package's author chooses part of it, and may want it to look as if BetterStudio had written
//! something else. So the author's own words are always apart from ours: spaces are never repeated,
//! each row starts with `|`, and no row is wider than most terminals. Where that isn't enough, in
//! the question before a yes, each of our rows starts with [`OURS`]. The author's words are shown
//! with a few characters only, see [`is_plain`], and none of those looks like it. That is true at
//! any width, however the terminal breaks the rows.
//!
//! What only the author says is never put as something BetterStudio found.

use std::collections::BTreeSet;

use betterstudio_core::ops::skills::about;
use betterstudio_protocol::ids::escape_invisible;
use betterstudio_skill_package::Package;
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

/// Words of a package's author.
fn words(indent: &str, name: &str, text: &str) -> String {
    let mut shown = String::new();
    for c in text.chars() {
        // Tabs and line breaks become spaces.
        match is_plain(c) || c.is_ascii_whitespace() {
            true => shown.push(c),
            false => shown.extend(c.escape_unicode()),
        }
    }
    rows(&format!("{indent}| "), &format!("{name}: {shown}"))
}

/// The text of `value`'s field `key`.
fn field(value: &Value, key: &str) -> String {
    escape_invisible(value[key].as_str().unwrap_or("?"))
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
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
            text.push_str(&words("  ", "Use when", use_when));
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
        text.push_str(&words("    ", "Use when", use_when));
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
    let about = &output["about"];
    if about.is_object() {
        for fact in facts(about, &BTreeSet::new()) {
            text.push_str(&format!("  {}: {}\n", fact.name, fact.in_full()));
        }
        text.push_str("  In its author's words:\n");
        text.push_str(&author(about, "  "));
    }
    text
}

/// Everything in `about` that is free text.
fn author(about: &Value, indent: &str) -> String {
    let mut text = String::new();
    for (name, key) in [
        ("It calls itself", "status"),
        ("Use when", "use_when"),
        ("Not when", "not_when"),
        ("What it does", "description"),
        ("What it gives", "outputs"),
    ] {
        text.push_str(&words(indent, name, about[key].as_str().unwrap_or("?")));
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
        text.push_str(&words(indent, "Source", &source));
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
}

impl Fact {
    fn in_full(&self) -> String {
        match self.items.is_empty() {
            true => "nothing".into(),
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
            true => "nothing".into(),
            false => short,
        }
    }
}

/// What the package declares. What matters most comes last, so it is nearest to a question below.
fn facts(about: &Value, known: &BTreeSet<&str>) -> Vec<Fact> {
    let optional = |value: &Value| match value["optional"].as_bool() {
        Some(true) => ", optional",
        _ => "",
    };
    let list = |matters, name, key: &str| {
        let words = items(&about[key]).iter();
        let words = words.map(|word| escape_invisible(word.as_str().unwrap_or("?")));
        let items: Vec<_> = words.collect();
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
        }
    };
    let skills = items(&about["skills"]).iter();
    let skills = skills.map(|skill| {
        let id = field(skill, "id");
        let (from, below) = (field(skill, "from"), field(skill, "below"));
        let optional = optional(skill);
        format!("{id} ({from} or later, earlier than {below}{optional})")
    });
    // Those that BetterStudio has come first, also if one can't run here today.
    let tools = items(&about["tools"]).iter();
    let (ours, others): (Vec<_>, Vec<_>) =
        tools.partition(|tool| tool["name"].as_str().is_some_and(|n| known.contains(n)));
    let known_tools = ours.len();
    let tools = ours.into_iter().chain(others).map(|tool| {
        let versions = items(&tool["versions"]).iter().map(Value::to_string);
        let versions = versions.collect::<Vec<_>>().join(", ");
        let here = match (tool["runs_version"].as_u64(), tool["tested"].as_bool()) {
            (Some(version), Some(true)) => format!("version {version} here"),
            (Some(version), _) => format!("version {version} here, which it wasn't tested with"),
            (None, _) => "can't run here".into(),
        };
        let (name, optional) = (field(tool, "name"), optional(tool));
        let full = format!("{name} (tested with version {versions}; {here}{optional})");
        (full, format!("{name} ({here})"))
    });
    let (tools, tools_short) = tools.unzip();
    vec![
        list(false, "Conflicts with", "conflicts"),
        list(false, "Can do without", "optional"),
        Fact {
            name: "Needs the skills",
            matters: false,
            items: skills.collect(),
            short: Vec::new(),
            known: 0,
        },
        list(true, "Says it needs", "requires"),
        list(true, "Says it may leave behind", "changes"),
        Fact {
            name: "Tools it may run",
            matters: true,
            items: tools,
            short: tools_short,
            known: known_tools,
        },
        list(true, MENTIONS, "mentions"),
    ]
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
    text.push_str(&author(&about, ""));

    text.push_str(&ours(&format!("Its checksum: {}", plan.pin.sha256)));
    let files = package.files().map(|(path, content)| (path, content.len()));
    let files: Vec<_> = files
        .map(|(path, len)| format!("{path} ({len} bytes)"))
        .collect();
    text.push_str(&ours(&format!("Its files: {}", files.join(", "))));
    let mut in_short = String::new();
    for fact in facts(&about, &names_known(computer)) {
        let (full, short) = (fact.in_full(), fact.in_short());
        if fact.matters {
            in_short.push_str(&ours(&format!("{}: {short}", fact.name)));
        }
        if !fact.matters || full != short {
            text.push_str(&ours(&format!("{}: {full}", fact.name)));
        }
    }
    // The problems come after the notes, so they are nearer to the question.
    for note in plan.noted() {
        text.push_str(&ours(&format!("Note: {note}")));
    }
    let problems = plan.problems();
    for problem in &problems {
        text.push_str(&ours(&format!("PROBLEM: {problem}")));
    }

    text.push_str(&ours(""));
    text.push_str(&ours(&format!("{} {}, in short:", m.id, m.version)));
    text.push_str(&in_short);
    let undeclared: BTreeSet<_> = package.undeclared(&computer.operations);
    if !undeclared.is_empty() {
        let names = undeclared.into_iter().collect::<Vec<_>>().join(", ");
        text.push_str(&ours(&format!("And these, WITHOUT SAYING SO: {names}")));
    }
    text.push_str(&ours(&match problems.len() {
        0 => "BetterStudio found no problems with its form.".into(),
        1 => "1 PROBLEM, listed above.".into(),
        more => format!("{more} PROBLEMS, listed above."),
    }));
    text.push_str(&ours(
        "Read its pages before you say yes: BetterStudio can't judge what they tell your agent to \
         do. BetterStudio itself runs nothing from the package.",
    ));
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
    use betterstudio_skill_store::{Approvals, Shelf, Store};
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
        let computer = computer(&betterstudio_core::daemon::registry());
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
        let tools: Vec<_> = operations.iter().filter(|op| op.tool.is_some()).collect();
        assert!(!tools.is_empty());
        let named = |facts: fn(&betterstudio_protocol::ToolFacts) -> Vec<String>| {
            let all = tools.iter().filter_map(|op| op.tool.as_ref());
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
            format!("{all:?}")
        };
        let versions: Vec<_> = (1..=99).map(|nth| 4_000_000_000_u32 + nth).collect();
        let known = |names: &BTreeSet<String>| many("wants", names.iter().map(|n| &**n).collect());
        for declared in [true, false] {
            let mentions = if declared { &others[..] } else { &[] };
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
                    for tool in &tools {
                        let mut versions = versions.clone();
                        versions.insert(0, tool.version.get());
                        toml += &format!(
                            "[[tools]]\nname = {:?}\nversions = {versions:?}\noptional = true\n",
                            tool.name.as_str()
                        );
                    }
                    for nth in 0..100 - tools.len() {
                        toml += &format!(
                            "[[tools]]\nname = \"{}.{}_{nth}\"\nversions = [1]\n\
                             optional = true\n",
                            "y".repeat(50),
                            "z".repeat(50)
                        );
                    }
                    toml + "[[skills]]" + rest
                }
                "SKILL.md" => text + &others.join(" ") + "\n",
                _ => text,
            });
            let short = text.split_once("in short:\n").unwrap().1;
            let rows = short.lines().count() + ROWS_OF_THE_QUESTION;
            // Each new tool takes room here. If this fails because there are many now, say less of
            // each, and don't hide one.
            assert!(rows <= 24, "{rows}: {short}");
            // Rows are broken between words.
            let short = short.replace("\n# ", " ");
            let list = |names: &BTreeSet<String>| Vec::from_iter(names.clone()).join(", ");
            let runs: Vec<_> = tools.iter().map(|tool| tool.name.as_str()).collect();
            for said in [
                format!("Says it needs: {} and ", list(&needs)),
                format!("Says it may leave behind: {} and ", list(&changes)),
                others.join(", "),
                "more, listed above".into(),
                "PROBLEMS, listed above.".into(),
            ] {
                assert!(short.contains(&said), "{said}: {short}");
            }
            for tool in runs {
                assert!(short.contains(&format!("{tool} (")), "{short}");
            }
            assert_eq!(short.contains("WITHOUT SAYING SO"), !declared, "{short}");
            // And everything is there in full further up.
            assert!(text.contains("4000000099"), "{text}");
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
}
