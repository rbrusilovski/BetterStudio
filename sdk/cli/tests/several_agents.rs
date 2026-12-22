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

/// Rule 11: what an agent has read is kept with its session. Here the connection is cut just after
/// an edit ran: the agent still gets that edit's result, by its key, but on a new session. Another
/// agent then changes the same property. The first one's next edit, which names no revision, is
/// refused until it has read again, instead of overwriting that unseen.
#[test]
fn an_agent_whose_connection_was_replaced_reads_again_before_it_edits() {
    let mut env = Env::new();
    env.set("BETTERSTUDIO_TEST_CUT", "studio.set_properties:after");
    let daemon = Foreground::start(&env);
    let (one, two) = (connected_project(), connected_project());
    runtime().block_on(async {
        let a = env.mcp(one.path(), &[]).await;
        let b = env.mcp(two.path(), &[]).await;
        for (agent, transparency) in [(&a, 0.25), (&b, 0.75)] {
            agent.call("scene_read", read()).await;
            let result = agent.call("scene_change", set(transparency)).await;
            assert_eq!(result.is_error, Some(false), "{result:?}");
        }
        let refused = a.call("scene_change", set(0.5)).await;
        assert_eq!(refused.is_error, Some(true), "{refused:?}");
        let error = &structured(&refused)["errors"][0];
        assert_eq!(error["details"]["reason"], "no_baseline", "{refused:?}");
        assert_eq!(env.fake.count("luau set_properties"), 2, "not sent");

        // Reading anything of it will do, so that read has to say that more may have changed.
        let mut other = read();
        other["input"]["properties"] = json!(["Reflectance"]);
        let seen = a.call("scene_read", other).await;
        let output = &structured(&seen)["output"];
        assert_eq!(output["changed_since_last_read"], true, "{seen:?}");
        assert_eq!(output["since_revision_unknown"], true, "{seen:?}");
        let again = a.call("scene_change", set(0.5)).await;
        assert_eq!(again.is_error, Some(false), "{again:?}");
        a.close().await;
        b.close().await;
    });
    drop(daemon);
}
