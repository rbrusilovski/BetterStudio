//! Self-tests of the fake Studio MCP server and the recorded replies it replays (phase 2.2).

use std::process::Stdio;
use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use serde_json::Value;

use crate::support::{LogDir, fake_args, fake_bin, fixtures};

/// Starts the fake directly (not through the adapter) and talks to it with rmcp's client.
async fn rmcp_client(
    scenario: &str,
    log: &LogDir,
) -> (
    rmcp::service::RunningService<rmcp::RoleClient, ()>,
    tokio::process::Child,
) {
    let mut child = tokio::process::Command::new(fake_bin())
        .args(fake_args(scenario, log))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("start the fake");
    let io = (child.stdout.take().unwrap(), child.stdin.take().unwrap());
    let client = tokio::time::timeout(Duration::from_secs(10), ().serve(io))
        .await
        .expect("initialize in time")
        .expect("initialize");
    (client, child)
}

fn tool_names(file: &str) -> Vec<String> {
    let text = std::fs::read_to_string(fixtures().join("tools").join(file)).unwrap();
    let v: Value = serde_json::from_str(&text).unwrap();
    let mut names: Vec<String> = v["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn serves_the_recorded_tool_lists() {
    for (scenario, file, count) in [
        ("first_launch", "0.2-macos-first-launch.json", 44),
        ("normal", "0.6-windows.json", 47),
    ] {
        let log = LogDir::new();
        let (client, mut child) = rmcp_client(scenario, &log).await;
        let info = client
            .peer_info()
            .and_then(|i| i.server_info.clone())
            .expect("server info");
        assert_eq!(info.name, "RobloxStudio");
        assert_eq!(info.version, "1.0.0");
        let mut names: Vec<String> = client
            .list_all_tools()
            .await
            .unwrap()
            .iter()
            .map(|t| t.name.to_string())
            .collect();
        names.sort();
        assert_eq!(names.len(), count);
        assert_eq!(names, tool_names(file));
        let listed = client
            .call_tool(CallToolRequestParams::new("list_roblox_studios"))
            .await
            .unwrap();
        assert_eq!(listed.is_error, Some(false));
        client.cancel().await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), child.wait())
            .await
            .expect("the fake exits when its stdin closes")
            .unwrap();
        assert_eq!(log.count("initialize"), 1);
        assert_eq!(log.count("tools/call list_roblox_studios"), 1);
    }
}

#[test]
fn every_fixture_parses_and_names_its_source() {
    let mut seen = 0;
    for dir in ["tools", "replies"] {
        for entry in std::fs::read_dir(fixtures().join(dir)).unwrap() {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let v: Value = serde_json::from_str(&text)
                .unwrap_or_else(|e| panic!("{} doesn't parse: {e}", path.display()));
            let file = v["source"]["file"].as_str().unwrap_or("");
            let commit = v["source"]["commit"].as_str().unwrap_or("");
            assert!(
                file.starts_with("spikes/studio-bridge/evidence/"),
                "{} names no source file",
                path.display()
            );
            assert!(
                commit == "bbb6a23" || commit == "f0281a1",
                "{} names no source commit",
                path.display()
            );
            for banned in ["5f128d87", "44af69ed", "/Users/", "/home/", "C:\\Users"] {
                assert!(
                    !text.contains(banned),
                    "{} holds {banned}",
                    path.display()
                );
            }
            seen += 1;
        }
    }
    assert_eq!(seen, 20);
}
