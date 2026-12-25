//! A stand-in for Roblox Studio's MCP server (`StudioMCP`), for the adapter's tests only
//! (roadmap 1.3 plan, Conventions). Never shipped, never started outside tests.
//!
//! It speaks newline-delimited JSON-RPC over stdin and stdout like the real server, answers
//! `initialize`, `tools/list` and `tools/call` from recorded replies (`tests/fixtures/`), and can
//! misbehave on cue. It never runs Luau: it recognises the adapter's templates by their first-line
//! marker and answers with canned JSON. Nothing but protocol frames goes to stdout.
//!
//! Arguments:
//! - `--scenario <name>`: `normal` (default), `hang`, `die_after_initialize`, `die_mid_call`,
//!   `garbage`, `garbage_then_exit`, `tools_changed`, `tool_missing`, `list_changed`,
//!   `no_studios`, `studio_toggle`, `changing_values`, `twins_matches`, `replay`, and for the
//!   write template `write_ok` (same as `normal`), `write_conflict`, `write_partial`,
//!   `write_first_fails`, `write_readback_mismatch`, `write_hang`, `write_dies`,
//!   `write_garbage`, `write_recording_unavailable`, `write_studio_gone`, `write_no_wrapper` (no
//!   per-call recording open, so the template answers with its own), `write_no_steps` (every
//!   step `not_reached`, none failed), `write_refuses_not_found`, `write_refuses_class_mismatch`
//!   and `write_refuses_ambiguous` (the template's own refusals); the instance changing under a
//!   write, at `Workspace.FixtureLab.RoundTrip`, from its second `inspect_instance` on (the
//!   write's check before sending): `write_recreated` (another `uniqueId`),
//!   `write_class_changed` (another class), `write_instance_gone` (no longer there); from its
//!   third on (the write's readback): `write_readback_gone`, `write_readback_other` (another
//!   `uniqueId`); `no_unique_id` (RoundTrip's reply has no `uniqueId`); and
//!   `ignore_stdin_close`, which keeps running for a minute after its stdin closes;
//!   `not_fixture`, whose one Studio has another place open (no fixture marker), for the live
//!   tests' guard; and `script_read_unnumbered` (`script_read` answers without line numbers, a
//!   format change). For roadmap 1.7 (cut-off writes and restarts; these act only in the
//!   first process of a world file, see `--state`): `write_applies_then_hangs` (applies the
//!   write template, saves the world, never answers), `write_applies_then_dies` (applies,
//!   saves, exits), `write_dies_before_apply` (exits without applying) and `write_lands_late`
//!   (exits without applying; the next process applies the write just before answering its
//!   second `inspect_instance` of the path, as Studio landed cut-off writes after an early
//!   readback in the 1.7 diagnostic, D4). A scenario may add restart options after commas:
//!   `restart_same_id` (every later process lists the same `studio_id`, the default, named for
//!   clarity), `restart_new_id` (from the second process on, the one Studio is `<studio-id-2>`
//!   with the same `uniqueId`s: a reopened place, D3), `restart_new_unique_id` (the second
//!   process finds another `uniqueId` at `Workspace.FixtureLab.RoundTrip`),
//!   `edit_during_recovery` (a person sets RoundTrip's Transparency to 0.875 before the second
//!   process answers anything), `down_in=<n>` (the `n`th process exits at once, before
//!   `initialize`: Studio still gone), `no_studio_connected` and `no_studio_connected_in=<n>`
//!   (every tool call, or every one in the `n`th process, answers as Studio's MCP server does
//!   while it is turned off: `list_roblox_studios` `{"studios":[]}`, everything else "No Roblox
//!   Studio instances are connected…", D2), `no_studio_connected_on_call=<n>` (only the `n`th
//!   `tools/call` in the log, counted across processes, answers so: Studio dropped off for one
//!   call), `die_on_call=<n>` (exits on the `n`th `tools/call`
//!   in the log, counted across processes, once), `slow_reply_ms=<n>` (every `tools/call`
//!   waits `n` ms before answering) and `attach_after_ms=<n>` (every process answers as with
//!   `no_studio_connected` for its first `n` ms: Studio attaching late to a new server, as the
//!   macOS live run's step 3 saw, decision 0010 rule 11), or `attach_on_cue` (every process but the
//!   first answers so until the test gives its first cue), and `die_on=<tool>` (every process
//!   exits when it is asked for that tool). For roadmap 1.11, a scenario may add
//!   `person_edit_at=<n>:<path>:<property>=<value>` (repeatable): a person sets that property of
//!   the instance at `path` in the world just before the server answers that path's `n`th
//!   `inspect_instance` in this process, counted from 1, and the fake logs `person edited <path>
//!   <property>`. A value that parses as a number is one; anything else is a string, with each
//!   `;` written for `, ` (so `Size=4;1;2` is `"4, 1, 2"`). For roadmap 1.10 (calls that overlap),
//!   a scenario may add `answer_late=<n>:<tool>:<ms>` (repeatable): the `n`th `tools/call` of that
//!   tool in this process, counted from 1, is worked out at once and answered `ms` later, while
//!   the fake goes on answering other calls, as Studio's own server does (`*` for `<n>` is every
//!   call of it); it logs `answered late <tool>` just before that answer goes out. And
//!   `never_answer=<n>:<tool>` (repeatable): that call is worked out and never answered, while
//!   others are; it logs `never answered <tool>`. Both take `tools/list` as a `<tool>` too, and
//!   `*` for `<n>`. `answer_unreadable=<n>:<tool>` answers that call with a kind of content no MCP
//!   client knows.
//!   `work_late=<n>:<tool>:<ms>` (repeatable) is a call Studio only gets to `ms` after it arrived:
//!   it is worked out then, on the world as it is then (so what counts a path's calls, such as
//!   `person_edit_at`, counts it then too), and logs `worked late <tool>`; meanwhile the fake goes
//!   on. For both, `cue` in place of `<ms>` waits for the test instead of the clock:
//!   the first such call goes on once the file `<log>.cue` holds one byte, the second at two, and
//!   so on. `slow_start_ms=<n>` waits before it answers `initialize`, and `two_studios` lists a
//!   second Studio, `<studio-id-2>`, that answers from the same world.
//!   `renamed=<path>:<new path>`: a person renames that instance just before the fake first inspects
//!   the new path. A scenario may add sync options after commas (roadmap 1.6, see below):
//!   `sync_delay_ms=<n>`, `sync_on_cue`, `sync_never`, `studio_edit=<path>` (repeatable),
//!   `studio_edit_at=<n>:<path>` (repeatable), `script_read_fail_from=<n>`,
//!   `script_read_missing` (the tool is absent from the tool list) and
//!   `script_read_no_content` (an empty script's reply has no content item), as in
//!   `twins_matches,sync_never`; alone, they run with `normal`. For roadmap 1.9 it may add
//!   `place=<name>` (the open file's name, instead of the recorded copy's), `marker=<text>` (what
//!   `Workspace.BetterStudioFixture` holds), `cloud` (the place is stored on Roblox) and
//!   `playtest=<what>`, `start_ms=<n>` and `stop_ms=<n>` (see "Playtests" below).
//!   For roadmap 2E, `relay=<port>` sends every import template to the stand-in for Studio itself
//!   that the test runs on that port (`mock_studio.rs`), which really runs it, and logs `luau
//!   import`. That side also says whether the answer is given, never comes, or the fake exits.
//! - `--log <file>`: appends one line per received request (`initialize`, `tools/list`,
//!   `tools/call <tool>`, and `luau set_properties` for the write template), plus `started` and
//!   `pid <n>` when the process starts, so tests can count them across restarts and check that
//!   no server is left running.
//! - `--replay <file>`: with `replay`, a recorded reply file whose replies answer every call
//!   (first reply with the same tool name, else the first reply).
//! - `--sync <file>` (or `FAKE_STUDIO_SYNC`): turns on the fake sync tool with this mapping.
//! - `--state <file>` (or `BETTERSTUDIO_FAKE_STATE`): the world file (roadmap 1.7). The fake
//!   loads its world (every instance, its class, `uniqueId` and properties) from it at start and
//!   saves it after every `tools/call` and before it hangs or exits on cue, so a new process
//!   after a kill or an exit sees the same values and `uniqueId`s. It also counts the processes
//!   (`generation`, 1 for the first), which the 1.7 scenarios and restart options go by. Without
//!   it every process is the first.
//!
//! With a log, each fake also locks `<log>.<pid>.alive` until it exits, however it exits, so a
//! test can tell its own fake from another process that was given the same ID since.
//!
//! The daemon starts its server with no arguments (`BETTERSTUDIO_STUDIO_MCP`), so the scenario,
//! the log, the sync mapping and the world file can also come from
//! `BETTERSTUDIO_FAKE_SCENARIO`, `BETTERSTUDIO_FAKE_LOG`, `FAKE_STUDIO_SYNC` and
//! `BETTERSTUDIO_FAKE_STATE`.
//!
//! **Scripts** (roadmap 1.6): the fake holds the fixture's scripts with their recorded sources
//! (see `Fake::build_scripts`), and `inspect_instance` and `script_read` answer for them in the
//! shapes the 1.6 diagnostic recorded (D1, D2, D5). A script whose source is empty gets no
//! output at all, as Rik's live run saw (macOS, 2026-12-16, Q2): one empty text item, or no
//! content item under `script_read_no_content`. After its `tools/call` line, each
//! `script_read` logs `script_read args <argument names> entire=<flag>`.
//!
//! **The fake sync tool** stands in for Script Sync or Rojo. Its mapping is a JSON file the test
//! writes: `{"project": "<folder>", "scripts": [{"studio_path": "ServerScriptService.X",
//! "file": "src/X.server.luau", "class_name": "Script", "run_context": "Server",
//! "enabled": true}]}` (`run_context` and `enabled` optional; a new `Script` without one is
//! `Legacy`). It syncs once at start, then before every `inspect_instance`, `search_game_tree`,
//! `script_read` and `start_stop_play`: each mapped file's current bytes become its script's
//! source, creating the script (and Folders above it) for a new file; a missing file leaves Studio
//! as it was; an instance already at the path keeps its class. It reads only files inside `project`
//! (relative names, no `..`, links followed and checked), and logs `sync refused <file>` for any
//! other. Options: `sync_delay_ms=<n>` (after the start, a change reaches Studio only `n` ms
//! after the file's modification time), `sync_on_cue` (after the start, nothing reaches Studio
//! until the test has given its first cue), `sync_never` (after the start, nothing reaches Studio),
//! `studio_edit=<path>` (a person typed `-- edited in Studio by a person` at the top of that
//! script once it first synced; it no longer follows its file), `studio_edit_at=<n>:<path>` (the
//! same person types the same line at the top of whatever that script holds in Studio just
//! before the server answers its `n`th `script_read`, counted from 1 over the process's life, so
//! an edit can land while a write waits; from then on it no longer follows its file) and
//! `script_read_fail_from=<n>` (from its `n`th `script_read` on, the reply has no line numbers,
//! a format change the adapter refuses). It logs `sync started`, `sync delivered <studio path>`
//! and `studio edited <studio path>`, never a source.
//!
//! **Playtests** (roadmap 1.9, decision 0013): `start_stop_play` changes the mode, answering as
//! Studio does ("Game Started" even while playing, "Game Stopped" even in Edit) and logging
//! `asked to start` or `asked to stop`, then `play started` or `play stopped` when the mode really
//! changed. `list_roblox_studios` and `get_studio_state` give the mode, and `execute_luau` in
//! `Server` answers only while playing. As recorded, Studio finishes a start or a stop whatever
//! becomes of the server that asked for it, refuses any other start or stop until it has
//! ("Start play hasn't finished yet"), and lists `Edit` during the first half of a start and no
//! mode at all (`"responsive": false`) during the second: `start_ms=<n>` and `stop_ms=<n>` make
//! each take that long (through the world file, across processes).
//! The run_tests template is recognised by its marker and logged as `luau run_tests`; the fixture's
//! five tests are judged from the text `ServerScriptService.FixtureDoorLogic` holds, so a script a
//! sync tool delivered passes or fails as it would in Studio. The mode is saved in the world file.
//! `playtest=` options: `already` (a person is playing when the first process starts), `starting`
//! (they pressed Play just before it), `silent` (Studio never answers for its list), `frozen`
//! (the same, and the list doesn't say so: all a run on a frozen Studio showed is that the mode is
//! missing), `other_silent` (the second of `two_studios` doesn't, with another place open),
//! `loading` (its place is still opening, as recorded in roadmap 0.2, case B), `other_loading`
//! (the second's is), `start_page` (Studio is open with no place, as a real Mac listed it on
//! 2026-12-24, Studio 0.751), `unsaid` (made up: the list leaves out whether the place is on Roblox),
//! `other_unsaid` (it does so for the second), `other_in_edit` (the second has a copy open in Edit
//! mode, whatever the first does), `freezes` (`frozen`, from the second list in this process on),
//! `person_plays` (a person presses Play right after the probe template answered) and
//! `person_starting` (a person's own start is still going when the start comes), `never_starts`,
//! `start_hangs` and `start_dies` (Studio carries the start out, but its answer never comes, or
//! the server exits instead), `hang` and `die` (the same for the template), `stop_hangs` (a stop
//! that does nothing and never answers), these five only in the first process, `person_stops`
//! (Stop is pressed while the tests run), `no_runner`, `runner_errors`, `none` (no test in the
//! place), `bad_counts`, `unmarked` (the log lost the run's mark), `stop_fails` (an error, still
//! playing), `stop_ignored` ("Game Stopped", still playing) and `person_stops_later` (Stop is
//! pressed once nobody has asked for a stop for 600 ms).
//!
//! **Pictures** (roadmap 2A): `screen_capture`, the capture template and the view's camera are in
//! `fake_capture.rs`, with their `capture=<what>` options. The inspect_rig template is answered in
//! `fake_rig.rs`, with its `rig=<what>` options.
//!
//! Without a write scenario, the write template is emulated: a step whose baseline differs from
//! the fake's world is a conflict (as the template's step 2; a `Vector3`, `Color3` or `CFrame`
//! baseline is compared with the world's value read in that type); a property the instance
//! doesn't have fails its step; the rest are applied to the fake's world, so later reads see
//! them. Under `changing_values`, the Baseplate's Transparency becomes 0.5, its Size
//! `2048, 20, 2048` and its CFrame's position `0, -6, 0` in the world at its second
//! `inspect_instance`.

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

mod fake_capture;
mod fake_rig;

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{BufRead, Write};

use serde_json::{Map, Value, json};

/// The 0.751 tool list the adapter is built against (50 tools).
const TOOLS: &str = include_str!("../fixtures/tools/0.751.0.7511598-macos.json");
/// The 0.2 macOS first-launch list (44 tools), for the `fake::` self-test's other mode.
const TOOLS_FIRST: &str = include_str!("../fixtures/tools/0.2-macos-first-launch.json");
/// `inspect_instance` of Workspace.Baseplate on a fixture copy.
const READ_BASEPLATE: &str = include_str!("../fixtures/replies/read-baseplate-windows.json");
/// `list_roblox_studios` with one Studio open.
const LIST_STUDIOS: &str = include_str!("../fixtures/replies/list-studios-macos.json");
/// The 0.2 spike's read probe on a fixture copy (build, place name, edit data model).
const PROBE: &str = include_str!("../fixtures/replies/probe-luau-windows.json");
/// The "not connected" reply for an unknown `studio_id` (0.2 case C).
const UNKNOWN_ID: &str = include_str!("../fixtures/replies/C-unknown-studio-id.json");
/// `inspect_instance` of the fixture's three scripts (1.6 diagnostic, D5).
const INSPECT_SCRIPTS: &str = include_str!("../fixtures/replies/inspect-scripts-macos.json");
/// `script_read` of the fixture's scripts (1.6 diagnostic, D1).
const SCRIPT_READ_ENTIRE: &str = include_str!("../fixtures/replies/script-read-entire-macos.json");
/// `script_read`'s refusal of a line range with the whole-file flag (1.6 diagnostic, D1).
const SCRIPT_READ_RANGE: &str =
    include_str!("../fixtures/replies/script-read-line-range-macos.json");
/// A playtest on a fixture copy: the mode, the run_tests template's answers and what Studio says
/// when one ends early (roadmap 1.9's live recording).
const PLAYTEST: &str = include_str!("../fixtures/replies/playtest-windows.json");
/// What Studio answers to a start or a stop while another is still going (the same).
const OVERLAPS: &str = include_str!("../fixtures/replies/playtest-overlaps-windows.json");
/// The script the fixture's five unit tests are about.
const DOOR_LOGIC: &str = "ServerScriptService.FixtureDoorLogic";
/// What every recorded `script_read` error starts with (1.6 diagnostic, D2).
const READ_FILE_TOOL: &str =
    "sabuiltin_Assistant.rbxm.Assistant.Packages._Index.AssistantUI.AssistantUI.Tools.ReadFileTool";
/// The classes `script_read` reads.
const SCRIPT_CLASSES: [&str; 3] = ["Script", "LocalScript", "ModuleScript"];

/// The `studio_id` the fake's one Studio has (as recorded, with the id replaced).
const STUDIO_ID: &str = "<studio-id-1>";
/// The `studio_id` the one Studio has after a reopen (`restart_new_id`).
const STUDIO_ID_2: &str = "<studio-id-2>";
/// The part the write tests change.
const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";
/// RoundTrip's `uniqueId` after `restart_new_unique_id`.
const OTHER_ROUND_TRIP_ID: &str = "54312ab6-a00e-6fc0-0b30-90f9000008f1";
/// The Transparency a person sets on RoundTrip under `edit_during_recovery`.
const PERSON_TRANSPARENCY: f64 = 0.875;
/// What every tool call answers while Studio's MCP server is turned off (1.7 diagnostic, D2).
const NO_STUDIO_TEXT: &str = "No Roblox Studio instances are connected. Ask the user to confirm that Studio is running with a place open and the MCP server enabled in Assistant settings.";

/// Locks this process's `.alive` file beside `log`. The OS lets go of the lock when the process
/// ends, so it is held exactly while this fake runs.
fn hold_alive(log: &str) -> std::fs::File {
    let path = format!("{log}.{}.alive", std::process::id());
    let file = std::fs::File::create(path).expect("create the .alive file");
    file.lock().expect("lock the .alive file");
    file
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let scenario = arg("--scenario")
        .or_else(|| env("BETTERSTUDIO_FAKE_SCENARIO"))
        .unwrap_or_else(|| "normal".into());
    let log = arg("--log").or_else(|| env("BETTERSTUDIO_FAKE_LOG"));
    let sync = arg("--sync").or_else(|| env("FAKE_STUDIO_SYNC"));
    let state = arg("--state").or_else(|| env("BETTERSTUDIO_FAKE_STATE"));
    let replay = arg("--replay").map(|p| {
        let text = std::fs::read_to_string(&p).expect("read the --replay file");
        serde_json::from_str::<Value>(&text).expect("parse the --replay file")
    });
    let (later, events) = std::sync::mpsc::channel();
    let _alive = log.as_deref().map(hold_alive);
    let mut fake = Fake::new(scenario, log, replay, later.clone());
    fake.log("started");
    fake.log(&format!("pid {}", std::process::id()));
    fake.load_state(state);
    if fake.options.down_in == Some(fake.generation) {
        // Studio still gone: the process ends before it answers anything.
        fake.log("down");
        return;
    }
    if let Some(file) = sync {
        fake.start_sync(&file);
    }
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(msg) = serde_json::from_str::<Value>(&line)
                && later.send(Event::Message(msg)).is_err()
            {
                return;
            }
        }
        let _ = later.send(Event::Closed);
    });
    for event in events {
        let go_on = match event {
            Event::Message(msg) => fake.handle(&msg),
            Event::Late(msg) => fake.work(&msg),
            Event::Closed => break,
        };
        if !go_on {
            return;
        }
    }
    // Stdin closed: a well-behaved server exits now.
    if fake.scenario == "ignore_stdin_close" {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}

/// Has `mock_studio.rs` run `code`, and gives what it says to do.
fn relay(port: u16, studio_id: &str, code: &str) -> Value {
    let mut there = std::net::TcpStream::connect(("127.0.0.1", port)).expect("the test's Studio");
    let mut asked = json!({ "studio_id": studio_id, "code": code }).to_string();
    asked.push('\n');
    there.write_all(asked.as_bytes()).unwrap();
    let mut line = String::new();
    std::io::BufReader::new(there).read_line(&mut line).unwrap();
    serde_json::from_str(&line).expect("the test's Studio answers")
}

/// What the fake handles, one at a time, in the order it comes.
enum Event {
    /// A message from stdin.
    Message(Value),
    /// A `tools/call` that `work_late` put off, whose time has come.
    Late(Value),
    /// Stdin closed.
    Closed,
}

struct Instance {
    class: String,
    unique_id: String,
    properties: Map<String, Value>,
}

struct Fake {
    /// The scenario, without the options a comma-separated scenario may carry.
    scenario: String,
    /// The sync and restart options from the scenario.
    options: Options,
    /// The fake sync tool, when a test named a mapping.
    sync: Option<SyncTool>,
    /// Scripts a "person" edited in Studio (`studio_edit`): their source no longer follows
    /// the file.
    edited: std::collections::BTreeSet<String>,
    /// Instances the sync tool created, for their made-up ids.
    created: usize,
    /// `script_read` calls so far, for `studio_edit_at` and `script_read_fail_from`.
    script_reads: usize,
    log: Option<String>,
    replay: Option<Value>,
    /// Paths to instances, in the fake's one place.
    world: BTreeMap<String, Vec<Instance>>,
    calls: usize,
    list_calls: usize,
    /// `inspect_instance` calls per path found.
    inspects: BTreeMap<String, usize>,
    sent_list_changed: bool,
    /// The world file (`--state`), if any.
    state: Option<String>,
    /// Which process this is for the world file: 1 for the first (and without one).
    generation: u64,
    /// `write_lands_late`: the write template the first process got and didn't apply.
    late: Option<String>,
    /// When this process started, for `attach_after_ms`.
    started: std::time::Instant,
    /// `no_studio_connected_on_call=<n>`: the call being answered is the `n`th.
    off_for_this_call: bool,
    /// `tools/call`s so far in this process, by tool, for `answer_late` and `never_answer`.
    tool_calls: BTreeMap<String, usize>,
    /// What to do with the answer to the call being worked on, when an option names it.
    held: Option<Held>,
    /// How many calls and answers have waited for a cue so far.
    cues: std::cell::Cell<u64>,
    /// Where `work_late` sends a call once its time has come.
    later: std::sync::mpsc::Sender<Event>,
    /// Whether the one Studio is in a playtest.
    playing: bool,
    /// A start (`true`) or a stop Studio is still at, and when it is done, in milliseconds since
    /// 1970: it goes on when this process doesn't.
    changing: Option<(bool, u64)>,
    /// When a stop was last asked for, for `person_stops_later`.
    last_stop: Option<std::time::Instant>,
    /// The views' cameras (roadmap 2A).
    cameras: fake_capture::Cameras,
}

/// Every call, where an option counts calls from 1.
const EVERY: usize = 0;

/// Which call an option names: a number, or `*` for every one.
fn nth(text: &str) -> Option<usize> {
    if text == "*" {
        return Some(EVERY);
    }
    text.parse().ok()
}

/// An answer held back while the fake goes on answering others (roadmap 1.10).
#[derive(Debug, Clone)]
struct Held {
    tool: String,
    /// When it goes out; `None`: never.
    until: Option<Until>,
}

/// What a call or an answer that is put off waits for (roadmap 1.10).
#[derive(Debug, Clone, Copy)]
enum Until {
    /// This much time.
    Later(std::time::Duration),
    /// The test's next cue ([`Fake::wait`]).
    Cue,
}

impl Until {
    /// `cue`, or a number of milliseconds.
    fn parse(text: &str) -> Option<Self> {
        if text == "cue" {
            return Some(Until::Cue);
        }
        let ms = text.parse().ok()?;
        Some(Until::Later(std::time::Duration::from_millis(ms)))
    }
}

/// How many cues the test has given: the size of `<log>.cue`.
fn cues_given(log: Option<&str>) -> u64 {
    let cue = format!("{}.cue", log.expect("a cue needs --log"));
    std::fs::metadata(cue).map_or(0, |m| m.len())
}

/// Appends `line` to the log file at `path`, if there is one.
fn append(path: Option<&str>, line: &str) {
    if let Some(path) = path {
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .expect("open the --log file");
        // In one write: a test may kill this process at any moment, and half a line would run into
        // the next process's first.
        f.write_all(format!("{line}\n").as_bytes())
            .expect("write the --log file");
    }
}

/// Writes one message to stdout.
fn print(msg: &Value) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{msg}").expect("write stdout");
    out.flush().expect("flush stdout");
}

impl Fake {
    fn new(
        scenario: String,
        log: Option<String>,
        replay: Option<Value>,
        later: std::sync::mpsc::Sender<Event>,
    ) -> Self {
        let (scenario, options) = Options::parse(&scenario);
        let mut fake = Fake {
            scenario,
            options,
            sync: None,
            edited: Default::default(),
            created: 0,
            script_reads: 0,
            log,
            replay,
            world: BTreeMap::new(),
            calls: 0,
            list_calls: 0,
            inspects: BTreeMap::new(),
            sent_list_changed: false,
            off_for_this_call: false,
            state: None,
            generation: 1,
            late: None,
            started: std::time::Instant::now(),
            tool_calls: BTreeMap::new(),
            held: None,
            cues: Default::default(),
            later,
            playing: false,
            changing: None,
            last_stop: None,
            cameras: Default::default(),
        };
        fake.playing = fake.playtest("already");
        if fake.playtest("starting") {
            fake.change(true);
        }
        fake.build_world();
        fake
    }

    /// The fixture place's instances the tests use: the recorded Baseplate, the marker, the
    /// round-trip part and the two `Twin`s (`Workspace.FixtureLab.Twins`), and the scripts (see
    /// [`Fake::build_scripts`]). Ids other than the recorded ones are made up.
    fn build_world(&mut self) {
        self.build_scripts();
        let recorded: Value = serde_json::from_str(READ_BASEPLATE).unwrap();
        let text = recorded["replies"][0]["text"].as_str().unwrap();
        let baseplate: Value = serde_json::from_str(text).unwrap();
        let props = baseplate["properties"].as_object().unwrap().clone();
        let part = |id: &str| Instance {
            class: "Part".into(),
            unique_id: id.into(),
            properties: {
                let mut p = props.clone();
                p.insert("UniqueId".into(), json!(id));
                p
            },
        };
        let folder = |id: &str| Instance {
            class: "Folder".into(),
            unique_id: id.into(),
            properties: Map::from_iter([("Name".to_string(), json!("Folder"))]),
        };
        self.world.insert(
            "Workspace".into(),
            vec![Instance {
                class: "Workspace".into(),
                unique_id: "54312ab6-a00e-6fc0-0b30-90f9000003e0".into(),
                properties: Map::new(),
            }],
        );
        self.world.insert(
            "Workspace.Baseplate".into(),
            vec![part(baseplate["uniqueId"].as_str().unwrap())],
        );
        self.world.insert(
            "Workspace.BetterStudioFixture".into(),
            vec![Instance {
                class: "StringValue".into(),
                unique_id: "54312ab6-a00e-6fc0-0b30-90f900000901".into(),
                properties: Map::from_iter([("Value".to_string(), json!("fixture-place/1"))]),
            }],
        );
        self.world.insert(
            "Workspace.FixtureLab".into(),
            vec![folder("54312ab6-a00e-6fc0-0b30-90f9000008e2")],
        );
        self.world.insert(
            "Workspace.FixtureLab.RoundTrip".into(),
            vec![part("54312ab6-a00e-6fc0-0b30-90f9000008e3")],
        );
        self.world.insert(
            "Workspace.FixtureLab.Twins".into(),
            vec![folder("54312ab6-a00e-6fc0-0b30-90f9000008e5")],
        );
        self.world.insert(
            "Workspace.FixtureLab.Twins.Twin".into(),
            vec![
                part("54312ab6-a00e-6fc0-0b30-90f9000008e6"),
                part("54312ab6-a00e-6fc0-0b30-90f9000008e7"),
            ],
        );
    }

    /// The fixture's scripts as the 1.6 diagnostic recorded them (D1, D5):
    /// `ServerScriptService.FixtureDoorLogic` (a `ModuleScript`), `.FixtureDoor` (an enabled
    /// `Script`, `RunContext` Legacy) and `.UnitTestRunner` (a disabled one), with their recorded
    /// sources (FixtureDoor's from `script_read`, since `inspect_instance` cut it). Made up, for
    /// the cases the place doesn't have: `StarterPlayer.StarterPlayerScripts.FixtureClient`, an
    /// enabled `LocalScript`; two `ModuleScript`s both at `ServerScriptService.TwinModule`; and
    /// `ServerScriptService.CrlfModule` (CRLF line ends) and `.NoNewlineModule` (no final LF).
    fn build_scripts(&mut self) {
        let recorded: Value = serde_json::from_str(INSPECT_SCRIPTS).unwrap();
        for reply in recorded["replies"].as_array().unwrap() {
            let v: Value = serde_json::from_str(reply["text"].as_str().unwrap()).unwrap();
            let path = v["path"].as_str().unwrap().to_string();
            let mut properties = v["properties"].as_object().unwrap().clone();
            if path == "ServerScriptService.FixtureDoor" {
                let read: Value = serde_json::from_str(SCRIPT_READ_ENTIRE).unwrap();
                let text = read["replies"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["arguments"]["target_file"] == path.as_str())
                    .unwrap()["text"]
                    .as_str()
                    .unwrap();
                properties.insert("Source".into(), json!(strip_line_numbers(text)));
            }
            self.world.insert(
                path,
                vec![Instance {
                    class: v["className"].as_str().unwrap().into(),
                    unique_id: v["uniqueId"].as_str().unwrap().into(),
                    properties,
                }],
            );
        }
        let container = |class: &str, id: &str| Instance {
            class: class.into(),
            unique_id: id.into(),
            properties: Map::new(),
        };
        let script = |class: &str, id: &str, source: &str, enabled: bool| {
            let mut properties = Map::from_iter([
                ("Source".to_string(), json!(source)),
                ("UniqueId".to_string(), json!(id)),
            ]);
            if class != "ModuleScript" {
                properties.insert("Enabled".into(), json!(enabled));
                properties.insert("Disabled".into(), json!(!enabled));
            }
            Instance {
                class: class.into(),
                unique_id: id.into(),
                properties,
            }
        };
        for (path, class, id) in [
            (
                "ServerScriptService",
                "ServerScriptService",
                "54312ab6-a00e-6fc0-0b30-90f9000003f0",
            ),
            (
                "StarterPlayer",
                "StarterPlayer",
                "54312ab6-a00e-6fc0-0b30-90f9000003f1",
            ),
            (
                "StarterPlayer.StarterPlayerScripts",
                "StarterPlayerScripts",
                "54312ab6-a00e-6fc0-0b30-90f9000003f2",
            ),
        ] {
            self.world.insert(path.into(), vec![container(class, id)]);
        }
        self.world.insert(
            "StarterPlayer.StarterPlayerScripts.FixtureClient".into(),
            vec![script(
                "LocalScript",
                "54312ab6-a00e-6fc0-0b30-90f900000a01",
                "-- A made-up LocalScript for the integration check's tests.\n",
                true,
            )],
        );
        // Line-ending cases for the readback's byte-for-byte tests.
        self.world.insert(
            "ServerScriptService.CrlfModule".into(),
            vec![script(
                "ModuleScript",
                "54312ab6-a00e-6fc0-0b30-90f900000a04",
                "local a = 1\r\nreturn a\r\n",
                true,
            )],
        );
        self.world.insert(
            "ServerScriptService.NoNewlineModule".into(),
            vec![script(
                "ModuleScript",
                "54312ab6-a00e-6fc0-0b30-90f900000a05",
                "return 'no newline at the end'",
                true,
            )],
        );
        self.world.insert(
            "ServerScriptService.TwinModule".into(),
            vec![
                script(
                    "ModuleScript",
                    "54312ab6-a00e-6fc0-0b30-90f900000a02",
                    "return 1\n",
                    true,
                ),
                script(
                    "ModuleScript",
                    "54312ab6-a00e-6fc0-0b30-90f900000a03",
                    "return 2\n",
                    true,
                ),
            ],
        );
    }

    /// Loads the world file, if there is one, as the next process of it, applies what the
    /// restart options do to a new process, and saves it.
    fn load_state(&mut self, state: Option<String>) {
        let Some(path) = state else {
            return;
        };
        self.state = Some(path.clone());
        if let Ok(text) = std::fs::read_to_string(&path) {
            let saved: Value = serde_json::from_str(&text).expect("parse the --state file");
            self.generation = saved["generation"].as_u64().unwrap_or(0) + 1;
            self.created = saved["created"].as_u64().unwrap_or(0) as usize;
            self.late = saved["late"].as_str().map(str::to_string);
            self.playing = saved["playing"].as_bool().unwrap_or(false);
            self.cameras = fake_capture::Cameras::load(&saved["cameras"]);
            self.changing = saved["changing"].as_array().map(|c| {
                let (start, until) = (c[0].as_bool(), c[1].as_u64());
                (start.expect("start or stop"), until.expect("a time"))
            });
            self.world = saved["world"]
                .as_object()
                .expect("the --state file's world")
                .iter()
                .map(|(path, list)| {
                    let list = list
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|i| Instance {
                            class: i["class"].as_str().unwrap().into(),
                            unique_id: i["unique_id"].as_str().unwrap().into(),
                            properties: i["properties"].as_object().unwrap().clone(),
                        })
                        .collect();
                    (path.clone(), list)
                })
                .collect();
        }
        if self.generation == 2 {
            if self.options.restart_new_unique_id
                && let Some(list) = self.world.get_mut(ROUND_TRIP)
            {
                list[0].unique_id = OTHER_ROUND_TRIP_ID.into();
                list[0]
                    .properties
                    .insert("UniqueId".into(), json!(OTHER_ROUND_TRIP_ID));
            }
            if self.options.edit_during_recovery
                && let Some(list) = self.world.get_mut(ROUND_TRIP)
            {
                list[0]
                    .properties
                    .insert("Transparency".into(), json!(PERSON_TRANSPARENCY));
            }
        }
        self.log(&format!("generation {}", self.generation));
        self.save();
    }

    /// Saves the world to the world file, if there is one.
    fn save(&self) {
        let Some(path) = &self.state else {
            return;
        };
        let world: Map<String, Value> = self
            .world
            .iter()
            .map(|(path, list)| {
                let list = list
                    .iter()
                    .map(|i| {
                        json!({
                            "class": i.class,
                            "unique_id": i.unique_id,
                            "properties": i.properties,
                        })
                    })
                    .collect();
                (path.clone(), Value::Array(list))
            })
            .collect();
        let saved = json!({
            "generation": self.generation,
            "created": self.created,
            "late": self.late,
            "playing": self.playing,
            "changing": self.changing,
            "cameras": self.cameras.save(),
            "world": world,
        });
        // Written whole, then renamed over the old file, so a process killed mid-save never
        // leaves the next one half a world.
        let partial = format!("{path}.{}.partial", std::process::id());
        std::fs::write(&partial, saved.to_string()).expect("write the --state file");
        // On Windows a rename over a file another process (a virus scanner, the indexer) has
        // just opened fails for a moment with "access denied"; try again for up to 2 s.
        let mut tries = 0;
        while let Err(err) = std::fs::rename(&partial, path) {
            tries += 1;
            assert!(tries < 40, "replace the --state file: {err}");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    /// The one Studio's `studio_id` in this process.
    fn studio_id(&self) -> &'static str {
        if self.options.restart_new_id && self.generation >= 2 {
            STUDIO_ID_2
        } else {
            STUDIO_ID
        }
    }

    /// Whether Studio's MCP server is "turned off" in this process (`no_studio_connected`).
    fn no_studio_connected(&self) -> bool {
        self.options.no_studio_connected
            || self.options.no_studio_connected_in == Some(self.generation)
            || self.off_for_this_call
            || (self.options.attach_on_cue
                && self.generation > 1
                && cues_given(self.log.as_deref()) == 0)
            || self
                .options
                .attach_after
                .is_some_and(|after| self.started.elapsed() < after)
    }

    fn log(&self, line: &str) {
        append(self.log.as_deref(), line);
    }

    fn logged(&self, line: &str) -> bool {
        self.log
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .is_some_and(|t| t.lines().any(|l| l == line))
    }

    fn send(&self, msg: Value) {
        let Some(held) = self.held.clone() else {
            return print(&msg);
        };
        let Some(until) = held.until else {
            return self.log(&format!("never answered {}", held.tool));
        };
        let log = self.log.clone();
        let wait = self.wait(until);
        std::thread::spawn(move || {
            wait();
            append(log.as_deref(), &format!("answered late {}", held.tool));
            print(&msg);
        });
    }

    /// What waits for `until`, on a thread of its own. Those that wait for a cue get them in the
    /// order they came here.
    fn wait(&self, until: Until) -> impl FnOnce() + Send + 'static {
        if matches!(until, Until::Cue) {
            self.cues.set(self.cues.get() + 1);
        }
        let (nth, log) = (self.cues.get(), self.log.clone());
        move || match until {
            Until::Later(wait) => std::thread::sleep(wait),
            Until::Cue => {
                while cues_given(log.as_deref()) < nth {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            }
        }
    }

    fn reply(&self, id: &Value, result: Value) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    /// Handles one message; `false` means exit now.
    fn handle(&mut self, msg: &Value) -> bool {
        let method = msg["method"].as_str().unwrap_or("");
        let id = &msg["id"];
        match method {
            "initialize" => {
                self.log("initialize");
                if let Some(wait) = self.options.slow_start {
                    std::thread::sleep(wait);
                }
                let version = msg["params"]["protocolVersion"]
                    .as_str()
                    .unwrap_or("2025-06-18");
                self.reply(
                    id,
                    json!({
                        "protocolVersion": version,
                        "capabilities": { "tools": { "listChanged": true } },
                        "serverInfo": { "name": "RobloxStudio", "version": "1.0.0" }
                    }),
                );
                // die_after_initialize: exit once initialize is answered.
                self.scenario != "die_after_initialize"
            }
            "notifications/initialized" | "notifications/cancelled" => true,
            "ping" => {
                self.reply(id, json!({}));
                true
            }
            "tools/list" => {
                self.log("tools/list");
                let nth = self.tool_calls.entry("tools/list".into()).or_default();
                *nth += 1;
                self.held = self.options.held("tools/list", *nth);
                let tools = self.tools();
                self.reply(id, json!({ "tools": tools }));
                self.held = None;
                true
            }
            "tools/call" => {
                let tool = msg["params"]["name"].as_str().unwrap_or("").to_string();
                self.log(&format!("tools/call {tool}"));
                let nth = self.tool_calls.entry(tool.clone()).or_default();
                *nth += 1;
                if let Some(until) = self.options.work_late(&tool, *nth) {
                    let (later, msg) = (self.later.clone(), msg.clone());
                    let wait = self.wait(until);
                    std::thread::spawn(move || {
                        wait();
                        let _ = later.send(Event::Late(msg));
                    });
                    return true;
                }
                self.held = self.options.held(&tool, *nth);
                let mut unreadable = self.options.unreadable.iter();
                if unreadable.any(|(n, named)| [*nth, EVERY].contains(n) && *named == tool) {
                    let content = json!([{ "type": "hologram", "shape": "cube" }]);
                    self.reply(id, json!({ "content": content }));
                    return true;
                }
                self.answer_call(msg)
            }
            _ if id.is_null() => true,
            _ => {
                self.send(json!({
                    "jsonrpc": "2.0", "id": id,
                    "error": { "code": -32601, "message": format!("Method not found: {method}") }
                }));
                true
            }
        }
    }

    /// Works out a call that `work_late` put off, now that its time has come.
    fn work(&mut self, msg: &Value) -> bool {
        let tool = msg["params"]["name"].as_str().unwrap_or("");
        self.log(&format!("worked late {tool}"));
        self.answer_call(msg)
    }

    /// Works out and answers one `tools/call`; `false` means exit now.
    fn answer_call(&mut self, msg: &Value) -> bool {
        let id = &msg["id"];
        let tool = msg["params"]["name"].as_str().unwrap_or("").to_string();
        let args = msg["params"]["arguments"].clone();
        let calls = self
            .log
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| t.lines().filter(|l| l.starts_with("tools/call ")).count())
            .unwrap_or(0);
        self.off_for_this_call = self.options.no_studio_connected_on_call == Some(calls);
        if self.options.die_on.as_deref() == Some(tool.as_str()) {
            return false;
        }
        if self.options.die_on_call == Some(calls) && !self.logged("died") {
            self.log("died");
            return false;
        }
        if let Some(delay) = self.options.slow_reply {
            std::thread::sleep(delay);
        }
        if tool == "script_read" {
            // Which arguments came, so tests can check no line range was ever sent.
            let keys: Vec<&String> = args
                .as_object()
                .map(|o| o.keys().collect())
                .unwrap_or_default();
            let keys: Vec<&str> = keys.iter().map(|k| k.as_str()).collect();
            let entire = &args["should_read_entire_file"];
            self.log(&format!(
                "script_read args {} entire={entire}",
                keys.join(",")
            ));
        }
        self.calls += 1;
        self.finish_changing();
        self.end_captures();
        let go_on = self.call(id, &tool, &args);
        self.held = None;
        self.save();
        go_on
    }

    /// The tool list this scenario serves, from the recorded list.
    fn tools(&self) -> Vec<Value> {
        let source = if self.scenario == "first_launch" {
            TOOLS_FIRST
        } else {
            TOOLS
        };
        let recorded: Value = serde_json::from_str(source).unwrap();
        let altered = self.scenario == "tools_changed"
            || (self.scenario == "list_changed" && self.sent_list_changed);
        recorded["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| !(self.scenario == "tool_missing" && t["name"] == "execute_luau"))
            .filter(|t| !(self.options.script_read_missing && t["name"] == "script_read"))
            .map(|t| {
                let mut t = t.as_object().unwrap().clone();
                // The fixtures keep a hash of each description, not its text.
                if let Some(hash) = t.remove("description_sha256") {
                    t.insert(
                        "description".into(),
                        json!(format!(
                            "Recorded description, SHA-256 {}",
                            hash.as_str().unwrap()
                        )),
                    );
                }
                if altered && t["name"] == "inspect_instance" {
                    let schema = t.get_mut("inputSchema").unwrap();
                    schema["properties"]["depth"] = json!({ "type": "integer" });
                    schema["required"] = json!(["path", "studio_id", "datamodel_type", "depth"]);
                }
                Value::Object(t)
            })
            .collect()
    }

    fn text_result(&self, id: &Value, is_error: bool, text: &str) {
        self.reply(
            id,
            json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }),
        );
    }

    fn call(&mut self, id: &Value, tool: &str, args: &Value) -> bool {
        match self.scenario.as_str() {
            "hang" => return true,
            "die_mid_call" if !self.logged("died") => {
                self.log("died");
                return false;
            }
            "garbage_then_exit" => {
                let mut out = std::io::stdout().lock();
                let _ = writeln!(out, "this is not JSON-RPC");
                let _ = out.flush();
                return false;
            }
            "garbage" => {
                let mut out = std::io::stdout().lock();
                let _ = writeln!(out, "this is not JSON-RPC {{");
                let _ = out.flush();
            }
            "replay" => {
                let replay = self.replay.as_ref().expect("--replay file");
                let replies = replay["replies"].as_array().unwrap();
                let pick = replies
                    .iter()
                    .find(|r| r["tool"] == tool)
                    .or(replies.first())
                    .expect("a recorded reply");
                let text = pick["text"].as_str().unwrap().to_string();
                self.text_result(id, pick["is_error"].as_bool().unwrap(), &text);
                return true;
            }
            _ => {}
        }
        let is_write = tool == "execute_luau"
            && args["code"]
                .as_str()
                .is_some_and(|c| c.starts_with("-- betterstudio:set_properties"));
        if is_write {
            self.log("luau set_properties");
            let first = self.generation == 1;
            match self.scenario.as_str() {
                "write_hang" => return true,
                "write_dies" => return false,
                "write_dies_before_apply" if first => return false,
                "write_lands_late" if first => {
                    self.late = args["code"].as_str().map(str::to_string);
                    self.save();
                    return false;
                }
                "write_applies_then_hangs" | "write_applies_then_dies" if first => {
                    // Studio applied it; its answer never arrives.
                    let _ = self.answer(tool, args);
                    self.save();
                    return self.scenario == "write_applies_then_hangs";
                }
                _ => {}
            }
        }
        if let Some(port) = self.options.relay
            && tool == "execute_luau"
            && let Some(code) = args["code"].as_str()
            && code.starts_with("-- betterstudio:import_")
        {
            self.log("luau import");
            let answer = relay(port, args["studio_id"].as_str().unwrap_or(""), code);
            match answer["then"].as_str() {
                Some("answer") => {
                    let is_error = answer["is_error"] == true;
                    self.text_result(id, is_error, answer["text"].as_str().unwrap());
                }
                Some("silence") => {}
                _ => return false,
            }
            return true;
        }
        let is_tests = tool == "execute_luau"
            && args["code"]
                .as_str()
                .is_some_and(|c| c.starts_with("-- betterstudio:run_tests"));
        if is_tests {
            self.log("luau run_tests");
            if self.generation == 1 && self.playtest("hang") {
                return true;
            }
            if self.generation == 1 && self.playtest("die") {
                return false;
            }
        }
        if tool == "start_stop_play" {
            let start = args["is_start"].as_bool() == Some(true);
            self.log(if start {
                "asked to start"
            } else {
                "asked to stop"
            });
            if self.generation == 1 && !start && self.playtest("stop_hangs") {
                return true;
            }
            if self.generation == 1 && start {
                let (hangs, dies) = (self.playtest("start_hangs"), self.playtest("start_dies"));
                if hangs || dies {
                    // Studio got it and carries it out; the answer never comes.
                    self.change(true);
                    self.save();
                    return hangs;
                }
            }
        }
        let (is_error, text) = self.answer(tool, args);
        if tool == "screen_capture" && !is_error {
            let pictures = self.pictures();
            self.reply(id, json!({ "content": pictures, "isError": false }));
            return true;
        }
        if tool == "script_read"
            && !is_error
            && text.is_empty()
            && self.options.script_read_no_content
        {
            // An empty script's other possible "no output at all": no content item.
            self.reply(id, json!({ "content": [], "isError": false }));
        } else {
            self.text_result(id, is_error, &text);
        }
        if self.scenario == "list_changed" && !self.sent_list_changed {
            self.sent_list_changed = true;
            // At once, also when the answer to this call is held back.
            print(&json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }));
        }
        true
    }

    fn unknown_id_text() -> String {
        let recorded: Value = serde_json::from_str(UNKNOWN_ID).unwrap();
        recorded["replies"][0]["text"].as_str().unwrap().to_string()
    }

    fn studio_listed(&self) -> bool {
        match self.scenario.as_str() {
            "no_studios" => false,
            // Listed, then gone for one list (0.2 case A), then back with the same id.
            "studio_toggle" => self.list_calls != 2,
            _ => true,
        }
    }

    fn answer(&mut self, tool: &str, args: &Value) -> (bool, String) {
        if self.no_studio_connected() {
            if self.options.attach_after.is_some() {
                self.log(&format!("not attached {tool}"));
            }
            return if tool == "list_roblox_studios" {
                (false, r#"{"studios":[]}"#.into())
            } else {
                (true, NO_STUDIO_TEXT.into())
            };
        }
        if tool == "list_roblox_studios" {
            let quiet = std::time::Duration::from_millis(600);
            if self.playtest("person_stops_later")
                && self.last_stop.is_some_and(|at| at.elapsed() >= quiet)
            {
                self.playing = false;
            }
            self.list_calls += 1;
            if !self.studio_listed() {
                return (false, r#"{"studios":[]}"#.into());
            }
            let recorded: Value = serde_json::from_str(LIST_STUDIOS).unwrap();
            let text = recorded["replies"][0]["text"].as_str().unwrap();
            let text = text.replace(STUDIO_ID, self.studio_id());
            let mut listed: Value = serde_json::from_str(&text).unwrap();
            let studio = &mut listed["studios"][0];
            // A window opened from a file says which (recorded on both systems).
            studio["file"] = json!(self.place_name());
            studio["persistedToCloud"] = json!(self.options.cloud);
            if self.playing {
                let recorded: Value =
                    serde_json::from_str(&recorded_playtest("list_play").1).unwrap();
                for field in ["mode", "state"] {
                    studio[field] = recorded["studios"][0][field].clone();
                }
            }
            if self.scenario == "not_fixture" {
                studio["name"] = json!("MyGame");
            }
            if self.silent() {
                let recorded: Value =
                    serde_json::from_str(&recorded_overlap("list_while_starting").1).unwrap();
                let mut silent = recorded["studios"][0].clone();
                for field in ["id", "name"] {
                    silent[field] = studio[field].clone();
                }
                if self.playtest("frozen") || self.playtest("freezes") {
                    silent.as_object_mut().unwrap().remove("responsive");
                }
                *studio = silent;
            }
            if self.playtest("unsaid") {
                studio.as_object_mut().unwrap().remove("persistedToCloud");
            }
            if self.playtest("loading") {
                *studio = json!({ "id": studio["id"], "name": null, "mode": "Unavailable" });
            }
            if self.playtest("start_page") {
                *studio = json!({
                    "id": studio["id"],
                    "mode": "Unavailable",
                    "name": null,
                    "state": "Place is not open",
                });
            }
            if self.options.two_studios {
                let studios = listed["studios"].as_array_mut().unwrap();
                studios.push(studios[0].clone());
                studios[1]["id"] = json!(STUDIO_ID_2);
                if self.playtest("other_silent") {
                    studios[1] =
                        json!({ "id": STUDIO_ID_2, "name": "MyGame", "responsive": false });
                }
                if self.playtest("other_unsaid") {
                    let other = studios[1].as_object_mut().unwrap();
                    other.remove("persistedToCloud");
                }
                if self.playtest("other_in_edit") {
                    studios[1]["mode"] = json!("Edit");
                }
                if self.playtest("other_loading") {
                    studios[1] = json!({ "id": STUDIO_ID_2, "name": null, "mode": "Unavailable" });
                }
            }
            return (false, listed.to_string());
        }
        let sid = args["studio_id"].as_str().unwrap_or("");
        let open = sid == self.studio_id() || (self.options.two_studios && sid == STUDIO_ID_2);
        if !open || self.scenario == "no_studios" || self.cameras.closed {
            return (true, Self::unknown_id_text());
        }
        if matches!(
            tool,
            "inspect_instance" | "search_game_tree" | "script_read" | "start_stop_play"
        ) {
            // The sync tool moves files into Studio before Studio answers.
            self.sync_now(false);
        }
        // BetterStudio's reads must name the place itself. This text is the fake's own: what Studio
        // says to a read without its required `datamodel_type` in Edit mode isn't recorded.
        if matches!(
            tool,
            "inspect_instance" | "search_game_tree" | "script_read"
        ) && args["datamodel_type"] != "Edit"
        {
            return (
                true,
                format!("The fake server got no datamodel_type Edit for {tool}"),
            );
        }
        if tool == "script_read" {
            self.script_reads += 1;
            self.person_edits_now();
        }
        match tool {
            "inspect_instance" => self.inspect(args["path"].as_str().unwrap_or("")),
            "search_game_tree" => self.search(args),
            "execute_luau" => {
                let code = args["code"].as_str().unwrap_or("");
                if code.starts_with("-- betterstudio:capture") {
                    return self.capture_step(code, args["datamodel_type"].as_str());
                }
                match args["datamodel_type"].as_str() {
                    Some("Server") if !self.playing => recorded_playtest("server_in_edit"),
                    Some("Server") => self.server_luau(code),
                    _ => self.luau(code),
                }
            }
            "start_stop_play" => self.start_stop_play(args["is_start"].as_bool() == Some(true)),
            "script_read" => self.script_read(args),
            "screen_capture" => self.screen_capture(args),
            "get_studio_state" if self.capture("other_view") => (
                false,
                "- Current Studio Mode: Play\n- Available DataModels: Client, Server\n- Focused DataModel in the viewport: Server".into(),
            ),
            "get_studio_state" if self.playing => {
                let listed: Value =
                    serde_json::from_str(&recorded_playtest("list_play").1).unwrap();
                (
                    false,
                    listed["studios"][0]["state"].as_str().unwrap().into(),
                )
            }
            "get_studio_state" => (
                false,
                "- Current Studio Mode: Edit\n- Available DataModels: Edit\n- Focused DataModel in the viewport: Edit".into(),
            ),
            _ => (true, format!("The fake server has no answer for {tool}")),
        }
    }

    fn find(&self, path: &str) -> Option<(&String, &Vec<Instance>)> {
        // inspect_instance matches paths without regard to case.
        self.world
            .iter()
            .find(|(p, _)| p.eq_ignore_ascii_case(path))
    }

    fn instance_json(&self, path: &str, inst: &Instance) -> Value {
        let children: Vec<Value> = self
            .world
            .iter()
            .filter(|(p, _)| parent_of(p) == Some(path))
            .flat_map(|(p, v)| {
                v.iter()
                    .map(move |i| json!({ "path": p, "className": i.class }))
            })
            .collect();
        let mut out = json!({
            "path": path,
            "name": path.rsplit('.').next().unwrap(),
            "className": inst.class,
            "uniqueId": inst.unique_id,
            "children": {
                "immediateChildren": children,
                "totalDescendants": children.len(),
                "childrenCount": children.len()
            },
            "properties": inst.properties
        });
        // The instance at RoundTrip changing under a write: n is this inspect's number.
        let n = self.inspects.get(path).copied().unwrap_or(0);
        if path == ROUND_TRIP {
            let other_id = "54312ab6-a00e-6fc0-0b30-90f9000008f0";
            match self.scenario.as_str() {
                "write_recreated" if n >= 2 => out["uniqueId"] = json!(other_id),
                "write_readback_other" if n >= 3 => out["uniqueId"] = json!(other_id),
                "write_class_changed" if n >= 2 => out["className"] = json!("MeshPart"),
                "no_unique_id" => {
                    let o = out.as_object_mut().unwrap();
                    o.remove("uniqueId");
                    o["properties"].as_object_mut().unwrap().remove("UniqueId");
                }
                _ => {}
            }
        }
        out
    }

    fn inspect(&mut self, path: &str) -> (bool, String) {
        let not_found = || {
            // Recorded (0.2 case D): isError false, and the text isn't JSON.
            (
                false,
                format!("Error: Could not find any instances at path '{path}'"),
            )
        };
        if let Some((from, to)) = &self.options.renamed
            && path == to
            && let Some(part) = self.world.remove(from)
        {
            self.world.insert(to.clone(), part);
        }
        let Some((found, _)) = self.find(path) else {
            return not_found();
        };
        let found = found.clone();
        let n = {
            let n = self.inspects.entry(found.clone()).or_default();
            *n += 1;
            *n
        };
        let gone = match self.scenario.as_str() {
            "write_instance_gone" => n >= 2,
            "write_readback_gone" => n >= 3,
            _ => false,
        };
        if gone && found == ROUND_TRIP {
            return not_found();
        }
        if n == 2
            && found == ROUND_TRIP
            && let Some(code) = self.late.take()
        {
            // `write_lands_late`: the cut-off write lands now, after an early readback.
            let _ = self.set_properties(&code);
            self.log("late write landed");
        }
        let edits: Vec<(String, Value)> = self
            .options
            .person_edits_at
            .iter()
            .filter(|(at, path, _, _)| *at == n && *path == found)
            .map(|(_, _, property, value)| (property.clone(), value.clone()))
            .collect();
        for (property, value) in edits {
            // `person_edit_at`: a person set this property in Studio just before this inspect.
            let props = &mut self.world.get_mut(&found).unwrap()[0].properties;
            props.insert(property.clone(), value);
            self.log(&format!("person edited {found} {property}"));
        }
        if self.scenario == "changing_values" && found == "Workspace.Baseplate" && n >= 2 {
            // Someone else changed it in Studio.
            let props = &mut self.world.get_mut(&found).unwrap()[0].properties;
            props.insert("Transparency".into(), json!(0.5));
            props.insert("Size".into(), json!("2048, 20, 2048"));
            props.insert("CFrame.Position".into(), json!("0, -6, 0"));
        }
        let list: Vec<Value> = self.world[&found]
            .iter()
            .map(|i| self.instance_json(&found, i))
            .collect();
        if list.len() == 1 || self.scenario != "twins_matches" {
            // Only one of several: not what Studio does (it returns every match, see
            // `twins_matches`), kept so the tree-search check stays covered.
            (false, list[0].to_string())
        } else {
            // What Studio answers (macOS run 1, `tests/fixtures/replies/inspect-twins-macos.json`).
            let n = list.len();
            let answer = json!({
                "note": format!("Multiple instances found with path '{found}'. All {n} matches are included below."),
                "count": n,
                "totalFound": n,
                "matches": list,
            });
            (false, answer.to_string())
        }
    }

    /// `script_read` as the 1.6 diagnostic recorded it (D1, D2): a line range with the
    /// whole-file flag (true by default) is refused with the recorded text; a missing path and a
    /// non-script get the recorded errors; a path naming several instances silently reads the
    /// first, as Studio did; a script's source comes back line-numbered.
    fn script_read(&self, args: &Value) -> (bool, String) {
        let path = args["target_file"].as_str().unwrap_or("");
        let entire = args["should_read_entire_file"].as_bool().unwrap_or(true);
        let ranged = args.get("start_line_one_indexed").is_some()
            || args.get("end_line_one_indexed_inclusive").is_some();
        if entire && ranged {
            let recorded: Value = serde_json::from_str(SCRIPT_READ_RANGE).unwrap();
            return (
                true,
                recorded["replies"][0]["text"].as_str().unwrap().into(),
            );
        }
        if !entire {
            return (true, "The fake server reads only whole scripts".into());
        }
        let Some((_, found)) = self.find(path) else {
            return (
                true,
                format!("{READ_FILE_TOOL}:55: Script not found at path: {path}"),
            );
        };
        let first = &found[0];
        if !SCRIPT_CLASSES.contains(&first.class.as_str()) {
            return (
                true,
                format!(
                    "{READ_FILE_TOOL}:59: Object at path is not a script type. Found: {}",
                    first.class
                ),
            );
        }
        let source = first.properties["Source"].as_str().unwrap_or("");
        let failing = self
            .options
            .script_read_fail_from
            .is_some_and(|n| self.script_reads >= n);
        if self.scenario == "script_read_unnumbered" || failing {
            // A format change: the source with no line numbers.
            return (false, source.into());
        }
        (false, number_lines(source))
    }

    fn search(&self, args: &Value) -> (bool, String) {
        let path = args["path"].as_str().unwrap_or("");
        let depth = args["max_depth"].as_u64().unwrap_or(3) as usize;
        let start = if path.is_empty() { "Workspace" } else { path };
        // search_game_tree's paths are case-sensitive.
        let Some(root) = self.world.get(start) else {
            return (
                false,
                format!("Error: Could not find instance at path '{start}'"),
            );
        };
        let keywords: Vec<String> = args["keywords"]
            .as_str()
            .unwrap_or("")
            .split([',', ' '])
            .filter(|k| !k.is_empty())
            .map(str::to_lowercase)
            .collect();
        let mut out = vec![json!({
            "name": start.rsplit('.').next().unwrap(),
            "className": root[0].class,
            "fullPath": start,
            "parentName": parent_of(start).map(|p| p.rsplit('.').next().unwrap()).unwrap_or("Game"),
        })];
        let base = start.split('.').count();
        for (p, instances) in &self.world {
            let Some(rest) = p.strip_prefix(start).and_then(|r| r.strip_prefix('.')) else {
                continue;
            };
            if p.split('.').count() - base > depth || rest.is_empty() {
                continue;
            }
            let name = p.rsplit('.').next().unwrap();
            if !keywords.is_empty() && !keywords.iter().any(|k| name.to_lowercase().contains(k)) {
                continue;
            }
            for i in instances {
                out.push(json!({
                    "name": name,
                    "className": i.class,
                    "fullPath": p,
                    "parentName": parent_of(p).unwrap().rsplit('.').next().unwrap(),
                }));
            }
        }
        (false, Value::Array(out).to_string())
    }

    fn luau(&mut self, code: &str) -> (bool, String) {
        let first = code.lines().next().unwrap_or("");
        if first.contains("betterstudio:probe") {
            let recorded: Value = serde_json::from_str(PROBE).unwrap();
            let probe: Value =
                serde_json::from_str(recorded["replies"][0]["text"].as_str().unwrap()).unwrap();
            let marker = self.marker();
            if self.playtest("person_plays") {
                self.log("a person pressed Play");
                self.playing = true;
            }
            if self.scenario == "not_fixture" {
                let answer = json!({
                    "template": "probe/1",
                    "build": probe["studioVersion"],
                    "place_name": self.place_name(),
                    "is_edit": true,
                });
                return (false, answer.to_string());
            }
            let answer = json!({
                "template": "probe/1",
                "build": probe["studioVersion"],
                "place_name": self.place_name(),
                "is_edit": probe["isEditDataModel"],
                "fixture_marker": marker,
            });
            return (false, answer.to_string());
        }
        if first.contains("betterstudio:set_properties") {
            return self.set_properties(code);
        }
        if first.contains("betterstudio:inspect_rig") {
            return self.inspect_rig(code);
        }
        (
            true,
            "The fake server doesn't run Luau; only the adapter's templates get an answer".into(),
        )
    }
}

/// Milliseconds since 1970.
fn now_ms() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.unwrap().as_millis() as u64
}

/// A reply of roadmap 1.9's playtest recording, by its `field`: `isError` and the text.
fn recorded_playtest(field: &str) -> (bool, String) {
    recorded_reply(PLAYTEST, field)
}

/// A reply of its overlap recording.
fn recorded_overlap(field: &str) -> (bool, String) {
    recorded_reply(OVERLAPS, field)
}

fn recorded_reply(file: &str, field: &str) -> (bool, String) {
    let recorded: Value = serde_json::from_str(file).unwrap();
    let reply = recorded["replies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["field"] == field)
        .unwrap_or_else(|| panic!("no recorded playtest reply {field}"));
    (
        reply["is_error"].as_bool().unwrap(),
        reply["text"].as_str().unwrap().to_string(),
    )
}

/// The playtest (roadmap 1.9, decision 0013).
impl Fake {
    /// Whether the scenario carries `playtest=<what>`.
    fn playtest(&self, what: &str) -> bool {
        self.options.playtest.iter().any(|p| p == what)
    }

    /// The open file's name.
    fn place_name(&self) -> String {
        if self.scenario == "not_fixture" {
            return "MyGame.rbxl".into();
        }
        let recorded: Value = serde_json::from_str(PROBE).unwrap();
        let probe: Value =
            serde_json::from_str(recorded["replies"][0]["text"].as_str().unwrap()).unwrap();
        let copy = probe["gameName"].as_str().unwrap();
        self.options.place.clone().unwrap_or_else(|| copy.into())
    }

    /// What `Workspace.BetterStudioFixture` holds.
    fn marker(&self) -> Value {
        match &self.options.marker {
            Some(marker) => json!(marker),
            None => self.world["Workspace.BetterStudioFixture"][0].properties["Value"].clone(),
        }
    }

    /// Whether Studio doesn't answer for its list now.
    fn silent(&self) -> bool {
        let late_in_a_start = self
            .changing
            .is_some_and(|(start, until)| start && until <= now_ms() + self.options.start_ms / 2);
        let lists = self.tool_calls.get("list_roblox_studios");
        let froze = self.playtest("freezes") && lists.is_some_and(|n| *n > 1);
        late_in_a_start || froze || self.playtest("silent") || self.playtest("frozen")
    }

    /// Studio begins a start or a stop, which takes `start_ms` or `stop_ms`.
    fn change(&mut self, start: bool) {
        let takes = match start {
            true => self.options.start_ms,
            false => self.options.stop_ms,
        };
        self.changing = Some((start, now_ms() + takes));
        self.finish_changing();
    }

    /// Ends a start or a stop whose time has come.
    fn finish_changing(&mut self) {
        let Some((start, _)) = self.changing.filter(|(_, until)| now_ms() >= *until) else {
            return;
        };
        self.changing = None;
        if self.playing != start {
            self.playing = start;
            self.log(if start {
                "play started"
            } else {
                "play stopped"
            });
        }
    }

    fn start_stop_play(&mut self, start: bool) -> (bool, String) {
        if !start {
            self.last_stop = Some(std::time::Instant::now());
        }
        if start && self.playtest("person_starting") {
            self.log("a person pressed Play");
            self.playing = true;
            return recorded_overlap("start_while_starting");
        }
        match (start, self.changing) {
            (true, Some((true, _))) => return recorded_overlap("start_while_starting"),
            (false, Some((true, _))) => return recorded_overlap("stop_while_starting"),
            (_, Some((false, _))) => return recorded_overlap("start_while_stopping"),
            (_, None) => {}
        }
        if start && self.playtest("never_starts") {
            return (true, "The fake Studio didn't start the playtest".into());
        }
        if !start && self.playing && self.playtest("stop_fails") {
            return (true, "The fake Studio didn't stop the playtest".into());
        }
        if start || !self.playtest("stop_ignored") {
            self.change(start);
        }
        if start {
            // Studio answers a start once it is done.
            std::thread::sleep(std::time::Duration::from_millis(self.options.start_ms));
            self.finish_changing();
        }
        recorded_playtest(if start { "start" } else { "stop" })
    }

    /// A chunk in the Server data model of the running playtest: only the run_tests template.
    fn server_luau(&mut self, code: &str) -> (bool, String) {
        if !code.starts_with("-- betterstudio:run_tests") {
            return (
                true,
                "The fake server runs only the run_tests template in Server".into(),
            );
        }
        let answer = |mut v: Value| {
            v["template"] = json!("run_tests/1");
            (false, v.to_string())
        };
        if self.playtest("person_stops") {
            self.playing = false;
            self.log("play stopped by a person");
            return recorded_playtest("ended");
        }
        if !self
            .marker()
            .as_str()
            .is_some_and(|m| m.starts_with("fixture-place/"))
        {
            return recorded_playtest("not_a_fixture");
        }
        if self.playtest("no_runner") {
            return recorded_playtest("no_runner");
        }
        if self.playtest("runner_errors") {
            let error = "ServerStorage.UnitTest.RunUnitTest:58: attempt to index nil with 'Name'";
            return answer(json!({ "ok": false, "error": error }));
        }
        let lines = if self.playtest("none") {
            Vec::new()
        } else {
            let source = self.world[DOOR_LOGIC][0].properties["Source"].as_str();
            door_logic_tests(source.unwrap_or(""))
        };
        let run = lines.len();
        let failed = lines.iter().filter(|l| !l.starts_with("[PASS] ")).count();
        let passed = run - failed + usize::from(self.playtest("bad_counts"));
        let marked = !self.playtest("unmarked");
        let lines = if marked { lines } else { Vec::new() };
        answer(json!({
            "ok": true, "run": run, "passed": passed, "failed": failed,
            "marked": marked, "lines": lines,
        }))
    }
}

/// The lines the fixture's runner prints for `FixtureDoorLogic_Test`'s five tests against
/// `source`, judged from its text: enough to tell the fixture's own script, the bug the 1.9 loop
/// plants (`<` for `<=`) and a script that doesn't load apart.
fn door_logic_tests(source: &str) -> Vec<String> {
    let case = |name: &str, passes: bool, why: &str| {
        if passes {
            format!("[PASS] FixtureDoorLogic_Test > {name}")
        } else {
            let at = "ServerStorage.UnitTest.Cases.FixtureDoorLogic_Test";
            format!("[FAIL] FixtureDoorLogic_Test > {name} | {at}:32: {why}")
        }
    };
    if !source.trim_end().ends_with("return FixtureDoorLogic") {
        let why = "Requested module experienced an error while loading";
        return vec![format!("[FAIL] FixtureDoorLogic_Test > (loading) | {why}")];
    }
    let within = source.contains("<= maxDistance");
    vec![
        case(
            "openCFrame lifts the door and keeps its rotation",
            source.contains("closed + Vector3.new(0, liftStuds, 0)"),
            "expected 12 within 1e-05, got 4",
        ),
        case(
            "openCFrame rejects a non-positive lift",
            source.contains("liftStuds <= 0"),
            "expected an error, but none was raised",
        ),
        case(
            "canUse allows the boundary distance",
            within,
            "expected a truthy value, got false",
        ),
        case(
            "canUse refuses just outside the distance",
            within || source.contains("< maxDistance"),
            "expected a falsy value, got true",
        ),
        case(
            "canUse refuses a missing player position",
            source.contains("playerPosition == nil"),
            "attempt to perform arithmetic (sub) on nil and Vector3",
        ),
    ]
}

impl Fake {
    /// The write template's answer, from its parameters (the JSON in the long bracket).
    fn set_properties(&mut self, code: &str) -> (bool, String) {
        let answer = |mut v: Value| {
            v["template"] = json!("set_properties/2");
            (false, v.to_string())
        };
        if self.scenario == "write_garbage" {
            return (false, "this is not the template's JSON".into());
        }
        let Some(params) = long_bracket_param(code) else {
            return answer(json!({ "refused": { "reason": "bad_parameters" } }));
        };
        if let Some(reason) = self.scenario.strip_prefix("write_refuses_") {
            return answer(json!({ "refused": { "reason": reason } }));
        }
        let path = params["path"].as_str().unwrap_or("").to_string();
        let steps = params["steps"].as_array().cloned().unwrap_or_default();
        let Some(found) = self.world.get(&path) else {
            return answer(json!({ "refused": { "reason": "not_found" } }));
        };
        if found.len() > 1 {
            return answer(json!({ "refused": { "reason": "ambiguous" } }));
        }
        if found[0].class != params["class_name"].as_str().unwrap_or("") {
            return answer(json!({ "refused": { "reason": "class_mismatch" } }));
        }
        // Step 2: a baseline that differs from the world is a conflict.
        let conflicts: Vec<Value> = steps
            .iter()
            .filter_map(|step| {
                let base = step.get("baseline")?;
                let property = step["property"].as_str()?;
                let live = live_form(property, base, &found[0].properties)?;
                (!same(base, &live)).then(|| json!({ "property": property, "live": live }))
            })
            .collect();
        if !conflicts.is_empty() && self.scenario != "write_conflict" {
            return answer(json!({ "conflict": conflicts }));
        }
        match self.scenario.as_str() {
            "write_no_steps" => {
                let out: Vec<Value> = steps
                    .iter()
                    .map(|s| json!({ "property": s["property"], "status": "not_reached" }))
                    .collect();
                return answer(json!({ "steps": out, "recording": "studio" }));
            }
            "write_conflict" => {
                let property = steps[0]["property"].clone();
                return answer(json!({ "conflict": [{ "property": property, "live": 0.75 }] }));
            }
            "write_studio_gone" => return (true, Self::unknown_id_text()),
            "write_recording_unavailable" => {
                return answer(json!({ "refused": { "reason": "recording_unavailable" } }));
            }
            _ => {}
        }
        let fail_at = match self.scenario.as_str() {
            "write_first_fails" => Some(0),
            "write_partial" => Some(1),
            _ => None,
        };
        let mut out = Vec::new();
        let mut stopped = false;
        let mut applied = 0;
        for (i, step) in steps.iter().enumerate() {
            let property = step["property"].as_str().unwrap_or("").to_string();
            if stopped {
                out.push(json!({ "property": property, "status": "not_reached" }));
                continue;
            }
            let exists = self.world[&path][0].properties.contains_key(&property)
                || self.world[&path][0]
                    .properties
                    .contains_key(&format!("{property}.Position"));
            if fail_at == Some(i) || !exists {
                stopped = true;
                // The text Studio gave for a missing member (0.2 case E), for this instance.
                let error = format!("{property} is not a valid member of Part \"{path}\"");
                out.push(json!({ "property": property, "status": "failed", "error": error }));
                continue;
            }
            applied += 1;
            let value = step["value"].clone();
            if self.scenario != "write_readback_mismatch" {
                let props = &mut self.world.get_mut(&path).unwrap()[0].properties;
                for (k, v) in inspect_form(&property, &value) {
                    props.insert(k, v);
                }
            }
            out.push(json!({ "property": property, "status": "applied", "readback": value }));
        }
        // Studio's MCP server holds every execute_luau call in its own recording (macOS run 1),
        // so the template uses that one; `write_no_wrapper` stands for a server without it.
        let recording = if self.scenario != "write_no_wrapper" {
            "studio"
        } else if applied > 0 {
            "own_committed"
        } else {
            "own_cancelled"
        };
        answer(json!({ "steps": out, "recording": recording }))
    }
}

/// The options a scenario may add, comma-separated, to any other scenario (roadmap 1.6 plan,
/// Phase 4.3): `sync_delay_ms=<n>`, `sync_never`, `studio_edit=<path>` (repeatable),
/// `studio_edit_at=<n>:<path>` (repeatable), `script_read_fail_from=<n>`,
/// `script_read_missing` and `script_read_no_content`; and roadmap 1.7's restart options (see the
/// header).
#[derive(Default)]
struct Options {
    /// `relay=<port>`: where the import templates are really run (`mock_studio.rs`).
    relay: Option<u16>,
    delay: Option<std::time::Duration>,
    never: bool,
    studio_edits: Vec<String>,
    /// `studio_edit_at=<n>:<path>`: (n, path).
    studio_edits_at: Vec<(usize, String)>,
    script_read_fail_from: Option<usize>,
    script_read_missing: bool,
    script_read_no_content: bool,
    /// Roadmap 1.7's restart options (see the header).
    restart_new_id: bool,
    restart_new_unique_id: bool,
    edit_during_recovery: bool,
    down_in: Option<u64>,
    no_studio_connected: bool,
    no_studio_connected_in: Option<u64>,
    no_studio_connected_on_call: Option<usize>,
    die_on_call: Option<usize>,
    slow_reply: Option<std::time::Duration>,
    attach_after: Option<std::time::Duration>,
    /// `attach_on_cue` (roadmap 1.10).
    attach_on_cue: bool,
    /// `two_studios` (roadmap 1.10).
    two_studios: bool,
    /// `die_on=<tool>` (roadmap 1.10).
    die_on: Option<String>,
    /// `renamed=<path>:<new path>` (roadmap 1.10).
    renamed: Option<(String, String)>,
    /// `person_edit_at=<n>:<path>:<property>=<value>` (roadmap 1.11): (n, path, property, value).
    person_edits_at: Vec<(usize, String, String, Value)>,
    /// `answer_late` and `never_answer` (roadmap 1.10): (n, what to do with that answer).
    held: Vec<(usize, Held)>,
    /// `work_late=<n>:<tool>:<ms>` (roadmap 1.10).
    work_late: Vec<(usize, String, Until)>,
    /// `sync_on_cue` (roadmap 1.10).
    sync_on_cue: bool,
    /// `answer_unreadable=<n>:<tool>` (roadmap 1.10).
    unreadable: Vec<(usize, String)>,
    slow_start: Option<std::time::Duration>,
    /// `playtest=<what>` (roadmap 1.9, see the header).
    playtest: Vec<String>,
    /// `capture=<what>` (roadmap 2A, see `fake_capture.rs`).
    capture: Vec<String>,
    /// `rig=<what>` (roadmap 2A, see `fake_rig.rs`).
    rig: Vec<String>,
    /// `place=<name>` (roadmap 1.9).
    place: Option<String>,
    /// `marker=<text>` (roadmap 1.9).
    marker: Option<String>,
    /// `cloud` (roadmap 1.9).
    cloud: bool,
    /// `start_ms=<n>` and `stop_ms=<n>` (roadmap 1.9).
    start_ms: u64,
    stop_ms: u64,
}

impl Options {
    /// What the `nth` call of `tool` waits for before it is worked out, when an option names it.
    fn work_late(&self, tool: &str, nth: usize) -> Option<Until> {
        self.work_late
            .iter()
            .find(|(n, named, _)| *n == nth && named == tool)
            .map(|(_, _, until)| *until)
    }

    /// What to do with the answer to the `nth` call of `tool`, when an option names it.
    fn held(&self, tool: &str, nth: usize) -> Option<Held> {
        self.held
            .iter()
            .find(|(n, held)| (*n == nth || *n == EVERY) && held.tool == tool)
            .map(|(_, held)| held.clone())
    }

    /// Splits `scenario` into its first other part (`normal` if none) and the sync options.
    fn parse(scenario: &str) -> (String, Options) {
        let mut options = Options::default();
        let mut rest = Vec::new();
        for part in scenario.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            if let Some(ms) = part.strip_prefix("sync_delay_ms=") {
                let ms = ms.parse().expect("sync_delay_ms=<milliseconds>");
                options.delay = Some(std::time::Duration::from_millis(ms));
            } else if part == "attach_on_cue" {
                options.attach_on_cue = true;
            } else if part == "two_studios" {
                options.two_studios = true;
            } else if let Some(tool) = part.strip_prefix("die_on=") {
                options.die_on = Some(tool.into());
            } else if let Some(paths) = part.strip_prefix("renamed=") {
                let (from, to) = paths.split_once(':').expect("renamed=<path>:<new path>");
                options.renamed = Some((from.into(), to.into()));
            } else if part == "sync_on_cue" {
                options.sync_on_cue = true;
            } else if part == "sync_never" {
                options.never = true;
            } else if let Some(path) = part.strip_prefix("studio_edit=") {
                options.studio_edits.push(path.to_string());
            } else if let Some(at) = part.strip_prefix("studio_edit_at=") {
                let (n, path) = at.split_once(':').expect("studio_edit_at=<n>:<path>");
                let n = n.parse().expect("studio_edit_at=<n>:<path>");
                options.studio_edits_at.push((n, path.to_string()));
            } else if let Some(n) = part.strip_prefix("script_read_fail_from=") {
                let n = n.parse().expect("script_read_fail_from=<n>");
                options.script_read_fail_from = Some(n);
            } else if part == "script_read_missing" {
                options.script_read_missing = true;
            } else if part == "script_read_no_content" {
                options.script_read_no_content = true;
            } else if part == "restart_same_id" {
                // The default: every process lists the same studio_id.
            } else if part == "restart_new_id" {
                options.restart_new_id = true;
            } else if part == "restart_new_unique_id" {
                options.restart_new_unique_id = true;
            } else if part == "edit_during_recovery" {
                options.edit_during_recovery = true;
            } else if let Some(n) = part.strip_prefix("down_in=") {
                options.down_in = Some(n.parse().expect("down_in=<n>"));
            } else if part == "no_studio_connected" {
                options.no_studio_connected = true;
            } else if let Some(n) = part.strip_prefix("no_studio_connected_in=") {
                options.no_studio_connected_in =
                    Some(n.parse().expect("no_studio_connected_in=<n>"));
            } else if let Some(n) = part.strip_prefix("no_studio_connected_on_call=") {
                options.no_studio_connected_on_call =
                    Some(n.parse().expect("no_studio_connected_on_call=<n>"));
            } else if let Some(n) = part.strip_prefix("die_on_call=") {
                options.die_on_call = Some(n.parse().expect("die_on_call=<n>"));
            } else if let Some(ms) = part.strip_prefix("slow_reply_ms=") {
                let ms = ms.parse().expect("slow_reply_ms=<milliseconds>");
                options.slow_reply = Some(std::time::Duration::from_millis(ms));
            } else if let Some(at) = part.strip_prefix("person_edit_at=") {
                let usage = "person_edit_at=<n>:<path>:<property>=<value>";
                let (n, rest) = at.split_once(':').expect(usage);
                let (path, edit) = rest.split_once(':').expect(usage);
                let (property, value) = edit.split_once('=').expect(usage);
                let value = match value.parse::<f64>() {
                    Ok(x) => json!(x),
                    Err(_) => json!(value.replace(';', ", ")),
                };
                options.person_edits_at.push((
                    n.parse().expect(usage),
                    path.to_string(),
                    property.to_string(),
                    value,
                ));
            } else if let Some(at) = part.strip_prefix("answer_late=") {
                let usage = "answer_late=<n>:<tool>:<milliseconds or cue>";
                let mut fields = at.split(':');
                let mut field = || fields.next().expect(usage);
                let (n, tool, until) = (field(), field().to_string(), field());
                let until = Some(Until::parse(until).expect(usage));
                options
                    .held
                    .push((nth(n).expect(usage), Held { tool, until }));
            } else if let Some(at) = part.strip_prefix("work_late=") {
                let usage = "work_late=<n>:<tool>:<milliseconds or cue>";
                let mut fields = at.split(':');
                let mut field = || fields.next().expect(usage);
                let (n, tool, until) = (field(), field().to_string(), field());
                let until = Until::parse(until).expect(usage);
                options
                    .work_late
                    .push((n.parse().expect(usage), tool, until));
            } else if let Some(ms) = part.strip_prefix("slow_start_ms=") {
                let ms = ms.parse().expect("slow_start_ms=<milliseconds>");
                options.slow_start = Some(std::time::Duration::from_millis(ms));
            } else if let Some(at) = part.strip_prefix("never_answer=") {
                let usage = "never_answer=<n>:<tool>";
                let (n, tool) = at.split_once(':').expect(usage);
                let tool = tool.to_string();
                options
                    .held
                    .push((nth(n).expect(usage), Held { tool, until: None }));
            } else if let Some(at) = part.strip_prefix("answer_unreadable=") {
                let usage = "answer_unreadable=<n>:<tool>";
                let (n, tool) = at.split_once(':').expect(usage);
                options
                    .unreadable
                    .push((nth(n).expect(usage), tool.to_string()));
            } else if let Some(ms) = part.strip_prefix("attach_after_ms=") {
                let ms = ms.parse().expect("attach_after_ms=<milliseconds>");
                options.attach_after = Some(std::time::Duration::from_millis(ms));
            } else if let Some(what) = part.strip_prefix("playtest=") {
                options.playtest.push(what.to_string());
            } else if let Some(what) = part.strip_prefix("capture=") {
                options.capture.push(what.to_string());
            } else if let Some(what) = part.strip_prefix("rig=") {
                options.rig.push(what.to_string());
            } else if let Some(name) = part.strip_prefix("place=") {
                options.place = Some(name.to_string());
            } else if let Some(text) = part.strip_prefix("marker=") {
                options.marker = Some(text.to_string());
            } else if let Some(port) = part.strip_prefix("relay=") {
                options.relay = Some(port.parse().expect("relay=<port>"));
            } else if part == "cloud" {
                options.cloud = true;
            } else if let Some(ms) = part.strip_prefix("start_ms=") {
                options.start_ms = ms.parse().expect("start_ms=<milliseconds>");
            } else if let Some(ms) = part.strip_prefix("stop_ms=") {
                options.stop_ms = ms.parse().expect("stop_ms=<milliseconds>");
            } else {
                rest.push(part);
            }
        }
        let scenario = rest.first().copied().unwrap_or("normal").to_string();
        (scenario, options)
    }
}

/// The fake sync tool: a project folder and which file each script's source comes from.
struct SyncTool {
    /// The project folder, canonicalised. The fake reads no file outside it.
    project: std::path::PathBuf,
    scripts: Vec<SyncedScript>,
}

struct SyncedScript {
    studio_path: String,
    /// Relative to the project folder, with `/`.
    file: String,
    class: String,
    run_context: Option<String>,
    enabled: bool,
}

/// What a person typing in Studio puts at the top of a script (`studio_edit`).
const STUDIO_EDIT_LINE: &str = "-- edited in Studio by a person\n";

impl Fake {
    /// Reads the sync mapping `file`: `{"project": "<folder>", "scripts": [{"studio_path",
    /// "file", "class_name", "run_context"?, "enabled"?}]}`. `file` is relative to the project
    /// folder. A mapping it can't read is logged (`sync mapping unreadable: …`) and the fake runs
    /// without a sync tool. Then syncs once, as a sync tool already running when Studio opened.
    fn start_sync(&mut self, file: &str) {
        match read_mapping(file) {
            Ok(tool) => {
                self.sync = Some(tool);
                self.log("sync started");
                self.sync_now(true);
            }
            Err(why) => self.log(&format!("sync mapping unreadable: {why}")),
        }
    }

    /// Moves each mapped file's current bytes into its script, as Script Sync or Rojo would:
    /// creating the script (and missing folders above it) if the file is new, leaving Studio as
    /// it was if the file is absent. `initial` is the sync at start, which ignores `sync_never`,
    /// `sync_on_cue` and `sync_delay_ms`; after it, `sync_never` moves nothing, `sync_on_cue`
    /// nothing before the test's first cue, and `sync_delay_ms=<n>` a file only `n` ms after its
    /// modification time. A `studio_edit` script gets
    /// [`STUDIO_EDIT_LINE`] above its file's text once, then no longer follows the file.
    fn sync_now(&mut self, initial: bool) {
        let Some(tool) = self.sync.take() else {
            return;
        };
        let cue = self.options.sync_on_cue && cues_given(self.log.as_deref()) == 0;
        if initial || !(self.options.never || cue) {
            for script in &tool.scripts {
                self.sync_one(&tool.project, script, initial);
            }
        }
        self.sync = Some(tool);
    }

    /// A person's `studio_edit_at` edits due at this `script_read`: [`STUDIO_EDIT_LINE`] goes
    /// at the top of what the script holds now, and the script stops following its file.
    fn person_edits_now(&mut self) {
        let due: Vec<String> = self
            .options
            .studio_edits_at
            .iter()
            .filter(|(n, _)| *n == self.script_reads)
            .map(|(_, path)| path.clone())
            .collect();
        for path in due {
            let Some(found) = self.world.get_mut(&path) else {
                continue;
            };
            let source = found[0]
                .properties
                .get("Source")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            found[0].properties.insert(
                "Source".into(),
                json!(format!("{STUDIO_EDIT_LINE}{source}")),
            );
            self.edited.insert(path.clone());
            self.log(&format!("studio edited {path}"));
        }
    }

    fn sync_one(&mut self, project: &std::path::Path, script: &SyncedScript, initial: bool) {
        if self.edited.contains(&script.studio_path) {
            return;
        }
        let path = match inside(project, &script.file) {
            Err(()) => {
                self.log(&format!("sync refused {}", script.file));
                return;
            }
            // No file: Studio stays as it was.
            Ok(None) => return,
            Ok(Some(path)) => path,
        };
        let Ok(meta) = std::fs::metadata(&path) else {
            return;
        };
        if let (Some(delay), false) = (self.options.delay, initial) {
            let age = meta
                .modified()
                .ok()
                .and_then(|m| std::time::SystemTime::now().duration_since(m).ok())
                .unwrap_or_default();
            if age < delay {
                return;
            }
        }
        let Ok(bytes) = std::fs::read(&path) else {
            return;
        };
        let mut source = String::from_utf8_lossy(&bytes).into_owned();
        if self.options.studio_edits.contains(&script.studio_path) {
            source = format!("{STUDIO_EDIT_LINE}{source}");
            self.edited.insert(script.studio_path.clone());
        }
        self.deliver(script, source);
    }

    /// Puts `source` into the script at the mapped path, creating it (and Folders above it)
    /// if it isn't there. An instance already there keeps its class: a mapping can point at a
    /// script of another class, as a person's place can.
    fn deliver(&mut self, script: &SyncedScript, source: String) {
        let path = script.studio_path.clone();
        if let Some(existing) = self.world.get_mut(&path) {
            existing[0]
                .properties
                .insert("Source".into(), json!(source));
            self.log(&format!("sync delivered {path}"));
            return;
        }
        let mut ancestor = path.as_str();
        while let Some(parent) = parent_of(ancestor) {
            if !self.world.contains_key(parent) {
                let id = self.next_id();
                let class = if parent.contains('.') {
                    "Folder"
                } else {
                    parent
                };
                self.world.insert(
                    parent.to_string(),
                    vec![Instance {
                        class: class.into(),
                        unique_id: id,
                        properties: Map::new(),
                    }],
                );
            }
            ancestor = parent;
        }
        let id = self.next_id();
        let mut properties = Map::from_iter([
            ("Source".to_string(), json!(source)),
            ("UniqueId".to_string(), json!(id)),
        ]);
        if script.class != "ModuleScript" {
            properties.insert("Enabled".into(), json!(script.enabled));
            properties.insert("Disabled".into(), json!(!script.enabled));
        }
        if script.class == "Script" {
            let rc = script.run_context.as_deref().unwrap_or("Legacy");
            properties.insert("RunContext".into(), json!(format!("Enum.RunContext.{rc}")));
        }
        self.world.insert(
            path.clone(),
            vec![Instance {
                class: script.class.clone(),
                unique_id: id,
                properties,
            }],
        );
        self.log(&format!("sync delivered {path}"));
    }

    fn next_id(&mut self) -> String {
        self.created += 1;
        format!(
            "54312ab6-a00e-6fc0-0b30-90f900000{:03x}",
            0xb00 + self.created
        )
    }
}

fn read_mapping(file: &str) -> Result<SyncTool, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("can't read it: {e}"))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("not JSON: {e}"))?;
    let project = v["project"].as_str().ok_or("no project folder")?;
    let project = std::fs::canonicalize(project).map_err(|e| format!("project folder: {e}"))?;
    let mut scripts = Vec::new();
    for entry in v["scripts"].as_array().ok_or("no scripts list")? {
        let field = |k: &str| entry[k].as_str().map(str::to_string);
        scripts.push(SyncedScript {
            studio_path: field("studio_path").ok_or("a script without studio_path")?,
            file: field("file").ok_or("a script without file")?,
            class: field("class_name").ok_or("a script without class_name")?,
            run_context: field("run_context"),
            enabled: entry["enabled"].as_bool().unwrap_or(true),
        });
    }
    Ok(SyncTool { project, scripts })
}

/// `file` under `project`, with links followed, if it exists (`Ok(None)` if it doesn't). `Err`
/// for a name that isn't relative, holds `..`, or leads outside `project` once links are
/// followed, so the fake never reads outside the folder the test named.
fn inside(project: &std::path::Path, file: &str) -> Result<Option<std::path::PathBuf>, ()> {
    use std::path::Component;
    let relative = std::path::Path::new(file);
    if file.is_empty()
        || !relative
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(());
    }
    match std::fs::canonicalize(project.join(relative)) {
        Ok(real) if real.starts_with(project) => Ok(Some(real)),
        Ok(_) => Err(()),
        Err(_) => Ok(None),
    }
}

/// The world's value of `name` in the JSON form of `baseline` (as the template reads it): a
/// `Vector3` or `Color3` from `"x, y, z"`, a `CFrame` from `<name>.Position` and
/// `<name>.Rotation`, anything else as stored.
fn live_form(name: &str, baseline: &Value, props: &Map<String, Value>) -> Option<Value> {
    let numbers = |key: &str| -> Option<Vec<f64>> {
        props[key]
            .as_str()?
            .split(',')
            .map(|p| p.trim().parse().ok())
            .collect()
    };
    let at = |key: String| props.contains_key(&key).then_some(key);
    match baseline.get("type").and_then(Value::as_str) {
        Some("Vector3") => {
            let [x, y, z] = numbers(&at(name.into())?)?.try_into().ok()?;
            Some(json!({ "type": "Vector3", "x": x, "y": y, "z": z }))
        }
        Some("Color3") => {
            let [r, g, b] = numbers(&at(name.into())?)?.try_into().ok()?;
            Some(json!({ "type": "Color3", "r": r, "g": g, "b": b }))
        }
        Some("CFrame") => {
            let position = numbers(&at(format!("{name}.Position"))?)?;
            let rotation = numbers(&at(format!("{name}.Rotation"))?)?;
            Some(json!({ "type": "CFrame", "position": position, "rotation": rotation }))
        }
        _ => props.get(name).cloned(),
    }
}

/// The template's `same`: numbers within a relative 1e-6, objects and arrays member by member.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            (x - y).abs() <= 1e-6 * 1f64.max(x.abs()).max(y.abs())
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

/// The JSON document between the template's long brackets on its `local PARAMS = ` line.
fn long_bracket_param(code: &str) -> Option<Value> {
    let line = code.lines().find(|l| l.starts_with("local PARAMS = "))?;
    let rest = line.strip_prefix("local PARAMS = [")?;
    let level = rest.chars().take_while(|c| *c == '=').count();
    let eq = "=".repeat(level);
    let inner = rest.strip_prefix(&format!("{eq}["))?;
    let inner = inner.strip_suffix(&format!("]{eq}]"))?;
    serde_json::from_str(inner).ok()
}

/// A value in the template's JSON form as inspect_instance writes it (vectors as "x, y, z", a
/// CFrame split into .Position and .Rotation).
fn inspect_form(name: &str, value: &Value) -> Vec<(String, Value)> {
    let join = |xs: Vec<&Value>| {
        xs.iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match value["type"].as_str() {
        Some("Vector3") => vec![(
            name.into(),
            json!(join(vec![&value["x"], &value["y"], &value["z"]])),
        )],
        Some("Color3") => vec![(
            name.into(),
            json!(join(vec![&value["r"], &value["g"], &value["b"]])),
        )],
        Some("CFrame") => vec![
            (
                format!("{name}.Position"),
                json!(join(value["position"].as_array().unwrap().iter().collect())),
            ),
            (
                format!("{name}.Rotation"),
                json!(join(value["rotation"].as_array().unwrap().iter().collect())),
            ),
        ],
        _ => vec![(name.into(), value.clone())],
    }
}

/// A script's source as `script_read` shows it (1.6 diagnostic, D1): each line's number
/// right-aligned in six columns, `→`, the line's text; lines joined with LF. An empty source is
/// no output at all (Rik's live run, macOS, 2026-12-16, Q2).
fn number_lines(source: &str) -> String {
    if source.is_empty() {
        return String::new();
    }
    source
        .split('\n')
        .enumerate()
        .map(|(i, line)| format!("{:>6}\u{2192}{line}", i + 1))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The inverse of [`number_lines`], for the recorded replies the fake is seeded from.
fn strip_line_numbers(text: &str) -> String {
    text.split('\n')
        .enumerate()
        .map(|(i, line)| {
            line.strip_prefix(&format!("{:>6}\u{2192}", i + 1))
                .expect("a recorded line-numbered reply")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn parent_of(path: &str) -> Option<&str> {
    path.rsplit_once('.').map(|(p, _)| p)
}
