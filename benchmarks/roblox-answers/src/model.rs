//! One call to a model. The real one runs Claude Code once, with none of its own tools, none of
//! the user's settings, a clean environment and an empty folder to start in, so the only thing that
//! differs between the two sides is the lookup.

use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use betterstudio_toolkit::process::{self, Ended, Stop};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How long one call may take.
const LIMIT: Duration = Duration::from_secs(600);

/// What Claude Code is told to stop a call at, in dollars. It looks only after each reply of the
/// model, so a call can cost this and one more reply. [`most_usd`] adds that.
const STOP_USD: f64 = 1.0;

/// The most tokens the model may write in one reply, thinking included.
const REPLY_TOKENS: u32 = 32_000;

/// The most tokens the model can read for one reply: its whole context.
const CONTEXT_TOKENS: f64 = 1_000_000.0;

/// Far more than Claude Code and the API add to a call without the lookup: a whole first request was
/// about 2,400 bytes when measured. Text never has more tokens than bytes.
const ADDED_TOKENS: f64 = 20_000.0;

/// What a model costs, in dollars for each token.
struct Price {
    model: &'static str,
    /// Reading it for the first time and keeping it for five minutes, which costs more than only
    /// reading it.
    read: f64,
    write: f64,
}

/// List prices, 2026-12. Without its price, what a call can cost can't be known.
const PRICES: [Price; 2] = [
    Price {
        model: "claude-opus-5-6",
        read: 5.0e-6,
        write: 20.0e-6,
    },
    Price {
        model: "claude-sonnet-5-6",
        read: 2.5e-6,
        write: 10.0e-6,
    },
];

/// The most any call can cost: with the lookup, on the dearest model.
pub const MOST_CALL_USD: f64 =
    STOP_USD + CONTEXT_TOKENS * PRICES[0].read + 2.0 * REPLY_TOKENS as f64 * PRICES[0].write;

/// The most one call can cost, in dollars.
///
/// Claude Code stops once it has counted [`STOP_USD`], so before its last reply it counted less.
/// That reply can write [`REPLY_TOKENS`]. With the lookup it can read a full context, because
/// nothing else limits what a lookup returns. Without it, there is only the request, what Claude
/// Code adds, and what the model wrote before.
///
/// One thing Claude Code doesn't count: what a reply wrote before it broke off. It then asks for
/// another one, any number of times. So this program ends it at the first broken reply ([`Replies`]),
/// long before a next one can break too, and one whole reply is added here for the broken one.
pub fn most_usd(model: &str, request: &Request, lookup: bool) -> Result<f64, String> {
    let price = PRICES.iter().find(|p| p.model == model).ok_or_else(|| {
        let known: Vec<_> = PRICES.iter().map(|p| p.model).collect();
        format!(
            "what a call to {model} can cost isn't known, so the money limit can't be held; use {}",
            known.join(" or ")
        )
    })?;
    let asked = request.rules.len() + request.prompt.len() + request.schema.to_string().len();
    let read = if lookup {
        CONTEXT_TOKENS
    } else {
        let written = STOP_USD / price.write + f64::from(REPLY_TOKENS);
        (ADDED_TOKENS + asked as f64 + written).min(CONTEXT_TOKENS)
    };
    Ok(STOP_USD + read * price.read + 2.0 * f64::from(REPLY_TOKENS) * price.write)
}

/// The first Claude Code whose behavior [`most_usd`] was tested with.
const OLDEST: [u32; 3] = [2, 1, 357];

/// What keeps a call within [`most_usd`]: short replies, no second try or other model that Claude
/// Code's own count could miss, and no dearer, longer cache.
const HOLDS: [(&str, &str); 6] = [
    ("CLAUDE_CODE_MAX_RETRIES", "0"),
    ("CLAUDE_CODE_DISABLE_NONSTREAMING_FALLBACK", "1"),
    ("CLAUDE_CODE_NO_MODEL_FALLBACK", "1"),
    ("CLAUDE_CODE_DISABLE_REFUSAL_FALLBACK", "1"),
    ("DISABLE_COMPACT", "1"),
    ("FORCE_PROMPT_CACHING_5M", "1"),
];

/// More output than this isn't an answer.
const OUTPUT: usize = 32 * 1024 * 1024;

/// What to ask. Which side it is for is not in here.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Request {
    /// The system prompt.
    pub rules: &'static str,
    /// The message.
    pub prompt: String,
    /// The JSON Schema the reply must fit.
    pub schema: Value,
}

/// The variable that holds the address of the BetterStudio daemon to ask.
const DAEMON_ADDR: &str = "BETTERSTUDIO_DAEMON_ADDR";

/// The lookup, as Claude Code reaches it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Lookup {
    /// What reports call it. The model never sees it.
    pub name: String,
    /// The MCP configuration, as JSON text. It names one server.
    pub config: String,
    /// The tools the model may use, by full name (`mcp__<server>__<tool>`).
    pub tools: Vec<String>,
}

impl Lookup {
    /// Checks that the configuration names one server and the tools are that server's.
    pub fn new(name: String, config: String, tools: Vec<String>) -> Result<Self, String> {
        let parsed: Value = serde_json::from_str(&config)
            .map_err(|e| format!("the MCP configuration isn't JSON: {e}"))?;
        let servers = parsed["mcpServers"].as_object();
        let Some(server) = servers
            .filter(|s| s.len() == 1)
            .and_then(|s| s.keys().next())
        else {
            return Err("the MCP configuration must name exactly one server".to_owned());
        };
        let start = format!("mcp__{server}__");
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
        Ok(Self {
            name,
            config,
            tools,
        })
    }

    /// The address of the BetterStudio daemon this lookup asks, spelled one way.
    ///
    /// `betterstudio mcp` uses any daemon that already answers, whichever build started it. So a
    /// lookup that is compared with another needs an address in its own configuration.
    pub(crate) fn daemon(&self) -> Result<PathBuf, String> {
        let (_, address) = self.apart_from_daemon();
        let address = address.as_str().unwrap_or_default();
        let path = Path::new(address);
        // Claude Code fills in `$` itself, so what such an address comes to can't be known here.
        let plain = !address.contains('$') && !path.components().any(|c| c == Component::ParentDir);
        if !path.is_absolute() || !plain {
            return Err(format!(
                "{}: two searches need a daemon each, or both sides could get the same search. In \
                 the `env` of each configuration, set {DAEMON_ADDR} to a full path of its own, without \
                 `..` or `$`",
                self.name
            ));
        }
        // Links and capitals in the part that is there already, such as /tmp on macOS.
        let real = path.ancestors().find_map(|there| {
            let rest = path.strip_prefix(there).ok()?;
            Some(there.canonicalize().ok()?.join(rest))
        });
        let real = real.unwrap_or_else(|| path.components().collect());
        Ok(real.to_string_lossy().to_lowercase().into())
    }

    /// The configuration as JSON, so that spaces and the order of keys don't count.
    pub(crate) fn config_json(&self) -> Value {
        serde_json::from_str(&self.config).unwrap_or_default()
    }

    /// The configuration without its daemon's address, and that address.
    pub(crate) fn apart_from_daemon(&self) -> (Value, Value) {
        let mut config = self.config_json();
        let servers = config["mcpServers"].as_object_mut();
        let address = servers
            .and_then(|servers| servers.values_mut().next())
            .and_then(|server| server.get_mut("env")?.as_object_mut()?.remove(DAEMON_ADDR));
        (config, address.unwrap_or_default())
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
    /// What Claude Code says the call cost, or would have cost outside a plan. `None` when that
    /// isn't sure, but never when it says more than the most a call can cost.
    pub cost_usd: Option<f64>,
    /// How often the lookup was used.
    pub lookups: u32,
}

/// A call with no usable reply. The message never holds the model's words.
#[derive(Debug, Clone, PartialEq)]
pub struct Failed {
    /// What went wrong.
    pub message: String,
    /// What it cost anyway, as in [`Reply`].
    pub cost_usd: Option<f64>,
}

/// Something that answers requests.
pub trait Model: Sync {
    /// The most this call can cost, in dollars. It is set aside before the call starts, and counts
    /// in full when what the call really cost can't be learned.
    fn most_usd(&self, settings: &Settings, request: &Request, lookup: Option<&Lookup>) -> f64;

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
    /// More than any limit for a model without a known price, so it is never called.
    fn most_usd(&self, settings: &Settings, request: &Request, lookup: Option<&Lookup>) -> f64 {
        most_usd(&settings.model, request, lookup.is_some()).unwrap_or(f64::INFINITY)
    }

    fn call(
        &self,
        settings: &Settings,
        request: &Request,
        lookup: Option<&Lookup>,
    ) -> Result<Reply, Failed> {
        let most_usd = self.most_usd(settings, request, lookup);
        let output = self.output(settings, request, lookup, most_usd)?;
        read_stream(&output, settings, lookup, most_usd)
    }
}

impl ClaudeCode {
    /// Refuses unless Claude Code is new enough to hold the money limit, and signed in to a Claude
    /// plan. Asks no model.
    pub fn check(&self) -> Result<(), String> {
        let version = self.tell(&["--version"])?;
        let version = String::from_utf8_lossy(&version);
        let numbers: Vec<u32> = version
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .split('.')
            .map_while(|n| n.parse().ok())
            .collect();
        if numbers.len() != 3 || numbers[..] < OLDEST[..] {
            let [a, b, c] = OLDEST;
            return Err(format!(
                "this needs Claude Code {a}.{b}.{c} or newer to hold the money limit. Update it with \
                 `claude update`"
            ));
        }
        let status: Value = serde_json::from_slice(&self.tell(&["auth", "status", "--json"])?)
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

    fn tell(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        let mut command = Command::new(self.program()?);
        command.args(args);
        process::run(command, limits(Duration::from_secs(60)))
            .map(|ended| ended.stdout)
            .map_err(|e| format!("can't start {}: {e}", self.program.display()))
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
        most_usd: f64,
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
            .envs(HOLDS)
            .env("CLAUDE_CODE_MAX_OUTPUT_TOKENS", REPLY_TOKENS.to_string())
            .args(["-p", "--output-format", "stream-json", "--verbose"])
            // Shows whether a reply had begun when a call failed.
            .arg("--include-partial-messages")
            .args(["--model", &settings.model, "--effort", &settings.effort])
            .args(["--max-budget-usd", &STOP_USD.to_string()])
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
        // Once a reply breaks off, what is spent from then on isn't all counted.
        let stop = Stop::default();
        let (seen, mut replies, mut line) = (stop.clone(), Replies::default(), Vec::new());
        let watch = move |piece: &[u8]| {
            for part in piece.split_inclusive(|&b| b == b'\n') {
                line.extend_from_slice(part);
                if part.ends_with(b"\n") {
                    if let Some(event) = event(&String::from_utf8_lossy(&line)) {
                        replies.see(&event);
                    }
                    line.clear();
                }
            }
            if replies.broken {
                seen.ask("reply_broke_off");
            }
        };
        let finished = process::run_watched(command, limits(LIMIT), &stop, watch)
            // An error means that it never ran.
            .map_err(|e| unasked(format!("can't start {}: {e}", self.program.display())))?;
        let output = String::from_utf8_lossy(&finished.stdout).into_owned();
        let cost_usd = reported(&events(&output)).filter(|&cost| cost > most_usd);
        let lost = |message: String| Failed { message, cost_usd };
        match finished.ended {
            // How it ended is in what it wrote.
            Ended::Exited(_) if std::str::from_utf8(&finished.stdout).is_err() => {
                Err(lost("Claude Code's reply isn't text".to_owned()))
            }
            Ended::Exited(_) => Ok(output),
            Ended::TimedOut => Err(lost(format!(
                "no reply in {} minutes",
                LIMIT.as_secs() / 60
            ))),
            Ended::Stopped => Err(lost("a reply broke off".to_owned())),
            Ended::TooMuchOutput => Err(lost("Claude Code wrote far too much".to_owned())),
            // `limits` sets none.
            Ended::TooMuchMemory(_) => Err(lost("Claude Code used too much memory".to_owned())),
            Ended::Lost => Err(lost("Claude Code's reply was lost".to_owned())),
        }
    }
}

fn limits(time: Duration) -> process::Limits {
    process::Limits {
        ends: Instant::now() + time,
        stdout_bytes: OUTPUT,
        memory_bytes: None,
    }
}

/// Follows the model's replies in Claude Code's events, to see whether each one came to its end.
#[derive(Debug, Default)]
struct Replies {
    /// A reply was asked for and hasn't begun.
    waiting: bool,
    /// A reply has begun and hasn't come to its end.
    open: bool,
    /// Replies that came to their end.
    whole: usize,
    /// A reply broke off, or never came and another was asked for.
    broken: bool,
}

impl Replies {
    fn see(&mut self, event: &Value) {
        if event["type"] == "system" && event["status"] == "requesting" {
            self.broken |= self.waiting || self.open;
            self.waiting = true;
        }
        if event["type"] != "stream_event" {
            return;
        }
        let event = &event["event"];
        match event["type"].as_str() {
            Some("message_start") => {
                self.broken |= self.open;
                (self.waiting, self.open) = (false, true);
            }
            // Claude Code also writes this for a reply that broke off, but then without a reason.
            Some("message_delta") if event["delta"]["stop_reason"].is_string() => {
                self.whole += usize::from(self.open);
                self.open = false;
            }
            Some("message_stop") => self.broken |= self.open,
            _ => {}
        }
    }
}

/// The events in what Claude Code wrote.
fn events(output: &str) -> Vec<Value> {
    output.lines().filter_map(event).collect()
}

/// One line of it. A model can write half of a character that JSON spells in two halves. That mustn't
/// hide the rest of the line, such as what the call cost, so such a half becomes the sign for a
/// character that can't be shown.
fn event(line: &str) -> Option<Value> {
    if let Ok(event) = serde_json::from_str(line) {
        return Some(event);
    }
    let half = |text: &str| {
        let digits = text.strip_prefix("\\u")?.get(..4)?;
        u16::from_str_radix(digits, 16).ok()
    };
    let mut whole = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find('\\') {
        whole.push_str(&rest[..at]);
        rest = &rest[at..];
        let second = || rest.get(6..).and_then(half);
        let length = match half(rest) {
            Some(0xd800..=0xdbff) if matches!(second(), Some(0xdc00..=0xdfff)) => 12,
            Some(0xd800..=0xdfff) => {
                whole.push_str("\\ufffd");
                rest = &rest[6..];
                continue;
            }
            // The backslash and the character after it.
            _ => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
        };
        whole.push_str(&rest[..length]);
        rest = &rest[length..];
    }
    serde_json::from_str(&(whole + rest)).ok()
}

/// The most that Claude Code says the call cost. Each result counts from the call's start, and a
/// last one can wrongly say 0.
fn reported(events: &[Value]) -> Option<f64> {
    events
        .iter()
        .filter(|e| e["type"] == "result")
        .filter_map(|e| e["total_cost_usd"].as_f64())
        .filter(|cost| cost.is_finite() && *cost >= 0.0)
        .reduce(f64::max)
}

/// What the call cost, or `None` when that isn't sure, and it then counts as `most_usd`.
///
/// A reported cost above `most_usd` is always given, however the call ended: it is more than the
/// call would count as, and whoever asked must see that it cost too much.
fn cost(events: &[Value], most_usd: f64) -> Option<f64> {
    reported(events).filter(|&cost| cost > most_usd || holds_everything(events, cost))
}

/// Whether the reported cost is sure to hold all that was spent.
///
/// Any sign that it may not is enough: a reply that broke off, an error, or no cost after a reply.
/// Two errors are Claude Code's own way to stop, and keep their count.
fn holds_everything(events: &[Value], cost: f64) -> bool {
    let Some(end) = events.iter().rposition(|e| e["type"] == "result") else {
        return false;
    };
    let result = &events[end];
    let mut replies = Replies::default();
    events.iter().for_each(|e| replies.see(e));
    let went_on = events[end..].iter().any(|e| e["type"] == "stream_event");
    if replies.broken || replies.open || went_on {
        return false;
    }
    let failed = result["is_error"] != false || result["terminal_reason"] == "api_error";
    if replies.whole == 0 {
        // The first request was turned away, or never sent. After other errors of the service, such
        // as a timeout, the model may have been at work.
        let turned_away = matches!(
            result["api_error_status"].as_u64(),
            Some(400..=407 | 409..=499 | 529)
        );
        let never_sent = events.iter().any(|e| {
            let code = e["api_error_params"]["connection_code"].as_str();
            e["api_error"] == "no_credential" || matches!(code, Some("ECONNREFUSED" | "ENOTFOUND"))
        });
        return failed && (turned_away || never_sent);
    }
    let ended_well = match result["subtype"].as_str() {
        Some("success") => !failed,
        Some("error_max_budget_usd" | "error_max_structured_output_retries") => {
            result["terminal_reason"] != "api_error"
        }
        _ => false,
    };
    ended_well && !replies.waiting && cost > 0.0
}

/// Reads `--output-format stream-json`, and refuses a reply that another model gave, that had
/// other tools at hand, or that was meant to have the lookup and didn't. `most_usd` is the most the
/// call can cost.
pub fn read_stream(
    output: &str,
    settings: &Settings,
    lookup: Option<&Lookup>,
    most_usd: f64,
) -> Result<Reply, Failed> {
    let events = events(output);
    let result = events.iter().rfind(|e| e["type"] == "result");
    let cost_usd = cost(&events, most_usd);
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
