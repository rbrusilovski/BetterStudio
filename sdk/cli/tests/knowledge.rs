//! `betterstudio knowledge`, on a snapshot of made-up sources: no network, no daemon and no real
//! source text (roadmap 2D, checks 3 and 4).

use std::path::Path;
use std::process::{Command, Output, Stdio};

use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::testing::{PAGE, World};
use serde_json::Value;

/// A knowledge folder and a repository, both thrown away afterwards.
struct Setup {
    dir: tempfile::TempDir,
}

impl Setup {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("repo")).unwrap();
        Self { dir }
    }

    fn with_snapshot() -> Self {
        let setup = Self::new();
        World::new().fetch(&setup.place()).unwrap();
        setup
    }

    fn place(&self) -> Place {
        Place::at(self.dir.path().join("knowledge")).unwrap()
    }

    fn repo(&self) -> std::path::PathBuf {
        self.dir.path().join("repo")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_betterstudio"));
        command
            .arg("knowledge")
            .args(args)
            .current_dir(self.repo())
            .env(
                "BETTERSTUDIO_KNOWLEDGE_DIR",
                self.dir.path().join("knowledge"),
            );
        command
    }

    fn json(&self, args: &[&str]) -> (i32, Value) {
        let output = self.command(args).arg("--json").output().unwrap();
        (
            code(&output),
            serde_json::from_slice(&output.stdout).unwrap(),
        )
    }

    fn git(&self, args: &[&str]) {
        let output = Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
            .args(args)
            .current_dir(self.repo())
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.repo().join(name), text).unwrap();
    }
}

fn code(output: &Output) -> i32 {
    output.status.code().unwrap()
}

/// A sentence of the made-up page, and what no answer may show.
const COPIED: &str = "Widgets whir when their spindle turns, which only the workshop may do while nobody is looking.";
const SECRET: &str = "spindle";

#[test]
fn status_shows_the_sources_and_then_what_is_missing() {
    let setup = Setup::with_snapshot();
    let (exit, status) = setup.json(&["status"]);
    assert_eq!(exit, 0, "{status}");
    let snapshot = &status["snapshot"];
    assert_eq!(snapshot["studio_build"], "0.1.2.3");
    assert_eq!(snapshot["sources"][0]["commit"], "1".repeat(40));
    assert_eq!(
        (&snapshot["engine_data"], &snapshot["missing"]),
        (&true.into(), &Value::Array(vec![]))
    );

    let (exit, removed) = setup.json(&["remove-engine-data"]);
    assert_eq!(
        (exit, &removed["command"]),
        (0, &"remove_engine_data".into()),
        "{removed}"
    );
    let (exit, after) = setup.json(&["status"]);
    assert_eq!(exit, 0);
    assert_eq!(after["snapshot"]["engine_data"], false);
    assert_eq!(
        after["snapshot"]["symbols"], snapshot["symbols"],
        "every name is still there"
    );
    let text = String::from_utf8(setup.command(&["status"]).output().unwrap().stdout).unwrap();
    assert!(text.contains("Engine data was removed. Missing:"), "{text}");
    assert_eq!(
        text.matches("\n    - ").count(),
        after["snapshot"]["missing"].as_array().unwrap().len()
    );
}

#[test]
fn without_a_snapshot_every_command_says_how_to_get_one() {
    let setup = Setup::new();
    for args in [&["status"][..], &["leaks"]] {
        let output = setup.command(args).output().unwrap();
        assert_eq!(code(&output), 1, "never a clean result");
        let said = String::from_utf8(output.stderr).unwrap();
        assert!(said.contains("betterstudio knowledge fetch"), "{said}");
    }
    let output = setup
        .command(&["status"])
        .env("BETTERSTUDIO_KNOWLEDGE_DIR", "somewhere")
        .output()
        .unwrap();
    assert_eq!(code(&output), 2, "a relative folder is a wrong request");
}

/// Check 3: a copy planted where it could get out is caught, and the answer doesn't repeat it.
#[test]
fn planted_copies_are_caught_in_git_and_in_text() {
    let setup = Setup::with_snapshot();
    setup.git(&["init", "-q"]);
    setup.write("clean.md", "Our own words about how a widget sounds.\n");
    setup.git(&["add", "."]);
    setup.git(&["commit", "-qm", "Start"]);
    setup.git(&["tag", "start"]);
    let (exit, clean) = setup.json(&["leaks", "--since", "start"]);
    assert_eq!((exit, &clean["clean"]), (0, &true.into()), "{clean}");
    assert_eq!(setup.json(&["leaks"]).0, 0);

    // In a commit that a later one takes back: it is still in the history.
    setup.write("clean.md", &format!("Our own words.\n\n{COPIED}\n"));
    setup.git(&["commit", "-qam", "Add"]);
    setup.write("clean.md", "Our own words.\n");
    setup.git(&[
        "commit",
        "-qam",
        &format!("Take it out\n\nIt said: {COPIED}"),
    ]);
    // Staged but not committed, not added at all, and engine data in a test.
    setup.write("staged.rs", &format!("// {COPIED}\n"));
    setup.git(&["add", "staged.rs"]);
    setup.write(
        "new.rs",
        "\nassert_eq!(kind(\"Widget.Blueprint\"), \"PlanString\");\n",
    );

    let (exit, found) = setup.json(&["leaks", "--since", "start"]);
    assert_eq!((exit, &found["clean"]), (1, &false.into()), "{found}");
    let places: Vec<(String, u64, bool)> = found["leaks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|leak| {
            let place = leak["place"].as_str().unwrap();
            // Without the commit's id, which differs each time.
            let place = match place.strip_prefix("commit ") {
                Some(rest) => &rest[12..],
                None => place,
            };
            (
                place.into(),
                leak["line"].as_u64().unwrap(),
                leak["engine_data"] == true,
            )
        })
        .collect();
    assert_eq!(
        places,
        [
            ("'s message".to_string(), 3, false),
            (", clean.md".into(), 3, false),
            ("not committed, staged.rs".into(), 1, false),
            ("new.rs".into(), 2, true),
        ]
    );
    let human = setup
        .command(&["leaks", "--since", "start"])
        .output()
        .unwrap();
    for shown in [found.to_string(), format!("{human:?}")] {
        assert!(
            !shown.contains(SECRET) && !shown.contains("PlanString"),
            "{shown}"
        );
    }
    // The whole repository as it is now, without the history.
    assert_eq!(
        setup.json(&["leaks"]).1["leaks"].as_array().unwrap().len(),
        2
    );
}

#[test]
fn a_pull_requests_text_and_a_folder_can_be_checked() {
    let setup = Setup::with_snapshot();
    let pipe = |text: &str| {
        let mut child = setup
            .command(&["leaks", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), text.as_bytes()).unwrap();
        child.wait().unwrap().code().unwrap()
    };
    assert_eq!(pipe(&format!("## Evidence\n\n{COPIED}\n")), 1);
    assert_eq!(pipe("## Evidence\n\nAll good.\n"), 0);

    // An evidence folder, with something in it that can't be looked inside.
    let evidence = setup.dir.path().join("evidence");
    std::fs::create_dir_all(evidence.join("deep")).unwrap();
    std::fs::write(evidence.join("deep/log.txt"), PAGE).unwrap();
    std::fs::write(evidence.join("shot.png"), b"\x89PNG\r\n").unwrap();
    let (exit, found) = setup.json(&["leaks", evidence.to_str().unwrap()]);
    assert_eq!(exit, 1);
    assert_eq!(found["not_looked_inside"].as_array().unwrap().len(), 1);
    assert!(Path::new(found["leaks"][0]["place"].as_str().unwrap()).ends_with("deep/log.txt"));
}

/// With the internet out of reach, a fetch says so and the snapshot in use stays.
#[test]
fn a_fetch_that_cannot_download_leaves_the_snapshot() {
    let setup = Setup::with_snapshot();
    let before = setup.json(&["status"]).1["snapshot"].clone();
    // Every download goes through a proxy that isn't there, so nothing leaves this computer.
    let nowhere = "http://127.0.0.1:1";
    let output = setup
        .command(&["fetch"])
        .envs([("https_proxy", nowhere), ("HTTPS_PROXY", nowhere)])
        .envs([("no_proxy", ""), ("NO_PROXY", "")])
        .output()
        .unwrap();
    assert_eq!(code(&output), 1, "{output:?}");
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("Check the internet connection"), "{said}");
    assert_eq!(setup.json(&["status"]).1["snapshot"], before);
}
