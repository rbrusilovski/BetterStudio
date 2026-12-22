//! The 1.6 live diagnostic (roadmap 1.6 plan, Phase 2.1): what Studio's `script_read` and
//! `inspect_instance` really answer for the fixture's scripts, recorded verbatim, so decision
//! 0009's readback rules (rule 7) can be checked against a real Studio before the Studio side of
//! script sync is built. `live_script_diagnostic` is `#[ignore = "needs live Studio"]`: run it
//! only as `roadmap/plans/phase-1-script-sync/evidence/DIAGNOSTIC.md` says, with a
//! `fixture-run-*` copy of `fixtures/roblox/fixture-place.rbxlx` open and Studio's MCP server on.
//!
//! It only reads. It sends tools only through the adapter's one allowlisted call
//! (`test_support::call`, which takes a `StudioTool`), and only the three tools [`DiagTool`]
//! names: `list_roblox_studios`, `inspect_instance` and `script_read`. It never runs Luau (so it
//! adds no "Assistant" undo waypoint of its own), never writes to the place, and never saves,
//! opens or closes one. Before any script is read it refuses unless the chosen Studio's place is
//! a file named `fixture-run-*` (not a cloud place) and `Workspace.BetterStudioFixture` reads
//! `fixture-place/1`.
//!
//! Each reply goes to its own JSON file in `BETTERSTUDIO_DIAGNOSTIC_OUT`, with Studio ids replaced
//! by `<studio_id>` and the home folder and user name removed. The fixture's script sources are in
//! the repo already; nothing here prints them.
//!
//! The guard and the whole run are also tested without Studio, against 1.3's fake server, so CI
//! runs them.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::connection::launch::plan_from_env;
use betterstudio_adapter_studio::connection::{
    CallError, Connection, ConnectionConfig, LaunchCommand, LaunchPlan, ToolReply,
};
use betterstudio_adapter_studio::test_support;
use betterstudio_adapter_studio::tools::StudioTool;
use serde_json::{Value, json};

const COPY_PREFIX: &str = "fixture-run-";
const MARKER_PATH: &str = "Workspace.BetterStudioFixture";
const MARKER: &str = "fixture-place/1";
const DOOR_LOGIC: &str = "ServerScriptService.FixtureDoorLogic";
const DOOR: &str = "ServerScriptService.FixtureDoor";
const TEST_RUNNER: &str = "ServerScriptService.UnitTestRunner";
/// How long the optional watch may run, at most.
const WATCH_MAX_SECONDS: u64 = 600;
/// How often the watch reads the script (0009 rule 9's poll interval).
const WATCH_INTERVAL: Duration = Duration::from_millis(250);
/// The watch records at most this many distinct replies.
const WATCH_MAX_CHANGES: usize = 50;

/// The only tools the diagnostic can send. Each maps to one allowlisted [`StudioTool`]; there is
/// no variant for the Luau tool or any tool that changes anything.
#[derive(Debug, Clone, Copy)]
enum DiagTool {
    ListRobloxStudios,
    InspectInstance,
    ScriptRead,
}

impl DiagTool {
    fn studio_tool(self) -> StudioTool {
        match self {
            DiagTool::ListRobloxStudios => StudioTool::ListRobloxStudios,
            DiagTool::InspectInstance => StudioTool::InspectInstance,
            DiagTool::ScriptRead => StudioTool::ScriptRead,
        }
    }
}

/// One call's record: what was asked, what came back, how long it took.
fn record(tool: DiagTool, args: &Value, answer: &Result<ToolReply, CallError>, ms: u64) -> Value {
    let reply = match answer {
        Ok(r) => json!({ "is_error": r.is_error, "text": r.text }),
        Err(e) => json!({ "call_failed": format!("{e:?}") }),
    };
    json!({
        "tool": tool.studio_tool().name(),
        "arguments": args,
        "reply": reply,
        "elapsed_ms": ms,
    })
}

async fn send(
    conn: &Connection,
    tool: DiagTool,
    args: &Value,
) -> (Result<ToolReply, CallError>, u64) {
    let Value::Object(map) = args.clone() else {
        panic!("arguments are an object")
    };
    let started = Instant::now();
    let answer = test_support::call(conn, tool.studio_tool(), map).await;
    (answer, started.elapsed().as_millis() as u64)
}

/// Picks the Studio to read from `list_roblox_studios`' text. `chosen` is
/// `BETTERSTUDIO_LIVE_STUDIO_ID`, if set. Returns the chosen `studio_id` and every listed id (for
/// scrubbing), or why it refuses. Refuses unless the chosen window's place is a file named
/// `fixture-run-*` that isn't a cloud place.
fn choose_studio(list_text: &str, chosen: Option<&str>) -> Result<(String, Vec<String>), String> {
    let v: Value = serde_json::from_str(list_text).map_err(|_| {
        "list_roblox_studios didn't answer with the JSON it usually does".to_string()
    })?;
    let studios = v
        .get("studios")
        .and_then(Value::as_array)
        .ok_or("list_roblox_studios' answer has no studios list")?;
    let ids: Vec<String> = studios
        .iter()
        .filter_map(|s| s.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    if studios.is_empty() {
        return Err("no Studio is open, or its MCP server is off".into());
    }
    let pick = match chosen.filter(|c| !c.is_empty()) {
        Some(id) => studios
            .iter()
            .find(|s| s.get("id").and_then(Value::as_str) == Some(id))
            .ok_or("BETTERSTUDIO_LIVE_STUDIO_ID names no open Studio")?,
        None => {
            let copies: Vec<&Value> = studios.iter().filter(|s| is_fixture_copy(s)).collect();
            match copies.as_slice() {
                [one] => *one,
                [] => {
                    return Err(format!(
                        "no open Studio has a place named {COPY_PREFIX}*; open a fixture copy (DIAGNOSTIC.md)"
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
    if !is_fixture_copy(pick) {
        return Err(format!(
            "refusing: the chosen Studio's place isn't a local file named {COPY_PREFIX}*"
        ));
    }
    let id = pick
        .get("id")
        .and_then(Value::as_str)
        .ok_or("the chosen Studio has no id")?;
    Ok((id.to_string(), ids))
}

/// Whether a listed Studio holds a local fixture copy: its place name starts `fixture-run-` and
/// it isn't a place saved to Roblox.
fn is_fixture_copy(studio: &Value) -> bool {
    let named = studio
        .get("name")
        .and_then(Value::as_str)
        .is_some_and(place_name_is_fixture_copy);
    let cloud = studio.get("persistedToCloud").and_then(Value::as_bool) == Some(true);
    named && !cloud
}

/// The name check on its own: `fixture-run-<something>`, never the original `fixture-place`.
fn place_name_is_fixture_copy(name: &str) -> bool {
    name.len() > COPY_PREFIX.len() && name.starts_with(COPY_PREFIX)
}

/// Whether `inspect_instance`'s reply for the marker reads `fixture-place/1`.
fn marker_matches(reply: &ToolReply) -> bool {
    serde_json::from_str::<Value>(&reply.text)
        .ok()
        .and_then(|v| v.pointer("/properties/Value").cloned())
        .and_then(|v| v.as_str().map(str::to_string))
        .as_deref()
        == Some(MARKER)
}

/// Text with Studio ids, the home folder and the user name replaced.
fn scrub(text: &str, studio_id: &str, others: &[String]) -> String {
    let mut out = text.to_string();
    if !studio_id.is_empty() {
        out = out.replace(studio_id, "<studio_id>");
    }
    let mut n = 1;
    for id in others
        .iter()
        .filter(|i| !i.is_empty() && i.as_str() != studio_id)
    {
        n += 1;
        out = out.replace(id.as_str(), &format!("<studio_id-{n}>"));
    }
    for var in ["HOME", "USERPROFILE", "LOCALAPPDATA"] {
        if let Ok(v) = std::env::var(var)
            && v.len() > 3
        {
            out = out.replace(&v.replace('\\', "\\\\"), "~");
            out = out.replace(&v, "~");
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

/// Writes the evidence files.
struct Out {
    dir: PathBuf,
    studio_id: String,
    ids: Vec<String>,
    files: Vec<String>,
}

impl Out {
    fn write(&mut self, name: &str, value: &Value) {
        let text = serde_json::to_string_pretty(value).expect("evidence is JSON");
        let text = scrub(&text, &self.studio_id, &self.ids);
        std::fs::create_dir_all(&self.dir).expect("create the diagnostic folder");
        std::fs::write(self.dir.join(name), text + "\n").expect("write a diagnostic file");
        self.files.push(name.to_string());
    }
}

/// What the optional watch does: read `path` every 250 ms for `seconds`.
struct Watch {
    path: String,
    seconds: u64,
}

impl Watch {
    fn from_env() -> Result<Option<Watch>, String> {
        let Some(seconds) = std::env::var("BETTERSTUDIO_DIAGNOSTIC_WATCH_SECONDS")
            .ok()
            .filter(|v| !v.is_empty())
        else {
            return Ok(None);
        };
        let seconds: u64 = seconds.parse().map_err(|_| {
            "BETTERSTUDIO_DIAGNOSTIC_WATCH_SECONDS isn't a whole number".to_string()
        })?;
        if seconds == 0 || seconds > WATCH_MAX_SECONDS {
            return Err(format!(
                "BETTERSTUDIO_DIAGNOSTIC_WATCH_SECONDS must be 1 to {WATCH_MAX_SECONDS}"
            ));
        }
        let path = std::env::var("BETTERSTUDIO_DIAGNOSTIC_WATCH_PATH")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| DOOR_LOGIC.to_string());
        Ok(Some(Watch { path, seconds }))
    }
}

/// Milliseconds since the Unix epoch, so a person can line a change they timed up with the watch.
fn epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn say(text: &str) {
    use std::io::Write as _;
    let mut err = std::io::stderr();
    let _ = writeln!(err, "\n[diagnostic] {text}");
    let _ = err.flush();
}

/// The whole diagnostic on one connection. Returns the files written, or why it refused or
/// failed. Nothing but [`DiagTool`]'s three tools is ever sent.
async fn run_diagnostic(
    conn: &Connection,
    chosen: Option<&str>,
    dir: &Path,
    watch: Option<Watch>,
) -> Result<Vec<String>, String> {
    // 1. Which Studio, and is it a fixture copy?
    let list_args = json!({});
    let (listed, list_ms) = send(conn, DiagTool::ListRobloxStudios, &list_args).await;
    let list = listed
        .as_ref()
        .map_err(|e| format!("can't list Studio's open places: {e:?}"))?;
    let (studio_id, ids) = choose_studio(&list.text, chosen)?;
    let mut out = Out {
        dir: dir.to_path_buf(),
        studio_id: studio_id.clone(),
        ids,
        files: Vec::new(),
    };
    let marker_args =
        json!({ "studio_id": studio_id, "datamodel_type": "Edit", "path": MARKER_PATH });
    let (marker, marker_ms) = send(conn, DiagTool::InspectInstance, &marker_args).await;
    match &marker {
        Ok(reply) if marker_matches(reply) => {}
        _ => return Err(format!("refusing: {MARKER_PATH} doesn't read {MARKER}")),
    }
    out.write(
        "00-list_roblox_studios.json",
        &record(DiagTool::ListRobloxStudios, &list_args, &listed, list_ms),
    );
    out.write(
        "01-inspect_instance-marker.json",
        &record(DiagTool::InspectInstance, &marker_args, &marker, marker_ms),
    );

    // 2. The fixed calls, D1, D2 and D5.
    let calls: Vec<(&str, DiagTool, Value)> = vec![
        (
            "02-script_read-FixtureDoorLogic-entire",
            DiagTool::ScriptRead,
            json!({ "studio_id": studio_id, "datamodel_type": "Edit", "target_file": DOOR_LOGIC, "should_read_entire_file": true }),
        ),
        (
            "03-script_read-FixtureDoor-entire",
            DiagTool::ScriptRead,
            json!({ "studio_id": studio_id, "datamodel_type": "Edit", "target_file": DOOR, "should_read_entire_file": true }),
        ),
        (
            "04-script_read-FixtureDoorLogic-lines-1-3",
            DiagTool::ScriptRead,
            json!({ "studio_id": studio_id, "datamodel_type": "Edit", "target_file": DOOR_LOGIC, "start_line_one_indexed": 1, "end_line_one_indexed_inclusive": 3 }),
        ),
        (
            "05-script_read-FixtureDoorLogic-no-flags",
            DiagTool::ScriptRead,
            json!({ "studio_id": studio_id, "datamodel_type": "Edit", "target_file": DOOR_LOGIC }),
        ),
        (
            "06-script_read-missing",
            DiagTool::ScriptRead,
            json!({ "studio_id": studio_id, "datamodel_type": "Edit", "target_file": "ServerScriptService.NoSuchScript", "should_read_entire_file": true }),
        ),
        (
            "07-script_read-not-a-script",
            DiagTool::ScriptRead,
            json!({ "studio_id": studio_id, "datamodel_type": "Edit", "target_file": "Workspace.FixtureLab", "should_read_entire_file": true }),
        ),
        (
            "08-script_read-ambiguous",
            DiagTool::ScriptRead,
            json!({ "studio_id": studio_id, "datamodel_type": "Edit", "target_file": "Workspace.FixtureLab.Twins.Twin", "should_read_entire_file": true }),
        ),
        (
            "09-inspect_instance-FixtureDoorLogic",
            DiagTool::InspectInstance,
            json!({ "studio_id": studio_id, "datamodel_type": "Edit", "path": DOOR_LOGIC }),
        ),
        (
            "10-inspect_instance-FixtureDoor",
            DiagTool::InspectInstance,
            json!({ "studio_id": studio_id, "datamodel_type": "Edit", "path": DOOR }),
        ),
        (
            "11-inspect_instance-UnitTestRunner",
            DiagTool::InspectInstance,
            json!({ "studio_id": studio_id, "datamodel_type": "Edit", "path": TEST_RUNNER }),
        ),
        // The same read again, to see whether two reads of an unchanged script agree.
        (
            "12-script_read-FixtureDoorLogic-entire-again",
            DiagTool::ScriptRead,
            json!({ "studio_id": studio_id, "datamodel_type": "Edit", "target_file": DOOR_LOGIC, "should_read_entire_file": true }),
        ),
    ];
    for (name, tool, args) in &calls {
        let (answer, ms) = send(conn, *tool, args).await;
        out.write(&format!("{name}.json"), &record(*tool, args, &answer, ms));
    }

    // 3. The optional watch, for D3 and D6: every distinct reply, with when it first came.
    let mut watched = Value::Null;
    if let Some(watch) = watch {
        say(&format!(
            "watching {} for {} s: make your change now (DIAGNOSTIC.md)",
            watch.path, watch.seconds
        ));
        let args = json!({ "studio_id": studio_id, "datamodel_type": "Edit", "target_file": watch.path, "should_read_entire_file": true });
        let started = Instant::now();
        let started_epoch_ms = epoch_ms();
        let deadline = Duration::from_secs(watch.seconds);
        let mut last: Option<Value> = None;
        let mut changes = Vec::new();
        let mut reads = 0u64;
        while started.elapsed() < deadline && changes.len() < WATCH_MAX_CHANGES {
            let (answer, ms) = send(conn, DiagTool::ScriptRead, &args).await;
            reads += 1;
            let reply = match &answer {
                Ok(r) => json!({ "is_error": r.is_error, "text": r.text }),
                Err(e) => json!({ "call_failed": format!("{e:?}") }),
            };
            if last.as_ref() != Some(&reply) {
                changes.push(json!({
                    "at_ms": started.elapsed().as_millis() as u64,
                    "at_epoch_ms": epoch_ms(),
                    "call_ms": ms,
                    "reply": reply,
                }));
                if last.is_some() {
                    say(&format!(
                        "the reply changed at {} ms",
                        started.elapsed().as_millis()
                    ));
                }
                last = Some(reply);
            }
            tokio::time::sleep(WATCH_INTERVAL).await;
        }
        watched = json!({
            "path": watch.path,
            "seconds": watch.seconds,
            "started_epoch_ms": started_epoch_ms,
            "reads": reads,
            "distinct_replies": changes,
        });
        out.write("13-watch.json", &watched);
    }

    // 4. A summary: the server, the contract check's view of the two tools, the files.
    let server = conn.server_info().await.map_err(|e| format!("{e:?}"));
    let contract = conn.contract().await.map_err(|e| format!("{e:?}"));
    let contract_rows = contract.as_ref().map(|c| {
        serde_json::to_value(c)
            .ok()
            .and_then(|v| v.get("tools").cloned())
            .and_then(|t| t.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter(|t| {
                matches!(
                    t.get("tool").and_then(Value::as_str),
                    Some("script_read" | "inspect_instance")
                )
            })
            .collect::<Vec<_>>()
    });
    let mut files = out.files.clone();
    files.push("summary.json".into());
    let summary = json!({
        "test": "live_script_diagnostic",
        "os": std::env::consts::OS,
        "server": server.map(|s| json!({ "name": s.name, "version": s.version })).unwrap_or_else(|e| json!({ "error": e })),
        "contract": contract_rows.map(Value::Array).unwrap_or_else(|e| json!({ "error": e })),
        "watch": !watched.is_null(),
        "files": files,
        "tools_sent": ["list_roblox_studios", "inspect_instance", "script_read"],
    });
    out.write("summary.json", &summary);
    Ok(out.files)
}

/// The live diagnostic (Phase 2.1). See the module docs and DIAGNOSTIC.md.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_script_diagnostic() {
    let dir = std::env::var_os("BETTERSTUDIO_DIAGNOSTIC_OUT")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            panic!("set BETTERSTUDIO_DIAGNOSTIC_OUT to a folder outside the repo (DIAGNOSTIC.md)")
        });
    let watch = Watch::from_env().unwrap_or_else(|why| panic!("{why}"));
    let conn = Connection::new(ConnectionConfig::new(plan_from_env()));
    let chosen = std::env::var("BETTERSTUDIO_LIVE_STUDIO_ID").ok();
    let result = run_diagnostic(&conn, chosen.as_deref(), &dir, watch).await;
    let stopped = conn.shutdown().await;
    match result {
        Ok(files) => say(&format!(
            "wrote {} files to BETTERSTUDIO_DIAGNOSTIC_OUT",
            files.len()
        )),
        Err(why) => panic!("live_script_diagnostic: {why}"),
    }
    assert!(
        stopped.exited,
        "Studio's MCP server didn't exit: {stopped:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// Without Studio (CI runs these)
// ---------------------------------------------------------------------------------------------

#[test]
fn name_check_accepts_only_fixture_copies() {
    assert!(place_name_is_fixture_copy("fixture-run-a.rbxlx"));
    assert!(place_name_is_fixture_copy("fixture-run-2026"));
    for name in [
        "fixture-place.rbxlx",
        "MyGame",
        "Place1",
        "fixture-run-",
        "",
        "my-fixture-run-a",
    ] {
        assert!(!place_name_is_fixture_copy(name), "{name} must be refused");
    }
}

#[test]
fn guard_refuses_places_that_arent_fixture_copies() {
    let one = |name: &str, cloud: bool| {
        json!({ "studios": [ { "id": "s1", "mode": "Edit", "name": name, "persistedToCloud": cloud } ] })
            .to_string()
    };
    assert_eq!(
        choose_studio(&one("fixture-run-a.rbxlx", false), None).unwrap(),
        ("s1".to_string(), vec!["s1".to_string()])
    );
    let why = choose_studio(&one("MyGame", false), None).unwrap_err();
    assert!(why.contains(COPY_PREFIX), "{why}");
    let why = choose_studio(&one("MyGame", false), Some("s1")).unwrap_err();
    assert!(why.starts_with("refusing"), "{why}");
    let why = choose_studio(&one("fixture-run-a", true), Some("s1")).unwrap_err();
    assert!(
        why.starts_with("refusing"),
        "cloud places are refused: {why}"
    );
    let why = choose_studio(&one("fixture-run-a.rbxlx", false), Some("s9")).unwrap_err();
    assert!(why.contains("names no open Studio"), "{why}");
    let why = choose_studio(r#"{"studios":[]}"#, None).unwrap_err();
    assert!(why.contains("no Studio"), "{why}");
    let two = json!({ "studios": [
        { "id": "s1", "name": "fixture-run-a.rbxlx" },
        { "id": "s2", "name": "fixture-run-b.rbxlx" } ] })
    .to_string();
    assert!(choose_studio(&two, None).unwrap_err().contains("several"));
    assert_eq!(choose_studio(&two, Some("s2")).unwrap().0, "s2");
    assert!(choose_studio("not json", None).is_err());
}

#[test]
fn scrub_replaces_studio_ids() {
    let text = r#"{"id":"abc-123","other":"def-456"}"#;
    let out = scrub(text, "abc-123", &["abc-123".into(), "def-456".into()]);
    assert_eq!(out, r#"{"id":"<studio_id>","other":"<studio_id-2>"}"#);
}

fn fake(args: &[&str]) -> Connection {
    let fake = PathBuf::from(env!("CARGO_BIN_EXE_betterstudio-fake-studio-mcp"));
    let mut config = ConnectionConfig::new(LaunchPlan::Command(
        LaunchCommand::program(fake).with_args(args.iter().copied()),
    ));
    config.call_timeout = Duration::from_secs(5);
    Connection::new(config)
}

fn tools_called(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.strip_prefix("tools/call "))
        .map(str::to_string)
        .collect()
}

/// The fake's one Studio has a place that isn't a fixture copy: the diagnostic refuses after
/// listing Studios, reads no script and writes no file.
#[tokio::test]
async fn diagnostic_refuses_before_reading_any_script() {
    let tmp = tempfile::tempdir().unwrap();
    for scenario in ["not_fixture", "normal"] {
        let log = tmp.path().join(format!("{scenario}.log"));
        let out = tmp.path().join(format!("{scenario}-out"));
        let conn = fake(&["--scenario", scenario, "--log", log.to_str().unwrap()]);
        let why = run_diagnostic(&conn, None, &out, None).await.unwrap_err();
        assert!(why.contains(COPY_PREFIX), "{scenario}: {why}");
        let why = run_diagnostic(&conn, Some("<studio-id-1>"), &out, None)
            .await
            .unwrap_err();
        assert!(why.starts_with("refusing"), "{scenario}: {why}");
        assert!(conn.shutdown().await.exited);
        assert_eq!(
            tools_called(&log),
            ["list_roblox_studios", "list_roblox_studios"]
        );
        assert!(!out.exists(), "nothing is written when the guard refuses");
    }
}

/// A recorded-style fixture copy (the fake's `replay` scenario): the whole run goes through,
/// writes one file per call, scrubs the Studio id, and sends nothing but the three read tools.
#[tokio::test]
async fn diagnostic_runs_against_a_fixture_copy_and_sends_only_reads() {
    let tmp = tempfile::tempdir().unwrap();
    let replay = tmp.path().join("replay.json");
    let list = json!({ "studios": [ { "id": "sid-777", "mode": "Edit", "name": "fixture-run-a.rbxlx", "persistedToCloud": false } ] });
    let marker = json!({ "path": MARKER_PATH, "className": "StringValue", "properties": { "Value": MARKER } });
    std::fs::write(
        &replay,
        json!({ "replies": [
            { "tool": "list_roblox_studios", "is_error": false, "text": list.to_string() },
            { "tool": "inspect_instance", "is_error": false, "text": marker.to_string() },
            { "tool": "script_read", "is_error": false, "text": "return {}\n" }
        ] })
        .to_string(),
    )
    .unwrap();
    let log = tmp.path().join("calls.log");
    let out = tmp.path().join("out");
    let conn = fake(&[
        "--scenario",
        "replay",
        "--replay",
        replay.to_str().unwrap(),
        "--log",
        log.to_str().unwrap(),
    ]);
    let watch = Some(Watch {
        path: DOOR_LOGIC.into(),
        seconds: 1,
    });
    let files = run_diagnostic(&conn, None, &out, watch).await.unwrap();
    assert!(conn.shutdown().await.exited);
    assert_eq!(files.len(), 2 + 11 + 1 + 1, "{files:?}");
    for f in &files {
        let text = std::fs::read_to_string(out.join(f)).unwrap();
        assert!(!text.contains("sid-777"), "{f} still holds the studio id");
        serde_json::from_str::<Value>(&text).unwrap();
    }
    let first =
        std::fs::read_to_string(out.join("02-script_read-FixtureDoorLogic-entire.json")).unwrap();
    let first: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(first["arguments"]["studio_id"], "<studio_id>");
    assert_eq!(first["reply"]["text"], "return {}\n");
    let summary: Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("summary.json")).unwrap()).unwrap();
    let rows = summary["contract"].as_array().expect("the contract rows");
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows.iter().any(|r| r["tool"] == "script_read"));
    let called = tools_called(&log);
    assert!(called.iter().any(|t| t == "script_read"));
    for tool in &called {
        assert!(
            matches!(
                tool.as_str(),
                "list_roblox_studios" | "inspect_instance" | "script_read"
            ),
            "the diagnostic sent {tool}"
        );
    }
}
