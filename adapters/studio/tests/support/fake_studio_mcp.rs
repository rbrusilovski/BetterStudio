//! A stand-in for Roblox Studio's MCP server (`StudioMCP`), for the adapter's tests only
//! (roadmap 1.3 plan, Conventions). Never shipped, never started outside tests.
//!
//! It speaks newline-delimited JSON-RPC over stdin and stdout like the real server, answers
//! `initialize`, `tools/list` and `tools/call` from recorded replies (`tests/fixtures/`), and can
//! misbehave on cue. It never runs Luau: it recognises the adapter's templates by their first-line
//! marker and answers with canned JSON. Nothing but protocol frames goes to stdout.
//!
//! Arguments:
//! - `--scenario <name>`: `normal` (default), `hang`, `die_after_initialize`, `die_mid_call`,
//!   `garbage`, `garbage_then_exit`, `tools_changed`, `tool_missing`, `list_changed`,
//!   `no_studios`, `studio_toggle`, `changing_values`, `twins_matches`, `replay`, and for the
//!   write template `write_ok` (same as `normal`), `write_conflict`, `write_partial`,
//!   `write_first_fails`, `write_readback_mismatch`, `write_hang`, `write_dies`,
//!   `write_garbage`, `write_recording_unavailable`, `write_studio_gone`, `write_no_wrapper` (no
//!   per-call recording open, so the template answers with its own), `write_no_steps` (every
//!   step `not_reached`, none failed), `write_refuses_not_found`, `write_refuses_class_mismatch`
//!   and `write_refuses_ambiguous` (the template's own refusals); the instance changing under a
//!   write, at `Workspace.FixtureLab.RoundTrip`, from its second `inspect_instance` on (the
//!   write's check before sending): `write_recreated` (another `uniqueId`),
//!   `write_class_changed` (another class), `write_instance_gone` (no longer there); from its
//!   third on (the write's readback): `write_readback_gone`, `write_readback_other` (another
//!   `uniqueId`); `no_unique_id` (RoundTrip's reply has no `uniqueId`); and
//!   `ignore_stdin_close`, which keeps running for a minute after its stdin closes;
//!   `not_fixture`, whose one Studio has another place open (no fixture marker), for the live
//!   tests' guard; and for script readback (roadmap 1.6), `script_read_missing` (the tool is
//!   absent from the tool list) and `script_read_unnumbered` (`script_read` answers without line
//!   numbers, a format change).
//! - `script_read` answers as the 1.6 diagnostic recorded (D1, D2) for the fake's scripts (see
//!   `Fake::build_scripts`), and logs `script_read args <names> entire=<flag>` after its
//!   `tools/call` line so tests can check which arguments came.
//! - `--log <file>`: appends one line per received request (`initialize`, `tools/list`,
//!   `tools/call <tool>`, and `luau set_properties` for the write template), plus `started` and
//!   `pid <n>` when the process starts, so tests can count them across restarts and check that
//!   no server is left running.
//! - `--replay <file>`: with `replay`, a recorded reply file whose replies answer every call
//!   (first reply with the same tool name, else the first reply).
//!
//! The daemon starts its server with no arguments (`BETTERSTUDIO_STUDIO_MCP`), so the scenario
//! and the log can also come from `BETTERSTUDIO_FAKE_SCENARIO` and `BETTERSTUDIO_FAKE_LOG`.
//!
//! Without a write scenario, the write template is emulated: a step whose baseline differs from
//! the fake's world is a conflict (as the template's step 2; a `Vector3`, `Color3` or `CFrame`
//! baseline is compared with the world's value read in that type); a property the instance
//! doesn't have fails its step; the rest are applied to the fake's world, so later reads see
//! them. Under `changing_values`, the Baseplate's Transparency becomes 0.5, its Size
//! `2048, 20, 2048` and its CFrame's position `0, -6, 0` in the world at its second
//! `inspect_instance`.

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{BufRead, Write};

use serde_json::{Map, Value, json};

/// The 0.6 Windows tool list, the 47 tools the adapter was built against.
const TOOLS: &str = include_str!("../fixtures/tools/0.6-windows.json");
/// The 0.2 macOS first-launch list (44 tools), for the `fake::` self-test's other mode.
const TOOLS_FIRST: &str = include_str!("../fixtures/tools/0.2-macos-first-launch.json");
/// `inspect_instance` of Workspace.Baseplate on a fixture copy.
const READ_BASEPLATE: &str = include_str!("../fixtures/replies/read-baseplate-windows.json");
/// `list_roblox_studios` with one Studio open.
const LIST_STUDIOS: &str = include_str!("../fixtures/replies/list-studios-macos.json");
/// The 0.2 spike's read probe on a fixture copy (build, place name, edit data model).
const PROBE: &str = include_str!("../fixtures/replies/probe-luau-windows.json");
/// The "not connected" reply for an unknown `studio_id` (0.2 case C).
const UNKNOWN_ID: &str = include_str!("../fixtures/replies/C-unknown-studio-id.json");
/// `inspect_instance` of the fixture's three scripts (1.6 diagnostic, D5).
const INSPECT_SCRIPTS: &str = include_str!("../fixtures/replies/inspect-scripts-macos.json");
/// `script_read` of the fixture's scripts (1.6 diagnostic, D1).
const SCRIPT_READ_ENTIRE: &str = include_str!("../fixtures/replies/script-read-entire-macos.json");
/// `script_read`'s refusal of a line range with the whole-file flag (1.6 diagnostic, D1).
const SCRIPT_READ_RANGE: &str =
    include_str!("../fixtures/replies/script-read-line-range-macos.json");
/// What every recorded `script_read` error starts with (1.6 diagnostic, D2).
const READ_FILE_TOOL: &str =
    "sabuiltin_Assistant.rbxm.Assistant.Packages._Index.AssistantUI.AssistantUI.Tools.ReadFileTool";
/// The classes `script_read` reads.
const SCRIPT_CLASSES: [&str; 3] = ["Script", "LocalScript", "ModuleScript"];

/// The `studio_id` the fake's one Studio has (as recorded, with the id replaced).
const STUDIO_ID: &str = "<studio-id-1>";
/// The part the write tests change.
const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let scenario = arg("--scenario")
        .or_else(|| env("BETTERSTUDIO_FAKE_SCENARIO"))
        .unwrap_or_else(|| "normal".into());
    let log = arg("--log").or_else(|| env("BETTERSTUDIO_FAKE_LOG"));
    let replay = arg("--replay").map(|p| {
        let text = std::fs::read_to_string(&p).expect("read the --replay file");
        serde_json::from_str::<Value>(&text).expect("parse the --replay file")
    });
    let mut fake = Fake::new(scenario, log, replay);
    fake.log("started");
    fake.log(&format!("pid {}", std::process::id()));
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if !fake.handle(&msg) {
            return;
        }
    }
    // Stdin closed: a well-behaved server exits now.
    if fake.scenario == "ignore_stdin_close" {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}

struct Instance {
    class: String,
    unique_id: String,
    properties: Map<String, Value>,
}

struct Fake {
    scenario: String,
    log: Option<String>,
    replay: Option<Value>,
    /// Paths to instances, in the fake's one place.
    world: BTreeMap<String, Vec<Instance>>,
    calls: usize,
    list_calls: usize,
    /// `inspect_instance` calls per path found.
    inspects: BTreeMap<String, usize>,
    sent_list_changed: bool,
}

impl Fake {
    fn new(scenario: String, log: Option<String>, replay: Option<Value>) -> Self {
        let mut fake = Fake {
            scenario,
            log,
            replay,
            world: BTreeMap::new(),
            calls: 0,
            list_calls: 0,
            inspects: BTreeMap::new(),
            sent_list_changed: false,
        };
        fake.build_world();
        fake
    }

    /// The fixture place's instances the tests use: the recorded Baseplate, the marker, the
    /// round-trip part and the two `Twin`s (`Workspace.FixtureLab.Twins`), and the scripts (see
    /// [`Fake::build_scripts`]). Ids other than the recorded ones are made up.
    fn build_world(&mut self) {
        self.build_scripts();
        let recorded: Value = serde_json::from_str(READ_BASEPLATE).unwrap();
        let text = recorded["replies"][0]["text"].as_str().unwrap();
        let baseplate: Value = serde_json::from_str(text).unwrap();
        let props = baseplate["properties"].as_object().unwrap().clone();
        let part = |id: &str| Instance {
            class: "Part".into(),
            unique_id: id.into(),
            properties: {
                let mut p = props.clone();
                p.insert("UniqueId".into(), json!(id));
                p
            },
        };
        let folder = |id: &str| Instance {
            class: "Folder".into(),
            unique_id: id.into(),
            properties: Map::from_iter([("Name".to_string(), json!("Folder"))]),
        };
        self.world.insert(
            "Workspace".into(),
            vec![Instance {
                class: "Workspace".into(),
                unique_id: "54312ab6-a00e-6fc0-0b30-90f9000003e0".into(),
                properties: Map::new(),
            }],
        );
        self.world.insert(
            "Workspace.Baseplate".into(),
            vec![part(baseplate["uniqueId"].as_str().unwrap())],
        );
        self.world.insert(
            "Workspace.BetterStudioFixture".into(),
            vec![Instance {
                class: "StringValue".into(),
                unique_id: "54312ab6-a00e-6fc0-0b30-90f900000901".into(),
                properties: Map::from_iter([("Value".to_string(), json!("fixture-place/1"))]),
            }],
        );
        self.world.insert(
            "Workspace.FixtureLab".into(),
            vec![folder("54312ab6-a00e-6fc0-0b30-90f9000008e2")],
        );
        self.world.insert(
            "Workspace.FixtureLab.RoundTrip".into(),
            vec![part("54312ab6-a00e-6fc0-0b30-90f9000008e3")],
        );
        self.world.insert(
            "Workspace.FixtureLab.Twins".into(),
            vec![folder("54312ab6-a00e-6fc0-0b30-90f9000008e5")],
        );
        self.world.insert(
            "Workspace.FixtureLab.Twins.Twin".into(),
            vec![
                part("54312ab6-a00e-6fc0-0b30-90f9000008e6"),
                part("54312ab6-a00e-6fc0-0b30-90f9000008e7"),
            ],
        );
    }

    /// The fixture's scripts as the 1.6 diagnostic recorded them (D1, D5):
    /// `ServerScriptService.FixtureDoorLogic` (a `ModuleScript`), `.FixtureDoor` (an enabled
    /// `Script`, `RunContext` Legacy) and `.UnitTestRunner` (a disabled one), with their recorded
    /// sources (FixtureDoor's from `script_read`, since `inspect_instance` cut it). Made up, for
    /// the cases the place doesn't have: `StarterPlayer.StarterPlayerScripts.FixtureClient`, an
    /// enabled `LocalScript`; two `ModuleScript`s both at `ServerScriptService.TwinModule`; and
    /// `ServerScriptService.CrlfModule` (CRLF line ends) and `.NoNewlineModule` (no final LF).
    fn build_scripts(&mut self) {
        let recorded: Value = serde_json::from_str(INSPECT_SCRIPTS).unwrap();
        for reply in recorded["replies"].as_array().unwrap() {
            let v: Value = serde_json::from_str(reply["text"].as_str().unwrap()).unwrap();
            let path = v["path"].as_str().unwrap().to_string();
            let mut properties = v["properties"].as_object().unwrap().clone();
            if path == "ServerScriptService.FixtureDoor" {
                let read: Value = serde_json::from_str(SCRIPT_READ_ENTIRE).unwrap();
                let text = read["replies"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["arguments"]["target_file"] == path.as_str())
                    .unwrap()["text"]
                    .as_str()
                    .unwrap();
                properties.insert("Source".into(), json!(strip_line_numbers(text)));
            }
            self.world.insert(
                path,
                vec![Instance {
                    class: v["className"].as_str().unwrap().into(),
                    unique_id: v["uniqueId"].as_str().unwrap().into(),
                    properties,
                }],
            );
        }
        let container = |class: &str, id: &str| Instance {
            class: class.into(),
            unique_id: id.into(),
            properties: Map::new(),
        };
        let script = |class: &str, id: &str, source: &str, enabled: bool| {
            let mut properties = Map::from_iter([
                ("Source".to_string(), json!(source)),
                ("UniqueId".to_string(), json!(id)),
            ]);
            if class != "ModuleScript" {
                properties.insert("Enabled".into(), json!(enabled));
                properties.insert("Disabled".into(), json!(!enabled));
            }
            Instance {
                class: class.into(),
                unique_id: id.into(),
                properties,
            }
        };
        for (path, class, id) in [
            (
                "ServerScriptService",
                "ServerScriptService",
                "54312ab6-a00e-6fc0-0b30-90f9000003f0",
            ),
            (
                "StarterPlayer",
                "StarterPlayer",
                "54312ab6-a00e-6fc0-0b30-90f9000003f1",
            ),
            (
                "StarterPlayer.StarterPlayerScripts",
                "StarterPlayerScripts",
                "54312ab6-a00e-6fc0-0b30-90f9000003f2",
            ),
        ] {
            self.world.insert(path.into(), vec![container(class, id)]);
        }
        self.world.insert(
            "StarterPlayer.StarterPlayerScripts.FixtureClient".into(),
            vec![script(
                "LocalScript",
                "54312ab6-a00e-6fc0-0b30-90f900000a01",
                "-- A made-up LocalScript for the integration check's tests.\n",
                true,
            )],
        );
        // Line-ending cases for the readback's byte-for-byte tests.
        self.world.insert(
            "ServerScriptService.CrlfModule".into(),
            vec![script(
                "ModuleScript",
                "54312ab6-a00e-6fc0-0b30-90f900000a04",
                "local a = 1\r\nreturn a\r\n",
                true,
            )],
        );
        self.world.insert(
            "ServerScriptService.NoNewlineModule".into(),
            vec![script(
                "ModuleScript",
                "54312ab6-a00e-6fc0-0b30-90f900000a05",
                "return 'no newline at the end'",
                true,
            )],
        );
        self.world.insert(
            "ServerScriptService.TwinModule".into(),
            vec![
                script(
                    "ModuleScript",
                    "54312ab6-a00e-6fc0-0b30-90f900000a02",
                    "return 1\n",
                    true,
                ),
                script(
                    "ModuleScript",
                    "54312ab6-a00e-6fc0-0b30-90f900000a03",
                    "return 2\n",
                    true,
                ),
            ],
        );
    }

    fn log(&self, line: &str) {
        if let Some(path) = &self.log {
            let mut f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .expect("open the --log file");
            writeln!(f, "{line}").expect("write the --log file");
        }
    }

    fn logged(&self, line: &str) -> bool {
        self.log
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .is_some_and(|t| t.lines().any(|l| l == line))
    }

    fn send(&self, msg: Value) {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{msg}").expect("write stdout");
        out.flush().expect("flush stdout");
    }

    fn reply(&self, id: &Value, result: Value) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    /// Handles one message; `false` means exit now.
    fn handle(&mut self, msg: &Value) -> bool {
        let method = msg["method"].as_str().unwrap_or("");
        let id = &msg["id"];
        match method {
            "initialize" => {
                self.log("initialize");
                let version = msg["params"]["protocolVersion"]
                    .as_str()
                    .unwrap_or("2025-06-18");
                self.reply(
                    id,
                    json!({
                        "protocolVersion": version,
                        "capabilities": { "tools": { "listChanged": true } },
                        "serverInfo": { "name": "RobloxStudio", "version": "1.0.0" }
                    }),
                );
                // die_after_initialize: exit once initialize is answered.
                self.scenario != "die_after_initialize"
            }
            "notifications/initialized" | "notifications/cancelled" => true,
            "ping" => {
                self.reply(id, json!({}));
                true
            }
            "tools/list" => {
                self.log("tools/list");
                let tools = self.tools();
                self.reply(id, json!({ "tools": tools }));
                true
            }
            "tools/call" => {
                let tool = msg["params"]["name"].as_str().unwrap_or("").to_string();
                let args = msg["params"]["arguments"].clone();
                self.log(&format!("tools/call {tool}"));
                if tool == "script_read" {
                    // Which arguments came, so tests can check no line range was ever sent.
                    let keys: Vec<&String> = args
                        .as_object()
                        .map(|o| o.keys().collect())
                        .unwrap_or_default();
                    let keys: Vec<&str> = keys.iter().map(|k| k.as_str()).collect();
                    let entire = &args["should_read_entire_file"];
                    self.log(&format!(
                        "script_read args {} entire={entire}",
                        keys.join(",")
                    ));
                }
                self.calls += 1;
                self.call(id, &tool, &args)
            }
            _ if id.is_null() => true,
            _ => {
                self.send(json!({
                    "jsonrpc": "2.0", "id": id,
                    "error": { "code": -32601, "message": format!("Method not found: {method}") }
                }));
                true
            }
        }
    }

    /// The tool list this scenario serves, from the recorded list.
    fn tools(&self) -> Vec<Value> {
        let source = if self.scenario == "first_launch" {
            TOOLS_FIRST
        } else {
            TOOLS
        };
        let recorded: Value = serde_json::from_str(source).unwrap();
        let altered = self.scenario == "tools_changed"
            || (self.scenario == "list_changed" && self.sent_list_changed);
        recorded["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| !(self.scenario == "tool_missing" && t["name"] == "execute_luau"))
            .filter(|t| !(self.scenario == "script_read_missing" && t["name"] == "script_read"))
            .map(|t| {
                let mut t = t.as_object().unwrap().clone();
                // The fixtures keep a hash of each description, not its text.
                if let Some(hash) = t.remove("description_sha256") {
                    t.insert(
                        "description".into(),
                        json!(format!(
                            "Recorded description, SHA-256 {}",
                            hash.as_str().unwrap()
                        )),
                    );
                }
                if altered && t["name"] == "inspect_instance" {
                    let schema = t.get_mut("inputSchema").unwrap();
                    schema["properties"]["depth"] = json!({ "type": "integer" });
                    schema["required"] = json!(["path", "studio_id", "depth"]);
                }
                Value::Object(t)
            })
            .collect()
    }

    fn text_result(&self, id: &Value, is_error: bool, text: &str) {
        self.reply(
            id,
            json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }),
        );
    }

    fn call(&mut self, id: &Value, tool: &str, args: &Value) -> bool {
        match self.scenario.as_str() {
            "hang" => return true,
            "die_mid_call" if !self.logged("died") => {
                self.log("died");
                return false;
            }
            "garbage_then_exit" => {
                let mut out = std::io::stdout().lock();
                let _ = writeln!(out, "this is not JSON-RPC");
                let _ = out.flush();
                return false;
            }
            "garbage" => {
                let mut out = std::io::stdout().lock();
                let _ = writeln!(out, "this is not JSON-RPC {{");
                let _ = out.flush();
            }
            "replay" => {
                let replay = self.replay.as_ref().expect("--replay file");
                let replies = replay["replies"].as_array().unwrap();
                let pick = replies
                    .iter()
                    .find(|r| r["tool"] == tool)
                    .or(replies.first())
                    .expect("a recorded reply");
                let text = pick["text"].as_str().unwrap().to_string();
                self.text_result(id, pick["is_error"].as_bool().unwrap(), &text);
                return true;
            }
            _ => {}
        }
        let is_write = tool == "execute_luau"
            && args["code"]
                .as_str()
                .is_some_and(|c| c.starts_with("-- betterstudio:set_properties"));
        if is_write {
            self.log("luau set_properties");
            match self.scenario.as_str() {
                "write_hang" => return true,
                "write_dies" => return false,
                _ => {}
            }
        }
        let (is_error, text) = self.answer(tool, args);
        self.text_result(id, is_error, &text);
        if self.scenario == "list_changed" && !self.sent_list_changed {
            self.sent_list_changed = true;
            self.send(json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }));
        }
        true
    }

    fn unknown_id_text() -> String {
        let recorded: Value = serde_json::from_str(UNKNOWN_ID).unwrap();
        recorded["replies"][0]["text"].as_str().unwrap().to_string()
    }

    fn studio_listed(&self) -> bool {
        match self.scenario.as_str() {
            "no_studios" => false,
            // Listed, then gone for one list (0.2 case A), then back with the same id.
            "studio_toggle" => self.list_calls != 2,
            _ => true,
        }
    }

    fn answer(&mut self, tool: &str, args: &Value) -> (bool, String) {
        if tool == "list_roblox_studios" {
            self.list_calls += 1;
            if !self.studio_listed() {
                return (false, r#"{"studios":[]}"#.into());
            }
            let recorded: Value = serde_json::from_str(LIST_STUDIOS).unwrap();
            let text = recorded["replies"][0]["text"].as_str().unwrap();
            if self.scenario == "not_fixture" {
                return (false, text.replace("\"Place1\"", "\"MyGame\""));
            }
            return (false, text.into());
        }
        let sid = args["studio_id"].as_str().unwrap_or("");
        if sid != STUDIO_ID || self.scenario == "no_studios" {
            return (true, Self::unknown_id_text());
        }
        match tool {
            "inspect_instance" => self.inspect(args["path"].as_str().unwrap_or("")),
            "search_game_tree" => self.search(args),
            "execute_luau" => self.luau(args["code"].as_str().unwrap_or("")),
            "script_read" => self.script_read(args),
            "get_studio_state" => (
                false,
                "- Current Studio Mode: Edit\n- Available DataModels: Edit".into(),
            ),
            _ => (true, format!("The fake server has no answer for {tool}")),
        }
    }

    fn find(&self, path: &str) -> Option<(&String, &Vec<Instance>)> {
        // inspect_instance matches paths without regard to case.
        self.world
            .iter()
            .find(|(p, _)| p.eq_ignore_ascii_case(path))
    }

    fn instance_json(&self, path: &str, inst: &Instance) -> Value {
        let children: Vec<Value> = self
            .world
            .iter()
            .filter(|(p, _)| parent_of(p) == Some(path))
            .flat_map(|(p, v)| {
                v.iter()
                    .map(move |i| json!({ "path": p, "className": i.class }))
            })
            .collect();
        let mut out = json!({
            "path": path,
            "name": path.rsplit('.').next().unwrap(),
            "className": inst.class,
            "uniqueId": inst.unique_id,
            "children": {
                "immediateChildren": children,
                "totalDescendants": children.len(),
                "childrenCount": children.len()
            },
            "properties": inst.properties
        });
        // The instance at RoundTrip changing under a write: n is this inspect's number.
        let n = self.inspects.get(path).copied().unwrap_or(0);
        if path == ROUND_TRIP {
            let other_id = "54312ab6-a00e-6fc0-0b30-90f9000008f0";
            match self.scenario.as_str() {
                "write_recreated" if n >= 2 => out["uniqueId"] = json!(other_id),
                "write_readback_other" if n >= 3 => out["uniqueId"] = json!(other_id),
                "write_class_changed" if n >= 2 => out["className"] = json!("MeshPart"),
                "no_unique_id" => {
                    let o = out.as_object_mut().unwrap();
                    o.remove("uniqueId");
                    o["properties"].as_object_mut().unwrap().remove("UniqueId");
                }
                _ => {}
            }
        }
        out
    }

    fn inspect(&mut self, path: &str) -> (bool, String) {
        let not_found = || {
            // Recorded (0.2 case D): isError false, and the text isn't JSON.
            (
                false,
                format!("Error: Could not find any instances at path '{path}'"),
            )
        };
        let Some((found, _)) = self.find(path) else {
            return not_found();
        };
        let found = found.clone();
        let n = {
            let n = self.inspects.entry(found.clone()).or_default();
            *n += 1;
            *n
        };
        let gone = match self.scenario.as_str() {
            "write_instance_gone" => n >= 2,
            "write_readback_gone" => n >= 3,
            _ => false,
        };
        if gone && found == ROUND_TRIP {
            return not_found();
        }
        if self.scenario == "changing_values" && found == "Workspace.Baseplate" && n >= 2 {
            // Someone else changed it in Studio.
            let props = &mut self.world.get_mut(&found).unwrap()[0].properties;
            props.insert("Transparency".into(), json!(0.5));
            props.insert("Size".into(), json!("2048, 20, 2048"));
            props.insert("CFrame.Position".into(), json!("0, -6, 0"));
        }
        let list: Vec<Value> = self.world[&found]
            .iter()
            .map(|i| self.instance_json(&found, i))
            .collect();
        if list.len() == 1 || self.scenario != "twins_matches" {
            // Only one of several: not what Studio does (it returns every match, see
            // `twins_matches`), kept so the tree-search check stays covered.
            (false, list[0].to_string())
        } else {
            // What Studio answers (macOS run 1, `tests/fixtures/replies/inspect-twins-macos.json`).
            let n = list.len();
            let answer = json!({
                "note": format!("Multiple instances found with path '{found}'. All {n} matches are included below."),
                "count": n,
                "totalFound": n,
                "matches": list,
            });
            (false, answer.to_string())
        }
    }

    /// `script_read` as the 1.6 diagnostic recorded it (D1, D2): a line range with the
    /// whole-file flag (true by default) is refused with the recorded text; a missing path and a
    /// non-script get the recorded errors; a path naming several instances silently reads the
    /// first, as Studio did; a script's source comes back line-numbered.
    fn script_read(&self, args: &Value) -> (bool, String) {
        let path = args["target_file"].as_str().unwrap_or("");
        let entire = args["should_read_entire_file"].as_bool().unwrap_or(true);
        let ranged = args.get("start_line_one_indexed").is_some()
            || args.get("end_line_one_indexed_inclusive").is_some();
        if entire && ranged {
            let recorded: Value = serde_json::from_str(SCRIPT_READ_RANGE).unwrap();
            return (
                true,
                recorded["replies"][0]["text"].as_str().unwrap().into(),
            );
        }
        if !entire {
            return (true, "The fake server reads only whole scripts".into());
        }
        let Some((_, found)) = self.find(path) else {
            return (
                true,
                format!("{READ_FILE_TOOL}:55: Script not found at path: {path}"),
            );
        };
        let first = &found[0];
        if !SCRIPT_CLASSES.contains(&first.class.as_str()) {
            return (
                true,
                format!(
                    "{READ_FILE_TOOL}:59: Object at path is not a script type. Found: {}",
                    first.class
                ),
            );
        }
        let source = first.properties["Source"].as_str().unwrap_or("");
        if self.scenario == "script_read_unnumbered" {
            // A format change: the source with no line numbers.
            return (false, source.into());
        }
        (false, number_lines(source))
    }

    fn search(&self, args: &Value) -> (bool, String) {
        let path = args["path"].as_str().unwrap_or("");
        let depth = args["max_depth"].as_u64().unwrap_or(3) as usize;
        let start = if path.is_empty() { "Workspace" } else { path };
        // search_game_tree's paths are case-sensitive.
        let Some(root) = self.world.get(start) else {
            return (
                false,
                format!("Error: Could not find instance at path '{start}'"),
            );
        };
        let keywords: Vec<String> = args["keywords"]
            .as_str()
            .unwrap_or("")
            .split([',', ' '])
            .filter(|k| !k.is_empty())
            .map(str::to_lowercase)
            .collect();
        let mut out = vec![json!({
            "name": start.rsplit('.').next().unwrap(),
            "className": root[0].class,
            "fullPath": start,
            "parentName": parent_of(start).map(|p| p.rsplit('.').next().unwrap()).unwrap_or("Game"),
        })];
        let base = start.split('.').count();
        for (p, instances) in &self.world {
            let Some(rest) = p.strip_prefix(start).and_then(|r| r.strip_prefix('.')) else {
                continue;
            };
            if p.split('.').count() - base > depth || rest.is_empty() {
                continue;
            }
            let name = p.rsplit('.').next().unwrap();
            if !keywords.is_empty() && !keywords.iter().any(|k| name.to_lowercase().contains(k)) {
                continue;
            }
            for i in instances {
                out.push(json!({
                    "name": name,
                    "className": i.class,
                    "fullPath": p,
                    "parentName": parent_of(p).unwrap().rsplit('.').next().unwrap(),
                }));
            }
        }
        (false, Value::Array(out).to_string())
    }

    fn luau(&mut self, code: &str) -> (bool, String) {
        let first = code.lines().next().unwrap_or("");
        if first.contains("betterstudio:probe") {
            let recorded: Value = serde_json::from_str(PROBE).unwrap();
            let probe: Value =
                serde_json::from_str(recorded["replies"][0]["text"].as_str().unwrap()).unwrap();
            let marker = &self.world["Workspace.BetterStudioFixture"][0].properties["Value"];
            if self.scenario == "not_fixture" {
                let answer = json!({
                    "template": "probe/1",
                    "build": probe["studioVersion"],
                    "place_name": "MyGame.rbxl",
                    "is_edit": true,
                });
                return (false, answer.to_string());
            }
            let answer = json!({
                "template": "probe/1",
                "build": probe["studioVersion"],
                "place_name": probe["gameName"],
                "is_edit": probe["isEditDataModel"],
                "fixture_marker": marker,
            });
            return (false, answer.to_string());
        }
        if first.contains("betterstudio:set_properties") {
            return self.set_properties(code);
        }
        (
            true,
            "The fake server doesn't run Luau; only the adapter's templates get an answer".into(),
        )
    }
}

impl Fake {
    /// The write template's answer, from its parameters (the JSON in the long bracket).
    fn set_properties(&mut self, code: &str) -> (bool, String) {
        let answer = |mut v: Value| {
            v["template"] = json!("set_properties/2");
            (false, v.to_string())
        };
        if self.scenario == "write_garbage" {
            return (false, "this is not the template's JSON".into());
        }
        let Some(params) = long_bracket_param(code) else {
            return answer(json!({ "refused": { "reason": "bad_parameters" } }));
        };
        if let Some(reason) = self.scenario.strip_prefix("write_refuses_") {
            return answer(json!({ "refused": { "reason": reason } }));
        }
        let path = params["path"].as_str().unwrap_or("").to_string();
        let steps = params["steps"].as_array().cloned().unwrap_or_default();
        let Some(found) = self.world.get(&path) else {
            return answer(json!({ "refused": { "reason": "not_found" } }));
        };
        if found.len() > 1 {
            return answer(json!({ "refused": { "reason": "ambiguous" } }));
        }
        if found[0].class != params["class_name"].as_str().unwrap_or("") {
            return answer(json!({ "refused": { "reason": "class_mismatch" } }));
        }
        // Step 2: a baseline that differs from the world is a conflict.
        let conflicts: Vec<Value> = steps
            .iter()
            .filter_map(|step| {
                let base = step.get("baseline")?;
                let property = step["property"].as_str()?;
                let live = live_form(property, base, &found[0].properties)?;
                (!same(base, &live)).then(|| json!({ "property": property, "live": live }))
            })
            .collect();
        if !conflicts.is_empty() && self.scenario != "write_conflict" {
            return answer(json!({ "conflict": conflicts }));
        }
        match self.scenario.as_str() {
            "write_no_steps" => {
                let out: Vec<Value> = steps
                    .iter()
                    .map(|s| json!({ "property": s["property"], "status": "not_reached" }))
                    .collect();
                return answer(json!({ "steps": out, "recording": "studio" }));
            }
            "write_conflict" => {
                let property = steps[0]["property"].clone();
                return answer(json!({ "conflict": [{ "property": property, "live": 0.75 }] }));
            }
            "write_studio_gone" => return (true, Self::unknown_id_text()),
            "write_recording_unavailable" => {
                return answer(json!({ "refused": { "reason": "recording_unavailable" } }));
            }
            _ => {}
        }
        let fail_at = match self.scenario.as_str() {
            "write_first_fails" => Some(0),
            "write_partial" => Some(1),
            _ => None,
        };
        let mut out = Vec::new();
        let mut stopped = false;
        let mut applied = 0;
        for (i, step) in steps.iter().enumerate() {
            let property = step["property"].as_str().unwrap_or("").to_string();
            if stopped {
                out.push(json!({ "property": property, "status": "not_reached" }));
                continue;
            }
            let exists = self.world[&path][0].properties.contains_key(&property)
                || self.world[&path][0]
                    .properties
                    .contains_key(&format!("{property}.Position"));
            if fail_at == Some(i) || !exists {
                stopped = true;
                // The text Studio gave for a missing member (0.2 case E), for this instance.
                let error = format!("{property} is not a valid member of Part \"{path}\"");
                out.push(json!({ "property": property, "status": "failed", "error": error }));
                continue;
            }
            applied += 1;
            let value = step["value"].clone();
            if self.scenario != "write_readback_mismatch" {
                let props = &mut self.world.get_mut(&path).unwrap()[0].properties;
                for (k, v) in inspect_form(&property, &value) {
                    props.insert(k, v);
                }
            }
            out.push(json!({ "property": property, "status": "applied", "readback": value }));
        }
        // Studio's MCP server holds every execute_luau call in its own recording (macOS run 1),
        // so the template uses that one; `write_no_wrapper` stands for a server without it.
        let recording = if self.scenario != "write_no_wrapper" {
            "studio"
        } else if applied > 0 {
            "own_committed"
        } else {
            "own_cancelled"
        };
        answer(json!({ "steps": out, "recording": recording }))
    }
}

/// The world's value of `name` in the JSON form of `baseline` (as the template reads it): a
/// `Vector3` or `Color3` from `"x, y, z"`, a `CFrame` from `<name>.Position` and
/// `<name>.Rotation`, anything else as stored.
fn live_form(name: &str, baseline: &Value, props: &Map<String, Value>) -> Option<Value> {
    let numbers = |key: &str| -> Option<Vec<f64>> {
        props[key]
            .as_str()?
            .split(',')
            .map(|p| p.trim().parse().ok())
            .collect()
    };
    let at = |key: String| props.contains_key(&key).then_some(key);
    match baseline.get("type").and_then(Value::as_str) {
        Some("Vector3") => {
            let [x, y, z] = numbers(&at(name.into())?)?.try_into().ok()?;
            Some(json!({ "type": "Vector3", "x": x, "y": y, "z": z }))
        }
        Some("Color3") => {
            let [r, g, b] = numbers(&at(name.into())?)?.try_into().ok()?;
            Some(json!({ "type": "Color3", "r": r, "g": g, "b": b }))
        }
        Some("CFrame") => {
            let position = numbers(&at(format!("{name}.Position"))?)?;
            let rotation = numbers(&at(format!("{name}.Rotation"))?)?;
            Some(json!({ "type": "CFrame", "position": position, "rotation": rotation }))
        }
        _ => props.get(name).cloned(),
    }
}

/// The template's `same`: numbers within a relative 1e-6, objects and arrays member by member.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            (x - y).abs() <= 1e-6 * 1f64.max(x.abs()).max(y.abs())
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

/// The JSON document between the template's long brackets on its `local PARAMS = ` line.
fn long_bracket_param(code: &str) -> Option<Value> {
    let line = code.lines().find(|l| l.starts_with("local PARAMS = "))?;
    let rest = line.strip_prefix("local PARAMS = [")?;
    let level = rest.chars().take_while(|c| *c == '=').count();
    let eq = "=".repeat(level);
    let inner = rest.strip_prefix(&format!("{eq}["))?;
    let inner = inner.strip_suffix(&format!("]{eq}]"))?;
    serde_json::from_str(inner).ok()
}

/// A value in the template's JSON form as inspect_instance writes it (vectors as "x, y, z", a
/// CFrame split into .Position and .Rotation).
fn inspect_form(name: &str, value: &Value) -> Vec<(String, Value)> {
    let join = |xs: Vec<&Value>| {
        xs.iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match value["type"].as_str() {
        Some("Vector3") => vec![(
            name.into(),
            json!(join(vec![&value["x"], &value["y"], &value["z"]])),
        )],
        Some("Color3") => vec![(
            name.into(),
            json!(join(vec![&value["r"], &value["g"], &value["b"]])),
        )],
        Some("CFrame") => vec![
            (
                format!("{name}.Position"),
                json!(join(value["position"].as_array().unwrap().iter().collect())),
            ),
            (
                format!("{name}.Rotation"),
                json!(join(value["rotation"].as_array().unwrap().iter().collect())),
            ),
        ],
        _ => vec![(name.into(), value.clone())],
    }
}

/// A script's source as `script_read` shows it (1.6 diagnostic, D1): each line's number
/// right-aligned in six columns, `→`, the line's text; lines joined with LF.
fn number_lines(source: &str) -> String {
    source
        .split('\n')
        .enumerate()
        .map(|(i, line)| format!("{:>6}\u{2192}{line}", i + 1))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The inverse of [`number_lines`], for the recorded replies the fake is seeded from.
fn strip_line_numbers(text: &str) -> String {
    text.split('\n')
        .enumerate()
        .map(|(i, line)| {
            line.strip_prefix(&format!("{:>6}\u{2192}", i + 1))
                .expect("a recorded line-numbered reply")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn parent_of(path: &str) -> Option<&str> {
    path.rsplit_once('.').map(|(p, _)| p)
}
