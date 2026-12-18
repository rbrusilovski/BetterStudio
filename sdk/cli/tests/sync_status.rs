//! `betterstudio sync status` (roadmap 1.4, stage 4.3; decision 0008 rule 10; its scripts
//! section from decision 0009 rule 11), `betterstudio sync map` (decision 0009 rule 13), and
//! roadmap 1.4's end-to-end walk through spec §13.2's onboarding order.

mod support;

use std::path::Path;

use betterstudio_protocol::{AccessLevel, ChangeState, Status};
use serde_json::{Value, json};
use support::*;

#[test]
fn sync_status_with_no_daemon_exits_3_and_starts_nothing() {
    let env = Env::new();
    let project = connected_project();
    let run = env.cli(&[
        "sync",
        "status",
        "--json",
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 3, "{run:?}");
    assert_eq!(run.json()["error"]["code"], "not_connected");
    let run = env.cli(&["sync", "status", "--project", &arg(project.path())]);
    assert_eq!(run.code, 3, "{run:?}");
    assert!(!env.answers());
    assert!(!env.log_file().exists());
}

#[test]
fn sync_status_on_a_fresh_daemon_lists_nothing_and_scripts_not_available() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let run = env.cli(&[
        "sync",
        "status",
        "--json",
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    let result = run.envelope();
    assert_eq!(result.status, Status::Succeeded);
    let output = result.output.unwrap();
    assert_eq!(
        output["studio_id"], STUDIO,
        "the remembered Studio was passed"
    );
    assert_eq!(output["instances"], json!([]));
    assert_eq!(output["scripts"]["state"], "not_available");
    let run = env.cli(&["sync", "status", "--project", &arg(project.path())]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(
        run.stdout
            .contains("Script sync: not available (no_sync_tool)"),
        "{run:?}"
    );
    assert!(run.stdout.contains("none yet"), "{run:?}");
    assert!(
        !run.stdout.contains("synced") && !run.stdout.contains("verified"),
        "{run:?}"
    );
    assert!(
        env.fake.lines().is_empty(),
        "sync status never starts Studio's server"
    );
    daemon.stop();
}

#[test]
fn sync_status_after_a_read_and_a_write_lists_the_writes_revision() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let read = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &json!({ "path": ROUND_TRIP }).to_string(),
        "--project",
        &p,
    ]);
    assert_eq!(read.code, 0, "{read:?}");
    let input = json!({ "path": ROUND_TRIP, "properties": { "Transparency": 0.5 } }).to_string();
    let write = env.cli(&[
        "op",
        "run",
        "studio.set_properties",
        "--write",
        "--json",
        "--input",
        &input,
        "--project",
        &p,
    ]);
    assert_eq!(write.code, 0, "{write:?}");
    let after = write.envelope().revision_after.expect("a new revision");

    let calls = env.fake.lines();
    let run = env.cli(&["sync", "status", "--json", "--project", &p]);
    assert_eq!(run.code, 0, "{run:?}");
    let output = run.envelope().output.unwrap();
    let instances = output["instances"].as_array().unwrap();
    assert_eq!(instances.len(), 1, "{output:#}");
    assert_eq!(instances[0]["path"], ROUND_TRIP);
    assert_eq!(instances[0]["revision"], json!(after.as_str()));
    let run = env.cli(&["sync", "status", "--project", &p]);
    assert!(run.stdout.contains(ROUND_TRIP), "{run:?}");
    assert!(run.stdout.contains(after.as_str()), "{run:?}");
    assert!(
        !run.stdout.contains("synced") && !run.stdout.contains("verified"),
        "{run:?}"
    );
    assert_eq!(
        env.fake.lines(),
        calls,
        "sync status made no call to Studio"
    );
    daemon.stop();
}

/// A write whose server dies after it was sent and before Studio applied it, through the CLI:
/// the recovery reads RoundTrip back twice, finds it at its baseline both times, and leaves the
/// change unknown (decision 0010 rules 12 and 13): exit 4. Returns the fake's log lines after it.
fn cut_off_write(env: &Env, p: &str) -> Vec<String> {
    let read = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &json!({ "path": ROUND_TRIP }).to_string(),
        "--project",
        p,
    ]);
    assert_eq!(read.code, 0, "{read:?}");
    let input = json!({ "path": ROUND_TRIP, "properties": { "Transparency": 0.5 } }).to_string();
    let write = env.cli(&[
        "op",
        "run",
        "studio.set_properties",
        "--write",
        "--json",
        "--input",
        &input,
        "--project",
        p,
    ]);
    assert_eq!(write.code, 4, "{write:?}");
    let result = write.envelope();
    assert_eq!(result.changes[0].state, ChangeState::Unknown, "{write:?}");
    assert_eq!(env.fake.count("luau set_properties"), 1, "sent once");
    env.fake.lines()
}

/// Decision 0010 rule 21: `sync status` lists the instance in doubt (with the read that settles
/// it) and the lost write (with what to do), in JSON and in text, without calling Studio, and
/// shows neither as synced or verified.
#[test]
fn sync_status_shows_in_doubt_and_lost_in_json_and_text_without_calling_studio() {
    // In doubt: Studio comes back with the same studio_id, but the write is at its baseline.
    let holder = tempfile::tempdir().unwrap();
    let mut env = Env::with_scenario("write_dies_before_apply");
    env.set("BETTERSTUDIO_FAKE_STATE", holder.path().join("world.json"));
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let calls = cut_off_write(&env, &p);
    let run = env.cli(&["sync", "status", "--json", "--project", &p]);
    assert_eq!(run.code, 0, "{run:?}");
    let output = run.envelope().output.unwrap();
    let in_doubt = output["in_doubt"].as_array().unwrap();
    assert_eq!(in_doubt.len(), 1, "{output:#}");
    assert_eq!(in_doubt[0]["studio_id"], STUDIO);
    assert_eq!(in_doubt[0]["path"], ROUND_TRIP);
    assert_eq!(in_doubt[0]["properties"], json!(["Transparency"]));
    assert_eq!(in_doubt[0]["resource"]["kind"], "studio_instance");
    assert!(in_doubt[0]["unique_id"].is_string(), "{output:#}");
    assert!(in_doubt[0]["revision"].is_string(), "{output:#}");
    assert!(in_doubt[0]["since"].is_string(), "{output:#}");
    assert!(in_doubt[0]["error"]["code"].is_string(), "{output:#}");
    assert_eq!(output["lost"], json!([]));
    assert_eq!(output["daemon_run"].as_str().unwrap().len(), 32);
    assert!(output["daemon_started"].is_string(), "{output:#}");
    let text = env.cli(&["sync", "status", "--project", &p]);
    assert_eq!(text.code, 0, "{text:?}");
    assert!(text.stdout.contains("this daemon run only"), "{text:?}");
    assert!(text.stdout.contains("In doubt"), "{text:?}");
    assert!(
        text.stdout
            .contains("settle it: betterstudio op run studio.read --input"),
        "{text:?}"
    );
    assert!(
        !text.stdout.contains("synced") && !text.stdout.contains("verified"),
        "{text:?}"
    );
    assert_eq!(
        env.fake.lines(),
        calls,
        "sync status made no call to Studio"
    );
    daemon.stop();

    // Lost: Studio comes back as a new studio_id (the place was reopened), so the write's Studio
    // is gone with its outcome unknown.
    let holder = tempfile::tempdir().unwrap();
    let mut env = Env::with_scenario("write_dies_before_apply,restart_new_id");
    env.set("BETTERSTUDIO_FAKE_STATE", holder.path().join("world.json"));
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let calls = cut_off_write(&env, &p);
    let run = env.cli(&["sync", "status", "--json", "--project", &p]);
    assert_eq!(run.code, 0, "{run:?}");
    let output = run.envelope().output.unwrap();
    assert_eq!(output["in_doubt"], json!([]), "{output:#}");
    assert_eq!(
        output["instances"],
        json!([]),
        "the gone Studio's baselines are dropped"
    );
    let lost = output["lost"].as_array().unwrap();
    assert_eq!(lost.len(), 1, "{output:#}");
    assert_eq!(lost[0]["studio_id"], STUDIO);
    assert_eq!(lost[0]["path"], ROUND_TRIP);
    assert_eq!(lost[0]["properties"], json!(["Transparency"]));
    assert_eq!(lost[0]["reason"], "studio_gone");
    assert!(lost[0]["since"].is_string(), "{output:#}");
    let text = env.cli(&["sync", "status", "--project", &p]);
    assert!(text.stdout.contains("Lost ("), "{text:?}");
    assert!(text.stdout.contains("check the place by hand"), "{text:?}");
    assert!(text.stdout.contains("studio_gone"), "{text:?}");
    assert!(
        !text.stdout.contains("synced") && !text.stdout.contains("verified"),
        "{text:?}"
    );
    assert_eq!(
        env.fake.lines(),
        calls,
        "sync status made no call to Studio"
    );
    daemon.stop();
}

#[test]
fn sync_status_without_a_chosen_studio_lists_every_studio() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = project(betterstudio_protocol::AccessLevel::ReadWrite);
    let run = env.cli(&["sync", "status", "--project", &arg(project.path())]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("none chosen"), "{run:?}");
    daemon.stop();
}

/// Spec §13.2's order on a fresh folder: doctor (daemon not running, not initialised) →
/// connect --init --studio → doctor (all ready) → a read and a write → sync status.
#[test]
fn onboarding_end_to_end() {
    let env = Env::new();
    let _guard = Started::new(&env);
    let folder = tempfile::tempdir().unwrap();
    let p = arg(folder.path());

    let run = env.cli(&["doctor", "--json", "--project", &p]);
    assert_eq!(run.code, 8, "{run:?}");
    let report = run.json();
    let state = |name: &str| {
        report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap()["state"]
            .clone()
    };
    assert_eq!(state("daemon"), "not_ready");
    assert_eq!(state("project"), "failed");
    assert!(listing(folder.path()).is_empty());
    assert!(!env.answers());

    let run = env.cli(&[
        "connect",
        "--init",
        "--studio",
        STUDIO,
        "--json",
        "--project",
        &p,
    ]);
    assert_eq!(run.code, 0, "{run:?}");

    let run = env.cli(&["doctor", "--json", "--project", &p]);
    assert_eq!(run.code, 0, "{run:?}");

    let read = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &json!({ "path": ROUND_TRIP }).to_string(),
        "--project",
        &p,
    ]);
    assert_eq!(read.code, 0, "{read:?}");
    let revision = read.envelope().output.unwrap()["revision"]
        .as_str()
        .unwrap()
        .to_string();
    let input = json!({ "path": ROUND_TRIP, "properties": { "Transparency": 0.25 } }).to_string();
    let write = env.cli(&[
        "op",
        "run",
        "studio.set_properties",
        "--write",
        "--json",
        "--input",
        &input,
        "--expected-revision",
        &revision,
        "--project",
        &p,
    ]);
    assert_eq!(write.code, 0, "{write:?}");
    let written = write.envelope();
    assert_eq!(written.changes[0].state, ChangeState::Verified);
    let after = written.revision_after.unwrap();

    let run = env.cli(&["sync", "status", "--json", "--project", &p]);
    assert_eq!(run.code, 0, "{run:?}");
    let output = run.envelope().output.unwrap();
    assert_eq!(output["instances"][0]["path"], ROUND_TRIP);
    assert_eq!(output["instances"][0]["revision"], json!(after.as_str()));

    env.stop_and_check();
}

// ---------------------------------------------------------------------------------------------
// sync map (decision 0009 rule 13) and the scripts section of sync status (rule 11)
// ---------------------------------------------------------------------------------------------

const MAPPED_DIR: &str = "scripts/ServerScriptService";
const LOGIC: &str = "scripts/ServerScriptService/FixtureDoorLogic.luau";

fn sync_json(folder: &Path) -> Option<Value> {
    let path = folder.join(".betterstudio/sync.json");
    path.exists()
        .then(|| serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap())
}

fn map(env: &Env, folder: &Path, extra: &[&str]) -> Run {
    let p = arg(folder);
    let mut args = vec!["sync", "map"];
    args.extend_from_slice(extra);
    args.extend_from_slice(&["--project", &p]);
    env.cli(&args)
}

#[test]
fn sync_map_without_yes_and_no_terminal_exits_2_and_writes_nothing() {
    let env = Env::new();
    let project = project(AccessLevel::ReadWrite);
    std::fs::create_dir_all(project.path().join(MAPPED_DIR)).unwrap();
    let before = listing(project.path());
    for extra in [
        &[MAPPED_DIR, "ServerScriptService"][..],
        &[MAPPED_DIR, "ServerScriptService", "--json"][..],
    ] {
        let run = map(&env, project.path(), extra);
        assert_eq!(run.code, 2, "{run:?}");
        assert_eq!(listing(project.path()), before, "nothing was written");
    }
    let run = map(
        &env,
        project.path(),
        &[MAPPED_DIR, "ServerScriptService", "--json"],
    );
    assert_eq!(run.json()["error"]["code"], "invalid_request");
    assert!(
        run.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--yes"),
        "{run:?}"
    );
    assert!(!env.answers(), "sync map never starts the daemon");
}

#[test]
fn sync_map_with_yes_writes_exactly_the_mapping() {
    let env = Env::new();
    let project = project(AccessLevel::ReadWrite);
    std::fs::create_dir_all(project.path().join(MAPPED_DIR)).unwrap();
    let run = map(
        &env,
        project.path(),
        &[MAPPED_DIR, "ServerScriptService", "--yes", "--json"],
    );
    assert_eq!(run.code, 0, "{run:?}");
    let report = run.json();
    assert_eq!(report["file"], ".betterstudio/sync.json");
    assert_eq!(report["replaced"], false);
    assert_eq!(report["warnings"], json!([]));
    let expected = json!({
        "tool": "script_sync",
        "format_version": 1,
        "folders": [{ "dir": MAPPED_DIR, "studio_path": "ServerScriptService" }]
    });
    assert_eq!(report["mapping"], expected);
    assert_eq!(sync_json(project.path()), Some(expected));
    // Only sync.json was added.
    let files: Vec<String> = listing(project.path())
        .into_iter()
        .filter(|f| f.starts_with(".betterstudio/"))
        .collect();
    assert!(files.contains(&".betterstudio/sync.json".to_string()));
    assert!(!files.iter().any(|f| f.ends_with(".tmp")), "{files:?}");
    assert!(!env.answers(), "sync map never starts the daemon");

    // Human text says what it wrote.
    let run = map(
        &env,
        project.path(),
        &[MAPPED_DIR, "ServerScriptService", "--yes"],
    );
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("replaced the entry"), "{run:?}");
}

#[test]
fn sync_map_merges_replaces_and_refuses_overlaps() {
    let env = Env::new();
    let project = project(AccessLevel::ReadWrite);
    let folder = project.path();
    for dir in [MAPPED_DIR, "scripts/ReplicatedStorage"] {
        std::fs::create_dir_all(folder.join(dir)).unwrap();
    }
    let ok = |extra: &[&str]| {
        let mut args = extra.to_vec();
        args.extend_from_slice(&["--yes", "--json"]);
        let run = map(&env, folder, &args);
        assert_eq!(run.code, 0, "{run:?}");
        run.json()
    };
    ok(&[MAPPED_DIR, "ServerScriptService"]);
    ok(&["scripts/ReplicatedStorage", "ReplicatedStorage"]);
    // The same dir again replaces its entry and keeps the other.
    let report = ok(&[MAPPED_DIR, "ServerScriptService.Server"]);
    assert_eq!(report["replaced"], true);
    assert_eq!(
        sync_json(folder).unwrap()["folders"],
        json!([
            { "dir": MAPPED_DIR, "studio_path": "ServerScriptService.Server" },
            { "dir": "scripts/ReplicatedStorage", "studio_path": "ReplicatedStorage" },
        ])
    );
    let before = sync_json(folder);
    // An overlapping folder, and a Studio path already mapped, are refused: compared without
    // case, as Studio and the loader compare them (PR 16 review, should-fix 2), so sync map
    // never writes a mapping the loader would refuse.
    for extra in [
        &["scripts", "Workspace"][..],
        &["scripts/ServerScriptService/Inner", "Workspace.Inner"][..],
        &["scripts/Other", "ReplicatedStorage"][..],
        &["scripts/Other", "replicatedstorage"][..],
    ] {
        let mut args = extra.to_vec();
        args.extend_from_slice(&["--yes", "--json"]);
        let run = map(&env, folder, &args);
        assert_eq!(run.code, 2, "{extra:?}: {run:?}");
        assert_eq!(sync_json(folder), before, "{extra:?}");
        // It says how to move a mapping, since the same dir is the only thing it replaces.
        let message = run.json()["error"]["message"].as_str().unwrap().to_string();
        assert!(
            message.contains("delete .betterstudio/sync.json"),
            "{message}"
        );
    }
}

// PR 16 review, should-fix 2: sync map checks the merged mapping with the loader's own rules.
#[test]
fn sync_map_refuses_a_studio_path_differing_only_in_case() {
    let env = Env::new();
    let project = project(AccessLevel::ReadWrite);
    let folder = project.path();
    for dir in [MAPPED_DIR, "scripts/Other"] {
        std::fs::create_dir_all(folder.join(dir)).unwrap();
    }
    let run = map(
        &env,
        folder,
        &[MAPPED_DIR, "ServerScriptService", "--yes", "--json"],
    );
    assert_eq!(run.code, 0, "{run:?}");
    let before = sync_json(folder);
    let run = map(
        &env,
        folder,
        &["scripts/Other", "serverscriptservice", "--yes", "--json"],
    );
    assert_eq!(run.code, 2, "{run:?}");
    assert_eq!(run.json()["error"]["code"], "invalid_request");
    let message = run.json()["error"]["message"].as_str().unwrap().to_string();
    assert!(message.contains(MAPPED_DIR), "{message}");
    assert!(message.contains("without case"), "{message}");
    assert!(message.contains("nothing was written"), "{message}");
    assert_eq!(sync_json(folder), before, "nothing was written");

    // A file that already breaks a rule is refused as a whole, with how to fix it.
    std::fs::write(
        folder.join(".betterstudio/sync.json"),
        json!({
            "format_version": 1,
            "tool": "script_sync",
            "folders": [
                { "dir": MAPPED_DIR, "studio_path": "ServerScriptService" },
                { "dir": "scripts/Other", "studio_path": "SERVERSCRIPTSERVICE" },
            ]
        })
        .to_string(),
    )
    .unwrap();
    let before = sync_json(folder);
    std::fs::create_dir_all(folder.join("scripts/ReplicatedStorage")).unwrap();
    let run = map(
        &env,
        folder,
        &[
            "scripts/ReplicatedStorage",
            "ReplicatedStorage",
            "--yes",
            "--json",
        ],
    );
    assert_eq!(run.code, 2, "{run:?}");
    let message = run.json()["error"]["message"].as_str().unwrap().to_string();
    assert!(message.contains("already breaks"), "{message}");
    assert!(message.contains("fix or remove it"), "{message}");
    assert_eq!(sync_json(folder), before, "nothing was written");
}

// PR 16 re-review nit: an existing entry is checked in the resolved form the loader uses, so a
// hand-edited spelling of the same folder (`scripts/Other/../ServerScriptService`) is caught as
// an overlap instead of being written for the loader to refuse.
#[test]
fn sync_map_checks_existing_entries_in_their_resolved_form() {
    let env = Env::new();
    let project = project(AccessLevel::ReadWrite);
    let folder = project.path();
    for dir in [MAPPED_DIR, "scripts/Other"] {
        std::fs::create_dir_all(folder.join(dir)).unwrap();
    }
    std::fs::write(
        folder.join(".betterstudio/sync.json"),
        json!({
            "format_version": 1,
            "tool": "script_sync",
            "folders": [
                { "dir": "scripts/Other/../ServerScriptService", "studio_path": "ServerScriptService" },
            ]
        })
        .to_string(),
    )
    .unwrap();
    let before = sync_json(folder);
    let run = map(&env, folder, &[MAPPED_DIR, "Workspace", "--yes", "--json"]);
    assert_eq!(run.code, 2, "{run:?}");
    assert_eq!(run.json()["error"]["code"], "invalid_request");
    let message = run.json()["error"]["message"].as_str().unwrap().to_string();
    assert!(
        message.contains("overlaps scripts/Other/../ServerScriptService"),
        "{message}"
    );
    assert!(message.contains("nothing was written"), "{message}");
    assert_eq!(sync_json(folder), before, "nothing was written");

    // A folder that only looks alike as written is still fine.
    let run = map(
        &env,
        folder,
        &["scripts/Other", "ReplicatedStorage", "--yes", "--json"],
    );
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(
        sync_json(folder).unwrap()["folders"],
        json!([
            { "dir": "scripts/Other/../ServerScriptService", "studio_path": "ServerScriptService" },
            { "dir": "scripts/Other", "studio_path": "ReplicatedStorage" },
        ]),
        "existing entries keep their spelling"
    );
}

#[test]
fn sync_map_refuses_bad_paths_and_a_rojo_mapping() {
    let env = Env::new();
    let project = project(AccessLevel::ReadWrite);
    let folder = project.path();
    std::fs::write(folder.join("a-file.luau"), "return 1\n").unwrap();
    for (extra, code, error) in [
        (
            &["../outside", "ServerScriptService"][..],
            2,
            "path_outside_project",
        ),
        (
            &[".betterstudio", "ServerScriptService"][..],
            2,
            "path_outside_project",
        ),
        (&[".", "ServerScriptService"][..], 2, "path_outside_project"),
        (&["scripts/X", "Server..Script"][..], 2, "invalid_request"),
        (&["scripts/X", ""][..], 2, "invalid_request"),
        (
            &["a-file.luau", "ServerScriptService"][..],
            2,
            "invalid_request",
        ),
    ] {
        let mut args = extra.to_vec();
        args.extend_from_slice(&["--yes", "--json"]);
        let run = map(&env, folder, &args);
        assert_eq!(run.code, code, "{extra:?}: {run:?}");
        assert_eq!(run.json()["error"]["code"], error, "{extra:?}");
        assert_eq!(sync_json(folder), None, "{extra:?}");
    }
    // sync.json naming Rojo, and a malformed one, are refused and left as they were.
    for text in [
        r#"{"format_version":1,"tool":"rojo"}"#,
        r#"{"format_version":1,"tool":"script_sync","folders":[],"surprise":1}"#,
    ] {
        std::fs::write(folder.join(".betterstudio/sync.json"), text).unwrap();
        let run = map(&env, folder, &["scripts/X", "X", "--yes", "--json"]);
        assert_eq!(run.code, 2, "{run:?}");
        assert_eq!(
            std::fs::read_to_string(folder.join(".betterstudio/sync.json")).unwrap(),
            text
        );
    }
    // Not a project: nothing is written.
    let bare = tempfile::tempdir().unwrap();
    let run = map(&env, bare.path(), &["scripts/X", "X", "--yes", "--json"]);
    assert_eq!(run.code, 2, "{run:?}");
    assert!(listing(bare.path()).is_empty());
}

#[test]
fn sync_map_warns_when_the_folder_isnt_named_after_the_instance() {
    let env = Env::new();
    let project = project(AccessLevel::ReadWrite);
    // The folder the person picked in Script Sync's dialog, not the one it created inside.
    std::fs::create_dir_all(project.path().join("scripts")).unwrap();
    let run = map(
        &env,
        project.path(),
        &["scripts", "ServerScriptService", "--yes", "--json"],
    );
    assert_eq!(run.code, 0, "{run:?}");
    let warnings = run.json()["warnings"].clone();
    assert_eq!(warnings.as_array().unwrap().len(), 1, "{warnings:#}");
    assert!(
        warnings[0]
            .as_str()
            .unwrap()
            .contains("scripts/ServerScriptService"),
        "{warnings:#}"
    );
    // A folder that doesn't exist yet is a warning too, and the mapping is still written.
    let other_project = support::project(AccessLevel::ReadWrite);
    let run = map(
        &env,
        other_project.path(),
        &[MAPPED_DIR, "ServerScriptService", "--yes"],
    );
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stderr.contains("doesn't exist yet"), "{run:?}");
    assert!(sync_json(other_project.path()).is_some());
}

/// The fake sync tool's mapping (`FAKE_STUDIO_SYNC`) for the fixture scripts.
fn fake_sync(env: &mut Env, folder: &Path, holder: &Path) {
    let file = holder.join("fake-sync.json");
    std::fs::write(
        &file,
        json!({
            "project": folder,
            "scripts": [
                { "studio_path": "ServerScriptService.FixtureDoorLogic", "file": LOGIC,
                  "class_name": "ModuleScript" },
            ]
        })
        .to_string(),
    )
    .unwrap();
    env.set("FAKE_STUDIO_SYNC", file);
}

#[test]
fn sync_status_lists_mapped_scripts_and_the_last_check() {
    let mut env = Env::new();
    let project = connected_project();
    let folder = project.path();
    std::fs::create_dir_all(folder.join(MAPPED_DIR)).unwrap();
    std::fs::write(
        folder.join(LOGIC),
        "--!strict\nlocal Logic = {}\nLogic.Speed = 1\nreturn Logic\n",
    )
    .unwrap();
    let holder = tempfile::tempdir().unwrap();
    fake_sync(&mut env, folder, holder.path());
    let run = map(&env, folder, &[MAPPED_DIR, "ServerScriptService", "--yes"]);
    assert_eq!(run.code, 0, "{run:?}");

    let daemon = Foreground::start(&env);
    let p = arg(folder);
    let run = env.cli(&["sync", "status", "--json", "--project", &p]);
    assert_eq!(run.code, 0, "{run:?}");
    let output = run.envelope().output.unwrap();
    let scripts = &output["scripts"];
    assert_eq!(scripts["state"], "available");
    assert_eq!(scripts["tool"], "script_sync");
    let file = &scripts["files"][0];
    assert_eq!(file["path"], LOGIC);
    assert!(file.get("last_state").is_none(), "{file:#}");
    let revision = file["revision"].as_str().unwrap().to_string();
    let run = env.cli(&["sync", "status", "--project", &p]);
    assert!(run.stdout.contains("Script sync: Script Sync"), "{run:?}");
    assert!(run.stdout.contains(&revision), "{run:?}");
    assert!(run.stdout.contains("not checked yet"), "{run:?}");
    assert!(
        env.fake.lines().is_empty(),
        "sync status never starts Studio's server"
    );

    let check = env.cli(&["op", "run", "sync.check", "--json", "--project", &p]);
    assert_eq!(check.code, 0, "{check:?}");
    let checked = check.envelope().output.unwrap();
    assert_eq!(checked["files"][0]["state"], "integrated", "{checked:#}");
    let calls = env.fake.lines();
    let run = env.cli(&["sync", "status", "--project", &p]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("last seen integrated at"), "{run:?}");
    assert!(!run.stdout.contains("verified"), "{run:?}");
    assert_eq!(
        env.fake.lines(),
        calls,
        "sync status made no call to Studio"
    );
    daemon.stop();
}

// PR 16 review, must-fix 2: a script write at the longest wait (30 s) through the CLI is
// tested in `mcp.rs`, alongside the MCP server's, so the two 30 s waits run at once
// (`mcp_tools_script_change_and_the_cli_at_the_longest_wait_are_partially_applied`).
