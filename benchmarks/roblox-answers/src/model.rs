//! One call to a model. The real one runs Claude Code once, with none of its own tools, none of
//! the user's settings and an empty folder to start in, so the only thing that differs between the
//! two sides is the lookup.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How long one call may take.
const LIMIT: Duration = Duration::from_secs(600);

/// What to ask. Which side it is for is not in here.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    /// The system prompt.
    pub rules: &'static str,
    /// The message.
    pub prompt: String,
    /// The JSON Schema the reply must fit.
    pub schema: Value,
}

/// The lookup, as Claude Code reaches it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Lookup {
    /// The MCP configuration, as JSON text. It names one server.
    pub config: String,
    /// The tools the model may use, by full name (`mcp__<server>__<tool>`).
    pub tools: Vec<String>,
}

impl Lookup {
    /// Checks that the configuration names one server and the tools are that server's.
    pub fn new(config: String, tools: Vec<String>) -> Result<Self, String> {
        let parsed: Value = serde_json::from_str(&config)
            .map_err(|e| format!("the MCP configuration isn't JSON: {e}"))?;
        let servers = parsed["mcpServers"].as_object();
        let Some(name) = servers
            .filter(|s| s.len() == 1)
            .and_then(|s| s.keys().next())
        else {
            return Err("the MCP configuration must name exactly one server".to_owned());
        };
        let start = format!("mcp__{name}__");
        // A comma or space would be read as a second permission.
        let named = |t: &String| {
            t.starts_with(&start)
                && t.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        };
        if tools.is_empty() || !tools.iter().all(named) {
            return Err(format!(
                "name each lookup tool in full, starting with {start}"
            ));
        }
        Ok(Self { config, tools })
    }

    fn server_start(&self) -> &str {
        // `new` made sure of the two `__`; a tool's own name may hold more.
        let tool = &self.tools[0];
        let end = tool[5..].find("__").map_or(tool.len(), |i| i + 7);
        &tool[..end]
    }
}

/// Which model, and how hard it thinks.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The full model ID.
    pub model: String,
    /// Claude Code's `--effort`.
    pub effort: String,
}

/// A usable reply.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    /// JSON that fits the request's schema.
    pub value: Value,
    /// What Claude Code says the call cost, or would have cost outside a plan.
    pub cost_usd: f64,
    /// How often the lookup was used.
    pub lookups: u32,
}

/// A call with no usable reply. The message never holds the model's words.
#[derive(Debug, Clone, PartialEq)]
pub struct Failed {
    /// What went wrong.
    pub message: String,
    /// What it cost anyway.
    pub cost_usd: f64,
}

/// Something that answers requests.
pub trait Model: Sync {
    /// Makes one call, with nothing remembered from any other.
    fn call(
        &self,
        settings: &Settings,
        request: &Request,
        lookup: Option<&Lookup>,
    ) -> Result<Reply, Failed>;
}

/// Claude Code on this computer, signed in as whoever runs this.
#[derive(Debug, Clone)]
pub struct ClaudeCode {
    /// The program.
    pub program: PathBuf,
}

impl Model for ClaudeCode {
    fn call(
        &self,
        settings: &Settings,
        request: &Request,
        lookup: Option<&Lookup>,
    ) -> Result<Reply, Failed> {
        let output = self
            .output(settings, request, lookup)
            .map_err(|message| Failed {
                message,
                cost_usd: 0.0,
            })?;
        read_stream(&output, settings, lookup)
    }
}

impl ClaudeCode {
    fn output(
        &self,
        settings: &Settings,
        request: &Request,
        lookup: Option<&Lookup>,
    ) -> Result<String, String> {
        let folder = tempfile::tempdir().map_err(|e| format!("no temporary folder: {e}"))?;
        let empty = folder.path().join("empty");
        std::fs::create_dir(&empty).map_err(|e| format!("no temporary folder: {e}"))?;
        let mut command = Command::new(&self.program);
        command
            .args(["-p", "--output-format", "stream-json", "--verbose"])
            .args(["--model", &settings.model, "--effort", &settings.effort])
            .args(["--system-prompt", request.rules])
            .args(["--json-schema", &request.schema.to_string()])
            .args(["--tools", "", "--permission-mode", "dontAsk"])
            .args(["--setting-sources", "", "--disable-slash-commands"])
            .args(["--strict-mcp-config", "--no-session-persistence"]);
        if let Some(lookup) = lookup {
            let config = folder.path().join("lookup.json");
            std::fs::write(&config, &lookup.config)
                .map_err(|e| format!("can't write the MCP configuration: {e}"))?;
            command.arg("--mcp-config").arg(config);
            command.arg("--allowedTools").arg(lookup.tools.join(","));
        }
        let mut child = command
            .current_dir(&empty)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("can't start {}: {e}", self.program.display()))?;
        let (mut stdin, mut stdout) = match (child.stdin.take(), child.stdout.take()) {
            (Some(stdin), Some(stdout)) => (stdin, stdout),
            _ => return Err("can't talk to Claude Code".to_owned()),
        };
        let prompt = request.prompt.clone();
        std::thread::spawn(move || stdin.write_all(prompt.as_bytes()));
        let (send, receive) = mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let read = stdout.read_to_end(&mut bytes);
            // Nobody is listening once the time is up.
            let _ = send.send(read.map(|_| bytes));
        });
        let read = receive.recv_timeout(LIMIT);
        if read.is_err() {
            // It may have just ended by itself, which is fine too.
            let _ = child.kill();
        }
        child
            .wait()
            .map_err(|e| format!("Claude Code didn't end: {e}"))?;
        let bytes = read
            .map_err(|_| format!("no reply in {} minutes", LIMIT.as_secs() / 60))?
            .map_err(|e| format!("can't read Claude Code's reply: {e}"))?;
        String::from_utf8(bytes).map_err(|_| "Claude Code's reply isn't text".to_owned())
    }
}

/// Reads `--output-format stream-json`, and refuses a reply that another model gave, that had
/// other tools at hand, or that was meant to have the lookup and didn't.
pub fn read_stream(
    output: &str,
    settings: &Settings,
    lookup: Option<&Lookup>,
) -> Result<Reply, Failed> {
    let events: Vec<Value> = output
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let result = events.iter().rfind(|e| e["type"] == "result");
    let cost_usd = result
        .and_then(|r| r["total_cost_usd"].as_f64())
        .unwrap_or(0.0);
    let failed = |message: String| Failed { message, cost_usd };

    let start = events
        .iter()
        .find(|e| e["type"] == "system" && e["subtype"] == "init")
        .ok_or_else(|| failed("Claude Code didn't start a session".to_owned()))?;
    if start["model"] != settings.model.as_str() {
        return Err(failed(format!(
            "Claude Code used another model than {} (give the full model ID)",
            settings.model
        )));
    }
    let tools: Vec<&str> = start["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let known = |t: &str| {
        t == "StructuredOutput" || lookup.is_some_and(|l| t.starts_with(l.server_start()))
    };
    if !tools.iter().all(|t| known(t)) {
        return Err(failed("Claude Code had tools it shouldn't have".to_owned()));
    }
    if let Some(lookup) = lookup
        && !lookup.tools.iter().all(|t| tools.contains(&t.as_str()))
    {
        return Err(failed(
            "the lookup didn't start, or lacks a named tool".to_owned(),
        ));
    }

    let mut lookups = 0;
    for event in events.iter().filter(|e| e["type"] == "assistant") {
        if let Some(error) = event["error"].as_str() {
            return Err(failed(format!("Claude Code reports: {error}")));
        }
        if event["message"]["model"] != settings.model.as_str() {
            return Err(failed("another model gave part of the reply".to_owned()));
        }
        for block in event["message"]["content"].as_array().into_iter().flatten() {
            let used = block["type"] == "tool_use"
                && lookup.is_some_and(|l| l.tools.iter().any(|t| block["name"] == t.as_str()));
            lookups += u32::from(used);
        }
    }
    let result = result.ok_or_else(|| failed("Claude Code stopped before the end".to_owned()))?;
    if result["is_error"] != false || result["subtype"] != "success" {
        let kind = result["subtype"].as_str().unwrap_or("unknown");
        return Err(failed(format!("Claude Code ended with an error ({kind})")));
    }
    match &result["structured_output"] {
        value @ Value::Object(_) => Ok(Reply {
            value: value.clone(),
            cost_usd,
            lookups,
        }),
        _ => Err(failed("the reply isn't in the asked format".to_owned())),
    }
}
