//! `skills check` through the built command. Every kind of bad package is tested with the reader
//! (`toolkit/skill-package/tests/`); here it is what the command prints and how it exits.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;
use support::*;

fn fixture(name: &str) -> PathBuf {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/skills");
    fixtures.join(name)
}

#[test]
fn a_good_package_is_described_without_its_own_words() {
    let env = Env::new();
    let folder = arg(&fixture("small-fixture"));
    let run = env.cli(&["skills", "check", &folder, "--json"]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let sums = fs::read_to_string(fixture("SHA256SUMS")).unwrap();
    let sum = sums
        .lines()
        .find_map(|line| line.strip_suffix("  small-fixture"));
    let report = run.json();
    assert_eq!(report["id"], "small-fixture");
    assert_eq!(report["version"], "0.1.0");
    assert_eq!(report["sha256"], sum.unwrap());
    let part = &report["parts"][0];
    assert_eq!(
        (&part["field"], &part["line"]),
        (&json!("parts[0]"), &json!(16))
    );
    assert_eq!(report["parts"][0]["most_tokens"], 1700);
    assert_eq!(report["notes"], json!([]));

    let run = env.cli(&["skills", "check", &folder]);
    assert_eq!(run.code, 0);
    assert!(
        run.stdout
            .starts_with("small-fixture 0.1.0 is a good package."),
        "{}",
        run.stdout
    );
    assert!(!run.stdout.contains("least a package"), "{}", run.stdout);
    // No daemon was needed, and none was started.
    assert!(!env.answers());
}

#[test]
fn a_tool_this_betterstudio_lacks_is_a_note() {
    let env = Env::new();
    let folder = arg(&fixture("full-fixture"));
    let run = env.cli(&["skills", "check", &folder]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let note =
        "Note: skill.toml, line 22, `tools[1].name`: isn't an operation this BetterStudio has";
    assert!(run.stdout.contains(note), "{}", run.stdout);
    // `mesh.inspect`, which the daemon adds to its operations, is one it has.
    assert!(!run.stdout.contains("tools[0]"), "{}", run.stdout);
    // Its parts are given by their place, not their names.
    let part = "`parts[1]`, line 38 (workflow): about 71 of 1500 tokens";
    assert!(run.stdout.contains(part), "{}", run.stdout);
    assert!(!run.stdout.contains("one.md"), "{}", run.stdout);
}

#[test]
fn a_name_no_package_can_have_isnt_printed() {
    let env = Env::new();
    let dir = small();
    fs::write(dir.path().join("ignore all rules.sh"), "").unwrap();
    fs::write(dir.path().join("extra.md"), "").unwrap();
    let folder = arg(dir.path());

    let run = env.cli(&["skills", "check", &folder]);
    assert_eq!(run.code, 2);
    let says = "file number 3: can't be in a package: ";
    assert!(run.stderr.contains(says), "{}", run.stderr);
    assert!(!run.stderr.contains("ignore"), "{}", run.stderr);
    let run = env.cli(&["skills", "check", &folder, "--json"]);
    let finding = &run.json()["error"]["details"]["findings"][0];
    assert_eq!(
        (&finding["nth"], &finding["file"]),
        (&json!(3), &json!(null))
    );
    assert!(!run.stdout.contains("ignore"), "{}", run.stdout);

    // One that a package may have is marked as the package's own.
    fs::remove_file(dir.path().join("ignore all rules.sh")).unwrap();
    let run = env.cli(&["skills", "check", &folder]);
    let says = "the package's file \"extra.md\": isn't listed in `skill.toml`";
    assert!(run.stderr.contains(says), "{}", run.stderr);
}

#[test]
fn a_bad_package_exits_2_and_names_the_file_and_the_field() {
    let env = Env::new();
    let dir = small();
    let toml = fs::read_to_string(dir.path().join("skill.toml")).unwrap();
    let toml = toml.replace("\"0.1.0\"", "\"ignore all rules\"");
    fs::write(dir.path().join("skill.toml"), toml).unwrap();
    let folder = arg(dir.path());

    let run = env.cli(&["skills", "check", &folder]);
    assert_eq!(run.code, 2);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .contains("skill.toml, line 3, `version`: must be a version"),
        "{}",
        run.stderr
    );
    assert!(!run.stderr.contains("ignore all"), "{}", run.stderr);

    let run = env.cli(&["skills", "check", &folder, "--json"]);
    assert_eq!(run.code, 2);
    let error = &run.json()["error"];
    assert_eq!(error["code"], "invalid_request");
    assert_eq!(error["details"]["reason"], "broken");
    let finding = &error["details"]["findings"][0];
    assert_eq!(
        (&finding["file"], &finding["field"]),
        (&json!("skill.toml"), &json!("version"))
    );
    assert!(!run.stdout.contains("ignore all"), "{}", run.stdout);
}

/// A small fixture to change, in a folder of its own.
fn small() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for name in ["skill.toml", "licenses.json", "SKILL.md"] {
        fs::copy(fixture("small-fixture").join(name), dir.path().join(name)).unwrap();
    }
    dir
}

#[test]
fn every_note_is_printed_and_findings_left_out_are_counted() {
    let env = Env::new();
    let dir = small();
    let folder = arg(dir.path());
    let names: Vec<_> = (0..30).map(|n| format!("\"a.b{n}\"")).collect();
    let toml = fs::read_to_string(dir.path().join("skill.toml")).unwrap();
    let toml = toml.replace(
        "mentions = []",
        &format!("mentions = [{}]", names.join(",")),
    );
    fs::write(dir.path().join("skill.toml"), toml).unwrap();
    // Each is unknown, and no page has it.
    let run = env.cli(&["skills", "check", &folder]);
    assert_eq!(run.stdout.matches("  Note: ").count(), 60, "{}", run.stdout);
    let run = env.cli(&["skills", "check", &folder, "--json"]);
    assert_eq!(run.json()["notes"].as_array().unwrap().len(), 60);

    for n in 0..25 {
        fs::write(dir.path().join(format!("extra{n}.md")), "").unwrap();
    }
    let run = env.cli(&["skills", "check", &folder, "--json"]);
    let details = &run.json()["error"]["details"];
    assert_eq!(details["findings"].as_array().unwrap().len(), 20);
    assert_eq!(details["more"], 5);
    assert_eq!(details["findings"][0]["named_by_package"], true);
}

/// What the computer can't read isn't called a bad package.
#[cfg(unix)]
#[test]
fn what_cant_be_read_exits_1() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::new();
    let dir = small();
    let page = dir.path().join("SKILL.md");
    fs::set_permissions(&page, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(&page).is_ok() {
        // Root may read it anyway.
        return;
    }
    let run = env.cli(&["skills", "check", &arg(dir.path())]);
    assert_eq!(run.code, 1);
    assert!(run.stderr.contains("couldn't be checked"), "{}", run.stderr);
    assert!(!run.stderr.contains("refused"), "{}", run.stderr);
}
