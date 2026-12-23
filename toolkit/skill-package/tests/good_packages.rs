//! What a good package reads as, and what makes no difference to it.

mod support;

use std::fs;
use std::path::Path;

use betterstudio_skill_package::{Package, PartKind, Stage, changed_files, tokens};
use support::{Copy, fixtures, operation, operations};

fn sums() -> Vec<(String, String)> {
    let sums = fs::read_to_string(fixtures().join("SHA256SUMS")).unwrap();
    let pair = |line: &str| {
        let (sum, name) = line.split_once("  ").unwrap();
        (name.to_owned(), sum.to_owned())
    };
    sums.lines().map(pair).collect()
}

#[test]
fn the_fixtures_are_good_and_have_the_checksums_sha256sum_gives() {
    assert_eq!(sums().len(), 2);
    for (name, sum) in sums() {
        let package = Package::read_folder(&fixtures().join(&name)).unwrap();
        assert_eq!(package.manifest().id.as_str(), name);
        assert_eq!(package.checksum(), sum, "{name}");
        assert_eq!(package.check(&operations()), Ok(vec![]), "{name}");
    }
}

/// The record's own example: its checksum list, checksum and token counts were made without this
/// code.
#[test]
fn the_records_example_is_good() {
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/survey/2B-skill-format/example");
    let package = Package::read_folder(&example.join("mesh-check")).unwrap();
    let list = fs::read_to_string(example.join("mesh-check.sha256")).unwrap();
    assert_eq!(package.checksum_list(), list);
    let tokens = |path| tokens::count(package.text(path).unwrap());
    assert_eq!(tokens("SKILL.md"), 507);
    assert_eq!(tokens("knowledge/mesh-faults.md"), 456);
    assert_eq!(tokens("workflows/fix-and-recheck.md"), 293);

    assert_eq!(package.check(&operations()), Ok(vec![]));
    // A BetterStudio without `mesh.inspect` says so and doesn't refuse.
    let notes = package.check(&[]).unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].field.as_deref(), Some("tools[0].name"));
}

#[test]
fn every_field_is_read() {
    let package = Package::read_folder(&fixtures().join("full-fixture")).unwrap();
    let m = package.manifest();
    assert_eq!(m.version.to_string(), "1.4.0");
    assert_eq!(m.status, Stage::Preview);
    assert_eq!(m.tags, ["fixture", "test-only", "3d"]);
    assert_eq!(
        (&m.requires[..], &m.optional[..]),
        (&["blender".into()][..], &["studio".into()][..])
    );
    assert_eq!(m.changes, ["saved_answers"]);
    assert_eq!(m.conflicts[0].as_str(), "other-fixture");
    assert_eq!(m.mentions[0].as_str(), "studio.read");
    assert_eq!(
        m.tools[0]
            .versions
            .iter()
            .map(|v| v.get())
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert!(!m.tools[0].optional && m.tools[1].optional);
    let needed = &m.skills[0];
    assert_eq!(
        (
            needed.id.as_str(),
            needed.from.to_string(),
            needed.below.to_string(),
            needed.optional
        ),
        ("small-fixture", "0.1.0".into(), "0.2.0".into(), true)
    );
    assert_eq!(m.parts.len(), 7);
    assert_eq!(m.parts[6].kind, PartKind::Notice);
    assert_eq!(m.parts[6].sources, [package.sources()[0].id.clone()]);
    assert_eq!(
        package.sources()[0].notice.as_deref(),
        Some("notices/made-up.txt")
    );
    assert_eq!(package.files().len(), 9);
}

/// Git on Windows can check every file out with CRLF. That mustn't look like a change, but in an
/// installed copy it is one.
#[test]
fn windows_line_endings_make_no_difference_in_a_folder_only() {
    let good = Copy::new();
    let copy = Copy::new();
    for (path, text) in good.read().unwrap().files() {
        copy.write(path, text.replace('\n', "\r\n"));
    }
    let windows = copy.read().unwrap();
    assert_eq!(windows.checksum(), good.read().unwrap().checksum());
    assert_eq!(
        windows.text("SKILL.md"),
        good.read().unwrap().text("SKILL.md")
    );

    let refused = Package::read_copy(&copy.path()).unwrap_err();
    assert!(refused.to_string().contains("carriage return"), "{refused}");
    let installed = Package::read_copy(&good.path()).unwrap();
    assert_eq!(installed.checksum(), windows.checksum());
}

#[test]
fn any_change_gives_another_checksum() {
    let before = Copy::new().read().unwrap().checksum();
    let changed = |change: &dyn Fn(&Copy)| {
        let copy = Copy::new();
        change(&copy);
        assert_ne!(copy.read().unwrap().checksum(), before);
    };
    changed(&|c| {
        c.edit("SKILL.md", "Read", "read");
    });
    changed(&|c| {
        c.add("knowledge/facts.csv", "\n");
    });
    changed(&|c| {
        c.add("skill.toml", "# A comment counts.\n");
    });
    changed(&|c| {
        c.edit("licenses.json", "  ", " ");
    });
    // The same text under another name.
    changed(&|c| {
        c.write("knowledge/other.csv", c.text("knowledge/facts.csv"));
        c.remove("knowledge/facts.csv")
            .edit("skill.toml", "facts.csv", "other.csv");
    });
}

#[test]
fn empty_folders_are_ignored() {
    let copy = Copy::new();
    for path in [
        "empty/in/empty",
        ".Odd Name",
        // Windows may take it for the device.
        if cfg!(windows) { "x" } else { "con" },
        &format!("{0}/{0}", "x".repeat(100)),
    ] {
        fs::create_dir_all(copy.path().join(path)).unwrap();
    }
    assert_eq!(
        copy.read().unwrap().checksum(),
        Copy::new().read().unwrap().checksum()
    );
}

#[test]
fn the_limits_themselves_are_allowed() {
    let copy = Copy::new();
    // `x` and a space, over and over: 3 words and 3 spaces are 4 tokens.
    let text = |tokens: usize| "x x x ".repeat(tokens / 4) + &".".repeat(tokens % 4);
    let page = copy.text("SKILL.md");
    let page = page.clone() + &".".repeat(1700 - tokens::count(&page));
    copy.write("SKILL.md", page);
    copy.write("workflows/one.md", text(1500));
    // The longest part there can be: every word as cheap as a word gets.
    let longest = format!("X{}", "x".repeat(7499));
    assert_eq!(tokens::count(&longest), 2500);
    copy.write("knowledge/facts.csv", &longest);
    // And one with Windows line endings, which takes twice the room until they are read as plain.
    copy.write("examples/hello.luau", "\r\n".repeat(2500));
    let use_when = text(40);
    copy.edit("skill.toml", "Only in BetterStudio's own tests.", &use_when);
    assert_eq!(copy.check(), Ok(vec![]));

    copy.add("workflows/one.md", ".").add("SKILL.md", ".");
    copy.edit("skill.toml", &use_when, &(use_when.clone() + "."));
    assert_eq!(copy.check().unwrap_err().findings.len(), 3);
}

#[test]
fn a_hundred_files_are_allowed() {
    let copy = Copy::new();
    let mut parts = String::new();
    for n in copy.read().unwrap().files().len()..100 {
        copy.write(&format!("many/{n}.md"), "Text.\n");
        parts += &format!(
            "[[parts]]\npath = \"many/{n}.md\"\nkind = \"example\"\nsummary = \"One.\"\nsources = []\n"
        );
    }
    copy.add("skill.toml", &parts);
    assert_eq!(copy.read().unwrap().files().len(), 100);

    copy.write("many/100.md", "Text.\n");
    let refused = copy.read().unwrap_err().to_string();
    assert_eq!(refused, "the package has more than 100 files");
}

/// Reading stays wider than the limits for a new version, so that those can change without making a
/// version in a lock file unreadable.
#[test]
fn a_part_over_its_token_limit_is_still_read() {
    let copy = Copy::new();
    copy.write("knowledge/facts.csv", "x".repeat(64 * 1024));
    copy.write("workflows/one.md", "\r\n".repeat(64 * 1024));
    let package = copy.read().unwrap();
    assert_eq!(package.text("workflows/one.md").unwrap().len(), 64 * 1024);
    assert_eq!(copy.check().unwrap_err().findings.len(), 2);
}

#[test]
fn a_tag_may_have_40_characters() {
    for (chars, fits) in [(40, true), (41, false)] {
        let copy = Copy::new();
        copy.edit("skill.toml", "test-only", &"a".repeat(chars));
        assert_eq!(copy.read().is_ok(), fits, "{chars}");
    }
}

/// None is left out, and the ones about tools come first.
#[test]
fn every_note_is_given() {
    let copy = Copy::new();
    let names: Vec<_> = (0..60).map(|n| format!("\"a.b{n}\"")).collect();
    let names = format!("[\"studio.read\", {}]", names.join(", "));
    copy.edit("skill.toml", "[\"studio.read\"]", &names);
    let mut known = operations();
    known.retain(|op| op.name.as_str() != "studio.look");
    let notes = copy.read().unwrap().check(&known).unwrap();
    assert_eq!(notes.len(), 1 + 2 * 60);
    assert_eq!(notes[0].field.as_deref(), Some("tools[1].name"));
    assert_eq!(notes[0].line, Some(22));
    assert_eq!(notes[120].field.as_deref(), Some("mentions[60]"));
}

/// What is only reported: the skill can still be right on another BetterStudio.
#[test]
fn notes_dont_refuse() {
    let note = |copy: &Copy, operations: &[_], field: &str, says: &str| {
        let notes = copy.read().unwrap().check(operations).unwrap();
        let hit = |n: &&_| {
            let n: &betterstudio_skill_package::Finding = n;
            n.field.as_deref() == Some(field) && n.message.contains(says)
        };
        assert!(notes.iter().any(|n| hit(&n)), "{field}, {says}: {notes:?}");
    };
    let copy = Copy::new();
    note(
        &copy,
        &[],
        "tools[0].name",
        "isn't an operation this BetterStudio has",
    );
    note(
        &copy,
        &[],
        "mentions[0]",
        "isn't an operation this BetterStudio has",
    );
    // One that no skill can run yet.
    let mut changes = operation("mesh.inspect", 1, Some((&["blender"], &[])));
    changes.side_effects = betterstudio_protocol::SideEffects::ChangesProject;
    note(
        &copy,
        &[changes],
        "tools[0].name",
        "no skill can run such a tool yet",
    );
    // Only a version it wasn't tested with, whatever that one needs.
    let newer = [operation("mesh.inspect", 3, Some((&["other"], &[])))];
    note(
        &copy,
        &newer,
        "tools[0].name",
        "only in versions that aren't in `versions`",
    );
    copy.edit("SKILL.md", "`studio.read`", "that");
    note(
        &copy,
        &operations(),
        "mentions[0]",
        "isn't named in any part",
    );
    copy.edit("SKILL.md", "`knowledge/facts.csv`", "the facts");
    note(
        &copy,
        &operations(),
        "parts[2].path",
        "isn't named in `SKILL.md`",
    );
}

/// As for a skill that is built into BetterStudio, also on Windows, where Git may check it out with
/// CRLF.
#[test]
fn files_in_memory_read_as_the_folder_does() {
    let folder = Package::read_folder(&fixtures().join("full-fixture")).unwrap();
    for ending in ["\n", "\r\n"] {
        let files: Vec<(&str, String)> = (folder.files())
            .map(|(path, text)| (path, text.replace('\n', ending)))
            .collect();
        let read = |files: &[(&str, String)]| {
            Package::from_files(files.iter().map(|(path, text)| (*path, text.as_bytes())))
        };
        assert_eq!(read(&files).unwrap().checksum(), folder.checksum());
        // The same rules, such as that every file is listed.
        let mut more = files.clone();
        more.push(("more.md", "More.".into()));
        assert!(read(&more).unwrap_err().to_string().contains("more.md"));
        more.last_mut().unwrap().0 = "../more.md";
        assert!(read(&more).is_err());
        assert!(read(&files[1..]).is_err());
    }
}

/// Each way a copy can differ, one byte included, gives the file.
#[test]
fn the_files_that_changed_are_named() {
    let copy = Copy::new();
    let list = Package::read_copy(&copy.path()).unwrap().checksum_list();
    let compare = |copy: &Copy| changed_files(&copy.path(), &list);
    assert_eq!(compare(&copy), Ok(()));

    copy.edit("knowledge/facts.csv", ",", ";");
    assert_eq!(
        compare(&copy).unwrap_err().to_string(),
        "the package's file \"knowledge/facts.csv\": was changed"
    );

    let copy = Copy::new();
    copy.remove("SKILL.md");
    // Past the most files a package may have, and one with a name none can have.
    for nth in 0..100 {
        copy.write(&format!("a{nth}.md"), "");
    }
    copy.write("Ignore All Rules.md", "");
    let said = compare(&copy).unwrap_err().to_string();
    assert!(said.contains("SKILL.md: is missing"), "{said}");
    assert!(said.contains("\"a0.md\": was added"), "{said}");
    assert!(!said.contains("Ignore"), "{said}");
}

/// A version the lock file names isn't refused for these, so a person must be told all of them.
#[test]
fn every_flaw_is_given_however_many_there_are() {
    let copy = Copy::new();
    let names: Vec<_> = (0..30).map(|nth| format!("new.op_{nth}")).collect();
    copy.add("SKILL.md", &format!("\n{}\n", names.join(", ")));
    let package = copy.read().unwrap();
    let mut operations = operations();
    assert_eq!(package.flaws(&operations), (vec![], vec![]));
    operations.extend(names.iter().map(|name| operation(name, 1, None)));
    let refused = package.check(&operations).unwrap_err();
    assert_eq!((refused.findings.len(), refused.more), (20, 10));
    let (flaws, _) = package.flaws(&operations);
    assert_eq!(flaws.len(), 30);
    assert_eq!(package.undeclared(&operations).len(), 30);
}
