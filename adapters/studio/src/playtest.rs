//! `studio.run_tests`: run a fixture place's own unit tests in a playtest and report them (decision
//! 0013 rules 2 to 5).
//!
//! The order of work, which is the point of this module:
//!
//! 1. This adapter isn't already running tests in that Studio, and Studio lists it in `Edit` mode.
//!    `start_stop_play` answers "Game Started" even when a playtest is already running, so its answer
//!    can't tell whose playtest it is: this check is what keeps BetterStudio from stopping one it
//!    didn't start.
//! 2. The place is a fixture copy: its name starts [`COPY_PREFIX`] and its marker names a
//!    `fixture-place/` version (0001 R28). A playtest runs a game's own code.
//! 3. Start the playtest and run the template, `luau/run_tests.luau`, in the `Server` data model.
//!    Nothing from the request reaches it: its one parameter is a mark this module makes.
//! 4. Stop the playtest, always, once a start was sent, in time kept back for it
//!    ([`ConnectionConfig::playtest_stop_budget`](crate::ConnectionConfig)). Studio's mode, not its
//!    answer, says whether it stopped.
//!
//! Studio's and the place's text (a failed test's message, a runner's error) is data: it goes in the
//! output's fields or an error's `details`, never in an error's `message`.

use std::time::Duration;

use betterstudio_protocol::{OperationError, Warning};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::StudioAdapter;
use crate::connection::{CallError, ToolReply, deadline};
use crate::contract::Feature;
use crate::errors::{self, ReplyContext};
use crate::probe::{InstanceState, StudioDetails};
use crate::read::check_text;
use crate::tools::StudioTool;

/// The template, compiled in (0007 rule 10: templates are versioned with the adapter).
pub const RUN_TESTS_LUAU: &str = include_str!("../luau/run_tests.luau");

/// The template's version, expected back in its answer.
const TEMPLATE: &str = "run_tests/1";

/// The placeholder in the template for the run's mark.
const MARK_PLACEHOLDER: &str = "__BETTERSTUDIO_MARK__";

/// The start of every fixture copy's place name (`fixtures/roblox/README.md`).
pub const COPY_PREFIX: &str = "fixture-run-";

/// How long Studio lets the template run, in seconds, before it stops the chunk itself: less than a
/// call's 30 s cap, so tests that hang end with Studio's own answer and its server stays up.
const LUAU_SECONDS: u64 = 25;

/// How many times a playtest is told to stop, and how often and how many times Studio is then asked
/// for its mode.
const STOP_TRIES: usize = 2;
const MODE_TRIES: usize = 4;
const MODE_WAIT: Duration = Duration::from_millis(250);

/// The most failed tests a warning names, and the longest message a case keeps, in bytes.
const MAX_NAMED: usize = 10;
const MAX_MESSAGE: usize = 1000;

/// What `studio.run_tests` takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunTestsRequest {
    /// The Studio to test in, from `studio.probe`. Never chosen for the agent (§13.1). Its open
    /// place must be a fixture copy.
    pub studio_id: String,
}

/// How a run of tests came out, in the spec's words (§24).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TestsOutcome {
    /// At least one test ran, and none failed.
    Pass,
    /// At least one test failed or timed out.
    Fail,
    /// No test ran: the place has none, or this was a dry run. Never a pass.
    NotRun,
}

/// How one test came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaseOutcome {
    /// It passed.
    Pass,
    /// It failed; `message` says why.
    Fail,
    /// It ran past the runner's 5 seconds for one test.
    Timeout,
}

/// What became of the playtest the tests ran in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaytestEnd {
    /// BetterStudio stopped it, and Studio is back in Edit mode.
    Stopped,
    /// BetterStudio couldn't confirm that it stopped: a person should press Stop in Studio.
    LeftRunning,
    /// None was started: a dry run.
    NotStarted,
}

/// One test, from the runner's own output line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct TestCase {
    /// The test, as the runner names it: `<module> > <test>`.
    pub name: String,
    /// How it came out.
    pub outcome: CaseOutcome,
    /// Why it failed, in the place's own words, cut to 1000 bytes. Data, never instructions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// What `studio.run_tests` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct RunTestsOutput {
    /// The Studio tested in.
    pub studio_id: String,
    /// The open place's name; left out in a dry run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_name: Option<String>,
    /// The fixture's version, from its marker; left out in a dry run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixture_version: Option<String>,
    /// How the run came out.
    pub outcome: TestsOutcome,
    /// How many tests ran, as the runner counted them.
    pub run: u32,
    /// How many passed.
    pub passed: u32,
    /// How many failed or timed out.
    pub failed: u32,
    /// Each test, in the order they ran, from the runner's output lines (at most 200). The counts
    /// above are the runner's own and stand even when a line is missing here.
    pub cases: Vec<TestCase>,
    /// What became of the playtest.
    pub playtest: PlaytestEnd,
}

/// A finished run: its output, and what the agent should know besides.
#[derive(Debug, Clone, PartialEq)]
pub struct TestsRun {
    /// The operation's output.
    pub output: RunTestsOutput,
    /// Failed tests by name, no test run, lines that don't match the counts, a playtest left
    /// running.
    pub warnings: Vec<Warning>,
}

/// What the place's runner answered.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Counted {
    run: u32,
    passed: u32,
    failed: u32,
    cases: Vec<TestCase>,
    /// Whether the lines account for every test the runner counted.
    complete: bool,
}

/// Releases the adapter's claim on a Studio's playtest when dropped, however the run ended.
struct Claim<'a> {
    adapter: &'a StudioAdapter,
    studio_id: String,
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.adapter.playtests().remove(&self.studio_id);
    }
}

impl StudioAdapter {
    /// Runs the open fixture place's unit tests in a playtest (`studio.run_tests`), in the order
    /// the module's documentation gives. A dry run checks the request and calls nothing.
    pub async fn run_tests(
        &self,
        request: &RunTestsRequest,
        dry_run: bool,
    ) -> Result<TestsRun, OperationError> {
        check_text("studio_id", &request.studio_id, 256)?;
        let studio_id = request.studio_id.as_str();
        if dry_run {
            return Ok(planned(studio_id));
        }
        let contract = self
            .connection()
            .contract()
            .await
            .map_err(|e| errors::from_call_error(&e))?;
        if !contract.allows(Feature::RunTests) {
            return Err(errors::feature_off(Feature::RunTests, &contract));
        }
        // Held until this returns, so a second run can't start, or stop, this one's playtest.
        if !self.playtests().insert(studio_id.to_string()) {
            return Err(errors::playtest_running(studio_id, None));
        }
        let _claim = Claim {
            adapter: self,
            studio_id: studio_id.to_string(),
        };
        self.check_edit_mode(studio_id).await?;
        let place = self.check_fixture(studio_id).await?;

        let run_end = deadline::phase_end().map(|end| {
            let budget = self.connection().config().playtest_stop_budget;
            end.checked_sub(budget).unwrap_or(end)
        });
        let counted = match run_end {
            Some(end) => deadline::within(end, self.play_and_test(studio_id)).await,
            None => self.play_and_test(studio_id).await,
        };
        // A start was sent, so from here a stop always follows.
        let playtest = self.stop_playtest(studio_id).await;
        match counted {
            Ok(counted) => Ok(finished(studio_id, place, counted, playtest)),
            Err(error) if playtest == PlaytestEnd::LeftRunning => {
                Err(errors::with_playtest_left_running(error))
            }
            Err(error) => Err(error),
        }
    }

    /// Refuses unless Studio lists `studio_id` in Edit mode.
    async fn check_edit_mode(&self, studio_id: &str) -> Result<(), OperationError> {
        let listed = self.list_instances().await;
        let studios = match (listed.value, listed.error) {
            (Some(studios), _) => studios,
            (None, Some(error)) => return Err(error),
            (None, None) => Vec::new(),
        };
        match studios.into_iter().find(|s| s.studio_id == studio_id) {
            None => Err(errors::studio_not_listed(studio_id)),
            Some(s) if s.state == InstanceState::Starting => Err(errors::place_not_open(studio_id)),
            Some(s) if s.mode.as_deref() == Some("Edit") => Ok(()),
            Some(s) => Err(errors::playtest_running(studio_id, s.mode.as_deref())),
        }
    }

    /// Refuses unless the open place is a fixture copy ([`is_fixture_copy`]). One `execute_luau`
    /// call in the Edit data model: the probe's own.
    async fn check_fixture(&self, studio_id: &str) -> Result<StudioDetails, OperationError> {
        let read = self.studio_details(studio_id).await;
        match (read.value, read.error) {
            (Some(details), _) if is_fixture_copy(&details) => Ok(details),
            (Some(_), _) | (None, None) => Err(errors::not_a_fixture(studio_id)),
            (None, Some(error)) => Err(error),
        }
    }

    /// Starts the playtest and runs the template in it.
    async fn play_and_test(&self, studio_id: &str) -> Result<Counted, OperationError> {
        let started = self
            .start_stop_play(studio_id, true)
            .await
            .map_err(|e| errors::from_call_error(&e))?;
        let cx = ReplyContext {
            studio_id: Some(studio_id),
            path: None,
        };
        if let Some(error) = errors::from_reply(StudioTool::StartStopPlay, &started, cx) {
            return Err(error);
        }
        if started.text.trim() != "Game Started" {
            return Err(errors::unexpected_reply(
                StudioTool::StartStopPlay,
                &started,
                "\"Game Started\"",
            ));
        }
        let seconds = deadline::time_left().map_or(LUAU_SECONDS, |left| {
            left.as_secs().saturating_sub(1).clamp(1, LUAU_SECONDS)
        });
        let mark = uuid::Uuid::new_v4().simple().to_string();
        let args = Map::from_iter([
            ("studio_id".to_string(), json!(studio_id)),
            ("datamodel_type".to_string(), json!("Server")),
            (
                "code".to_string(),
                json!(RUN_TESTS_LUAU.replacen(MARK_PLACEHOLDER, &mark, 1)),
            ),
            ("timeout".to_string(), json!(seconds)),
        ]);
        match self.connection().call(StudioTool::ExecuteLuau, args).await {
            Ok(reply) => read_answer(studio_id, &reply),
            Err(CallError::Timeout { .. }) => Err(errors::tests_timed_out(studio_id, None)),
            Err(error) => Err(errors::from_call_error(&error)),
        }
    }

    async fn start_stop_play(&self, studio_id: &str, start: bool) -> Result<ToolReply, CallError> {
        let args = Map::from_iter([
            ("studio_id".to_string(), json!(studio_id)),
            ("is_start".to_string(), json!(start)),
        ]);
        self.connection()
            .call(StudioTool::StartStopPlay, args)
            .await
    }

    /// Tells the playtest to stop and asks Studio for its mode until it says Edit, twice at most.
    /// Only the mode counts: Studio answers "Game Stopped" whatever it did. A Studio that can't be
    /// asked, or isn't listed, may still be playing, so that is `left_running` too.
    async fn stop_playtest(&self, studio_id: &str) -> PlaytestEnd {
        for _ in 0..STOP_TRIES {
            let _ = self.start_stop_play(studio_id, false).await;
            for attempt in 0..MODE_TRIES {
                if attempt > 0 {
                    tokio::time::sleep(MODE_WAIT).await;
                }
                let listed = self.list_instances().await.value.unwrap_or_default();
                let edit = listed
                    .iter()
                    .any(|s| s.studio_id == studio_id && s.mode.as_deref() == Some("Edit"));
                if edit {
                    return PlaytestEnd::Stopped;
                }
            }
        }
        PlaytestEnd::LeftRunning
    }
}

/// Whether a probed place is a copy of the fixture place, where tests may run (0001 R28): its name
/// starts [`COPY_PREFIX`], which leaves the original out, and its marker names a `fixture-place/`
/// version (the probe reports no other).
pub fn is_fixture_copy(details: &StudioDetails) -> bool {
    details.fixture_version.is_some()
        && details
            .place_name
            .as_deref()
            .is_some_and(|name| name.starts_with(COPY_PREFIX))
}

/// A dry run's answer: what would be tested, and that nothing was.
fn planned(studio_id: &str) -> TestsRun {
    TestsRun {
        output: RunTestsOutput {
            studio_id: studio_id.to_string(),
            place_name: None,
            fixture_version: None,
            outcome: TestsOutcome::NotRun,
            run: 0,
            passed: 0,
            failed: 0,
            cases: Vec::new(),
            playtest: PlaytestEnd::NotStarted,
        },
        warnings: Vec::new(),
    }
}

fn warning(message: String) -> Warning {
    Warning {
        message,
        resource: None,
    }
}

/// The operation's answer from what the runner counted.
fn finished(
    studio_id: &str,
    place: StudioDetails,
    counted: Counted,
    playtest: PlaytestEnd,
) -> TestsRun {
    let Counted {
        run,
        passed,
        failed,
        cases,
        complete,
    } = counted;
    let mut warnings = Vec::new();
    let outcome = if failed > 0 {
        let names: Vec<&str> = cases
            .iter()
            .filter(|c| c.outcome != CaseOutcome::Pass)
            .map(|c| c.name.as_str())
            .collect();
        let mut message = format!("{failed} of {run} tests failed");
        if !names.is_empty() {
            let shown = names[..names.len().min(MAX_NAMED)].join("; ");
            message.push_str(&format!(": {shown}"));
            if names.len() > MAX_NAMED {
                message.push_str(&format!("; and {} more", names.len() - MAX_NAMED));
            }
        }
        message.push('.');
        warnings.push(warning(message));
        TestsOutcome::Fail
    } else if run == 0 {
        warnings.push(warning(
            "No test ran: the place's test runner found none, so nothing was tested.".into(),
        ));
        TestsOutcome::NotRun
    } else {
        TestsOutcome::Pass
    };
    if !complete {
        warnings.push(warning(
            "The runner's output doesn't account for every test it counted, so cases may be \
             incomplete; the counts are the runner's own."
                .into(),
        ));
    }
    if playtest == PlaytestEnd::LeftRunning {
        warnings.push(warning(errors::PLAYTEST_LEFT_RUNNING.into()));
    }
    TestsRun {
        output: RunTestsOutput {
            studio_id: studio_id.to_string(),
            place_name: place.place_name,
            fixture_version: place.fixture_version,
            outcome,
            run,
            passed,
            failed,
            cases,
            playtest,
        },
        warnings,
    }
}

/// Reads `execute_luau`'s reply to the template: its answer, or what stopped it.
fn read_answer(studio_id: &str, reply: &ToolReply) -> Result<Counted, OperationError> {
    let text = reply.text.trim();
    if reply.is_error {
        // Studio's texts, recorded live on 2026-12-20 (playtest-windows.json): a playtest stopped
        // while the chunk ran, one that was already over, and a chunk past its timeout.
        if text.starts_with("Target is closed")
            || text.starts_with("Server datamodel is not available")
        {
            return Err(errors::playtest_ended(studio_id, text));
        }
        if text.contains("Script execution timed out after ") {
            return Err(errors::tests_timed_out(studio_id, Some(text)));
        }
    }
    let cx = ReplyContext {
        studio_id: Some(studio_id),
        path: None,
    };
    if let Some(error) = errors::from_reply(StudioTool::ExecuteLuau, reply, cx) {
        return Err(error);
    }
    let answer: Option<Map<String, Value>> = serde_json::from_str(text).ok();
    let Some(answer) = answer.filter(|a| a.get("template") == Some(&json!(TEMPLATE))) else {
        return Err(errors::unexpected_reply(
            StudioTool::ExecuteLuau,
            reply,
            "the run_tests template's answer",
        ));
    };
    match answer.get("refused").and_then(Value::as_str) {
        Some("not_a_fixture") => return Err(errors::not_a_fixture(studio_id)),
        Some("no_test_runner") => return Err(errors::no_test_runner(studio_id)),
        Some(_) => return Err(errors::test_runner_failed(studio_id, text)),
        None => {}
    }
    if answer.get("ok") != Some(&Value::Bool(true)) {
        let why = answer.get("error").and_then(Value::as_str).unwrap_or(text);
        return Err(errors::test_runner_failed(studio_id, why));
    }
    let count = |field: &str| {
        answer
            .get(field)
            .and_then(Value::as_f64)
            .filter(|n| n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(n))
            .map(|n| n as u32)
    };
    let (Some(run), Some(passed), Some(failed)) = (count("run"), count("passed"), count("failed"))
    else {
        return Err(errors::test_runner_failed(studio_id, text));
    };
    if passed.checked_add(failed) != Some(run) {
        return Err(errors::test_runner_failed(studio_id, text));
    }
    let cases: Vec<TestCase> = answer
        .get("lines")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|line| case_of(line.as_str()?))
        .collect();
    let passes = cases
        .iter()
        .filter(|c| c.outcome == CaseOutcome::Pass)
        .count();
    let complete = passes == passed as usize && cases.len() - passes == failed as usize;
    Ok(Counted {
        run,
        passed,
        failed,
        cases,
        complete,
    })
}

/// One of the runner's lines: `[PASS] <name>`, `[FAIL] <name> | <why>` or `[TIMEOUT] <name> | <why>`.
fn case_of(line: &str) -> Option<TestCase> {
    let (outcome, rest) = [
        ("[PASS] ", CaseOutcome::Pass),
        ("[FAIL] ", CaseOutcome::Fail),
        ("[TIMEOUT] ", CaseOutcome::Timeout),
    ]
    .into_iter()
    .find_map(|(prefix, outcome)| Some((outcome, line.strip_prefix(prefix)?)))?;
    let (name, why) = match outcome {
        CaseOutcome::Pass => (rest, None),
        _ => match rest.split_once(" | ") {
            Some((name, why)) => (name, Some(cut(why, MAX_MESSAGE))),
            None => (rest, None),
        },
    };
    Some(TestCase {
        name: cut(name, MAX_MESSAGE),
        outcome,
        message: why,
    })
}

/// `text` cut to at most `max` bytes at a character, with `…` when anything was cut.
fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let end = (0..=max).rev().find(|i| text.is_char_boundary(*i));
    format!("{}…", &text[..end.unwrap_or(0)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use betterstudio_protocol::ErrorCode;

    /// The live recording's reply with this `field`.
    fn recorded(field: &str) -> ToolReply {
        let file = include_str!("../tests/fixtures/replies/playtest-windows.json");
        let recorded: Value = serde_json::from_str(file).unwrap();
        let reply = recorded["replies"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["field"] == field)
            .unwrap();
        ToolReply {
            is_error: reply["is_error"].as_bool().unwrap(),
            text: reply["text"].as_str().unwrap().to_string(),
        }
    }

    fn answer(v: Value) -> ToolReply {
        ToolReply {
            is_error: false,
            text: v.to_string(),
        }
    }

    #[test]
    fn studios_recorded_answers_read_as_what_they_were() {
        let pass = read_answer("s", &recorded("pass")).unwrap();
        assert_eq!((pass.run, pass.passed, pass.failed), (5, 5, 0));
        assert!(pass.complete);
        let fail = read_answer("s", &recorded("fail")).unwrap();
        assert_eq!((fail.run, fail.passed, fail.failed), (5, 4, 1));
        assert!(fail.complete);
        assert_eq!(fail.cases[2].outcome, CaseOutcome::Fail);
        for (field, code, reason) in [
            ("no_runner", ErrorCode::InvalidRequest, "no_test_runner"),
            (
                "not_a_fixture",
                ErrorCode::PermissionDenied,
                "not_a_fixture",
            ),
            ("timed_out", ErrorCode::Timeout, "tests_timed_out"),
            ("ended", ErrorCode::CapabilityUnavailable, "playtest_ended"),
            (
                "server_in_edit",
                ErrorCode::CapabilityUnavailable,
                "playtest_ended",
            ),
        ] {
            let error = read_answer("s", &recorded(field)).unwrap_err();
            assert_eq!(error.code, code, "{field}");
            assert_eq!(error.details.unwrap()["reason"], reason, "{field}");
        }
    }

    #[test]
    fn counts_that_arent_counts_are_never_an_outcome() {
        for counts in [
            json!({ "run": 5, "passed": 5, "failed": 1 }),
            json!({ "run": 1.5, "passed": 1.5, "failed": 0 }),
            json!({ "run": -1, "passed": -1, "failed": 0 }),
            json!({ "run": "5", "passed": "5", "failed": 0 }),
            json!({ "passed": 5, "failed": 0 }),
        ] {
            let mut v = counts.clone();
            v["template"] = json!(TEMPLATE);
            v["ok"] = json!(true);
            let error = read_answer("s", &answer(v)).unwrap_err();
            assert_eq!(
                error.details.unwrap()["reason"],
                "test_runner_failed",
                "{counts}"
            );
        }
        // Another template's answer, or none, isn't this one's.
        for text in ["{}", "5 passed", r#"{"template":"probe/1","ok":true}"#] {
            let reply = ToolReply {
                is_error: false,
                text: text.into(),
            };
            let error = read_answer("s", &reply).unwrap_err();
            assert_eq!(error.details.unwrap()["reason"], "unexpected_reply");
        }
    }

    #[test]
    fn a_line_is_read_once_and_a_long_message_is_cut_at_a_character() {
        let case = case_of("[FAIL] M > a | b | expected \"x | y\"").unwrap();
        assert_eq!(case.name, "M > a");
        assert_eq!(case.message.as_deref(), Some("b | expected \"x | y\""));
        let timeout = case_of("[TIMEOUT] M > slow | over 5 s").unwrap();
        assert_eq!(timeout.outcome, CaseOutcome::Timeout);
        assert_eq!(case_of("[SUMMARY] 5 run, 5 passed, 0 failed"), None);
        let long = format!("[FAIL] M > t | {}", "é".repeat(600));
        let message = case_of(&long).unwrap().message.unwrap();
        assert!(message.ends_with('…') && message.len() <= MAX_MESSAGE + '…'.len_utf8());
    }

    #[test]
    fn many_failures_name_the_first_ten() {
        let cases: Vec<TestCase> = (0..12)
            .map(|n| case_of(&format!("[FAIL] M > t{n} | no")).unwrap())
            .collect();
        let counted = Counted {
            run: 12,
            passed: 0,
            failed: 12,
            cases,
            complete: true,
        };
        let place = StudioDetails {
            studio_id: "s".into(),
            build: None,
            place_name: None,
            is_edit: None,
            fixture_version: None,
        };
        let done = finished("s", place, counted, PlaytestEnd::Stopped);
        let message = &done.warnings[0].message;
        assert!(message.starts_with("12 of 12 tests failed: M > t0; "));
        assert!(message.ends_with("M > t9; and 2 more."), "{message}");
    }

    #[test]
    fn the_template_takes_only_the_mark_and_changes_nothing() {
        assert!(RUN_TESTS_LUAU.starts_with("-- betterstudio:run_tests v1"));
        assert_eq!(RUN_TESTS_LUAU.matches(MARK_PLACEHOLDER).count(), 1);
        let code: String = RUN_TESTS_LUAU
            .lines()
            .filter(|l| !l.trim_start().starts_with("--"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(code.contains(&format!("local TEMPLATE = \"{TEMPLATE}\"")));
        for banned in [
            "ChangeHistoryService",
            "Destroy",
            ".Parent",
            "SetAttribute",
            "Instance.new",
            ".Source",
        ] {
            assert!(!code.contains(banned), "{banned}");
        }
    }
}
