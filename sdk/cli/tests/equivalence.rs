//! The two front doors give the same results (roadmap 1.5, stage 5.4; decision 0008 rule 14):
//! against one test daemon on the fake Studio MCP server, every operation the MCP server exposes
//! is run through `betterstudio op run --json` and through its MCP tool, and the two result
//! envelopes are compared as JSON after removing only the fields rule 14 names. The project maps
//! one script folder for the fake's sync tool (`FAKE_STUDIO_SYNC`), so `sync.check`,
//! `sync.read_script` and `sync.write_script` v2 (decisions 0009 and 0010) run against real
//! script states. The list of
//! operations to compare is checked against `daemon.operations`, so an operation added to a
//! family without a comparison here fails the test. Roadmap 1.11's cases compare `studio.read`
//! v2 with `since_revision` and `studio.set_properties` v2's per-property decisions and
//! `conflict_scope` (decision 0011).

mod support;

use std::collections::BTreeSet;
use std::path::Path;

use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::store::DATABASE;
use betterstudio_knowledge::testing::World;
use betterstudio_protocol::{OperationDescriptor, OperationResult};
use betterstudio_sdk::frontdoor::{exit, mcp_family};
use serde_json::{Value, json};
use support::*;

/// Removes the fields decision 0008 rule 14 lets differ, and nothing else (shared with the
/// gate suite's F8 in `reconnect.rs`).
fn normalize(operation: &str, envelope: Value) -> Value {
    normalize_envelope(operation, envelope)
}

/// One request, as both front doors take it.
#[derive(Clone)]
struct Case {
    operation: &'static str,
    input: Value,
    dry_run: bool,
    expected_revision: Option<String>,
}

impl Case {
    fn new(operation: &'static str, input: Value) -> Self {
        Self {
            operation,
            input,
            dry_run: false,
            expected_revision: None,
        }
    }
}

/// The daemon's operations, from `op list --json` (`daemon.operations`).
fn operations(env: &Env) -> Vec<OperationDescriptor> {
    let run = env.cli(&["op", "list", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    serde_json::from_value(run.json()["operations"].clone()).unwrap()
}

fn version_of(ops: &[OperationDescriptor], name: &str) -> u32 {
    ops.iter()
        .filter(|d| d.name.as_str() == name)
        .map(|d| d.version.get())
        .max()
        .unwrap_or_else(|| panic!("the daemon offers no {name}"))
}

/// `betterstudio op run` for `case`, `--write` when `write`; returns the printed envelope,
/// checking it is one JSON value and the exit code follows it (rule 6).
fn cli_run(
    env: &Env,
    folder: &Path,
    ops: &[OperationDescriptor],
    case: &Case,
    write: bool,
) -> Value {
    let input = case.input.to_string();
    let version = version_of(ops, case.operation).to_string();
    let folder = arg(folder);
    let mut args = vec![
        "op",
        "run",
        case.operation,
        "--json",
        "--version",
        &version,
        "--input",
        &input,
        "--project",
        &folder,
    ];
    if write {
        args.push("--write");
    }
    if case.dry_run {
        args.push("--dry-run");
    }
    if let Some(revision) = &case.expected_revision {
        args.extend(["--expected-revision", revision]);
    }
    let run = env.cli(&args);
    let envelope: OperationResult = run.envelope();
    assert_eq!(run.code, i32::from(exit::exit_code(&envelope)), "{run:?}");
    run.json()
}

/// The same request through the MCP tool of its family; returns `structuredContent`, checking
/// `isError` is true exactly when the status is `failed`.
async fn mcp_run(mcp: &McpClient, ops: &[OperationDescriptor], case: &Case) -> Value {
    let descriptor = ops
        .iter()
        .find(|d| d.name.as_str() == case.operation)
        .unwrap();
    let tool = mcp_family(descriptor).expect("an exposed operation");
    let mut args = json!({ "operation": case.operation, "input": case.input });
    if case.dry_run {
        args["dry_run"] = json!(true);
    }
    if let Some(revision) = &case.expected_revision {
        args["expected_revision"] = json!(revision);
    }
    let result = mcp.call(tool, args).await;
    let envelope = structured(&result);
    assert_eq!(
        result.is_error,
        Some(envelope["status"] == "failed"),
        "{result:?}"
    );
    envelope
}

/// Both front doors on one project: the CLI and an MCP server.
struct Sides<'a> {
    env: &'a Env,
    mcp: &'a McpClient,
    folder: &'a Path,
    ops: &'a [OperationDescriptor],
}

impl Sides<'_> {
    /// Runs `case` both ways (the CLI with `--write` when `write`) and asserts the envelopes
    /// are equal after [`normalize`]. Returns the MCP side's envelope.
    async fn compare(
        &self,
        case: &Case,
        write: bool,
        label: &str,
        compared: &mut BTreeSet<String>,
    ) -> Value {
        let cli = cli_run(self.env, self.folder, self.ops, case, write);
        let over_mcp = mcp_run(self.mcp, self.ops, case).await;
        assert_eq!(
            normalize(case.operation, cli.clone()),
            normalize(case.operation, over_mcp.clone()),
            "{} ({label}): the CLI's envelope and the MCP tool's differ\nCLI: {cli}\nMCP: {over_mcp}",
            case.operation
        );
        println!(
            "compared {} ({label}): status {}",
            case.operation, over_mcp["status"]
        );
        compared.insert(case.operation.to_string());
        over_mcp
    }
}

fn transparency(t: f64) -> Value {
    json!({ "path": ROUND_TRIP, "properties": { "Transparency": t } })
}

/// A fresh read's revision, through the CLI.
fn current_revision(env: &Env, folder: &Path) -> String {
    let input = json!({ "path": ROUND_TRIP }).to_string();
    let run = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &input,
        "--project",
        &arg(folder),
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    run.json()["output"]["revision"]
        .as_str()
        .unwrap()
        .to_string()
}

const LOGIC: &str = "scripts/ServerScriptService/FixtureDoorLogic.luau";
const LOGIC_SOURCE: &str = "--!strict\nlocal Logic = {}\nLogic.Speed = 1\nreturn Logic\n";

/// Maps `scripts/ServerScriptService` in `folder` for Script Sync, writes the fixture's
/// ModuleScript there, and points the fake's sync tool at it (file in `holder`).
fn map_scripts(env: &mut Env, folder: &Path, holder: &Path) {
    std::fs::create_dir_all(folder.join("scripts/ServerScriptService")).unwrap();
    std::fs::write(folder.join(LOGIC), LOGIC_SOURCE).unwrap();
    std::fs::write(
        folder.join(".betterstudio/sync.json"),
        json!({
            "format_version": 1,
            "tool": "script_sync",
            "folders": [{ "dir": "scripts/ServerScriptService", "studio_path": "ServerScriptService" }]
        })
        .to_string(),
    )
    .unwrap();
    let file = holder.join("fake-sync.json");
    std::fs::write(
        &file,
        json!({
            "project": folder,
            "scripts": [{ "studio_path": "ServerScriptService.FixtureDoorLogic", "file": LOGIC,
                          "class_name": "ModuleScript" }]
        })
        .to_string(),
    )
    .unwrap();
    env.set("FAKE_STUDIO_SYNC", file);
}

/// The script file's revision, from `sync.check` through the CLI.
fn file_revision(env: &Env, folder: &Path) -> String {
    let input = json!({ "paths": [LOGIC] }).to_string();
    let run = env.cli(&[
        "op",
        "run",
        "sync.check",
        "--json",
        "--input",
        &input,
        "--project",
        &arg(folder),
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    run.json()["output"]["files"][0]["revision"]
        .as_str()
        .unwrap()
        .to_string()
}

fn script_write(content: &str, revision: &str) -> Case {
    let mut case = Case::new(
        "sync.write_script",
        json!({ "path": LOGIC, "content": content }),
    );
    case.expected_revision = Some(revision.to_string());
    case
}

/// A script with a mistake by the made-up reference.
const WRONG: &str = "local widget: Widgit = make()\n";

/// The made-up snapshot is from January 2026, not from the pinned commits, and nobody checked it.
/// Every answer must say all three (roadmap 2G, check 6).
fn says_what_is_wrong(snapshot: &Value) {
    for (field, value) in [("up_to_date", false), ("checked", false), ("old", true)] {
        assert_eq!(snapshot[field], value, "{snapshot}");
    }
    let warning = snapshot["warning"].as_str().unwrap();
    for label in ["is out of date", "is unchecked", "is old"] {
        assert!(warning.contains(label), "{warning}");
    }
}

/// Cuts the end off a made-up knowledge snapshot.
fn damage(place: &Place) {
    let mut entries = std::fs::read_dir(place.root()).unwrap();
    let snapshot = entries
        .find_map(|entry| Some(entry.unwrap().path().join(DATABASE)).filter(|db| db.is_file()))
        .unwrap();
    let bytes = std::fs::read(&snapshot).unwrap();
    std::fs::write(&snapshot, &bytes[..bytes.len() - 100]).unwrap();
}

#[test]
fn equivalence_every_exposed_operation_gives_the_same_envelope_both_ways() {
    let mut env = Env::new();
    let project = connected_project();
    let folder = project.path();
    let holder = tempfile::tempdir().unwrap();
    map_scripts(&mut env, folder, holder.path());
    let skills = skills_of_our_own(&mut env);
    a_later_version(&skills, "full-fixture", "1.4.0", "1.5.0");
    let outside = folder_outside_home();
    let knowledge = Place::at(outside.path().join("knowledge")).unwrap();
    env.set("BETTERSTUDIO_KNOWLEDGE_DIR", knowledge.root());
    let daemon = Foreground::start(&env);
    let ops = operations(&env);
    runtime().block_on(async {
        let mcp = env.mcp(folder, &[]).await;
        let sides = Sides {
            env: &env,
            mcp: &mcp,
            folder,
            ops: &ops,
        };
        let mut compared = BTreeSet::new();
        let c = &mut compared;

        // Reads, in an order that leaves the same state for both sides.
        for case in [
            Case::new("daemon.status", json!({})),
            Case::new("project.info", json!({})),
            Case::new("studio.probe", json!({})),
            Case::new("studio.read", json!({ "path": ROUND_TRIP })),
            Case::new("sync.status", json!({})),
            Case::new("sync.check", json!({})),
            Case::new("sync.read_script", json!({ "path": LOGIC })),
        ] {
            let got = sides.compare(&case, false, "read", c).await;
            assert_eq!(got["status"], "succeeded", "{got}");
        }

        // A change, from the same starting value on each side: the CLI sets 0.5 and puts 0
        // back, then MCP does the same.
        let write = Case::new("studio.set_properties", transparency(0.5));
        let cli = cli_run(&env, folder, &ops, &write, true);
        // The revision the CLI's write made, where Transparency was 0.5: older than the current
        // revision once the reset lands, for the property-level cases below.
        let mid = cli["revision_after"].as_str().unwrap().to_string();
        let reset = Case::new("studio.set_properties", transparency(0.0));
        cli_run(&env, folder, &ops, &reset, true);
        let over_mcp = mcp_run(&mcp, &ops, &write).await;
        mcp_run(&mcp, &ops, &reset).await;
        assert_eq!(over_mcp["status"], "succeeded", "{over_mcp}");
        assert_eq!(
            normalize(write.operation, cli),
            normalize(write.operation, over_mcp)
        );
        println!("compared studio.set_properties (change): status \"succeeded\"");
        assert_eq!(env.fake.count("luau set_properties"), 4);

        // A dry run: nothing is sent to Studio on either side.
        let mut dry = Case::new("studio.set_properties", transparency(0.75));
        dry.dry_run = true;
        let got = sides.compare(&dry, true, "dry run", c).await;
        assert_eq!(got["dry_run"], true);
        assert_eq!(
            env.fake.count("luau set_properties"),
            4,
            "a dry run sends nothing"
        );

        // A failure: a stale expected revision, refused before anything is sent.
        let mut stale = Case::new("studio.set_properties", transparency(0.25));
        stale.expected_revision = Some(format!("{}0", current_revision(&env, folder)));
        let got = sides.compare(&stale, true, "stale_revision", c).await;
        assert_eq!(got["errors"][0]["code"], "stale_revision", "{got}");
        assert_eq!(env.fake.count("luau set_properties"), 4, "nothing sent");

        // Roadmap 1.11 (decision 0011; 0008 rule 14): studio.read v2 with since_revision, and
        // studio.set_properties v2's per-property decisions on an older revision (`mid`, where
        // Transparency was 0.5; it is 0 now). Each changes nothing in Studio, so both sides
        // start from the same state and history.
        let mut since = Case::new(
            "studio.read",
            json!({ "path": ROUND_TRIP, "since_revision": mid }),
        );
        let got = sides.compare(&since, false, "since_revision", c).await;
        assert_eq!(got["operation"]["version"], 2, "{got}");
        let listed = &got["output"]["changed_properties"];
        assert_eq!(listed[0]["property"], "Transparency", "{got}");
        assert_eq!(listed[0]["before"], 0.5, "{got}");
        since.input["since_revision"] = json!("studio:0123456789abcdef0123456789abcdef:1");
        let got = sides
            .compare(&since, false, "since_revision_unknown", c)
            .await;
        assert_eq!(got["output"]["since_revision_unknown"], true, "{got}");
        assert!(got["output"].get("changed_properties").is_none(), "{got}");
        // A write to another property on `mid` would be rebased: as a dry run, so neither side
        // moves the revision and both name the same revisions in rebased_from and the warning.
        let mut rebased = Case::new(
            "studio.set_properties",
            json!({ "path": ROUND_TRIP, "properties": {
                "Size": { "type": "Vector3", "x": 4, "y": 1, "z": 2 } } }),
        );
        rebased.dry_run = true;
        rebased.expected_revision = Some(mid.clone());
        let got = sides.compare(&rebased, true, "rebased dry run", c).await;
        assert_eq!(got["status"], "succeeded", "{got}");
        assert_eq!(got["output"]["rebased_from"], mid.as_str(), "{got}");
        assert!(
            got["warnings"][0]["message"]
                .as_str()
                .is_some_and(|m| m.contains("Transparency")),
            "{got}"
        );
        // The same property on `mid`: refused, the report naming it with both values.
        let mut overlap = Case::new("studio.set_properties", transparency(0.25));
        overlap.expected_revision = Some(mid.clone());
        let got = sides.compare(&overlap, true, "properties_changed", c).await;
        let details = &got["errors"][0]["details"];
        assert_eq!(details["cause"], "properties_changed", "{got}");
        assert_eq!(
            details["properties"][0]["property"], "Transparency",
            "{got}"
        );
        // conflict_scope "instance" on `mid`, writing another property: refused as before 1.11,
        // other_changed naming Transparency.
        let mut scoped = rebased.clone();
        scoped.dry_run = false;
        scoped.input["conflict_scope"] = json!("instance");
        scoped.expected_revision = Some(mid.clone());
        let got = sides
            .compare(&scoped, true, "conflict_scope instance", c)
            .await;
        let details = &got["errors"][0]["details"];
        assert_eq!(details["cause"], "revision_mismatch", "{got}");
        assert_eq!(details["other_changed"], json!(["Transparency"]), "{got}");
        assert_eq!(
            env.fake.count("luau set_properties"),
            4,
            "the 1.11 cases sent nothing"
        );

        // sync.write_script (decision 0009 rule 9). A dry run and a stale revision write
        // nothing on either side.
        let luau = env.fake.count("tools/call execute_luau");
        let original = file_revision(&env, folder);
        let edited = format!("{LOGIC_SOURCE}-- edited\n");
        let mut dry = script_write(&edited, &original);
        dry.dry_run = true;
        let got = sides.compare(&dry, true, "dry run", c).await;
        assert_eq!(got["changes"][0]["state"], "planned", "{got}");
        let stale = script_write(&edited, &format!("{original}0"));
        let got = sides.compare(&stale, true, "stale_revision", c).await;
        assert_eq!(got["errors"][0]["code"], "stale_revision", "{got}");
        assert_eq!(
            std::fs::read_to_string(folder.join(LOGIC)).unwrap(),
            LOGIC_SOURCE
        );
        // A real write, from the same starting file and Studio on each side: the CLI writes the
        // edit and puts the original back (waiting for the sync each time), then MCP writes the
        // same edit. Revisions are content hashes, so they match too.
        let write = script_write(&edited, &original);
        let cli = cli_run(&env, folder, &ops, &write, true);
        assert_eq!(cli["changes"][0]["state"], "integrated", "{cli}");
        let back = script_write(LOGIC_SOURCE, &file_revision(&env, folder));
        let reset = cli_run(&env, folder, &ops, &back, true);
        assert_eq!(reset["changes"][0]["state"], "integrated", "{reset}");
        let over_mcp = mcp_run(&mcp, &ops, &write).await;
        assert_eq!(
            normalize(write.operation, cli.clone()),
            normalize(write.operation, over_mcp.clone()),
            "sync.write_script (change): the CLI's envelope and the MCP tool's differ\nCLI: \
             {cli}\nMCP: {over_mcp}"
        );
        assert_eq!(std::fs::read_to_string(folder.join(LOGIC)).unwrap(), edited);
        println!(
            "compared sync.write_script (change): status {}",
            over_mcp["status"]
        );

        // sync.read_script after the write, both ways, then a write with both revisions it
        // gave (sync.write_script v2's expected_studio_revision, decision 0010 rule 8): the
        // CLI writes it and puts the edit back, then MCP writes the same.
        let case = Case::new("sync.read_script", json!({ "path": LOGIC }));
        let both = sides.compare(&case, false, "after a write", c).await;
        assert_eq!(both["output"]["comparison"], "equal", "{both}");
        let studio_revision = both["output"]["studio"]["revision"].as_str().unwrap();
        let mut resolve = script_write(LOGIC_SOURCE, &file_revision(&env, folder));
        resolve.input["expected_studio_revision"] = json!(studio_revision);
        let cli = cli_run(&env, folder, &ops, &resolve, true);
        assert_eq!(cli["changes"][0]["state"], "integrated", "{cli}");
        let back = script_write(&edited, &file_revision(&env, folder));
        let reset = cli_run(&env, folder, &ops, &back, true);
        assert_eq!(reset["changes"][0]["state"], "integrated", "{reset}");
        let over_mcp = mcp_run(&mcp, &ops, &resolve).await;
        assert_eq!(
            normalize(resolve.operation, cli.clone()),
            normalize(resolve.operation, over_mcp.clone()),
            "sync.write_script v2 (expected_studio_revision): the CLI's envelope and the MCP \
             tool's differ\nCLI: {cli}\nMCP: {over_mcp}"
        );
        assert_eq!(over_mcp["operation"]["version"], 2, "{over_mcp}");
        println!(
            "compared sync.write_script v2 with expected_studio_revision: status {}",
            over_mcp["status"]
        );
        assert_eq!(
            env.fake.count("tools/call execute_luau"),
            luau,
            "script writes send no execute_luau"
        );

        // studio.run_tests (decision 0013). The project's script isn't the fixture's, so its
        // tests don't load: a fail, which is a result and not an error on both sides.
        let tests = Case::new("studio.run_tests", json!({}));
        let got = sides.compare(&tests, true, "a failed test", c).await;
        assert_eq!(got["status"], "succeeded", "{got}");
        assert_eq!(got["output"]["outcome"], "fail", "{got}");
        assert_eq!(env.fake.count("play started"), 2);
        assert_eq!(env.fake.count("play stopped"), 2);
        let mut dry = tests.clone();
        dry.dry_run = true;
        let got = sides.compare(&dry, true, "dry run", c).await;
        assert_eq!(got["output"]["outcome"], "not_run", "{got}");
        assert_eq!(env.fake.count("play started"), 2, "a dry run plays nothing");

        // The project's skills (decision 0019). First once, so both sides start from a lock file.
        let install = json!({ "id": "full-fixture", "version": "1.4.0" });
        let install = Case::new("skills.install", install);
        let remove = Case::new("skills.remove", json!({ "id": "full-fixture" }));
        for case in [&install, &remove] {
            cli_run(&env, folder, &ops, case, true);
        }
        let list = Case::new("skills.list", json!({}));
        let inspect = Case::new("skills.inspect", json!({ "id": "full-fixture" }));
        let look = async |label: &str, state: &str, c: &mut BTreeSet<String>| {
            let got = sides.compare(&list, false, label, c).await;
            let both = [&got["output"]["skills"], &got["output"]["available"]];
            let names: Vec<_> = both.map(|l| l.as_array().unwrap().len()).into();
            assert_eq!(names.iter().sum::<usize>(), 2, "{got}");
            let got = sides.compare(&inspect, false, label, c).await;
            assert_eq!(got["output"]["state"], state, "{got}");
        };
        look("not installed", "available", c).await;
        for (case, result) in [(&install, "installed"), (&remove, "removed")] {
            let mut dry = case.clone();
            dry.dry_run = true;
            let got = sides.compare(&dry, true, "dry run", c).await;
            assert_eq!(got["changes"][0]["state"], "planned", "{got}");
            let cli = cli_run(&env, folder, &ops, case, true);
            assert_eq!(cli["changes"][0]["state"], "verified", "{cli}");
            assert_eq!(cli["output"]["result"], result, "{cli}");
            // Back again, so MCP does the same from the same start.
            let back = if result == "installed" {
                &remove
            } else {
                &install
            };
            cli_run(&env, folder, &ops, back, true);
            let over_mcp = mcp_run(&mcp, &ops, case).await;
            assert_eq!(
                normalize(case.operation, cli),
                normalize(case.operation, over_mcp)
            );
            // It needs Blender, which nothing here offers.
            if result == "installed" {
                look("installed", "stopped", c).await;
            }
        }
        let got = sides.compare(&remove, true, "not installed", c).await;
        assert_eq!(got["errors"][0]["code"], "invalid_request", "{got}");

        // An update and the way back, each done by the CLI and then by MCP from the same start.
        cli_run(&env, folder, &ops, &install, true);
        let update = json!({ "skills": [{ "id": "full-fixture" }] });
        let update = Case::new("skills.update", update);
        let rollback = json!({ "ids": ["full-fixture"] });
        let rollback = Case::new("skills.rollback", rollback);
        let got = sides.compare(&rollback, true, "never updated", c).await;
        assert_eq!(got["errors"][0]["code"], "invalid_request", "{got}");
        for (case, back, result) in [
            (&update, &rollback, "updated"),
            (&rollback, &update, "rolled_back"),
        ] {
            let mut dry = case.clone();
            dry.dry_run = true;
            let got = sides.compare(&dry, true, "dry run", c).await;
            assert_eq!(got["changes"][0]["state"], "planned", "{got}");
            let cli = cli_run(&env, folder, &ops, case, true);
            assert_eq!(cli["changes"][0]["state"], "verified", "{cli}");
            assert_eq!(cli["output"]["skills"][0]["result"], result, "{cli}");
            cli_run(&env, folder, &ops, back, true);
            let over_mcp = mcp_run(&mcp, &ops, case).await;
            assert_eq!(
                normalize(case.operation, cli),
                normalize(case.operation, over_mcp)
            );
        }

        // A use of a skill. Its pages go out as text alone, the same text on both sides.
        let small = json!({ "id": "small-fixture", "version": "0.1.0" });
        cli_run(
            &env,
            folder,
            &ops,
            &Case::new("skills.install", small),
            true,
        );
        let start = Case::new("skills.use", json!({ "id": "small-fixture" }));
        let page_of = async |case: &Case| {
            let args = json!({ "operation": case.operation, "input": case.input });
            let result = mcp.call("skills", args).await;
            assert_eq!(result.is_error, Some(false), "{result:?}");
            assert_eq!(result.structured_content, None, "it is sent once");
            assert_eq!(result.content.len(), 1, "{result:?}");
            result.content[0].as_text().unwrap().text.clone()
        };
        let cli = cli_run(&env, folder, &ops, &start, false)["output"].clone();
        let its_use = cli["use"].as_str().unwrap();
        let over_mcp = page_of(&start).await;
        let line = over_mcp.lines().next().unwrap();
        let other = line.rsplit(' ').next().unwrap().trim_end_matches('.');
        assert_ne!(other, its_use);
        assert_eq!(
            over_mcp.replace(other, its_use),
            cli["text"].as_str().unwrap()
        );
        let read = |path: &str| Case::new("skills.read", json!({ "use": its_use, "path": path }));
        let entry = read("SKILL.md");
        let cli = cli_run(&env, folder, &ops, &entry, false)["output"].clone();
        assert_eq!(page_of(&entry).await, cli["text"].as_str().unwrap());
        let got = sides.compare(&read("gone.md"), false, "no part", c).await;
        assert_eq!(got["errors"][0]["code"], "invalid_request", "{got}");
        let gone = Case::new("skills.use", json!({ "id": "nobody" }));
        sides.compare(&gone, false, "no skill", c).await;
        let report = Case::new("skills.report", json!({ "use": its_use }));
        let got = sides.compare(&report, false, "three pages", c).await;
        let pages = got["output"]["pages"].as_array().unwrap();
        assert_eq!(pages.len(), 3, "{got}");
        assert_eq!(pages[1]["tokens"], cli["tokens"]);

        // A tool that the skill didn't declare. Runs that start are in `skill_runs.rs`.
        for (operation, changes) in [("skills.run", false), ("skills.run_change", true)] {
            let input = json!({ "use": its_use, "tool": "mesh.inspect", "input": {} });
            let run = Case::new(operation, input);
            let got = sides.compare(&run, changes, "undeclared", c).await;
            let details = &got["errors"][0]["details"];
            assert_eq!(details["reason"], "undeclared_tool", "{got}");
        }

        // asset.import and asset.check (roadmap 2E): what is answered without Studio.
        let fixture = "/../../fixtures/glb/nested_parents.glb";
        let fixture = env!("CARGO_MANIFEST_DIR").to_string() + fixture;
        std::fs::copy(fixture, folder.join("prop.glb")).unwrap();
        let mut import = Case::new("asset.import", json!({ "file": "prop.glb" }));
        import.dry_run = true;
        let got = sides.compare(&import, true, "dry run", c).await;
        assert_eq!(got["output"]["result"], "planned", "{got}");
        import.input = json!({ "file": "gone.glb" });
        let got = sides.compare(&import, true, "no such file", c).await;
        assert_eq!(got["errors"][0]["code"], "invalid_request", "{got}");
        let check = Case::new("asset.check", json!({ "file": "gone.glb" }));
        let got = sides.compare(&check, false, "no such file", c).await;
        assert_eq!(got["errors"][0]["code"], "invalid_request", "{got}");

        // asset.import_by_hand: refused the same way on both sides, as long as no person said yes.
        let by_hand = Case::new("asset.import_by_hand", json!({ "file": "prop.glb" }));
        let got = sides.compare(&by_hand, false, "no yes", c).await;
        assert_eq!(got["errors"][0]["code"], "approval_required", "{got}");

        // describe_operation against `op describe --json` and `op run daemon.operations`.
        let listing = env.cli(&["op", "run", "daemon.operations", "--json"]);
        assert_eq!(listing.code, 0, "{listing:?}");
        let listed = listing.json()["output"]["operations"].clone();
        for d in ops.iter().filter(|d| mcp_family(d).is_some()) {
            let name = d.name.as_str();
            let version = d.version.get().to_string();
            let run = env.cli(&["op", "describe", name, "--version", &version, "--json"]);
            assert_eq!(run.code, 0, "{run:?}");
            let result = mcp
                .call(
                    "describe_operation",
                    json!({ "operation": name, "version": d.version.get() }),
                )
                .await;
            let got = structured(&result);
            assert_eq!(run.json(), got, "describe {name}");
            let entry = listed
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["name"] == name && e["version"] == d.version.get())
                .unwrap();
            assert_eq!(entry, &got, "daemon.operations' entry for {name}");
            println!("compared describe_operation {name} with op describe and daemon.operations");
        }
        // Roadmap 1.8 (decision 0012 rule 14): evidence.list and evidence.inspect, both ways.
        // The writes above left records; each side reads the same store, and `checked_at` is
        // the one field that differs.
        let listed = sides
            .compare(
                &Case::new("evidence.list", json!({})),
                false,
                "list",
                &mut compared,
            )
            .await;
        let entries = listed["output"]["entries"].as_array().unwrap();
        assert!(!entries.is_empty(), "{listed}");
        sides
            .compare(
                &Case::new("evidence.list", json!({ "result": "pass", "limit": 1 })),
                false,
                "list filtered",
                &mut compared,
            )
            .await;
        // The newest record is stale or current, never changing between the two looks.
        let id = entries[0]["record"]["id"].as_str().unwrap();
        let got = sides
            .compare(
                &Case::new("evidence.inspect", json!({ "id": id })),
                false,
                "inspect",
                &mut compared,
            )
            .await;
        assert_eq!(got["status"], "succeeded", "{got}");
        let unknown = json!({ "id": "ev-0123456789abcdef0123456789abcdef" });
        let got = sides
            .compare(
                &Case::new("evidence.inspect", unknown),
                false,
                "unknown id",
                &mut compared,
            )
            .await;
        assert_eq!(got["errors"][0]["code"], "invalid_request", "{got}");

        // A tool, refused before it needs what this computer may not have. What a run gives is
        // compared in `tests/tools.rs`.
        let outside = Case::new("mesh.inspect", json!({ "file": "../a.blend" }));
        let got = sides
            .compare(&outside, false, "outside the project", &mut compared)
            .await;
        assert_eq!(got["errors"][0]["code"], "path_outside_project", "{got}");

        // Names in the knowledge snapshot (roadmap 2D, check 11): with none, with a made-up one and
        // with that one damaged. `knowledge lookup`, which needs no daemon, gives the same output.
        let lookup = |names: &[&str]| Case::new("knowledge.lookup", json!({ "names": names }));
        let widget = lookup(&["Widget"]);
        let c = &mut compared;
        let got = sides.compare(&widget, false, "no snapshot", c).await;
        assert_eq!(got["errors"][0]["code"], "capability_unavailable", "{got}");
        assert_eq!(
            got["errors"][0]["details"]["reason"], "no_snapshot",
            "{got}"
        );
        let said = got["errors"][0]["message"].as_str().unwrap();
        assert!(said.contains("betterstudio knowledge fetch"), "{said}");
        let check = |input| Case::new("knowledge.check", input);
        let case = check(json!({ "text": WRONG }));
        let got = sides.compare(&case, false, "no snapshot", c).await;
        assert_eq!(
            got["errors"][0]["details"]["reason"], "no_snapshot",
            "{got}"
        );
        World::new().fetch(&knowledge).unwrap();
        for (names, status) in [
            (&["Widget"][..], "found"),
            (&["Widget:Assemble", "Finish", "Widget.Speed"], "found"),
            (&["Finish.Speed"], "misplaced"),
            (&["Widget.Glossy"], "cant_tell"),
            (&["Widget.Asemble"], "not_in_reference"),
            (&["what is a widget"], "not_a_name"),
        ] {
            let got = sides.compare(&lookup(names), false, status, c).await;
            assert_eq!(got["output"]["answers"][0]["status"], status, "{got}");
            says_what_is_wrong(&got["output"]["snapshot"]);
            assert_eq!(got["output"]["snapshot"]["studio_build"], "0.1.2.3");
            let mut args = vec!["knowledge", "lookup", "--json"];
            args.extend(names);
            let run = env.cli(&args);
            assert_eq!(run.code, 0, "{run:?}");
            assert_eq!(run.json(), got["output"], "{names:?}");
        }
        let got = sides.compare(&lookup(&[]), false, "no names", c).await;
        assert_eq!(got["errors"][0]["code"], "invalid_request", "{got}");
        // Plain questions and pages, the same way (check 11).
        let whirring = "docs:content/en-us/whirring.md";
        let ask = |question: &str| Case::new("knowledge.search", json!({ "question": question }));
        for (case, args, status) in [
            (
                ask("Whirring: when do widgets whir?"),
                ["search", "Whirring: when do widgets whir?"],
                json!("found"),
            ),
            (
                // One of our own findings.
                ask("Does the Studio MCP server's inspect_instance need a datamodel_type?"),
                [
                    "search",
                    "Does the Studio MCP server's inspect_instance need a datamodel_type?",
                ],
                json!("found"),
            ),
            (
                ask("How do I bake bread?"),
                ["search", "How do I bake bread?"],
                json!("nothing_found"),
            ),
            (
                Case::new("knowledge.read", json!({ "page": whirring })),
                ["read", whirring],
                json!(null),
            ),
        ] {
            let got = sides.compare(&case, false, args[1], c).await;
            assert_eq!(got["status"], "succeeded", "{got}");
            assert_eq!(got["output"]["status"], status, "{got}");
            says_what_is_wrong(&got["output"]["snapshot"]);
            let run = env.cli(&["knowledge", args[0], "--json", args[1]]);
            assert_eq!(run.code, 0, "{run:?}");
            assert_eq!(run.json(), got["output"], "{args:?}");
        }
        for wrong in [
            ask(" "),
            Case::new("knowledge.read", json!({ "page": "nowhere" })),
        ] {
            let got = sides.compare(&wrong, false, "a wrong request", c).await;
            assert_eq!(got["errors"][0]["code"], "invalid_request", "{got}");
        }
        // One script, by its file and as text (roadmap 2F, check 10).
        std::fs::write(folder.join("wrong.luau"), WRONG).unwrap();
        for input in [
            json!({ "path": "wrong.luau" }),
            json!({ "text": WRONG, "kind": "module" }),
        ] {
            let got = sides.compare(&check(input), false, "a script", c).await;
            assert_eq!(got["status"], "succeeded", "{got}");
            says_what_is_wrong(&got["output"]["snapshot"]);
            assert_eq!(got["output"]["snapshot"]["studio_build"], "0.1.2.3");
            assert_eq!(got["output"]["findings"][0]["reason"], "made_up", "{got}");
            let file = folder.join("wrong.luau");
            let run = env.cli(&["knowledge", "check", "--json", file.to_str().unwrap()]);
            assert_eq!(run.code, 0, "{run:?}");
            assert_eq!(run.json(), got["output"]);
        }
        // What kind of script it is comes from its name, or from whoever asks (check 5).
        let sets = "local widget: Widget = ...\nwidget.Blueprint = 1\n";
        std::fs::write(folder.join("sets.server.luau"), sets).unwrap();
        for (input, more, kind, reason) in [
            (
                json!({ "path": "sets.server.luau" }),
                &[][..],
                "server",
                "not_for_scripts",
            ),
            (
                json!({ "path": "sets.server.luau", "kind": "plugin" }),
                &["--kind", "plugin"],
                "plugin",
                "maybe_not_allowed",
            ),
            (
                json!({ "text": sets, "kind": "client" }),
                &["--kind", "client"],
                "client",
                "not_for_scripts",
            ),
        ] {
            let got = sides.compare(&check(input), false, "its kind", c).await;
            assert_eq!(got["output"]["kind"], kind, "{got}");
            assert_eq!(got["output"]["findings"][0]["reason"], reason, "{got}");
            let file = folder.join("sets.server.luau");
            let args = ["knowledge", "check", "--json", file.to_str().unwrap()];
            let run = env.cli(&[&args[..], more].concat());
            assert_eq!(run.json(), got["output"]);
        }
        // A link is asked for by its own name.
        #[cfg(unix)]
        {
            let link = folder.join("link.client.luau");
            std::os::unix::fs::symlink(folder.join("sets.server.luau"), &link).unwrap();
            let input = json!({ "path": "link.client.luau" });
            let got = sides.compare(&check(input), false, "a link", c).await;
            assert_eq!(got["output"]["kind"], "client", "{got}");
            let run = env.cli(&["knowledge", "check", "--json", link.to_str().unwrap()]);
            assert_eq!(run.json(), got["output"]);
        }
        for (input, code) in [
            (json!({}), "invalid_request"),
            (json!({ "text": WRONG, "kind": "robot" }), "invalid_request"),
            (
                json!({ "path": "wrong.luau", "text": WRONG }),
                "invalid_request",
            ),
            (json!({ "path": "nowhere.luau" }), "invalid_request"),
            (json!({ "path": "../wrong.luau" }), "path_outside_project"),
            (json!({ "text": WRONG, "from": 99 }), "invalid_request"),
        ] {
            let got = sides
                .compare(&check(input), false, "a script it can't check", c)
                .await;
            assert_eq!(got["errors"][0]["code"], code, "{got}");
        }
        damage(&knowledge);
        let case = check(json!({ "text": WRONG }));
        let got = sides.compare(&case, false, "damaged", c).await;
        assert_eq!(
            got["errors"][0]["details"]["reason"], "damaged_snapshot",
            "{got}"
        );
        let got = sides.compare(&ask("a widget"), false, "damaged", c).await;
        assert_eq!(
            got["errors"][0]["details"]["reason"], "damaged_snapshot",
            "{got}"
        );
        let got = sides.compare(&widget, false, "damaged", c).await;
        assert_eq!(
            got["errors"][0]["details"]["reason"], "damaged_snapshot",
            "{got}"
        );
        // The command refuses in the operation's own words, and neither names a folder.
        let run = env.cli(&["knowledge", "lookup", "--json", "Widget"]);
        assert_eq!(run.code, 7, "{run:?}");
        let error = &run.json()["error"];
        for field in ["code", "message", "details"] {
            assert_eq!(error[field], got["errors"][0][field], "{error}");
        }
        let said = error["message"].as_str().unwrap();
        assert!(!said.contains(['/', '\\']), "{said}");
        // A tool, refused before it needs Studio. What a run gives is compared in `tests/tools.rs`.
        let nowhere = json!({ "position": [1, 2, 3], "look_at": [1, 2, 3] });
        let input = json!({ "studio_id": "<studio-id-1>", "camera": nowhere });
        let got = sides
            .compare(
                &Case::new("studio.capture", input),
                false,
                "a camera that looks at itself",
                &mut compared,
            )
            .await;
        assert_eq!(
            got["errors"][0]["details"]["field"], "camera.look_at",
            "{got}"
        );

        let input = json!({ "studio_id": "<studio-id-1>", "path": "" });
        let case = Case::new("rig.inspect", input);
        let got = sides
            .compare(&case, false, "a rig without a path", &mut compared)
            .await;
        assert_eq!(got["errors"][0]["details"]["field"], "path", "{got}");

        compared.insert("daemon.operations".to_string());
        compared.insert("studio.set_properties".to_string());

        // Every operation the MCP server exposes was compared.
        let exposed: BTreeSet<String> = ops
            .iter()
            .filter(|d| mcp_family(d).is_some())
            .map(|d| d.name.as_str().to_string())
            .collect();
        let missing: Vec<&String> = exposed.difference(&compared).collect();
        assert!(missing.is_empty(), "not compared: {missing:?}");
        let tools: BTreeSet<String> = mcp
            .tools()
            .await
            .iter()
            .filter(|t| t.name != "describe_operation")
            .flat_map(|t| {
                t.input_schema["properties"]["operation"]["enum"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap().to_string())
                    .collect::<Vec<_>>()
            })
            .chain(["daemon.operations".to_string()])
            .collect();
        assert_eq!(tools, exposed, "the tools expose exactly these operations");
        mcp.close().await;
    });
    daemon.stop();
}

#[test]
fn equivalence_a_refusal_from_a_read_only_session_is_the_same_both_ways() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let folder = project.path();
    let ops = operations(&env);
    runtime().block_on(async {
        let mcp = env.mcp(folder, &["--read-only"]).await;
        let sides = Sides {
            env: &env,
            mcp: &mcp,
            folder,
            ops: &ops,
        };
        let mut compared = BTreeSet::new();
        let read = Case::new("studio.read", json!({ "path": ROUND_TRIP }));
        sides.compare(&read, false, "read", &mut compared).await;
        // The CLI without --write opens a read_only session, like `mcp --read-only`.
        let write = Case::new("studio.set_properties", transparency(0.5));
        let got = sides
            .compare(&write, false, "permission_denied", &mut compared)
            .await;
        assert_eq!(got["errors"][0]["code"], "permission_denied", "{got}");
        assert_eq!(env.fake.count("luau set_properties"), 0);
        mcp.close().await;
    });
    daemon.stop();
}
