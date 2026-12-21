//! `betterstudio mcp` driven as an MCP client drives it (roadmap 1.5, stages 5.2 and 5.3;
//! decision 0008 rules 12–14): `rmcp`'s own client starts the real binary as a child and speaks
//! MCP over its stdin and stdout, against a test daemon on the fake Studio MCP server. Every
//! daemon and server a test starts is stopped by the test and by drop guards.

mod support;

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use betterstudio_protocol::{OperationDescriptor, SideEffects};
use betterstudio_sdk::frontdoor::mcp_family;
use serde_json::{Value, json};
use support::*;

const FAMILY_TOOLS: [&str; 5] = [
    "project",
    "scene_read",
    "scene_change",
    "script_change",
    "describe_operation",
];

/// The daemon's operations, from `op list --json` (`daemon.operations`).
fn operations(env: &Env) -> Vec<OperationDescriptor> {
    let run = env.cli(&["op", "list", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    serde_json::from_value(run.json()["operations"].clone()).unwrap()
}

fn read_args() -> Value {
    json!({ "operation": "studio.read", "input": { "path": ROUND_TRIP } })
}

fn set_args(transparency: f64) -> Value {
    json!({
        "operation": "studio.set_properties",
        "input": { "path": ROUND_TRIP, "properties": { "Transparency": transparency } }
    })
}

fn session_of(result: &rmcp::model::CallToolResult) -> String {
    structured(result)["output"]["session"]
        .as_str()
        .unwrap()
        .to_string()
}

// ----- Stage 5.2: the stdio server and its session -----

#[test]
fn mcp_session_initialize_then_one_session_while_it_runs_and_none_after() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        let info = mcp.server_info();
        let server = info.server_info.clone().unwrap();
        assert_eq!(server.name, "betterstudio");
        assert_eq!(server.version, env!("CARGO_PKG_VERSION"));
        let instructions = info.instructions.clone().unwrap();
        assert!(instructions.starts_with("BetterStudio "), "{instructions}");
        // A broken scene_change may have run: the instructions send the agent to a read first.
        assert!(!instructions.contains("can be retried"), "{instructions}");
        assert!(
            instructions.contains("After a broken scene_change, call scene_read"),
            "{instructions}"
        );
        assert!(info.capabilities.tools.is_some());
        assert_eq!(env.sessions(), 1, "one session while the server runs");
        let result = mcp
            .call("project", json!({ "operation": "project.info" }))
            .await;
        assert_eq!(result.is_error, Some(false), "{result:?}");
        assert_eq!(structured(&result)["output"]["access"], "read_write");
        assert_eq!(env.sessions(), 1, "calls reuse the one session");
        let pid = mcp.pid;
        mcp.close().await;
        assert!(!process_exists(pid), "the server exited");
    });
    assert_eq!(
        env.wait_sessions(0),
        0,
        "no session after the client closed"
    );
    daemon.stop();
}

#[test]
fn mcp_session_read_only_flag_gives_a_read_only_session() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &["--read-only"]).await;
        assert!(
            mcp.server_info()
                .instructions
                .unwrap()
                .contains("--read-only")
        );
        let result = mcp
            .call("project", json!({ "operation": "project.info" }))
            .await;
        assert_eq!(structured(&result)["output"]["access"], "read_only");
        mcp.close().await;
    });
    daemon.stop();
}

#[test]
fn mcp_session_never_above_the_projects_max_access() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = project(betterstudio_protocol::AccessLevel::ReadOnly);
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        let result = mcp
            .call("project", json!({ "operation": "project.info" }))
            .await;
        assert_eq!(structured(&result)["output"]["access"], "read_only");
        mcp.close().await;
    });
    daemon.stop();
}

#[test]
fn mcp_session_starts_the_daemon_when_none_answers() {
    let env = Env::new();
    let _started = Started::new(&env);
    let project = connected_project();
    assert!(!env.answers());
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        assert!(env.answers(), "the server started the daemon");
        assert_eq!(env.sessions(), 1);
        let result = mcp.call("scene_read", read_args()).await;
        assert_eq!(result.is_error, Some(false), "{result:?}");
        mcp.close().await;
    });
    // The daemon outlives the server, like one `connect` started; the person stops it.
    assert!(env.answers());
    assert_eq!(env.wait_sessions(0), 0);
    env.stop_and_check();
}

#[test]
fn mcp_session_reopens_after_the_daemon_is_killed_and_restarted() {
    let env = Env::new();
    let project = connected_project();
    let first = Foreground::start(&env);
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        let info = json!({ "operation": "project.info" });
        let before = session_of(&mcp.call("project", info.clone()).await);

        // A crash, then a new daemon: the next read succeeds on a new session.
        first.kill();
        let second = Foreground::start(&env);
        let result = mcp.call("project", info.clone()).await;
        assert_eq!(result.is_error, Some(false), "{result:?}");
        let after = session_of(&result);
        assert_ne!(before, after, "a new session");
        assert_eq!(env.sessions(), 1);

        // A change is never sent twice: the call that finds the connection broken fails with
        // not_connected, and the next call opens a new session.
        second.kill();
        let third = Foreground::start(&env);
        let result = mcp.call("scene_change", set_args(0.5)).await;
        assert_eq!(result.is_error, Some(true), "{result:?}");
        assert_eq!(
            structured(&result)["error"]["code"],
            "not_connected",
            "{result:?}"
        );
        assert_eq!(env.fake.count("luau set_properties"), 0);
        let result = mcp.call("project", info).await;
        assert_eq!(result.is_error, Some(false), "{result:?}");
        assert_ne!(session_of(&result), after);
        mcp.close().await;
        third.stop();
    });
}

#[test]
fn mcp_session_stdout_carries_only_mcp_messages_and_stdin_close_exits_0() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let mut child = Command::new(env!("CARGO_BIN_EXE_betterstudio"))
        .args(["mcp", "--json", "--project", &arg(project.path())])
        .envs(env.vars())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let messages = [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": { "name": "raw-test", "version": "0" } } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {
            "name": "project", "arguments": { "operation": "project.info" } } }),
        json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {
            "name": "scene_read", "arguments": read_args() } }),
        json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {
            "name": "scene_change", "arguments": set_args(0.5) } }),
        json!({ "jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {
            "name": "no_such_tool", "arguments": {} } }),
    ];
    let mut stdin = child.stdin.take().unwrap();
    for message in &messages {
        writeln!(stdin, "{message}").unwrap();
    }
    stdin.flush().unwrap();
    // Read stdout line by line until every request has an answer, then close stdin.
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut stderr = child.stderr.take().unwrap();
    let (etx, erx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        let _ = etx.send(text);
    });
    let deadline = Instant::now() + TIMEOUT;
    let mut lines = Vec::new();
    while lines.len() < 6 {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(line) => lines.push(line),
            Err(_) => {
                let _ = child.kill();
                panic!("only {} answers within {TIMEOUT:?}: {lines:?}", lines.len());
            }
        }
    }
    // Closing stdin must make it exit 0 on its own.
    drop(stdin);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("betterstudio mcp didn't exit after stdin closed");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(0));
    // Nothing more after the answers: the reader ends when stdout closes.
    while let Ok(line) = rx.recv_timeout(Duration::from_secs(10)) {
        lines.push(line);
    }
    let err = erx.recv_timeout(Duration::from_secs(10)).unwrap();
    let out = lines.join("\n");
    let mut answered = Vec::new();
    for line in &lines {
        let message: Value = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("a stdout line that isn't JSON ({e}): {line:?}"));
        assert_eq!(message["jsonrpc"], "2.0", "{line}");
        assert!(
            message.get("result").is_some() || message.get("error").is_some(),
            "{line}"
        );
        answered.push(message["id"].as_u64().unwrap());
    }
    // Answers may come in any order (JSON-RPC matches them by id); each request got one.
    answered.sort_unstable();
    assert_eq!(answered, [1, 2, 3, 4, 5, 6], "{out}");
    // Logs say nothing about where the project is, or what was asked.
    let folder = arg(project.path());
    assert!(!err.contains(&folder), "{err}");
    assert!(!err.contains("Transparency"), "{err}");
    assert!(err.contains("session open (read_write)"), "{err}");
    assert_eq!(env.wait_sessions(0), 0);
    daemon.stop();
}

// ----- Stage 5.3: the tool families and their descriptions -----

#[test]
fn mcp_tools_lists_exactly_the_five_tools_with_honest_hints() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let ops = operations(&env);
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        let tools = mcp.tools().await;
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
        assert_eq!(names, FAMILY_TOOLS);
        for tool in &tools {
            let hints = tool.annotations.clone().unwrap();
            assert_eq!(hints.open_world_hint, Some(false), "{}", tool.name);
            if tool.name == "scene_change" || tool.name == "script_change" {
                assert_eq!(hints.read_only_hint, Some(false), "{}", tool.name);
                assert_eq!(hints.destructive_hint, Some(true));
                assert_eq!(hints.idempotent_hint, Some(false));
            } else {
                assert_eq!(hints.read_only_hint, Some(true), "{}", tool.name);
            }
            let description = tool.description.clone().unwrap();
            let schema = serde_json::Value::Object((*tool.input_schema).clone());
            let listed: Vec<String> =
                serde_json::from_value(schema["properties"]["operation"]["enum"].clone()).unwrap();
            // Every exposed operation of this family, and nothing else, with its facts from
            // its descriptor.
            let family: Vec<&OperationDescriptor> = ops
                .iter()
                .filter(|d| mcp_family(d) == Some(tool.name.as_ref()))
                .collect();
            if tool.name == "describe_operation" {
                let exposed: Vec<&str> = ops
                    .iter()
                    .filter(|d| mcp_family(d).is_some())
                    .map(|d| d.name.as_str())
                    .collect();
                assert_eq!(listed, exposed);
            } else {
                let mut expected: Vec<&str> = family.iter().map(|d| d.name.as_str()).collect();
                expected.dedup();
                assert_eq!(listed, expected, "{}", tool.name);
                // Decision 0009 rule 14: script_change holds sync.write_script alone, and
                // sync.check joins project with no code of its own.
                match tool.name.as_ref() {
                    "script_change" => assert_eq!(listed, ["sync.write_script"]),
                    "project" => assert!(listed.iter().any(|n| n == "sync.check"), "{listed:?}"),
                    _ => {}
                }
                let required = schema["required"].as_array().unwrap();
                assert_eq!(required, &[json!("operation")]);
                for key in ["input", "expected_revision", "dry_run", "idempotency_key"] {
                    assert!(schema["properties"].get(key).is_some(), "{key}");
                }
            }
            assert!(!family.is_empty(), "{}", tool.name);
            for d in family {
                let name_of = |v: Value| v.as_str().unwrap().to_string();
                for fact in [
                    d.name.as_str().to_string(),
                    d.description.clone(),
                    d.cost.clone(),
                    format!("side effects: {}", name_of(json!(d.side_effects))),
                    format!("duration: {}", name_of(json!(d.duration))),
                    format!("access needed: {}", name_of(json!(d.required_access))),
                    format!(
                        "needs Roblox Studio open: {}",
                        if d.needs_editor { "yes" } else { "no" }
                    ),
                ] {
                    assert!(
                        description.contains(&fact),
                        "{}'s description lacks {fact:?}:\n{description}",
                        tool.name
                    );
                }
            }
            assert!(!description.contains("daemon.shutdown"), "{description}");
        }
        // Every operation the daemon offers is either in exactly one tool or deliberately
        // left out (daemon.shutdown, and nothing else today).
        let hidden: Vec<&str> = ops
            .iter()
            .filter(|d| mcp_family(d).is_none())
            .map(|d| d.name.as_str())
            .collect();
        assert_eq!(hidden, ["daemon.shutdown"]);
        mcp.close().await;
    });
    daemon.stop();
}

/// Roadmap 1.11 (decision 0011 rules 5 and 11; 0008 rule 13): the Studio family tools list
/// `studio.read` and `studio.set_properties` at version 2 only, v1 being gone from the daemon,
/// and their descriptions, from the registry, name the new fields.
#[test]
fn mcp_tools_studio_operations_are_version_2_only_with_their_new_fields() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let ops = operations(&env);
    for name in ["studio.read", "studio.set_properties"] {
        let versions: Vec<u32> = ops
            .iter()
            .filter(|d| d.name.as_str() == name)
            .map(|d| d.version.get())
            .collect();
        assert_eq!(versions, [2], "{name}");
    }
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        let tools = mcp.tools().await;
        let description = |name: &str| {
            tools
                .iter()
                .find(|t| t.name == name)
                .and_then(|t| t.description.clone())
                .unwrap()
                .to_string()
        };
        let read = description("scene_read");
        assert!(read.contains("studio.read (version 2)"), "{read}");
        assert!(!read.contains("(version 1): Reads one instance"), "{read}");
        for fact in [
            "changed_properties",
            "since_revision",
            "since_revision_unknown",
        ] {
            assert!(read.contains(fact), "scene_read lacks {fact}: {read}");
        }
        let change = description("scene_change");
        assert!(
            change.contains("studio.set_properties (version 2)"),
            "{change}"
        );
        for fact in ["conflict_scope", "rebased_from", "per property"] {
            assert!(change.contains(fact), "scene_change lacks {fact}: {change}");
        }
        // describe_operation gives v2's input schema, with the new inputs.
        let described = mcp
            .call(
                "describe_operation",
                json!({ "operation": "studio.read", "version": 2 }),
            )
            .await;
        let schema = &structured(&described)["input_schema"];
        assert!(
            schema["properties"].get("since_revision").is_some(),
            "{schema}"
        );
        mcp.close().await;
    });
    daemon.stop();
}

#[test]
fn mcp_tools_descriptions_hold_no_text_from_studios_tools() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    // The fake serves Studio's recorded tool list; its descriptions are "Recorded description,
    // SHA-256 <hash>" (the fixtures keep hashes, not text).
    let recorded: Value = serde_json::from_str(include_str!(
        "../../../adapters/studio/tests/fixtures/tools/0.6-windows.json"
    ))
    .unwrap();
    let hashes: Vec<String> = recorded["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["description_sha256"].as_str().map(str::to_string))
        .collect();
    assert!(!hashes.is_empty());
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        // Make the daemon talk to the fake first, so its tool list has been read.
        let probe = mcp
            .call("scene_read", json!({ "operation": "studio.probe" }))
            .await;
        assert_eq!(probe.is_error, Some(false), "{probe:?}");
        let mut texts: Vec<String> = mcp
            .tools()
            .await
            .iter()
            .map(|t| serde_json::to_string(t).unwrap())
            .collect();
        texts.push(mcp.server_info().instructions.unwrap());
        for text in texts {
            assert!(!text.contains("Recorded description"), "{text}");
            for hash in &hashes {
                assert!(!text.contains(hash.as_str()), "{text}");
            }
        }
        mcp.close().await;
    });
    daemon.stop();
}

#[test]
fn mcp_tools_scene_change_from_a_read_only_server_is_permission_denied() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &["--read-only"]).await;
        let read = mcp.call("scene_read", read_args()).await;
        assert_eq!(read.is_error, Some(false), "{read:?}");
        let result = mcp.call("scene_change", set_args(0.5)).await;
        assert_eq!(result.is_error, Some(true), "{result:?}");
        let envelope = structured(&result);
        assert_eq!(envelope["status"], "failed");
        assert_eq!(envelope["errors"][0]["code"], "permission_denied");
        assert!(text(&result).contains("permission_denied"), "{result:?}");
        assert_eq!(env.fake.count("luau set_properties"), 0);
        mcp.close().await;
    });
    daemon.stop();
}

#[test]
fn mcp_tools_script_change_from_a_read_only_server_is_permission_denied() {
    let mut env = Env::new();
    let project = connected_project();
    let holder = tempfile::tempdir().unwrap();
    map_logic_script(&mut env, project.path(), holder.path());
    let daemon = Foreground::start(&env);
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &["--read-only"]).await;
        let change = json!({
            "operation": "sync.write_script",
            "input": { "path": LOGIC_SCRIPT, "content": "return 1\n" },
            "expected_revision": file_revision_of(LOGIC_SCRIPT_SOURCE.as_bytes()),
        });
        let result = mcp.call("script_change", change).await;
        assert_eq!(result.is_error, Some(true), "{result:?}");
        let envelope = structured(&result);
        assert_eq!(envelope["status"], "failed");
        assert_eq!(envelope["errors"][0]["code"], "permission_denied");
        mcp.close().await;
    });
    assert_eq!(
        std::fs::read(project.path().join(LOGIC_SCRIPT)).unwrap(),
        LOGIC_SCRIPT_SOURCE.as_bytes(),
        "nothing written"
    );
    daemon.stop();
}

// The longest script wait through both front doors is the gate suite's F6 in `reconnect.rs`.

#[test]
fn mcp_tools_results_carry_the_envelope_and_is_error_follows_failed() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        // studio_id left out: filled from studio.json, as the CLI does.
        let read = mcp.call("scene_read", read_args()).await;
        assert_eq!(read.is_error, Some(false), "{read:?}");
        let envelope = structured(&read);
        assert_eq!(envelope["status"], "succeeded");
        assert!(
            text(&read).starts_with("studio.read v2: succeeded"),
            "{read:?}"
        );
        let revision = envelope["output"]["revision"].as_str().unwrap().to_string();

        let mut write = set_args(0.5);
        write["expected_revision"] = json!(revision);
        let result = mcp.call("scene_change", write).await;
        assert_eq!(result.is_error, Some(false), "{result:?}");
        assert_eq!(structured(&result)["changes"][0]["state"], "verified");
        assert_eq!(env.fake.count("luau set_properties"), 1);

        // A failure is an error result, not a protocol error.
        let mut stale = set_args(0.25);
        stale["expected_revision"] = json!(format!("{revision}0"));
        let result = mcp.call("scene_change", stale).await;
        assert_eq!(result.is_error, Some(true), "{result:?}");
        assert_eq!(structured(&result)["errors"][0]["code"], "stale_revision");
        assert_eq!(env.fake.count("luau set_properties"), 1, "nothing sent");

        // A dry run applies nothing.
        let mut dry = set_args(0.25);
        dry["dry_run"] = json!(true);
        let result = mcp.call("scene_change", dry).await;
        assert_eq!(result.is_error, Some(false), "{result:?}");
        assert_eq!(structured(&result)["dry_run"], true);
        assert_eq!(env.fake.count("luau set_properties"), 1, "nothing sent");
        mcp.close().await;
    });
    daemon.stop();
}

/// Decision 0008 rule 8, as in the CLI: the text says to choose a Studio again when the remembered
/// one isn't there, not when the call to it broke off.
#[test]
fn mcp_tools_say_to_choose_a_studio_again_only_when_it_is_gone() {
    for (scenario, gone) in [("no_studios", true), ("normal,die_on_call=1", false)] {
        let env = Env::with_scenario(scenario);
        let daemon = Foreground::start(&env);
        let project = connected_project();
        runtime().block_on(async {
            let mcp = env.mcp(project.path(), &[]).await;
            let read = mcp.call("scene_read", read_args()).await;
            assert_eq!(read.is_error, Some(true), "{read:?}");
            assert_eq!(structured(&read)["errors"][0]["code"], "not_connected");
            let shown = |part: &rmcp::model::ContentBlock| {
                let text = part.as_text().map(|t| t.text.as_str()).unwrap_or_default();
                text.contains("betterstudio connect")
            };
            assert_eq!(read.content.iter().any(shown), gone, "{read:?}");
            mcp.close().await;
        });
        daemon.stop();
    }
}

#[test]
fn mcp_tools_a_partially_applied_change_is_not_an_error_result() {
    // Decision 0008 rule 14: isError follows `failed` only; a partial change is a result the
    // agent must read, not an error.
    let env = Env::with_scenario("write_partial");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        let read = mcp.call("scene_read", read_args()).await;
        assert_eq!(read.is_error, Some(false), "{read:?}");
        let change = json!({
            "operation": "studio.set_properties",
            "input": {
                "path": ROUND_TRIP,
                "properties": { "Anchored": false, "Reflectance": 0.25, "Transparency": 0.5 }
            }
        });
        let result = mcp.call("scene_change", change).await;
        assert_eq!(result.is_error, Some(false), "{result:?}");
        assert_eq!(
            structured(&result)["status"],
            "partially_applied",
            "{result:?}"
        );
        assert_eq!(env.fake.count("luau set_properties"), 1);
        mcp.close().await;
    });
    daemon.stop();
}

#[test]
fn mcp_tools_unknown_operation_or_tool_is_a_protocol_error_naming_the_valid_ones() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        let err = mcp
            .try_call("scene_read", set_args(0.5))
            .await
            .expect_err("studio.set_properties isn't in scene_read");
        let message = err.to_string();
        assert!(
            message.contains("studio.probe") && message.contains("studio.read"),
            "{message}"
        );
        let err = mcp
            .try_call("project", json!({ "operation": "daemon.shutdown" }))
            .await
            .expect_err("daemon.shutdown is in no family");
        assert!(err.to_string().contains("project.info"), "{err}");
        let err = mcp
            .try_call(
                "describe_operation",
                json!({ "operation": "daemon.shutdown" }),
            )
            .await
            .expect_err("daemon.shutdown isn't exposed");
        assert!(err.to_string().contains("studio.read"), "{err}");
        let err = mcp
            .try_call(
                "project",
                json!({ "operation": "project.info", "extra": 1 }),
            )
            .await
            .expect_err("unknown arguments are refused");
        assert!(err.to_string().contains("extra"), "{err}");
        let err = mcp
            .try_call("shutdown", json!({}))
            .await
            .expect_err("no such tool");
        assert!(err.to_string().contains("scene_change"), "{err}");
        assert!(env.answers(), "nothing stopped the daemon");
        mcp.close().await;
    });
    daemon.stop();
}

#[test]
fn mcp_tools_describe_operation_gives_the_same_schemas_as_daemon_operations() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let ops = operations(&env);
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        let mut described = 0;
        for d in ops.iter().filter(|d| mcp_family(d).is_some()) {
            let result = mcp
                .call(
                    "describe_operation",
                    json!({ "operation": d.name.as_str(), "version": d.version.get() }),
                )
                .await;
            assert_eq!(result.is_error, Some(false), "{result:?}");
            let got = structured(&result);
            assert_eq!(got, serde_json::to_value(d).unwrap(), "{}", d.name.as_str());
            assert_eq!(got["input_schema"], d.input_schema);
            assert_eq!(got["output_schema"], d.output_schema);
            assert!(text(&result).contains("input schema:"));
            described += 1;
        }
        let exposed = ops.iter().filter(|d| mcp_family(d).is_some()).count();
        assert_eq!(described, exposed);
        assert!(described >= 7, "{described}");
        mcp.close().await;
    });
    daemon.stop();
}

#[test]
fn mcp_tools_side_effects_of_each_exposed_operation_match_its_tool() {
    // A read-only tool holds only read-only operations; scene_change and script_change only
    // changing ones.
    let env = Env::new();
    let daemon = Foreground::start(&env);
    for d in operations(&env) {
        match mcp_family(&d) {
            Some("scene_change" | "script_change") => {
                assert_ne!(d.side_effects, SideEffects::ReadOnly)
            }
            Some(_) => assert_eq!(d.side_effects, SideEffects::ReadOnly, "{}", d.name.as_str()),
            None => {}
        }
    }
    daemon.stop();
}

// The cases where the daemon connection breaks or the daemon restarts mid-change are the gate
// suite's F1–F4 in `reconnect.rs` (decision 0010 rules 19, 20 and 23).
