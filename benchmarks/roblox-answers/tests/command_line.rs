//! The command line from start to end, with a stand-in for the `claude` program.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use betterstudio_roblox_answers::run::RunFolder;

/// A folder with its own copy of the stand-in, so tests at the same time can't mix their modes.
struct Place(tempfile::TempDir);

impl Place {
    fn new(mode: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let fake = Path::new(env!("CARGO_BIN_EXE_betterstudio-fake-claude"));
        std::fs::copy(fake, dir.path().join(fake.file_name().unwrap())).unwrap();
        std::fs::write(dir.path().join("mode.txt"), mode).unwrap();
        let config = r#"{"mcpServers":{"look":{"command":"look"}}}"#;
        std::fs::write(dir.path().join("lookup.json"), config).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.path().join(name).to_str().unwrap().to_owned()
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let fake = Path::new(env!("CARGO_BIN_EXE_betterstudio-fake-claude"))
            .file_name()
            .unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_score-answers"));
        command.args(args);
        if !["check", "report"].contains(&args[0]) {
            command.arg("--claude").arg(self.0.path().join(fake));
        }
        command
            .env("ANTHROPIC_API_KEY", "a key")
            .env("CLAUDE_CODE_EFFORT_LEVEL", "low");
        command
    }
}

fn practice(file: &str) -> String {
    let folder: PathBuf = [env!("CARGO_MANIFEST_DIR"), "practice", file]
        .iter()
        .collect();
    folder.to_str().unwrap().to_owned()
}

fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr)
}

#[test]
fn a_practice_run_from_start_to_end() {
    let place = Place::new("");
    let (set, pages) = (practice("questions.json"), practice("pages.txt"));
    let (out, lookup) = (place.path("run"), place.path("lookup.json"));
    assert!(place.run(&["check", &set]).status.success());
    let ask = [
        "ask",
        &set,
        "--out",
        &out,
        "--pages",
        &pages,
        "--runs",
        "1",
        "--max-usd",
        "9",
        "--lookup",
        &lookup,
        "--lookup-tool",
        "mcp__look__knowledge",
    ];
    let asked = place.run(&ask);
    assert!(asked.status.success(), "{}", text(&asked));
    assert!(text(&asked).contains("30 of 30 answers"));
    let marked = place.run(&["mark", &out, "--max-usd", "9"]);
    assert!(marked.status.success(), "{}", text(&marked));
    let report = place.run(&["report", &out]);
    let report = text(&report);
    assert!(
        report.contains("Used the lookup                        15/15        0/15"),
        "{report}"
    );
    assert!(
        report.contains("NOT JUDGED: this is a practice set"),
        "{report}"
    );
    assert!(!report.contains("PRIVATE"));

    // No variable that could change who pays, or how hard the model thinks, got through.
    let given = std::fs::read_to_string(place.path("env.txt")).unwrap();
    assert!(given.contains("PATH"));
    assert!(!given.contains("ANTHROPIC") && !given.contains("EFFORT"));
    // What keeps one call within what is set aside for it did.
    for held in [
        "CLAUDE_CODE_MAX_OUTPUT_TOKENS=32000",
        "CLAUDE_CODE_MAX_RETRIES=0",
        "CLAUDE_CODE_DISABLE_NONSTREAMING_FALLBACK=1",
        "CLAUDE_CODE_NO_MODEL_FALLBACK=1",
        "CLAUDE_CODE_DISABLE_REFUSAL_FALLBACK=1",
        "DISABLE_COMPACT=1",
        "FORCE_PROMPT_CACHING_5M=1",
    ] {
        assert!(given.lines().any(|l| l == held), "{held}");
    }
}

/// Two searches, then the repeat, all in one folder.
#[test]
fn two_searches_from_start_to_end() {
    let place = Place::new("");
    let (set, pages) = (practice("questions.json"), practice("pages.txt"));
    let (out, first) = (place.path("run"), place.path("lookup.json"));
    let second = place.path("meaning.json");
    let config = |command: &str| {
        let env = serde_json::json!({"BETTERSTUDIO_DAEMON_ADDR": place.path(command)});
        let server = serde_json::json!({"command": command, "env": env});
        serde_json::json!({"mcpServers": {"look": server}}).to_string()
    };
    std::fs::write(&second, config("other")).unwrap();
    let ask = |more: &[&str]| {
        let ask = [
            "ask",
            &set,
            "--out",
            &out,
            "--pages",
            &pages,
            "--max-usd",
            "20",
        ];
        let lookup = ["--lookup", &first, "--lookup-tool", "mcp__look__knowledge"];
        place.run(&[&ask[..], &lookup, more].concat())
    };
    let refused = ask(&["--second-lookup", &second, "--lookup-only"]);
    assert_eq!(refused.status.code(), Some(2));
    let refused = text(&ask(&["--second-lookup", &first]));
    assert!(refused.contains("nothing to compare"), "{refused}");

    let two = ["--second-lookup", second.as_str()];
    // The first has no daemon of its own yet. Nothing was made or asked.
    let refused = text(&ask(&two));
    assert!(
        refused.contains("lookup: two searches need a daemon each"),
        "{refused}"
    );
    assert!(!Path::new(&out).exists() && !Path::new(&place.path("calls")).exists());
    std::fs::write(&first, config("look")).unwrap();
    let asked = text(&ask(&two));
    assert!(asked.contains("60 of 60 answers"), "{asked}");
    let repeat = ["repeat", &out, "--max-usd", "20"];
    let early = place.run(&repeat);
    assert!(!early.status.success() && text(&early).contains("full runs come first"));
    let marked = place.run(&["mark", &out, "--max-usd", "20"]);
    assert!(marked.status.success(), "{}", text(&marked));
    let repeated = place.run(&repeat);
    assert!(repeated.status.success(), "{}", text(&repeated));
    assert!(text(&repeated).contains("repeated answers are there"));
    let report = text(&place.run(&["report", &out]));
    for says in [
        "first: lookup, ",
        "second: meaning, ",
        "never changes the score",
    ] {
        assert!(report.contains(says), "{says}: {report}");
    }
    assert!(!report.contains("Not asked or marked yet"), "{report}");

    // The folder keeps to what it began with, and one side can be asked alone in another.
    assert!(text(&ask(&[])).contains("new folder"));
    let out = place.path("alone");
    let alone = [
        "ask",
        &set,
        "--out",
        &out,
        "--max-usd",
        "20",
        "--lookup-only",
    ];
    let lookup = ["--lookup", &first, "--lookup-tool", "mcp__look__knowledge"];
    let alone = text(&place.run(&[&alone[..], &lookup].concat()));
    assert!(alone.contains("30 of 30 answers"), "{alone}");
}

#[test]
fn anything_but_a_plan_is_refused_before_any_call() {
    let set = practice("questions.json");
    let known = practice("known-answers.json");
    for mode in ["api key", "signed out", "other provider"] {
        let place = Place::new(mode);
        let out = place.path("run");
        for args in [
            &["ask", &set, "--out", &out, "--max-usd", "9"][..],
            &["mark", &out, "--max-usd", "9"],
            &["try-marker", &set, &known, "--max-usd", "9"],
        ] {
            let refused = text(&place.run(args));
            assert!(
                refused.contains("isn't signed in to a Claude plan"),
                "{mode}: {refused}"
            );
        }
        let log = std::fs::read(Path::new(&out).join("log.jsonl")).unwrap();
        assert!(log.is_empty(), "{mode}");
    }
}

/// Stopped again and again, a command still can't pass the limit: calls it never saw the end of
/// count in full.
#[test]
fn stopping_a_command_doesnt_hide_what_it_spent() {
    let place = Place::new("slow");
    let (set, out) = (practice("questions.json"), place.path("run"));
    let ask = ["ask", &set, "--out", &out, "--max-usd", "18"];
    let log = Path::new(&out).join("log.jsonl");
    let started = || std::fs::read_to_string(&log).map_or(0, |text| text.lines().count());
    // Each time it is stopped during its first call.
    for wanted in 1..=6 {
        let mut asking = place
            .command(&ask)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while started() < wanted && std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        asking.kill().unwrap();
        asking.wait().unwrap();
        assert_eq!(started(), wanted);
    }
    let report = text(&place.run(&["report", &out]));
    assert!(
        report.contains("6 calls whose cost isn't known"),
        "{report}"
    );
    let refused = text(&place.run(&ask));
    assert!(refused.contains("Stopped at the money limit"), "{refused}");
    assert_eq!(started(), 6);
}

/// The same with several calls running: each of them counts in full.
#[test]
fn stopping_several_calls_counts_each_of_them() {
    let place = Place::new("slow after one");
    let (set, out) = (practice("questions.json"), place.path("run"));
    let mut asking = place
        .command(&["ask", &set, "--out", &out, "--max-usd", "50", "--jobs", "4"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let log = Path::new(&out).join("log.jsonl");
    let lines = || std::fs::read_to_string(&log).map_or(0, |text| text.lines().count());
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    // The first call's start and end, and four starts.
    while lines() < 6 && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    asking.kill().unwrap();
    asking.wait().unwrap();
    assert_eq!(lines(), 6);
    let report = text(&place.run(&["report", &out]));
    assert!(
        report.contains("4 calls whose cost isn't known (the limit counts them as $11."),
        "{report}"
    );
}

/// Every way a call can end, with every kind of cost it can report. What is counted is never less
/// than Claude Code reported, nor less than the most a call can cost when the report isn't sure. A
/// report above that most ends everything.
#[test]
fn however_a_call_ends_enough_is_counted() {
    // How it ends, whether a cost of $0 is believed, and whether one of $0.50 is.
    let ends = [
        ("well", false, true),
        ("at its limit", false, true),
        ("wrong format", false, true),
        ("turned away", true, true),
        ("timed out", false, false),
        ("error", false, false),
        ("service error", false, false),
        ("own error", false, false),
        ("broke off", false, false),
        ("stopped", false, false),
        ("never ended", false, false),
        ("still asking", false, false),
        ("no reply", false, false),
        ("late reply", false, false),
        ("not text", false, false),
    ];
    let (set, known) = (practice("questions.json"), practice("known-answers.json"));
    for (how, zero, half) in ends {
        for (reported, believed) in [(0.0, zero), (0.5, half), (40.0, true)] {
            let case = format!("{how}, ${reported}");
            let place = Place::new(&format!("ends {how} {reported}"));
            let calls = || {
                let calls = std::fs::read_to_string(place.path("calls"));
                calls.unwrap_or_default().lines().count()
            };
            let out = place.path("run");
            let ask = ["ask", &set, "--out", &out, "--max-usd", "100"];
            let one_by_one = [&ask[..], &["--jobs", "1"]].concat();
            let asked = text(&place.run(&one_by_one));
            let n = calls();
            let results = RunFolder::open(Path::new(&out)).unwrap().results().unwrap();
            let counted = results.counted_usd();
            assert!(counted + 1e-9 >= n as f64 * reported, "{case}: ${counted}");
            if believed {
                assert!((counted - n as f64 * reported).abs() < 1e-9, "{case}");
                assert_eq!(results.unknown_costs, 0, "{case}");
            } else {
                assert!(n == 3 && counted > 3.0 * 2.79, "{case}: ${counted}");
                assert_eq!(results.unknown_costs, 3, "{case}");
            }

            let tried = ["try-marker", &set, &known, "--max-usd", "100"];
            let before = calls();
            let tried = place.run(&tried);
            let (passed, tried, n) = (tried.status.success(), text(&tried), calls() - before);
            assert!(!passed, "{case}: {tried}");
            let cost = if believed { n as f64 * reported } else { 0.0 };
            assert!(
                tried.contains(&format!("Cost: ${cost:.2}")),
                "{case}: {tried}"
            );
            if !believed {
                assert_eq!(n, 3, "{case}");
                assert!(tried.contains("3 calls whose cost isn't known (count them as $8."));
                assert!(
                    tried.contains("Stopped: Claude Code didn't say all"),
                    "{tried}"
                );
            }

            if reported == 40.0 {
                assert_eq!((results.overspent, n), (1, 1), "{case}");
                for said in [&asked, &tried] {
                    assert!(
                        said.contains("a call cost $40.00, more than"),
                        "{case}: {said}"
                    );
                }
                let before = calls();
                let again = text(&place.run(&ask));
                assert!(again.contains("overspend-checked.txt"), "{case}: {again}");
                assert_eq!(calls(), before, "{case}");
            }
        }
    }
}

/// Failures that cost nothing stop the marker trial too.
#[test]
fn the_marker_trial_stops_after_ten_failures() {
    let place = Place::new("ends turned away 0");
    let (set, known) = (practice("questions.json"), practice("known-answers.json"));
    let tried = text(&place.run(&["try-marker", &set, &known, "--max-usd", "100"]));
    assert!(tried.contains("Stopped: too many calls failed"), "{tried}");
    let calls = std::fs::read_to_string(place.path("calls")).unwrap();
    assert_eq!(calls.lines().count(), 10);
}

/// A limit that is just enough is named as such, and is enough.
#[test]
fn the_limit_it_names_is_enough() {
    let place = Place::new("no end");
    let (set, out) = (practice("questions.json"), place.path("run"));
    let ask = |max: &str| {
        text(&place.run(&["ask", &set, "--out", &out, "--max-usd", max, "--jobs", "1"]))
    };
    let mut max = "2".to_owned();
    for calls in 0..3 {
        let said = ask(&max);
        let named = said.split("a --max-usd of at least ").nth(1);
        let named = named.unwrap_or_else(|| panic!("{calls} calls: {said}"));
        max = named
            .split_whitespace()
            .next()
            .unwrap()
            .trim_end_matches('.')
            .to_owned();
        let results = RunFolder::open(Path::new(&out)).unwrap().results().unwrap();
        assert_eq!(results.unknown_costs, calls);
    }
}

#[test]
fn a_call_that_ends_early_counts_its_whole_limit() {
    let place = Place::new("no end");
    let (set, out) = (practice("questions.json"), place.path("run"));
    let asked = place.run(&["ask", &set, "--out", &out, "--max-usd", "6"]);
    assert!(!asked.status.success());
    assert!(
        text(&asked).contains("Stopped at the money limit"),
        "{}",
        text(&asked)
    );
    let report = text(&place.run(&["report", &out]));
    assert!(
        report.contains("2 calls whose cost isn't known"),
        "{report}"
    );
}

#[test]
fn the_marker_trial_shows_its_cost_and_disagreements() {
    let place = Place::new("");
    let (set, known) = (practice("questions.json"), practice("known-answers.json"));
    let tried = place.run(&["try-marker", &set, &known, "--max-usd", "4"]);
    // The stand-in marker says yes to nearly everything, so it can't be right about all of them.
    assert!(!tried.status.success());
    let tried = text(&tried);
    assert!(
        tried.contains("NOT AS IT SHOULD BE") && tried.contains("Cost: $0.28"),
        "{tried}"
    );
}

/// Whatever the cap on one call rests on, a call that passes it ends everything.
#[test]
fn a_call_that_cost_more_than_it_can_stops_the_command() {
    let place = Place::new("costly");
    let (set, out) = (practice("questions.json"), place.path("run"));
    let ask = ["ask", &set, "--out", &out, "--max-usd", "50", "--jobs", "1"];
    let asked = text(&place.run(&ask));
    assert!(asked.contains("a call cost $4.00, more than"), "{asked}");
    let report = text(&place.run(&["report", &out]));
    assert!(report.contains("Cost: $4.00\n"), "{report}");
    let known = practice("known-answers.json");
    let tried = text(&place.run(&["try-marker", &set, &known, "--max-usd", "50"]));
    assert!(
        tried.contains("a call cost $4.00, more than") && tried.contains("Cost: $4.00\n"),
        "{tried}"
    );
    assert!(!tried.contains("stopped at the money limit"), "{tried}");
}

/// Claude Code would ask for another reply after one that broke off, and not count all of the first.
#[test]
fn a_reply_that_breaks_off_ends_the_call_and_counts_in_full() {
    let place = Place::new("cut");
    let (set, out) = (practice("questions.json"), place.path("run"));
    let ask = ["ask", &set, "--out", &out, "--max-usd", "50"];
    let started = std::time::Instant::now();
    let asked = text(&place.run(&[&ask[..], &["--jobs", "1"]].concat()));
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    assert!(!Path::new(&place.path("went on")).exists());
    assert!(asked.contains("a reply broke off"), "{asked}");
    // Each counts in full, so it stops after three, and says to look before going on.
    assert!(asked.contains("Find out why first"), "{asked}");
    let report = text(&place.run(&["report", &out]));
    assert!(
        report.contains("3 calls whose cost isn't known (the limit counts them as $8."),
        "{report}"
    );
}

#[test]
fn a_run_shows_its_progress_and_what_stopping_costs() {
    let place = Place::new("");
    let (set, out) = (practice("questions.json"), place.path("run"));
    // One at a time, because the line of one question can hold what the next one cost already.
    let ask = ["ask", &set, "--out", &out, "--max-usd", "9", "--jobs", "1"];
    let asked = text(&place.run(&ask));
    assert!(asked.contains("counts as the most it can cost"), "{asked}");
    assert!(
        asked.contains("15 of 30 done, $0.15 counted") && asked.contains("30 of 30 done, $0.30"),
        "{asked}"
    );
    // Never a limit that would be refused.
    let place = Place::new("no end");
    let stopped = |max| {
        let out = place.path(max);
        text(&place.run(&["ask", &set, "--out", &out, "--max-usd", max]))
    };
    assert!(stopped("2").contains("needs a --max-usd of at least 2."));
}

/// Without a price, or with a Claude Code that wasn't tested, what a call can cost isn't known.
#[test]
fn a_call_that_cant_be_capped_is_refused() {
    let (set, known) = (practice("questions.json"), practice("known-answers.json"));
    let place = Place::new("old");
    let out = place.path("run");
    let ask = ["ask", &set, "--out", &out, "--max-usd", "50"];
    let refused = text(&place.run(&ask));
    assert!(refused.contains("needs Claude Code 2.1.357"), "{refused}");
    let place = Place::new("");
    let out = place.path("run");
    for args in [
        &["ask", &set, "--out", &out][..],
        &["try-marker", &set, &known],
    ] {
        let more = ["--max-usd", "50", "--model", "claude-other-1"];
        let refused = text(&place.run(&[args, &more].concat()));
        assert!(refused.contains("can cost isn't known"), "{refused}");
    }
    assert!(!Path::new(&out).exists());
}

#[test]
fn a_limit_that_isnt_one_is_refused() {
    let place = Place::new("");
    let (set, out) = (practice("questions.json"), place.path("run"));
    for max in ["nan", "inf", "0", "101"] {
        let refused = place.run(&["ask", &set, "--out", &out, "--max-usd", max]);
        assert!(
            text(&refused).contains("money limit must be"),
            "{}",
            text(&refused)
        );
    }
    let many = place.run(&["ask", &set, "--out", &out, "--max-usd", "1", "--jobs", "99"]);
    assert_eq!(many.status.code(), Some(2));
    assert_eq!(
        place.run(&["ask", &set, "--out", &out]).status.code(),
        Some(2)
    );
}
