//! The 1.7 live diagnostic (roadmap 1.7 plan, Phase 2.1): what real Studio does when the
//! connection to it goes away, so decision 0010's reconnect rules (9–15) are built on facts.
//! `live_reconnect_diagnostic` is `#[ignore = "needs live Studio"]`: run it only as
//! `roadmap/plans/phase-1-conflict-reconnect/evidence/DIAGNOSTIC.md` says, from a terminal, with
//! a `fixture-run-*` copy of `fixtures/roblox/fixture-place.rbxlx` open and Studio's MCP server
//! on. It pauses for the person at each break.
//!
//! The questions, one JSON file each in `BETTERSTUDIO_DIAG_OUT`:
//! - **D1** `StudioMCP` killed (by the adapter's own process handle): does the next call start a
//!   new server, see the same `studio_id`, the same `uniqueId`, the same values and revision?
//! - **D2** the MCP server turned off and on in Studio: what do calls answer while it is off, and
//!   is everything the same after?
//! - **D3** the place closed and reopened: a new `studio_id`? The same `uniqueId`s? What does the
//!   old `studio_id` answer?
//! - **D4** a write cut off right after its request was written to the server: did it land? How
//!   many undo steps did it leave?
//! - **D5** a write cut off 2 s after sending, by when Studio has usually answered: is "answered
//!   but not received" a real case?
//! - **D6** timings: from each break (or the person's Enter) to the first call that answered.
//!
//! Safety: it drives only the adapter's own API (no second MCP client). Every call goes through
//! the adapter's allowlist; it never names a tool itself. It refuses to start unless the guard
//! shared with the 1.3 live tests (`live_common::choose_fixture`) finds a `fixture-run-*` place
//! with the fixture marker, and runs that guard again whenever the Studio may have changed (D2,
//! D3). The only writes are the adapter's own `set_properties` template on
//! `Workspace.FixtureLab.RoundTrip`'s `Transparency`, through [`Diag::write_transparency`], and the
//! last one puts the first value back. It never saves, opens, closes or publishes a place (the
//! person closes and reopens the copy in D3, without saving). The kill and cut hooks
//! (`test_support`) exist only in test builds.
//!
//! The guard, the evidence writer, the hooks and a whole run are also tested without Studio,
//! against 1.3's fake server, so CI runs them.

mod live_common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::connection::{ConnectionConfig, launch};
use betterstudio_adapter_studio::luau::{self, PropertyValue};
use betterstudio_adapter_studio::test_support;
use betterstudio_adapter_studio::tools::StudioTool;
use betterstudio_adapter_studio::{ReadOutput, ReadRequest, SetPropertiesRequest, StudioAdapter};
use betterstudio_protocol::{ChangeState, ErrorCode, OperationError};
use live_common::{
    COPY_PREFIX, Evidence, ROUND_TRIP, choose_fixture, fake_config, ms, number, outcome_json, say,
};
use serde_json::{Map, Value, json};

/// The steps, in the order they run.
const STEPS: [&str; 6] = ["D1", "D2", "D3", "D4", "D5", "D6"];

/// The diagnostic measures what Studio itself does to a cut-off write, as Phase 2.1 recorded it,
/// so its adapter turns off roadmap 1.7's handling in between: no recovery readback inside the
/// write (no budget for one), and a read right after the cut-off settles the in-doubt mark at
/// once, so the next try can write.
fn raw(mut config: ConnectionConfig) -> ConnectionConfig {
    config.recovery_budget = Duration::ZERO;
    config.settle_after = Duration::ZERO;
    config
}
/// How long D2 and D3 poll for Studio to answer again after the person presses Enter.
const RECOVER_SECONDS: u64 = 60;
const REOPEN_SECONDS: u64 = 120;
/// D5's cut: two seconds after the request was written.
const LATE_CUT: Duration = Duration::from_secs(2);
/// The most Undo presses D4 records.
const MAX_UNDO_PRESSES: usize = 10;
/// The longest the test waits for the person at one pause.
const PAUSE_LIMIT: Duration = Duration::from_secs(15 * 60);
/// The only property the diagnostic writes.
const PROPERTY: &str = "Transparency";

/// Who answers the pauses: a person at the terminal, or nobody (the offline tests).
enum Person {
    /// Reads a line from stdin at each pause.
    Terminal,
    /// Answers every pause at once, and `done` to every question.
    Auto,
}

impl Person {
    /// Shows `prompt` and waits for Enter. Returns what the person typed, trimmed.
    async fn ask(&self, prompt: &str) -> String {
        say(prompt);
        match self {
            Person::Auto => "done".into(),
            Person::Terminal => {
                let line = tokio::time::timeout(
                    PAUSE_LIMIT,
                    tokio::task::spawn_blocking(|| {
                        let mut line = String::new();
                        let n = std::io::stdin().read_line(&mut line).unwrap_or(0);
                        (n, line)
                    }),
                )
                .await
                .expect("nobody pressed Enter within 15 minutes")
                .expect("read the terminal");
                assert!(
                    line.0 > 0,
                    "stdin is closed: run this from a terminal with -- --ignored --nocapture (DIAGNOSTIC.md)"
                );
                line.1.trim().to_string()
            }
        }
    }
}

/// Which steps to run: `BETTERSTUDIO_DIAG_STEPS` (for example `D1,D4`), or all of them.
fn steps_from(value: Option<&str>) -> Result<Vec<&'static str>, String> {
    let Some(value) = value.filter(|v| !v.trim().is_empty()) else {
        return Ok(STEPS.to_vec());
    };
    let mut chosen = Vec::new();
    for part in value.split(',').map(str::trim) {
        let step = STEPS
            .iter()
            .find(|s| s.eq_ignore_ascii_case(part))
            .ok_or_else(|| format!("BETTERSTUDIO_DIAG_STEPS names {part:?}; use D1 to D6"))?;
        if !chosen.contains(step) {
            chosen.push(*step);
        }
    }
    chosen.sort_by_key(|s| STEPS.iter().position(|x| x == s));
    Ok(chosen)
}

/// Three values to write, from `candidates`, none within 0.05 of `original` (so a landed write
/// and an unchanged property can be told apart), all different.
fn targets(original: f64, candidates: [f64; 4]) -> Vec<f64> {
    candidates
        .into_iter()
        .filter(|v| (v - original).abs() > 0.05)
        .take(3)
        .collect()
}

/// A read for the evidence: the values that matter, or the error.
fn read_json(read: &Result<ReadOutput, OperationError>, took_ms: u64) -> Value {
    match read {
        Ok(r) => json!({
            "ok": true,
            "ms": took_ms,
            "unique_id": r.unique_id,
            "class_name": r.class_name,
            "transparency": r.properties.get(PROPERTY),
            "revision": r.revision,
            "changed_since_last_read": r.changed_since_last_read,
        }),
        Err(e) => json!({ "ok": false, "ms": took_ms, "error": e }),
    }
}

fn transparency_of(read: &Result<ReadOutput, OperationError>) -> Option<f64> {
    read.as_ref()
        .ok()
        .and_then(|r| r.properties.get(PROPERTY))
        .and_then(Value::as_f64)
}

fn unique_id_of(read: &Result<ReadOutput, OperationError>) -> Option<String> {
    read.as_ref().ok().and_then(|r| r.unique_id.clone())
}

/// One diagnostic run on one adapter.
struct Diag {
    adapter: StudioAdapter,
    out: PathBuf,
    person: Person,
    /// The Studio the run is on now (it changes if a reopened place gets a new id).
    studio_id: String,
    /// Every `studio_id` seen, for the scrubber.
    ids: Vec<String>,
    /// RoundTrip's Transparency when the run started; the run puts it back at the end.
    original: f64,
    summary: Map<String, Value>,
}

impl Diag {
    /// The guard, then the first read. Nothing is written if this fails.
    async fn start(
        adapter: StudioAdapter,
        out: &Path,
        person: Person,
        chosen: Option<String>,
    ) -> Result<Diag, String> {
        let (studio_id, ids) = choose_fixture(&adapter, chosen).await?;
        let first = adapter.read(&request(&studio_id)).await;
        let original = transparency_of(&first).ok_or_else(|| {
            format!(
                "can't read {ROUND_TRIP}'s {PROPERTY}: {}",
                read_json(&first, 0)
            )
        })?;
        Ok(Diag {
            adapter,
            out: out.to_path_buf(),
            person,
            studio_id,
            ids,
            original,
            summary: Map::new(),
        })
    }

    fn evidence(&self, name: &str) -> Evidence {
        Evidence::new(self.out.clone(), name, self.ids.clone())
    }

    fn saw(&mut self, studio_id: &str) {
        if !self.ids.iter().any(|i| i == studio_id) {
            self.ids.push(studio_id.to_string());
        }
    }

    async fn read_in(&self, studio_id: &str) -> (Result<ReadOutput, OperationError>, u64) {
        let t = Instant::now();
        let read = self.adapter.read(&request(studio_id)).await;
        (read, ms(t))
    }

    async fn read(&self) -> (Result<ReadOutput, OperationError>, u64) {
        self.read_in(&self.studio_id).await
    }

    /// The only write the diagnostic makes: RoundTrip's Transparency, through the adapter's own
    /// template, against the baseline of the last read.
    async fn write_transparency(&self, value: f64) -> betterstudio_adapter_studio::WriteOutcome {
        let request = SetPropertiesRequest {
            studio_id: self.studio_id.clone(),
            path: ROUND_TRIP.into(),
            properties: [(PROPERTY.to_string(), PropertyValue::Number(value))].into(),
            conflict_scope: None,
        };
        self.adapter.set_properties(&request, None, false).await
    }

    /// `studio.probe` without a `studio_id` (only `list_roblox_studios`, no undo waypoint): the
    /// listed ids and the probe's instance part for the evidence.
    async fn listed(&mut self) -> (Vec<String>, Value, u64) {
        let t = Instant::now();
        let probe = self.adapter.probe(None).await;
        let took = ms(t);
        let ids: Vec<String> = probe
            .instances
            .value
            .iter()
            .flatten()
            .map(|s| s.studio_id.clone())
            .collect();
        for id in &ids {
            self.saw(id);
        }
        (ids, json!(probe.instances), took)
    }

    /// Polls for up to `seconds` until a fixture copy is listed, passes the guard again and
    /// answers a read. Prefers the current `studio_id` when it is still listed. Returns the
    /// attempts and, if it answered, the `studio_id`, the read and the milliseconds since `since`.
    async fn wait_for_fixture(
        &mut self,
        seconds: u64,
        since: Instant,
    ) -> (
        Vec<Value>,
        Option<(String, Result<ReadOutput, OperationError>, u64)>,
    ) {
        let mut attempts = Vec::new();
        while since.elapsed() < Duration::from_secs(seconds) {
            let (ids, instances, list_ms) = self.listed().await;
            let mut attempt =
                json!({ "at_ms": ms(since), "list_ms": list_ms, "instances": instances });
            if !ids.is_empty() {
                let prefer = ids
                    .contains(&self.studio_id)
                    .then(|| self.studio_id.clone());
                match choose_fixture(&self.adapter, prefer).await {
                    Ok((id, listed)) => {
                        for i in &listed {
                            self.saw(i);
                        }
                        let (read, read_ms) = self.read_in(&id).await;
                        attempt["read"] = read_json(&read, read_ms);
                        let ok = read.is_ok();
                        attempts.push(attempt);
                        if ok {
                            return (attempts, Some((id, read, ms(since))));
                        }
                    }
                    Err(why) => {
                        attempt["guard"] = json!(why);
                        attempts.push(attempt);
                    }
                }
            } else {
                attempts.push(attempt);
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        (attempts, None)
    }

    /// D1: kill `StudioMCP` by its handle, then read again.
    async fn d1(&mut self) {
        let mut ev = self.evidence("D1-studiomcp-killed");
        let (before, before_ms) = self.read().await;
        let starts_before = self.adapter.server_starts();
        let killed = test_support::kill_server(&self.adapter).await.is_some();
        let t = Instant::now();
        let (after, after_ms) = self.read().await;
        let answered_ms = ms(t);
        let (ids, instances, _) = self.listed().await;
        let same_values = match (transparency_of(&before), transparency_of(&after)) {
            (Some(a), Some(b)) => Some(luau::near(a, b)),
            _ => None,
        };
        let entry = json!({
            "file": "D1-studiomcp-killed.json",
            "server_killed": killed,
            "new_server_started": self.adapter.server_starts() > starts_before,
            "same_studio_id": after.is_ok() && ids.contains(&self.studio_id),
            "same_unique_id": unique_id_of(&before).is_some() && unique_id_of(&before) == unique_id_of(&after),
            "same_values": same_values,
            "same_revision": before.as_ref().ok().map(|r| &r.revision) == after.as_ref().ok().map(|r| &r.revision),
            "first_answer_ms": after.is_ok().then_some(answered_ms),
        });
        ev.set("before", read_json(&before, before_ms));
        ev.set("after_kill", read_json(&after, after_ms));
        ev.set("listed_after", instances);
        ev.set("answers", entry.clone());
        self.ids_into(&mut ev);
        ev.done();
        self.summary.insert("D1".into(), entry);
    }

    /// D2: the person turns Studio's MCP server off, then on again.
    async fn d2(&mut self) {
        let mut ev = self.evidence("D2-mcp-server-toggled");
        let (before, _) = self.read().await;
        self.person
            .ask("D2: in Studio, turn the MCP server OFF (Assistant settings), then press Enter here.")
            .await;
        let (_, off_list, off_list_ms) = self.listed().await;
        let (off_read, off_read_ms) = self.read().await;
        self.person
            .ask("D2: now turn the MCP server ON again, then press Enter here.")
            .await;
        let t = Instant::now();
        let (attempts, answered) = self.wait_for_fixture(RECOVER_SECONDS, t).await;
        let old = self.studio_id.clone();
        let entry = match &answered {
            Some((id, read, at_ms)) => json!({
                "file": "D2-mcp-server-toggled.json",
                "answered_again": true,
                "same_studio_id": *id == old,
                "same_unique_id": unique_id_of(&before).is_some() && unique_id_of(&before) == unique_id_of(read),
                "first_answer_ms": at_ms,
                "while_off_list_ms": off_list_ms,
                "while_off_read_ms": off_read_ms,
                "while_off_read_ok": off_read.is_ok(),
            }),
            None => json!({
                "file": "D2-mcp-server-toggled.json",
                "answered_again": false,
                "while_off_list_ms": off_list_ms,
                "while_off_read_ms": off_read_ms,
                "while_off_read_ok": off_read.is_ok(),
            }),
        };
        ev.set("before", read_json(&before, 0));
        ev.set("while_off", json!({ "list": off_list, "list_ms": off_list_ms, "read": read_json(&off_read, off_read_ms) }));
        ev.set("after_on_attempts", json!(attempts));
        ev.set("answers", entry.clone());
        if let Some((id, _, _)) = answered {
            self.studio_id = id;
        }
        self.ids_into(&mut ev);
        ev.done();
        self.summary.insert("D2".into(), entry);
    }

    /// D3: the person closes the copy without saving and opens it again.
    async fn d3(&mut self) {
        let mut ev = self.evidence("D3-place-reopened");
        let (before, _) = self.read().await;
        let old = self.studio_id.clone();
        self.person
            .ask("D3: close the fixture-run copy WITHOUT saving (choose Don't Save), open the same file again, wait until it has loaded, then press Enter here.")
            .await;
        let t = Instant::now();
        let (old_read, old_read_ms) = self.read_in(&old).await;
        let (attempts, answered) = self.wait_for_fixture(REOPEN_SECONDS, t).await;
        let entry = match &answered {
            Some((id, read, at_ms)) => json!({
                "file": "D3-place-reopened.json",
                "answered_again": true,
                "new_studio_id": *id != old,
                "same_unique_id": unique_id_of(&before).is_some() && unique_id_of(&before) == unique_id_of(read),
                "old_studio_id_answer": old_read.as_ref().err().map(|e| e.code),
                "first_answer_ms": at_ms,
            }),
            None => json!({
                "file": "D3-place-reopened.json",
                "answered_again": false,
                "old_studio_id_answer": old_read.as_ref().err().map(|e| e.code),
            }),
        };
        ev.set("before", read_json(&before, 0));
        ev.set("old_studio_id_read", read_json(&old_read, old_read_ms));
        ev.set("attempts", json!(attempts));
        ev.set("answers", entry.clone());
        if let Some((id, _, _)) = answered {
            self.studio_id = id;
        }
        self.ids_into(&mut ev);
        ev.done();
        self.summary.insert("D3".into(), entry);
    }

    /// D4 and D5: three writes, each cut off `after` its request was written; each read back
    /// through a new server. D4 then asks the person to press Undo and records what each press
    /// reverted.
    async fn cut_writes(&mut self, step: &str, after: Duration, candidates: [f64; 4]) {
        let name = if step == "D4" {
            "D4-write-cut-at-send"
        } else {
            "D5-write-cut-after-2s"
        };
        let mut ev = self.evidence(name);
        let mut tries = Vec::new();
        let mut landed = Vec::new();
        let mut readback_ms = Vec::new();
        let mut answered_before_cut = Vec::new();
        for value in targets(self.original, candidates) {
            let (before, before_ms) = self.read().await;
            let Some(was) = transparency_of(&before) else {
                tries.push(json!({ "value": value, "before": read_json(&before, before_ms) }));
                continue;
            };
            let starts = self.adapter.server_starts();
            test_support::cut_next_call(&self.adapter, StudioTool::ExecuteLuau, after);
            let write = self.write_transparency(value).await;
            let cut = test_support::last_cut(&self.adapter);
            let (back, back_ms) = self.read().await;
            let now = transparency_of(&back);
            let outcome = match now {
                Some(v) if luau::near(v, value) => "landed",
                Some(v) if luau::near(v, was) => "not_landed",
                Some(_) => "other_value",
                None => "not_read",
            };
            landed.push(json!(outcome));
            readback_ms.push(json!(back_ms));
            answered_before_cut.push(json!(cut.as_ref().map(|c| c.answer_before_cut.is_some())));
            tries.push(json!({
                "value": value,
                "before": read_json(&before, before_ms),
                "write": outcome_json(&write),
                "cut": cut.as_ref().map(|c| json!({
                    "request_written": c.request_written,
                    "written_after_ms": c.written_after_ms,
                    "cut_after_ms": c.cut_after_ms,
                    "answer_before_cut": c.answer_before_cut.as_ref().map(|a| json!({ "is_error": a.is_error, "text": a.text })),
                })),
                "server_restarted_for_readback": self.adapter.server_starts() > starts,
                "readback": read_json(&back, back_ms),
                "outcome": outcome,
            }));
        }
        ev.set("cut_after_ms", json!(after.as_millis() as u64));
        ev.set("tries", json!(tries));
        let mut entry = json!({
            "file": format!("{name}.json"),
            "outcomes": landed,
            "readback_ms": readback_ms,
            "answered_before_cut": answered_before_cut,
        });
        if step == "D4" {
            let presses = self.undo_presses().await;
            entry["undo_presses_that_changed_transparency"] = json!(
                presses
                    .iter()
                    .filter(|p| p["changed"] == json!(true))
                    .count()
            );
            ev.set("undo_presses", json!(presses));
        }
        ev.set("answers", entry.clone());
        self.ids_into(&mut ev);
        ev.done();
        self.summary.insert(step.into(), entry);
    }

    /// D4's undo count: after each Undo the person presses, read Transparency (a read adds no
    /// undo waypoint, 0007 rule 12).
    async fn undo_presses(&mut self) -> Vec<Value> {
        let mut presses = Vec::new();
        let (start, _) = self.read().await;
        let mut last = transparency_of(&start);
        for i in 1..=MAX_UNDO_PRESSES {
            let answer = self
                .person
                .ask(&format!(
                    "D4 undo: click in Studio's 3D view and press Undo (Cmd+Z) ONCE, then press Enter here. \
                     Type done and press Enter instead when {PROPERTY} is back to {} or an Undo changed nothing you can see. (press {i} of at most {MAX_UNDO_PRESSES})",
                    self.original
                ))
                .await;
            if answer.eq_ignore_ascii_case("done") {
                break;
            }
            let (read, read_ms) = self.read().await;
            let now = transparency_of(&read);
            let changed = match (last, now) {
                (Some(a), Some(b)) => !luau::near(a, b),
                _ => false,
            };
            presses
                .push(json!({ "press": i, "read": read_json(&read, read_ms), "changed": changed }));
            last = now;
        }
        presses
    }

    /// D6: the timings the other steps recorded, in one place.
    fn d6(&mut self) {
        let mut ev = self.evidence("D6-timings");
        let pick = |step: &str, key: &str| {
            self.summary
                .get(step)
                .and_then(|s| s.get(key))
                .cloned()
                .unwrap_or(Value::Null)
        };
        let entry = json!({
            "file": "D6-timings.json",
            "d1_killed_to_first_answer_ms": pick("D1", "first_answer_ms"),
            "d2_on_enter_to_first_answer_ms": pick("D2", "first_answer_ms"),
            "d2_while_off_list_ms": pick("D2", "while_off_list_ms"),
            "d2_while_off_read_ms": pick("D2", "while_off_read_ms"),
            "d3_reopen_enter_to_first_answer_ms": pick("D3", "first_answer_ms"),
            "d4_readback_ms": pick("D4", "readback_ms"),
            "d5_readback_ms": pick("D5", "readback_ms"),
        });
        ev.set("answers", entry.clone());
        self.ids_into(&mut ev);
        ev.done();
        self.summary.insert("D6".into(), entry);
    }

    /// Puts RoundTrip's Transparency back to its first value, if it isn't already.
    async fn restore(&mut self) -> Value {
        let (read, _) = self.read().await;
        match transparency_of(&read) {
            Some(now) if luau::near(now, self.original) => json!({ "needed": false }),
            Some(_) => {
                let w = self.write_transparency(self.original).await;
                json!({ "needed": true, "outcome": outcome_json(&w) })
            }
            None => json!({ "needed": "unknown", "read": read_json(&read, 0) }),
        }
    }

    fn ids_into(&self, ev: &mut Evidence) {
        ev.studio_ids = self.ids.clone();
    }

    /// Runs `steps` in order, then restores, then writes `summary.json`.
    async fn run(&mut self, steps: &[&str]) {
        for step in steps {
            say(&format!("{step}: starting"));
            match *step {
                "D1" => self.d1().await,
                "D2" => self.d2().await,
                "D3" => self.d3().await,
                "D4" => {
                    self.cut_writes("D4", Duration::ZERO, [0.15, 0.35, 0.55, 0.75])
                        .await
                }
                "D5" => self.cut_writes("D5", LATE_CUT, [0.2, 0.4, 0.6, 0.8]).await,
                "D6" => self.d6(),
                _ => unreachable!("steps_from checks the names"),
            }
        }
        for step in STEPS {
            self.summary
                .entry(step)
                .or_insert_with(|| json!({ "skipped": true }));
        }
        let restore = self.restore().await;
        let mut ev = self.evidence("summary");
        ev.set("steps_run", json!(steps));
        ev.set("original_transparency", json!(self.original));
        ev.set("restore", restore);
        for (k, v) in &self.summary {
            ev.set(k, v.clone());
        }
        self.ids_into(&mut ev);
        ev.done();
    }
}

fn request(studio_id: &str) -> ReadRequest {
    ReadRequest {
        since_revision: None,
        studio_id: studio_id.to_string(),
        path: ROUND_TRIP.into(),
        properties: None,
    }
}

/// The live diagnostic (Phase 2.1). See the module docs and DIAGNOSTIC.md.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_reconnect_diagnostic() {
    let out = std::env::var_os("BETTERSTUDIO_DIAG_OUT")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            panic!("set BETTERSTUDIO_DIAG_OUT to a folder outside the repo (DIAGNOSTIC.md)")
        });
    let steps = steps_from(std::env::var("BETTERSTUDIO_DIAG_STEPS").ok().as_deref())
        .unwrap_or_else(|why| panic!("{why}"));
    let chosen = std::env::var("BETTERSTUDIO_LIVE_STUDIO_ID").ok();
    let adapter = StudioAdapter::new(raw(ConnectionConfig::new(launch::plan_from_env())));
    let mut diag = match Diag::start(adapter, &out, Person::Terminal, chosen).await {
        Ok(diag) => diag,
        Err(why) => panic!("live_reconnect_diagnostic: {why}"),
    };
    diag.run(&steps).await;
    let stopped = diag.adapter.shutdown().await;
    say("done: send back the BETTERSTUDIO_DIAG_OUT folder (DIAGNOSTIC.md)");
    assert!(
        stopped.exited,
        "Studio's MCP server didn't exit: {stopped:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// Without Studio (CI runs these)
// ---------------------------------------------------------------------------------------------

/// The lines the fake server logged.
fn logged(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

fn count(lines: &[String], line: &str) -> usize {
    lines.iter().filter(|l| *l == line).count()
}

fn fake(scenario: &str, log: &Path) -> StudioAdapter {
    StudioAdapter::new(raw(fake_config(&[
        "--scenario",
        scenario,
        "--log",
        log.to_str().unwrap(),
    ])))
}

#[test]
fn steps_are_d1_to_d6_in_order() {
    assert_eq!(steps_from(None).unwrap(), STEPS);
    assert_eq!(steps_from(Some(" ")).unwrap(), STEPS);
    assert_eq!(steps_from(Some("d4, D1,D4")).unwrap(), ["D1", "D4"]);
    assert!(steps_from(Some("D7")).unwrap_err().contains("D7"));
}

#[test]
fn targets_avoid_the_original_value() {
    assert_eq!(targets(0.0, [0.15, 0.35, 0.55, 0.75]), [0.15, 0.35, 0.55]);
    assert_eq!(targets(0.35, [0.15, 0.35, 0.55, 0.75]), [0.15, 0.55, 0.75]);
    assert_eq!(targets(0.4, [0.2, 0.4, 0.6, 0.8]), [0.2, 0.6, 0.8]);
}

/// The guard refuses a place that isn't a fixture copy before anything is read or written.
#[tokio::test]
async fn the_diagnostic_refuses_a_place_that_isnt_a_fixture_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let log = tmp.path().join("fake.log");
    let out = tmp.path().join("out");
    let adapter = fake("not_fixture", &log);
    let why = match Diag::start(adapter, &out, Person::Auto, None).await {
        Ok(_) => panic!("the guard let a non-fixture place through"),
        Err(why) => why,
    };
    assert!(why.contains(COPY_PREFIX), "{why}");
    let lines = logged(&log);
    assert!(
        !lines
            .iter()
            .any(|l| l.contains("execute_luau") || l.contains("inspect_instance")),
        "nothing is read or written after a refusal: {lines:?}"
    );
    assert!(!out.exists(), "nothing is written when the guard refuses");
}

/// The evidence writer replaces every Studio id, the home folder and the user name, and marks a
/// file whose test stopped early as incomplete.
#[test]
fn evidence_files_are_scrubbed_and_marked_incomplete_on_panic() {
    let tmp = tempfile::tempdir().unwrap();
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_default();
    {
        let mut ev = Evidence::new(
            tmp.path().to_path_buf(),
            "D9-test",
            vec!["sid-111".into(), "sid-222".into()],
        );
        ev.studio_ids.push("sid-333".into());
        ev.set(
            "text",
            json!(format!("a sid-111 b sid-222 c sid-333 d {home}/x")),
        );
        // Dropped without done(), as when a step panics.
    }
    let text = std::fs::read_to_string(tmp.path().join("D9-test.json")).unwrap();
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["completed"], false);
    assert_eq!(v["test"], "D9-test");
    for raw in ["sid-111", "sid-222", "sid-333"] {
        assert!(!text.contains(raw), "{raw} left in {text}");
    }
    assert!(text.contains("<studio-id-1>") && text.contains("<studio-id-3>"));
    if home.len() > 3 {
        assert!(!text.contains(&home), "the home folder is left in {text}");
    }
}

/// D1's hook: the killed server is found gone by the next call, which starts a new one.
#[tokio::test]
async fn killing_the_server_makes_the_next_call_start_a_new_one() {
    let tmp = tempfile::tempdir().unwrap();
    let log = tmp.path().join("fake.log");
    let adapter = fake("normal", &log);
    assert_eq!(test_support::kill_server(&adapter).await, None);
    let first = adapter.read(&request("<studio-id-1>")).await.unwrap();
    assert!(test_support::kill_server(&adapter).await.is_some());
    let again = adapter.read(&request("<studio-id-1>")).await.unwrap();
    assert_eq!(adapter.server_starts(), 2);
    assert_eq!(first.unique_id, again.unique_id);
    assert!(adapter.shutdown().await.exited);
    assert_eq!(count(&logged(&log), "started"), 2);
}

/// D4's hook: the write is cut once its request is written, the server killed, the change left
/// `unknown`, and the write sent exactly once; the next call starts a new server.
#[tokio::test]
async fn a_cut_after_sending_leaves_the_write_unknown_and_sent_once() {
    let tmp = tempfile::tempdir().unwrap();
    let log = tmp.path().join("fake.log");
    // `write_hang`: the fake logs the template and never answers, so the cut always comes
    // after the server read the request.
    let adapter = fake("write_hang", &log);
    let read = adapter.read(&request("<studio-id-1>")).await.unwrap();
    let was = number(&read, PROPERTY);
    test_support::cut_next_call(
        &adapter,
        StudioTool::ExecuteLuau,
        Duration::from_millis(300),
    );
    let w = adapter
        .set_properties(
            &SetPropertiesRequest {
                studio_id: "<studio-id-1>".into(),
                path: ROUND_TRIP.into(),
                properties: [(PROPERTY.to_string(), PropertyValue::Number(was + 0.25))].into(),
                conflict_scope: None,
            },
            None,
            false,
        )
        .await;
    assert_eq!(w.changes[0].state, ChangeState::Unknown, "{:#?}", w.errors);
    assert_eq!(w.errors[0].code, ErrorCode::NotConnected);
    let cut = test_support::last_cut(&adapter).expect("the cut's report");
    assert_eq!(cut.tool, StudioTool::ExecuteLuau);
    assert!(cut.request_written);
    assert!(cut.answer_before_cut.is_none());
    assert!(cut.killed_pid.is_some());
    assert!(cut.cut_after_ms >= 300, "{cut:?}");
    // The next call starts a new server; nothing sends the write again.
    adapter.read(&request("<studio-id-1>")).await.unwrap();
    assert_eq!(adapter.server_starts(), 2);
    assert!(adapter.shutdown().await.exited);
    let lines = logged(&log);
    assert_eq!(count(&lines, "luau set_properties"), 1, "{lines:?}");
    assert_eq!(count(&lines, "started"), 2);
}

/// D5's hook: an answer that came before the cut is kept in the report but never returned, and
/// the armed cut takes only the next call to its tool, once.
#[tokio::test]
async fn a_late_cut_drops_the_answer_and_cuts_one_call_only() {
    let tmp = tempfile::tempdir().unwrap();
    let log = tmp.path().join("fake.log");
    let adapter = fake("normal", &log);
    let sid = "<studio-id-1>";
    let write = |value: f64| SetPropertiesRequest {
        studio_id: sid.into(),
        path: ROUND_TRIP.into(),
        properties: [(PROPERTY.to_string(), PropertyValue::Number(value))].into(),
        conflict_scope: None,
    };
    test_support::cut_next_call(
        &adapter,
        StudioTool::ExecuteLuau,
        Duration::from_millis(500),
    );
    // A read makes no execute_luau call, so it isn't cut.
    adapter.read(&request(sid)).await.unwrap();
    let w = adapter.set_properties(&write(0.5), None, false).await;
    assert_eq!(w.changes[0].state, ChangeState::Unknown);
    let cut = test_support::last_cut(&adapter).unwrap();
    let answer = cut.answer_before_cut.expect("the fake answers at once");
    assert!(answer.text.contains("applied"), "{}", answer.text);
    // The cut was used up: the next write (after a fresh read) goes through.
    adapter.read(&request(sid)).await.unwrap();
    let w = adapter.set_properties(&write(0.75), None, false).await;
    assert_eq!(
        w.status(),
        betterstudio_protocol::Status::Succeeded,
        "{:#?}",
        w.errors
    );
    assert!(adapter.shutdown().await.exited);
    let lines = logged(&log);
    assert_eq!(count(&lines, "luau set_properties"), 2, "{lines:?}");
    assert_eq!(count(&lines, "started"), 2);
}

/// The whole run against the fake, nobody at the pauses: one file per step plus a summary with
/// an entry for each of D1–D6, Studio ids scrubbed, only allowlisted tools, the template the only
/// write, Transparency put back, and every server it started stopped.
#[tokio::test]
async fn the_whole_diagnostic_runs_against_the_fake() {
    let tmp = tempfile::tempdir().unwrap();
    let log = tmp.path().join("fake.log");
    let out = tmp.path().join("out");
    let adapter = fake("normal", &log);
    // The fake's recorded list names its place by window title, so the test names its Studio,
    // as BETTERSTUDIO_LIVE_STUDIO_ID would; the guard still checks the place and the marker.
    let chosen = Some("<studio-id-1>".to_string());
    let mut diag = Diag::start(adapter, &out, Person::Auto, chosen)
        .await
        .unwrap();
    diag.run(&STEPS).await;
    let starts = diag.adapter.server_starts();
    assert!(diag.adapter.shutdown().await.exited);

    let mut files: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    assert_eq!(
        files,
        [
            "D1-studiomcp-killed.json",
            "D2-mcp-server-toggled.json",
            "D3-place-reopened.json",
            "D4-write-cut-at-send.json",
            "D5-write-cut-after-2s.json",
            "D6-timings.json",
            "summary.json",
        ]
    );
    for f in &files {
        let text = std::fs::read_to_string(out.join(f)).unwrap();
        assert!(
            !text.contains("<studio-id-1>"),
            "{f} holds the raw studio id"
        );
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["completed"], true, "{f}");
    }
    let summary: Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("summary.json")).unwrap()).unwrap();
    for step in STEPS {
        assert!(summary[step].is_object(), "summary has no {step}");
        assert!(summary[step].get("skipped").is_none(), "{step} skipped");
    }
    assert_eq!(summary["D1"]["new_server_started"], true);
    assert_eq!(summary["D1"]["same_unique_id"], true);
    assert_eq!(summary["D4"]["outcomes"].as_array().unwrap().len(), 3);
    let d4: Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("D4-write-cut-at-send.json")).unwrap(),
    )
    .unwrap();
    for t in d4["tries"].as_array().unwrap() {
        assert_eq!(t["cut"]["request_written"], true, "{t}");
        assert_eq!(t["write"]["changes"][0]["state"], "unknown", "{t}");
    }

    let lines = logged(&log);
    assert_eq!(count(&lines, "started"), starts);
    for line in &lines {
        if let Some(tool) = line.strip_prefix("tools/call ") {
            assert!(
                matches!(
                    tool,
                    "list_roblox_studios"
                        | "inspect_instance"
                        | "search_game_tree"
                        | "execute_luau"
                ),
                "the diagnostic sent {tool}"
            );
        }
    }
    // Every execute_luau is the probe's read or the write template. The template reaches the
    // fake at most once per cut write plus one restore: D5's three always (the fake answers
    // before the cut), D4's only if the fake read the request before it was killed.
    let writes = count(&lines, "luau set_properties");
    assert!((3..=7).contains(&writes), "{writes} writes: {lines:?}");
}
