//! A stand-in for the `claude` program, for tests of the command line. It gets no variables from
//! the test, as the real one doesn't, so it reads how to behave from `mode.txt` beside itself, and
//! writes the variables it was given to `env.txt` there.

use std::io::Write;
use std::path::PathBuf;

use serde_json::{Value, json};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let beside: PathBuf = std::env::current_exe().unwrap().parent().unwrap().into();
    let mode = std::fs::read_to_string(beside.join("mode.txt")).unwrap_or_default();
    if args == ["--version"] {
        let version = if mode == "old" { "2.1.99" } else { "2.1.357" };
        println!("{version} (Claude Code)");
        return;
    }
    let given: Vec<_> = std::env::vars().map(|(k, v)| format!("{k}={v}")).collect();
    std::fs::write(beside.join("env.txt"), given.join("\n")).unwrap();

    if args[..2] == ["auth", "status"] {
        let mut status =
            json!({"loggedIn": true, "authMethod": "claude.ai", "apiProvider": "firstParty"});
        match mode.as_str() {
            "api key" => status["authMethod"] = json!("api_key"),
            "signed out" => status["loggedIn"] = json!(false),
            "other provider" => status["apiProvider"] = json!("bedrock"),
            _ => {}
        }
        println!("{status}");
        return;
    }
    let after = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .map(|i| args[i + 1].clone())
    };
    assert_eq!(after("--max-budget-usd").as_deref(), Some("1"));
    assert!(
        std::fs::read_dir(".").unwrap().next().is_none(),
        "it starts in an empty folder"
    );
    // Each call leaves a line, so a test can see how many there were.
    let calls = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(beside.join("calls"));
    writeln!(calls.unwrap(), "call").unwrap();
    let first = std::fs::read_to_string(beside.join("calls"))
        .unwrap()
        .lines()
        .count()
        == 1;
    if mode == "slow" || (mode == "slow after one" && !first) {
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
    let model = after("--model").unwrap();
    let mut tools = vec!["StructuredOutput".to_owned()];
    tools.extend(after("--allowedTools"));

    let prompt = after("--").unwrap();
    // A marker's request is JSON. This marker says every needed claim is made, and no false one.
    let reply = match serde_json::from_str::<Value>(&prompt) {
        Ok(asked) => {
            let claims = asked["claims"].as_array().unwrap();
            let marks: Vec<_> = claims
                .iter()
                .map(|c| {
                    let says = !c["claim"].as_str().unwrap().starts_with("This can be used");
                    let quote = if says { &asked["answer"] } else { &json!("") };
                    json!({"claim": c["number"], "says": says, "quote": quote})
                })
                .collect();
            json!({ "marks": marks })
        }
        Err(_) => json!({"status": "answered", "answer": "PRIVATE words",
            "sources": ["https://create.roblox.com/docs/studio/mcp"]}),
    };
    println!(
        "{}",
        json!({"type": "system", "subtype": "init", "model": model, "tools": tools,
        "apiKeySource": "none"})
    );
    let reply_event =
        |event: Value| println!("{}", json!({"type": "stream_event", "event": event}));
    // "ends", how it ends, and the cost it reports.
    if let Some((how, cost)) = mode.strip_prefix("ends ").and_then(|m| m.rsplit_once(' ')) {
        let mut result = json!({"type": "result", "subtype": "success", "is_error": false,
            "total_cost_usd": cost.parse::<f64>().unwrap(), "structured_output": reply});
        let mut said = ends(how, &mut result).into_bytes();
        if how == "not text" {
            said.extend(b"\xff\n");
        }
        // All at once, so that it is there even if the program stops this one right away.
        std::io::stdout().write_all(&said).unwrap();
        if how == "stopped" {
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
        return;
    }
    println!(
        "{}",
        json!({"type": "system", "subtype": "status", "status": "requesting"})
    );
    reply_event(json!({"type": "message_start"}));
    if mode == "cut" {
        // The reply breaks off. The real one would ask for another.
        reply_event(json!({"type": "message_stop"}));
        std::thread::sleep(std::time::Duration::from_secs(5));
        std::fs::write(beside.join("went on"), "").unwrap();
        return;
    }
    reply_event(json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}));
    reply_event(json!({"type": "message_stop"}));
    println!(
        "{}",
        json!({"type": "assistant", "message": {"model": model,
        "content": [{"type": "tool_use", "name": tools.last()}]}})
    );
    if mode != "no end" {
        println!(
            "{}",
            json!({"type": "result", "subtype": "success", "is_error": false,
            "total_cost_usd": if mode == "costly" { 4.0 } else { 0.01 }, "structured_output": reply})
        );
    }
}

fn asks() -> Value {
    json!({"type": "system", "subtype": "status", "status": "requesting"})
}

fn part(event: Value) -> Value {
    json!({"type": "stream_event", "event": event})
}

fn whole_reply() -> [Value; 4] {
    [
        asks(),
        part(json!({"type": "message_start"})),
        part(json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}})),
        part(json!({"type": "message_stop"})),
    ]
}

/// What a call that ends in this way writes, with its result changed to fit.
fn ends(how: &str, result: &mut Value) -> String {
    let mut events = Vec::new();
    if !["no reply", "turned away", "timed out"].contains(&how) {
        events.extend(whole_reply());
    }
    match how {
        "well" | "late reply" | "no reply" | "not text" => {}
        "at its limit" => {
            result["subtype"] = json!("error_max_budget_usd");
            result["is_error"] = json!(true);
        }
        "wrong format" => {
            result["subtype"] = json!("error_max_structured_output_retries");
            result["is_error"] = json!(true);
        }
        "error" => result["is_error"] = json!(true),
        "service error" => result["terminal_reason"] = json!("api_error"),
        "own error" => result["subtype"] = json!("error_during_execution"),
        "still asking" => events.push(asks()),
        "broke off" | "stopped" | "never ended" => {
            events.extend([asks(), part(json!({"type": "message_start"}))]);
            if how != "never ended" {
                events.push(part(json!({"type": "message_stop"})));
            }
        }
        "turned away" | "timed out" => {
            events.push(asks());
            result["is_error"] = json!(true);
            result["api_error_status"] = json!(if how == "timed out" { 504 } else { 529 });
        }
        _ => panic!("no such end: {how}"),
    }
    events.push(result.clone());
    if how == "late reply" {
        events.extend(whole_reply());
    }
    events.iter().map(|event| format!("{event}\n")).collect()
}
