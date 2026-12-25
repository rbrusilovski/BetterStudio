//! `betterstudio connect` (roadmap 1.4, stage 4.2; decision 0008 rule 8): nothing written
//! without `--init` or a yes, nothing outside `.betterstudio/`, and no Studio chosen without
//! `--studio` or a person's pick.

mod support;

use std::time::{Duration, Instant};

use betterstudio_core::project::{InitOptions, Project};
use betterstudio_protocol::AccessLevel;
use serde_json::Value;
use support::*;

fn studio_json(folder: &std::path::Path) -> Value {
    let text = std::fs::read_to_string(folder.join(".betterstudio").join("studio.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn connect_not_initialised_without_init_in_json_mode_exits_2_and_writes_nothing() {
    let env = Env::new();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("game.txt"), "a game").unwrap();
    let before = listing(folder.path());
    let run = env.cli(&[
        "connect",
        "--json",
        "--studio",
        STUDIO,
        "--project",
        &arg(folder.path()),
    ]);
    assert_eq!(run.code, 2, "{run:?}");
    let report = run.json();
    assert_eq!(report["initialised"], false);
    assert!(
        report["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--init")
    );
    assert_eq!(listing(folder.path()), before, "nothing written");
    assert!(!env.answers(), "nothing started before permission");
    // Without --json and without a terminal (stdin is null here), the same.
    let run = env.cli(&[
        "connect",
        "--studio",
        STUDIO,
        "--project",
        &arg(folder.path()),
    ]);
    assert_eq!(run.code, 2, "{run:?}");
    assert_eq!(listing(folder.path()), before);
}

#[test]
fn connect_init_with_studio_writes_only_betterstudio() {
    let env = Env::new();
    let _guard = Started::new(&env);
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("game.txt"), "a game").unwrap();
    std::fs::create_dir(folder.path().join("src")).unwrap();
    let before = listing(folder.path());
    let run = env.cli(&[
        "connect",
        "--init",
        "--studio",
        STUDIO,
        "--json",
        "--project",
        &arg(folder.path()),
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    let report = run.json();
    assert_eq!(report["initialised"], true);
    assert_eq!(report["started_daemon"], true);
    assert_eq!(report["side_effects"], "changes_project");
    assert_eq!(report["studio"]["studio_id"], STUDIO);
    assert!(report.get("error").is_none(), "{report:#}");
    let ready: Vec<&str> = report["operations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["status"] == "ready")
        .map(|o| o["operation"].as_str().unwrap())
        .collect();
    assert_eq!(
        ready,
        [
            "studio.probe",
            "studio.read",
            "studio.set_properties",
            "studio.run_tests"
        ]
    );

    let mut expected = before.clone();
    expected.extend(
        [
            ".betterstudio",
            ".betterstudio/.gitignore",
            ".betterstudio/project.json",
            ".betterstudio/studio.json",
        ]
        .map(String::from),
    );
    expected.sort();
    assert_eq!(
        listing(folder.path()),
        expected,
        "only .betterstudio/ was added"
    );
    assert_eq!(studio_json(folder.path())["studio_id"], STUDIO);
    // The chosen Studio was probed with its id: one execute_luau, the probe's undo waypoint.
    assert_eq!(
        env.fake.count("tools/call execute_luau"),
        1,
        "{:?}",
        env.fake.lines()
    );
    env.stop_and_check();
}

#[test]
fn connect_an_unknown_studio_exits_7_and_writes_no_choice() {
    let env = Env::new();
    let _guard = Started::new(&env);
    let project = project(AccessLevel::ReadWrite);
    let run = env.cli(&[
        "connect",
        "--studio",
        "<studio-id-9>",
        "--json",
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 7, "{run:?}");
    let report = run.json();
    assert_eq!(report["error"]["code"], "not_connected");
    assert_eq!(
        report["studios"][0]["studio_id"], STUDIO,
        "it lists what is open"
    );
    assert!(
        !project
            .path()
            .join(".betterstudio")
            .join("studio.json")
            .exists()
    );
    env.stop_and_check();
}

#[test]
fn connect_with_json_and_no_studio_exits_2_and_lists_the_studios() {
    let env = Env::new();
    let _guard = Started::new(&env);
    let project = project(AccessLevel::ReadWrite);
    let run = env.cli(&["connect", "--json", "--project", &arg(project.path())]);
    assert_eq!(run.code, 2, "{run:?}");
    let report = run.json();
    assert_eq!(report["studios"][0]["studio_id"], STUDIO);
    assert!(
        report["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--studio")
    );
    assert!(
        !project
            .path()
            .join(".betterstudio")
            .join("studio.json")
            .exists()
    );
    env.stop_and_check();
}

#[test]
fn connect_with_no_studio_open_exits_7() {
    let env = Env::with_scenario("no_studios");
    let _guard = Started::new(&env);
    let project = project(AccessLevel::ReadWrite);
    let run = env.cli(&[
        "connect",
        "--studio",
        STUDIO,
        "--json",
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 7, "{run:?}");
    assert!(
        !project
            .path()
            .join(".betterstudio")
            .join("studio.json")
            .exists()
    );
    env.stop_and_check();
}

/// Studio on its start page can be chosen by its id, so the list says that it has no place.
#[test]
fn connect_says_which_open_studio_has_no_place() {
    let env = Env::with_scenario("normal,playtest=start_page");
    let _guard = Started::new(&env);
    let project = project(AccessLevel::ReadWrite);
    let run = env.cli(&["connect", "--project", &arg(project.path())]);
    assert_eq!(run.code, 2, "{run:?}");
    let expected = format!("open Studios: {STUDIO} (no place open)");
    assert!(run.stderr.contains(&expected), "{run:?}");
    // Chosen all the same: whoever passes the id hears it too, and what to do.
    let folder = arg(project.path());
    let run = env.cli(&["connect", "--studio", STUDIO, "--project", &folder]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(
        run.stdout
            .contains("No place is open in that Studio, so nothing can be done in it now: open a"),
        "{run:?}"
    );
    assert!(!run.stdout.contains("betterstudio doctor"), "{run:?}");
    env.stop_and_check();
}

#[test]
fn connect_a_second_time_replaces_the_choice() {
    let env = Env::new();
    let _guard = Started::new(&env);
    let project = project(AccessLevel::ReadWrite);
    remember(project.path(), "<studio-id-9>");
    let run = env.cli(&[
        "connect",
        "--studio",
        STUDIO,
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(
        run.stdout.contains("undo waypoint"),
        "connect says what the probe costs: {run:?}"
    );
    let choice = studio_json(project.path());
    assert_eq!(choice["studio_id"], STUDIO);
    assert_eq!(choice["format_version"], 1);
    let run = env.cli(&[
        "connect",
        "--studio",
        STUDIO,
        "--json",
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(run.json()["started_daemon"], false, "already running");
    assert_eq!(run.json()["initialised"], false, "already a project");
    env.stop_and_check();
}

#[test]
fn connect_shows_roots_outside_the_project() {
    let env = Env::new();
    let _guard = Started::new(&env);
    let project = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let options = InitOptions {
        roots: vec![arg(outside.path())],
        max_access: AccessLevel::ReadWrite,
    };
    Project::init(project.path(), options).unwrap();
    let run = env.cli(&[
        "connect",
        "--studio",
        STUDIO,
        "--json",
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    let roots = run.json()["roots_outside_project"].clone();
    assert_eq!(roots.as_array().unwrap().len(), 1, "{roots}");
    let shown = roots[0].as_str().unwrap().to_string();
    let run = env.cli(&[
        "connect",
        "--studio",
        STUDIO,
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("outside it"), "{run:?}");
    assert!(run.stdout.contains(&shown), "{run:?}");
    env.stop_and_check();
}

#[test]
fn connect_shows_a_read_only_project_as_such() {
    let env = Env::new();
    let _guard = Started::new(&env);
    let project = project(AccessLevel::ReadOnly);
    let run = env.cli(&[
        "connect",
        "--studio",
        STUDIO,
        "--json",
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(run.json()["max_access"], "read_only");
    let run = env.cli(&[
        "connect",
        "--studio",
        STUDIO,
        "--project",
        &arg(project.path()),
    ]);
    assert!(run.stdout.contains("max access: read_only"), "{run:?}");
    env.stop_and_check();
}

#[test]
fn connect_init_with_read_only_max_access_writes_it() {
    let env = Env::new();
    let _guard = Started::new(&env);
    let folder = tempfile::tempdir().unwrap();
    let run = env.cli(&[
        "connect",
        "--init",
        "--max-access",
        "read_only",
        "--studio",
        STUDIO,
        "--json",
        "--project",
        &arg(folder.path()),
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(run.json()["max_access"], "read_only");
    let project = Project::open(folder.path()).unwrap();
    assert_eq!(project.max_access(), AccessLevel::ReadOnly);
    env.stop_and_check();
}

/// Neither the first list of Studios nor the one for the chosen Studio is answered: the choice
/// isn't kept, and nobody is told that no Studio is open.
#[test]
fn connect_to_a_stopping_daemon_says_so_and_writes_no_choice() {
    for n in [1, 2] {
        let project = project(AccessLevel::ReadWrite);
        let folder = arg(project.path());
        let args = [
            "connect",
            "--studio",
            STUDIO,
            "--json",
            "--project",
            &folder,
        ];
        let run = stopped_while_listing(n, &args);
        assert_eq!(run.code, 7, "{run:?}");
        let said = run.json().to_string();
        assert!(said.contains("daemon is stopping"), "{said}");
        assert!(!said.contains("no Studio is open"), "{said}");
        let choice = project.path().join(".betterstudio").join("studio.json");
        assert!(!choice.exists());
    }
}

/// The daemon finishes the list it was working on, then closes the connection. All that connect
/// finds then is that, so it says what the likely reason is.
#[test]
fn connect_cut_off_between_two_requests_says_the_daemon_may_be_stopping() {
    let env = Env::with_scenario("normal,answer_late=1:list_roblox_studios:cue");
    let daemon = Foreground::start(&env);
    let project = project(AccessLevel::ReadWrite);
    let folder = arg(project.path());
    let going = env.start(&[
        "connect",
        "--studio",
        STUDIO,
        "--json",
        "--project",
        &folder,
    ]);
    let deadline = Instant::now() + TIMEOUT;
    while env.fake.count("tools/call list_roblox_studios") < 1 {
        assert!(Instant::now() < deadline, "{:#?}", env.fake.lines());
        std::thread::sleep(Duration::from_millis(25));
    }
    // The list is still out: the daemon is stopping, and hasn't stopped.
    let stop = env.cli(&["daemon", "stop"]);
    assert_eq!(stop.code, 0, "{stop:?}");
    assert!(stop.stdout.contains("is stopping"), "{stop:?}");
    assert!(!stop.stdout.contains("Stopped"), "{stop:?}");
    env.fake.cue();
    let run = going.end();
    assert_eq!(run.code, 3, "{run:?}");
    let report = run.json();
    assert_eq!(report["studios"][0]["studio_id"], STUDIO, "it was listed");
    let said = report["error"]["message"].as_str().unwrap();
    assert!(said.contains("being stopped"), "{said}");
    assert!(said.contains("run connect again"), "{said}");
    let choice = project.path().join(".betterstudio").join("studio.json");
    assert!(!choice.exists());
    drop(daemon);
}

/// The choice is kept, with the place's name from before, and nobody is left thinking that the
/// Studio is ready.
#[test]
fn connect_to_a_studio_that_doesnt_answer_keeps_the_choice_and_says_so() {
    let env = Env::with_scenario("normal,playtest=frozen");
    let _guard = Started::new(&env);
    let project = project(AccessLevel::ReadWrite);
    remember(project.path(), STUDIO);
    let file = project.path().join(".betterstudio").join("studio.json");
    let mut before = studio_json(project.path());
    before["place_name"] = "fixture-run-a.rbxlx".into();
    std::fs::write(&file, before.to_string()).unwrap();
    let folder = arg(project.path());
    let mut args = vec!["connect", "--studio", STUDIO, "--project", &folder];
    let run = env.cli(&args);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("isn't answering"), "{run:?}");
    assert!(run.stdout.contains("may be frozen"), "{run:?}");
    args.push("--json");
    let run = env.cli(&args);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(run.json()["studios"][0]["state"], "not_answering");
    let after = studio_json(project.path());
    assert_eq!(after["studio_id"], STUDIO);
    assert_eq!(after["place_name"], "fixture-run-a.rbxlx");
    // Another Studio's place isn't this one's.
    before["studio_id"] = "<studio-id-9>".into();
    std::fs::write(&file, before.to_string()).unwrap();
    let run = env.cli(&args);
    assert_eq!(run.code, 0, "{run:?}");
    let after = studio_json(project.path());
    assert_eq!(after["studio_id"], STUDIO);
    assert!(after.get("place_name").is_none(), "{after}");
    assert_eq!(env.fake.count("tools/call execute_luau"), 0);
    env.stop_and_check();
}

/// Not of a healthy Studio, and not because another one is silent.
#[test]
fn connect_says_that_a_studio_isnt_answering_only_of_the_chosen_one() {
    for scenario in ["normal", "normal,two_studios,playtest=other_silent"] {
        let env = Env::with_scenario(scenario);
        let _guard = Started::new(&env);
        let project = project(AccessLevel::ReadWrite);
        let folder = arg(project.path());
        let run = env.cli(&["connect", "--studio", STUDIO, "--project", &folder]);
        assert_eq!(run.code, 0, "{scenario}: {run:?}");
        assert!(!run.stdout.contains("isn't answering"), "{run:?}");
        assert!(run.stdout.contains("any time"), "{run:?}");
        env.stop_and_check();
    }
}

/// It answered when the Studios were listed, and no longer once it was chosen.
#[test]
fn connect_reports_the_studio_as_it_was_after_it_was_chosen() {
    let env = Env::with_scenario("normal,playtest=freezes");
    let _guard = Started::new(&env);
    let project = project(AccessLevel::ReadWrite);
    let folder = arg(project.path());
    let run = env.cli(&[
        "connect",
        "--json",
        "--studio",
        STUDIO,
        "--project",
        &folder,
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(run.json()["studios"][0]["state"], "not_answering");
    env.stop_and_check();
}

/// It froze after both lists, so the probe learns that only when its time is up, after 30 s. That
/// answer still arrives, and the choice is kept.
#[test]
fn connect_waits_for_what_the_probe_says_of_a_studio_that_froze_after_it_was_listed() {
    let env = Env::with_scenario("normal,never_answer=1:execute_luau");
    let _guard = Started::new(&env);
    let project = project(AccessLevel::ReadWrite);
    let folder = arg(project.path());
    let args = [
        "connect",
        "--json",
        "--studio",
        STUDIO,
        "--project",
        &folder,
    ];
    let run = env.cli_within(LONG_TIMEOUT, &args);
    assert_eq!(run.code, 0, "{run:?}");
    let report = run.json();
    assert_eq!(report["studios"][0]["state"], "not_answering", "{report}");
    for operation in report["operations"].as_array().unwrap() {
        let probe = operation["operation"] == "studio.probe";
        let reason = if probe { Value::Null } else { "busy".into() };
        assert_eq!(operation["reason"], reason, "{operation}");
    }
    assert_eq!(studio_json(project.path())["studio_id"], STUDIO);
    env.stop_and_check();
}
