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
        ("normal", "0.751-macos.json", 50),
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
            // The spikes' evidence, or a live run's evidence under the 1.3, 1.6 or 1.7 plan.
            let (spike, live) = (
                file.starts_with("spikes/studio-bridge/evidence/"),
                file.starts_with("roadmap/plans/phase-1-studio-adapter/evidence/")
                    || file.starts_with("roadmap/plans/phase-1-script-sync/evidence/")
                    || file.starts_with("roadmap/plans/phase-1-conflict-reconnect/evidence/"),
            );
            assert!(spike || live, "{} names no source file", path.display());
            // The spike was deleted, so its files are pinned to a commit. A live run's evidence
            // is in this repo, so it names no commit (one wouldn't survive a squash merge) and
            // the file must exist.
            if spike {
                assert!(
                    commit == "bbb6a23" || commit == "f0281a1",
                    "{} names no source commit",
                    path.display()
                );
            } else {
                assert!(
                    v["source"].get("commit").is_none(),
                    "{} pins a commit for a file in this repo",
                    path.display()
                );
                let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
                assert!(
                    repo.join(file).is_file(),
                    "{}'s source {file} doesn't exist",
                    path.display()
                );
                // A fixture gathered from several evidence files names the others in `also`.
                for also in v["source"]["also"].as_array().into_iter().flatten() {
                    let also = also.as_str().unwrap_or("");
                    assert!(
                        also.starts_with("roadmap/plans/") && repo.join(also).is_file(),
                        "{}'s source {also} doesn't exist",
                        path.display()
                    );
                }
            }
            for banned in ["5f128d87", "44af69ed", "/Users/", "/home/", "C:\\Users"] {
                assert!(!text.contains(banned), "{} holds {banned}", path.display());
            }
            seen += 1;
        }
    }
    assert_eq!(seen, 30);
}

#[tokio::test]
async fn the_write_answers_name_the_recording_that_held_them() {
    // The fake's canned template answers parse with the adapter's own parser: Studio's per-call
    // recording by default (what Studio's MCP server does, macOS run 1), the template's own when
    // `write_no_wrapper` says no per-call recording is open.
    use betterstudio_adapter_studio::luau::{
        Params, PropertyValue, Recording, Step, TemplateReply, fill, parse_reply,
    };
    let params = |property: &str| Params {
        path: "Workspace.FixtureLab.RoundTrip".into(),
        class_name: "Part".into(),
        steps: vec![Step {
            property: property.into(),
            value: PropertyValue::Number(0.5),
            baseline: None,
        }],
    };
    for (scenario, property, expected) in [
        ("write_ok", "Transparency", Recording::Studio),
        ("write_first_fails", "Transparency", Recording::Studio),
        ("write_no_wrapper", "Transparency", Recording::OwnCommitted),
        (
            "write_no_wrapper",
            "NotARealProperty",
            Recording::OwnCancelled,
        ),
    ] {
        let log = LogDir::new();
        let (client, mut child) = rmcp_client(scenario, &log).await;
        let p = params(property);
        let args = serde_json::json!({
            "studio_id": "<studio-id-1>",
            "datamodel_type": "Edit",
            "code": fill(&p).unwrap(),
        });
        let reply = client
            .call_tool(
                CallToolRequestParams::new("execute_luau")
                    .with_arguments(args.as_object().unwrap().clone()),
            )
            .await
            .unwrap();
        let text = reply.content[0].as_text().unwrap().text.clone();
        let TemplateReply::Steps { recording, .. } = parse_reply(&text, &p).unwrap() else {
            panic!("{scenario}: {text}");
        };
        assert_eq!(recording, expected, "{scenario} {property}: {text}");
        client.cancel().await.unwrap();
        let _ = child.wait().await;
    }
}

/// Roadmap 1.10: an answer held back doesn't hold up the others, and `answer_late` answers with
/// what was so when the call came, `work_late` with what is so when Studio gets to it.
#[tokio::test]
async fn late_answers_and_late_work_overlap_with_other_calls() {
    let edit = "person_edit_at=2:Workspace.Baseplate:Transparency=0.5";
    for (option, then) in [
        ("answer_late=1:inspect_instance:600", "before"),
        ("work_late=1:inspect_instance:600", "after"),
    ] {
        let log = LogDir::new();
        let (client, mut child) = rmcp_client(&format!("normal,{option},{edit}"), &log).await;
        let inspect = || {
            let arguments = serde_json::json!({
                "studio_id": "<studio-id-1>", "path": "Workspace.Baseplate"
            });
            let arguments = arguments.as_object().unwrap().clone();
            let call = CallToolRequestParams::new("inspect_instance").with_arguments(arguments);
            let peer = client.peer().clone();
            async move {
                let started = std::time::Instant::now();
                let result = serde_json::to_value(peer.call_tool(call).await.unwrap()).unwrap();
                let text = result["content"][0]["text"].as_str().unwrap();
                let v: Value = serde_json::from_str(text).unwrap();
                (v["properties"]["Transparency"].clone(), started.elapsed())
            }
        };
        let ((late, late_took), (quick, quick_took)) = tokio::join!(inspect(), inspect());
        assert!(
            late_took >= Duration::from_millis(600),
            "{option}: {late_took:?}"
        );
        assert!(
            quick_took < Duration::from_millis(500),
            "{option}: {quick_took:?}"
        );
        // The person's edit comes with the second `inspect_instance` the fake works out.
        let (late, quick) = (late.as_f64().unwrap(), quick.as_f64().unwrap());
        match then {
            "before" => assert_eq!((late, quick), (0.0, 0.5), "{option}"),
            _ => assert_eq!((late, quick), (0.5, 0.0), "{option}"),
        }
        drop(client);
        let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
    }
}
