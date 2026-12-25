//! `betterstudio doctor` (roadmap 1.4, stage 4.1; decision 0008 rule 9): read-only, never starts
//! the daemon, writes no file and sends Studio no `execute_luau`. Exit 0 when every check is
//! `ok`, 8 otherwise.

mod support;

use betterstudio_protocol::AccessLevel;
use serde_json::Value;
use support::*;

fn check<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no {name} check: {report:#}"))
}

fn operation<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["operations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["operation"] == name)
        .unwrap_or_else(|| panic!("no {name}: {report:#}"))
}

/// Each operation that needs Studio is unavailable, for `reason`.
fn nothing_that_needs_studio_is_ready(report: &Value, reason: &str) {
    for name in [
        "studio.read",
        "studio.set_properties",
        "studio.run_tests",
        "studio.capture",
        "rig.inspect",
        "asset.import",
        "sync.check",
    ] {
        let found = operation(report, name);
        assert_eq!(found["status"], "unavailable", "{found}");
        assert_eq!(found["reason"], reason, "{found}");
    }
    assert_eq!(operation(report, "project.info")["status"], "ready");
}

/// Every check that isn't `ok` names a next step.
fn every_problem_names_a_next_step(report: &Value) {
    for c in report["checks"].as_array().unwrap() {
        if c["state"] != "ok" {
            let reason = c["reason"].as_str().unwrap();
            assert!(
                reason.contains("run `")
                    || reason.contains("open ")
                    || reason.contains("not checked")
                    || reason.contains("pass --")
                    || reason.contains("update ")
                    || reason.contains("fix ")
                    || reason.contains("stop ")
                    || reason.contains("use "),
                "{} has no next step: {reason}",
                c["name"]
            );
        }
    }
}

#[test]
fn doctor_daemon_down_exits_8_starts_nothing_and_creates_nothing() {
    let env = Env::new();
    let folder = tempfile::tempdir().unwrap();
    let run = env.cli_in(Some(folder.path()), &["doctor", "--json"]);
    assert_eq!(run.code, 8, "{run:?}");
    let report = run.json();
    assert_eq!(report["side_effects"], "read_only");
    assert_eq!(check(&report, "cli_version")["state"], "ok");
    assert_eq!(check(&report, "daemon")["state"], "not_ready");
    let project = check(&report, "project");
    assert_eq!(project["state"], "failed");
    assert!(
        project["reason"]
            .as_str()
            .unwrap()
            .contains("betterstudio connect")
    );
    every_problem_names_a_next_step(&report);
    assert!(
        listing(folder.path()).is_empty(),
        "no .betterstudio/ created"
    );
    assert!(!env.answers(), "no daemon started");
    assert!(!env.log_file().exists(), "no daemon spawned");
    // The human form says the same and exits the same.
    let run = env.cli_in(Some(folder.path()), &["doctor"]);
    assert_eq!(run.code, 8, "{run:?}");
    assert!(run.stdout.contains("NOT READY  daemon"), "{run:?}");
}

#[test]
fn doctor_daemon_up_but_folder_not_initialised_fails_the_project_check() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let folder = tempfile::tempdir().unwrap();
    let run = env.cli(&["doctor", "--json", "--project", &arg(folder.path())]);
    assert_eq!(run.code, 8, "{run:?}");
    let report = run.json();
    assert_eq!(check(&report, "daemon")["state"], "ok");
    assert_eq!(check(&report, "versions")["state"], "ok");
    let project = check(&report, "project");
    assert_eq!(project["state"], "failed");
    assert!(
        project["reason"]
            .as_str()
            .unwrap()
            .contains("betterstudio connect")
    );
    every_problem_names_a_next_step(&report);
    assert!(
        listing(folder.path()).is_empty(),
        "no .betterstudio/ created"
    );
    daemon.stop();
}

#[test]
fn doctor_all_ready_exits_0_and_sends_no_execute_luau() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let before = listing(project.path());
    let run = env.cli(&["doctor", "--json", "--project", &arg(project.path())]);
    assert_eq!(run.code, 0, "{run:?}");
    let report = run.json();
    for c in report["checks"].as_array().unwrap() {
        assert_eq!(c["state"], "ok", "{c:#}");
    }
    assert_eq!(
        operation(&report, "studio.set_properties")["status"],
        "ready"
    );
    assert_eq!(operation(&report, "project.info")["status"], "ready");
    let outside = check(&report, "operations_outside_mcp");
    assert_eq!(outside["details"], serde_json::json!(["daemon.shutdown"]));
    // The probe ran without a studio_id: no execute_luau, so no undo waypoint in Studio.
    assert!(
        env.fake.count("tools/call list_roblox_studios") >= 1,
        "{:?}",
        env.fake.lines()
    );
    assert_eq!(
        env.fake.count("tools/call execute_luau"),
        0,
        "{:?}",
        env.fake.lines()
    );
    assert_eq!(listing(project.path()), before, "doctor wrote nothing");
    let run = env.cli(&["doctor", "--project", &arg(project.path())]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("Everything is ready."), "{run:?}");
    assert_eq!(env.fake.count("tools/call execute_luau"), 0);
    daemon.stop();
}

#[test]
fn doctor_changed_contract_exits_8_with_operations_unavailable_for_contract() {
    let env = Env::with_scenario("tool_missing");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let run = env.cli(&["doctor", "--json", "--project", &arg(project.path())]);
    assert_eq!(run.code, 8, "{run:?}");
    let report = run.json();
    assert_eq!(check(&report, "studio_contract")["state"], "not_ready");
    let write = operation(&report, "studio.set_properties");
    assert_eq!(write["status"], "unavailable", "{report:#}");
    assert_eq!(write["reason"], "contract");
    assert_eq!(check(&report, "operations")["state"], "not_ready");
    every_problem_names_a_next_step(&report);
    assert_eq!(env.fake.count("tools/call execute_luau"), 0);
    daemon.stop();
}

/// Decision 0013 rule 3: tests run only in a copy of the fixture place. In a real game that is how
/// it should be, so it is shown, and everything still counts as ready.
#[test]
fn doctor_in_a_real_game_shows_that_tests_cant_run_and_is_ready() {
    let env = Env::with_scenario("not_fixture");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let run = env.cli(&["doctor", "--json", "--project", &arg(project.path())]);
    assert_eq!(run.code, 0, "{run:?}");
    let report = run.json();
    let tests = operation(&report, "studio.run_tests");
    assert_eq!(tests["status"], "unavailable", "{report:#}");
    assert_eq!(tests["reason"], "not_a_fixture");
    let ready = check(&report, "operations");
    assert_eq!(ready["state"], "ok");
    let said = ready["reason"].as_str().unwrap();
    assert!(said.contains("except studio.run_tests"), "{said}");
    daemon.stop();
}

#[test]
fn doctor_during_a_playtest_says_to_stop_it() {
    let env = Env::with_scenario("normal,playtest=already");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let run = env.cli(&["doctor", "--json", "--project", &arg(project.path())]);
    assert_eq!(run.code, 8, "{run:?}");
    let report = run.json();
    assert_eq!(operation(&report, "studio.run_tests")["reason"], "playing");
    let said = check(&report, "operations")["reason"].as_str().unwrap();
    assert!(said.contains("stop the playtest in Studio"), "{said}");
    every_problem_names_a_next_step(&report);
    daemon.stop();
}

/// A frozen Studio is still listed. Nothing that needs it is ready, and its place isn't called a
/// real game: nobody can say what it has open.
#[test]
fn doctor_with_a_studio_that_doesnt_answer_calls_nothing_there_ready() {
    for scenario in ["normal,playtest=silent", "normal,playtest=frozen"] {
        let env = Env::with_scenario(scenario);
        let daemon = Foreground::start(&env);
        let project = connected_project();
        let run = env.cli(&["doctor", "--json", "--project", &arg(project.path())]);
        assert_eq!(run.code, 8, "{run:?}");
        let report = run.json();
        let listed = check(&report, "studio_instances");
        assert_eq!(listed["details"][0]["state"], "not_answering", "{listed}");
        for name in ["studio_choice", "studio_instances", "operations"] {
            let found = check(&report, name);
            assert_eq!(found["state"], "not_ready", "{found}");
            let said = found["reason"].as_str().unwrap();
            assert!(said.contains("doesn't answer"), "{said}");
            assert!(!said.contains("fixture place"), "{said}");
        }
        nothing_that_needs_studio_is_ready(&report, "busy");
        every_problem_names_a_next_step(&report);
        assert_eq!(env.fake.count("tools/call execute_luau"), 0);
        daemon.stop();
    }
}

/// Every call goes to the Studio the project chose, so that is the one that must answer.
#[test]
fn doctor_with_two_studios_speaks_for_the_chosen_one() {
    let (first, second) = (STUDIO, "<studio-id-2>");
    let (ready, no_copy) = (("ready", None), ("unavailable", Some("not_a_fixture")));
    let busy = ("unavailable", Some("busy"));
    let no_place = ("unavailable", Some("no_studio"));
    for (scenario, chosen, code, needs_studio, tests) in [
        (
            "normal,two_studios,playtest=other_silent",
            first,
            0,
            ready,
            ready,
        ),
        (
            "normal,two_studios,playtest=other_silent",
            second,
            8,
            busy,
            busy,
        ),
        (
            "not_fixture,two_studios,playtest=other_silent",
            first,
            0,
            ready,
            no_copy,
        ),
        (
            "not_fixture,two_studios,playtest=other_loading",
            first,
            0,
            ready,
            no_copy,
        ),
        (
            "not_fixture,two_studios,playtest=other_loading",
            second,
            8,
            no_place,
            no_place,
        ),
    ] {
        let env = Env::with_scenario(scenario);
        let daemon = Foreground::start(&env);
        let project = project(AccessLevel::ReadWrite);
        remember(project.path(), chosen);
        let run = env.cli(&["doctor", "--json", "--project", &arg(project.path())]);
        let case = format!("{scenario}, {chosen} chosen: {run:?}");
        assert_eq!(run.code, code, "{case}");
        let report = run.json();
        let is = |name: &str| {
            let found = operation(&report, name);
            let status = found["status"].as_str().unwrap().to_string();
            (status, found["reason"].as_str().map(str::to_string))
        };
        let expected = |(status, reason): (&str, Option<&str>)| {
            (status.to_string(), reason.map(str::to_string))
        };
        for name in ["studio.read", "studio.capture", "sync.check"] {
            assert_eq!(is(name), expected(needs_studio), "{name}, {case}");
        }
        assert_eq!(is("studio.run_tests"), expected(tests), "{case}");
        let said = check(&report, "operations")["reason"].as_str().unwrap();
        assert_eq!(
            said.contains("every operation is ready"),
            code == 0,
            "{case}"
        );
        if code == 0 {
            assert!(!run.stdout.contains("frozen"), "{case}");
        }
        let listed = check(&report, "studio_instances")["reason"]
            .as_str()
            .unwrap();
        let silent = listed.contains("1 of them not answering");
        assert_eq!(silent, scenario.contains("other_silent"), "{case}");
        every_problem_names_a_next_step(&report);
        daemon.stop();
    }
}

/// With no Studio chosen, or one that isn't open any more, the only one there is still doesn't answer.
/// An operation whose tool is missing is off for that reason, which waiting doesn't change.
#[test]
fn doctor_without_a_usable_choice_still_calls_nothing_in_a_silent_studio_ready() {
    let env = Env::with_scenario("tool_missing,playtest=frozen");
    let daemon = Foreground::start(&env);
    for remembered in [None, Some("<studio-id-9>"), Some(STUDIO)] {
        let project = project(AccessLevel::ReadWrite);
        if let Some(id) = remembered {
            remember(project.path(), id);
        }
        let run = env.cli(&["doctor", "--json", "--project", &arg(project.path())]);
        assert_eq!(run.code, 8, "{run:?}");
        let report = run.json();
        for (name, reason) in [
            ("studio.read", "busy"),
            ("sync.check", "busy"),
            ("studio.set_properties", "contract"),
        ] {
            let found = operation(&report, name);
            assert_eq!(found["status"], "unavailable", "{remembered:?}: {found}");
            assert_eq!(found["reason"], reason, "{remembered:?}: {found}");
        }
    }
    daemon.stop();
}

/// With no Studio chosen, one that answers is still ready for whoever names it.
#[test]
fn doctor_with_nothing_chosen_doesnt_call_a_healthy_studio_busy() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = project(AccessLevel::ReadWrite);
    let run = env.cli(&["doctor", "--json", "--project", &arg(project.path())]);
    assert_eq!(run.code, 8, "{run:?}");
    let report = run.json();
    assert_eq!(check(&report, "studio_choice")["state"], "not_ready");
    for name in ["studio.read", "studio.run_tests", "sync.check"] {
        assert_eq!(operation(&report, name)["status"], "ready", "{name}");
    }
    daemon.stop();
}

/// Studio leaves out whether the place is on Roblox: shown, and nothing a person could do about.
#[test]
fn doctor_says_when_studio_doesnt_say_whether_a_copy_is_open() {
    let env = Env::with_scenario("normal,playtest=unsaid");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let run = env.cli(&["doctor", "--json", "--project", &arg(project.path())]);
    assert_eq!(run.code, 0, "{run:?}");
    let report = run.json();
    assert_eq!(
        operation(&report, "studio.run_tests")["reason"],
        "not_known"
    );
    let said = check(&report, "operations")["reason"].as_str().unwrap();
    assert!(said.contains("Studio doesn't say"), "{said}");
    daemon.stop();
}

#[test]
fn doctor_a_remembered_studio_that_is_not_open_says_to_connect_again() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = project(AccessLevel::ReadWrite);
    remember(project.path(), "<studio-id-9>");
    let run = env.cli(&["doctor", "--json", "--project", &arg(project.path())]);
    assert_eq!(run.code, 8, "{run:?}");
    let report = run.json();
    let choice = check(&report, "studio_choice");
    assert_eq!(choice["state"], "not_ready");
    assert!(
        choice["reason"]
            .as_str()
            .unwrap()
            .contains("betterstudio connect")
    );
    every_problem_names_a_next_step(&report);
    daemon.stop();
}

#[test]
fn doctor_no_studio_open_is_not_ready() {
    let env = Env::with_scenario("no_studios");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let run = env.cli(&["doctor", "--json", "--project", &arg(project.path())]);
    assert_eq!(run.code, 8, "{run:?}");
    let report = run.json();
    let listed = check(&report, "studio_instances");
    assert_eq!(listed["state"], "not_ready");
    let said = listed["reason"].as_str().unwrap();
    assert!(said.starts_with("no Studio is open"), "{said}");
    assert_eq!(check(&report, "studio_server")["state"], "ok");
    nothing_that_needs_studio_is_ready(&report, "no_studio");
    every_problem_names_a_next_step(&report);
    daemon.stop();
}

/// Studio on its start page is in its server's list, with no place. That isn't `ok`, and it isn't
/// starting either.
#[test]
fn doctor_with_studio_on_its_start_page_says_that_no_place_is_open() {
    let env = Env::with_scenario("normal,playtest=start_page");
    let daemon = Foreground::start(&env);
    let project = project(AccessLevel::ReadWrite);
    // Studio gives a new id when its place closes.
    remember(project.path(), "<studio-id-9>");
    let folder = arg(project.path());
    let run = env.cli(&["doctor", "--json", "--project", &folder]);
    assert_eq!(run.code, 8, "{run:?}");
    let report = run.json();
    let listed = check(&report, "studio_instances");
    assert_eq!(listed["state"], "not_ready", "{listed}");
    let said = listed["reason"].as_str().unwrap();
    assert!(
        said.starts_with("Studio is open, but no place is open in it: open a place"),
        "{said}"
    );
    assert_eq!(check(&report, "studio_server")["state"], "ok");
    nothing_that_needs_studio_is_ready(&report, "no_studio");
    every_problem_names_a_next_step(&report);
    let run = env.cli(&["doctor", "--project", &folder]);
    assert!(run.stdout.contains(said), "{run:?}");
    assert!(!run.stdout.contains("starting"), "{run:?}");
    assert_eq!(env.fake.count("tools/call execute_luau"), 0);
    daemon.stop();
}

/// `doctor` is the first request to a new server, as after `daemon start`, or after a silent one was
/// given up on. Studio attaches to it only a second later (decision 0010 rule 11), so an empty list
/// before then doesn't mean that no Studio is open.
#[test]
fn doctor_as_the_first_request_waits_for_studio_to_attach() {
    for project in [connected_project(), project(AccessLevel::ReadWrite)] {
        let env = Env::with_scenario("normal,attach_after_ms=1000");
        let daemon = Foreground::start(&env);
        let run = env.cli(&["doctor", "--json", "--project", &arg(project.path())]);
        let report = run.json();
        assert_eq!(check(&report, "studio_instances")["state"], "ok", "{run:?}");
        for name in ["studio.read", "sync.check", "rig.inspect"] {
            assert_eq!(operation(&report, name)["status"], "ready", "{name}");
        }
        assert_eq!(env.fake.count("tools/call execute_luau"), 0);
        daemon.stop();
    }
}

/// Studio's server answers, but not with a list BetterStudio can read. What doesn't need the list
/// works, so it is ready, and the rest isn't. `doctor` doesn't say that the connection is lost:
/// `connect` needs the same list.
#[test]
fn doctor_with_a_list_it_cant_read_calls_ready_what_works_without_it() {
    let env = Env::with_scenario("normal,answer_unreadable=*:list_roblox_studios");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let folder = arg(project.path());
    let run = env.cli(&["doctor", "--json", "--project", &folder]);
    assert_eq!(run.code, 8, "{run:?}");
    let report = run.json();
    assert_eq!(check(&report, "studio_server")["state"], "ok");
    let said = check(&report, "operations")["reason"].as_str().unwrap();
    assert!(said.contains("update Studio"), "{said}");
    assert!(!said.contains("betterstudio connect"), "{said}");
    every_problem_names_a_next_step(&report);

    let ready = [
        "studio.read",
        "studio.set_properties",
        "sync.check",
        "sync.read_script",
        "sync.write_script",
    ];
    for name in ready {
        assert_eq!(operation(&report, name)["status"], "ready", "{name}");
    }
    let needs_the_list = [
        "studio.run_tests",
        "studio.capture",
        "rig.inspect",
        "asset.import",
        "asset.check",
        "asset.import_by_hand",
        "skills.run_change",
    ];
    for name in needs_the_list {
        let found = operation(&report, name);
        assert_eq!(found["reason"], "not_checked", "{found}");
    }

    // And so it is, when they are run.
    let of_the_door = format!(r#"{{"path":"{ROUND_TRIP}"}}"#);
    let run_it = |name: &str, more: &[&str]| {
        let args = ["op", "run", name, "--json", "--write", "--project", &folder];
        env.cli(&[&args[..], more].concat())
    };
    let read = run_it("studio.read", &["--input", &of_the_door]);
    assert_eq!(read.code, 0, "{read:?}");
    let read = read.json();
    let revision = read["output"]["revision"].as_str().unwrap();
    let input = format!(r#"{{"path":"{ROUND_TRIP}","properties":{{"Transparency":0.5}}}}"#);
    let set = ["--expected-revision", revision, "--input", &input];
    let set = run_it("studio.set_properties", &set);
    assert_eq!(set.code, 0, "{set:?}");
    let sync = run_it("sync.check", &["--input", "{}"]);
    assert_eq!(sync.code, 0, "{sync:?}");
    for (name, input) in [
        ("studio.run_tests", "{}"),
        ("studio.capture", "{}"),
        ("rig.inspect", of_the_door.as_str()),
    ] {
        let run = run_it(name, &["--input", input]);
        let said = &run.json()["errors"][0]["message"];
        let said = said.as_str().unwrap_or_default();
        assert!(said.contains("list_roblox_studios"), "{name}: {run:?}");
    }
    daemon.stop();
}

/// Studio's server never answers for its list, so the probe's answer comes only when its time is up,
/// after 30 s. It still arrives, and what the server said before that doesn't make anything ready
/// (seen on a Mac with that server paused).
#[test]
fn doctor_waits_for_what_the_probe_says_of_a_list_that_never_came() {
    let env = Env::with_scenario("normal,never_answer=1:list_roblox_studios");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let args = ["doctor", "--json", "--project", &arg(project.path())];
    let run = env.cli_within(LONG_TIMEOUT, &args);
    assert_eq!(run.code, 8, "{run:?}");
    let report = run.json();
    let server = check(&report, "studio_server");
    assert_eq!(server["state"], "not_ready", "{server}");
    assert!(server["reason"].as_str().unwrap().contains("didn't answer"));
    nothing_that_needs_studio_is_ready(&report, "not_connected");
    let listed = check(&report, "studio_instances");
    let said = listed["reason"].as_str().unwrap();
    assert!(said.contains("Studio's MCP server didn't answer"), "{said}");
    // One next step for one problem: `connect` would only wait for the same list.
    let said = check(&report, "operations")["reason"].as_str().unwrap();
    assert!(said.contains("run `betterstudio doctor` again"), "{said}");
    assert!(!said.contains("betterstudio connect"), "{said}");
    every_problem_names_a_next_step(&report);
    daemon.stop();
}

/// Studio's server goes away when it is asked for the list.
#[test]
fn doctor_with_a_server_that_dies_doesnt_say_that_it_answers() {
    let env = Env::with_scenario("normal,die_on=list_roblox_studios");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let run = env.cli(&["doctor", "--json", "--project", &arg(project.path())]);
    assert_eq!(run.code, 8, "{run:?}");
    let report = run.json();
    assert_eq!(check(&report, "studio_server")["state"], "not_ready");
    nothing_that_needs_studio_is_ready(&report, "not_connected");
    every_problem_names_a_next_step(&report);
    daemon.stop();
}

/// A changed tool is the reason for what uses it, and for nothing else.
#[test]
fn doctor_with_a_changed_tool_and_no_studio_chosen_still_sees_that_studio_is_frozen() {
    let env = Env::with_scenario("tools_changed,playtest=frozen");
    let daemon = Foreground::start(&env);
    let project = project(AccessLevel::ReadWrite);
    let run = env.cli(&["doctor", "--json", "--project", &arg(project.path())]);
    assert_eq!(run.code, 8, "{run:?}");
    let report = run.json();
    for (name, reason) in [("studio.read", "contract"), ("rig.inspect", "busy")] {
        assert_eq!(operation(&report, name)["reason"], reason, "{name}");
    }
    daemon.stop();
}

/// Not having been able to look isn't the same as no Studio being open.
#[test]
fn doctor_in_a_stopping_daemon_doesnt_say_that_no_studio_is_open() {
    let project = connected_project();
    let run = stopped_while_listing(1, &["doctor", "--json", "--project", &arg(project.path())]);
    assert_eq!(run.code, 8, "{run:?}");
    let report = run.json();
    let listed = check(&report, "studio_instances");
    assert_eq!(listed["state"], "not_ready");
    let said = listed["reason"].as_str().unwrap();
    assert!(said.contains("daemon is stopping"), "{said}");
    let choice = check(&report, "studio_choice")["reason"].as_str().unwrap();
    assert!(choice.contains("not checked"), "{choice}");
    let server = check(&report, "studio_server");
    assert_eq!(server["state"], "not_ready", "{server}");
    assert!(server["reason"].as_str().unwrap().contains("not checked"));
    nothing_that_needs_studio_is_ready(&report, "not_connected");
    every_problem_names_a_next_step(&report);
}
