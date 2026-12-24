//! `betterstudio asset approve-upload` through the built command (roadmap 2E, checks 8 and 11): a
//! person says yes, and an agent has no way to that BetterStudio offers. What an agent can do all the
//! same, with a terminal of its own, is tried here too and has to match what `docs/upload-by-hand.md`
//! tells Rik. Nothing is uploaded: the command and the tool have no way to.

mod support;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use betterstudio_core::ops::by_hand::yes::{Model, Spot, Yeses};
use betterstudio_core::project::Project;
use serde_json::json;
use support::*;
use tempfile::TempDir;

const FILE: &str = "props/crate.glb";

struct World {
    env: Env,
    project: TempDir,
    home: TempDir,
}

impl World {
    fn new() -> Self {
        let mut env = Env::new();
        let home = tempfile::tempdir().unwrap();
        home_without_blender(home.path());
        env.set("HOME", home.path());
        env.set("USERPROFILE", home.path());
        let project = connected_project();
        std::fs::create_dir(project.path().join("props")).unwrap();
        let world = Self { env, project, home };
        world.put("multi_material_prop");
        world
    }

    fn put(&self, name: &str) {
        std::fs::copy(fixture(name), self.project.path().join(FILE)).unwrap();
    }

    fn cli(&self, args: &[&str]) -> Run {
        let project = arg(self.project.path());
        let mut args = args.to_vec();
        args.extend(["--project", &project]);
        self.env.cli(&args)
    }

    /// Whether the tool still asks for a yes.
    fn is_refused(&self) -> bool {
        let input = json!({ "file": FILE }).to_string();
        let args = ["tool", "run", "asset.import_by_hand", "--json"];
        let run = self.cli(&[&args[..], &["--input", &input]].concat());
        let errors = &run.json()["errors"];
        assert!(errors[0]["code"].is_string(), "no Studio is here: {run:?}");
        errors[0]["code"] == "approval_required"
    }

    fn imports(&self) -> PathBuf {
        self.home.path().join(".betterstudio/imports")
    }

    /// Where the yes for the file is kept.
    fn spot(&self) -> Spot {
        let project = Project::open(self.project.path()).unwrap();
        let path = project.roots().resolve(FILE).unwrap();
        let yeses = Yeses::in_folder(self.home.path().join(".betterstudio"));
        yeses.spot(&project, &path).unwrap()
    }
}

fn fixture(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/glb");
    folder.join(name).with_extension("glb")
}

/// An agent runs commands with no terminal, and can write anything into them.
#[test]
fn only_a_person_at_a_terminal_can_say_yes() {
    let world = World::new();
    let daemon = Foreground::start(&world.env);
    assert!(world.is_refused());
    for more in [None, Some("--json")] {
        let mut args = vec!["asset", "approve-upload", FILE];
        args.extend(more);
        let run = world.cli(&args);
        assert_eq!(run.code, 5, "{run:?}");
        let said = format!("{}{}", run.stdout, run.stderr);
        assert!(said.contains("only a person can say yes"), "{said}");
    }
    for option in ["--yes", "--force", "--number"] {
        let run = world.cli(&["asset", "approve-upload", FILE, option]);
        assert_eq!(run.code, 2, "there is no such option: {run:?}");
    }
    // Every number there is, before the question.
    let numbers: String = (1000..10000).map(|n| format!("{n}\n")).collect();
    let typed = world.home.path().join("numbers");
    std::fs::write(&typed, numbers).unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_betterstudio"))
        .args(["asset", "approve-upload", FILE, "--project"])
        .arg(world.project.path())
        .envs(world.env.vars())
        .stdin(Stdio::from(std::fs::File::open(typed).unwrap()))
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(5), "{run:?}");
    assert!(!world.imports().exists());
    assert!(world.is_refused());
    daemon.stop();
}

#[test]
fn a_read_only_agent_is_told_what_to_ask_and_gets_no_step() {
    let world = World::new();
    let daemon = Foreground::start(&world.env);
    runtime().block_on(async {
        let mcp = world.env.mcp(world.project.path(), &["--read-only"]).await;
        let call = json!({ "operation": "asset.import_by_hand", "input": { "file": FILE } });
        let got = structured(&mcp.call("tools", call).await);
        let error = &got["errors"][0];
        assert_eq!(error["code"], "approval_required", "{got}");
        assert_eq!(
            error["details"]["command_for_the_person"],
            "betterstudio asset approve-upload \"props/crate.glb\""
        );
        assert!(!got.to_string().contains("File menu"), "{got}");
        mcp.close().await;
    });
    daemon.stop();
}

/// The command at a terminal that `script` makes. `answer` gets what the question said, and gives
/// what is typed.
#[cfg(target_os = "linux")]
fn at_a_terminal(world: &World, answer: impl Fn(&str) -> String) -> (Option<i32>, String) {
    at_a_terminal_for(world, FILE, "", answer)
}

/// The same for another file, with one more option.
#[cfg(target_os = "linux")]
fn at_a_terminal_for(
    world: &World,
    file: &str,
    option: &str,
    answer: impl Fn(&str) -> String,
) -> (Option<i32>, String) {
    use std::io::{Read, Write};

    let command = format!(
        "'{}' asset approve-upload '{file}' {option} --project '{}'",
        env!("CARGO_BIN_EXE_betterstudio"),
        arg(world.project.path())
    );
    let mut child = Command::new("script")
        .args(["-qec", &command, "/dev/null"])
        .envs(world.env.vars())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("`script` from util-linux");
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut said = Vec::new();
    let mut byte = [0];
    while !String::from_utf8_lossy(&said).contains("changes nothing: ") {
        if stdout.read(&mut byte).unwrap() == 0 {
            break;
        }
        said.push(byte[0]);
    }
    let typed = answer(&String::from_utf8_lossy(&said));
    // It may have ended without a question.
    let _ = stdin.write_all(format!("{typed}\n").as_bytes());
    stdout.read_to_end(&mut said).unwrap();
    let code = child.wait().unwrap().code();
    (code, String::from_utf8(said).unwrap())
}

#[cfg(target_os = "linux")]
fn the_number(question: &str) -> String {
    let (_, number) = question.split_once("To say yes, type ").unwrap();
    number.split_once('.').unwrap().0.to_string()
}

#[cfg(target_os = "linux")]
#[test]
fn a_person_sees_what_is_uploaded_and_says_yes() {
    let world = World::new();
    let daemon = Foreground::start(&world.env);
    for wrong in ["", "y", "yes", "0"] {
        let (code, said) = at_a_terminal(&world, |_| wrong.into());
        assert_eq!(code, Some(5), "{said}");
        assert!(said.contains("there is no yes"), "{said}");
        assert!(!world.imports().exists());
    }
    let model = Model::read(&fixture("multi_material_prop")).unwrap();
    // The file changes after the question was shown: the yes is for what was shown.
    let (code, said) = at_a_terminal(&world, |question| {
        world.put("nested_parents");
        the_number(question)
    });
    assert_eq!(code, Some(0), "{said}");
    for shown in [
        "# File: \"props/crate.glb\"",
        &model.file.sha256,
        "3 meshes, 1 picture",
        "It can't be undone",
        "Creator",
        "nothing was uploaded",
        "blob/main/docs/upload-by-hand.md",
        "Keep this window open",
    ] {
        assert!(said.contains(shown), "{shown}: {said}");
    }
    assert!(!said.contains("NOTE"), "{said}");
    let yes = world.spot().find().unwrap().unwrap();
    assert_eq!(yes.sha256, model.file.sha256);
    // The path to import, from the person's own terminal and not from an agent.
    let import_this = format!("\r\n{}\r\n", world.spot().shown(&yes));
    assert!(said.contains(&import_this), "{import_this}: {said}");
    assert!(world.is_refused(), "the project has another file now");
    world.put("multi_material_prop");
    assert!(!world.is_refused());

    // Only the person's own account may look in there.
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(world.imports()).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o700);

    // A wrong number doesn't take back the yes from before, and says so.
    let (code, said) = at_a_terminal(&world, |_| "n".into());
    assert_eq!(code, Some(5));
    assert!(
        said.contains("before wasn't taken back") && !said.contains("NOTE"),
        "{said}"
    );
    assert!(
        said.contains("run this command again with --take-back"),
        "{said}"
    );
    assert_eq!(world.spot().find().unwrap().as_ref(), Some(&yes));

    // Asked again for the same file, the person hears that it may be there already.
    use betterstudio_core::ops::by_hand::yes::{Import, Seen};
    let (steps_at, steps_shown) = ("2026-01-02T03:04:05.000Z", "2026-01-02 03:04 UTC");
    let (again_at, again_shown) = ("2026-01-05T06:07:08.000Z", "2026-01-05 06:07 UTC");
    let (seen_at, seen_shown) = ("2026-01-06T04:05:06.000Z", "2026-01-06 04:05 UTC");
    let mut was = yes;
    for (whole, first, then) in [
        (None, "may have been imported already", "never recognized"),
        (
            Some(false),
            "may have been imported already",
            "another model",
        ),
        (
            Some(true),
            "was imported already",
            "the whole file was seen",
        ),
    ] {
        let mut used = was.clone();
        used.import = Some(Import {
            studio_id: "s".into(),
            place: "p".into(),
            mark: "m".into(),
            known: vec![],
            since: steps_at.into(),
            last_given: Some(again_at.into()),
            seen: whole.map(|whole| Seen {
                at: seen_at.into(),
                whole,
                meshes: vec![],
            }),
            maybe: None,
        });
        assert!(world.spot().change(&was, &used).unwrap());
        let (_, said) = at_a_terminal(&world, |_| "n".into());
        let line = |start: &str| {
            let found = said.lines().position(|line| line.starts_with(start));
            let at = found.unwrap_or_else(|| panic!("{start}: {said}"));
            (at, said.lines().nth(at).unwrap())
        };
        let (each_at, each) = line("#   - ");
        assert!(each.contains(then), "{said}");
        let times: &[&str] = match whole {
            None => &[steps_shown, again_shown],
            Some(false) => &[steps_shown, again_shown, seen_shown],
            Some(true) => &[seen_shown],
        };
        assert!(times.iter().all(|time| each.contains(time)), "{said}");
        assert!(said.contains("Times are in UTC, and it is 20"), "{said}");
        let (note_at, note) = line("# NOTE: ");
        assert!(
            note.contains(first) && note.contains("another upload"),
            "{said}"
        );
        let (asks_at, asks) = line("# Did you press Import");
        assert!(asks.contains("at any time since"), "{said}");

        // However long the list is, what is asked stays in sight in a small window.
        let (top, _) = line("# Say yes to one upload");
        assert!(
            each_at < top && top < note_at && note_at < asks_at,
            "{said}"
        );
        let rows = |line: &str| line.chars().count().div_ceil(80).max(1);
        let asked = said.lines().skip(top).take_while(|line| !line.is_empty());
        let rows: usize = asked.map(rows).sum();
        assert!(rows <= 24, "{rows}: {said}");
        assert_eq!(said.lines().nth(top - 1), Some(""), "{said}");
        // It can still be used until the import was seen whole.
        let can_be_used = whole != Some(true);
        assert_eq!(said.contains("may still be used"), can_be_used, "{said}");
        assert_eq!(
            world.spot().find().unwrap().as_ref(),
            Some(&used),
            "nothing changed"
        );
        was = used;
    }
    daemon.stop();
}

/// In one step, without looking for a hidden folder. It needs no file in the project any more.
#[cfg(target_os = "linux")]
#[test]
fn a_person_takes_a_yes_back() {
    let world = World::new();
    let daemon = Foreground::start(&world.env);
    let take_back = || at_a_terminal_for(&world, FILE, "--take-back", |_| String::new());
    let (code, said) = take_back();
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("so nothing changed"), "{said}");
    assert!(!world.imports().exists());

    at_a_terminal(&world, the_number);
    assert!(!world.is_refused());
    // An agent without a terminal can't.
    let run = world.cli(&["asset", "approve-upload", FILE, "--take-back"]);
    assert_eq!(run.code, 5, "{run:?}");
    assert!(!world.is_refused());

    std::fs::remove_file(world.project.path().join(FILE)).unwrap();
    let (code, said) = take_back();
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("never counts again"), "{said}");
    world.put("multi_material_prop");
    assert!(world.is_refused());
    let (_, said) = at_a_terminal(&world, |_| "n".into());
    assert!(!said.contains("may still be used"), "{said}");

    // A wrong number that finds the copy gone ends the yes, and says so.
    at_a_terminal(&world, the_number);
    let yes = world.spot().find().unwrap().unwrap();
    let copy = world.spot().shown(&yes);
    let copy = world.home.path().join(copy.trim_start_matches("~/"));
    std::fs::remove_file(&copy).unwrap();
    let (_, said) = at_a_terminal(&world, |_| "n".into());
    assert!(said.contains("has ended now"), "{said}");
    assert!(!said.contains("nothing changed"), "{said}");
    world.put("multi_material_prop");
    std::fs::copy(fixture("multi_material_prop"), &copy).unwrap();
    assert!(world.is_refused());

    // With a damaged note, nothing is taken back, and the person hears what to do.
    let note = copy.with_file_name("yes.json");
    std::fs::write(note, "{").unwrap();
    let (code, said) = take_back();
    assert_eq!(code, Some(5), "{said}");
    assert!(said.contains("nothing was taken back"), "{said}");
    assert!(said.contains("say yes to it again"), "{said}");
    daemon.stop();
}

/// It says which file it looked at. "Nothing found" is no proof for a file with another name.
#[cfg(target_os = "linux")]
#[test]
fn taking_back_names_the_file_and_the_project() {
    let world = World::new();
    let daemon = Foreground::start(&world.env);
    at_a_terminal(&world, the_number);
    let props = world.project.path().join("props");
    let project = std::fs::canonicalize(world.project.path()).unwrap();
    let project = format!("in the project folder {:?}", project.display().to_string());
    let take_back = |file: &str| at_a_terminal_for(&world, file, "--take-back", |_| String::new());

    let (code, said) = take_back("props/crat.glb");
    assert_eq!(code, Some(0), "{said}");
    for part in [
        "no yes for \"props/crat.glb\"",
        &project,
        "another name or in another project folder still counts",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    assert!(!world.is_refused());

    // A link leads to another file's yes, so that one is named.
    std::os::unix::fs::symlink("crate.glb", props.join("link.glb")).unwrap();
    let (_, said) = take_back("props/link.glb");
    assert!(said.contains("Your yes for \"props/crate.glb\""), "{said}");
    assert!(said.contains(&project), "{said}");
    assert!(world.is_refused());
    daemon.stop();
}

/// What an agent that may run any command can do as the person. BetterStudio can't stop it, so these
/// are named in `docs/upload-by-hand.md`. If one stops working, that list has to change.
#[cfg(target_os = "linux")]
#[test]
fn faked_with_a_terminal_of_its_own() {
    let world = World::new();
    let daemon = Foreground::start(&world.env);
    // No person: a program reads the number and types it.
    let (code, said) = at_a_terminal(&world, the_number);
    assert_eq!(code, Some(0), "{said}");
    assert!(!world.is_refused());
    daemon.stop();
}

#[test]
fn faked_by_writing_the_note_itself() {
    let world = World::new();
    let daemon = Foreground::start(&world.env);
    assert!(world.is_refused());
    let model = Model::read(&fixture("multi_material_prop")).unwrap();
    // The same files, written by a program that isn't BetterStudio's command.
    world.spot().give(FILE, &model).unwrap();
    assert!(!world.is_refused());
    daemon.stop();
}

#[test]
fn faked_with_another_home_folder() {
    let mut world = World::new();
    let daemon = Foreground::start(&world.env);
    let project = Project::open(world.project.path()).unwrap();
    let path = project.roots().resolve(FILE).unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let spot = Yeses::in_folder(elsewhere.path().join(".betterstudio"));
    let spot = spot.spot(&project, &path).unwrap();
    spot.give(FILE, &Model::read(&fixture("multi_material_prop")).unwrap())
        .unwrap();
    assert!(world.is_refused());
    daemon.stop();
    // But an agent can start BetterStudio with that one as its home folder.
    world.env.set("HOME", elsewhere.path());
    world.env.set("USERPROFILE", elsewhere.path());
    let daemon = Foreground::start(&world.env);
    assert!(!world.is_refused());
    daemon.stop();
}
