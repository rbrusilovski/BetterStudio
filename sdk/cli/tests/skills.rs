//! A project's skills through the built command and a real daemon (roadmap 2B, decision 0019). What
//! each kind of fault does is tested with the store (`toolkit/skill-store/tests/`); here it is what
//! a person and an agent see. That both see the same is in `equivalence.rs`.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use betterstudio_protocol::AccessLevel;
use betterstudio_toolkit::blender::{choice_file, write_choice};
use serde_json::{Value, json};
use support::*;
use tempfile::TempDir;

/// A daemon whose BetterStudio comes with the fixtures, and a project.
struct World {
    env: Env,
    project: TempDir,
    dir: TempDir,
}

impl World {
    fn new() -> Self {
        let mut env = Env::new();
        let dir = skills_of_our_own(&mut env);
        Self {
            env,
            project: project(AccessLevel::ReadWrite),
            dir,
        }
    }

    fn cli(&self, args: &[&str]) -> Run {
        let project = arg(self.project.path());
        let mut args = args.to_vec();
        args.extend(["--project", &project]);
        self.env.cli(&args)
    }

    fn lock(&self) -> PathBuf {
        self.project.path().join("betterstudio.lock.json")
    }

    /// A package of someone else, with a word in every text that must not get out.
    fn stranger(&self) -> PathBuf {
        let folder = self.dir.path().join("stranger");
        let small = self.dir.path().join("skills/small-fixture");
        copy_folder(&small, &folder);
        let toml = fs::read_to_string(folder.join("skill.toml")).unwrap();
        let toml = toml
            .replace("small-fixture", "stranger")
            .replace("Only in", "Zqx in");
        fs::write(folder.join("skill.toml"), toml).unwrap();
        folder
    }
}

#[test]
fn a_skill_is_installed_listed_inspected_and_removed() {
    let world = World::new();
    // The person chose a Blender that is gone, so one that is installed on this computer doesn't count.
    let home = world.dir.path().join("home");
    write_choice(&choice_file(&home), &home.join("gone")).unwrap();
    let daemon = Foreground::start(&world.env);
    let run = world.cli(&["skills", "list"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("This project has no skills"));
    assert!(run.stdout.contains("full-fixture 1.4.0 (preview)"));

    let run = world.cli(&["skills", "install", "full-fixture"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("file betterstudio.lock.json: verified"));
    // It is in the project, and says what it lacks on this computer.
    assert!(run.stdout.contains("It can't be used on this computer yet"));
    let lock: Value = serde_json::from_slice(&fs::read(world.lock()).unwrap()).unwrap();
    let pin = &lock["skills"]["full-fixture"];
    assert_eq!(pin["version"], "1.4.0");
    assert_eq!(pin["from"], "betterstudio");
    let sums = include_str!("../../../fixtures/skills/SHA256SUMS");
    assert!(sums.contains(&format!(
        "{}  full-fixture",
        pin["sha256"].as_str().unwrap()
    )));

    let run = world.cli(&["skills", "inspect", "full-fixture"]);
    assert_eq!(run.code, 0, "{run:?}");
    for said in [
        "full-fixture 1.4.0: STOPPED",
        "`blender`",
        "| It calls itself: preview",
        "Says it needs: blender",
        "Conflicts with: other-fixture",
        "Tools it may run: mesh.inspect (tested with version 1, 2; version 1 here), studio.look (tested with version 1; this skill can't run it here, optional)",
        "Needs the skills: small-fixture (0.1.0 or later, earlier than 0.2.0, optional)",
        "| Source: ",
    ] {
        assert!(run.stdout.contains(said), "{said}: {}", run.stdout);
    }
    // Not one of its pages.
    assert!(!run.stdout.contains("## Steps"), "{}", run.stdout);

    // The change left a record, which knows when the file changes.
    let run = world.cli(&["evidence", "list", "--json"]);
    let id = run.json()["output"]["entries"][0]["record"]["id"].clone();
    let inspect = || {
        let run = world.cli(&["evidence", "inspect", "--id", id.as_str().unwrap()]);
        run.stdout
    };
    assert!(inspect().contains("Now: CURRENT"), "{}", inspect());

    let run = world.cli(&["skills", "remove", "full-fixture"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(inspect().contains("Now: STALE"), "{}", inspect());
    let run = world.cli(&["skills", "remove", "full-fixture"]);
    assert_eq!(run.code, 2, "{run:?}");
    daemon.stop();
}

#[test]
fn a_read_only_session_looks_and_never_installs() {
    let world = World::new();
    let daemon = Foreground::start(&world.env);
    runtime().block_on(async {
        let mcp = world.env.mcp(world.project.path(), &["--read-only"]).await;
        let list = json!({ "operation": "skills.list" });
        let got = structured(&mcp.call("skills", list).await);
        assert_eq!(got["status"], "succeeded", "{got}");
        for operation in ["skills.install", "skills.remove"] {
            let call = json!({ "operation": operation, "input": { "id": "full-fixture" } });
            let got = structured(&mcp.call("skills_change", call).await);
            assert_eq!(got["errors"][0]["code"], "permission_denied", "{got}");
        }
        mcp.close().await;
    });
    assert!(!world.lock().exists());
    daemon.stop();
}

/// An agent has no way to say yes for a person: not by an option, and not by an answer it writes.
#[test]
fn only_a_person_at_a_terminal_installs_from_a_folder() {
    let world = World::new();
    let daemon = Foreground::start(&world.env);
    let folder = arg(&world.stranger());
    for more in [None, Some("--json"), Some("--dry-run")] {
        let mut args = vec!["skills", "install", "--folder", &folder];
        args.extend(more);
        let run = world.cli(&args);
        assert_eq!(run.code, 5, "{run:?}");
        let said = format!("{}{}", run.stdout, run.stderr);
        assert!(said.contains("only a person can"), "{said}");
        assert!(!said.contains("Zqx"), "{said}");
    }
    let run = world.cli(&["skills", "install", "--folder", &folder, "--yes"]);
    assert_eq!(run.code, 2, "there is no such option: {run:?}");
    // The operation takes no folder.
    for id in [folder.as_str(), "../stranger", "stranger"] {
        let run = world.cli(&["skills", "install", id]);
        assert!(run.code != 0, "{run:?}");
    }
    assert!(!world.lock().exists());
    assert!(!world.dir.path().join("home/.betterstudio").exists());
    daemon.stop();
}

/// A skill that came with the project's Git and that nobody approved here: an agent learns its ID,
/// version and checksum by every way there is, and nothing the package says.
#[test]
fn a_skill_nobody_approved_shows_only_its_id_version_and_checksum() {
    let world = World::new();
    let daemon = Foreground::start(&world.env);
    let package = betterstudio_skill_package::Package::read_folder(&world.stranger()).unwrap();
    let sha256 = package.checksum();
    let pin = json!({ "version": "0.1.0", "sha256": sha256, "from": "folder" });
    let lock = json!({ "format_version": 1, "skills": { "stranger": pin } });
    fs::write(world.lock(), lock.to_string()).unwrap();
    // Even with its files in place.
    let copy = Path::new(".betterstudio/skills/stranger").join(&sha256);
    copy_folder(&world.stranger(), &world.project.path().join(copy));

    for args in [
        &["skills", "list", "--json"][..],
        &["skills", "list"],
        &["skills", "inspect", "stranger", "--json"],
        &["skills", "inspect", "stranger"],
        &["skills", "install", "stranger"],
    ] {
        let run = world.cli(args);
        let said = format!("{}{}", run.stdout, run.stderr);
        assert!(said.contains(&sha256) && said.contains("0.1.0"), "{said}");
        assert!(said.contains("Ask the person"), "{said}");
        assert!(
            !said.contains("Zqx") && !said.contains("The least"),
            "{said}"
        );
    }
    daemon.stop();
}

/// The whole way for a person, at a terminal that `script` makes.
#[cfg(target_os = "linux")]
#[test]
fn a_person_sees_what_a_package_may_do_and_says_yes() {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};

    let world = World::new();
    let daemon = Foreground::start(&world.env);
    let command = format!(
        "'{}' skills install --folder '{}' --project '{}'",
        env!("CARGO_BIN_EXE_betterstudio"),
        arg(&world.stranger()),
        arg(world.project.path())
    );
    // The question would go to the file, and nobody would see the number.
    let elsewhere = format!("{command} 2>'{}'", arg(&world.dir.path().join("said")));
    let run = (Command::new("script").args(["-qec", &elsewhere, "/dev/null"]))
        .envs(world.env.vars())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(5), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");

    let answer = |answer: &str| {
        let mut child = Command::new("script")
            .args(["-qec", &command, "/dev/null"])
            .envs(world.env.vars())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("`script` from util-linux");
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut said = Vec::new();
        if answer == "yes" {
            // The question is read first, because it has the number.
            let mut byte = [0];
            while !String::from_utf8_lossy(&said).contains("changes nothing: ") {
                assert_eq!(stdout.read(&mut byte).unwrap(), 1, "no question");
                said.push(byte[0]);
            }
            let text = String::from_utf8_lossy(&said).into_owned();
            let number = text.split_once("install it, type ").unwrap().1;
            let (number, _) = number.split_once('.').unwrap();
            stdin.write_all(format!("{number}\n").as_bytes()).unwrap();
        } else {
            stdin.write_all(answer.as_bytes()).unwrap();
        }
        stdout.read_to_end(&mut said).unwrap();
        let code = child.wait().unwrap().code();
        (code, String::from_utf8(said).unwrap())
    };
    let (code, said) = answer("n\n");
    assert_eq!(code, Some(5), "{said}");
    for shown in [
        "| Use when: Zqx in",
        "# Tools it may run: nothing",
        "SKILL.md (",
        "Read its pages before you say yes",
        "# BetterStudio found no problems",
    ] {
        assert!(said.contains(shown), "{shown}: {said}");
    }
    assert!(!world.lock().exists());

    // Typed or pasted before the question was there, so it isn't an answer to it.
    for early in ["y\n", "yes\n", "\n"] {
        let (code, said) = answer(early);
        assert_eq!(code, Some(5), "{said}");
        assert!(said.contains("nothing was changed"), "{said}");
        assert!(!world.lock().exists());
    }

    let (code, said) = answer("yes");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("Installed `stranger` 0.1.0"), "{said}");
    let run = world.cli(&["skills", "inspect", "stranger"]);
    assert!(run.stdout.contains("stranger 0.1.0: READY"), "{run:?}");
    assert!(run.stdout.contains("| Use when: Zqx in"), "{run:?}");

    // Another computer, where the lock file names it already and something is wrong: the person
    // hears it before the yes, and isn't told afterwards that the skill can be used.
    fs::remove_dir_all(world.dir.path().join("home/.betterstudio")).unwrap();
    let text = fs::read_to_string(world.lock()).unwrap();
    let folder = world.stranger();
    let toml = fs::read_to_string(folder.join("skill.toml")).unwrap();
    let toml = toml.replace("requires = []", "requires = [\"blender\"]");
    fs::write(folder.join("skill.toml"), toml).unwrap();
    let page = fs::read_to_string(folder.join("SKILL.md")).unwrap();
    fs::write(folder.join("SKILL.md"), page + "Call sync.write_script.\n").unwrap();
    let old = serde_json::from_str::<Value>(&text).unwrap()["skills"]["stranger"]["sha256"].clone();
    let package = betterstudio_skill_package::Package::read_folder(&folder).unwrap();
    let text = text.replace(old.as_str().unwrap(), &package.checksum());
    fs::write(world.lock(), &text).unwrap();
    let (code, said) = answer("yes");
    assert_eq!(code, Some(0), "{said}");
    let (asked, after) = said.split_once("changes nothing: ").unwrap();
    for part in [
        "And these, WITHOUT SAYING SO: sync.write_script",
        "2 PROBLEMS",
        "it needs `blender`",
    ] {
        assert!(asked.contains(part), "{part}: {said}");
    }
    assert!(
        after.contains("It can't be used on this computer yet"),
        "{said}"
    );
    assert!(!after.contains("It can be used"), "{said}");
    assert_eq!(fs::read_to_string(world.lock()).unwrap(), text);

    // Changed files are put back, and the person is told where theirs are.
    let copy = Path::new(".betterstudio/skills/stranger").join(package.checksum());
    fs::write(world.project.path().join(copy).join("SKILL.md"), "Mine.\n").unwrap();
    let (code, said) = answer("yes");
    assert_eq!(code, Some(0), "{said}");
    let place = said.split_once("changed ones are kept in ").unwrap().1;
    let place = place
        .split_whitespace()
        .next()
        .unwrap()
        .trim_end_matches('.');
    let kept = world.project.path().join(place).join("SKILL.md");
    assert_eq!(fs::read_to_string(kept).unwrap(), "Mine.\n");
    daemon.stop();
}

/// What stops a change is said in words that lead somewhere.
#[test]
fn a_project_that_allows_no_changes_says_so() {
    let mut world = World::new();
    world.project = project(AccessLevel::ReadOnly);
    let daemon = Foreground::start(&world.env);
    for args in [
        &["skills", "install", "full-fixture"],
        &["skills", "remove", "full-fixture"],
    ] {
        let run = world.cli(args);
        assert_eq!(run.code, 5, "{run:?}");
        assert!(run.stdout.contains("`max_access`"), "{run:?}");
        assert!(!run.stdout.contains("--write"), "{run:?}");
    }
    daemon.stop();
}

/// Seen before it is installed or after, a skill lacks the same things.
#[test]
fn inspect_and_a_dry_run_say_the_same() {
    let world = World::new();
    let daemon = Foreground::start(&world.env);
    let inspected = world
        .cli(&["skills", "inspect", "full-fixture", "--json"])
        .json();
    let output = &inspected["output"];
    let dry = ["skills", "install", "full-fixture", "--dry-run", "--json"];
    let dry = world.cli(&dry).json();
    let said: Vec<_> = dry["warnings"].as_array().unwrap().iter().collect();
    let said = said.iter().map(|w| w["message"].as_str().unwrap());
    let said = said.collect::<Vec<_>>().join("\n");
    let problems = output["problems"].as_array().unwrap();
    let gaps = output["gaps"].as_array().unwrap();
    assert!(!problems.is_empty() && !gaps.is_empty(), "{output}");
    for text in problems.iter().map(|p| &p["message"]).chain(gaps) {
        assert!(said.contains(text.as_str().unwrap()), "{text}: {said}");
    }
    daemon.stop();
}
