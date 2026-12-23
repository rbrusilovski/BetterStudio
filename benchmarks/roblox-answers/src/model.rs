//! One call to a model. The real one runs Claude Code once, with none of its own tools, none of
//! the user's settings, a clean environment and an empty folder to start in, so the only thing that
//! differs between the two sides is the lookup.

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use betterstudio_toolkit::process::{self, Ended};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How long one call may take.
const LIMIT: Duration = Duration::from_secs(600);

/// The most one call may cost, in dollars. Claude Code is told to stop there, and a call whose cost
/// can't be learned counts as this much.
pub const CALL_USD: f64 = 1.0;

/// More output than this isn't an answer.
const OUTPUT: usize = 32 * 1024 * 1024;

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
    /// What Claude Code says the call cost, or would have cost outside a plan. `None` when it
    /// didn't say.
    pub cost_usd: Option<f64>,
    /// How often the lookup was used.
    pub lookups: u32,
}

/// A call with no usable reply. The message never holds the model's words.
#[derive(Debug, Clone, PartialEq)]
pub struct Failed {
    /// What went wrong.
    pub message: String,
    /// What it cost anyway. `None` when that can't be learned.
    pub cost_usd: Option<f64>,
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

/// Claude Code on this computer, on the plan of whoever is signed in.
///
/// It gets a clean environment ([`process::run`]), so no variable set on this computer can bring in
/// an API key, another provider, or another effort than the recorded one.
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
        let output = self.output(settings, request, lookup)?;
        read_stream(&output, settings, lookup)
    }
}

impl ClaudeCode {
    /// Refuses unless Claude Code is signed in to a Claude plan. Asks no model.
    pub fn check_plan(&self) -> Result<(), String> {
        let mut command = Command::new(self.program()?);
        command.args(["auth", "status", "--json"]);
        let ended = process::run(command, limits(Duration::from_secs(60)))
            .map_err(|e| format!("can't start {}: {e}", self.program.display()))?;
        let status: Value = serde_json::from_slice(&ended.stdout)
            .map_err(|_| "`claude auth status` gave no answer; is Claude Code up to date?")?;
        if status["loggedIn"] == true
            && status["authMethod"] == "claude.ai"
            && status["apiProvider"] == "firstParty"
        {
            return Ok(());
        }
        // The two are fixed words of Claude Code's, never a name or a key.
        Err(format!(
            "Claude Code isn't signed in to a Claude plan (sign-in: {}, provider: {}). Runs are only \
             paid from the plan. Sign in with `claude auth login`",
            status["authMethod"], status["apiProvider"]
        ))
    }

    /// Calls start in another folder, so a path to the program must not depend on this one.
    fn program(&self) -> Result<PathBuf, String> {
        if self.program.components().count() < 2 {
            return Ok(self.program.clone());
        }
        std::path::absolute(&self.program).map_err(|e| format!("can't find Claude Code: {e}"))
    }

    fn output(
        &self,
        settings: &Settings,
        request: &Request,
        lookup: Option<&Lookup>,
    ) -> Result<String, Failed> {
        let unasked = |message: String| Failed {
            message,
            cost_usd: Some(0.0),
        };
        let no_folder = |e| unasked(format!("no temporary folder: {e}"));
        let folder = tempfile::tempdir().map_err(no_folder)?;
        let empty = folder.path().join("empty");
        std::fs::create_dir(&empty).map_err(no_folder)?;
        let mut command = Command::new(self.program().map_err(unasked)?);
        command
            .args(["-p", "--output-format", "stream-json", "--verbose"])
            .args(["--model", &settings.model, "--effort", &settings.effort])
            .args(["--max-budget-usd", &CALL_USD.to_string()])
            .args(["--system-prompt", request.rules])
            .args(["--json-schema", &request.schema.to_string()])
            .args(["--tools", "", "--permission-mode", "dontAsk"])
            .args(["--setting-sources", "", "--disable-slash-commands"])
            .args(["--strict-mcp-config", "--no-session-persistence"]);
        if let Some(lookup) = lookup {
            let config = folder.path().join("lookup.json");
            std::fs::write(&config, &lookup.config)
                .map_err(|e| unasked(format!("can't write the MCP configuration: {e}")))?;
            command.arg("--mcp-config").arg(config);
            command.arg("--allowedTools").arg(lookup.tools.join(","));
        }
        command.args(["--", &request.prompt]).current_dir(&empty);
        let finished = process::run(command, limits(LIMIT))
            .map_err(|e| unasked(format!("can't start {}: {e}", self.program.display())))?;
        let lost = |message: String| Failed {
            message,
            cost_usd: None,
        };
        match finished.ended {
            // How it ended is in what it wrote.
            Ended::Exited(_) => String::from_utf8(finished.stdout)
                .map_err(|_| lost("Claude Code's reply isn't text".to_owned())),
            Ended::TimedOut => Err(lost(format!(
                "no reply in {} minutes",
                LIMIT.as_secs() / 60
            ))),
            Ended::TooMuchOutput => Err(lost("Claude Code wrote far too much".to_owned())),
            Ended::Lost => Err(lost("Claude Code's reply was lost".to_owned())),
        }
    }
}

fn limits(time: Duration) -> process::Limits {
    process::Limits {
        ends: Instant::now() + time,
        stdout_bytes: OUTPUT,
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
        .filter(|cost| cost.is_finite() && *cost >= 0.0);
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
    if start["apiKeySource"] != "none" {
        return Err(failed(
            "Claude Code used an API key, not the plan".to_owned(),
        ));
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
