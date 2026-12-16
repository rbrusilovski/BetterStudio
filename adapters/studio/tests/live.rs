//! Live tests against a real Roblox Studio (roadmap 1.3 stage 6; decision 0001 rule 8's first
//! tests). Every one is `#[ignore = "needs live Studio"]`: run them only as `LIVE.md` says, with
//! a `fixture-run-*` copy of `fixtures/roblox/fixture-place.rbxlx` open and Studio's MCP server on.
//!
//! Each test first runs the shared guard ([`Live::start`]): it probes Studio, picks the Studio
//! named by `BETTERSTUDIO_LIVE_STUDIO_ID` (or the only one whose place name starts
//! `fixture-run-`), and refuses to go on unless that place's `Workspace.BetterStudioFixture`
//! reads `fixture-place/1` and its name starts `fixture-run-`. Each test writes its evidence to
//! `BETTERSTUDIO_EVIDENCE_DIR` (required) as `<test>.json`, with Studio ids replaced by
//! `<studio-id>` and no user name or home path.
//!
//! Nothing here saves, opens or closes a place, inserts or uploads anything, or publishes. Some
//! tests (`live_contract`, `live_partial_and_conflict`, `live_template_conflict`,
//! `live_atomicity`, `live_undo_cost`, `live_player_input_probe`) open their own `rmcp` client to
//! Studio's server, outside the adapter: decision 0007 rule 4's one test-only exception, and the
//! only code that names a tool off the adapter's allowlist. `live_template_conflict` also uses
//! the adapter's test-only `test_support` hook, which exists only in test builds.
//!
//! The guard's refusal is tested without Studio, against the fake server
//! (`guard_refuses_a_place_that_isnt_a_fixture_copy`), so CI runs it.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::connection::launch::plan_from_env;
use betterstudio_adapter_studio::connection::{ConnectionConfig, LaunchCommand, LaunchPlan};
use betterstudio_adapter_studio::contract::{ContractReport, ToolEntry, ToolStatus};
use betterstudio_adapter_studio::luau::{
    self, Params, PropertyValue, Step, StepStatus, TemplateReply, TypedValue,
};
use betterstudio_adapter_studio::{
    ReadOutput, ReadRequest, SetPropertiesRequest, StudioAdapter, WriteOutcome,
};
use betterstudio_protocol::{ChangeState, ErrorCode, OperationError, Revision, Status};
use rmcp::model::CallToolRequestParams;
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Map, Value, json};

const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";
const TWIN: &str = "Workspace.FixtureLab.Twins.Twin";
const MARKER: &str = "fixture-place/1";
const COPY_PREFIX: &str = "fixture-run-";

/// Prints to the terminal even while the test harness captures output, so a person sees
/// prompts during a run.
fn say(text: &str) {
    let mut err = std::io::stderr();
    let _ = writeln!(err, "\n[live] {text}");
    let _ = err.flush();
}

/// How long a hands-on step waits for the person, in seconds (`BETTERSTUDIO_LIVE_WAIT_SECONDS`,
/// default 60: on the Windows run, 20 was too short to type an edit or press Undo in time).
fn wait_seconds() -> u64 {
    std::env::var("BETTERSTUDIO_LIVE_WAIT_SECONDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60)
}

fn ms(since: Instant) -> u64 {
    since.elapsed().as_millis() as u64
}

// ---------------------------------------------------------------------------------------------
// The guard
// ---------------------------------------------------------------------------------------------

/// Picks the Studio to test and checks it holds a fixture copy (0001 R28, fixtures/roblox
/// README). `chosen` is `BETTERSTUDIO_LIVE_STUDIO_ID`'s value, if set. Returns the `studio_id`
/// and every `studio_id` the probe listed (for scrubbing), or why it refuses.
async fn choose_fixture(
    adapter: &StudioAdapter,
    chosen: Option<String>,
) -> Result<(String, Vec<String>), String> {
    let probe = adapter.probe(None).await;
    let instances = match (&probe.instances.value, &probe.instances.error) {
        (Some(list), _) => list.clone(),
        (None, Some(e)) => {
            return Err(format!(
                "can't list Studio's open places ({:?}: {}). Open Studio with its MCP server on and a fixture copy loaded (LIVE.md).",
                e.code, e.message
            ));
        }
        (None, None) => return Err("the probe listed no Studios".into()),
    };
    let ids: Vec<String> = instances.iter().map(|s| s.studio_id.clone()).collect();
    let studio_id = match chosen.filter(|c| !c.is_empty()) {
        Some(id) if ids.contains(&id) => id,
        Some(_) => {
            return Err(
                "BETTERSTUDIO_LIVE_STUDIO_ID names no open Studio; run studio.probe or unset it"
                    .into(),
            );
        }
        None => {
            let copies: Vec<&String> = instances
                .iter()
                .filter(|s| {
                    s.name
                        .as_deref()
                        .is_some_and(|n| n.starts_with(COPY_PREFIX))
                })
                .map(|s| &s.studio_id)
                .collect();
            match copies.as_slice() {
                [one] => (*one).clone(),
                [] => {
                    return Err(format!(
                        "no open Studio has a place named {COPY_PREFIX}*; open a fixture copy (LIVE.md) or set BETTERSTUDIO_LIVE_STUDIO_ID"
                    ));
                }
                _ => {
                    return Err(format!(
                        "several Studios have a {COPY_PREFIX}* place; set BETTERSTUDIO_LIVE_STUDIO_ID"
                    ));
                }
            }
        }
    };
    let detailed = adapter.probe(Some(&studio_id)).await;
    let Some(part) = detailed.studio else {
        return Err("the probe didn't read the chosen Studio".into());
    };
    let Some(details) = part.value else {
        let why = part.error.map(|e| e.message).unwrap_or_default();
        return Err(format!("can't read the chosen Studio's place: {why}"));
    };
    let name = details.place_name.unwrap_or_default();
    if !name.starts_with(COPY_PREFIX) {
        return Err(format!(
            "refusing: the chosen Studio's place isn't a {COPY_PREFIX}* copy of the fixture place"
        ));
    }
    if details.fixture_version.as_deref() != Some(MARKER) {
        return Err(format!(
            "refusing: Workspace.BetterStudioFixture doesn't read {MARKER} in the chosen place"
        ));
    }
    Ok((studio_id, ids))
}

/// One live test's context: the adapter, the checked fixture Studio and the evidence file.
struct Live {
    adapter: StudioAdapter,
    studio_id: String,
    evidence: Evidence,
}

impl Live {
    /// The guard. Panics with the reason (never hangs: every call is capped) unless a fixture
    /// copy is open and the evidence folder is set.
    async fn start(test: &str) -> Live {
        let dir = std::env::var_os("BETTERSTUDIO_EVIDENCE_DIR")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                panic!("set BETTERSTUDIO_EVIDENCE_DIR to a folder for the evidence (LIVE.md)")
            });
        let adapter = StudioAdapter::from_env();
        let chosen = std::env::var("BETTERSTUDIO_LIVE_STUDIO_ID").ok();
        let (studio_id, ids) = match choose_fixture(&adapter, chosen).await {
            Ok(found) => found,
            Err(why) => {
                adapter.shutdown().await;
                panic!("live test guard: {why}");
            }
        };
        say(&format!("{test}: running on the fixture copy"));
        Live {
            adapter,
            studio_id,
            evidence: Evidence::new(dir, test, ids),
        }
    }

    async fn read(&self, path: &str) -> Result<ReadOutput, OperationError> {
        self.adapter
            .read(&ReadRequest {
                studio_id: self.studio_id.clone(),
                path: path.into(),
                properties: None,
            })
            .await
    }

    async fn write(&self, path: &str, props: Vec<(&str, PropertyValue)>) -> WriteOutcome {
        self.write_expecting(path, props, None).await
    }

    /// [`Live::write`] with the envelope's `expected_revision`.
    async fn write_expecting(
        &self,
        path: &str,
        props: Vec<(&str, PropertyValue)>,
        expected: Option<&Revision>,
    ) -> WriteOutcome {
        let request = SetPropertiesRequest {
            studio_id: self.studio_id.clone(),
            path: path.into(),
            properties: props
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect::<BTreeMap<_, _>>(),
        };
        self.adapter.set_properties(&request, expected, false).await
    }

    /// Reads `path` again and sets `props` back, for the tests' clean-up. Records the outcome.
    async fn restore(&mut self, path: &str, props: Vec<(&str, PropertyValue)>) {
        let read = self.read(path).await;
        let outcome = match read {
            Ok(_) => {
                let w = self.write(path, props).await;
                json!({ "status": w.status(), "errors": w.errors })
            }
            Err(e) => json!({ "read_error": e }),
        };
        self.evidence.set("restore", outcome);
    }

    async fn finish(mut self) {
        self.adapter.shutdown().await;
        self.evidence.done();
    }
}

/// A number property's value in a read.
fn number(read: &ReadOutput, property: &str) -> f64 {
    read.properties[property]
        .as_f64()
        .unwrap_or_else(|| panic!("{property} isn't a number: {}", read.properties[property]))
}

/// A write's outcome for the evidence.
fn outcome_json(w: &WriteOutcome) -> Value {
    json!({
        "status": w.status(),
        "changes": w.changes,
        "errors": w.errors,
        "warnings": w.warnings,
        "acknowledgement": w.acknowledgement,
        "has_revision_before": w.revision_before.is_some(),
        "has_revision_after": w.revision_after.is_some(),
        "output": w.output,
    })
}

// ---------------------------------------------------------------------------------------------
// Evidence
// ---------------------------------------------------------------------------------------------

/// One test's evidence file. Written when the test finishes, and also if it panics, with
/// `completed: false`.
struct Evidence {
    path: PathBuf,
    fields: Map<String, Value>,
    studio_ids: Vec<String>,
    written: bool,
}

impl Evidence {
    fn new(dir: PathBuf, test: &str, studio_ids: Vec<String>) -> Self {
        let mut fields = Map::new();
        fields.insert("test".into(), json!(test));
        fields.insert("os".into(), json!(std::env::consts::OS));
        fields.insert(
            "launch".into(),
            json!(match plan_from_env() {
                LaunchPlan::Command(c) if std::env::var_os("BETTERSTUDIO_STUDIO_MCP").is_some() =>
                    format!("override ({} args)", c.args.len()),
                LaunchPlan::Command(c) => format!(
                    "default: {}{}",
                    c.program.file_name().unwrap_or_default().to_string_lossy(),
                    if c.args.is_empty() {
                        ""
                    } else {
                        " /c <LOCALAPPDATA>\\Roblox\\mcp.bat"
                    }
                ),
                other => format!("{other:?}"),
            }),
        );
        Self {
            path: dir.join(format!("{test}.json")),
            fields,
            studio_ids,
            written: false,
        }
    }

    fn set(&mut self, key: &str, value: Value) {
        self.fields.insert(key.into(), value);
    }

    /// The text with Studio ids, the home folder and the user name replaced.
    fn scrub(&self, text: &str) -> String {
        let mut out = text.to_string();
        for (i, id) in self.studio_ids.iter().enumerate() {
            if !id.is_empty() {
                let label = if i == 0 && self.studio_ids.len() == 1 {
                    "<studio-id>".to_string()
                } else {
                    format!("<studio-id-{}>", i + 1)
                };
                out = out.replace(id.as_str(), &label);
            }
        }
        for var in ["HOME", "USERPROFILE", "LOCALAPPDATA"] {
            if let Ok(v) = std::env::var(var)
                && v.len() > 3
            {
                out = out.replace(&v, "~");
                out = out.replace(&v.replace('\\', "\\\\"), "~");
            }
        }
        for var in ["USER", "USERNAME", "LOGNAME"] {
            if let Ok(v) = std::env::var(var)
                && v.len() >= 3
            {
                out = out.replace(&v, "<user>");
            }
        }
        out
    }

    fn write(&mut self, completed: bool) {
        self.fields.insert("completed".into(), json!(completed));
        let text = serde_json::to_string_pretty(&Value::Object(self.fields.clone()))
            .expect("evidence is JSON");
        let text = self.scrub(&text);
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(&self.path, text + "\n").expect("write the evidence file");
        self.written = true;
    }

    fn done(&mut self) {
        self.write(true);
    }
}

impl Drop for Evidence {
    fn drop(&mut self) {
        if !self.written {
            self.write(false);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The test-only rmcp client (0007 rule 4's exception)
// ---------------------------------------------------------------------------------------------

/// A second client of Studio's server, outside the adapter, started with the same launch
/// command. Studio's server takes several clients at once (0.2's concurrency run).
struct RawClient {
    _child: tokio::process::Child,
    client: RunningService<RoleClient, ()>,
}

impl RawClient {
    async fn start() -> RawClient {
        let LaunchPlan::Command(command) = plan_from_env() else {
            panic!("Studio's MCP server can't be started on this machine");
        };
        let mut child = tokio::process::Command::new(&command.program)
            .args(&command.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("start Studio's MCP server");
        let stdout = child.stdout.take().unwrap();
        let stdin = child.stdin.take().unwrap();
        let client = tokio::time::timeout(Duration::from_secs(10), ().serve((stdout, stdin)))
            .await
            .expect("initialize within 10 s")
            .expect("initialize");
        RawClient {
            _child: child,
            client,
        }
    }

    /// Calls a tool by name, capped at 60 s. Returns `isError` and the text, or the failure.
    async fn call(&self, tool: &str, args: Value) -> Result<(bool, String), String> {
        // Never these, whatever a test asks (0001 rule 2, §13.6).
        assert!(
            !betterstudio_adapter_studio::tools::is_excluded(tool),
            "{tool} is excluded"
        );
        let Value::Object(args) = args else {
            panic!("arguments are an object")
        };
        let params = CallToolRequestParams::new(tool.to_string()).with_arguments(args);
        match tokio::time::timeout(
            Duration::from_secs(60),
            self.client.peer().call_tool(params),
        )
        .await
        {
            Err(_) => Err("no answer within 60 s".into()),
            Ok(Err(e)) => Err(e.to_string()),
            Ok(Ok(result)) => {
                let v = serde_json::to_value(&result).unwrap_or(Value::Null);
                let text = v["content"]
                    .as_array()
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|c| c["text"].as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                Ok((result.is_error.unwrap_or(false), text))
            }
        }
    }

    async fn luau(&self, studio_id: &str, datamodel: &str, code: &str) -> Value {
        let args = json!({ "studio_id": studio_id, "datamodel_type": datamodel, "code": code });
        match self.call("execute_luau", args).await {
            Ok((is_error, text)) => json!({ "is_error": is_error, "text": text }),
            Err(e) => json!({ "failed": e }),
        }
    }

    async fn tools(&self) -> Vec<ToolEntry> {
        let tools =
            tokio::time::timeout(Duration::from_secs(10), self.client.peer().list_all_tools())
                .await
                .expect("tools/list within 10 s")
                .expect("tools/list");
        tools
            .into_iter()
            .map(|t| ToolEntry {
                name: t.name.to_string(),
                description: t.description.map(|d| d.to_string()),
                input_schema: Value::Object((*t.input_schema).clone()),
            })
            .collect()
    }

    async fn close(self) {
        let _ = self.client.cancel().await;
    }
}

// ---------------------------------------------------------------------------------------------
// The guard, without Studio (runs in CI)
// ---------------------------------------------------------------------------------------------

fn fake_adapter(scenario: &str) -> StudioAdapter {
    let fake = PathBuf::from(env!("CARGO_BIN_EXE_betterstudio-fake-studio-mcp"));
    let mut config = ConnectionConfig::new(LaunchPlan::Command(
        LaunchCommand::program(fake).with_args(["--scenario", scenario]),
    ));
    config.call_timeout = Duration::from_secs(5);
    StudioAdapter::new(config)
}

#[tokio::test]
async fn guard_refuses_a_place_that_isnt_a_fixture_copy() {
    // The fake's one Studio has another place open, with no fixture marker.
    let a = fake_adapter("not_fixture");
    let why = choose_fixture(&a, None).await.unwrap_err();
    assert!(why.contains(COPY_PREFIX), "{why}");
    let why = choose_fixture(&a, Some("<studio-id-1>".into()))
        .await
        .unwrap_err();
    assert!(why.starts_with("refusing"), "{why}");
    let why = choose_fixture(&a, Some("<studio-id-9>".into()))
        .await
        .unwrap_err();
    assert!(why.contains("names no open Studio"), "{why}");
    a.shutdown().await;
    // The recorded fixture copy (place fixture-run-a.rbxlx, marker fixture-place/1) passes.
    let a = fake_adapter("normal");
    let (id, ids) = choose_fixture(&a, Some("<studio-id-1>".into()))
        .await
        .unwrap();
    assert_eq!(id, "<studio-id-1>");
    assert_eq!(ids, ["<studio-id-1>"]);
    a.shutdown().await;
}

#[tokio::test]
async fn guard_says_why_when_studio_cant_be_reached() {
    let mut config = ConnectionConfig::new(LaunchPlan::Unsupported);
    config.call_timeout = Duration::from_secs(5);
    let a = StudioAdapter::new(config);
    let why = choose_fixture(&a, None).await.unwrap_err();
    assert!(why.contains("can't list Studio's open places"), "{why}");
}

// ---------------------------------------------------------------------------------------------
// Live tests
// ---------------------------------------------------------------------------------------------

/// Connect, probe, then ten cycles of read, write Transparency, read back, restore (0.2's round
/// trip), with timings.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_smoke() {
    let mut live = Live::start("live_smoke").await;
    let probe = live.adapter.probe(Some(&live.studio_id)).await;
    live.evidence.set("probe", json!(probe));
    let first = live.read(ROUND_TRIP).await.expect("read RoundTrip");
    let original = number(&first, "Transparency");
    let target = if original < 0.5 {
        original + 0.25
    } else {
        original - 0.25
    };
    let mut cycles = Vec::new();
    for i in 0..10 {
        let t = Instant::now();
        let read = live.read(ROUND_TRIP).await.expect("read");
        let read_ms = ms(t);
        let t = Instant::now();
        let w = live
            .write(
                ROUND_TRIP,
                vec![("Transparency", PropertyValue::Number(target))],
            )
            .await;
        let write_ms = ms(t);
        assert_eq!(w.status(), Status::Succeeded, "cycle {i}: {:#?}", w.errors);
        let back = live.read(ROUND_TRIP).await.expect("read back");
        assert!(
            luau::near(number(&back, "Transparency"), target),
            "cycle {i}"
        );
        assert_eq!(Some(&back.revision), w.revision_after.as_ref(), "cycle {i}");
        let t = Instant::now();
        let r = live
            .write(
                ROUND_TRIP,
                vec![("Transparency", PropertyValue::Number(original))],
            )
            .await;
        let restore_ms = ms(t);
        assert_eq!(
            r.status(),
            Status::Succeeded,
            "cycle {i} restore: {:#?}",
            r.errors
        );
        cycles.push(json!({
            "cycle": i,
            "read_ms": read_ms,
            "write_ms": write_ms,
            "restore_ms": restore_ms,
            "write_states": w.changes.iter().map(|c| c.state).collect::<Vec<_>>(),
            "acknowledgement": w.acknowledgement,
            "changed_since_last_read": read.changed_since_last_read,
        }));
    }
    live.evidence.set("original_transparency", json!(original));
    live.evidence.set("cycles", json!(cycles));
    live.finish().await;
}

/// The live tool list against the checked-in snapshot. On a mismatch, writes the diff and a
/// regenerated snapshot to the evidence folder (never to `contract/`) and fails.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_contract() {
    let mut live = Live::start("live_contract").await;
    let raw = RawClient::start().await;
    let tools = raw.tools().await;
    raw.close().await;
    let report = ContractReport::check(&tools, &BTreeMap::new());
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    live.evidence.set("tool_count", json!(tools.len()));
    live.evidence.set("tool_names", json!(names));
    live.evidence.set("report", json!(report));
    let mismatched: Vec<_> = report
        .tools
        .iter()
        .filter(|c| c.status != ToolStatus::Matches)
        .collect();
    if !mismatched.is_empty() {
        let snapshot = betterstudio_adapter_studio::contract::snapshot_document(
            &tools,
            &["live run (stage 6), regenerated by live_contract; not checked in"],
        );
        let dir = live.evidence.path.parent().unwrap().to_path_buf();
        std::fs::write(
            dir.join("live_contract-snapshot.json"),
            serde_json::to_string_pretty(&snapshot).unwrap() + "\n",
        )
        .unwrap();
        let summary = format!("{mismatched:?}");
        live.finish().await;
        panic!("the live tool list differs from the snapshot: {summary}");
    }
    live.finish().await;
}

/// Re-records 0.2's cases C (made-up id), D (missing path), E (missing property) and F (a
/// template step failing mid-way) and checks each maps to stage 3's code.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_error_texts() {
    let mut live = Live::start("live_error_texts").await;
    let record = |e: &OperationError| json!({ "code": e.code, "studio_text": e.details.as_ref().map(|d| d["studio_text"].clone()) });
    let made_up = live
        .adapter
        .read(&ReadRequest {
            studio_id: "00000000-0000-0000-0000-000000000000".into(),
            path: ROUND_TRIP.into(),
            properties: None,
        })
        .await
        .unwrap_err();
    live.evidence.set("C_unknown_studio_id", record(&made_up));
    let missing_path = live
        .read("Workspace.DoesNotExist_1_3_Live")
        .await
        .unwrap_err();
    live.evidence.set("D_missing_path", record(&missing_path));
    let missing_property = live
        .adapter
        .read(&ReadRequest {
            studio_id: live.studio_id.clone(),
            path: ROUND_TRIP.into(),
            properties: Some(vec!["NotARealProperty".into()]),
        })
        .await
        .unwrap_err();
    live.evidence
        .set("E_missing_property", record(&missing_property));
    let read = live.read(ROUND_TRIP).await.expect("read RoundTrip");
    let anchored = read.properties["Anchored"].as_bool().expect("Anchored");
    let f = live
        .write(
            ROUND_TRIP,
            vec![
                ("Anchored", PropertyValue::Bool(anchored)),
                ("NotARealProperty", PropertyValue::Number(1.0)),
            ],
        )
        .await;
    live.evidence
        .set("F_template_step_failure", outcome_json(&f));
    assert_eq!(made_up.code, ErrorCode::NotConnected);
    assert_eq!(missing_path.code, ErrorCode::InvalidRequest);
    assert_eq!(missing_property.code, ErrorCode::InvalidRequest);
    assert_eq!(f.status(), Status::PartiallyApplied, "{:#?}", f.errors);
    assert_eq!(f.errors[0].code, ErrorCode::InvalidRequest);
    live.finish().await;
}

/// `Workspace.FixtureLab.Twins.Twin` is refused as ambiguous; records the real reply shape.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_twins() {
    let mut live = Live::start("live_twins").await;
    let err = live.read(TWIN).await.unwrap_err();
    live.evidence.set("error", json!(err));
    assert_eq!(err.code, ErrorCode::InvalidRequest);
    assert_eq!(err.details.as_ref().unwrap()["reason"], "ambiguous_path");
    live.finish().await;
}

/// A three-property write whose second property doesn't exist is `partially_applied`; then a
/// change by another writer (a second `execute_luau` call) makes the next write `stale_revision`
/// with nothing applied. Both are restored.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_partial_and_conflict() {
    let mut live = Live::start("live_partial_and_conflict").await;
    let read = live.read(ROUND_TRIP).await.expect("read RoundTrip");
    let anchored = read.properties["Anchored"].as_bool().expect("Anchored");
    let transparency = number(&read, "Transparency");
    let partial = live
        .write(
            ROUND_TRIP,
            vec![
                ("Anchored", PropertyValue::Bool(!anchored)),
                ("BogusProperty", PropertyValue::Number(1.0)),
                ("Transparency", PropertyValue::Number(0.5)),
            ],
        )
        .await;
    live.evidence.set("partial", outcome_json(&partial));
    let after = live.read(ROUND_TRIP).await.expect("read after");
    live.evidence.set(
        "after_partial",
        json!({
            "anchored_flipped": after.properties["Anchored"] != json!(anchored),
            "transparency_unchanged": luau::near(number(&after, "Transparency"), transparency),
        }),
    );
    live.restore(
        ROUND_TRIP,
        vec![("Anchored", PropertyValue::Bool(anchored))],
    )
    .await;

    // Another writer changes Transparency between the read and the write.
    live.read(ROUND_TRIP)
        .await
        .expect("read before the conflict");
    let other = if transparency < 0.5 { 0.9 } else { 0.1 };
    let raw = RawClient::start().await;
    let code = format!("workspace.FixtureLab.RoundTrip.Transparency = {other}\nreturn \"ok\"");
    let other_write = raw.luau(&live.studio_id, "Edit", &code).await;
    raw.close().await;
    live.evidence.set("other_writer", other_write);
    let conflict = live
        .write(
            ROUND_TRIP,
            vec![("Transparency", PropertyValue::Number(0.33))],
        )
        .await;
    live.evidence.set("conflict", outcome_json(&conflict));
    let now = live
        .read(ROUND_TRIP)
        .await
        .expect("read after the conflict");
    let untouched = luau::near(number(&now, "Transparency"), other);
    live.evidence
        .set("conflict_applied_nothing", json!(untouched));
    live.restore(
        ROUND_TRIP,
        vec![("Transparency", PropertyValue::Number(transparency))],
    )
    .await;

    assert_eq!(
        partial.status(),
        Status::PartiallyApplied,
        "{:#?}",
        partial.errors
    );
    assert!(partial.changes[0].state.is_applied());
    assert_eq!(conflict.status(), Status::Failed);
    assert_eq!(conflict.errors[0].code, ErrorCode::StaleRevision);
    assert!(untouched, "the conflicting write changed Transparency");
    live.finish().await;
}

/// The template's own baseline check (0007 rule 10 step 2) finds a conflict on real Studio.
/// Another writer (the test's own client) changes Transparency after the adapter's read, and the
/// adapter is told to skip its value check before sending (`test_support::skip_value_precheck`,
/// test-only), so the chunk is what sees the change. Nothing may be applied.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_template_conflict() {
    let mut live = Live::start("live_template_conflict").await;
    let read = live.read(ROUND_TRIP).await.expect("read RoundTrip");
    let original = number(&read, "Transparency");
    let other = if original < 0.5 { 0.9 } else { 0.1 };
    let attempted = 0.33;
    let raw = RawClient::start().await;
    let code = format!("workspace.FixtureLab.RoundTrip.Transparency = {other}\nreturn \"ok\"");
    let other_write = raw.luau(&live.studio_id, "Edit", &code).await;
    raw.close().await;
    live.evidence.set("other_writer", other_write);

    betterstudio_adapter_studio::test_support::skip_value_precheck(&live.adapter, true);
    let w = live
        .write_expecting(
            ROUND_TRIP,
            vec![("Transparency", PropertyValue::Number(attempted))],
            Some(&read.revision),
        )
        .await;
    betterstudio_adapter_studio::test_support::skip_value_precheck(&live.adapter, false);
    live.evidence.set("write", outcome_json(&w));
    let now = live
        .read(ROUND_TRIP)
        .await
        .expect("read after the conflict");
    let after = number(&now, "Transparency");
    live.evidence.set(
        "after",
        json!({
            "transparency": after,
            "is_other_writers": luau::near(after, other),
            "is_attempted": luau::near(after, attempted),
        }),
    );
    live.restore(
        ROUND_TRIP,
        vec![("Transparency", PropertyValue::Number(original))],
    )
    .await;

    assert_eq!(w.status(), Status::Failed, "{:#?}", w.errors);
    assert_eq!(w.errors.len(), 1, "{:#?}", w.errors);
    assert_eq!(w.errors[0].code, ErrorCode::StaleRevision);
    let details = w.errors[0].details.clone().unwrap_or_default();
    assert_eq!(details["reason"], "conflict", "{details}");
    assert_eq!(
        details["found_by"], "template",
        "the conflict must come from the chunk, not the adapter's check: {details}"
    );
    assert_eq!(details["conflicts"][0]["property"], "Transparency");
    assert!(
        details["conflicts"][0]["live"]
            .as_f64()
            .is_some_and(|live| luau::near(live, other)),
        "{details}"
    );
    assert!(
        w.changes.iter().all(|c| c.state == ChangeState::Planned),
        "{:?}",
        w.changes
    );
    assert!(w.revision_after.is_none());
    assert!(
        luau::near(after, other),
        "the write changed Transparency to {after}: something was applied"
    );
    live.finish().await;
}

/// A rotation by 90 degrees about Y, row by row.
const TURN_Y: [f64; 9] = [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0];
/// A rotation by 90 degrees about X, row by row.
const TURN_X: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 1.0, 0.0];

/// Typed values on real Studio: writes a `Vector3` (Size), a `Color3` (Color), a `CFrame` with
/// a rotation (CFrame) and an enum by its item name (Material, a string, 0007 rule 12), checks
/// each reads back as written (float32 precision) both in the chunk and independently, then
/// writes other values with the revision the first write returned, which must not be a false
/// conflict: the second write's baselines come from `inspect_instance`'s text forms and the
/// template compares them with what it encodes itself. Restores the originals.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_typed_values() {
    let mut live = Live::start("live_typed_values").await;
    let read = live.read(ROUND_TRIP).await.expect("read RoundTrip");
    let vector = |x, y, z| PropertyValue::Typed(TypedValue::Vector3 { x, y, z });
    let color = |r, g, b| PropertyValue::Typed(TypedValue::Color3 { r, g, b });
    let cframe =
        |position, rotation| PropertyValue::Typed(TypedValue::CFrame { position, rotation });
    // A part stores its Color as 8 bits per channel, so the colours are multiples of 1/255
    // (0.2 is 51/255); any other value would read back rounded and stay `synced`.
    let first = vec![
        ("CFrame", cframe([1.5, 6.0, -3.25], TURN_Y)),
        ("Color", color(0.2, 0.4, 0.8)),
        ("Material", PropertyValue::String("Neon".into())),
        ("Size", vector(4.0, 1.5, 2.25)),
    ];
    let second = vec![
        ("CFrame", cframe([-2.0, 5.0, 4.5], TURN_X)),
        ("Color", color(1.0, 0.0, 0.6)),
        ("Material", PropertyValue::String("SmoothPlastic".into())),
        ("Size", vector(3.0, 2.0, 1.0)),
    ];
    // The originals, in the adapter's JSON form; an enum by its item's name, as it is written.
    let originals: Vec<(&str, PropertyValue)> = first
        .iter()
        .map(|(name, kind)| {
            let now = kind
                .current_in(name, &read.properties)
                .unwrap_or_else(|| panic!("RoundTrip's {name} isn't readable as {kind:?}"));
            let value = match now {
                Value::String(s) => {
                    PropertyValue::String(s.rsplit('.').next().unwrap_or(&s).to_string())
                }
                other => serde_json::from_value(other).expect("a property value"),
            };
            (*name, value)
        })
        .collect();
    live.evidence.set(
        "originals",
        json!(
            originals
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_json()))
                .collect::<Map<_, _>>()
        ),
    );

    // Each written value as the chunk read it back, and as an independent read finds it.
    let check = |w: &WriteOutcome, after: &ReadOutput, props: &[(&str, PropertyValue)]| {
        let mut problems = Vec::new();
        for (name, value) in props {
            let chunk = w
                .output
                .properties
                .iter()
                .find(|p| p.property == *name)
                .and_then(|p| p.readback.clone());
            if !chunk.as_ref().is_some_and(|b| value.matches(b)) {
                problems.push(format!(
                    "{name}: written {}, read back {chunk:?}",
                    value.to_json()
                ));
            }
            let independent = value.current_in(name, &after.properties);
            if !independent.as_ref().is_some_and(|b| value.matches(b)) {
                problems.push(format!(
                    "{name}: written {}, studio.read found {independent:?}",
                    value.to_json()
                ));
            }
        }
        problems
    };

    let w1 = live
        .write_expecting(ROUND_TRIP, first.clone(), Some(&read.revision))
        .await;
    let after1 = live
        .read(ROUND_TRIP)
        .await
        .expect("read after the first write");
    let problems1 = check(&w1, &after1, &first);
    live.evidence.set("first", outcome_json(&w1));
    live.evidence.set("first_problems", json!(problems1));
    let w2 = match &w1.revision_after {
        Some(revision) => Some(
            live.write_expecting(ROUND_TRIP, second.clone(), Some(revision))
                .await,
        ),
        None => None,
    };
    let after2 = live
        .read(ROUND_TRIP)
        .await
        .expect("read after the second write");
    let problems2 = w2
        .as_ref()
        .map(|w| check(w, &after2, &second))
        .unwrap_or_default();
    live.evidence.set(
        "second",
        w2.as_ref().map(outcome_json).unwrap_or(Value::Null),
    );
    live.evidence.set("second_problems", json!(problems2));
    live.restore(ROUND_TRIP, originals.clone()).await;
    let restored = live.read(ROUND_TRIP).await.expect("read after restoring");
    let unrestored: Vec<&str> = originals
        .iter()
        .filter(|(name, value)| {
            !value
                .current_in(name, &restored.properties)
                .is_some_and(|b| value.matches(&b))
        })
        .map(|(name, _)| *name)
        .collect();
    live.evidence.set("unrestored", json!(unrestored));

    for (label, w) in [("first", Some(&w1)), ("second", w2.as_ref())] {
        let w = w.unwrap_or_else(|| panic!("the first write returned no revision: {w1:#?}"));
        assert_eq!(w.status(), Status::Succeeded, "{label}: {:#?}", w.errors);
        assert!(
            w.changes.iter().all(|c| c.state == ChangeState::Verified),
            "{label}: {:?}",
            w.changes
        );
        assert!(w.warnings.is_empty(), "{label}: {:#?}", w.warnings);
        assert!(w.revision_after.is_some(), "{label}");
    }
    assert!(problems1.is_empty(), "first write: {problems1:#?}");
    assert!(problems2.is_empty(), "second write: {problems2:#?}");
    assert!(unrestored.is_empty(), "not restored: {unrestored:?}");
    live.finish().await;
}

/// Said once a hands-on test has put RoundTrip back. A late edit or Undo after this lands on
/// top of the restore and changes the next test's starting value (seen on the Windows run).
const HANDS_OFF: &str =
    "done here and RoundTrip is restored: don't edit or press Undo in Studio until the next prompt";

/// The Transparency the person types during `live_atomicity`.
const PERSON_VALUE: f64 = 0.95;
/// Makes a hands-on prompt stand out in the test output.
const BANNER: &str = "################################################################";

/// Hands-on: a copy of the write template with a 3-second busy loop (no yield) between its
/// baseline check and its first write, sent through the test's own client while the person
/// edits RoundTrip.Transparency in Studio. Records what happened to the edit.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_atomicity() {
    let mut live = Live::start("live_atomicity").await;
    let read = live.read(ROUND_TRIP).await.expect("read RoundTrip");
    let original = number(&read, "Transparency");
    let written = if original < 0.5 { 0.6 } else { 0.2 };
    let params = Params {
        path: read.path.clone(),
        class_name: read.class_name.clone(),
        steps: vec![Step {
            property: "Transparency".into(),
            value: PropertyValue::Number(written),
            baseline: Some(json!(original)),
        }],
    };
    let code = luau::fill(&params).expect("fill the template");
    let busy = "local bsStart = os.clock()\nwhile os.clock() - bsStart < 3 do end\n";
    let anchor = "-- 3. One undo step";
    assert!(code.contains(anchor));
    let code = code.replacen(anchor, &format!("{busy}{anchor}"), 1);
    let raw = RawClient::start().await;
    let heads_up = "live_atomicity NEEDS YOU: select Workspace.FixtureLab.RoundTrip in Studio's \
        Explorer and click into Transparency in the Properties window. Studio will freeze for about \
        3 seconds while the test writes. Type 0.95 and press Enter only AFTER the freeze, when the \
        banner says NOW: an edit typed before or during the freeze doesn't stick.";
    say(&format!("{BANNER}\n[live] {heads_up}\n[live] {BANNER}"));
    for left in (1..=10).rev() {
        if left == 10 || left == 5 {
            say(&format!("{left} s to go. {heads_up}"));
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    say("Studio is about to freeze for about 3 seconds: don't type yet, wait for NOW");
    let sent = Instant::now();
    let reply = raw.luau(&live.studio_id, "Edit", &code).await;
    let chunk_ms = ms(sent);
    raw.close().await;
    // Wait for the person's edit to land after the chunk, reading back once a second and
    // reminding them now and then, for up to twice BETTERSTUDIO_LIVE_WAIT_SECONDS.
    let wait = Duration::from_secs(2 * wait_seconds());
    say(&format!(
        "{BANNER}\n[live] NOW: type 0.95 into RoundTrip.Transparency and press Enter (the write \
         returned after {chunk_ms} ms; waiting up to {} s for your edit)\n[live] {BANNER}",
        wait.as_secs()
    ));
    let waited = Instant::now();
    let mut reminded = Instant::now();
    let after = loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let after = live.read(ROUND_TRIP).await.expect("read after");
        if luau::near(number(&after, "Transparency"), PERSON_VALUE) || waited.elapsed() >= wait {
            break after;
        }
        if reminded.elapsed() >= Duration::from_secs(10) {
            reminded = Instant::now();
            say(&format!(
                "still waiting ({} s left): type 0.95 into RoundTrip.Transparency and press Enter",
                wait.saturating_sub(waited.elapsed()).as_secs()
            ));
        }
    };
    let answer = reply["text"]
        .as_str()
        .map(|t| luau::parse_reply(t, &params));
    let parsed = answer.as_ref().map(|a| format!("{a:?}"));
    let final_value = number(&after, "Transparency");
    live.evidence.set(
        "atomicity",
        json!({
            "original": original,
            "written": written,
            "chunk_ms": chunk_ms,
            "reply": reply,
            "parsed": parsed,
            "final_transparency": final_value,
            "final_is_written": luau::near(final_value, written),
            "final_is_original": luau::near(final_value, original),
            "chunk_readback": answer.as_ref().and_then(|a| match a {
                Ok(TemplateReply::Steps { steps, .. }) => steps[0].readback.clone(),
                _ => None,
            }),
            "final_is_person": luau::near(final_value, PERSON_VALUE),
            "note": "Expected: Studio froze during the chunk, the written value landed, and the person's edit (0.95) landed after it. A conflict means the edit landed before the chunk started: retry. A final value equal to the written one means no edit landed: inconclusive, retry.",
        }),
    );
    live.restore(
        ROUND_TRIP,
        vec![("Transparency", PropertyValue::Number(original))],
    )
    .await;
    say(HANDS_OFF);
    // Only a write that applied proves anything about interleaving, and the chunk's own
    // readback must be the written value: nothing changed it between apply and readback.
    match answer {
        Some(Ok(TemplateReply::Steps { steps, .. }))
            if steps.iter().all(|s| s.status == StepStatus::Applied) =>
        {
            let back = steps[0].readback.as_ref();
            assert!(
                back.is_some_and(|b| PropertyValue::Number(written).matches(b)),
                "the chunk read Transparency back as {back:?}, not the written {written}: {reply}"
            );
        }
        Some(Ok(TemplateReply::Conflict(_))) => panic!(
            "conflict: the person's edit landed before the chunk started, so nothing was written; run live_atomicity again and edit only after the prompt: {reply}"
        ),
        _ => panic!("the template's write didn't apply: {reply}"),
    }
    // The person's edit must have landed after the chunk; if Transparency is still the
    // written value, nothing about interleaving was tested.
    assert!(
        !luau::near(final_value, written),
        "inconclusive: no edit from the person landed (Transparency is still the written \
         {written}); run live_atomicity again and type 0.95 when asked"
    );
    assert!(
        luau::near(final_value, PERSON_VALUE),
        "Transparency ended as {final_value}, neither the written {written} nor the person's \
         {PERSON_VALUE}: {reply}"
    );
    live.finish().await;
}

/// Undo waypoints added by one probe with a build read, one read and one two-property write.
/// Records Studio's `ChangeHistoryService:GetCanUndo()` after each, then asks the person to press
/// Undo once, checks that both written properties reverted, and records the undone step's name
/// from `GetCanRedo()` in a separate call.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_undo_cost() {
    let mut live = Live::start("live_undo_cost").await;
    let raw = RawClient::start().await;
    let measure = "local CHS = game:GetService(\"ChangeHistoryService\")\n\
        local ok, a, b = pcall(function() return CHS:GetCanUndo() end)\n\
        return game:GetService(\"HttpService\"):JSONEncode({ ok = ok, can_undo = a, last = b })";
    let mut steps = Vec::new();
    steps.push(
        json!({ "after": "nothing", "undo": raw.luau(&live.studio_id, "Edit", measure).await }),
    );
    let probe = live.adapter.probe(Some(&live.studio_id)).await;
    let probe_ok = probe.studio.as_ref().is_some_and(|s| s.value.is_some());
    steps.push(json!({ "after": "probe with build", "ok": probe_ok, "undo": raw.luau(&live.studio_id, "Edit", measure).await }));
    let read = live.read(ROUND_TRIP).await.expect("read RoundTrip");
    steps
        .push(json!({ "after": "read", "undo": raw.luau(&live.studio_id, "Edit", measure).await }));
    raw.close().await;
    let original = number(&read, "Transparency");
    let anchored = read.properties["Anchored"].as_bool().expect("Anchored");
    let written = if original < 0.5 { 0.7 } else { 0.3 };
    let w = live
        .write(
            ROUND_TRIP,
            vec![
                ("Anchored", PropertyValue::Bool(!anchored)),
                ("Transparency", PropertyValue::Number(written)),
            ],
        )
        .await;
    steps.push(json!({ "after": "write of Anchored and Transparency (not measured, so Undo acts on it)", "status": w.status() }));
    say(&format!(
        "live_undo_cost: press Undo once in Studio now (Cmd+Z on a Mac, Ctrl+Z on Windows). Reading back in {} s.",
        wait_seconds()
    ));
    tokio::time::sleep(Duration::from_secs(wait_seconds())).await;
    // The undone step's name, from Studio itself, in its own call (it adds no undo step).
    let raw = RawClient::start().await;
    let redo = "local CHS = game:GetService(\"ChangeHistoryService\")\n\
        local ok, can, name = pcall(function() return CHS:GetCanRedo() end)\n\
        return game:GetService(\"HttpService\"):JSONEncode({ ok = ok, can_redo = can, redo_name = if name == nil then \"nil\" else tostring(name) })";
    let redo_reply = raw.luau(&live.studio_id, "Edit", redo).await;
    raw.close().await;
    let after = live.read(ROUND_TRIP).await.expect("read after Undo");
    let now = number(&after, "Transparency");
    let transparency_reverted = luau::near(now, original);
    let anchored_reverted = after.properties["Anchored"] == json!(anchored);
    live.evidence.set("steps", json!(steps));
    live.evidence.set(
        "after_one_undo",
        json!({
            "transparency": now,
            "anchored": after.properties["Anchored"],
            "transparency_reverted": transparency_reverted,
            "anchored_reverted": anchored_reverted,
            "redo": redo_reply,
        }),
    );
    live.restore(
        ROUND_TRIP,
        vec![
            ("Anchored", PropertyValue::Bool(anchored)),
            ("Transparency", PropertyValue::Number(original)),
        ],
    )
    .await;
    say(HANDS_OFF);
    assert_eq!(w.status(), Status::Succeeded, "{:#?}", w.errors);
    assert!(
        transparency_reverted && anchored_reverted,
        "one Undo didn't revert the whole write (Transparency reverted: {transparency_reverted}, Anchored reverted: {anchored_reverted}); redo: {redo_reply}"
    );
    live.finish().await;
}

/// Hands-on: with the network off, `live_smoke`'s first cycle; records which calls worked. Run
/// it alone with `BETTERSTUDIO_LIVE_OFFLINE=1` once the network is off (LIVE.md).
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_offline() {
    assert_eq!(
        std::env::var("BETTERSTUDIO_LIVE_OFFLINE").as_deref(),
        Ok("1"),
        "turn the network off, then run this test alone with BETTERSTUDIO_LIVE_OFFLINE=1 (LIVE.md)"
    );
    let mut live = Live::start("live_offline").await;
    let mut calls = Vec::new();
    let t = Instant::now();
    let probe = live.adapter.probe(Some(&live.studio_id)).await;
    calls.push(json!({ "call": "probe", "ms": ms(t), "studio_read": probe.studio.as_ref().map(|s| s.value.is_some()) }));
    let t = Instant::now();
    let read = live.read(ROUND_TRIP).await;
    calls.push(
        json!({ "call": "read", "ms": ms(t), "ok": read.is_ok(), "error": read.as_ref().err() }),
    );
    let mut kinds = Vec::new();
    if let Ok(read) = &read {
        let original = number(read, "Transparency");
        let target = if original < 0.5 {
            original + 0.25
        } else {
            original - 0.25
        };
        let t = Instant::now();
        let w = live
            .write(
                ROUND_TRIP,
                vec![("Transparency", PropertyValue::Number(target))],
            )
            .await;
        calls.push(json!({ "call": "write", "ms": ms(t), "outcome": outcome_json(&w) }));
        kinds.extend(w.errors.iter().map(|e| e.code));
        let t = Instant::now();
        let back = live.read(ROUND_TRIP).await;
        calls.push(json!({ "call": "read back", "ms": ms(t), "ok": back.is_ok() }));
        live.restore(
            ROUND_TRIP,
            vec![("Transparency", PropertyValue::Number(original))],
        )
        .await;
    } else if let Err(e) = &read {
        kinds.push(e.code);
    }
    live.evidence.set("calls", json!(calls));
    // A failure offline is a finding, not a test failure, unless it is a bug's code.
    assert!(
        !kinds.contains(&ErrorCode::Internal),
        "an offline call failed as internal: {calls:?}"
    );
    live.finish().await;
}

/// 0001 rule 8's player-input probe, through the test's own client: start a playtest, walk the
/// character to the door, press E, read `OpenCount` on the server, and stop the playtest
/// whatever happens. Records what each input tool did. Never saves.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_player_input_probe() {
    let mut live = Live::start("live_player_input_probe").await;
    let sid = live.studio_id.clone();
    let raw = RawClient::start().await;
    let mut steps = Vec::new();
    let mut record = |step: &str, r: Result<(bool, String), String>| {
        let v = match r {
            Ok((is_error, text)) => json!({ "step": step, "is_error": is_error, "text": text }),
            Err(e) => json!({ "step": step, "failed": e }),
        };
        steps.push(v);
    };
    let started = raw
        .call(
            "start_stop_play",
            json!({ "studio_id": sid, "is_start": true }),
        )
        .await;
    record("start_stop_play start", started);
    // Wait for the client data model, at most 30 s.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let state = raw
            .call("get_studio_state", json!({ "studio_id": sid }))
            .await;
        let ready = state
            .as_ref()
            .is_ok_and(|(_, text)| text.contains("Client"));
        if ready || Instant::now() > deadline {
            record("get_studio_state", state);
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    tokio::time::sleep(Duration::from_secs(3)).await;
    let walked = raw
        .call(
            "character_navigation",
            json!({ "studio_id": sid, "datamodel_type": "Client", "x": 0, "y": 3, "z": -37 }),
        )
        .await;
    record("character_navigation to the door", walked);
    let pressed = raw
        .call(
            "user_keyboard_input",
            json!({
                "studio_id": sid,
                "datamodel_type": "Client",
                "actions": [{ "action": "keyPress", "key_code": "E" }]
            }),
        )
        .await;
    record("user_keyboard_input E", pressed);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let count = raw
        .call(
            "execute_luau",
            json!({
                "studio_id": sid,
                "datamodel_type": "Server",
                "code": "return workspace.FixtureLab.Door.OpenCount.Value"
            }),
        )
        .await;
    record("OpenCount on the server", count);
    let stopped = raw
        .call(
            "start_stop_play",
            json!({ "studio_id": sid, "is_start": false }),
        )
        .await;
    let stop_ok = stopped.as_ref().is_ok_and(|(is_error, _)| !is_error);
    record("start_stop_play stop", stopped);
    raw.close().await;
    live.evidence.set("steps", json!(steps));
    assert!(
        stop_ok,
        "the playtest didn't stop: stop it in Studio by hand"
    );
    live.finish().await;
}
