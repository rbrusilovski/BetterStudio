//! Check 3: nothing fetched may end up in Git, a pull request, a test's output or the evidence
//! store. The first tests plant made-up text and look for it. The last one looks through this
//! repository, in every test run, for the signs of a snapshot or of Roblox's files that can be
//! recognised without having them.

use std::process::Command;

use betterstudio_knowledge::fetch::KEEP_OUT;
use betterstudio_knowledge::leaks::{Finding, Index};
use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::store::APPLICATION_ID;
use betterstudio_knowledge::testing::{PAGE, WIDGET, World};

fn index() -> Index {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::at(dir.path().join("knowledge")).unwrap();
    World::new().fetch(&place).unwrap();
    Index::new(&place.open().unwrap()).unwrap()
}

fn one(found: Vec<Finding>, what: &str) -> Finding {
    assert_eq!(found.len(), 1, "{what}: {found:?}");
    found.into_iter().next().unwrap()
}

/// One sentence of the made-up page.
const COPIED: &str = "Widgets whir when their spindle turns, which only the workshop may do while nobody is looking.";

#[test]
fn copied_text_is_found_however_it_is_laid_out() {
    assert!(PAGE.contains(COPIED));
    let index = index();
    let wrapped = COPIED
        .replace(", which only", ",\n/// which ONLY")
        .replace(" may ", "  **may** ");
    let json = serde_json::json!({"note": COPIED.replace(' ', "\n")}).to_string();
    for (what, text, line) in [
        (
            "a pull request",
            format!("## What\n\nSee below.\n\n> {COPIED}\n"),
            5,
        ),
        (
            "a comment in code",
            format!("fn a() {{}}\n/// {wrapped}\nfn b() {{}}\n"),
            2,
        ),
        ("JSON", json, 1),
        (
            "a test's output",
            format!("panicked at a.rs:3: left: {COPIED:?}"),
            1,
        ),
    ] {
        let found = one(index.scan(&text), what);
        assert_eq!((found.line, found.engine_data), (line, false), "{what}");
        assert_eq!(found.matches, "docs:content/en-us/whirring.md", "{what}");
    }
    let whole = index.scan(WIDGET);
    assert!(whole.iter().any(|f| !f.engine_data) && whole.iter().any(|f| f.engine_data));
}

#[test]
fn engine_data_is_found_in_the_ways_people_write_it() {
    let index = index();
    for (what, text) in [
        (
            "Luau types",
            "function Widget:Assemble(spindle: Spindle, turns: int): AssemblyResult",
        ),
        ("Markdown", "`Assemble(spindle: Spindle, turns: int)`"),
        (
            "a Rust test",
            r#"("Assemble", &[("spindle", "Spindle"), ("turns", "int")])"#,
        ),
        (
            "JSON",
            r#"{"name": "Assemble", "parameters": [{"name": "spindle", "type": "Spindle"}, {"name": "turns", "type": "int"}]}"#,
        ),
        (
            "a reference entry",
            "- name: Widget.Blueprint\n  summary: |\n    Short.\n  type: PlanString\n",
        ),
        (
            "an enum's entry",
            "name: Finish\nitems:\n  - name: Glossy\n    summary: Shiny.\n    value: 17\n",
        ),
        ("one parameter", "`Widget:Polish(cloth: Cloth)`"),
        (
            "one parameter, untyped",
            "Widget:Polish(cloth) returns Shine",
        ),
        (
            "a return type",
            "local shine: Shine = Widget:Polish() -> Shine",
        ),
        (
            "a return type in words",
            "`Widget:Assemble` returns an `AssemblyResult`.",
        ),
        ("a parent, as code", "class Widget extends Gizmo"),
        ("a parent, with a colon", "`Widget` : `Gizmo`"),
        ("a parent, in words", "Widget is a subclass of Gizmo"),
        ("a parent's entry", "name: Widget\ninherits:\n  - Gizmo\n"),
        (
            "a returned value's entry",
            "- name: Widget:Polish\n  returns:\n    - type: Shine\n",
        ),
        ("a property called like a field", "Widget.Name: Label"),
        ("a tag", "| Widget.Blueprint | Shy |"),
        ("a capability", "Widget.Blueprint: capabilities ForemanOnly"),
        ("thread safety", "Widget:Polish | ReadSafe"),
        (
            "a table of short names",
            "## Widget\n\n| Name | Type |\n|---|---|\n| Blueprint | PlanString |\n| Speed | float |\n\
             | Name | Label |\n| Polish | Shine |\n",
        ),
        ("a property's type", "Widget.Blueprint: PlanString"),
        ("its security", "Widget.Blueprint | WorkshopSecurity"),
        ("inheritance", "Widget inherits Gizmo"),
        ("an enum's value", "Finish.Glossy = 17"),
    ] {
        let found = index.scan(text);
        assert!(found.iter().any(|f| f.engine_data), "{what}: {found:?}");
    }
}

#[test]
fn a_finding_never_shows_the_text() {
    let found = format!(
        "{:?}",
        index().scan(&format!("{COPIED} Widget.Blueprint: PlanString"))
    );
    assert!(found.contains("whirring.md"), "{found}");
    for secret in ["spindle", "nobody", "PlanString"] {
        assert!(!found.contains(secret), "{secret}");
    }
}

#[test]
fn our_own_words_names_and_ordinary_code_are_fine() {
    let index = index();
    for text in [
        "A widget makes a quiet noise as it spins. See the Whirring page in the docs.",
        "Look up `Widget.Blueprint`, `Widget:Assemble` and `Finish.Glossy`.",
        "Speed: float\nif widget: Gizmo then end",
        "local widget = Workshop.new('Widget')\nwidget:Assemble(mySpindle, 3)\n",
        "1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0",
        "",
    ] {
        assert_eq!(index.scan(text), [], "{text}");
    }
}

#[test]
fn a_copy_in_an_evidence_store_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("evidence.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE evidence (seq INTEGER PRIMARY KEY, record TEXT) STRICT")
        .unwrap();
    let record =
        |note: &str| serde_json::json!({"checks": [{"name": "x", "note": note}]}).to_string();
    db.execute(
        "INSERT INTO evidence (record) VALUES (?1)",
        [record("Read back and matched.")],
    )
    .unwrap();
    let scan = || index().scan(&String::from_utf8_lossy(&std::fs::read(&path).unwrap()));
    assert_eq!(scan(), []);
    db.execute(
        "INSERT INTO evidence (record) VALUES (?1)",
        [record(COPIED)],
    )
    .unwrap();
    assert!(!one(scan(), "the planted record").engine_data);
}

/// What can be recognised without a snapshot. Returns what is wrong with a file, if anything.
fn sign_of_a_snapshot(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"SQLite format 3\0")
        && bytes.get(68..72) == Some(&APPLICATION_ID.to_be_bytes())
    {
        return Some("it is a knowledge snapshot's database");
    }
    let text = String::from_utf8_lossy(bytes);
    // The code that writes the line holds it too, as a constant.
    if text.starts_with(KEEP_OUT) {
        return Some("it is a knowledge snapshot's notices");
    }
    // Every reference entry has this field. The made-up ones in this crate have a handful.
    if text.matches("deprecation_message:").count() >= 20 {
        return Some("it looks like Roblox's engine reference");
    }
    // The address in the comment at the top of every reference file.
    if text
        .lines()
        .take(5)
        .any(|line| line.starts_with("# ") && line.contains("documentation-issues/"))
    {
        return Some("it starts like a file of Roblox's engine reference");
    }
    None
}

#[test]
fn the_signs_of_a_snapshot_are_recognised() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::at(dir.path().join("knowledge")).unwrap();
    World::new().fetch(&place).unwrap();
    let folder = std::fs::read_dir(place.root())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.is_dir())
        .unwrap();
    for name in ["knowledge.db", "NOTICES.txt"] {
        let bytes = std::fs::read(folder.join(name)).unwrap();
        assert!(sign_of_a_snapshot(&bytes).is_some(), "{name}");
    }
    assert!(sign_of_a_snapshot(WIDGET.repeat(5).as_bytes()).is_some());
    let header = "# Made by a machine.\n# See\n# https://example.com/documentation-issues/1\n";
    assert!(sign_of_a_snapshot(header.as_bytes()).is_some());
    assert_eq!(sign_of_a_snapshot(b"fn main() {}\n"), None);
}

#[test]
fn this_repository_holds_no_snapshot() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let list = Command::new("git")
        .args([
            "-C",
            root,
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .output()
        .expect("git runs");
    assert!(list.status.success(), "this test needs a Git checkout");
    let names = String::from_utf8(list.stdout).unwrap();
    let mut looked = 0;
    for name in names.split('\0').filter(|name| !name.is_empty()) {
        let Ok(bytes) = std::fs::read(format!("{root}/{name}")) else {
            continue;
        };
        looked += 1;
        if let Some(why) = sign_of_a_snapshot(&bytes) {
            panic!("{name} must not be committed: {why} (decision 0016)");
        }
    }
    assert!(looked > 100, "only {looked} files");
}
