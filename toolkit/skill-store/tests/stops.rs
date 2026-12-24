//! Changes that are stopped, fail or happen at the same time: the project has the old skills or the
//! new ones, never a mix.

mod support;

use std::cell::Cell;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::sync::Barrier;

use betterstudio_skill_store::test_steps::{self, Then};
use betterstudio_skill_store::{Approvals, Computer, Shelf, State, Store, What};
use support::{Make, World, id, make, reason, world};

/// The change under test, in a world made by [`before`].
type Change = fn(&World) -> Result<(), betterstudio_protocol::OperationError>;

const CHANGES: [(&str, Change); 4] = [
    ("install", |w| w.install("beta").map(drop)),
    ("remove", |w| w.remove("alpha").map(drop)),
    ("put_back", |w| w.install("alpha").map(drop)),
    ("from_folder", |w| {
        w.install_folder(&make("gamma", "1.0.0")).map(drop)
    }),
];

/// What BetterStudio comes with here.
fn shipped() -> [Make; 2] {
    [make("alpha", "1.0.0"), make("beta", "1.0.0")]
}

fn before(name: &str) -> World {
    let world = world(&shipped().each_ref());
    world.install("alpha").unwrap();
    if name == "put_back" {
        // So that there is something to put aside.
        let page = world.copy("alpha").join("SKILL.md");
        std::fs::write(page, "Changed.\n").unwrap();
    }
    world
}

/// The lock file is the old one or the new one, every skill it names is as it was or good, and doing
/// the change again works.
fn check(world: &World, name: &str, change: Change, old: &str, new: &str) {
    let now = world.lock_text().unwrap();
    assert!(now == old || now == new, "{name}: a mix: {now}");
    for (id, skill) in world.store().look().unwrap() {
        // What was changed stays stopped until it is whole again. In between, it can be gone: then
        // BetterStudio puts it back.
        let still = name == "put_back" && skill.state == State::Changed;
        assert!(
            still || skill.state == State::Ready,
            "{name}: {id} is {:?}",
            skill.state
        );
    }
    if now == old {
        change(world).unwrap();
        for (id, skill) in world.store().look().unwrap() {
            assert_eq!(skill.state, State::Ready, "{name}: {id}");
        }
    }
    assert_eq!(world.lock_text().unwrap(), new);
    // The next change clears away what this one left.
    world.install("beta").unwrap();
    assert_eq!(world.leftovers(), [""; 0], "{name}");
}

fn after(name: &str, change: Change) -> String {
    let world = before(name);
    change(&world).unwrap();
    world.lock_text().unwrap()
}

/// The disk is full at each step in turn.
#[test]
fn a_change_that_fails_anywhere_leaves_the_old_skills() {
    for (name, change) in CHANGES {
        let new = after(name, change);
        let mut steps = 0;
        loop {
            let world = before(name);
            let old = world.lock_text().unwrap();
            test_steps::at(steps, Then::Fail);
            let done = change(&world);
            if test_steps::clear() {
                break;
            }
            let err = done.expect_err("a step failed");
            assert!(err.message.contains("Free some disk space"), "{err:?}");
            assert_eq!(world.lock_text().unwrap(), old, "{name}, step {steps}");
            assert_eq!(world.leftovers(), [""; 0], "{name}, step {steps}");
            check(&world, name, change, &old, &new);
            steps += 1;
        }
        assert!(steps >= 4, "{name} has only {steps} steps");
    }
}

/// The program is killed at each step in turn. The change runs in a program of its own, which is
/// this test again, told what to do by its environment.
#[test]
fn a_change_that_is_killed_anywhere_leaves_the_old_skills_or_the_new() {
    const CHANGE: &str = "SKILL_STORE_TEST_CHANGE";
    const FOLDER: &str = "SKILL_STORE_TEST_FOLDER";
    const STEP: &str = "SKILL_STORE_TEST_STEP";
    let get = |name| std::env::var(name).ok();
    if let (Some(name), Some(folder), Some(step)) = (get(CHANGE), get(FOLDER), get(STEP)) {
        let folder = Path::new(&folder);
        let shelf = Shelf::with(shipped().map(|make| make.package()));
        let approvals = Approvals::in_folder(folder.join("home/.betterstudio"));
        let computer = Computer::default();
        let store = Store::new(&folder.join("project"), &shelf, Ok(approvals), &computer);
        test_steps::at(step.parse().unwrap(), Then::Abort);
        let done = match name.as_str() {
            "install" => store.install(&id("beta"), None, false),
            "remove" => store.remove(&id("alpha"), false),
            "put_back" => store.install(&id("alpha"), None, false),
            _ => store.install_approved(make("gamma", "1.0.0").package(), false),
        };
        done.unwrap();
        return;
    }
    let this = "a_change_that_is_killed_anywhere_leaves_the_old_skills_or_the_new";
    for (name, change) in CHANGES {
        let new = after(name, change);
        let mut steps = 0;
        loop {
            let world = before(name);
            let old = world.lock_text().unwrap();
            let ran = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", this])
                .env(CHANGE, name)
                .env(FOLDER, world.dir.path())
                .env(STEP, steps.to_string())
                .output()
                .unwrap();
            if ran.status.success() {
                assert_eq!(world.lock_text().unwrap(), new);
                break;
            }
            // Killed, and not failed in some other way.
            let said = String::from_utf8_lossy(&ran.stdout).into_owned();
            assert!(!said.contains("panicked"), "{said}");
            check(&world, name, change, &old, &new);
            steps += 1;
        }
        assert!(steps >= 4, "{name} has only {steps} steps");
    }
}

/// Eight at once in one project: each is done, and none is lost.
#[test]
fn installs_at_the_same_time_all_count() {
    let names: Vec<String> = (0..8).map(|nth| format!("skill-{nth}")).collect();
    let makes: Vec<_> = names.iter().map(|name| make(name, "1.0.0")).collect();
    let world = world(&makes.iter().collect::<Vec<_>>());
    let start = Barrier::new(16);
    std::thread::scope(|scope| {
        for name in names.iter().chain(&names) {
            scope.spawn(|| {
                start.wait();
                world.install(name).unwrap();
            });
        }
    });
    assert_eq!(world.lock().skills.len(), 8);
    for name in &names {
        world.open(name).unwrap();
    }
}

/// Two projects share only the person's approvals.
#[test]
fn installs_in_two_projects_at_the_same_time_all_count() {
    let world = world(&[]);
    let start = Barrier::new(8);
    std::thread::scope(|scope| {
        for nth in 0..8 {
            let (world, start) = (&world, &start);
            scope.spawn(move || {
                let project = world.dir.path().join(format!("project-{nth}"));
                std::fs::create_dir(&project).unwrap();
                let package = make(&format!("skill-{nth}"), "1.0.0").package();
                let store = Store::new(
                    &project,
                    &world.shelf,
                    Ok(world.approvals()),
                    &world.computer,
                );
                start.wait();
                store.install_approved(package, false).unwrap();
                store.open(&id(&format!("skill-{nth}"))).unwrap();
            });
        }
    });
}

/// Another program writes the lock file at each step of installing a skill. Theirs is never lost,
/// but for one moment: between the last look at the file and its replacement, which is the last step
/// here. Windows can keep the other program from writing just then, and it is told so.
#[test]
fn a_lock_file_that_changes_meanwhile_is_left_alone() {
    let (mut steps, mut refused, mut kept_out, mut lost) = (0, 0, 0, 0);
    loop {
        let world = before("install");
        let theirs = world.lock_text().unwrap().replace("betterstudio", "folder");
        let (path, text) = (world.lock_path(), theirs.clone());
        let written = Rc::new(Cell::new(None));
        let result = Rc::clone(&written);
        let change = move || result.set(Some(std::fs::write(path, text).is_ok()));
        test_steps::at(steps, Then::Do(Box::new(change)));
        let done = world.install("beta");
        if test_steps::clear() {
            break;
        }
        let now = world.lock_text().unwrap();
        match done {
            Err(err) => {
                assert_eq!(reason(&err), "lock_changed");
                assert!(err.retriable && err.message.contains("Try again"));
                assert_eq!((now, lost), (theirs, 0));
                assert_eq!(written.get(), Some(true));
                refused += 1;
            }
            Ok(_) if written.get() == Some(false) => kept_out += 1,
            // It came before ours was read, so both are in.
            Ok(_) if now.contains("\"folder\"") => assert_eq!(refused, 0),
            Ok(_) => lost += 1,
        }
        steps += 1;
    }
    assert!(refused > 5);
    if cfg!(windows) {
        // A virus scanner can make us try again, which keeps the other program out once more.
        assert_eq!(lost, 0);
        assert!(kept_out >= 1);
    } else {
        assert_eq!((kept_out, lost), (0, 1));
    }
}

/// A change that hangs doesn't hold up the others for ever.
#[test]
fn waiting_for_another_change_ends() {
    let world = before("install");
    let lock = world.project().join(".betterstudio/skills/.lock");
    let file = std::fs::File::options().write(true).open(lock).unwrap();
    file.lock().unwrap();
    let err = world.install("beta").unwrap_err();
    assert_eq!(reason(&err), "busy");
    assert!(err.retriable);
    // Looking and using need no turn.
    assert_eq!(world.store().look().unwrap().len(), 1);
    drop(file);
    assert_eq!(world.install("beta").unwrap().what, What::Installed);
}
