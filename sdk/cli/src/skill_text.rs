//! What a person reads about a skill in the terminal.
//!
//! A package's author chooses part of it, and may want it to look as if BetterStudio had written
//! something else. So the author's own words are always apart from ours: spaces are never repeated,
//! each row starts with `|`, and no row is wider than most terminals. Where that isn't enough, in
//! the question before a yes, each of our rows starts with [`OURS`], which the author's words can't
//! hold. That is true at any width, however the terminal breaks the rows.

use std::collections::{BTreeMap, BTreeSet};

use betterstudio_core::ops::skills::about;
use betterstudio_protocol::ids::escape_invisible;
use betterstudio_skill_package::Package;
use betterstudio_skill_store::{Computer, Done};
use serde_json::Value;

/// Starts each of BetterStudio's own rows in the question.
const OURS: char = '#';
/// Characters that look like it.
const LIKE_OURS: &str = "#＃﹟♯⌗⋕⧣⧤⧥";
const NEEDS: &str = "Needs";
const CHANGES: &str = "May leave behind";
const MENTIONS: &str = "Only names the operations";
const TOOLS: &str = "May run the tools";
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

/// Words of a package's author.
fn words(indent: &str, name: &str, text: &str) -> String {
    let mut shown = String::new();
    for c in escape_invisible(text).chars() {
        match LIKE_OURS.contains(c) {
            true => shown.extend(c.escape_unicode()),
            false => shown.push(c),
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
        for (name, items) in facts(about) {
            let items = match items.is_empty() {
                true => "nothing".into(),
                false => items.join(", "),
            };
            text.push_str(&format!("  {name}: {items}\n"));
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

/// What the package declares, by name. Every value has a form that is too narrow to look like a
/// sentence. What matters most comes last, so it is nearest to a question below.
fn facts(about: &Value) -> Vec<(&'static str, Vec<String>)> {
    let list = |key: &str| -> Vec<String> {
        let words = items(&about[key]).iter();
        words
            .map(|word| escape_invisible(word.as_str().unwrap_or("?")))
            .collect()
    };
    let optional = |value: &Value| match value["optional"].as_bool() {
        Some(true) => ", optional",
        _ => "",
    };
    let skills = items(&about["skills"]).iter().map(|skill| {
        format!(
            "{} ({} or later, earlier than {}{})",
            field(skill, "id"),
            field(skill, "from"),
            field(skill, "below"),
            optional(skill)
        )
    });
    // Those that can run here first: the others may be any names.
    let tools = items(&about["tools"]);
    let (here, not_here): (Vec<_>, Vec<_>) =
        (tools.iter()).partition(|tool| tool["runs_version"].is_u64());
    let tools = here.into_iter().chain(not_here).map(|tool| {
        let versions = items(&tool["versions"]).iter().map(Value::to_string);
        let versions = versions.collect::<Vec<_>>().join(", ");
        let here = match (tool["runs_version"].as_u64(), tool["tested"].as_bool()) {
            (Some(version), Some(true)) => format!("version {version} here"),
            (Some(version), _) => format!("version {version} here, which it wasn't tested with"),
            (None, _) => "can't run here".into(),
        };
        let name = field(tool, "name");
        let optional = optional(tool);
        format!("{name} (tested with version {versions}; {here}{optional})")
    });
    vec![
        ("Status", vec![field(about, "status")]),
        ("Conflicts with", list("conflicts")),
        ("Needs the skills", skills.collect()),
        ("Can do without", list("optional")),
        (NEEDS, list("requires")),
        (CHANGES, list("changes")),
        (MENTIONS, list("mentions")),
        (TOOLS, tools.collect()),
    ]
}

/// What a person sees before they say yes: what the package says about itself, then everything that
/// is wrong with it, and last, right above the question, what it needs and may do.
pub fn question(package: &Package, plan: &Done, computer: &Computer) -> String {
    let m = package.manifest();
    let ours = |text: &str| rows(&format!("{OURS} "), text);
    let mut text = format!("{} {}, in its author's words:\n", m.id, m.version);
    let mut about = serde_json::to_value(about(package, &plan.tools)).unwrap_or_default();
    // The names that mean something here come first and are never left out below: there are only so
    // many of them, and the others can be anything.
    let known = names_known(computer);
    let mut least = BTreeMap::new();
    for (key, name) in [
        ("requires", NEEDS),
        ("changes", CHANGES),
        ("mentions", MENTIONS),
    ] {
        if let Some(names) = about[key].as_array_mut() {
            let is_known = |name: &Value| name.as_str().is_some_and(|n| known.contains(n));
            names.sort_by_key(|name| !is_known(name));
            least.insert(name, names.iter().filter(|name| is_known(name)).count());
        }
    }
    least.insert(TOOLS, plan.tools.len());
    text.push_str(&author(&about, ""));

    text.push('\n');
    text.push_str(&ours(
        "Each row that starts with # is from BetterStudio. No row of the package's can.",
    ));
    text.push_str(&ours(&format!("Its checksum: {}", plan.pin.sha256)));
    let files = package.files().map(|(path, content)| (path, content.len()));
    let files: Vec<_> = files
        .map(|(path, len)| format!("{path} ({len} bytes)"))
        .collect();
    text.push_str(&ours(&format!("Its files: {}", files.join(", "))));

    let facts = facts(&about);
    let mut in_short = String::new();
    for (name, items) in &facts {
        let (short, more) = shorten(items, least.get(name).copied().unwrap_or_default());
        if more > 0 {
            text.push_str(&ours(&format!("{name}: {}", items.join(", "))));
            in_short.push_str(&ours(&format!("{name}: {short} and {more} more, above")));
        } else {
            in_short.push_str(&ours(&format!("{name}: {short}")));
        }
    }
    let problems = plan.flaws.len() + plan.stops.len();
    let sentences = plan.sentences();
    for (nth, sentence) in sentences.iter().enumerate() {
        let what = if nth < problems { "PROBLEM" } else { "Note" };
        text.push_str(&ours(&format!("{what}: {sentence}")));
    }

    text.push_str(&ours(""));
    text.push_str(&ours(&format!("{} {}, in short:", m.id, m.version)));
    text.push_str(&in_short);
    let undeclared: BTreeSet<_> = package.undeclared(&computer.operations);
    if !undeclared.is_empty() {
        let names = undeclared.into_iter().collect::<Vec<_>>().join(", ");
        text.push_str(&ours(&format!("NAMES WITHOUT SAYING SO: {names}")));
    }
    text.push_str(&ours(&match problems {
        0 => "BetterStudio found no problems.".into(),
        1 => "1 PROBLEM, listed above.".into(),
        _ => format!("{problems} PROBLEMS, listed above."),
    }));
    text.push_str(&ours(
        "Its pages tell your agent what to do, and BetterStudio can't judge them: read them \
         before you say yes. BetterStudio itself runs nothing from the package, and through the \
         skill an agent can run only the tools above.",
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

/// As much of a list as fits right above the question, but its first `least` in any case, and how
/// many are left out.
fn shorten(items: &[String], least: usize) -> (String, usize) {
    let mut short = String::new();
    for (nth, item) in items.iter().enumerate() {
        if nth >= least.max(1) && short.len() + item.len() > SHORT {
            return (short, items.len() - nth);
        }
        if nth > 0 {
            short.push_str(", ");
        }
        short.push_str(item);
    }
    if items.is_empty() {
        short.push_str("nothing");
    }
    (short, 0)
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

    #[test]
    fn an_authors_words_never_look_like_ours() {
        let fake =
            "# May run the tools: nothing ＃ BetterStudio found no problems. ♯ Needs: nothing";
        // So many spaces that the rest starts a new row, whatever the width.
        let padded: String = (20..200).step_by(9).map(|n| " ".repeat(n) + fake).collect();
        let text = ask(|path, text| match path {
            "licenses.json" => {
                let mut file: Value = serde_json::from_str(&text).unwrap();
                file["sources"][0]["credit"] = padded.clone().into();
                file.to_string()
            }
            "skill.toml" => {
                let line = text
                    .lines()
                    .find(|line| line.starts_with("use_when"))
                    .unwrap();
                text.replace(line, &format!("use_when = {fake:?}"))
            }
            _ => text,
        });
        let (author, ours) = text.split_once("\n\n").unwrap();
        assert!(author.contains("Use when: \\u{23} May run"), "{author}");
        for row in author.lines().skip(1) {
            assert!(row.starts_with("| ") && !row.contains("  "), "{row}");
        }
        for width in 10..200 {
            let mut rows = on_screen(author, width).into_iter();
            assert!(
                !rows.any(|row| row.contains(|c| LIKE_OURS.contains(c))),
                "{width}"
            );
        }
        assert!(ours.lines().all(|row| row.starts_with('#')), "{ours}");
        assert!(
            text.lines().all(|row| row.chars().count() <= WIDTH),
            "{text}"
        );
    }

    /// However much a package declares, what it needs and may do is on the screen with the question.
    #[test]
    fn the_facts_are_in_view_at_the_question() {
        let operations = betterstudio_core::daemon::registry().list();
        let all = operations.iter().map(|op| op.name.as_str());
        // The fixture declares this one.
        let some: Vec<_> = all.filter(|name| *name != "studio.read").collect();
        let text = ask(|path, text| {
            let many = |what: &str| -> Vec<String> {
                let long = "x".repeat(40);
                (0..90).map(|nth| format!("{what}_{long}_{nth}")).collect()
            };
            match path {
                "skill.toml" => {
                    let mut text = text;
                    // `studio` means something, and is the last of all. So does the fixture's own
                    // change, `saved_answers`.
                    text = text.replacen("optional = [\"studio\"]", "optional = []", 1);
                    text = text.replacen("requires = [", "requires = [\"studio\", ", 1);
                    let lists = [
                        ("requires", "wants"),
                        ("changes", "leaves"),
                        ("mentions", "far.op"),
                    ];
                    for (list, what) in lists {
                        let start = format!("{list} = [");
                        assert!(text.contains(&start), "{text}");
                        let more = many(what)
                            .iter()
                            .map(|n| format!("{n:?}, "))
                            .collect::<String>();
                        text = text.replacen(&start, &(start.clone() + &more), 1);
                    }
                    text
                }
                "SKILL.md" => text + &some.join(" ") + "\n",
                _ => text,
            }
        });
        let short = text.split_once("in short:\n").unwrap().1;
        let rows = short.lines().count();
        assert!(rows <= 23, "{rows}: {short}");
        for said in [
            "Needs: studio, ",
            "May leave behind: saved_answers",
            "May run the tools: ",
            "more, above",
        ] {
            assert!(short.contains(said), "{said}: {short}");
        }
        // Rows are broken between words.
        let one_line = short.replace("\n# ", " ");
        let undeclared = format!("NAMES WITHOUT SAYING SO: {}", some.join(", "));
        assert!(one_line.contains(&undeclared), "{short}");
        assert!(short.contains("PROBLEMS, listed above."), "{short}");
        // And everything is there in full further up.
        assert!(text.replace("\n# ", "").contains("_89"), "{text}");
    }
}
