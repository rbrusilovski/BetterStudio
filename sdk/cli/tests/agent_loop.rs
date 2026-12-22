//! Phase 1's loop, run by three scripted agent clients on one daemon and the fake Studio (roadmap
//! 1.9, decision 0013 rule 1): run the place's tests, read the script, fix it, run the tests again.
//! The bug is the one the live run plants. Each client sees only what its real counterpart shows
//! its model (rule 9):
//!
//! - **Codex** reads only `structuredContent`. Its MCP server gets only the environment variables
//!   Codex passes on, and the test's own (a throwaway daemon address, the fake Studio), and starts
//!   the daemon with them.
//! - **Claude Code** reads only the text. That is all it shows for an error; for a success it shows
//!   `structuredContent`, so this client works with less than the real one gets.
//! - **A shell agent** has no MCP: `betterstudio op run --json` and exit codes.
//!
//! This proves BetterStudio's side of the loop. `live_three_clients_each_fix_the_door` runs the same
//! clients on a real Studio. Whether a real agent finds its way through it is checked by hand. Both
//! are in [`LIVE-LOOP.md`](../LIVE-LOOP.md).

mod support;

use std::collections::BTreeSet;
use std::path::Path;

use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Value, json};
use support::live::Live;
use support::*;

/// The door script's rule, and the bug planted in it: a player standing exactly at the longest
/// distance can't use the door any more, which one of the fixture's five unit tests checks.
const RULE: &str = "<= maxDistance";
const BUG: &str = "< maxDistance";
const BROKEN_TEST: &str = "FixtureDoorLogic_Test > canUse allows the boundary distance";

/// The fixture's door script, as Studio gave it on a fixture copy (1.6 diagnostic, D5).
fn door_script() -> String {
    let recorded: Value = serde_json::from_str(include_str!(
        "../../../adapters/studio/tests/fixtures/replies/inspect-scripts-macos.json"
    ))
    .unwrap();
    let reply = recorded["replies"][0]["text"].as_str().unwrap();
    let door: Value = serde_json::from_str(reply).unwrap();
    assert_eq!(door["path"], "ServerScriptService.FixtureDoorLogic");
    door["properties"]["Source"].as_str().unwrap().to_string()
}

/// How a client reaches BetterStudio, and which half of an answer its model gets to see.
enum Client<'a> {
    Codex(&'a McpClient),
    ClaudeCode(&'a McpClient),
    Shell { env: &'a Env, folder: &'a Path },
}

impl Client<'_> {
    /// Runs `operation` and returns its output, read only from what this client shows its model.
    async fn run(&self, operation: &str, input: Value, revision: Option<&str>) -> Value {
        match self {
            Client::Codex(mcp) => {
                let result = mcp_call(mcp, operation, input, revision).await;
                structured(&result)["output"].clone()
            }
            Client::ClaudeCode(mcp) => {
                output_in(&text(&mcp_call(mcp, operation, input, revision).await))
            }
            Client::Shell { env, folder } => shell_run(env, folder, operation, input, revision),
        }
    }
}

/// Calls the tool whose schema lists `operation`, as a model finds it. No `studio_id`: the person
/// chose the Studio, and BetterStudio fills it in.
async fn mcp_call(
    mcp: &McpClient,
    operation: &str,
    input: Value,
    revision: Option<&str>,
) -> rmcp::model::CallToolResult {
    let holds = |tool: &Tool| {
        let schema = Value::Object((*tool.input_schema).clone());
        let listed = schema["properties"]["operation"]["enum"].as_array();
        listed.is_some_and(|names| names.contains(&json!(operation)))
    };
    let tools = mcp.tools().await;
    let tool = tools
        .iter()
        .find(|tool| holds(tool))
        .unwrap_or_else(|| panic!("no tool lists {operation}"));
    let mut arguments = json!({ "operation": operation, "input": input });
    if let Some(revision) = revision {
        arguments["expected_revision"] = json!(revision);
    }
    mcp.call(&tool.name, arguments).await
}

/// The output in an answer's text: the indented JSON after `output:`.
fn output_in(text: &str) -> Value {
    let (_, rest) = text.split_once("output:\n").expect(text);
    let json: Vec<&str> = rest.lines().take_while(|l| l.starts_with("  ")).collect();
    serde_json::from_str(&json.join("\n")).unwrap()
}

/// One command, its input in a file (a script's text is no command-line argument).
fn shell_run(
    env: &Env,
    folder: &Path,
    operation: &str,
    input: Value,
    revision: Option<&str>,
) -> Value {
    let file = env.base().join("input.json");
    std::fs::write(&file, input.to_string()).unwrap();
    let (input, folder) = (format!("@{}", arg(&file)), arg(folder));
    let mut args = vec!["op", "run", operation, "--write", "--json"];
    args.extend(["--input", &input, "--project", &folder]);
    if let Some(revision) = revision {
        args.extend(["--expected-revision", revision]);
    }
    let run = env.cli(&args);
    let output = run.json()["output"].clone();
    // The exit code alone tells a script whether the tests passed (rule 7).
    let passed = output.get("outcome").is_none_or(|o| o == "pass");
    assert_eq!(run.code, if passed { 0 } else { 9 }, "{run:?}");
    output
}

/// The loop, by a model that knows only what `client` shows it.
async fn fix_the_door(client: &Client<'_>) {
    let tests = client.run("studio.run_tests", json!({}), None).await;
    assert_eq!(tests["outcome"], "fail", "{tests}");
    let cases = tests["cases"].as_array().unwrap();
    let broken: Vec<&Value> = cases.iter().filter(|c| c["outcome"] != "pass").collect();
    assert_eq!(broken.len(), 1, "{tests}");
    assert_eq!(broken[0]["name"], BROKEN_TEST);
    assert!(broken[0]["message"].is_string(), "{tests}");

    let read = client
        .run("sync.read_script", json!({ "path": LOGIC_SCRIPT }), None)
        .await;
    let script = read["file"]["text"].as_str().unwrap();
    let revision = read["file"]["revision"].as_str().unwrap();
    assert!(script.contains(BUG), "{script}");

    let fixed = script.replace(BUG, RULE);
    let input = json!({ "path": LOGIC_SCRIPT, "content": fixed });
    let write = client.run("sync.write_script", input, Some(revision)).await;
    assert_eq!(write["state"], "integrated", "{write}");

    let tests = client.run("studio.run_tests", json!({}), None).await;
    assert_eq!(tests["outcome"], "pass", "{tests}");
    assert_eq!((&tests["run"], &tests["passed"]), (&json!(5), &json!(5)));
}

#[test]
fn agent_loop_three_clients_each_fix_the_door_on_one_daemon() {
    let mut env = Env::new();
    let project = connected_project();
    let folder = project.path();
    let holder = tempfile::tempdir().unwrap();
    map_logic_script(&mut env, folder, holder.path());
    let env = env;
    let _daemon = Started::new(&env);
    let door = door_script();
    assert_eq!(door.matches(RULE).count(), 1, "one place to plant the bug");
    // A person's editor writes the bug into the project; the sync tool carries it into Studio.
    let plant = || std::fs::write(folder.join(LOGIC_SCRIPT), door.replace(RULE, BUG)).unwrap();
    // BetterStudio's state decides, never what the agent says: the file is the fixture's own again,
    // and each loop started two playtests and stopped both.
    let judge = |loops: usize| {
        let file = std::fs::read_to_string(folder.join(LOGIC_SCRIPT)).unwrap();
        assert_eq!(file, door);
        assert_eq!(env.fake.count("luau run_tests"), 2 * loops);
        assert_eq!(env.fake.count("play started"), 2 * loops);
        assert_eq!(env.fake.count("play stopped"), 2 * loops);
    };
    plant();
    runtime().block_on(async {
        // No daemon runs yet: Codex's server starts it, with only what Codex passes on.
        let codex = env.mcp_as(&Agent::codex(), folder, &[]).await;
        fix_the_door(&Client::Codex(&codex)).await;
        judge(1);
        // Codex stays connected while the others work.
        plant();
        let claude = env.mcp_as(&Agent::claude_code(), folder, &[]).await;
        fix_the_door(&Client::ClaudeCode(&claude)).await;
        judge(2);
        plant();
        fix_the_door(&Client::Shell { env: &env, folder }).await;
        judge(3);
        // The shell's last session may still be closing.
        assert_eq!(env.wait_sessions(2), 2, "one for each connected agent");
        codex.close().await;
        claude.close().await;
    });
    assert!(
        env.answers(),
        "the daemon outlives the client that started it"
    );
    env.stop_and_check();
}

/// The same three clients on a real Studio, in a fixture copy whose door script a real sync tool
/// carries over from the folder `BETTERSTUDIO_LIVE_PROJECT` names.
#[test]
#[ignore = "needs live Studio"]
fn live_three_clients_each_fix_the_door() {
    let env = Env::live();
    let live = Live::start(&env);
    let synced = live.synced();
    assert_eq!(synced.own.matches(RULE).count(), 1, "the fixture's own");
    let folder = synced.folder.as_path();
    let plant = || {
        synced.save(&synced.own.replace(RULE, BUG));
        live.wait_for_sync(&synced);
    };
    let judge = |who: &str| {
        assert_eq!(synced.text(), synced.own, "{who}");
        live.wait_for_sync(&synced);
        println!("{who} fixed the door: the file is the fixture's own again, and so is Studio's");
    };
    runtime().block_on(async {
        let codex = env.mcp_as(&Agent::codex(), folder, &[]).await;
        plant();
        fix_the_door(&Client::Codex(&codex)).await;
        judge("the client shaped like Codex");
        let claude = env.mcp_as(&Agent::claude_code(), folder, &[]).await;
        plant();
        fix_the_door(&Client::ClaudeCode(&claude)).await;
        judge("the client shaped like Claude Code");
        plant();
        fix_the_door(&Client::Shell { env: &env, folder }).await;
        judge("the shell");
        codex.close().await;
        claude.close().await;
    });
}

/// The loop on the fake Studio gives every client the test's own daemon address. Without one, the address comes
/// from the user and a variable or two (decision 0006 rule 2), and Codex passes those on where
/// Studio runs: its server finds the daemon that a person's terminal started. Nothing is contacted.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn agent_loop_codex_resolves_the_same_daemon_address_as_a_terminal() {
    use betterstudio_protocol::channel::{AddressEnv, AddressOs, AddressUser, resolve_address};
    let terminal = AddressEnv {
        override_address: None,
        ..AddressEnv::from_process()
    };
    let passed = Agent::codex().passes_only.unwrap();
    let only = |name: &str, value: &Option<std::ffi::OsString>| {
        value.clone().filter(|_| passed.contains(&name))
    };
    let codex = AddressEnv {
        override_address: None,
        xdg_runtime_dir: only("XDG_RUNTIME_DIR", &terminal.xdg_runtime_dir),
        tmpdir: only("TMPDIR", &terminal.tmpdir),
    };
    let user = if cfg!(windows) {
        AddressUser::Sid("S-1-5-21-1-2-3-1001")
    } else {
        AddressUser::Uid(501)
    };
    let resolve = |env: &AddressEnv| resolve_address(AddressOs::current(), env, user).unwrap();
    assert_eq!(resolve(&codex), resolve(&terminal));
    // On Windows the daemon's log needs this one (decision 0008 rule 7), as does finding Studio.
    assert!(!cfg!(windows) || passed.contains(&"LOCALAPPDATA"));
}

/// Codex's `auto` approval mode asks a person before such a tool, and `codex exec`, with no one to
/// ask, refuses it (`requires_mcp_tool_approval` in `codex-rs/core/src/mcp_tool_call.rs`,
/// github.com/openai/codex, `main`, read 2026-12-20).
fn codex_asks_first(hints: &ToolAnnotations) -> bool {
    hints.destructive_hint == Some(true)
        || !hints.read_only_hint.unwrap_or(false)
            && (hints.destructive_hint.unwrap_or(true) || hints.open_world_hint.unwrap_or(true))
}

/// The rest of what Codex does with a tool list (same source and date): it names a tool
/// `mcp__<server>__<tool>`, in at most 64 of these characters, and strips descriptions out of an
/// input schema over 5,000 bytes.
#[test]
fn agent_loop_the_tool_list_fits_codex() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let tools = runtime().block_on(async {
        let codex = env.mcp_as(&Agent::codex(), project.path(), &[]).await;
        let tools = codex.tools().await;
        codex.close().await;
        tools
    });
    for tool in &tools {
        let name = format!("mcp__betterstudio__{}", tool.name);
        assert!(name.len() <= 64, "{name}");
        let allowed = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        assert!(name.chars().all(allowed), "{name}");
        let schema = Value::Object((*tool.input_schema).clone());
        assert!(schema.to_string().len() <= 5000, "{name}");
        assert_eq!(schema["type"], "object", "{name}");
        assert!(schema["properties"].is_object(), "{name}");
    }
    let asks: BTreeSet<&str> = tools
        .iter()
        .filter(|tool| codex_asks_first(tool.annotations.as_ref().unwrap()))
        .map(|tool| tool.name.as_ref())
        .collect();
    // What docs/setup.md tells people to allow for an unattended fixture run.
    assert_eq!(asks, BTreeSet::from(["scene_change", "script_change"]));
    daemon.stop();
}
