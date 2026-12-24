//! Stage check 13 of roadmap 2B: a skill's tools through both front doors and a real daemon, with
//! the test-only `test.tool` and with a real `asset.import` into a stand-in for Studio. Which tools
//! a use may run is tested with the store (`toolkit/skill-store/tests/runs.rs`).

#[path = "../../../adapters/studio/tests/support/mock_studio.rs"]
mod mock_studio;
mod support;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use betterstudio_core::tools::test_tool::{PIDS_VAR, PROGRAM_VAR, SECONDS_VAR};
use betterstudio_protocol::AccessLevel;
use betterstudio_skill_package::tokens;
use mock_studio::{MockStudio, Then};
use serde_json::{Value, json};
use support::*;
use tempfile::TempDir;

/// The most bytes of an answer.
const MOST: usize = 32 * 1024;

/// A daemon with these tools, a project with the skill `runner` that declares them, and one with
/// `silent`, which names them in `mentions` only.
struct World {
    env: Env,
    project: TempDir,
    pids: PathBuf,
    _skills: TempDir,
}

/// `test.tool`, and all that it needs and leaves behind.
const TEST_TOOL: (&str, u32) = ("test.tool", 7);

impl World {
    fn new(mut env: Env, tools: &[(&str, u32)], requires: &[&str], changes: &[&str]) -> Self {
        let pids = env.base().join("pids");
        env.set(PROGRAM_VAR, env!("CARGO_BIN_EXE_betterstudio-cli-stubborn"));
        env.set(PIDS_VAR, &pids);
        let skills = skills_of_our_own(&mut env);
        let small = skills.path().join("skills/small-fixture");
        let toml = std::fs::read_to_string(small.join("skill.toml")).unwrap();
        let toml = toml.replace("status = \"candidate\"", "status = \"preview\"");
        let page = std::fs::read_to_string(small.join("SKILL.md")).unwrap();
        let names: Vec<_> = tools.iter().map(|(name, _)| *name).collect();
        let page = format!("{page}\nRun {}.\n", names.join(", "));
        let declared = tools.iter().map(|(name, version)| {
            format!("[[tools]]\nname = {name:?}\nversions = [{version}]\noptional = false\n\n")
        });
        let declared = declared.collect::<String>() + "[[parts]]";
        let runner = (toml.replacen("[[parts]]", &declared, 1))
            .replace("requires = []", &format!("requires = {requires:?}"))
            .replace("changes = []", &format!("changes = {changes:?}"));
        let silent = toml.replace("mentions = []", &format!("mentions = {names:?}"));
        for (name, toml) in [("runner", runner), ("silent", silent)] {
            let folder = skills.path().join("skills").join(name);
            copy_folder(&small, &folder);
            let toml = toml.replace("small-fixture", name);
            std::fs::write(folder.join("skill.toml"), toml).unwrap();
            std::fs::write(folder.join("SKILL.md"), &page).unwrap();
        }
        Self {
            env,
            project: project(AccessLevel::ReadWrite),
            pids,
            _skills: skills,
        }
    }

    /// With `test.tool`, which may take this many seconds.
    fn with_test_tool(seconds: u32) -> Self {
        let mut env = Env::new();
        env.set(SECONDS_VAR, seconds.to_string());
        let changes = ["saved_answers", "test_pids"];
        Self::new(env, &[TEST_TOOL], &["stubborn_program"], &changes)
    }

    fn cli(&self, args: &[&str]) -> Run {
        let project = arg(self.project.path());
        self.env.cli(&[args, &["--project", &project]].concat())
    }

    /// Starts a run of `test.tool` that first runs a program, and then works for some seconds without
    /// heeding a cancel. Waits until that program has run.
    #[cfg(unix)]
    fn begin(&self, its_use: &str, seconds: u8) -> Going {
        let project = arg(self.project.path());
        let input = json!({ "first": "leave", "mode": "work", "seconds": seconds }).to_string();
        let args = ["skills", "run", its_use, "test.tool", "--json"];
        let more = ["--input", &input, "--project", &project];
        let going = self.env.start(&[&args[..], &more].concat());
        let deadline = Instant::now() + TIMEOUT;
        while !self.pids.exists() {
            assert!(Instant::now() < deadline, "the program never started");
            std::thread::sleep(Duration::from_millis(10));
        }
        going
    }

    /// Installs a skill and starts a use of it, and gives the use's ID.
    fn start_use(&self, skill: &str) -> String {
        let run = self.cli(&["skills", "install", skill]);
        assert_eq!(run.code, 0, "{run:?}");
        assert!(!run.stdout.contains("can't be used"), "{run:?}");
        let run = self.cli(&["skills", "use", skill, "--json"]);
        assert_eq!(run.code, 0, "{run:?}");
        run.json()["output"]["use"].as_str().unwrap().into()
    }
}

/// What an MCP client sends to run a tool for a skill.
fn call(command: &str, its_use: &str, tool: &str, input: &Value) -> Value {
    let input = json!({ "use": its_use, "tool": tool, "input": input });
    json!({ "operation": command, "input": input })
}

/// Whichever way a run ends, the skill's command gives what the tool itself gives, and also says for
/// which skill it was.
#[test]
fn a_run_for_a_skill_is_the_tools_own_and_names_the_skill() {
    let world = World::with_test_tool(1);
    let _daemon = Foreground::start(&world.env);
    let its_use = world.start_use("runner");
    let mut cost = 0;
    let cases = [
        (json!({ "mode": "say", "letters": 3, "warnings": 2 }), 0),
        // Just small enough to be given, and then not.
        (json!({ "mode": "say", "letters": 31_000 }), 0),
        (json!({ "mode": "say", "letters": 500_000 }), 0),
        (json!({ "mode": "crash" }), 1),
        // At its own time limit, not at the longest that the command may take.
        (json!({ "mode": "wait" }), 1),
        // Refused by the tool.
        (json!({ "mode": "sing" }), 2),
        (json!({ "mode": "say", "file": "none.bin" }), 2),
    ];
    runtime().block_on(async {
        let mcp = world.env.mcp(world.project.path(), &[]).await;
        for (input, code) in &cases {
            let typed = input.to_string();
            let own = world.cli(&["tool", "run", "test.tool", "--json", "--input", &typed]);
            assert_eq!(own.code, *code, "{own:?}");
            let own = own.json();
            let run = ["skills", "run", &its_use, "test.tool", "--json"];
            let run = world.cli(&[&run[..], &["--input", &typed]].concat());
            assert_eq!(run.code, *code, "{run:?}");
            assert!(run.stdout.trim_end().len() <= MOST, "{input}");
            let mut run = run.json();
            let other = mcp.call("skills", call("skills.run", &its_use, "test.tool", input));
            let other = other.await;
            assert_eq!(structured(&other), run, "{input}");
            assert!(text(&other).len() <= MOST, "{input}");

            let mut wanted = json!({
                "use": its_use,
                "skill": { "id": "runner", "version": "0.1.0" },
                "tool": { "name": "test.tool", "version": 7, "tested": true },
            });
            if !own["output"].is_null() {
                wanted["result"] = own["output"].clone();
                cost += 2 * tokens::count(&own["output"].to_string());
            }
            for list in ["warnings", "errors"] {
                for said in own[list].as_array().into_iter().flatten() {
                    cost += 2 * tokens::count(said["message"].as_str().unwrap());
                }
            }
            assert_eq!(run["output"], wanted, "{input}");
            // Everything else is the same.
            assert_eq!(
                run["operation"],
                json!({ "name": "skills.run", "version": 1 })
            );
            run["operation"] = own["operation"].clone();
            match own.get("output") {
                Some(output) => run["output"] = output.clone(),
                None => drop(run.as_object_mut().unwrap().remove("output")),
            }
            assert_eq!(run, own, "{input}");
        }
        mcp.close().await;
    });
    // A dry run is an answer too.
    let dry = [
        "skills",
        "run",
        &its_use,
        "test.tool",
        "--json",
        "--dry-run",
        "--input",
    ];
    let dry = world.cli(&[&dry[..], &[r#"{"mode":"say"}"#]].concat());
    assert_eq!(dry.code, 0, "{dry:?}");
    let warning = &dry.json()["warnings"][0]["message"];
    cost += tokens::count(warning.as_str().unwrap());
    let report = world.cli(&["skills", "report", &its_use, "--json"]);
    let called = json!([{
        "skill": "runner", "tool": "test.tool", "version": 7,
        "calls": 2 * cases.len() + 1, "tokens": cost,
    }]);
    assert_eq!(report.json()["output"]["tools"], called);
    let report = world.cli(&["skills", "report", &its_use]).stdout;
    assert!(
        report.contains("Called test.tool 15 times for runner"),
        "{report}"
    );
}

/// Nothing starts for a skill that didn't say so, whichever way it is asked.
#[test]
fn what_a_skill_doesnt_declare_never_starts() {
    let world = World::with_test_tool(60);
    let _daemon = Foreground::start(&world.env);
    let its_use = world.start_use("silent");
    let hang = json!({ "mode": "hang" });
    for (command, operation) in [("run", "skills.run"), ("run-change", "skills.run_change")] {
        let args = ["skills", command, &its_use, "test.tool", "--json"];
        let run = world.cli(&[&args[..], &["--input", &hang.to_string()]].concat());
        assert_eq!(run.code, 2, "{run:?}");
        let error = &run.json()["errors"][0];
        assert_eq!(error["details"]["reason"], "undeclared_tool", "{error}");
        runtime().block_on(async {
            let mcp = world.env.mcp(world.project.path(), &[]).await;
            let family = if command == "run" {
                "skills"
            } else {
                "scene_change"
            };
            let got = mcp
                .call(family, call(operation, &its_use, "test.tool", &hang))
                .await;
            assert_eq!(structured(&got)["errors"][0], *error);
            mcp.close().await;
        });
    }
    assert!(!world.pids.exists(), "it never ran");
    let report = world.cli(&["skills", "report", &its_use, "--json"]);
    assert_eq!(report.json()["output"]["tools"], json!([]));
    // The two commands are no tools of their own.
    let list = world.cli(&["tool", "list"]);
    assert!(!list.stdout.contains("skills."), "{list:?}");
    let run = world.cli(&["tool", "run", "skills.run", "--input", "{}"]);
    assert!(run.stderr.contains("not a tool"), "{run:?}");
}

/// Cancelling works as for the tool itself (decision 0017), and the answer names the skill.
#[test]
fn a_run_for_a_skill_is_cancelled_like_any_tool() {
    let world = World::with_test_tool(60);
    let _daemon = Foreground::start(&world.env);
    let its_use = world.start_use("runner");
    let hang = json!({ "mode": "hang" });
    let pids = || {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Ok(text) = std::fs::read_to_string(&world.pids) {
                std::fs::remove_file(&world.pids).unwrap();
                let pids = text.split(' ').map(|pid| pid.parse::<u32>().unwrap());
                return pids.collect::<Vec<_>>();
            }
            assert!(Instant::now() < deadline, "the program never started");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let request = |input: &Value| json!({ "name": "skills", "arguments": call("skills.run", &its_use, "test.tool", input) });

    let mut mcp = RawMcp::start(&world.env, world.project.path());
    mcp.request(1, "tools/call", request(&hang));
    let started = pids();
    mcp.notify("notifications/cancelled", json!({ "requestId": 1 }));
    started.into_iter().for_each(wait_gone);
    mcp.request(
        2,
        "tools/call",
        request(&json!({ "mode": "say", "letters": 1 })),
    );
    let answer = mcp.next();
    assert_eq!(answer["id"], 2, "{answer}");

    // A client that goes away says no more, but its answers still come.
    mcp.request(3, "tools/call", request(&hang));
    let started = pids();
    mcp.close_stdin();
    started.into_iter().for_each(wait_gone);
    let answers = mcp.exited();
    let given = &answers[0]["result"]["structuredContent"];
    assert_eq!(given["errors"][0]["code"], "cancelled", "{given}");
    assert_eq!(given["output"]["skill"]["id"], "runner", "{given}");
    assert!(given["output"].get("result").is_none(), "{given}");

    #[cfg(unix)]
    {
        let project = arg(world.project.path());
        let typed = hang.to_string();
        let args = ["skills", "run", &its_use, "test.tool", "--json"];
        let more = ["--input", &typed, "--project", &project];
        let mut going = world.env.start(&[&args[..], &more].concat());
        let started = pids();
        going.ctrl_c();
        started.into_iter().for_each(wait_gone);
        let run = going.end();
        assert_eq!(run.code, 1, "{run:?}");
        assert_eq!(run.json()["errors"][0]["code"], "cancelled", "{run:?}");
    }
}

/// What an answer says in place of a tool's own: for which skill and tool it was asked, and no more.
fn for_the_runner(its_use: &str) -> Value {
    json!({
        "use": its_use,
        "skill": { "id": "runner", "version": "0.1.0" },
        "tool": { "name": "test.tool", "version": 7, "tested": true },
    })
}

/// A tool that doesn't end in time is answered for at its own limit, and one that doesn't heed a
/// cancel soon after that. Both answers say for which skill and tool it was.
#[test]
fn a_run_for_a_skill_that_hangs_is_given_up_like_any_tool() {
    let deaf = json!({ "mode": "work", "seconds": 20 });
    let late = || {
        let world = World::with_test_tool(1);
        let _daemon = Foreground::start(&world.env);
        let its_use = world.start_use("runner");
        let typed = deaf.to_string();
        let started = Instant::now();
        let args = ["skills", "run", &its_use, "test.tool", "--json", "--input"];
        let run = world.cli(&[&args[..], &[&typed]].concat());
        // Its limit and 5 s, not the 125 s of the command. The rest is for a slow machine.
        assert!(started.elapsed() < Duration::from_secs(15), "{run:?}");
        let answer = run.json();
        let error = &answer["errors"][0];
        assert_eq!(error["code"], "timeout", "{answer}");
        assert_eq!(error["details"]["limit_seconds"], 1, "{answer}");
        let said = error["message"].as_str().unwrap();
        assert!(said.starts_with("test.tool wasn't finished"), "{said}");
        assert_eq!(answer["output"], for_the_runner(&its_use));
        let said = "test.tool is still running after 5 s (it may take up to 1 s)";
        assert!(run.stderr.contains(said), "{run:?}");
    };
    #[cfg(unix)]
    let cancelled = || {
        let world = World::with_test_tool(60);
        let _daemon = Foreground::start(&world.env);
        let its_use = world.start_use("runner");
        let mut going = world.begin(&its_use, 20);
        let started = Instant::now();
        going.ctrl_c();
        let run = going.end();
        assert!(started.elapsed() < Duration::from_secs(15), "{run:?}");
        let answer = run.json();
        assert_eq!(answer["errors"][0]["code"], "cancelled", "{answer}");
        let said = answer["errors"][0]["message"].as_str().unwrap();
        assert!(said.starts_with("test.tool was cancelled, but"), "{said}");
        assert_eq!(answer["output"], for_the_runner(&its_use));
    };
    std::thread::scope(|both| {
        both.spawn(late);
        #[cfg(unix)]
        both.spawn(cancelled);
    });
}

/// Once the tool has ended, its answer is given, also when it can't be noted for the report and is
/// cancelled meanwhile (decision 0017 rule 6).
#[cfg(unix)]
#[test]
fn a_finished_answer_is_never_taken_back() {
    let one = |seconds: u8, cancel_after: u64| {
        let world = World::with_test_tool(60);
        let _daemon = Foreground::start(&world.env);
        let its_use = world.start_use("runner");
        let mut going = world.begin(&its_use, seconds);
        // Another command has the uses, and doesn't let go.
        let lock = (world.project.path()).join(".betterstudio/skill-uses/.lock");
        let lock = std::fs::File::options().write(true).open(lock).unwrap();
        lock.lock().unwrap();
        std::thread::sleep(Duration::from_secs(cancel_after));
        going.ctrl_c();
        going.end().json()
    };
    let (after, before) = std::thread::scope(|both| {
        // Cancelled once it has ended, while the note waits.
        let after = both.spawn(|| one(1, 2));
        // Cancelled while it works, which it doesn't heed. It ends before it is given up, and the note
        // would come after that.
        let before = both.spawn(|| one(4, 0));
        (after.join().unwrap(), before.join().unwrap())
    });
    for answer in [after, before] {
        assert_eq!(answer["status"], "succeeded", "{answer}");
        assert_eq!(answer["output"]["result"]["answer"]["said"], "worked");
        not_noted(&answer);
    }
}

/// Asserts that an answer warns of the report alone, and says nothing that makes an agent run the
/// tool again.
fn not_noted(answer: &Value) {
    let warnings = answer["warnings"].as_array().unwrap();
    let about = |warning: &&Value| {
        warning["message"]
            .as_str()
            .unwrap()
            .contains("skills.report")
    };
    let said: Vec<_> = warnings.iter().filter(about).collect();
    assert_eq!(said.len(), 1, "{answer}");
    let all = answer["warnings"].to_string().to_lowercase();
    for wrong in ["try again", "did nothing", "nothing was"] {
        assert!(!all.contains(wrong), "{all}");
    }
}

/// A project with a model file, and a skill that builds it in Studio and compares it.
fn builder(studio: &MockStudio) -> World {
    let changes = ["model", "studio_memory", "saved_answers", "undo_waypoints"];
    let tools = [("asset.import", 1), ("asset.check", 1)];
    let env = Env::with_scenario(&studio.scenario());
    let world = World::new(env, &tools, &["studio"], &changes);
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/glb/nested_parents.glb"
    );
    std::fs::copy(fixture, world.project.path().join("prop.glb")).unwrap();
    world
}

/// Rik's rule of 2026-12-24: a skill runs a tool that changes the place through a command of its own,
/// with write access.
#[test]
fn a_tool_that_changes_the_place_has_its_own_command() {
    let studio = MockStudio::open();
    let world = builder(&studio);
    let _daemon = Foreground::start(&world.env);
    let its_use = world.start_use("runner");
    let prop = |name: &str| json!({ "file": "prop.glb", "name": name });
    // The person's choice is used for the tool, as when it is run by itself.
    remember(world.project.path(), STUDIO);
    let run = |command: &str, tool: &str, name: &str, more: &[&str]| {
        let typed = prop(name).to_string();
        let args = [
            "skills", command, &its_use, tool, "--json", "--input", &typed,
        ];
        world.cli(&[&args[..], more].concat())
    };

    // Not through the command that only reads.
    let refused = run("run", "asset.import", "One", &[]);
    assert_eq!(refused.code, 2, "{refused:?}");
    let error = &refused.json()["errors"][0];
    assert_eq!(error["details"]["reason"], "other_command", "{error}");
    // Nor with read-only access.
    runtime().block_on(async {
        let mcp = world.env.mcp(world.project.path(), &["--read-only"]).await;
        let import = call("skills.run_change", &its_use, "asset.import", &prop("One"));
        let got = structured(&mcp.call("scene_change", import).await);
        assert_eq!(got["errors"][0]["code"], "permission_denied", "{got}");
        mcp.close().await;
    });
    let planned = run("run-change", "asset.import", "One", &["--dry-run"]).json();
    assert_eq!(
        planned["output"]["result"]["result"], "planned",
        "{planned}"
    );
    assert_eq!(studio.count("import_add"), 0);

    let built = run("run-change", "asset.import", "One", &[]);
    assert_eq!(built.code, 0, "{built:?}");
    let built = built.json();
    assert_eq!(studio.count("import_add"), 1);
    let output = &built["output"];
    assert_eq!(
        output["skill"],
        json!({ "id": "runner", "version": "0.1.0" })
    );
    assert_eq!(output["tool"]["name"], "asset.import");
    assert_eq!(output["result"]["result"], "matches", "{built}");
    // It is one change with evidence, as it is for the tool.
    assert_eq!(built["acknowledgement"], "readback");
    let change = &built["changes"][0];
    assert_eq!(
        (&change["kind"], &change["state"]),
        (&json!("created"), &json!("verified"))
    );
    let id = change["evidence_ids"][0].as_str().unwrap();
    let record = world.cli(&["evidence", "inspect", "--id", id, "--json"]);
    let record = record.json();
    let record = &record["output"]["record"];
    assert_eq!(record["operation"]["name"], "skills.run_change", "{record}");

    let checked = run("run", "asset.check", "One", &[]).json();
    assert_eq!(
        checked["output"]["result"]["answer"]["result"], "matches",
        "{checked}"
    );
}

/// An answer that got lost is asked for again by its key, and a change nobody can tell about is
/// settled as after the tool itself.
#[test]
fn a_change_for_a_skill_is_never_made_twice() {
    let studio = MockStudio::open();
    let world = builder(&studio);
    let _daemon = Foreground::start(&world.env);
    let its_use = world.start_use("runner");
    let mut twice = call(
        "skills.run_change",
        &its_use,
        "asset.import",
        &json!({ "studio_id": STUDIO, "file": "prop.glb", "name": "Two" }),
    );
    twice["idempotency_key"] = json!("k-1");
    runtime().block_on(async {
        let mcp = world.env.mcp(world.project.path(), &[]).await;
        let first = structured(&mcp.call("scene_change", twice.clone()).await);
        assert_eq!(first["status"], "succeeded", "{first}");
        let again = structured(&mcp.call("scene_change", twice).await);
        assert_eq!(first, again);
        mcp.close().await;
    });
    assert_eq!(studio.count("import_add"), 1);

    // Cancelled too late: it goes on to its end and says so.
    studio.then("import_add", 2, Then::Exit);
    let mut mcp = RawMcp::start(&world.env, world.project.path());
    let late = json!({ "studio_id": STUDIO, "file": "prop.glb", "name": "Three" });
    let late = call("skills.run_change", &its_use, "asset.import", &late);
    mcp.request(
        1,
        "tools/call",
        json!({ "name": "scene_change", "arguments": late }),
    );
    let deadline = Instant::now() + TIMEOUT;
    while studio.count("import_add") < 2 {
        assert!(Instant::now() < deadline, "it was never added");
        std::thread::sleep(Duration::from_millis(1));
    }
    mcp.close_stdin();
    let answers = mcp.exited();
    let given = &answers[0]["result"]["structuredContent"];
    assert_eq!(given["changes"][0]["state"], "verified", "{given}");
    assert_eq!(given["output"]["skill"]["id"], "runner", "{given}");
    assert!(
        given["warnings"]
            .to_string()
            .contains("cancel came too late"),
        "{given}"
    );
}

/// A change that can't be noted for the report is still told in full.
#[test]
fn a_change_that_cant_be_noted_keeps_its_answer() {
    let studio = MockStudio::open();
    let world = builder(&studio);
    let _daemon = Foreground::start(&world.env);
    let its_use = world.start_use("runner");
    // Something removes the use's file while the import is on its way.
    let uses = world.project.path().join(".betterstudio/skill-uses");
    let file = uses.join(format!("{its_use}.json"));
    let gone = file.clone();
    studio.before_does("import_add", 1, move || {
        std::fs::remove_file(&gone).unwrap();
    });
    let input = json!({ "studio_id": STUDIO, "file": "prop.glb", "name": "One" }).to_string();
    let args = ["skills", "run-change", &its_use, "asset.import", "--json"];
    let run = world.cli(&[&args[..], &["--input", &input]].concat());
    assert_eq!(run.code, 0, "{run:?}");
    assert!(!file.exists());
    let built = run.json();
    assert_eq!(built["changes"][0]["state"], "verified", "{built}");
    assert_eq!(built["output"]["result"]["result"], "matches", "{built}");
    not_noted(&built);
}
