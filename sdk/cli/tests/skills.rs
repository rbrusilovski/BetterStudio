//! A project's skills through the built command and a real daemon (roadmap 2B, decision 0019). What
//! each kind of fault does is tested with the store (`toolkit/skill-store/tests/`); here it is what
//! a person and an agent see. That both see the same is in `equivalence.rs`.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use betterstudio_protocol::AccessLevel;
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

    #[cfg(target_os = "linux")]
    fn folder_command(&self, by: &str, folder: &Path) -> String {
        format!(
            "'{}' skills {by} --folder '{}' --project '{}'",
            env!("CARGO_BIN_EXE_betterstudio"),
            arg(folder),
            arg(self.project.path())
        )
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
        for (operation, input) in [
            ("skills.install", json!({ "id": "full-fixture" })),
            (
                "skills.update",
                json!({ "skills": [{ "id": "full-fixture" }] }),
            ),
            ("skills.rollback", json!({ "ids": ["full-fixture"] })),
            ("skills.remove", json!({ "id": "full-fixture" })),
        ] {
            let call = json!({ "operation": operation, "input": input });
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
    for command in ["install", "update"] {
        for more in [None, Some("--json"), Some("--dry-run")] {
            let mut args = vec!["skills", command, "--folder", &folder];
            args.extend(more);
            let run = world.cli(&args);
            assert_eq!(run.code, 5, "{run:?}");
            let said = format!("{}{}", run.stdout, run.stderr);
            assert!(said.contains("only a person can"), "{said}");
            assert!(
                said.contains(&format!("skills {command} --folder")),
                "{said}"
            );
            assert!(!said.contains("Zqx"), "{said}");
        }
        let run = world.cli(&["skills", command, "--folder", &folder, "--yes"]);
        assert_eq!(run.code, 2, "there is no such option: {run:?}");
    }
    // The operation takes no folder.
    for id in [folder.as_str(), "../stranger", "stranger"] {
        for command in ["install", "update"] {
            let run = world.cli(&["skills", command, id]);
            assert!(run.code != 0, "{run:?}");
        }
    }
    assert!(!world.lock().exists());
    let ours = fs::read_dir(world.dir.path().join("home/.betterstudio")).unwrap();
    let ours: Vec<_> = ours.map(|file| file.unwrap().file_name()).collect();
    assert_eq!(ours, ["blender.json"], "nothing new");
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

/// Runs a command at a terminal that `script` makes, and gives its exit code and what was on the
/// screen. The answer `yes` types the number from the question.
#[cfg(target_os = "linux")]
fn at_a_terminal(env: &Env, command: &str, answer: &str) -> (Option<i32>, String) {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};

    let mut child = Command::new("script")
        .args(["-qec", command, "/dev/null"])
        .envs(env.vars())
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
        let number = text.rsplit_once(" it, type ").unwrap().1;
        let (number, _) = number.split_once('.').unwrap();
        stdin.write_all(format!("{number}\n").as_bytes()).unwrap();
    } else {
        stdin.write_all(answer.as_bytes()).unwrap();
    }
    stdout.read_to_end(&mut said).unwrap();
    let code = child.wait().unwrap().code();
    (code, String::from_utf8(said).unwrap())
}

/// The whole way for a person, at a terminal.
#[cfg(target_os = "linux")]
#[test]
fn a_person_sees_what_a_package_may_do_and_says_yes() {
    use std::process::{Command, Stdio};

    let world = World::new();
    let daemon = Foreground::start(&world.env);
    let command = world.folder_command("install", &world.stranger());
    // The question would go to the file, and nobody would see the number.
    let elsewhere = format!("{command} 2>'{}'", arg(&world.dir.path().join("said")));
    let run = (Command::new("script").args(["-qec", &elsewhere, "/dev/null"]))
        .envs(world.env.vars())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(5), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");

    let answer = |answer: &str| at_a_terminal(&world.env, &command, answer);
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

    let agents = world.project.path().join("AGENTS.md");
    assert_eq!(world.cli(&["skills", "index", "--write"]).code, 0);
    let (code, said) = answer("yes");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("Installed `stranger` 0.1.0"), "{said}");
    // The list names it, and has none of its words.
    assert!(said.contains("AGENTS.md is up to date"), "{said}");
    let list = fs::read_to_string(&agents).unwrap();
    let line = "- `stranger`: ask `betterstudio skills list` when to use it.\n";
    assert!(list.contains(line) && !list.contains("Zqx"), "{list}");
    let run = world.cli(&["skills", "inspect", "stranger"]);
    assert!(run.stdout.contains("stranger 0.1.0: READY"), "{run:?}");
    assert!(run.stdout.contains("| Use when: Zqx in"), "{run:?}");

    // Another computer, where the lock file names it already and something is wrong: the person
    // hears it before the yes, and isn't told afterwards that the skill can be used.
    let home = world.dir.path().join("home");
    fs::remove_dir_all(home.join(".betterstudio")).unwrap();
    home_without_blender(&home);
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
        &["skills", "update", "full-fixture"],
        &["skills", "rollback", "full-fixture"],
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

/// An update and the way back, with changes of the project's own that fit both versions.
#[test]
fn a_skill_is_updated_and_rolled_back_and_keeps_the_projects_changes() {
    let mut env = Env::new();
    let dir = skills_of_our_own(&mut env);
    a_later_version(&dir, "full-fixture", "1.4.0", "1.5.0");
    let world = World {
        env,
        project: project(AccessLevel::ReadWrite),
        dir,
    };
    let daemon = Foreground::start(&world.env);
    let run = world.cli(&["skills", "install", "full-fixture", "--version", "1.4.0"]);
    assert_eq!(run.code, 0, "{run:?}");
    let old = fs::read(world.lock()).unwrap();
    let changes = world
        .project
        .path()
        .join("betterstudio.overrides/full-fixture.toml");
    fs::create_dir_all(changes.parent().unwrap()).unwrap();
    let mine = "format_version = 1\nskill = \"full-fixture\"\nnotes = \"Our rocks are blue.\"\n";
    fs::write(&changes, mine).unwrap();

    let run = world.cli(&["skills", "update", "full-fixture", "--dry-run"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("planned"), "{run:?}");
    assert_eq!(fs::read(world.lock()).unwrap(), old);

    let run = world.cli(&["skills", "update", "full-fixture"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("file betterstudio.lock.json: verified"));
    let run = world.cli(&["skills", "inspect", "full-fixture"]);
    assert!(run.stdout.contains("full-fixture 1.5.0: "), "{run:?}");
    let ours = "The project's own changes, in betterstudio.overrides/full-fixture.toml: notes\n";
    assert!(run.stdout.contains(ours), "{run:?}");
    let run = world.cli(&["skills", "inspect", "full-fixture", "--json"]);
    let output = &run.json()["output"];
    assert_eq!(output["project_changes"]["notes"], true, "{output}");
    assert_eq!(output["project_changes"]["replaces"], json!([]), "{output}");

    // A wrong name would go unnoticed.
    let other = changes.with_file_name("Full-Fixture.toml.txt");
    fs::write(&other, mine).unwrap();
    for args in [
        &["skills", "list"][..],
        &["skills", "inspect", "full-fixture"],
    ] {
        let run = world.cli(args);
        let named = "belong to no skill of this project: `Full-Fixture.toml.txt`";
        assert!(run.stdout.contains(named), "{run:?}");
    }

    let run = world.cli(&["skills", "rollback", "full-fixture"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(fs::read(world.lock()).unwrap(), old, "byte for byte");
    assert_eq!(fs::read_to_string(&changes).unwrap(), mine);
    let run = world.cli(&["skills", "rollback", "full-fixture"]);
    assert_eq!(run.code, 2, "nothing to go back to: {run:?}");
    assert_eq!(fs::read(world.lock()).unwrap(), old);

    // A text made for another version's part: nothing changes, and it says which file to look at.
    let fits = "0".repeat(64);
    let more = format!(
        "[[replace]]\npath = \"workflows/one.md\"\nfits = [\"{fits}\"]\ntext = \"Mine.\"\n"
    );
    fs::write(&changes, format!("{mine}{more}")).unwrap();
    let run = world.cli(&["skills", "update", "full-fixture"]);
    assert_eq!(run.code, 2, "{run:?}");
    let named = "betterstudio.overrides/full-fixture.toml";
    assert!(run.stdout.contains(named), "{run:?}");
    assert_eq!(fs::read(world.lock()).unwrap(), old);
    daemon.stop();
}

/// The list for agents without MCP: a person puts it there once, and every change keeps it right.
#[test]
fn the_list_in_agents_md_is_written_once_and_kept_up_to_date() {
    let world = World::new();
    let daemon = Foreground::start(&world.env);
    let agents = world.project.path().join("AGENTS.md");
    let text = || fs::read_to_string(&agents).unwrap();
    let ours = "# Our rules\n";
    fs::write(&agents, ours).unwrap();
    let install = ["skills", "install", "small-fixture", "--version", "0.1.0"];
    let run = world.cli(&install);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(text(), ours);

    let line = "- `small-fixture`: Only in BetterStudio's own tests.\n";
    let run = world.cli(&["skills", "index"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains(line), "{run:?}");
    assert_eq!(text(), ours);
    let run = world.cli(&["skills", "index", "--write"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("up to about 2,400 tokens"), "{run:?}");
    let listed = text();
    assert!(listed.starts_with(ours) && listed.contains(line));
    let run = world.cli(&["skills", "index", "--write", "--json"]);
    let report = run.json();
    assert_eq!(report["result"], "nothing", "{report}");
    assert_eq!(
        listed,
        format!("{ours}\n{}", report["block"].as_str().unwrap())
    );

    // A change of the skills says that it changed this file too, and has a record of it.
    let run = world.cli(&["skills", "remove", "small-fixture", "--dry-run"]);
    assert!(run.stdout.contains("file AGENTS.md: planned"), "{run:?}");
    assert_eq!(text(), listed);
    let run = world.cli(&["skills", "remove", "small-fixture"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("file AGENTS.md: verified"), "{run:?}");
    assert!(!text().contains(line));
    let run = world.cli(&["evidence", "list", "--file", "AGENTS.md", "--json"]);
    let entries = &run.json()["output"]["entries"];
    assert_eq!(entries.as_array().unwrap().len(), 1, "{entries}");
    assert_eq!(entries[0]["record"]["result"], "pass", "{entries}");

    // BetterStudio was stopped after the lock file and before this one: the next try puts it right.
    let without = text();
    assert_eq!(world.cli(&install).code, 0);
    assert!(text().contains(line));
    fs::write(&agents, &without).unwrap();
    let run = world.cli(&[&install[..], &["--dry-run"]].concat());
    assert!(run.stdout.contains("file AGENTS.md: planned"), "{run:?}");
    assert_eq!(text(), without);
    let run = world.cli(&[&install[..], &["--json"]].concat());
    let result = run.json();
    assert_eq!(result["output"]["result"], "nothing", "{result}");
    assert_eq!(result["output"]["agents_file"], "verified", "{result}");
    let changes = result["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{result}");
    assert_eq!(changes[0]["resource"]["id"], "AGENTS.md", "{result}");
    assert!(text().contains(line));
    let old = text();
    assert_eq!(world.cli(&["skills", "remove", "small-fixture"]).code, 0);
    // There is nothing left to remove or to go back to, so that says that the list is old.
    let said = "out of date too: `betterstudio skills index --write`";
    for change in ["remove", "rollback"] {
        let again = ["skills", change, "small-fixture"];
        assert!(!world.cli(&again).stdout.contains(said));
        fs::write(&agents, &old).unwrap();
        let run = world.cli(&again);
        assert_eq!(run.code, 2, "{run:?}");
        assert!(run.stdout.contains(said), "{run:?}");
        assert_eq!(text(), old);
        assert_eq!(world.cli(&["skills", "index", "--write"]).code, 0);
        assert!(!text().contains(line));
    }

    // A list that can't be refreshed doesn't stop the change.
    let broken = text().replace("skills:end", "skills:gone");
    fs::write(&agents, &broken).unwrap();
    let run = world.cli(&[&install[..], &["--dry-run"]].concat());
    assert!(run.stdout.contains("wouldn't be brought up"), "{run:?}");
    let run = world.cli(&install);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("wasn't brought up to date"), "{run:?}");
    assert!(!run.stdout.contains("file AGENTS.md"), "{run:?}");
    assert_eq!(text(), broken);
    let run = world.cli(&["skills", "index", "--write"]);
    assert_eq!(run.code, 2, "{run:?}");
    assert_eq!(text(), broken);

    // Nor does a project that allows no changes get one.
    let settings = world.project.path().join(".betterstudio/project.json");
    let allowed = fs::read_to_string(&settings).unwrap();
    fs::write(&settings, allowed.replace("read_write", "read_only")).unwrap();
    fs::write(&agents, ours).unwrap();
    let run = world.cli(&["skills", "index", "--write"]);
    assert_eq!(run.code, 5, "{run:?}");
    assert!(run.stderr.contains("`max_access`"), "{run:?}");
    assert_eq!(text(), ours);
    daemon.stop();
}

/// What an agent with a terminal does with a skill, while someone else updates it.
#[test]
fn a_skill_is_used_and_an_update_meanwhile_changes_nothing() {
    let mut env = Env::new();
    let dir = skills_of_our_own(&mut env);
    let folder = dir.path().join("skills/small-fixture");
    let add = |file: &str, text: &str| {
        let path = folder.join(file);
        let before = fs::read_to_string(&path).unwrap();
        fs::write(&path, before + text).unwrap();
    };
    add(
        "skill.toml",
        "\n[[parts]]\npath = \"facts.md\"\nkind = \"knowledge\"\nsummary = \"Facts.\"\n\
         sources = []\n",
    );
    add("SKILL.md", "\nRead `facts.md`.\n");
    // With blank lines at its end, which count too.
    let old = "Rocks are old.\n\n\n";
    fs::write(folder.join("facts.md"), old).unwrap();
    a_later_version(&dir, "small-fixture", "0.1.0", "0.2.0");
    fs::write(
        dir.path().join("skills/small-fixture-0.2.0/facts.md"),
        "Rocks are new.\n",
    )
    .unwrap();
    let world = World {
        env,
        project: project(AccessLevel::ReadOnly),
        dir,
    };
    // Using one changes nothing of the project's, so read-only access will do.
    let settings = world.project.path().join(".betterstudio/project.json");
    let read_only = fs::read_to_string(&settings).unwrap();
    let daemon = Foreground::start(&world.env);
    let allow = |text: &str| fs::write(&settings, text).unwrap();
    let change = |args: &[&str]| {
        allow(&read_only.replace("read_only", "read_write"));
        let run = world.cli(args);
        assert_eq!(run.code, 0, "{run:?}");
        allow(&read_only);
    };
    change(&["skills", "install", "small-fixture", "--version", "0.1.0"]);

    let run = world.cli(&["skills", "use", "small-fixture"]);
    assert_eq!(run.code, 0, "{run:?}");
    let first = run.stdout.lines().next().unwrap();
    let its_use = first.strip_prefix("BetterStudio skill `small-fixture` 0.1.0, use ");
    let its_use = its_use.unwrap().trim_end_matches('.');
    assert!(run.stdout.contains("## Steps"), "{run:?}");
    let entry = betterstudio_skill_package::tokens::count(&run.stdout);

    change(&["skills", "update", "small-fixture@0.2.0"]);
    let run = world.cli(&["skills", "read", its_use, "facts.md"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.ends_with(&format!("\n\n{old}")), "{run:?}");
    // With a key, a repeat would be neither checked nor counted.
    for (operation, input) in [
        ("skills.use", json!({ "id": "small-fixture" })),
        ("skills.read", json!({ "use": its_use, "path": "facts.md" })),
        ("skills.report", json!({ "use": its_use })),
    ] {
        for _ in 0..2 {
            let input = input.to_string();
            let key = operation.replace('.', "-");
            let args = ["op", "run", operation, "--json", "--idempotency-key", &key];
            let run = world.cli(&[&args[..], &["--input", &input]].concat());
            assert_eq!(run.code, 2, "{run:?}");
            let run = run.json();
            let details = &run["errors"][0]["details"];
            assert_eq!(details["field"], "idempotency_key", "{run}");
        }
    }
    let run = world.cli(&["skills", "read", its_use, "facts.md"]);
    let facts = betterstudio_skill_package::tokens::count(&run.stdout);

    let run = world.cli(&["skills", "report", its_use]);
    assert_eq!(run.code, 0, "{run:?}");
    let said = format!(
        "small-fixture 0.1.0\nPages it sent, in order:\n  small-fixture SKILL.md (entry): about \
         {entry} tokens\n  small-fixture facts.md (knowledge): about {facts} tokens\n\
         Instructions: about {entry} of 4000 tokens\nOther parts: about {facts} of 6000 tokens\n"
    );
    // It was read twice.
    let twice = format!("(knowledge): about {facts} tokens\n");
    let said = said.replacen(
        &twice,
        &format!("{twice}  small-fixture facts.md {twice}"),
        1,
    );
    let said = said.replace(
        &format!("parts: about {facts} "),
        &format!("parts: about {} ", 2 * facts),
    );
    assert_eq!(run.stdout, said);
    for (args, said) in [
        (&["read", its_use, "skill.toml"][..], "no part"),
        (&["read", "no-use", "facts.md"], "skills use <skill>"),
        (
            &["read", its_use, "facts.md", "--skill", "other"],
            "no skill `other`",
        ),
        (&["use", "other"], "no skill `other`"),
    ] {
        let run = world.cli(&[&["skills"], args].concat());
        assert_eq!(run.code, 2, "{run:?}");
        assert!(run.stdout.contains(said), "{said}: {run:?}");
    }
    daemon.stop();
}

/// A person updates a skill of their own from a folder, and an agent can go back.
#[cfg(target_os = "linux")]
#[test]
fn a_person_updates_their_own_skill_from_a_folder() {
    let world = World::new();
    let daemon = Foreground::start(&world.env);
    let folder = world.stranger();
    let answer = |by: &str, answer: &str| {
        let command = world.folder_command(by, &folder);
        at_a_terminal(&world.env, &command, answer)
    };
    let (code, said) = answer("update", "n\n");
    assert_eq!(code, Some(2), "it isn't in the project: {said}");
    assert!(!said.contains("Zqx"), "{said}");
    let (code, said) = answer("install", "yes");
    assert_eq!(code, Some(0), "{said}");
    let old = fs::read(world.lock()).unwrap();

    let toml = fs::read_to_string(folder.join("skill.toml")).unwrap();
    let toml = toml.replace("0.1.0", "0.2.0");
    fs::write(folder.join("skill.toml"), toml).unwrap();
    let (code, said) = answer("install", "n\n");
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("skills update --folder"), "{said}");
    let (code, said) = answer("update", "n\n");
    assert_eq!(code, Some(5), "{said}");
    for shown in [
        "stranger 0.2.0 in the place of 0.1.0, in short:",
        "and update to it, type ",
    ] {
        assert!(said.contains(shown), "{shown}: {said}");
    }
    assert_eq!(fs::read(world.lock()).unwrap(), old);

    let (code, said) = answer("update", "yes");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("Updated to `stranger` 0.2.0"), "{said}");
    let run = world.cli(&["skills", "inspect", "stranger"]);
    assert!(run.stdout.contains("stranger 0.2.0: READY"), "{run:?}");
    let hint = "To go back: `betterstudio skills rollback stranger`";
    assert!(said.contains(hint), "{said}");
    let run = world.cli(&["skills", "rollback", "stranger"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(fs::read(world.lock()).unwrap(), old, "byte for byte");

    // Someone edited the copy, so there would be no way back.
    let pin = serde_json::from_slice::<Value>(&old).unwrap();
    let sha256 = pin["skills"]["stranger"]["sha256"].as_str().unwrap();
    let copy = Path::new(".betterstudio/skills/stranger").join(sha256);
    fs::write(world.project.path().join(copy).join("SKILL.md"), "Mine.\n").unwrap();
    let (code, said) = answer("update", "yes");
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains("To go back"), "{said}");
    assert!(
        said.contains("Rolling back to 0.1.0 would be refused"),
        "{said}"
    );
    daemon.stop();
}
