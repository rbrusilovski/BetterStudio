//! Tools through both front doors and a real daemon (roadmap 2A), with the test-only `test.tool`,
//! which runs the toolkit's stubborn program. What the tests of the core and the toolkit already
//! cover isn't repeated: here it is that an agent can find and run a tool from either side, gets
//! the same answer, can tell how it ended, and leaves nothing running.

mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use betterstudio_core::tools::test_tool::{
    FILE_BYTES, PIDS_VAR, PROGRAM_VAR, SECONDS_VAR, TIME_SECONDS,
};
use betterstudio_protocol::AccessLevel;
use betterstudio_protocol::digest::sha256_hex;
use betterstudio_toolkit::blender::sandbox::Sandbox;
use betterstudio_toolkit::blender::{choice_file, write_choice};
use serde_json::{Value, json};
use support::*;
use tempfile::TempDir;

const LIMIT: Duration = Duration::from_secs(TIME_SECONDS as u64);
/// How long after its limit a tool's programs may still be there.
const GONE_WITHIN: Duration = Duration::from_secs(5);
/// The most bytes of an answer.
const MOST: usize = 32 * 1024;

/// A daemon with `test.tool`, and a project to run it in.
struct World {
    env: Env,
    project: TempDir,
    pids: PathBuf,
}

impl World {
    fn new() -> Self {
        let mut env = Env::new();
        let pids = env.base().join("pids");
        env.set(PROGRAM_VAR, env!("CARGO_BIN_EXE_betterstudio-cli-stubborn"));
        env.set(PIDS_VAR, &pids);
        let project = project(AccessLevel::ReadOnly);
        std::fs::write(project.path().join("small file é.bin"), "12345").unwrap();
        let big = vec![0; FILE_BYTES as usize + 1];
        std::fs::write(project.path().join("big.bin"), big).unwrap();
        Self { env, project, pids }
    }

    /// With a tool that may take longer than these tests do, so nothing in them ends by its limit.
    fn long() -> Self {
        let mut world = Self::new();
        world.env.set(SECONDS_VAR, "60");
        world
    }

    /// Starts `test.tool` in the `hang` mode from the command line, and waits for its programs.
    fn hang(&self) -> (Going, Vec<u32>) {
        let going = self.env.start(&self.args(HANG, &["--json"]));
        (going, self.pids())
    }

    /// As [`Self::hang`], as request `id` of an MCP client.
    fn hang_in(&self, mcp: &mut RawMcp, id: u64) -> Vec<u32> {
        mcp.request(id, "tools/call", tool_call(HANG, json!({})));
        self.pids()
    }

    /// `betterstudio tool run test.tool --json`.
    fn run(&self, input: &Value) -> Run {
        self.env.cli(&self.args(&input.to_string(), &["--json"]))
    }

    fn args<'a>(&'a self, input: &'a str, more: &[&'a str]) -> Vec<&'a str> {
        let folder = self.project.path().to_str().unwrap();
        let mut args = vec!["tool", "run", "test.tool", "--input", input];
        args.extend(["--project", folder]);
        args.extend(more);
        args
    }

    /// Waits until the stubborn program has written its process ID and the second one's.
    fn pids(&self) -> Vec<u32> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Ok(text) = std::fs::read_to_string(&self.pids) {
                let pids: Vec<u32> = text.split(' ').map(|p| p.parse().unwrap()).collect();
                assert_eq!(pids.len(), 2, "{text}");
                return pids;
            }
            assert!(Instant::now() < deadline, "the program never started");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Whether the stubborn program with this ID from [`Self::pids`] still runs. It holds a lock on its
    /// `.alive` file until it exits. The ID alone can't tell on Windows, which may still list a
    /// finished program for a moment, or have given its ID to a new one. It is asked about as well,
    /// because Windows may let go of a finished program's lock a little late.
    fn runs(&self, pid: u32) -> bool {
        let alive = format!("{}.{pid}.alive", self.pids.display());
        let alive = std::fs::File::open(alive).expect("the program made its .alive file");
        match alive.try_lock_shared() {
            Ok(()) => false,
            Err(std::fs::TryLockError::WouldBlock) => process_exists(pid),
            Err(std::fs::TryLockError::Error(err)) => panic!("check the .alive file: {err}"),
        }
    }
}

/// The input of a run that never ends by itself.
const HANG: &str = r#"{"mode":"hang"}"#;

/// What an MCP client sends to run `test.tool`.
fn tool_call(input: &str, meta: Value) -> Value {
    let input: Value = serde_json::from_str(input).unwrap();
    let arguments = json!({ "operation": "test.tool", "input": input });
    json!({ "name": "tools", "arguments": arguments, "_meta": meta })
}

/// Checks that the programs are gone within [`GONE_WITHIN`] of `since`, and that a next run can
/// write its own process IDs.
fn gone(world: &World, pids: &[u32], since: Instant) {
    while pids.iter().any(|pid| world.runs(*pid)) {
        assert!(since.elapsed() < GONE_WITHIN, "still running: {pids:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::fs::remove_file(&world.pids).unwrap();
}

/// How a run ended, told from what a front door gave alone, as `toolkit/README.md` says.
fn ending(given: &Value) -> &'static str {
    let status = given["status"].as_str();
    let code = match status {
        Some(_) => given["errors"][0]["code"].as_str(),
        None => given["error"]["code"].as_str(),
    };
    match (status, code) {
        (Some("succeeded"), None) => "finished",
        (Some("failed"), Some("timeout")) => "timed out",
        (Some("failed") | None, Some("cancelled")) => "cancelled",
        (Some("failed"), Some("internal")) => "broke",
        (
            Some("failed") | None,
            Some(
                "invalid_request"
                | "path_outside_project"
                | "permission_denied"
                | "approval_required"
                | "capability_unavailable"
                | "unknown_operation"
                | "unsupported_version",
            ),
        ) => "refused",
        _ => "not known",
    }
}

#[test]
fn tools_are_listed_and_described_on_both_sides() {
    let world = World::new();
    let _daemon = Foreground::start(&world.env);
    let env = &world.env;

    let list = env.cli(&["tool", "list", "--json"]);
    assert_eq!(list.code, 0, "{list:?}");
    let list = list.json();
    let tools = list["operations"].as_array().unwrap();
    let names: Vec<_> = tools.iter().map(|tool| &tool["name"]).collect();
    let tools_only = [
        "asset.check",
        "asset.import",
        "asset.import_by_hand",
        "knowledge.check",
        "mesh.inspect",
        "rig.inspect",
        "studio.capture",
        "test.tool",
    ];
    assert_eq!(names, tools_only, "only the tools");
    assert!(env.cli(&["tool", "list"]).stdout.contains("test.tool v7"));

    let described = env.cli(&["tool", "describe", "test.tool", "--json"]);
    assert_eq!(described.code, 0, "{described:?}");
    let described = described.json();
    assert_eq!(&described, tools.last().unwrap());
    let text = env.cli(&["tool", "describe", "test.tool"]).stdout;
    for said in [
        "test.tool v7",
        "side effects: read_only",
        "stubborn_program: The test's own program.",
        "test_pids: The program writes its process IDs to a file.",
        "saved_answers:",
        "3 s to finish; files up to 1000 bytes; answers up to 32768 bytes",
        "input schema:",
        "output schema:",
    ] {
        assert!(text.contains(said), "{said}: {text}");
    }

    // `tool` is only for tools; `op` has them all.
    for command in ["describe", "run"] {
        let run = env.cli_in(
            Some(world.project.path()),
            &["tool", command, "daemon.status", "--json"],
        );
        assert_eq!(run.code, 2, "{run:?}");
        assert!(run.stdout.contains("not a tool"), "{run:?}");
    }

    runtime().block_on(async {
        let mcp = env.mcp(world.project.path(), &[]).await;
        let listed = mcp.tools().await;
        let tool = listed.iter().find(|t| t.name == "tools").expect("tools");
        assert_eq!(
            tool.annotations.as_ref().unwrap().read_only_hint,
            Some(true)
        );
        let description = tool.description.as_ref().unwrap();
        assert!(description.contains("test.tool"), "{description}");
        let one = json!({ "operation": "test.tool" });
        let result = mcp.call("describe_operation", one).await;
        let whole = support::text(&result);
        for said in ["test.tool v7", "stubborn_program", "saved_answers", "3 s"] {
            assert!(whole.contains(said), "{said}: {whole}");
        }
        assert_eq!(structured(&result), described);
        mcp.close().await;
    });
}

/// Without a Blender, `mesh.inspect` says so on both sides, and other tools work. The rest of it is
/// tested in `core/tests/mesh_inspect.rs`.
#[test]
fn mesh_inspect_says_what_to_do_without_a_blender() {
    let mut world = World::new();
    // A home where the person chose a Blender that is gone, so one that is installed doesn't count.
    let home = tempfile::tempdir().unwrap();
    let gone = home.path().join("gone");
    write_choice(&choice_file(home.path()), &gone).unwrap();
    for name in ["HOME", "USERPROFILE"] {
        world.env.set(name, home.path());
    }
    let _daemon = Foreground::start(&world.env);
    std::fs::write(world.project.path().join("a.blend"), "BLENDER").unwrap();
    let folder = world.project.path().to_str().unwrap();
    let input = json!({ "file": "a.blend" });
    let text = input.to_string();
    let args = [
        "tool",
        "run",
        "mesh.inspect",
        "--project",
        folder,
        "--input",
        &text,
        "--json",
    ];
    let run = world.env.cli(&args);
    assert_eq!(run.code, 7, "{run:?}");
    let given = run.json();
    assert_eq!(ending(&given), "refused");
    let message = given["errors"][0]["message"].as_str().unwrap();
    assert!(message.contains("betterstudio blender use"), "{message}");
    assert_eq!(world.run(&json!({ "mode": "say", "letters": 1 })).code, 0);
    runtime().block_on(async {
        let mcp = world.env.mcp(world.project.path(), &[]).await;
        let call = json!({ "operation": "mesh.inspect", "input": input });
        assert_eq!(structured(&mcp.call("tools", call).await), given);
        mcp.close().await;
    });
}

/// Whether Blender ran in a sandbox is said on both sides, in answers, errors and reused answers.
#[test]
fn mesh_inspect_says_on_both_sides_which_sandbox_there_was() {
    let mut world = World::new();
    let home = tempfile::tempdir().unwrap();
    // On the same disk as the stand-in, so that a link will do.
    let blender = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let stand_in = env!("CARGO_BIN_EXE_betterstudio-cli-fake-blender");
    let program = if cfg!(target_os = "macos") {
        // In an app, as macOS's sandbox wants it, and a copy: a file with two names is let in by only one.
        let program = blender.path().join("Blender.app/Contents/MacOS/Blender");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::copy(stand_in, &program).unwrap();
        program
    } else if cfg!(windows) {
        // The sandbox may read this folder, as it may Program Files. Not a link, which would open the file it
        // is linked to as well.
        let may_read = "*S-1-15-2-2:(OI)(CI)RX";
        let granted = std::process::Command::new("icacls.exe")
            .arg(blender.path())
            .args(["/grant", may_read])
            .output();
        assert!(granted.unwrap().status.success());
        let program = blender.path().join("blender.exe");
        std::fs::copy(stand_in, &program).unwrap();
        program
    } else {
        let program = blender.path().join("blender.exe");
        std::fs::hard_link(stand_in, &program).unwrap();
        program
    };
    let set = |name: &str, text: &str| std::fs::write(program.with_file_name(name), text).unwrap();
    set("version", "Blender 5.2.5 LTS\n\tbuild hash: aaaa\n");
    let scene = json!({ "found": {
        "scene": "Scene", "other_scenes": [], "in_no_scene": [],
        "units": { "system": "METRIC", "scale_length": 1.0, "length_unit": "METERS" },
        "objects": [], "object_types": {}, "modifier_types": {},
    }});
    set("result.json", &scene.to_string());
    write_choice(&choice_file(home.path()), &program).unwrap();
    for name in ["HOME", "USERPROFILE"] {
        world.env.set(name, home.path());
    }
    let _daemon = Foreground::start(&world.env);
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/blender/nested_parents.blend"
    );
    std::fs::copy(fixture, world.project.path().join("a.blend")).unwrap();
    let folder = world.project.path().to_str().unwrap();
    let ask = |input: &Value| {
        let text = input.to_string();
        let args = [
            "tool",
            "run",
            "mesh.inspect",
            "--project",
            folder,
            "--input",
            &text,
            "--json",
        ];
        world.env.cli(&args).json()
    };
    let label = Sandbox::of_this_system().label();
    let warned = |given: &Value| {
        if label.on {
            assert_eq!(given["warnings"], json!([]), "{given}");
            return;
        }
        let first = given["warnings"][0]["message"].as_str().unwrap();
        assert!(first.contains("without a sandbox"), "{given}");
        assert!(first.ends_with("strangers."), "it is cut off: {first}");
    };
    let is_reused = |given: &Value| given["output"]["reused"] == json!(true);

    runtime().block_on(async {
        let mcp = world.env.mcp(world.project.path(), &[]).await;
        let ask_mcp = async |input: &Value| {
            let call = json!({ "operation": "mesh.inspect", "input": input });
            structured(&mcp.call("tools", call).await)
        };
        // A new answer from each side, and then each again.
        let inputs = [
            json!({ "file": "a.blend" }),
            json!({ "file": "a.blend", "objects": ["x"] }),
        ];
        let given = [
            ask(&inputs[0]),
            ask_mcp(&inputs[1]).await,
            ask(&inputs[1]),
            ask_mcp(&inputs[0]).await,
        ];
        for given in &given {
            assert_eq!(given["status"], "succeeded", "{given}");
            assert_eq!(
                given["output"]["answer"]["sandbox"],
                json!(label),
                "{given}"
            );
            warned(given);
        }
        assert_eq!(given.each_ref().map(is_reused), [false, false, true, true]);

        set("crash", "");
        let input = json!({ "file": "a.blend", "uv_coordinates": true });
        for given in [ask(&input), ask_mcp(&input).await] {
            let details = &given["errors"][0]["details"];
            assert_eq!(details["reason"], "blender_crashed", "{given}");
            assert_eq!(details["sandbox"], json!(label), "{given}");
            warned(&given);
        }
        mcp.close().await;
    });
}

/// Which Blender runs is the person's choice, so the command that sets it needs a terminal, and
/// nothing is started or written without one.
#[test]
fn only_a_person_in_a_terminal_chooses_the_blender() {
    let mut env = Env::new();
    let home = tempfile::tempdir().unwrap();
    for name in ["HOME", "USERPROFILE"] {
        env.set(name, home.path());
    }
    let program = env!("CARGO_BIN_EXE_betterstudio-cli-stubborn");
    for more in [&[][..], &["--json"]] {
        let run = env.cli(&[&["blender", "use", program], more].concat());
        assert_eq!(run.code, 2, "{run:?}");
        let said = format!("{}{}", run.stdout, run.stderr);
        assert!(said.contains("only works in a terminal"), "{said}");
    }
    assert!(!choice_file(home.path()).exists());
}

#[test]
fn both_sides_give_the_same_answer_and_say_how_it_ended() {
    let world = World::new();
    let _daemon = Foreground::start(&world.env);
    let cases = [
        // (input, how it ends, the CLI's exit code, what the text says)
        (json!({ "mode": "say", "letters": 3 }), "finished", 0, "xxx"),
        (
            json!({ "mode": "say", "file": "small file é.bin" }),
            "finished",
            0,
            "\"file_bytes\": 5",
        ),
        (json!({ "mode": "leave" }), "finished", 0, "left"),
        (json!({ "mode": "sing" }), "refused", 2, "`mode`"),
        (json!({}), "refused", 2, "`mode` is missing"),
        (
            json!({ "mode": "say", "letters": 1_000_001 }),
            "refused",
            2,
            "`letters` must be at most",
        ),
        (
            json!({ "mode": "hang", "file": "../x" }),
            "refused",
            2,
            "`file`: path refused",
        ),
        (
            json!({ "mode": "hang", "file": "big.bin" }),
            "refused",
            2,
            "`file` names a file of 1001 bytes",
        ),
        (json!({ "mode": "crash" }), "broke", 1, "it broke"),
        (json!({ "mode": "hang" }), "timed out", 1, "3 s limit"),
        (
            json!({ "mode": "say", "letters": 500_000 }),
            "finished",
            0,
            ".betterstudio/answers/test.tool-",
        ),
        // Just small enough to be given: many times longer if it were indented carelessly.
        (
            json!({ "mode": "say", "letters": 31_000 }),
            "finished",
            0,
            "xxx",
        ),
    ];
    runtime().block_on(async {
        let mcp = world.env.mcp(world.project.path(), &[]).await;
        for (input, ends, exit, says) in cases {
            let _ = std::fs::remove_file(&world.pids);
            let started = Instant::now();
            let run = world.run(&input);
            // Time for the tool's limit and for its programs to be gone, checked below.
            assert!(started.elapsed() < LIMIT + GONE_WITHIN, "{input}");
            assert_eq!(run.code, exit, "{input}: {run:?}");
            let envelope = run.json();
            assert_eq!(ending(&envelope), ends, "{input}: {envelope}");
            assert_eq!(envelope["operation"]["version"], 7);
            assert!(run.stdout.trim_end().len() <= MOST, "{input}");
            // A refused run never started the program.
            let started = world.pids.exists();
            assert_eq!(
                started,
                input["mode"] == "hang" && ends == "timed out" || input["mode"] == "leave"
            );
            if started {
                for pid in world.pids() {
                    assert!(!world.runs(pid), "{input}: {pid} is still running");
                }
            }

            let _ = std::fs::remove_file(&world.pids);
            let call = json!({ "operation": "test.tool", "input": input });
            let result = mcp.call("tools", call).await;
            assert_eq!(structured(&result), envelope, "{input}");
            if started {
                for pid in world.pids() {
                    assert!(!world.runs(pid), "{input}: {pid} is still running");
                }
            }
            assert_eq!(result.is_error, Some(ends != "finished"), "{input}");
            let text = text(&result);
            assert!(text.contains(says), "{says}: {text}");
            assert!(text.len() <= MOST, "{input}: {} bytes", text.len());

            let saved = &envelope["output"]["saved"];
            if input["letters"] == 500_000 {
                let path = world.project.path().join(saved["path"].as_str().unwrap());
                let bytes = std::fs::read(path).unwrap();
                assert_eq!(saved["bytes"], bytes.len() as u64);
                assert_eq!(saved["sha256"], sha256_hex(&bytes));
                let answer: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(answer["said"].as_str().unwrap().len(), 500_000);
            } else {
                assert!(saved.is_null(), "{input}: {envelope}");
            }
        }
        mcp.close().await;
    });
    // `op run` is another way to the same tool.
    let folder = world.project.path().to_str().unwrap();
    let input = r#"{"mode":"say","letters":3}"#;
    let op = ["op", "run", "test.tool", "--json", "--input", input];
    let op = world.env.cli(&[&op[..], &["--project", folder]].concat());
    assert_eq!(
        op.json(),
        world.run(&serde_json::from_str(input).unwrap()).json()
    );
}

/// Programs are stopped at the limit; a tool's own work in the daemon can't be. It still never
/// comes back as finished, and nobody waits for it for long.
#[test]
fn a_tool_that_works_past_its_limit_is_timed_out() {
    let world = World::new();
    let _daemon = Foreground::start(&world.env);
    // The first ends by itself a little late, the second long after anyone waits.
    for seconds in [4, 20] {
        let started = Instant::now();
        let run = world.run(&json!({ "mode": "work", "seconds": seconds }));
        let took = started.elapsed();
        assert_eq!(run.code, 1, "{run:?}");
        assert_eq!(ending(&run.json()), "timed out", "{run:?}");
        let slack = Duration::from_secs(3);
        assert!(took < LIMIT + GONE_WITHIN + slack, "{seconds}: {took:?}");
    }
    let next = world.run(&json!({ "mode": "say", "letters": 1 }));
    assert_eq!(ending(&next.json()), "finished", "{next:?}");
}

/// What a program left behind where nothing finds it: an answer that may be cut short is no answer,
/// and a whole one says that something may still run, whatever else there is to say.
#[cfg(unix)]
#[test]
fn a_program_that_leaves_its_group_is_reported() {
    let world = World::new();
    let _daemon = Foreground::start(&world.env);
    let lost = world.run(&json!({ "mode": "escape" }));
    assert_eq!(lost.code, 1, "{lost:?}");
    let lost = lost.json();
    assert_eq!(ending(&lost), "broke", "{lost}");
    let details = &lost["errors"][0]["details"];
    assert_eq!(details["reason"], "result_lost");
    assert_eq!(details["all_gone"], false);

    let whole = world.run(&json!({ "mode": "escape_quietly", "warnings": 30 }));
    let whole = whole.json();
    assert_eq!(whole["output"]["answer"]["said"], "whole", "{whole}");
    let first = whole["warnings"][0]["message"].as_str().unwrap();
    assert!(first.contains("may still be running"), "{whole}");

    // The same program, and then the tool itself works past its limit.
    let late = world.run(&json!({ "mode": "escape_quietly", "seconds": 4 }));
    let late = late.json();
    assert_eq!(ending(&late), "timed out", "{late}");
    assert_eq!(late["errors"][0]["details"]["all_gone"], false, "{late}");

    // The same program, and then another, which leaves nothing behind itself.
    for (mode, ends) in [("hang", "timed out"), ("crash", "broke")] {
        let run = world.run(&json!({ "first": "escape_quietly", "mode": mode }));
        let run = run.json();
        assert_eq!(ending(&run), ends, "{run}");
        let error = &run["errors"][0];
        assert_eq!(error["details"]["all_gone"], false, "{run}");
        let message = error["message"].as_str().unwrap();
        assert!(message.contains("didn't confirm"), "{run}");
        assert!(!message.contains("with everything it started"), "{run}");
    }
    let after = world.run(&json!({ "first": "escape_quietly", "mode": "say", "letters": 1 }));
    let after = after.json();
    assert_eq!(ending(&after), "finished", "{after}");
    let warnings = after["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{after}");
    let first = warnings[0]["message"].as_str().unwrap();
    assert!(first.contains("may still be running"), "{after}");
}

/// A front door refuses some runs itself, in its own shape. Run again, they are refused again, so
/// they must not read as "not known".
#[test]
fn what_a_front_door_refuses_itself_reads_as_refused() {
    let world = World::new();
    let _daemon = Foreground::start(&world.env);
    for input in ["{broken", "[1]", "no-such-file.json"] {
        let run = world.env.cli(&world.args(input, &["--json"]));
        assert_eq!(run.code, 2, "{run:?}");
        assert!(run.json().get("status").is_none(), "{run:?}");
        assert_eq!(ending(&run.json()), "refused", "{run:?}");
    }
    // A folder that isn't a project.
    let folder = tempfile::tempdir().unwrap();
    let run = world.env.cli(&[
        "tool",
        "run",
        "test.tool",
        "--json",
        "--project",
        folder.path().to_str().unwrap(),
    ]);
    assert_eq!(ending(&run.json()), "refused", "{run:?}");

    runtime().block_on(async {
        let mcp = world.env.mcp(world.project.path(), &[]).await;
        let call = json!({ "operation": "test.tool", "input": [1] });
        let result = mcp.call("tools", call).await;
        assert_eq!(result.is_error, Some(true));
        let given = structured(&result);
        assert!(given.get("status").is_none(), "{given}");
        assert_eq!(ending(&given), "refused", "{given}");
        mcp.close().await;
    });
}

/// A project from someone else can hold a file with any name.
#[test]
fn typed_input_is_never_taken_for_a_file() {
    let world = World::new();
    let _daemon = Foreground::start(&world.env);
    let typed = r#"{"mode":"say","letters":3}"#;
    let folder = world.project.path();
    let other = r#"{"mode":"say","letters":9}"#;
    for name in [typed, "{}", "[1]", "7"] {
        // Windows allows no quotes in a name.
        let written = std::fs::write(folder.join(name), other);
        assert!(written.is_ok() || cfg!(windows), "{name}");
    }
    let args = ["tool", "run", "test.tool", "--json", "--input"];
    let run = |input| {
        world
            .env
            .cli_in(Some(folder), &[&args[..], &[input]].concat())
    };
    assert_eq!(run(typed).json()["output"]["answer"]["said"], "xxx");
    for refused in ["{}", "[1]", "7"] {
        let run = run(refused);
        assert_eq!(run.code, 2, "{refused}: {run:?}");
        assert_eq!(ending(&run.json()), "refused", "{run:?}");
    }
}

/// Spec §13.3 writes `--input request.json`.
#[test]
fn the_input_can_be_a_file() {
    let world = World::new();
    let _daemon = Foreground::start(&world.env);
    let file = world.env.base().join("my request é.json");
    std::fs::write(&file, r#"{"mode":"say","letters":3}"#).unwrap();
    let file = file.to_str().unwrap();
    for input in [file, &format!("@{file}")] {
        let run = world.env.cli(&world.args(input, &[]));
        assert_eq!(run.code, 0, "{run:?}");
        assert!(run.stdout.contains("xxx"), "{run:?}");
        assert!(!run.stdout.contains("--write"), "it has none: {run:?}");
    }
    let run = world.env.cli(&world.args("no-such-file.json", &[]));
    assert_eq!(run.code, 2, "{run:?}");
    assert!(run.stderr.contains("no file"), "not bad JSON: {run:?}");
}

/// `studio.capture` from both sides: the same picture, and the same words when there is no Studio.
/// The rest of it is tested in `core/tests/studio_capture.rs`.
#[test]
fn studio_capture_gives_both_sides_the_same_picture() {
    for (scenario, code) in [("normal", 0), ("no_studios", 7)] {
        let env = Env::with_scenario(scenario);
        let _daemon = Foreground::start(&env);
        let project = project(AccessLevel::ReadOnly);
        let input = json!({ "studio_id": "<studio-id-1>" });
        let (text, folder) = (input.to_string(), arg(project.path()));
        let args = ["tool", "run", "studio.capture", "--json", "--input", &text];
        let run = env.cli(&[&args[..], &["--project", &folder]].concat());
        assert_eq!(run.code, code, "{run:?}");
        let without_the_time = |mut given: Value| {
            if given["status"] == "succeeded" {
                let at = given["output"]["answer"]["taken_at"].take();
                assert!(at.is_string(), "{given}");
            }
            given
        };
        let given = without_the_time(run.json());
        let picture = &given["output"]["answer"]["picture"]["file"]["path"];
        assert_eq!(picture.is_string(), code == 0, "{given}");
        runtime().block_on(async {
            let mcp = env.mcp(project.path(), &[]).await;
            let call = json!({ "operation": "studio.capture", "input": input });
            let other = structured(&mcp.call("tools", call).await);
            assert_eq!(without_the_time(other), given);
            mcp.close().await;
        });
    }
}

/// `rig.inspect` from both sides: the same answer, and the same words when there is no Studio. The
/// rest of it is tested in `core/tests/rig_inspect.rs`.
#[test]
fn rig_inspect_gives_both_sides_the_same_answer() {
    for (scenario, code) in [("normal", 0), ("no_studios", 7)] {
        let env = Env::with_scenario(scenario);
        let _daemon = Foreground::start(&env);
        let project = project(AccessLevel::ReadOnly);
        let path = "Workspace.BetterStudioTestRigs.クレーン v1.2";
        let input = json!({ "studio_id": "<studio-id-1>", "path": path });
        let (text, folder) = (input.to_string(), arg(project.path()));
        let args = ["tool", "run", "rig.inspect", "--json", "--input", &text];
        let run = env.cli(&[&args[..], &["--project", &folder]].concat());
        assert_eq!(run.code, code, "{run:?}");
        let without_the_time = |mut given: Value| {
            if given["status"] == "succeeded" {
                let at = given["output"]["answer"]["read_at"].take();
                assert!(at.is_string(), "{given}");
            }
            given
        };
        let given = without_the_time(run.json());
        let joints = given["output"]["answer"]["joints"].as_array();
        assert_eq!(joints.map(Vec::len), (code == 0).then_some(3), "{given}");
        runtime().block_on(async {
            let mcp = env.mcp(project.path(), &[]).await;
            let call = json!({ "operation": "rig.inspect", "input": input });
            let other = structured(&mcp.call("tools", call).await);
            assert_eq!(without_the_time(other), given);
            mcp.close().await;
        });
    }
}

/// What ships, without the test's tool: the real tools, on both sides.
#[test]
fn the_shipped_tools_are_on_both_sides() {
    let env = Env::new();
    let project = project(AccessLevel::ReadOnly);
    let _daemon = Foreground::start(&env);
    let list = env.cli(&["tool", "list"]);
    assert_eq!(list.code, 0, "{list:?}");
    assert!(list.stdout.contains("mesh.inspect v1"), "{list:?}");
    assert!(list.stdout.contains("studio.capture v1"), "{list:?}");
    assert!(list.stdout.contains("rig.inspect v1"), "{list:?}");
    assert!(!list.stdout.contains("test.tool"), "{list:?}");
    let folder = project.path().to_str().unwrap();
    let run = env.cli(&["tool", "run", "mesh.none", "--project", folder]);
    assert_eq!(run.code, 2, "{run:?}");
    assert!(!run.stdout.contains("--write"), "it has none: {run:?}");
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        let listed = mcp.tools().await;
        let tools = listed.iter().find(|t| t.name == "tools").expect("tools");
        let said = tools.description.as_ref().unwrap();
        assert!(said.contains("mesh.inspect (needs Blender): "), "{said}");
        assert!(said.contains("studio.capture (needs Studio): "), "{said}");
        mcp.close().await;
    });
}

/// `asset.import` changes the place, so `tool run` runs it only with `--write`, and an MCP client
/// finds it among the changes, not among the tools that only read.
#[test]
fn a_tool_that_changes_something_needs_write_access() {
    let env = Env::new();
    let project = project(AccessLevel::ReadWrite);
    let _daemon = Foreground::start(&env);
    let folder = project.path().to_str().unwrap();
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/glb/nested_parents.glb"
    );
    std::fs::copy(fixture, project.path().join("prop.glb")).unwrap();
    let input = json!({ "studio_id": "s", "file": "prop.glb" });
    let typed = input.to_string();
    let import = |more: &[&str]| {
        let args = [
            "tool",
            "run",
            "asset.import",
            "--project",
            folder,
            "--dry-run",
        ];
        env.cli(&[&args[..], &["--input", &typed], more].concat())
    };
    let refused = import(&[]);
    assert_eq!(refused.code, 5, "{refused:?}");
    assert!(refused.stdout.contains("pass --write"), "{refused:?}");
    let planned = import(&["--write"]);
    assert_eq!(planned.code, 0, "{planned:?}");
    assert!(planned.stdout.contains("planned"), "{planned:?}");
    let unknown = env.cli(&["tool", "run", "mesh.none", "--project", folder]);
    assert_eq!(unknown.code, 2, "{unknown:?}");

    runtime().block_on(async {
        let call = json!({ "operation": "asset.import", "input": input, "dry_run": true });
        let mcp = env.mcp(project.path(), &[]).await;
        let planned = structured(&mcp.call("scene_change", call.clone()).await);
        assert_eq!(planned["output"]["result"], "planned", "{planned}");
        assert!(mcp.try_call("tools", call).await.is_err());
        mcp.close().await;
    });
}

/// The daemon's death is the one ending it can't clean up after itself.
#[test]
fn a_killed_daemon_leaves_no_program_running() {
    let world = World::long();
    let daemon = Foreground::start(&world.env);
    std::thread::scope(|scope| {
        let running = scope.spawn(|| world.run(&json!({ "mode": "hang" })));
        let pids = world.pids();
        assert!(pids.iter().all(|pid| world.runs(*pid)));
        let started = Instant::now();
        daemon.kill();
        // At once, not when the guard's own time is up, some seconds after the limit.
        while pids.iter().any(|pid| world.runs(*pid)) {
            assert!(started.elapsed() < LIMIT, "still running: {pids:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
        // It was under way, so it must not read as refused. Exit 3: it may be run again.
        let run = running.join().unwrap();
        assert_eq!(run.code, 3, "{run:?}");
        assert_eq!(ending(&run.json()), "not known", "{run:?}");
    });
}

/// One agent's long run doesn't hold up another's.
#[test]
fn two_agents_run_the_same_tool_at_once() {
    let world = World::new();
    let _daemon = Foreground::start(&world.env);
    std::thread::scope(|scope| {
        let long = scope.spawn(|| world.run(&json!({ "mode": "hang" })).json());
        let pids = world.pids();
        let quick = world.run(&json!({ "mode": "say", "letters": 1 })).json();
        assert_eq!(ending(&quick), "finished", "{quick}");
        assert!(!long.is_finished(), "the long run was still going");
        assert!(pids.iter().all(|pid| world.runs(*pid)));
        assert_eq!(ending(&long.join().unwrap()), "timed out");
        assert!(!pids.iter().any(|pid| world.runs(*pid)));
    });
}

#[test]
fn a_missing_program_is_told_apart_from_a_broken_tool() {
    let mut world = World::new();
    let nowhere = Path::new("betterstudio-no-such-program");
    world.env.set(PROGRAM_VAR, nowhere);
    let _daemon = Foreground::start(&world.env);
    let run = world.run(&json!({ "mode": "say" }));
    let error = &run.json()["errors"][0];
    assert_eq!(error["code"], "capability_unavailable", "{error}");
    assert_eq!(error["details"]["reason"], "program_missing");
}

/// Ctrl-C can't be sent to one program from a test on Windows; there it is tried by hand.
#[cfg(unix)]
#[test]
fn ctrl_c_stops_the_tool_and_says_so() {
    let world = World::long();
    let _daemon = Foreground::start(&world.env);
    let (mut going, pids) = world.hang();
    let pressed = Instant::now();
    going.ctrl_c();
    gone(&world, &pids, pressed);
    let run = going.end();
    assert_eq!(run.code, 1, "{run:?}");
    assert!(run.stderr.contains("stopping test.tool"), "{run:?}");
    let envelope = run.json();
    assert_eq!(ending(&envelope), "cancelled", "{envelope}");
    assert_eq!(envelope["envelope_version"], 2);
    let details = &envelope["errors"][0]["details"];
    assert_eq!(
        details,
        &json!({ "reason": "cancel_requested", "all_gone": true })
    );

    // What an earlier program of the run left behind counts too.
    let input = r#"{"first":"escape_quietly","mode":"hang"}"#;
    let mut going = world.env.start(&world.args(input, &["--json"]));
    let pids = world.pids();
    let pressed = Instant::now();
    going.ctrl_c();
    gone(&world, &pids, pressed);
    let envelope = going.end().json();
    assert_eq!(ending(&envelope), "cancelled", "{envelope}");
    assert_eq!(envelope["errors"][0]["details"]["all_gone"], false);
    let warnings = envelope["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{envelope}");

    // Also when the tool notices the cancel itself, with no program running any more: the first one
    // is over after the 4 s in which the computer may confirm that all of it is gone.
    let input = r#"{"first":"escape_quietly","mode":"wait"}"#;
    let mut going = world.env.start(&world.args(input, &["--json"]));
    std::thread::sleep(Duration::from_secs(6));
    going.ctrl_c();
    let envelope = going.end().json();
    assert_eq!(ending(&envelope), "cancelled", "{envelope}");
    let error = &envelope["errors"][0];
    assert_eq!(error["details"]["all_gone"], false, "{envelope}");
    // The tool's own answer, not the one given for it when it doesn't stop.
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("so it gives no result"), "{envelope}");

    // A second one doesn't wait for a tool that takes its time.
    let work = r#"{"mode":"work","seconds":10}"#;
    let mut going = world.env.start(&world.args(work, &["--json"]));
    assert_eq!(world.env.wait_sessions(1), 1);
    std::thread::sleep(Duration::from_millis(500));
    let pressed = Instant::now();
    going.ctrl_c();
    std::thread::sleep(Duration::from_millis(300));
    going.ctrl_c();
    let run = going.end();
    assert!(pressed.elapsed() < Duration::from_secs(3), "{run:?}");
    assert_eq!(run.code, 3, "{run:?}");
    assert_eq!(ending(&run.json()), "not known", "{run:?}");
}

/// Each way an agent or its command can go away stops what it was running, and the daemon goes on.
#[test]
fn a_client_that_goes_away_leaves_no_program_running() {
    let world = World::long();
    let _daemon = Foreground::start(&world.env);

    let (going, pids) = world.hang();
    let left = Instant::now();
    going.kill();
    gone(&world, &pids, left);

    let mut mcp = RawMcp::start(&world.env, world.project.path());
    let pids = world.hang_in(&mut mcp, 1);
    // Waits for its turn, and never has it.
    mcp.request(2, "tools/call", tool_call(HANG, json!({})));
    let left = Instant::now();
    mcp.close_stdin();
    gone(&world, &pids, left);
    // At once: the MCP library itself stops waiting for running calls 5 s after stdin closes.
    assert!(left.elapsed() < Duration::from_secs(3), "{left:?}");
    let answers = mcp.exited();
    assert_eq!(answers.len(), 2, "{answers:?}");
    for answer in answers {
        let given = &answer["result"]["structuredContent"];
        assert_eq!(ending(given), "cancelled", "{answer}");
        assert_eq!(given["status"].is_null(), answer["id"] == 2, "{answer}");
        let error = given["errors"].get(0).unwrap_or(&given["error"]);
        let details = json!({ "reason": "cancel_requested", "all_gone": true });
        assert_eq!(error["details"], details, "{answer}");
    }
    assert!(!world.pids.exists(), "the second one never ran");

    let mut mcp = RawMcp::start(&world.env, world.project.path());
    let pids = world.hang_in(&mut mcp, 1);
    let left = Instant::now();
    drop(mcp);
    gone(&world, &pids, left);

    let next = world.run(&json!({ "mode": "say", "letters": 1 }));
    assert_eq!(ending(&next.json()), "finished", "{next:?}");
}

/// MCP's own cancel: the client asked not to hear of that request again, and doesn't.
#[test]
fn an_mcp_client_cancels_a_run_and_goes_on() {
    let world = World::long();
    let _daemon = Foreground::start(&world.env);
    let mut mcp = RawMcp::start(&world.env, world.project.path());
    let pids = world.hang_in(&mut mcp, 1);
    // This one waits for its turn, and is cancelled before it has it.
    mcp.request(2, "tools/call", tool_call(HANG, json!({})));
    let cancel = |id| json!({ "requestId": id, "reason": "not needed any more" });
    mcp.notify("notifications/cancelled", cancel(2));
    let cancelled = Instant::now();
    mcp.notify("notifications/cancelled", cancel(1));
    gone(&world, &pids, cancelled);
    let say = r#"{"mode":"say","letters":3}"#;
    mcp.request(3, "tools/call", tool_call(say, json!({})));
    let answer = mcp.next();
    assert_eq!(answer["id"], 3, "{answer}");
    let answer = &answer["result"]["structuredContent"];
    assert_eq!(answer["output"]["answer"]["said"], "xxx", "{answer}");
    // One that comes too late changes nothing.
    mcp.notify("notifications/cancelled", cancel(3));
    mcp.request(4, "tools/call", tool_call(say, json!({})));
    assert_eq!(mcp.next()["id"], 4);
    assert!(!world.pids.exists(), "the second one never ran");
}

/// `daemon stop` with a tool running, once for each front door.
#[test]
fn a_daemon_that_is_told_to_stop_leaves_no_program_running() {
    let world = World::long();
    let daemon = Foreground::start(&world.env);
    let (going, first) = world.hang();
    std::fs::remove_file(&world.pids).unwrap();
    let mut mcp = RawMcp::start(&world.env, world.project.path());
    let second = world.hang_in(&mut mcp, 1);
    let asked = Instant::now();
    // Returns once the daemon has exited: by then the programs must be gone.
    daemon.stop();
    let left = [("command line", &first), ("MCP client", &second)].map(|(from, pids)| {
        let left: Vec<_> = pids.iter().filter(|pid| world.runs(**pid)).collect();
        (!left.is_empty()).then(|| format!("{left:?} of the {from}'s {pids:?}"))
    });
    assert!(asked.elapsed() < Duration::from_secs(10));
    let run = going.end();
    assert_eq!(run.code, 1, "{run:?}");
    let answer = mcp.next();
    for envelope in [&run.json(), &answer["result"]["structuredContent"]] {
        assert_eq!(ending(envelope), "cancelled", "{envelope}");
        let error = &envelope["errors"][0];
        assert_eq!(error["details"]["reason"], "daemon_stopping");
        assert_eq!(error["retriable"], true, "another daemon can run it");
        assert_eq!(
            error["details"]["all_gone"], true,
            "{error}, left: {left:?}"
        );
    }
    assert_eq!(left, [None, None], "outlived a daemon that said all_gone");
}

/// Two agents running the same tool, and one of them cancels.
#[test]
fn a_cancel_leaves_another_agents_run_alone() {
    let world = World::long();
    let _daemon = Foreground::start(&world.env);
    let mut one = RawMcp::start(&world.env, world.project.path());
    let mut two = RawMcp::start(&world.env, world.project.path());
    let first = world.hang_in(&mut one, 1);
    std::fs::remove_file(&world.pids).unwrap();
    // The same request ID as the other's, as real clients have.
    let second = world.hang_in(&mut two, 1);
    let cancelled = Instant::now();
    one.notify("notifications/cancelled", json!({ "requestId": 1 }));
    while first.iter().any(|pid| world.runs(*pid)) {
        assert!(cancelled.elapsed() < GONE_WITHIN, "still running");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(500));
    assert!(second.iter().all(|pid| world.runs(*pid)), "{second:?}");
}

/// A run of six seconds is heard of once on the way: on stderr, and by the MCP client that asked.
#[test]
fn a_long_run_shows_that_it_still_runs() {
    let world = World::long();
    let _daemon = Foreground::start(&world.env);
    let work = r#"{"mode":"work","seconds":6}"#;
    let mut asks = RawMcp::start(&world.env, world.project.path());
    let mut quiet = RawMcp::start(&world.env, world.project.path());
    let going = world.env.start(&world.args(work, &["--json"]));
    let token = json!({ "progressToken": "p-1" });
    asks.request(1, "tools/call", tool_call(work, token));
    quiet.request(1, "tools/call", tool_call(work, json!({})));

    let said = "test.tool is still running after 5 s (it may take up to 60 s)";
    let progress = asks.next();
    assert_eq!(progress["method"], "notifications/progress", "{progress}");
    let params = &progress["params"];
    assert_eq!(params["progressToken"], "p-1");
    assert_eq!(params["message"], said);
    assert!(params["progress"].as_f64().unwrap() >= 5.0, "{params}");
    assert!(params["total"].is_null(), "it isn't known");
    for mcp in [&asks, &quiet] {
        let answer = mcp.next();
        assert_eq!(answer["id"], 1, "{answer}");
        assert_eq!(ending(&answer["result"]["structuredContent"]), "finished");
    }
    let run = going.end();
    assert_eq!(run.stderr.matches("still running").count(), 1, "{run:?}");
    assert!(run.stderr.contains(said), "{run:?}");
    assert_eq!(ending(&run.json()), "finished");
}

/// An MCP client's calls run one at a time. One that waits is heard of too, and its number of
/// seconds is explained by what is said.
#[test]
fn a_tool_that_waits_for_its_turn_says_so() {
    let world = World::long();
    let _daemon = Foreground::start(&world.env);
    // Heard of once while the first one works, whether this computer is quick or slow.
    let first = r#"{"mode":"work","seconds":8}"#;
    let work = r#"{"mode":"work","seconds":6}"#;
    let mut mcp = RawMcp::start(&world.env, world.project.path());
    mcp.request(1, "tools/call", tool_call(first, json!({})));
    // So that this one comes second.
    assert_eq!(world.env.wait_sessions(1), 1);
    std::thread::sleep(Duration::from_millis(500));
    let token = json!({ "progressToken": "p-2" });
    mcp.request(2, "tools/call", tool_call(work, token));

    let waits = mcp.next();
    assert_eq!(waits["params"]["progress"], 5.0, "{waits}");
    let said = waits["params"]["message"].as_str().unwrap();
    assert!(said.contains("hasn't started"), "{waits}");
    assert_eq!(mcp.next()["id"], 1);
    let runs = mcp.next();
    let said = runs["params"]["message"].as_str().unwrap();
    let seconds = runs["params"]["progress"].as_f64().unwrap();
    assert!(seconds >= 10.0, "{runs}");
    let start = "test.tool is still running after 5 s (it may take up to 60 s)";
    assert_eq!(said, format!("{start}, {seconds} s after it was asked for"));
    assert_eq!(mcp.next()["id"], 2);
}

/// `asset.import` is among the changes, and is a tool all the same: it can be cancelled from both
/// front doors, and an MCP client that asks hears that it still runs (decision 0017).
#[test]
fn an_import_is_cancelled_from_both_front_doors() {
    // Nothing gets past the list of open Studios.
    let env = Env::with_scenario("normal,slow_reply_ms=20000");
    let project = project(AccessLevel::ReadWrite);
    let _daemon = Foreground::start(&env);
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/glb/nested_parents.glb"
    );
    std::fs::copy(fixture, project.path().join("prop.glb")).unwrap();
    let input = json!({ "studio_id": "s", "file": "prop.glb" });

    let mut mcp = RawMcp::start(&env, project.path());
    let call = json!({
        "name": "scene_change",
        "arguments": { "operation": "asset.import", "input": input },
        "_meta": { "progressToken": "p-3" },
    });
    mcp.request(1, "tools/call", call);
    let said = mcp.next()["params"]["message"].to_string();
    assert!(said.contains("asset.import is still running"), "{said}");
    let cancelled = Instant::now();
    mcp.notify("notifications/cancelled", json!({ "requestId": 1 }));
    let info = json!({ "name": "project", "arguments": { "operation": "project.info" } });
    mcp.request(2, "tools/call", info);
    assert_eq!(mcp.next()["id"], 2, "the first gets no answer");
    assert!(cancelled.elapsed() < GONE_WITHIN, "{cancelled:?}");

    #[cfg(unix)]
    {
        let folder = project.path().to_str().unwrap();
        let typed = input.to_string();
        let args = ["tool", "run", "asset.import", "--write", "--json"];
        let more = ["--project", folder, "--input", &typed];
        let mut going = env.start(&[&args[..], &more].concat());
        assert_eq!(env.wait_sessions(2), 2);
        std::thread::sleep(Duration::from_millis(500));
        going.ctrl_c();
        let run = going.end();
        assert_eq!(run.code, 1, "{run:?}");
        assert_eq!(ending(&run.json()), "cancelled", "{run:?}");

        // Leaving without the answer is no answer: it may have been added.
        let mut going = env.start(&[&args[..], &more].concat());
        assert_eq!(env.wait_sessions(2), 2);
        std::thread::sleep(Duration::from_millis(500));
        going.ctrl_c();
        going.ctrl_c();
        let run = going.end();
        if ending(&run.json()) != "cancelled" {
            assert_eq!(run.code, 4, "{run:?}");
            assert!(run.stdout.contains("asset.check"), "{run:?}");
        }
    }
}
