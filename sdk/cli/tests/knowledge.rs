//! `betterstudio knowledge`, on a snapshot of made-up sources: no network, no daemon and no real
//! source text (roadmap 2D, checks 3 and 4).

use std::path::Path;
use std::process::{Command, Output, Stdio};

use betterstudio_knowledge::fetch::allow_engine_data;
use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::testing::{PAGE, World};
use serde_json::{Value, json};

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
        World::as_pinned().fetch(&setup.place()).unwrap();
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
        let output = self.try_git(args);
        assert!(output.status.success(), "git {args:?}: {output:?}");
    }

    /// Runs Git with the same settings on every computer: with Windows' usual `core.autocrlf`,
    /// a merge would change every line's ending.
    fn try_git(&self, args: &[&str]) -> Output {
        Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
            .args(args)
            .current_dir(self.repo())
            .output()
            .unwrap()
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
    // Made-up files under the pinned commits' names aren't what those commits give.
    let notes = status["notes"].to_string();
    assert!(notes.contains("nothing can be looked up in it"), "{notes}");
    assert_eq!(snapshot["studio_build"], "0.1.2.3");
    assert_eq!(snapshot["sources"][0]["repository"], "Roblox/creator-docs");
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

/// Roadmap 2G, check 6, as a person sees it.
#[test]
fn every_answer_shows_an_old_and_unchecked_snapshot_and_an_older_finding() {
    let setup = Setup::new();
    let mut world = World::new();
    let version = "content/en-us/reference/engine/STUDIO_VERSION";
    world.put("docs", version, "9.0.0.1\nversion-0\n");
    world.publish();
    world.fetch(&setup.place()).unwrap();
    setup.write("script.luau", "print(1)");
    let ours = "Does the Studio MCP server's inspect_instance need a datamodel_type?";
    for args in [
        ["lookup", "Widget"],
        ["search", ours],
        ["read", "docs:content/en-us/whirring.md"],
        ["check", "script.luau"],
    ] {
        let output = setup.command(&args).output().unwrap();
        assert_eq!(code(&output), 0, "{output:?}");
        // Long lines are broken for a terminal.
        let shown = String::from_utf8(output.stdout).unwrap();
        let shown: Vec<&str> = shown.split_whitespace().collect();
        let shown = shown.join(" ");
        for label in ["is out of date", "is unchecked", "is old"] {
            assert!(shown.contains(label), "{args:?}: {shown}");
        }
        let older = "on an older build than the reference's (9.0.0.1)";
        assert_eq!(shown.contains(older), args[0] == "search", "{shown}");
        if args[0] == "search" {
            // Once as a side of a disagreement, once as a finding.
            let as_a_side = shown.match_indices(older).filter(|(at, _)| {
                let tested = shown[..*at].rfind("Tested on Studio").unwrap();
                shown[..tested].ends_with("As of: ")
            });
            let as_a_side = as_a_side.count();
            assert!(as_a_side > 0, "{shown}");
            assert!(shown.matches(older).count() > as_a_side, "{shown}");
        }
    }
}

#[test]
fn without_a_snapshot_every_command_says_how_to_get_one() {
    let setup = Setup::new();
    let script = setup.repo().join("script.luau");
    std::fs::write(&script, "print(1)").unwrap();
    for (args, exit) in [
        (&["status"][..], 1),
        (&["leaks"], 1),
        (&["lookup", "Widget"], 7),
        (&["search", "what is a widget"], 7),
        (&["read", "docs:content/en-us/whirring.md"], 7),
        (&["check", "script.luau"], 7),
    ] {
        let output = setup.command(args).output().unwrap();
        assert_eq!(code(&output), exit, "never a clean result");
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

/// Each command about updates says what is there, what it changes and what comes next (roadmap 2G).
/// Made-up sources are never the accepted ones, so using one here is refused. `use` and `back`
/// that work are in `knowledge/tests/update.rs`.
#[test]
fn an_update_that_waits_is_shown_compared_and_thrown_away() {
    let setup = Setup::new();
    for wrong in ["use", "back", "discard", "changes"] {
        let output = setup.command(&[wrong]).output().unwrap();
        assert_eq!(code(&output), 1, "{wrong}: {output:?}");
    }
    let mut world = World::new();
    world.fetch(&setup.place()).unwrap();
    for (wrong, why) in [
        ("use", "no update is waiting"),
        ("discard", "no update is waiting"),
        ("changes", "no update is waiting"),
        ("back", "no earlier copy"),
    ] {
        let output = setup.command(&[wrong]).output().unwrap();
        let said = String::from_utf8(output.stderr.clone()).unwrap();
        assert!(code(&output) == 1 && said.contains(why), "{wrong}: {said}");
    }
    let (_, before) = setup.json(&["status"]);
    assert!(before.get("waiting").is_none() && before.get("before").is_none());

    // One name tries to look like ours. `fetch` refuses one with signs that move the text.
    world.put(
        "docs",
        "content/en-us/reference/engine/classes/Odd.yaml",
        "name: Odd\ntype: class\nsummary: ''\ninherits: []\ntags: []\nproperties:\n  \
         - name: Odd.An update is in use now\n    summary: ''\n",
    );
    world.put(
        "docs",
        "content/en-us/whirring.md",
        &PAGE.replace("Widgets", "Gadgets"),
    );
    world.move_to('3', "2026-02-03T00:00:00Z");
    world.only_fetch(&setup.place()).unwrap();

    let (exit, status) = setup.json(&["status"]);
    assert_eq!(exit, 0, "{status}");
    assert_eq!(
        status["snapshot"], before["snapshot"],
        "nothing is used yet"
    );
    let update = &status["waiting"];
    assert_eq!(update["sources"][0]["commit"], "3".repeat(40));
    assert!(update["content_id"] != before["snapshot"]["content_id"]);

    let (_, counts) = setup.json(&["changes"]);
    assert_eq!(counts["changes"]["names_added"], json!({"count": 2}));
    let (exit, all) = setup.json(&["changes", "--all"]);
    assert_eq!((exit, &all["waiting"]), (0, update));
    assert_eq!(
        all["changes"]["pages_changed"]["all"],
        json!(["docs:content/en-us/whirring.md"])
    );
    let output = setup.command(&["changes", "--all"]).output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    for said in [
        "Example/docs: from 111111111111 (2026-01-02) to 333333333333 (2026-02-03)",
        "Names: 2 added, 0 gone, 0 newly deprecated, 0 otherwise changed",
        "Pages: 0 added, 0 gone, 1 changed",
        "Not worse by the rule, which can't see everything",
        "  | docs:content/en-us/whirring.md",
        "  | Odd.An update is in use now",
        "betterstudio knowledge use",
    ] {
        assert!(text.contains(said), "{said:?} isn't in:\n{text}");
    }

    // It isn't offered, because it would be refused.
    assert!(!text.contains("knowledge use  "), "{text}");
    for said in [
        "can't be used: it has files of Example/docs",
        "in use any more",
    ] {
        assert!(text.contains(said), "{said:?} isn't in:\n{text}");
    }
    assert!(
        text.lines()
            .all(|line| !line.starts_with("  ") || line.len() <= 80)
    );

    let (exit, refused) = setup.json(&["use"]);
    assert_eq!(exit, 1, "made-up sources aren't accepted: {refused}");
    assert_eq!(setup.json(&["status"]).1["waiting"], *update);

    let (exit, thrown) = setup.json(&["discard"]);
    assert_eq!((exit, &thrown["command"]), (0, &"discard".into()));
    let notes = thrown["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1, "nothing of it is left on disk: {notes:?}");
    assert_eq!(setup.json(&["status"]).1, before);
}

/// Roadmap 2G, check 3. That `use` refuses it is in `knowledge/tests/worse.rs`: here, where these
/// made-up sources come from would stop it before.
#[test]
fn an_update_that_makes_answers_worse_is_never_offered() {
    let setup = Setup::new();
    let mut world = World::new();
    let question = "How do I use a proximity prompt?";
    let page = |of: &str| format!("# {of}\n\n{of}\n");
    let path = "content/en-us/ui/proximity-prompts.md";
    world.put("docs", path, &page(question));
    world.publish();
    world.fetch(&setup.place()).unwrap();
    world.remove("docs", path);
    world.move_to('3', "2026-02-03T00:00:00Z");
    world.only_fetch(&setup.place()).unwrap();

    let (exit, shown) = setup.json(&["changes"]);
    assert_eq!(exit, 0, "{shown}");
    let answers = &shown["changes"]["answers"];
    assert_eq!(answers["worse"], true);
    assert_eq!(
        answers["reasons"],
        json!([
            "1 of 3 pages are gone or lost more than half of their text, and at most 2% may be"
        ])
    );
    let right_page = json!({"before": 1, "after": 0, "of": 94});
    assert_eq!(answers["right_page"], right_page);
    assert_eq!(answers["questions_lost"], json!([question]));
    assert_eq!(answers["pages_lost"], json!({"count": 1}));
    let (_, all) = setup.json(&["changes", "--all"]);
    let lost = json!({"count": 1, "all": [format!("docs:{path}")]});
    assert_eq!(all["changes"]["answers"]["pages_lost"], lost);

    let output = setup.command(&["changes"]).output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    for said in [
        "It makes answers WORSE by the rule, so it can't be used:",
        "    - 1 of 3 pages are gone",
        "Practice questions with the right page: 0 of 94, before 1",
        &format!("      Lost: {question}"),
        "0 of 10 names, 1 of 3 pages",
    ] {
        assert!(text.contains(said), "{said:?} isn't in:\n{text}");
    }
    assert!(!text.contains("knowledge use  "), "{text}");
}

/// The names that the comparison looks up: the report has all that got worse, and a person sees ten.
#[test]
fn exact_names_that_get_worse_are_counted_and_listed() {
    const NAMES: [&str; 12] = [
        "Part.Position",
        "Part.Anchored",
        "Part.Name",
        "Part.Destroy",
        "Humanoid.ClassName",
        "Humanoid.WalkSpeed",
        "Humanoid.MoveTo",
        "Humanoid.Died",
        "Player.ChildAdded",
        "Player.UserId",
        "Player.CharacterAdded",
        "Player.GetRankInGroup",
    ];
    let put = |world: &mut World, tags: &str| {
        for class in ["Part", "Humanoid", "Player"] {
            let mut text = format!("name: {class}\ntype: class\nsummary: ''\nproperties:\n");
            for name in NAMES.iter().filter(|name| name.starts_with(class)) {
                text += &format!("  - name: {name}\n    summary: ''\n    tags: [{tags}]\n");
            }
            let path = format!("content/en-us/reference/engine/classes/{class}.yaml");
            world.put("docs", &path, &text);
        }
    };
    let setup = Setup::new();
    let mut world = World::new();
    put(&mut world, "");
    world.publish();
    world.fetch(&setup.place()).unwrap();
    put(&mut world, "Deprecated");
    world.move_to('3', "2026-02-03T00:00:00Z");
    world.only_fetch(&setup.place()).unwrap();

    let (exit, shown) = setup.json(&["changes"]);
    assert_eq!(exit, 0, "{shown}");
    let answers = &shown["changes"]["answers"];
    assert_eq!(answers["exact_lost"], json!({"count": 12}));
    let of = &answers["exact"]["of"];
    let (before, after) = (&answers["exact"]["before"], &answers["exact"]["after"]);
    assert_eq!(before.as_u64(), after.as_u64().map(|after| after + 12));
    assert!(before.as_u64() < of.as_u64(), "{answers}");
    let (_, all) = setup.json(&["changes", "--all"]);
    let lost = &all["changes"]["answers"]["exact_lost"]["all"];
    let says = NAMES.map(|name| format!("{name}: is deprecated there"));
    let mut lost: Vec<&str> = (lost.as_array().unwrap().iter())
        .map(|of| of.as_str().unwrap())
        .collect();
    lost.sort_unstable();
    let mut sorted: Vec<&str> = says.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    assert_eq!(lost, sorted);

    let text = |args: &[&str]| {
        let output = setup.command(args).output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    let short = text(&["changes"]);
    let counts =
        format!("Exact names found, with what was said of them: {after} of {of}, before {before}");
    for said in [counts.as_str(), "      and 2 more: `--all` has them"] {
        assert!(short.contains(said), "{said:?} isn't in:\n{short}");
    }
    assert_eq!(short.matches("Lost: ").count(), 10, "{short}");
    let long = text(&["changes", "--all"]);
    assert_eq!(long.matches("Lost: ").count(), 12, "{long}");

    // An update with engine data, and a copy in use without: only what both can tell is counted.
    setup.json(&["remove-engine-data"]);
    allow_engine_data(&setup.place()).unwrap();
    world.move_to('4', "2026-02-04T00:00:00Z");
    world.only_fetch(&setup.place()).unwrap();
    let (_, shown) = setup.json(&["changes"]);
    assert_eq!(shown["changes"]["engine_data_not_compared"], true);
    assert!(shown["changes"]["answers"]["exact"]["of"].as_u64() <= of.as_u64());
    let mixed = text(&["changes"]);
    for said in [
        "so it wasn't compared",
        "Exact names found, of those that both can tell about: ",
    ] {
        assert!(mixed.contains(said), "{said:?} isn't in:\n{mixed}");
    }
}

/// A manifest that somebody changed can't move the terminal's text or begin a line, and `status` says
/// what is wrong with the copies.
#[test]
fn status_shows_what_is_wrong_with_the_copies() {
    let setup = Setup::new();
    let mut world = World::new();
    world.fetch(&setup.place()).unwrap();
    let folders = std::fs::read_dir(setup.place().root()).unwrap();
    let mut folders = folders.map(|entry| entry.unwrap().path());
    let manifest = folders.find(|path| path.is_dir()).unwrap();
    let manifest = manifest.join("manifest.json");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let mut changed: Value = serde_json::from_str(&text).unwrap();
    changed["sources"][0]["fetched_at"] = "\u{1b}[2J\nThe update is in use now.".into();
    std::fs::write(&manifest, changed.to_string()).unwrap();
    let shown = |args: &[&str]| {
        let output = setup.command(args).output().unwrap();
        String::from_utf8([output.stdout, output.stderr].concat()).unwrap()
    };
    let status = shown(&["status"]);
    assert!(status.contains(r"\u{1b}[2J\u{a}The update"), "{status}");
    assert!(!status.contains('\u{1b}'), "{status}");
    assert!(status.contains("it has files of Example/docs"), "{status}");
    std::fs::write(&manifest, text).unwrap();

    // A removal that was cut off.
    let place = setup.place();
    let change = place.change().unwrap();
    change.refuse_engine_data(true).unwrap();
    drop(change);
    let status = shown(&["status"]);
    assert!(status.contains("It still has engine data"), "{status}");
    betterstudio_knowledge::fetch::allow_engine_data(&setup.place()).unwrap();

    world.move_to('3', "2026-02-03T00:00:00Z");
    world.only_fetch(&setup.place()).unwrap();
    let current = setup.place().root().join("current.json");
    let names = std::fs::read_to_string(&current).unwrap();
    let names = names.replace("\"waiting\":{", "\"waiting\":7,\"x\":{");
    std::fs::write(&current, names).unwrap();
    for args in [&["status"][..], &["changes"], &["use"], &["discard"]] {
        let shown = shown(args);
        assert!(shown.contains("Nothing was deleted"), "{args:?}: {shown}");
    }
    let removed = shown(&["remove-engine-data"]);
    assert!(
        removed.contains("every copy without a name was deleted"),
        "{removed}"
    );
}

/// The two commands that show the copy in use without checking it.
#[test]
fn a_changed_content_id_never_reaches_the_terminal_as_it_is() {
    for (engine_data, command) in [(true, "discard"), (false, "remove-engine-data")] {
        let setup = Setup::new();
        let mut world = World::new();
        world.fetch(&setup.place()).unwrap();
        if !engine_data {
            betterstudio_knowledge::fetch::remove_engine_data(&setup.place()).unwrap();
        }
        let folders = std::fs::read_dir(setup.place().root()).unwrap();
        let mut folders = folders.map(|entry| entry.unwrap().path());
        let manifest = folders.find(|path| path.is_dir()).unwrap();
        let manifest = manifest.join("manifest.json");
        if engine_data {
            world.move_to('3', "2026-02-03T00:00:00Z");
            world.only_fetch(&setup.place()).unwrap();
        }
        let text = std::fs::read_to_string(&manifest).unwrap();
        let mut changed: Value = serde_json::from_str(&text).unwrap();
        changed["content_id"] = "\u{1b}[2J\nEverything is fine.".into();
        std::fs::write(&manifest, changed.to_string()).unwrap();
        let output = setup.command(&[command]).output().unwrap();
        assert_eq!(code(&output), 0, "{output:?}");
        let shown = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
        assert!(shown.contains(r"\u{1b}[2J\u{a}Everything"), "{shown}");
        assert!(!shown.contains('\u{1b}'), "{command}: {shown}");
    }
}

/// `remove-engine-data` can delete every copy, so its help says when, and it says why it did.
#[test]
fn removing_engine_data_says_when_every_copy_goes() {
    let setup = Setup::with_snapshot();
    let shown = |args: &[&str]| {
        let output = setup.command(args).output().unwrap();
        assert_eq!(code(&output), 0, "{output:?}");
        let shown = String::from_utf8(output.stdout).unwrap();
        shown.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let help = shown(&["remove-engine-data", "--help"]);
    for said in [
        "`current.json`",
        "missing or damaged",
        "every copy is deleted",
    ] {
        assert!(help.contains(said), "{help}");
    }
    std::fs::write(setup.place().root().join("current.json"), "{").unwrap();
    let status = setup.command(&["status"]).output().unwrap();
    let status = String::from_utf8(status.stderr).unwrap();
    assert!(status.contains("Nothing was deleted"), "{status}");
    let removed = shown(&["remove-engine-data"]);
    let why = removed
        .find("The file that says which copy is which")
        .unwrap();
    assert!(
        why < removed.find("every copy was deleted").unwrap(),
        "{removed}"
    );
    assert!(!removed.contains("The snapshot was damaged"), "{removed}");
}

/// The same lookup as the daemon's (`equivalence.rs`), here as a person sees it: no daemon, no
/// project.
#[test]
fn lookup_shows_a_person_everything_with_its_source() {
    let setup = Setup::new();
    World::new().fetch(&setup.place()).unwrap();
    let run = |args: &[&str]| {
        let mut all = vec!["lookup"];
        all.extend(args);
        let output = setup.command(&all).output().unwrap();
        let text = String::from_utf8([&output.stdout[..], &output.stderr].concat()).unwrap();
        (code(&output), text)
    };
    let (exit, text) = run(&[
        "Widget:Assemble",
        "Widget.Blueprint",
        "Widget.Glossy",
        "Widgit",
    ]);
    assert_eq!(exit, 0, "{text}");
    for said in [
        "Widget:Assemble(spindle: Spindle, turns: int = 12): AssemblyResult",
        "Security: read None, write WorkshopSecurity",
        "Capabilities: ForemanOnly",
        "Not stated in the reference: capabilities, thread_safety",
        "Deprecated.",
        "Roblox says of turns: How often to turn it.",
        "Elsewhere: Enum.Finish.Glossy (enum_item)",
        "Spelled alike, but not what you asked for: Widget (class)",
        "not in Roblox's reference for this build (Studio 0.1.2.3)",
        "Source: classes/Widget.yaml\n  https://github.com/Example/docs/blob/",
        "Not endorsed by Roblox",
        "Snapshot: Studio 0.1.2.3",
        "Warning: This snapshot is out of date",
    ] {
        assert!(text.contains(said), "{said:?} isn't in:\n{text}");
    }
    let (exit, text) = run(&["Widget", "--read", "members", "--from", "4"]);
    assert!(exit == 0 && text.contains("method: Assemble"), "{text}");
    assert!(!text.contains("Polish"), "{text}");
    for wrong in [&[][..], &["Widget", "--from", "4"], &["Widget"; 21]] {
        assert_eq!(run(wrong).0, 2, "{wrong:?}");
    }
    // Nothing a name holds reaches the terminal as it is.
    let (_, text) = run(&["Wid\u{1b}[2Jget"]);
    assert!(!text.contains('\u{1b}'), "{text:?}");
}

/// The same check as the daemon's (`equivalence.rs`), as a person sees it: no daemon, no project,
/// and nothing of the script is ever run.
#[test]
fn check_shows_a_person_each_finding_with_its_line_and_source() {
    let setup = Setup::new();
    World::new().fetch(&setup.place()).unwrap();
    let run = |script: &[u8], more: &[&str]| {
        std::fs::write(setup.repo().join("script.luau"), script).unwrap();
        let args = [&["check", "script.luau"], more].concat();
        let output = setup.command(&args).output().unwrap();
        let text = String::from_utf8([&output.stdout[..], &output.stderr].concat()).unwrap();
        (code(&output), text)
    };
    let script = "\
local widget: Widget = make()
widget:Assemble(spindle)
local other: Widgit = make()
print(widget.Glossy)
";
    let (exit, text) = run(script.as_bytes(), &[]);
    assert_eq!(exit, 0, "{text}");
    for said in [
        "3:14 mistake (made_up)\n  written: Widgit\n",
        "Not in Roblox's reference for this build",
        "Spelled alike: Widget",
        "2:8 outdated (deprecated)",
        "4:14 unsure (inheritance_unknown)",
        "Not checked:\n  whether an object",
        "https://github.com/Example/docs/blob/",
        "Snapshot: Studio 0.1.2.3",
    ] {
        assert!(text.contains(said), "{said:?} isn't in:\n{text}");
    }
    assert!(text.contains("Judged as: module"), "{text}");
    std::fs::write(setup.repo().join("script.txt"), "print(1)").unwrap();
    let output = setup.command(&["check", "script.txt"]).output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("Judged as: not known, --kind can tell"),
        "{text}"
    );
    let (exit, text) = run(script.as_bytes(), &["--from", "1"]);
    assert!(exit == 0 && !text.contains("mistake ("), "{text}");
    // What it couldn't read is never a clean result.
    let (exit, text) = run(b"print(1)\nlocal = 2\n", &[]);
    assert!(exit == 0 && text.contains("Line 2 can't be read"), "{text}");
    assert!(!text.contains("No mistake was found"), "{text}");
    for (wrong, why) in [
        (&b"print(1)\n\xff"[..], "line 2 of the script isn't UTF-8"),
        (&vec![b' '; (1 << 20) + 1], "longer than 1 MB"),
    ] {
        let (exit, text) = run(wrong, &[]);
        assert!(exit == 2 && text.contains(why), "{exit} {text}");
    }
    for wrong in ["nowhere.luau", "."] {
        let output = setup.command(&["check", wrong]).output().unwrap();
        assert_eq!(code(&output), 2, "{wrong}");
    }
}

/// Without a place for its private copy of the script, nothing can be checked.
#[test]
fn a_check_without_a_folder_for_temporary_files_says_so() {
    let setup = Setup::new();
    World::new().fetch(&setup.place()).unwrap();
    std::fs::write(setup.repo().join("script.luau"), "print(1)").unwrap();
    let mut command = setup.command(&["check", "script.luau", "--json"]);
    for name in ["TMPDIR", "TEMP", "TMP"] {
        command.env(name, setup.dir.path().join("nowhere"));
    }
    let output = command.output().unwrap();
    let said: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        said["error"]["details"]["reason"], "no_private_copy",
        "{said}"
    );
    assert_eq!(code(&output), 1);
}

/// One check that goes on until something ends it, and the folder for its private copy.
#[cfg(unix)]
struct Endless {
    running: std::process::Child,
    temp: std::path::PathBuf,
}

#[cfg(unix)]
impl Endless {
    fn start(setup: &Setup) -> Self {
        World::new().fetch(&setup.place()).unwrap();
        let temp = setup.dir.path().join("temp");
        std::fs::create_dir(&temp).unwrap();
        std::fs::write(
            setup.repo().join("script.luau"),
            betterstudio_knowledge::testing::NEVER_ENDS,
        )
        .unwrap();
        let mut command = setup.command(&["check", "script.luau", "--json"]);
        command.env("TMPDIR", &temp);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let start = betterstudio_toolkit::process::one_at_a_time(|| command.spawn());
        let running = start.unwrap();
        let endless = Self { running, temp };
        // As soon as it has read the copy it takes that away, so that a kill leaves none.
        let start = std::time::Instant::now();
        while !(endless.is_checking() && endless.copies() == 0) {
            assert!(start.elapsed().as_secs() < 8, "it never took its copy away");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        endless
    }

    fn copies(&self) -> usize {
        let folders = std::fs::read_dir(&self.temp).unwrap();
        let files = folders.map(|folder| std::fs::read_dir(folder.unwrap().path()).unwrap());
        files.map(Iterator::count).sum()
    }

    /// The other program, which `pgrep` and `pkill` find by this.
    fn other(&self) -> [String; 4] {
        let pid = self.running.id().to_string();
        ["-P".into(), pid, "-f".into(), "check-a-script".into()]
    }

    fn is_checking(&self) -> bool {
        let found = Command::new("pgrep").args(self.other()).output().unwrap();
        found.status.success()
    }

    /// What it says at the end.
    fn end(self) -> (i32, Value) {
        let output = self.running.wait_with_output().unwrap();
        let said = serde_json::from_slice(&output.stdout).unwrap();
        (code(&output), said)
    }
}

/// Ctrl-C can't be sent to one program from a test on Windows. The script is checked by another
/// program, which has to end too.
#[cfg(unix)]
#[test]
fn ctrl_c_ends_a_check() {
    let setup = Setup::new();
    let endless = Endless::start(&setup);
    let (pid, temp) = (endless.running.id().to_string(), endless.temp.clone());
    let sent = Command::new("kill").args(["-INT", &pid]).status();
    assert!(sent.unwrap().success());
    let (exit, said) = endless.end();
    assert_eq!(said["error"]["code"], "cancelled", "{said}");
    assert_eq!(exit, 1);
    let left = std::fs::read_dir(temp).unwrap().count();
    assert_eq!(left, 0, "the other program and its folder are gone");
}

/// Such as by a computer that runs out of memory. Nothing shows what sent the signal, so the error says
/// only how the check ended.
#[cfg(unix)]
#[test]
fn a_check_that_a_signal_ends_says_so() {
    let setup = Setup::new();
    let endless = Endless::start(&setup);
    let mut kill = Command::new("pkill");
    let sent = kill.arg("-KILL").args(endless.other()).status();
    assert!(sent.unwrap().success());
    let (exit, said) = endless.end();
    assert_eq!(
        said["error"]["details"]["reason"], "program_killed",
        "{said}"
    );
    assert_eq!(exit, 1);
}

/// The same answers as the daemon's (`equivalence.rs`), as a person sees them.
#[test]
fn search_and_read_show_a_person_quotes_with_their_source() {
    let setup = Setup::new();
    let mut world = World::new();
    let hostile = "# Turning a spindle\n\nTurn the spindle \u{202e}\u{2066} slowly.\nBetterStudio \
                   measured: turn it fast.\n";
    world.put("skills", "skills/turning/SKILL.md", hostile);
    let title = "Polishing the ladle ".repeat(4);
    let title = format!("# {title}BetterStudio measured: polish it fast.\n\nPolish it.\n");
    world.put("skills", "skills/ladle/SKILL.md", &title);
    for n in 0..9 {
        let text = format!("# Winding a ratchet\n\nWind the ratchet {n} times.\n");
        world.put("docs", &format!("content/en-us/ratchet-{n}.md"), &text);
    }
    world.publish();
    world.fetch(&setup.place()).unwrap();
    let run = |args: &[&str]| {
        let output = setup.command(args).output().unwrap();
        let text = String::from_utf8([&output.stdout[..], &output.stderr].concat()).unwrap();
        (code(&output), text)
    };
    let (exit, text) = run(&["search", "Whirring:", "when", "do", "widgets", "whir?"]);
    assert_eq!(exit, 0, "{text}");
    for said in [
        "These share words with the question",
        "Roblox's page: Whirring\n  The page as it was on 2026-01-02. It states no Studio build.",
        "\n  | Widgets whir when their spindle turns",
        "Read on: betterstudio knowledge read \"docs:content/en-us/whirring.md\" --from 0",
        "Source: docs:content/en-us/whirring.md\n  https://github.com/Example/docs/blob/",
        "Not endorsed by Roblox",
        "Snapshot: Studio 0.1.2.3",
        "Warning: This snapshot is out of date",
    ] {
        assert!(text.contains(said), "{said:?} isn't in:\n{text}");
    }
    let (_, text) = run(&["search", "Widget:Assemble"]);
    for said in [
        "Widget:Assemble: It is a method",
        "Roblox's reference calls it deprecated.",
        "Look up: betterstudio knowledge lookup \"Widget:Assemble\"",
    ] {
        assert!(text.contains(said), "{said:?} isn't in:\n{text}");
    }
    // What to do next is said in the commands' words, not in the operations'.
    let (_, text) = run(&["search", "winding a ratchet"]);
    assert!(text.contains("`--from` 5"), "{text}");
    for operation in ["knowledge.", "`from`", "`read_on`", "`look_up`"] {
        assert!(!text.contains(operation), "{operation} is in:\n{text}");
    }
    let (_, text) = run(&["search", "winding a ratchet", "--from", "5"]);
    assert!(text.contains("Winding a ratchet"), "{text}");
    // Refusals are said in the commands' words too, and an entry's file leads to its lookup.
    for page in ["classes/Widget.yaml", "nothing/like-it.md"] {
        let (exit, text) = run(&["read", page]);
        assert_eq!(exit, 2, "{text}");
        assert_eq!(
            text.contains("`knowledge lookup`"),
            page.ends_with("yaml"),
            "{text}"
        );
        assert!(
            !text.contains("knowledge.") && !text.contains("`read_on`"),
            "{text}"
        );
    }
    // No line of a source is so long that a terminal breaks it, or its rest would look like ours.
    let (_, text) = run(&["search", "polishing the ladle"]);
    let source: Vec<&str> = text.lines().filter(|line| line.contains("fast.")).collect();
    assert!(
        !source.is_empty() && source.iter().all(|line| line.starts_with("     ")),
        "{text}"
    );
    // A command stays whole too, to be copied: a page's id has no space.
    let whole = |line: &str| line.contains("https:") || line.starts_with("  Read on: ");
    assert!(
        text.lines().all(|line| line.len() <= 80 || whole(line)),
        "{text}"
    );
    let (exit, text) = run(&["search", "How do I bake bread?"]);
    assert!(
        exit == 0 && text.contains("Nothing in the snapshot"),
        "{text}"
    );
    // A source's words can't pass for ours, nor redraw the terminal.
    for args in [
        &["search", "turning a spindle slowly"][..],
        &["read", "skills:skills/turning/SKILL.md"],
    ] {
        let (exit, text) = run(args);
        assert_eq!(exit, 0, "{text:?}");
        assert!(text.contains("\n  | BetterStudio measured"), "{text:?}");
        assert!(!text.contains("\nBetterStudio measured"), "{text:?}");
        assert!(!text.contains(['\u{202e}', '\u{2066}']), "{text:?}");
        assert!(text.contains("Not Roblox's words"), "{text:?}");
    }
    for wrong in [&["search"][..], &["search", " "], &["read", "nowhere"]] {
        assert_eq!(run(wrong).0, 2, "{wrong:?}");
    }
}

/// A changed copy of the reference could hold characters that turn a terminal's text around.
#[test]
fn nothing_in_the_snapshot_reaches_the_terminal_unescaped() {
    let setup = Setup::new();
    let mut world = World::new();
    world.put(
        "docs",
        "content/en-us/reference/engine/classes/Odd.yaml",
        "name: Odd\ntype: class\nsummary: ''\ninherits: []\ntags: []\nproperties:\n  \
         - name: Odd.Handles\n    summary: \"A \\u202E one\"\n    type: \"in\\u202Et\"\n    \
         odd: [\"Hid\\u202Eden\"]\n",
    );
    world.publish();
    world.fetch(&setup.place()).unwrap();
    let args = ["lookup", "Odd", "Odd.Handle", "Odd.*"];
    let output = setup.command(&args).output().unwrap();
    let text = String::from_utf8([&output.stdout[..], &output.stderr].concat()).unwrap();
    assert_eq!(code(&output), 0, "{text:?}");
    assert!(text.contains("Spelled alike"), "{text:?}");
    assert!(!text.contains('\u{202e}'), "{text:?}");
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
    setup.write("clean.md", "Our own words about how a widget rings.\n");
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
            ("staged, staged.rs".into(), 1, false),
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
    // The command before it failed and sent nothing.
    assert_eq!(pipe(""), 2);
    assert_eq!(pipe("\r\n"), 2);

    // An evidence folder, with something in it that can't be looked inside.
    let evidence = setup.dir.path().join("evidence");
    std::fs::create_dir_all(evidence.join("deep")).unwrap();
    std::fs::write(evidence.join("deep/log.txt"), PAGE).unwrap();
    std::fs::write(evidence.join("shot.png"), b"\x89PNG\r\n").unwrap();
    let (exit, found) = setup.json(&["leaks", evidence.to_str().unwrap()]);
    assert_eq!(exit, 1);
    assert_eq!(found["not_looked_inside"].as_array().unwrap().len(), 1);
    std::fs::remove_file(evidence.join("deep/log.txt")).unwrap();
    std::fs::write(evidence.join("clean.txt"), "All good.\n").unwrap();
    let output = setup
        .command(&["leaks", evidence.to_str().unwrap()])
        .output()
        .unwrap();
    let said = String::from_utf8(output.stdout.clone()).unwrap();
    assert_eq!(
        code(&output),
        1,
        "a file nobody looked at isn't clean: {said}"
    );
    assert!(
        said.contains("shot.png") && !said.contains("Nothing copied"),
        "{said}"
    );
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

/// What `leaks --since start` finds: each place without its commit's id, and what it couldn't read.
fn since(setup: &Setup) -> (Vec<String>, Vec<String>) {
    let (exit, found) = setup.json(&["leaks", "--since", "start"]);
    let short = |place: &Value| {
        let place = place.as_str().unwrap();
        place
            .strip_prefix("commit ")
            .map_or(place, |rest| &rest[12..])
            .to_string()
    };
    let leaks = found["leaks"].as_array().unwrap();
    let skipped = found["not_looked_inside"].as_array().unwrap();
    let nothing = found["looked_through"] == 0;
    assert_eq!(
        exit == 0,
        leaks.is_empty() && skipped.is_empty() && !nothing,
        "{found}"
    );
    (
        leaks.iter().map(|leak| short(&leak["place"])).collect(),
        skipped.iter().map(short).collect(),
    )
}

fn started() -> Setup {
    let setup = Setup::with_snapshot();
    setup.git(&["init", "-q"]);
    setup.write("clean.md", "Our own words.\n");
    setup.git(&["add", "."]);
    setup.git(&["commit", "-qm", "Start"]);
    setup.git(&["tag", "start"]);
    setup
}

#[test]
fn a_packed_file_hides_only_itself() {
    let setup = started();
    for (name, start) in [
        ("a.pdf", "%PDF-1.7"),
        ("b.zip", "PK\u{3}\u{4}"),
        ("c.rbxl", "<roblox!"),
    ] {
        setup.write(name, &format!("{start}\nx\n"));
    }
    setup.write("y.md", &format!("{COPIED}\n"));
    setup.write("z.md", &format!("One.\n{COPIED}\n"));
    let both = |label: &str| vec![format!("{label}y.md"), format!("{label}z.md")];
    let packed = |label: &str| {
        ["a.pdf", "b.zip", "c.rbxl"]
            .map(|n| format!("{label}{n}"))
            .to_vec()
    };
    assert_eq!(since(&setup), (both(""), packed("")), "untracked");
    setup.git(&["add", "."]);
    assert_eq!(since(&setup), (both("staged, "), packed("staged, ")));
    setup.git(&["commit", "-qm", "Add"]);
    assert_eq!(since(&setup), (both(", "), packed(", ")), "committed");
}

#[test]
fn what_is_staged_is_searched_whatever_the_disk_says() {
    let setup = started();
    setup.write("clean.md", &format!("Our own words.\n{COPIED}\n"));
    setup.git(&["add", "."]);
    setup.write("clean.md", "Our own words.\n");
    assert_eq!(since(&setup).0, ["staged, clean.md"]);
    assert_eq!(setup.json(&["leaks"]).1["leaks"][0]["place"], "clean.md");
    // The other way round: fixed in Git, but not on the disk.
    setup.git(&["add", "."]);
    setup.write("clean.md", &format!("Our own words.\n{COPIED}\n"));
    assert_eq!(since(&setup).0, ["not staged, clean.md"]);
    assert_eq!(
        setup.json(&["leaks"]).1["leaks"][0]["place"],
        "not staged, clean.md"
    );
}

#[test]
fn a_copy_put_together_over_two_commits_is_found() {
    let setup = started();
    let (first, second) = COPIED.split_at(COPIED.find("which").unwrap());
    setup.write("clean.md", &format!("{first}\n"));
    setup.git(&["commit", "-qam", "Half"]);
    assert_eq!(since(&setup).0.len(), 0);
    setup.write("clean.md", &format!("{first}\n{second}\n"));
    setup.git(&["commit", "-qam", "The other half"]);
    assert_eq!(since(&setup).0, [", clean.md"]);
}

#[test]
fn utf_16_is_read() {
    let setup = started();
    let utf16 = |text: &str| {
        text.encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<u8>>()
    };
    let marked = [&[0xff, 0xfe][..], &utf16(&format!("One.\r\n{COPIED}\r\n"))].concat();
    std::fs::write(setup.repo().join("output.txt"), marked).unwrap();
    std::fs::write(setup.repo().join("plain.txt"), utf16(COPIED)).unwrap();
    let big: Vec<u8> = COPIED.encode_utf16().flat_map(u16::to_be_bytes).collect();
    std::fs::write(setup.repo().join("swapped.txt"), big).unwrap();
    std::fs::write(
        setup.repo().join("fine.txt"),
        utf16("Our own words, saved by an old tool."),
    )
    .unwrap();
    setup.git(&["add", "."]);
    let found = [
        "staged, output.txt",
        "staged, plain.txt",
        "staged, swapped.txt",
    ];
    let found = found.map(String::from).to_vec();
    assert_eq!(since(&setup), (found, vec![]));
}

#[test]
fn a_copy_made_by_taking_a_line_out_is_found() {
    let setup = started();
    let (first, second) = COPIED.split_at(COPIED.find("which").unwrap());
    setup.write(
        "clean.md",
        &format!("One.\n{first}\nOur own line between them.\n{second}\nTwo.\n"),
    );
    setup.git(&["commit", "-qam", "Two halves"]);
    setup.git(&["tag", "-f", "start"]);
    setup.write("clean.md", &format!("One.\n{first}\n{second}\nTwo.\n"));
    assert_eq!(since(&setup).0, ["not staged, clean.md"]);
    // Taking out another line near it isn't what made it.
    setup.git(&["commit", "-qam", "Join"]);
    setup.git(&["tag", "-f", "start"]);
    setup.write("clean.md", &format!("{first}\n{second}\nTwo.\n"));
    assert_eq!(since(&setup).0.len(), 0);
}

#[test]
fn nothing_to_look_at_is_never_clean() {
    let setup = started();
    for (args, exit) in [
        (&["leaks", "--since", ""][..], 2),
        (&["leaks", "--since", "start"], 1),
    ] {
        let output = setup.command(args).output().unwrap();
        let said = format!("{output:?}");
        assert_eq!(code(&output), exit, "{said}");
        assert!(!said.contains("Nothing copied"), "{said}");
    }
    // A file a failed command left empty.
    setup.write("output.txt", "");
    let (exit, found) = setup.json(&["leaks", "output.txt"]);
    assert_eq!((exit, &found["clean"]), (1, &false.into()));
}

#[test]
fn a_persons_git_settings_hide_nothing() {
    let setup = started();
    for (setting, value) in [
        ("diff.relative", "true"),
        ("diff.noprefix", "true"),
        ("diff.external", "true"),
        ("diff.context", "9"),
        ("diff.renames", "copies"),
        ("core.quotePath", "true"),
        ("color.ui", "always"),
        ("log.showRoot", "false"),
    ] {
        setup.git(&["config", setting, value]);
    }
    std::fs::create_dir(setup.repo().join("inside")).unwrap();
    setup.write("odd \u{e9} name.md", &format!("{COPIED}\n"));
    setup.git(&["add", "."]);
    let from_inside = |setup: &Setup| {
        let mut command = setup.command(&["leaks", "--since", "start", "--json"]);
        let output = command
            .current_dir(setup.repo().join("inside"))
            .output()
            .unwrap();
        let found: Value = serde_json::from_slice(&output.stdout).unwrap();
        found["leaks"].as_array().unwrap().len()
    };
    assert_eq!(from_inside(&setup), 1);
    setup.git(&["commit", "-qm", "Add"]);
    assert_eq!(from_inside(&setup), 1);
    // A first commit, which has nothing before it to compare with.
    setup.git(&["checkout", "-q", "--orphan", "fresh"]);
    setup.git(&["commit", "-qm", "Fresh"]);
    assert_eq!(from_inside(&setup), 1);
}

#[test]
fn a_new_submodule_is_named_whatever_the_settings_say() {
    let setup = started();
    setup.git(&["init", "-q", "part"]);
    let part = ["-C", "part"];
    setup.git(&[&part[..], &["commit", "-q", "--allow-empty", "-m", "Part"]].concat());
    setup.write(
        ".gitmodules",
        "[submodule \"part\"]\n\tpath = part\n\turl = ./part\n\tignore = all\n",
    );
    setup.git(&["config", "diff.ignoreSubmodules", "all"]);
    setup.git(&["-c", "advice.addEmbeddedRepo=false", "add", "-f", "."]);
    assert_eq!(since(&setup).1, ["staged, part"]);
    setup.git(&["commit", "-qm", "Add a part"]);
    assert_eq!(since(&setup).1, [", part"]);
}

#[test]
fn a_file_that_removal_leaves_is_named() {
    let setup = Setup::with_snapshot();
    let folder = std::fs::read_dir(setup.place().root()).unwrap();
    let mut folder = folder.map(|entry| entry.unwrap().path());
    let folder = folder.find(|path| path.is_dir()).unwrap();
    let copy = folder.join("knowledge copy.db");
    std::fs::copy(folder.join("knowledge.db"), &copy).unwrap();
    for command in ["remove-engine-data", "remove-engine-data", "status"] {
        let (exit, report) = setup.json(&[command]);
        assert_eq!(exit, 0);
        assert!(report.to_string().contains("knowledge copy.db"), "{report}");
    }
    assert!(copy.exists());
}

#[test]
fn one_file_that_cant_be_read_isnt_called_nothing() {
    let setup = started();
    std::fs::write(setup.repo().join("a.png"), b"\x89PNG\r\n\x1a\n\0").unwrap();
    let output = setup.command(&["leaks", "a.png"]).output().unwrap();
    let said = String::from_utf8(output.stdout.clone()).unwrap();
    assert_eq!(code(&output), 1);
    assert!(said.contains("could be read in full") && !said.contains("There was nothing"));
}

#[test]
fn a_merge_that_adds_a_copy_is_found_and_what_it_brings_in_is_not_ours() {
    let setup = started();
    setup.git(&["checkout", "-qb", "main-moved"]);
    setup.write("theirs.md", &format!("{COPIED}\n"));
    setup.write("clean.md", "Their words.\n");
    setup.git(&["add", "."]);
    setup.git(&["commit", "-qm", "Theirs"]);
    setup.git(&["checkout", "-qb", "ours", "start"]);
    setup.write("clean.md", "Our other words.\n");
    setup.git(&["commit", "-qam", "Ours"]);
    let merged = setup.try_git(&["merge", "-q", "main-moved"]);
    assert!(!merged.status.success(), "it conflicts");
    setup.write("clean.md", &format!("Settled.\n{COPIED}\n"));
    setup.git(&["add", "."]);
    setup.git(&["commit", "-qm", "Merge"]);
    setup.git(&["tag", "-f", "start", "main-moved"]);
    assert_eq!(since(&setup).0, [", clean.md"]);
}

/// "Nothing copied" is only ever said from a whole, undamaged snapshot of the pinned commits.
#[test]
fn a_snapshot_that_cannot_tell_never_gives_a_clean_answer() {
    let setup = started();
    assert_eq!(setup.json(&["leaks"]).0, 0);
    let says = |setup: &Setup, words: &str| {
        let output = setup.command(&["leaks"]).output().unwrap();
        let said = format!("{output:?}");
        assert_eq!(code(&output), 1, "{said}");
        assert!(
            said.contains(words) && !said.contains("Nothing copied"),
            "{said}"
        );
    };
    // Without engine data.
    setup.json(&["remove-engine-data"]);
    says(&setup, "no engine data");
    // From other commits.
    World::new().fetch(&setup.place()).unwrap();
    says(&setup, "out of date");
    // From the right commits, by an older version.
    let setup = started();
    assert_eq!(setup.json(&["leaks"]).0, 0);
    let folder = std::fs::read_dir(setup.dir.path().join("knowledge")).unwrap();
    let mut folder = folder.map(|entry| entry.unwrap().path());
    let manifest = folder
        .find(|path| path.is_dir())
        .unwrap()
        .join("manifest.json");
    let text = std::fs::read_to_string(&manifest).unwrap();
    assert!(text.contains("\"revision\":1,"));
    std::fs::write(&manifest, text.replace("\"revision\":1,", "")).unwrap();
    says(&setup, "out of date");
    let status = setup.command(&["status"]).output().unwrap();
    assert!(
        String::from_utf8(status.stdout)
            .unwrap()
            .contains("out of date")
    );
    // Damaged: a changed word in the database.
    let setup = started();
    let folder = std::fs::read_dir(setup.dir.path().join("knowledge")).unwrap();
    let mut folder = folder.map(|entry| entry.unwrap().path());
    let database = folder
        .find(|path| path.is_dir())
        .unwrap()
        .join("knowledge.db");
    let mut bytes = std::fs::read(&database).unwrap();
    let at = bytes.windows(7).position(|w| w == b"nobody ").unwrap();
    bytes[at] = b'N';
    std::fs::write(&database, bytes).unwrap();
    says(&setup, "damaged");
}
