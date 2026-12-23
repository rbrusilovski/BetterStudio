//! `betterstudio evidence list` and `betterstudio evidence inspect` (roadmap 1.8, decision 0012
//! rule 14; decision 0008 rules 3 to 6): read-only commands over the daemon's `evidence.*`
//! operations. Neither starts the daemon.

mod support;

use serde_json::{Value, json};
use support::*;

fn transparency(t: f64) -> String {
    json!({ "path": ROUND_TRIP, "properties": { "Transparency": t } }).to_string()
}

/// Reads the instance, then sets Transparency through `op run --write`; returns the evidence ID
/// the change names.
fn write_one(env: &Env, project: &str, t: f64) -> String {
    let read = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &json!({ "path": ROUND_TRIP }).to_string(),
        "--project",
        project,
    ]);
    assert_eq!(read.code, 0, "{read:?}");
    let run = env.cli(&[
        "op",
        "run",
        "--write",
        "studio.set_properties",
        "--json",
        "--input",
        &transparency(t),
        "--project",
        project,
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    let envelope = run.json();
    envelope["evidence_ids"][0]
        .as_str()
        .unwrap_or_else(|| panic!("no evidence id: {envelope}"))
        .to_string()
}

#[test]
fn evidence_commands_with_no_daemon_exit_3_and_start_nothing() {
    let env = Env::new();
    let project = connected_project();
    let p = arg(project.path());
    for args in [
        vec!["evidence", "list", "--json", "--project", &p],
        vec![
            "evidence",
            "inspect",
            "--id",
            "ev-0123456789abcdef0123456789abcdef",
            "--json",
            "--project",
            &p,
        ],
        vec!["evidence", "list", "--project", &p],
    ] {
        let run = env.cli(&args);
        assert_eq!(run.code, 3, "{run:?}");
    }
    assert!(!env.answers());
    assert!(!env.log_file().exists());
}

#[test]
fn evidence_inspect_an_unknown_id_exits_2() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let run = env.cli(&[
        "evidence",
        "inspect",
        "--id",
        "ev-0123456789abcdef0123456789abcdef",
        "--json",
        "--project",
        &p,
    ]);
    assert_eq!(run.code, 2, "{run:?}");
    assert_eq!(run.json()["status"], "failed");
    let run = env.cli(&[
        "evidence",
        "inspect",
        "--id",
        "ev-0123456789abcdef0123456789abcdef",
        "--project",
        &p,
    ]);
    assert_eq!(run.code, 2, "{run:?}");
    daemon.stop();
}

#[test]
fn evidence_json_prints_the_daemons_envelope_unchanged() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let id = write_one(&env, &p, 0.5);
    let list = env.cli(&["evidence", "list", "--json", "--project", &p]);
    assert_eq!(list.code, 0, "{list:?}");
    let via_op = env.cli(&["op", "run", "evidence.list", "--json", "--project", &p]);
    assert_eq!(
        normalize_envelope("evidence.list", list.json()),
        normalize_envelope("evidence.list", via_op.json())
    );
    assert_eq!(list.json()["output"]["entries"][0]["record"]["id"], id);
    let inspect = env.cli(&[
        "evidence",
        "inspect",
        "--id",
        &id,
        "--json",
        "--project",
        &p,
    ]);
    assert_eq!(inspect.code, 0, "{inspect:?}");
    let via_op = env.cli(&[
        "op",
        "run",
        "evidence.inspect",
        "--json",
        "--input",
        &json!({ "id": id }).to_string(),
        "--project",
        &p,
    ]);
    assert_eq!(
        normalize_envelope("evidence.inspect", inspect.json()),
        normalize_envelope("evidence.inspect", via_op.json())
    );
    daemon.stop();
}

#[test]
fn evidence_inspect_human_text_for_a_pass_and_then_a_stale_record() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let id = write_one(&env, &p, 0.5);
    let run = env.cli(&["evidence", "inspect", "--id", &id, "--project", &p]);
    assert_eq!(run.code, 0, "{run:?}");
    let first = run.stdout.lines().next().unwrap();
    assert!(first.starts_with("PASS"), "{run:?}");
    assert!(
        first.contains("readback") && first.contains("studio.set_properties"),
        "{run:?}"
    );
    assert!(run.stdout.contains("Tested: "), "{run:?}");
    assert!(run.stdout.contains(ROUND_TRIP), "{run:?}");
    let last = run.stdout.lines().last().unwrap();
    assert!(
        last.starts_with("Now: CURRENT") || last.starts_with("Now: UNCONFIRMED ("),
        "{run:?}"
    );
    // A second change to the same instance makes the first record stale.
    write_one(&env, &p, 0.25);
    let run = env.cli(&["evidence", "inspect", "--id", &id, "--project", &p]);
    assert_eq!(run.code, 0, "{run:?}");
    let last = run.stdout.lines().last().unwrap();
    assert!(last.starts_with("Now: STALE ("), "{run:?}");
    assert!(last.contains("changed_by_operation"), "{run:?}");
    daemon.stop();
}

#[test]
fn a_changes_text_names_the_evidence_to_inspect() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    write_one(&env, &p, 0.5);
    let run = env.cli(&[
        "op",
        "run",
        "--write",
        "studio.set_properties",
        "--input",
        &transparency(0.25),
        "--project",
        &p,
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    let id = run
        .stdout
        .lines()
        .find(|line| line.starts_with("change: "))
        .and_then(|line| line.split_once("(evidence "))
        .and_then(|(_, rest)| rest.strip_suffix(')'))
        .unwrap_or_else(|| panic!("no evidence ID on the change's line: {run:?}"));
    let inspect = env.cli(&["evidence", "inspect", "--id", id, "--project", &p]);
    assert_eq!(inspect.code, 0, "{inspect:?}");
    assert!(
        inspect.stdout.contains(&format!("Record: {id}")),
        "{inspect:?}"
    );
    daemon.stop();
}

#[test]
fn evidence_list_human_text_is_one_line_per_record_newest_first_with_a_last_line() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let first = write_one(&env, &p, 0.5);
    let second = write_one(&env, &p, 0.25);
    let run = env.cli(&["evidence", "list", "--project", &p]);
    assert_eq!(run.code, 0, "{run:?}");
    let lines: Vec<&str> = run.stdout.lines().collect();
    assert!(lines.len() >= 3, "{run:?}");
    assert!(lines[0].contains(&second), "{run:?}");
    assert!(
        lines[1].contains(&first) && lines[1].contains("stale"),
        "{run:?}"
    );
    assert!(!lines[0].contains("stale"), "{run:?}");
    // Each names the change the way a person knows it: the instance's path and the property.
    for line in &lines[..2] {
        assert!(
            line.contains(&format!("  {ROUND_TRIP}.Transparency")),
            "{run:?}"
        );
    }
    let last = lines.last().unwrap();
    assert!(
        last.contains("never says which records are current")
            && last.contains("betterstudio evidence inspect --id"),
        "{run:?}"
    );
    // Filters pass through.
    let run = env.cli(&[
        "evidence",
        "list",
        "--limit",
        "1",
        "--json",
        "--project",
        &p,
    ]);
    let envelope: Value = run.json();
    assert_eq!(envelope["output"]["entries"].as_array().unwrap().len(), 1);
    assert_eq!(envelope["output"]["total"], 2);
    daemon.stop();
}

#[test]
fn evidence_list_with_an_unusable_store_exits_1_naming_the_file_not_the_folder() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    // A folder where the store file should be.
    std::fs::create_dir_all(project.path().join(".betterstudio").join("evidence.db")).unwrap();
    for args in [
        vec!["evidence", "list", "--project", &p],
        vec!["evidence", "list", "--json", "--project", &p],
    ] {
        let run = env.cli(&args);
        assert_eq!(run.code, 1, "{run:?}");
        let all = format!("{}{}", run.stdout, run.stderr);
        assert!(all.contains(".betterstudio/evidence.db"), "{run:?}");
        let folder = project.path().to_string_lossy().to_string();
        assert!(!all.contains(&folder), "no absolute path: {run:?}");
    }
    daemon.stop();
}
