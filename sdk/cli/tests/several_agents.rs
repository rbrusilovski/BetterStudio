//! Two agents at once as a person runs them (roadmap 1.10, decision 0014): each its own
//! `betterstudio mcp`, in its own project folder (two worktrees of one game), on one daemon and one
//! open Studio, with a CLI command as a third. The rules themselves are tested in
//! `core/tests/several_agents.rs`; this checks what the agents get to see.
//!
//! The `live_` tests do the same on a real Studio, in a fixture copy, as `core/LIVE.md` says.

#[path = "../../../core/tests/support/storm.rs"]
mod storm;
mod support;

use std::cell::Cell;
use std::time::{Duration, Instant};

use betterstudio_protocol::OperationResult;
use serde_json::{Value, json};
use storm::{Event, Seat, rampage, replay};
use support::live::Live;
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
        for part in [
            "Transparency",
            &theirs.to_string(),
            "studio.read",
            "ask the person before you replace",
        ] {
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

// ----- On a real Studio -----

fn set_all(properties: Value) -> Value {
    json!({
        "operation": "studio.set_properties",
        "input": { "path": ROUND_TRIP, "properties": properties }
    })
}

/// The one conflict report of a refused edit: it names `property`, what the agent's edit was based
/// on, and what is there now.
fn refused(envelope: &Value, property: &str, baseline: f64, live: f64) {
    let error = &envelope["errors"][0];
    assert_eq!(error["code"], "stale_revision", "{envelope:#}");
    let details = &error["details"];
    assert_eq!(details["reason"], "revision_moved", "{envelope:#}");
    assert_eq!(details["cause"], "properties_changed", "{envelope:#}");
    let changed = details["properties"].as_array().unwrap();
    assert_eq!(changed.len(), 1, "{envelope:#}");
    assert_eq!(changed[0]["property"], property, "{envelope:#}");
    assert!(near(&changed[0]["baseline"], baseline), "{envelope:#}");
    assert!(near(&changed[0]["live"], live), "{envelope:#}");
}

/// Studio keeps these properties as 32-bit numbers, so 0.4 reads as 0.4000000059604645.
fn near(value: &Value, wanted: f64) -> bool {
    value.as_f64().is_some_and(|v| (v - wanted).abs() < 1e-6)
}

fn warns_of(envelope: &Value, property: &str) -> bool {
    let warnings = envelope["warnings"].as_array().unwrap();
    let mut messages = warnings.iter().filter_map(|w| w["message"].as_str());
    messages.any(|m| m.contains(property))
}

/// `core/LIVE.md`, 1.10, parts 1 and 2: edits sent at the same moment take turns, and an edit stops
/// at a property that another agent changed, whether or not it names a revision.
#[test]
#[ignore = "needs live Studio"]
fn live_edits_take_turns_and_none_is_overwritten_unheard() {
    let env = Env::live();
    let live = Live::start(&env);
    let (one, two) = (live.project(), live.project());
    let (one, two) = (one.path(), two.path());
    let at_once = |a: Value, b: Value, revision: &str| {
        std::thread::scope(|s| {
            let a = s.spawn(|| live.set(one, a, Some(revision)));
            let b = live.set(two, b, Some(revision));
            (a.join().unwrap(), b)
        })
    };

    // One property, from one revision: one edit lands, and the other is told both values.
    let start = live.reset(one);
    let revision = start["revision"].as_str().unwrap();
    let (a, b) = at_once(
        json!({ "Transparency": 0.25 }),
        json!({ "Transparency": 0.75 }),
        revision,
    );
    let (lost, there) = match (a.code, b.code) {
        (0, 6) => (b, 0.25),
        (6, 0) => (a, 0.75),
        _ => panic!("one lands and one is refused: {a:?} {b:?}"),
    };
    refused(&lost.json(), "Transparency", 0.0, there);
    let seen = live.read(one);
    assert!(near(&seen["properties"]["Transparency"], there), "{seen}");
    println!("edits of one property at once: {there} landed, the other was refused");

    // Two properties: both land, and the later one is told what the earlier one changed.
    let revision = seen["revision"].as_str().unwrap();
    let (a, b) = at_once(
        json!({ "Transparency": 0.5 }),
        json!({ "Reflectance": 0.5 }),
        revision,
    );
    assert_eq!((a.code, b.code), (0, 0), "{a:?} {b:?}");
    let (a, b) = (a.json(), b.json());
    let told = match a["output"]["rebased_from"].is_string() {
        true => (&a, "Reflectance"),
        false => (&b, "Transparency"),
    };
    assert_eq!(told.0["output"]["rebased_from"], *revision, "{a:#} {b:#}");
    assert!(warns_of(told.0, told.1), "{a:#} {b:#}");
    let seen = live.read(one);
    for property in ["Transparency", "Reflectance"] {
        assert!(near(&seen["properties"][property], 0.5), "{seen}");
    }
    println!("edits of two properties at once: both landed, the later one was told");

    // Two MCP agents that never name a revision.
    runtime().block_on(async {
        let a = env.mcp(one, &[]).await;
        let b = env.mcp(two, &[]).await;
        for agent in [&a, &b] {
            agent.call("scene_read", read()).await;
        }
        let edit = |property: &str, value: f64| set_all(json!({ property: value }));
        let first = a.call("scene_change", edit("Transparency", 0.2)).await;
        assert_eq!(first.is_error, Some(false), "{first:?}");
        let second = b.call("scene_change", edit("Reflectance", 0.4)).await;
        assert_eq!(second.is_error, Some(false), "{second:?}");
        assert!(warns_of(&structured(&second), "Transparency"), "{second:?}");
        let third = a.call("scene_change", edit("Reflectance", 0.6)).await;
        assert_eq!(third.is_error, Some(true), "{third:?}");
        refused(&structured(&third), "Reflectance", 0.5, 0.4);
        a.close().await;
        b.close().await;
    });
    let seen = live.read(one);
    assert!(near(&seen["properties"]["Reflectance"], 0.4), "{seen}");
    println!("two agents that named no revision: the one that hadn't heard was stopped");
    live.reset(one);
}

/// Two agents that read one script and write it at the same moment, each with its own change: one
/// lands, through the real sync tool, and the other is told that the file changed.
#[test]
#[ignore = "needs live Studio"]
fn live_script_writes_take_turns() {
    let env = Env::live();
    let live = Live::start(&env);
    let synced = live.synced();
    runtime().block_on(async {
        let a = env.mcp(&synced.folder, &[]).await;
        let b = env.mcp(&synced.folder, &[]).await;
        let write = async |agent: &McpClient, line: &str| {
            let read = json!({
                "operation": "sync.read_script", "input": { "path": LOGIC_SCRIPT }
            });
            let read = structured(&agent.call("project", read).await);
            let content = format!(
                "{}{line}\n",
                read["output"]["file"]["text"].as_str().unwrap()
            );
            let revision = read["output"]["file"]["revision"].as_str().unwrap();
            let input = json!({ "path": LOGIC_SCRIPT, "content": content });
            let write = json!({
                "operation": "sync.write_script", "input": input, "expected_revision": revision
            });
            structured(&agent.call("script_change", write).await)
        };
        let (one, two) = tokio::join!(write(&a, "-- agent one"), write(&b, "-- agent two"));
        let (landed, line, lost) = match one["status"] == "succeeded" {
            true => (one, "-- agent one", two),
            false => (two, "-- agent two", one),
        };
        assert_eq!(landed["output"]["state"], "integrated", "{landed:#}");
        let error = &lost["errors"][0];
        assert_eq!(error["code"], "stale_revision", "{lost:#}");
        assert_eq!(error["details"]["reason"], "file_changed", "{lost:#}");
        assert_eq!(synced.text(), format!("{}{line}\n", synced.own));
        println!("two writes of one script at once: one landed, the other was refused");
        a.close().await;
        b.close().await;
    });
}

/// `core/LIVE.md`, 1.10, part 3, with more going on: while one agent runs the place's tests, a
/// second reads without a pause, a third edits, and a fourth keeps asking which Studios are open,
/// which no game answers. Then two agents run the tests at the same moment.
#[test]
#[ignore = "needs live Studio"]
fn live_a_test_run_has_studio_to_itself() {
    let env = Env::live();
    let live = Live::start(&env);
    let project = live.project();
    let folder = project.path();
    live.reset(folder);
    let tests = json!({ "operation": "studio.run_tests" });
    runtime().block_on(async {
        let tester = env.mcp(folder, &[]).await;
        let reader = env.mcp(folder, &[]).await;
        let editor = env.mcp(folder, &[]).await;
        let watcher = env.mcp(folder, &[]).await;
        editor.call("scene_read", read()).await;
        let start = Instant::now();
        let running = Cell::new(true);
        // When each was asked and answered, and what the Studio was doing.
        let watch = async {
            let mut seen = Vec::new();
            while running.get() {
                let asked = start.elapsed();
                let probe = json!({ "operation": "studio.probe" });
                let probe = structured(&watcher.call("scene_read", probe).await);
                let studios = probe["output"]["instances"]["value"].as_array().unwrap();
                let studio = studios.iter().find(|s| s["studio_id"] == live.studio_id);
                let mode = studio.unwrap()["mode"].as_str().map(str::to_string);
                seen.push((asked, start.elapsed(), mode));
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            seen
        };
        let reads = async {
            let mut answered = Vec::new();
            while running.get() {
                let result = reader.call("scene_read", read()).await;
                assert_eq!(result.is_error, Some(false), "{result:?}");
                answered.push(start.elapsed());
            }
            answered
        };
        let edit = async {
            tokio::time::sleep(Duration::from_millis(1000)).await;
            let asked = start.elapsed();
            let result = editor.call("scene_change", set(0.25)).await;
            (asked, start.elapsed(), result)
        };
        let run = async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let result = tester.call("test_run", tests.clone()).await;
            // Whoever waited gets its answer now.
            tokio::time::sleep(Duration::from_millis(700)).await;
            running.set(false);
            result
        };
        let (watched, reads, (sent, landed, edited), ran) = tokio::join!(watch, reads, edit, run);
        passes(&structured(&ran));
        assert_eq!(edited.is_error, Some(false), "{edited:?}");

        // Studio was in the playtest at least from the first look that found it there to the last.
        let playing: Vec<_> = watched
            .iter()
            .filter(|(.., mode)| mode.as_deref() != Some("Edit"))
            .collect();
        let first = playing.first().expect("nobody saw the playtest").1;
        let last = playing.last().unwrap().0;
        println!(
            "the playtest was seen from {first:?} to {last:?}, in {} looks",
            playing.len()
        );
        assert!(last > first, "{watched:?}");
        let during = |at: &Duration| *at > first && *at < last;
        assert!(
            !reads.iter().any(during),
            "a read was answered in it: {reads:?}"
        );
        println!("{} reads, none answered in it", reads.len());
        println!("the edit sent at {sent:?} landed at {landed:?}");
        assert!(sent < last && landed > last, "the edit didn't wait for it");
        assert!(warns_of(&structured(&edited), "turn"), "{edited:?}");

        // Two runs at once go one after the other.
        let (a, b) = tokio::join!(
            tester.call("test_run", tests.clone()),
            editor.call("test_run", tests.clone())
        );
        let (a, b) = (structured(&a), structured(&b));
        passes(&a);
        passes(&b);
        assert!(warns_of(&a, "turn") != warns_of(&b, "turn"), "{a:#} {b:#}");
        println!("two test runs at once: both passed, one waited for the other");
        for agent in [tester, reader, editor, watcher] {
            agent.close().await;
        }
    });
    live.reset(folder);
}

/// The place's five tests ran and passed, and the playtest is over.
fn passes(envelope: &Value) {
    let output = &envelope["output"];
    assert_eq!(output["outcome"], "pass", "{envelope:#}");
    assert_eq!(output["passed"], 5, "{envelope:#}");
    assert_eq!(output["playtest"], "stopped", "{envelope:#}");
}

/// An agent in the storm: its own `betterstudio mcp`, driven from its own thread.
struct McpSeat {
    runtime: tokio::runtime::Runtime,
    mcp: McpClient,
}

impl McpSeat {
    fn ask(&self, tool: &str, arguments: Value) -> Value {
        // An edit may wait for a test run and for the other agents' edits.
        let answer = self.mcp.try_call_within(LONG_TIMEOUT, tool, arguments);
        structured(&self.runtime.block_on(answer).unwrap())
    }
}

impl Seat for McpSeat {
    fn look(&self) -> Value {
        let seen = self.ask("scene_read", read());
        assert_eq!(seen["status"], "succeeded", "{seen:#}");
        seen["output"].clone()
    }

    fn edit(&self, properties: Value) -> OperationResult {
        let result = self.ask("scene_change", set_all(properties));
        OperationResult::from_json(&result.to_string()).unwrap()
    }
}

/// The storm of `core/tests/several_agents.rs` on a real Studio, through the front door: four MCP
/// agents read and edit one part at random, never naming a revision, while a fifth runs the place's
/// tests. Then every edit is replayed. `BETTERSTUDIO_STORM_SEED` picks another storm.
#[test]
#[ignore = "needs live Studio"]
fn live_a_storm_of_agents_loses_no_edit_and_overwrites_nothing_unheard() {
    const AGENTS: usize = 4;
    const STEPS: usize = 20;
    const RUNS: usize = 2;
    let seed = std::env::var("BETTERSTUDIO_STORM_SEED").map_or(1, |s| s.parse().unwrap());
    let env = Env::live();
    let live = Live::start(&env);
    let project = live.project();
    let folder = project.path();
    let before = live.reset(folder);
    let seat = || {
        let runtime = runtime();
        let mcp = runtime.block_on(env.mcp(folder, &[]));
        McpSeat { runtime, mcp }
    };
    let start = Instant::now();
    let done: Vec<(Vec<Event>, usize)> = std::thread::scope(|s| {
        let agents = (0..AGENTS).map(|n| {
            let seat = &seat;
            s.spawn(move || {
                let seed = seed * 0x9E37_79B9 + n as u64 + 1;
                rampage(&seat(), STEPS, seed, 1 + n * STEPS)
            })
        });
        let agents: Vec<_> = agents.collect();
        let tester = seat();
        for _ in 0..RUNS {
            passes(&tester.ask("test_run", json!({ "operation": "studio.run_tests" })));
        }
        agents.into_iter().map(|a| a.join().unwrap()).collect()
    });
    let took = start.elapsed();
    let refused: usize = done.iter().map(|(_, refused)| refused).sum();
    let events: Vec<Event> = done.into_iter().flat_map(|(events, _)| events).collect();
    let storm = format!("seed {seed}");
    let landed = replay(&before, &live.read(folder), &events, &storm);
    println!("{storm}: {landed} edits landed, {refused} refused, {RUNS} test runs, in {took:?}");
    assert!(refused > 0, "no two agents met, so this proved nothing");
    live.reset(folder);
}
