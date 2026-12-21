//! What the live tests share (`live.rs`, roadmap 1.3; `live_reconnect.rs`, roadmap 1.7): the
//! guard that refuses anything but a `fixture-run-*` copy of the fixture place, the evidence
//! writer and its scrubber, and small helpers. One copy, used by both (AGENTS.md: never copy
//! code). Not a test target itself: Cargo builds only `tests/*.rs` and `tests/*/main.rs`.

use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::connection::launch::plan_from_env;
use betterstudio_adapter_studio::connection::{ConnectionConfig, LaunchCommand, LaunchPlan};
use betterstudio_adapter_studio::{ReadOutput, StudioAdapter, WriteOutcome};
use serde_json::{Map, Value, json};

/// The part the write tests change, and the only instance `live_reconnect.rs` writes.
pub const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";
/// What `Workspace.BetterStudioFixture` reads in the fixture place.
pub const MARKER: &str = "fixture-place/1";
/// The start of every fixture copy's place name.
pub use betterstudio_adapter_studio::playtest::COPY_PREFIX;

/// Prints to the terminal even while the test harness captures output, so a person sees
/// prompts during a run.
pub fn say(text: &str) {
    let mut err = std::io::stderr();
    let _ = writeln!(err, "\n[live] {text}");
    let _ = err.flush();
}

/// Milliseconds since `since`.
pub fn ms(since: Instant) -> u64 {
    since.elapsed().as_millis() as u64
}

// ---------------------------------------------------------------------------------------------
// The guard
// ---------------------------------------------------------------------------------------------

/// Picks the Studio to test and checks it holds a fixture copy (0001 R28, fixtures/roblox
/// README). `chosen` is `BETTERSTUDIO_LIVE_STUDIO_ID`'s value, if set. Returns the `studio_id`
/// and every `studio_id` the probe listed (for scrubbing), or why it refuses.
pub async fn choose_fixture(
    adapter: &StudioAdapter,
    chosen: Option<String>,
) -> Result<(String, Vec<String>), String> {
    let probe = adapter.probe(None).await;
    let instances = match (&probe.instances.value, &probe.instances.error) {
        (Some(list), _) => list.clone(),
        (None, Some(e)) => {
            return Err(format!(
                "can't list Studio's open places ({:?}: {}). Open Studio with its MCP server on and a fixture copy loaded (LIVE.md).",
                e.code, e.message
            ));
        }
        (None, None) => return Err("the probe listed no Studios".into()),
    };
    let ids: Vec<String> = instances.iter().map(|s| s.studio_id.clone()).collect();
    let studio_id = match chosen.filter(|c| !c.is_empty()) {
        Some(id) if ids.contains(&id) => id,
        Some(_) => {
            return Err(
                "BETTERSTUDIO_LIVE_STUDIO_ID names no open Studio; run studio.probe or unset it"
                    .into(),
            );
        }
        None => {
            let copies: Vec<&String> = instances
                .iter()
                .filter(|s| {
                    s.name
                        .as_deref()
                        .is_some_and(|n| n.starts_with(COPY_PREFIX))
                })
                .map(|s| &s.studio_id)
                .collect();
            match copies.as_slice() {
                [one] => (*one).clone(),
                [] => {
                    return Err(format!(
                        "no open Studio has a place named {COPY_PREFIX}*; open a fixture copy (LIVE.md) or set BETTERSTUDIO_LIVE_STUDIO_ID"
                    ));
                }
                _ => {
                    return Err(format!(
                        "several Studios have a {COPY_PREFIX}* place; set BETTERSTUDIO_LIVE_STUDIO_ID"
                    ));
                }
            }
        }
    };
    let detailed = adapter.probe(Some(&studio_id)).await;
    let Some(part) = detailed.studio else {
        return Err("the probe didn't read the chosen Studio".into());
    };
    let Some(details) = part.value else {
        let why = part.error.map(|e| e.message).unwrap_or_default();
        return Err(format!("can't read the chosen Studio's place: {why}"));
    };
    let name = details.place_name.unwrap_or_default();
    if !name.starts_with(COPY_PREFIX) {
        return Err(format!(
            "refusing: the chosen Studio's place isn't a {COPY_PREFIX}* copy of the fixture place"
        ));
    }
    if details.fixture_version.as_deref() != Some(MARKER) {
        return Err(format!(
            "refusing: Workspace.BetterStudioFixture doesn't read {MARKER} in the chosen place"
        ));
    }
    Ok((studio_id, ids))
}

/// A number property's value in a read.
pub fn number(read: &ReadOutput, property: &str) -> f64 {
    read.properties[property]
        .as_f64()
        .unwrap_or_else(|| panic!("{property} isn't a number: {}", read.properties[property]))
}

/// A write's outcome for the evidence.
pub fn outcome_json(w: &WriteOutcome) -> Value {
    json!({
        "status": w.status(),
        "changes": w.changes,
        "errors": w.errors,
        "warnings": w.warnings,
        "acknowledgement": w.acknowledgement,
        "has_revision_before": w.revision_before.is_some(),
        "has_revision_after": w.revision_after.is_some(),
        "output": w.output,
    })
}

// ---------------------------------------------------------------------------------------------
// Evidence
// ---------------------------------------------------------------------------------------------

/// One test's evidence file. Written when the test finishes, and also if it panics, with
/// `completed: false`.
pub struct Evidence {
    /// The file it writes.
    pub path: PathBuf,
    fields: Map<String, Value>,
    /// Every `studio_id` to replace, in the order labels are given. A test that meets a new
    /// one (a reopened place) adds it here before the file is written.
    pub studio_ids: Vec<String>,
    written: bool,
}

impl Evidence {
    pub fn new(dir: PathBuf, test: &str, studio_ids: Vec<String>) -> Self {
        let mut fields = Map::new();
        fields.insert("test".into(), json!(test));
        fields.insert("os".into(), json!(std::env::consts::OS));
        fields.insert(
            "launch".into(),
            json!(match plan_from_env() {
                LaunchPlan::Command(c) if std::env::var_os("BETTERSTUDIO_STUDIO_MCP").is_some() =>
                    format!("override ({} args)", c.args.len()),
                LaunchPlan::Command(c) => format!(
                    "default: {}{}",
                    c.program.file_name().unwrap_or_default().to_string_lossy(),
                    if c.args.is_empty() {
                        ""
                    } else {
                        " /c <LOCALAPPDATA>\\Roblox\\mcp.bat"
                    }
                ),
                other => format!("{other:?}"),
            }),
        );
        Self {
            path: dir.join(format!("{test}.json")),
            fields,
            studio_ids,
            written: false,
        }
    }

    pub fn set(&mut self, key: &str, value: Value) {
        self.fields.insert(key.into(), value);
    }

    /// The text with Studio ids, the home folder and the user name replaced.
    pub fn scrub(&self, text: &str) -> String {
        let mut out = text.to_string();
        for (i, id) in self.studio_ids.iter().enumerate() {
            if !id.is_empty() {
                let label = if i == 0 && self.studio_ids.len() == 1 {
                    "<studio-id>".to_string()
                } else {
                    format!("<studio-id-{}>", i + 1)
                };
                out = out.replace(id.as_str(), &label);
            }
        }
        for var in ["HOME", "USERPROFILE", "LOCALAPPDATA"] {
            if let Ok(v) = std::env::var(var)
                && v.len() > 3
            {
                out = out.replace(&v, "~");
                out = out.replace(&v.replace('\\', "\\\\"), "~");
            }
        }
        for var in ["USER", "USERNAME", "LOGNAME"] {
            if let Ok(v) = std::env::var(var)
                && v.len() >= 3
            {
                out = out.replace(&v, "<user>");
            }
        }
        out
    }

    fn write(&mut self, completed: bool) {
        self.fields.insert("completed".into(), json!(completed));
        let text = serde_json::to_string_pretty(&Value::Object(self.fields.clone()))
            .expect("evidence is JSON");
        let text = self.scrub(&text);
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(&self.path, text + "\n").expect("write the evidence file");
        self.written = true;
    }

    pub fn done(&mut self) {
        self.write(true);
    }
}

impl Drop for Evidence {
    fn drop(&mut self) {
        if !self.written {
            self.write(false);
        }
    }
}

/// An adapter on 1.3's fake Studio MCP server, started with `args` (for example
/// `["--scenario", "not_fixture"]`), with a 5-second call cap. For the tests CI runs.
#[allow(dead_code)] // live_reconnect builds its own from fake_config
pub fn fake_adapter(args: &[&str]) -> StudioAdapter {
    StudioAdapter::new(fake_config(args))
}

/// [`fake_adapter`]'s connection configuration.
pub fn fake_config(args: &[&str]) -> ConnectionConfig {
    let fake = PathBuf::from(env!("CARGO_BIN_EXE_betterstudio-fake-studio-mcp"));
    let mut config = ConnectionConfig::new(LaunchPlan::Command(
        LaunchCommand::program(fake).with_args(args.iter().copied()),
    ));
    config.call_timeout = Duration::from_secs(5);
    config
}
