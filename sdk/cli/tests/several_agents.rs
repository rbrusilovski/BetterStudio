//! Two agents at once as a person runs them (roadmap 1.10, decision 0014): each its own
//! `betterstudio mcp`, in its own project folder (two worktrees of one game), on one daemon and one
//! open Studio, with a CLI command as a third. The rules themselves are tested in
//! `core/tests/several_agents.rs`; this checks what the agents get to see.

mod support;

use serde_json::{Value, json};
use support::*;

fn set(transparency: f64) -> Value {
    json!({
        "operation": "studio.set_properties",
        "input": { "path": ROUND_TRIP, "properties": { "Transparency": transparency } }
    })
}

fn read() -> Value {
    json!({ "operation": "studio.read", "input": { "path": ROUND_TRIP } })
}

#[test]
fn two_agents_that_set_one_property_at_once_hear_of_each_other() {
    let mut env = Env::new();
    let scenario = "normal,answer_late=1:execute_luau:500";
    env.set("BETTERSTUDIO_FAKE_SCENARIO", scenario);
    let daemon = Foreground::start(&env);
    let (one, two) = (connected_project(), connected_project());
    runtime().block_on(async {
        let a = env.mcp(one.path(), &[]).await;
        let b = env.mcp(two.path(), &[]).await;
        for agent in [&a, &b] {
            let seen = agent.call("scene_read", read()).await;
            assert_eq!(seen.is_error, Some(false), "{seen:?}");
        }

        // Neither names a revision. One edit lands; the other's agent is told, in the text it
        // shows its model, what it last saw, what is there now, and what to read.
        let (ra, rb) = tokio::join!(
            a.call("scene_change", set(0.25)),
            b.call("scene_change", set(0.75))
        );
        let (landed, refused, agent, theirs) = match (ra.is_error, rb.is_error) {
            (Some(false), Some(true)) => (ra, rb, &b, 0.25),
            (Some(true), Some(false)) => (rb, ra, &a, 0.75),
            _ => panic!("one lands and one is refused: {ra:?} {rb:?}"),
        };
        assert_eq!(structured(&landed)["status"], "succeeded", "{landed:?}");
        let error = &structured(&refused)["errors"][0];
        assert_eq!(error["code"], "stale_revision", "{refused:?}");
        assert_eq!(error["details"]["cause"], "properties_changed");
        assert_eq!(error["details"]["properties"][0]["live"], json!(theirs));
        let shown = text(&refused);
        for part in ["Transparency", &theirs.to_string(), "studio.read"] {
            assert!(shown.contains(part), "{part} isn't in: {shown}");
        }
        assert_eq!(env.fake.count("luau set_properties"), 1, "sent once");

        // Told, it reads and goes on. Its read says what the other agent changed.
        let seen = agent.call("scene_read", read()).await;
        let output = &structured(&seen)["output"];
        assert_eq!(output["changed_since_last_read"], true, "{seen:?}");
        assert_eq!(output["changed_properties"][0]["property"], "Transparency");
        let again = agent.call("scene_change", set(0.5)).await;
        assert_eq!(again.is_error, Some(false), "{again:?}");

        // A CLI command is a session of its own, so it knows nothing: it is checked from the moment
        // it arrives, and an agent that names the revision it read is still protected.
        let revision = output["revision"].as_str().unwrap();
        let input = set(1.0)["input"].to_string();
        let folder = arg(one.path());
        let mut args = vec!["op", "run", "studio.set_properties", "--write", "--json"];
        args.extend(["--input", &input, "--project", &folder]);
        args.extend(["--expected-revision", revision]);
        let run = env.cli(&args);
        assert_eq!(run.code, 6, "{run:?}");
        assert_eq!(run.json()["errors"][0]["code"], "stale_revision");
        a.close().await;
        b.close().await;
    });
    drop(daemon);
}
