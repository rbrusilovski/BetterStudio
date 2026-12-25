//! Changes that are stopped, fail or happen at the same time: the project has the old skills or the
//! new ones, never a mix.

mod support;

use std::cell::Cell;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::sync::Barrier;
use std::time::{Duration, Instant};

use betterstudio_protocol::OperationError;
use betterstudio_skill_package::{Origin, Pin};
use betterstudio_skill_store::test_steps::{self, Then};
use betterstudio_skill_store::{Approvals, Computer, Shelf, State, Store, UNCONFIRMED, What};
use support::{Make, World, id, make, reason, version, world};

/// The change under test, in a world made by [`before`].
type Change = fn(&Store<'_>) -> Result<(), OperationError>;

const CHANGES: [(&str, Change); 9] = [
    ("install", |s| s.install(&id("beta"), None, false).map(drop)),
    ("remove", |s| s.remove(&id("alpha"), false).map(drop)),
    ("put_back", |s| {
        s.install(&id("alpha"), None, false).map(drop)
    }),
    ("from_folder", |s| {
        let package = make("gamma", "1.0.0").package();
        s.install_approved(package, false).map(drop)
    }),
    ("update", |s| {
        s.update(&[(id("alpha"), None)], false).map(drop)
    }),
    ("update_two", |s| {
        let two = ["left", "right"].map(|name| (id(name), None));
        s.update(&two, false).map(drop)
    }),
    ("update_from_folder", |s| {
        let was = Pin {
            version: version("1.0.0"),
            sha256: make("gamma", "1.0.0").package().checksum(),
            from: Origin::Folder,
        };
        let package = make("gamma", "2.0.0").package();
        s.update_approved(package, Some(&was)).map(drop)
    }),
    ("roll_back_two", |s| {
        s.roll_back(&["left", "right"].map(id), false).map(drop)
    }),
    ("roll_back_changed", |s| {
        s.roll_back(&[id("alpha")], false).map(drop)
    }),
];

/// What BetterStudio comes with here. Each `left` needs its own `right`.
fn shipped() -> [Make; 7] {
    [
        make("alpha", "1.0.0"),
        make("alpha", "2.0.0"),
        make("beta", "1.0.0"),
        make("left", "1.0.0").needs("right", "1.0.0", "2.0.0", false),
        make("left", "2.0.0").needs("right", "2.0.0", "3.0.0", false),
        make("right", "1.0.0"),
        make("right", "2.0.0"),
    ]
}

fn before(name: &str) -> World {
    let world = world(&shipped().each_ref());
    for name in ["alpha", "right", "left"] {
        let first = Some(version("1.0.0"));
        world.store().install(&id(name), first, false).unwrap();
    }
    if name != "from_folder" {
        world.install_folder(&make("gamma", "1.0.0")).unwrap();
    }
    // So that there is something to put aside.
    let spoil = || std::fs::write(world.copy("alpha").join("SKILL.md"), "Changed.\n").unwrap();
    match name {
        "put_back" => spoil(),
        "roll_back_two" => {
            let two = ["left", "right"].map(|name| (id(name), None));
            world.store().update(&two, false).unwrap();
        }
        "roll_back_changed" => {
            spoil();
            let one = [(id("alpha"), None)];
            world.store().update(&one, false).unwrap();
        }
        _ => {}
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
        change(&world.store()).unwrap();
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
    change(&world.store()).unwrap();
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
            let done = change(&world.store());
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
        let (_, change) = CHANGES.iter().find(|(other, _)| *other == name).unwrap();
        change(&store).unwrap();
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

/// Installs `name` while others do the same. On a slow disk they can take longer than the 10 s that
/// one waits for its turn. It is then told that it did nothing, and does as it is told: it tries
/// again, at most once for each of the `others`.
fn install_among(world: &World, name: &str, others: usize) -> What {
    for _ in 0..=others {
        let started = Instant::now();
        match world.install(name) {
            Ok(done) => return done.what,
            Err(err) => {
                assert!(reason(&err) == "busy" && err.retriable, "{err:?}");
                let waited = started.elapsed();
                assert!(waited >= Duration::from_secs(10), "only {waited:?}");
            }
        }
    }
    panic!("{name} never got its turn");
}

/// Eight skills at once in one project, each twice: each is done, and none is lost. One of the two
/// installs it and the other finds it there, so an install that said it did nothing did nothing.
#[test]
fn installs_at_the_same_time_all_count() {
    let names: Vec<String> = (0..8).map(|nth| format!("skill-{nth}")).collect();
    let makes: Vec<_> = names.iter().map(|name| make(name, "1.0.0")).collect();
    let world = world(&makes.iter().collect::<Vec<_>>());
    let start = Barrier::new(16);
    let done: Vec<What> = std::thread::scope(|scope| {
        let install = |name: &String| {
            let (world, start, name) = (&world, &start, name.clone());
            scope.spawn(move || {
                start.wait();
                install_among(world, &name, 15)
            })
        };
        let running: Vec<_> = names.iter().chain(&names).map(install).collect();
        running.into_iter().map(|one| one.join().unwrap()).collect()
    });
    for (nth, name) in names.iter().enumerate() {
        let two = [done[nth], done[nth + 8]];
        assert!(
            two.contains(&What::Installed) && two.contains(&What::Nothing),
            "{name}: {two:?}"
        );
    }
    assert_eq!(world.lock().skills.len(), 8);
    for name in &names {
        world.open(name).unwrap();
    }
}

/// Eight updates and rollbacks of one skill at once: they go one after the other, and what the lock
/// file says in the end can be used.
#[test]
fn updates_and_rollbacks_at_the_same_time_leave_one_that_works() {
    let world = before("update");
    let start = Barrier::new(8);
    std::thread::scope(|scope| {
        for nth in 0..8 {
            let (world, start) = (&world, &start);
            scope.spawn(move || {
                start.wait();
                if nth % 2 == 0 {
                    world.store().update(&[(id("alpha"), None)], false).unwrap();
                } else if let Err(err) = world.store().roll_back(&[id("alpha")], false) {
                    assert_eq!(reason(&err), "no_earlier_version");
                }
                world.open("alpha").unwrap();
            });
        }
    });
    let locked = &world.lock().skills[&id("alpha")];
    let now = locked.current.version;
    match &locked.previous {
        Some(previous) => assert_eq!(
            (now, previous.version),
            (version("2.0.0"), version("1.0.0"))
        ),
        None => assert_eq!(now, version("1.0.0")),
    }
    assert_eq!(world.leftovers(), [""; 0]);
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

/// Another program writes the lock file at each step of a change. What it wrote is never lost, but
/// for one moment on Windows. There it is kept from writing just before the replacement, and told
/// so, but a program that puts a new file in the place of the old one, as Git does, isn't. Elsewhere
/// the two files are swapped, and what came out goes back.
#[test]
fn a_lock_file_that_changes_meanwhile_is_left_alone() {
    // How it writes: over the file that is there, or as Git does, with a new one.
    let over: fn(&Path, &str) -> bool = |path, text| std::fs::write(path, text).is_ok();
    let instead: fn(&Path, &str) -> bool = |path, text| {
        let new = path.with_extension("theirs");
        std::fs::write(&new, text).unwrap();
        std::fs::rename(new, path).is_ok()
    };
    let changes = CHANGES.iter().filter(|(name, _)| *name != "put_back");
    let changes = changes.flat_map(|change| [(change, over, false), (change, instead, true)]);
    for ((name, change), write, new_file) in changes {
        let (mut steps, mut refused, mut kept_out, mut told, mut lost) = (0, 0, 0, 0, 0);
        loop {
            let world = before(name);
            // Something that no change here does.
            let theirs = world.lock_text().unwrap() + "\n\n";
            let (path, text) = (world.lock_path(), theirs.clone());
            let written = Rc::new(Cell::new(None));
            let result = Rc::clone(&written);
            let other = move || result.set(Some(write(&path, &text)));
            test_steps::at(steps, Then::Do(Box::new(other)));
            let done = change(&world.store());
            if test_steps::clear() {
                break;
            }
            let now = world.lock_text().unwrap();
            match done {
                Err(err) => {
                    assert_eq!(now, theirs, "{name}, step {steps}: {err:?}");
                    assert_eq!(written.get(), Some(true));
                    match reason(&err) {
                        "lock_changed" => {
                            assert!(err.retriable && err.message.contains("Try again"));
                            refused += 1;
                        }
                        // They wrote over ours, right after it was there.
                        reason => {
                            assert_eq!(reason, UNCONFIRMED);
                            told += 1;
                        }
                    }
                }
                Ok(()) if written.get() == Some(false) => kept_out += 1,
                // It came before ours was read, so nothing was refused yet.
                Ok(()) => lost += usize::from(refused > 0),
            }
            assert_eq!(world.leftovers(), [""; 0], "{name}, step {steps}");
            steps += 1;
        }
        if cfg!(windows) {
            assert!(refused >= 2, "{name}: {refused}");
            // A virus scanner can make us try again, which keeps the other out once more.
            assert!(new_file || kept_out >= 1, "{name}");
            assert_eq!((told, lost.min(usize::from(new_file))), (0, lost), "{name}");
        } else {
            assert!(refused >= 3, "{name}: {refused}");
            // At each of the two looks after the swap.
            assert_eq!((told, kept_out, lost), (2, 0, 0), "{name}");
        }
    }
}

/// The project has no lock file when a change starts, and another program makes one meanwhile.
#[test]
fn a_first_lock_file_that_appears_meanwhile_is_left_alone() {
    let theirs = "{ \"format_version\": 1, \"skills\": {} }\n";
    let (mut steps, mut refused) = (0, 0);
    loop {
        let world = world(&shipped().each_ref());
        let path = world.lock_path();
        test_steps::at(
            steps,
            Then::Do(Box::new(move || std::fs::write(path, theirs).unwrap())),
        );
        let done = world.install("beta");
        if test_steps::clear() {
            break;
        }
        match done {
            Err(err) => {
                assert_eq!(reason(&err), "lock_changed", "step {steps}");
                assert_eq!(world.lock_text().unwrap(), theirs);
                refused += 1;
            }
            Ok(_) => {
                assert_eq!(refused, 0, "step {steps}: theirs is lost");
                assert_eq!(world.lock().skills.len(), 1);
            }
        }
        steps += 1;
    }
    assert!(refused >= 3);
}

/// The number of the step of installing `beta` that is right before the swap. The next two, which are
/// the last, are the looks after it.
#[cfg(unix)]
fn right_before_the_swap() -> usize {
    let mut steps = 0;
    loop {
        let world = before("install");
        test_steps::at(steps, Then::Do(Box::new(|| {})));
        world.install("beta").unwrap();
        if test_steps::clear() {
            return steps - 3;
        }
        steps += 1;
    }
}

/// The file with what another program wrote, which the message names.
#[cfg(unix)]
fn kept_file(world: &World, err: &OperationError) -> std::path::PathBuf {
    assert_eq!(reason(err), UNCONFIRMED);
    assert!(!err.retriable);
    let (_, kept) = err.message.rsplit_once(" is kept in ").unwrap();
    assert!(kept.starts_with(".betterstudio"), "{kept}");
    world.project().join(kept)
}

/// The other program saves right before the swap and once more right after it. Only one of the two can
/// be in place. The other is kept, and nobody is told that the file was left as it is.
#[cfg(unix)]
#[test]
fn a_second_save_right_after_the_first_is_kept() {
    let over: fn(&Path, &str) = |path, text| std::fs::write(path, text).unwrap();
    let instead: fn(&Path, &str) = |path, text| {
        let new = path.with_extension("theirs");
        std::fs::write(&new, text).unwrap();
        std::fs::rename(new, path).unwrap();
    };
    let swap = right_before_the_swap();
    for save in [over, instead] {
        let world = before("install");
        let first = world.lock_text().unwrap() + "\n";
        let second = first.clone() + "\n";
        let (path, texts) = (world.lock_path(), (first.clone(), second.clone()));
        let saves = move || {
            save(&path, &texts.0);
            let again = move || save(&path, &texts.1);
            test_steps::at(0, Then::Do(Box::new(again)));
        };
        test_steps::at(swap, Then::Do(Box::new(saves)));
        let err = world.install("beta").unwrap_err();
        assert!(!test_steps::clear(), "both saves were made");
        let kept = std::fs::read_to_string(kept_file(&world, &err)).unwrap();
        assert_eq!((world.lock_text().unwrap(), kept), (first, second));
        assert!(!err.message.contains("left as it is"), "{err:?}");
    }
}

/// The other program takes the lock file away again in the moment that its change would go back. What
/// it wrote is kept, and the message says where.
#[cfg(unix)]
#[test]
fn a_change_that_cant_go_back_is_kept() {
    let world = before("install");
    let (path, theirs) = (world.lock_path(), world.lock_text().unwrap() + "\n");
    let text = theirs.clone();
    let swap = move || {
        std::fs::write(&path, text).unwrap();
        test_steps::at(
            0,
            Then::Do(Box::new(move || std::fs::remove_file(path).unwrap())),
        );
    };
    test_steps::at(right_before_the_swap(), Then::Do(Box::new(swap)));
    let err = world.install("beta").unwrap_err();
    let kept = kept_file(&world, &err);
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), theirs);
    // Also by the next change.
    world.install("beta").unwrap();
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), theirs);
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
    assert_eq!(world.store().look().unwrap().len(), 4);
    drop(file);
    assert_eq!(world.install("beta").unwrap().what, What::Installed);
}
