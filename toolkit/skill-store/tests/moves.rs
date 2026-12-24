//! Updating, rolling back and the project's own changes (stage checks 7 and 8).

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use betterstudio_protocol::OperationError;
use betterstudio_protocol::digest::sha256_hex;
use betterstudio_skill_store::{Shelf, State, What};
use support::{FACTS, Make, SECRET, WORKFLOW, World, id, make, reason, version, world};

/// Every file below a folder, with its bytes.
fn bytes(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut all = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        if path.is_dir() {
            let files = bytes(&path).into_iter();
            all.extend(files.map(|(file, bytes)| (format!("{name}/{file}"), bytes)));
        } else {
            all.insert(name, fs::read(path).unwrap());
        }
    }
    all
}

/// The change is refused, and everything in the project is as it was.
fn refused<T: std::fmt::Debug>(
    world: &World,
    change: impl FnOnce() -> Result<T, OperationError>,
) -> OperationError {
    let files = || {
        let mut files = bytes(&world.project());
        files.retain(|name, _| name != ".betterstudio/skills/.lock");
        files
    };
    let before = files();
    let err = change().unwrap_err();
    assert!(before == files(), "{err:?}");
    assert!(!err.message.contains(SECRET), "{err:?}");
    err
}

fn two(id: &str) -> [Make; 2] {
    [make(id, "1.0.0"), make(id, "2.0.0").facts("Newer.\n")]
}

/// `left` and `right` only go together in the same version. The project has the first ones.
fn pair(more: &[&Make]) -> World {
    let left = make("left", "1.0.0").needs("right", "1.0.0", "2.0.0", false);
    let left_two = make("left", "2.0.0").needs("right", "2.0.0", "3.0.0", false);
    let [right, right_two] = two("right");
    let all = [&left, &left_two, &right, &right_two];
    let world = world(&[&all, more].concat());
    for name in ["right", "left"] {
        let first = Some(version("1.0.0"));
        world.store().install(&id(name), first, false).unwrap();
    }
    world
}

/// Stage check 7.
#[test]
fn rolling_back_restores_the_old_version_byte_for_byte() {
    let [one, newer] = two("alpha");
    let world = world(&[&one]);
    world.install("alpha").unwrap();
    let (lock, copy) = (world.lock_text().unwrap(), world.copy("alpha"));
    let files = bytes(&copy);
    assert_eq!(files.len(), 4);

    let world = World {
        shelf: Shelf::with([&one, &newer].map(Make::package)),
        ..world
    };
    let done = world.update(&["alpha"]).unwrap().remove(0);
    assert_eq!(
        (done.what, done.pin.version),
        (What::Updated, version("2.0.0"))
    );
    assert_eq!(done.was.unwrap().version, version("1.0.0"));
    assert_eq!(done.after, world.lock_text().map(String::into_bytes));
    let locked = &world.lock().skills[&id("alpha")];
    let previous = locked.previous.as_ref().unwrap();
    assert_eq!(previous.sha256, one.package().checksum());
    assert_eq!(previous.version, version("1.0.0"));
    let opened = world.open("alpha").unwrap();
    assert_eq!(opened.packages[&id("alpha")].text(FACTS), Some("Newer.\n"));
    // Someone may still be using the old one.
    assert_eq!(bytes(&copy), files);

    let done = world.roll_back(&["alpha"]).unwrap().remove(0);
    assert_eq!(
        (done.what, done.pin.version),
        (What::RolledBack, version("1.0.0"))
    );
    assert_eq!(done.was.unwrap().version, version("2.0.0"));
    assert_eq!(world.lock_text().unwrap(), lock);
    assert_eq!(bytes(&copy), files);

    // The later one is forgotten.
    let err = refused(&world, || world.roll_back(&["alpha"]));
    assert_eq!(reason(&err), "no_earlier_version");

    // BetterStudio brings the old one again, also if its copy is gone or was changed.
    world.update(&["alpha"]).unwrap();
    fs::remove_dir_all(&copy).unwrap();
    world.roll_back(&["alpha"]).unwrap();
    assert_eq!(bytes(&copy), files);
    world.update(&["alpha"]).unwrap();
    fs::write(copy.join(FACTS), "Mine.\n").unwrap();
    let done = world.roll_back(&["alpha"]).unwrap().remove(0);
    assert_eq!(bytes(&copy), files);
    let aside = done.notes.iter().find_map(|note| {
        let (_, aside) = note.split_once("The changed ones are kept in ")?;
        Some(world.project().join(aside.trim_end_matches('.')))
    });
    let mine = fs::read_to_string(aside.unwrap().join(FACTS)).unwrap();
    assert_eq!(mine, "Mine.\n");
    assert_eq!(world.lock_text().unwrap(), lock);
}

/// What a person wrote in a copy stops the skill. Updating it is no way to lose that.
#[test]
fn a_changed_copy_stays_when_its_skill_is_updated() {
    let [one, newer] = two("alpha");
    let world = world(&[&one, &newer]);
    let first = Some(version("1.0.0"));
    world.store().install(&id("alpha"), first, false).unwrap();
    let copy = world.copy("alpha");
    fs::write(copy.join(FACTS), "Mine.\n").unwrap();
    let done = world.update(&["alpha"]).unwrap().remove(0);
    let said = done.sentences().join("\n");
    assert!(
        said.contains("The files of 1.0.0 had been changed. They stay in"),
        "{said}"
    );
    assert!(said.contains(copy.file_name().unwrap().to_str().unwrap()));
    assert_eq!(fs::read_to_string(copy.join(FACTS)).unwrap(), "Mine.\n");
    world.open("alpha").unwrap();
}

#[test]
fn an_update_takes_the_newest_that_is_checked_or_the_one_named() {
    let [one, newer] = two("alpha");
    let three = make("alpha", "3.0.0").status("candidate");
    let world = world(&[&one, &newer, &three]);
    let err = refused(&world, || world.update(&["alpha"]));
    assert_eq!(reason(&err), "not_installed");
    let first = Some(version("1.0.0"));
    world.store().install(&id("alpha"), first, false).unwrap();

    // A dry run says the same and does nothing.
    let lock = world.lock_text();
    let plan = world.store().update(&[(id("alpha"), None)], true).unwrap();
    assert_eq!(plan[0].pin.version, version("2.0.0"));
    assert_eq!(world.lock_text(), lock);
    let done = world.update(&["alpha"]).unwrap();
    assert_eq!(
        (&done[0].pin, &done[0].after),
        (&plan[0].pin, &plan[0].after)
    );

    let nothing = |names: &[&str]| {
        let lock = world.lock_text();
        let done = world.update(names).unwrap().remove(0);
        assert_eq!((done.what, done.was), (What::Nothing, None));
        assert_eq!(world.lock_text(), lock);
        done.notes.join("\n")
    };
    assert!(nothing(&["alpha"]).contains("has 2.0.0 already"));
    world.update(&["alpha@3.0.0"]).unwrap();
    // A candidate is newer, so the newest checked one isn't put in its place unless it's named.
    let said = nothing(&["alpha"]);
    assert!(
        said.contains("is 2.0.0, and the project has 3.0.0, so it stays"),
        "{said}"
    );
    world.update(&["alpha@1.0.0"]).unwrap();
    assert_eq!(world.version("alpha"), "1.0.0");
    world.roll_back(&["alpha"]).unwrap();
    assert_eq!(world.version("alpha"), "3.0.0");

    for (names, why) in [
        (&["alpha@9.0.0"][..], "version_not_released"),
        (&["alpha", "alpha@2.0.0"], "twice"),
        (&[], "no_skill"),
    ] {
        assert_eq!(reason(&refused(&world, || world.update(names))), why);
    }
    assert_eq!(
        reason(&refused(&world, || world.roll_back(&[]))),
        "no_skill"
    );
    let err = refused(&world, || world.roll_back(&["alpha", "alpha"]));
    assert_eq!(reason(&err), "twice");
}

/// The same version with other files is never taken, as the current one or the one before.
#[test]
fn an_update_never_changes_what_a_version_is() {
    let [one, newer] = two("alpha");
    let world = world(&[&one, &newer]);
    let first = Some(version("1.0.0"));
    world.store().install(&id("alpha"), first, false).unwrap();
    world.update(&["alpha"]).unwrap();
    let world = World {
        shelf: Shelf::with([one.facts("Other.\n").package(), newer.package()]),
        ..world
    };
    let err = refused(&world, || world.update(&["alpha@1.0.0"]));
    assert_eq!(reason(&err), "other_checksum");
}

/// A person's own skill: only they update it, and what this computer can't bring back is refused
/// before anything changes.
#[test]
fn a_skill_from_a_folder_is_updated_by_a_person_and_rolled_back_by_anyone() {
    let [one, newer] = two("mine");
    let world = world(&[]);
    let err = refused(&world, || world.update_folder(&one));
    assert_eq!(reason(&err), "not_installed");
    world.install_folder(&one).unwrap();
    let lock = world.lock_text().unwrap();
    let first = world.copy("mine");

    let err = refused(&world, || world.update(&["mine"]));
    assert_eq!(reason(&err), "own_skill");
    assert!(
        err.message.contains("skills update --folder <folder>"),
        "{err:?}"
    );
    assert_eq!(
        reason(&refused(&world, || world.update_folder(&one))),
        "already_installed"
    );
    let err = refused(&world, || world.install_folder(&newer));
    assert!(
        err.message
            .ends_with("`betterstudio skills update --folder <folder>`"),
        "{err:?}"
    );
    let err = refused(&world, || {
        world.update_folder(&one.clone().facts("Other.\n"))
    });
    assert_eq!(reason(&err), "other_checksum");

    // Before the yes, nothing is approved.
    world
        .store()
        .update_approved(newer.package(), None)
        .unwrap();
    assert!(!world.approvals().has(&newer.package().checksum()).unwrap());
    let done = world.update_folder(&newer).unwrap();
    assert_eq!(
        (done.what, world.version("mine").as_str()),
        (What::Updated, "2.0.0")
    );
    world.open("mine").unwrap();
    world.roll_back(&["mine"]).unwrap();
    assert_eq!(world.lock_text().unwrap(), lock);
    world.open("mine").unwrap();

    // Without the copy, only the person has it.
    world.update_folder(&newer).unwrap();
    let kept = world.dir.path().join("kept");
    fs::rename(&first, &kept).unwrap();
    let err = refused(&world, || world.roll_back(&["mine"]));
    assert_eq!(reason(&err), "not_here");
    assert!(err.message.contains("so it stays at 2.0.0"), "{err:?}");
    assert!(
        err.message.contains("skills update --folder <folder>"),
        "{err:?}"
    );
    // A changed one isn't repaired silently.
    fs::rename(&kept, &first).unwrap();
    fs::write(first.join(FACTS), "Changed.\n").unwrap();
    let err = refused(&world, || world.roll_back(&["mine"]));
    assert!(err.message.contains(FACTS), "{err:?}");
    // What the message says works, and keeps a way back to the newer one.
    let done = world.update_folder(&one).unwrap();
    assert!(
        done.notes.iter().any(|note| note.contains("are kept in")),
        "{done:?}"
    );
    assert_eq!(world.version("mine"), "1.0.0");
    world.open("mine").unwrap();
    world.roll_back(&["mine"]).unwrap();
    assert_eq!(world.version("mine"), "2.0.0");

    // On a computer where nobody approved the older one.
    world.update_folder(&one).unwrap();
    fs::remove_dir_all(world.dir.path().join("home/.betterstudio")).unwrap();
    let err = refused(&world, || world.roll_back(&["mine"]));
    assert_eq!(reason(&err), "needs_approval");
}

/// An update never makes BetterStudio's skill of a person's own, or the other way round.
#[test]
fn an_update_never_takes_another_skill_of_the_same_name() {
    let [mine, newer] = two("alpha");
    let mut world = world(&[]);
    world.install_folder(&mine).unwrap();
    let theirs = make("alpha", "5.0.0");
    world.shelf = Shelf::with([theirs.package()]);
    let err = refused(&world, || world.update(&["alpha"]));
    assert!(
        err.message
            .contains("no update will change one into the other"),
        "{err:?}"
    );
    // The person can go on with theirs, and is told that the name is taken.
    let done = world.update_folder(&newer).unwrap();
    assert!(done.flaws[0].contains("this isn't that one"), "{done:?}");

    let world = support::world(&[&theirs]);
    world.install("alpha").unwrap();
    let err = refused(&world, || world.update_folder(&newer));
    assert!(
        err.message
            .contains("no update will change one into the other"),
        "{err:?}"
    );
}

#[test]
fn versions_that_need_each_other_change_in_one_step() {
    let world = pair(&[]);
    let lock = world.lock_text().unwrap();
    // Neither can go first, and each says how both can.
    for name in ["left", "right"] {
        let err = refused(&world, || world.update(&[name]));
        assert_eq!(reason(&err), "skill_version");
        let both = "Update them in one step: `betterstudio skills update left@2.0.0 right@2.0.0`";
        assert!(err.message.ends_with(both), "{err:?}");
    }
    let done = world.update(&["left@2.0.0", "right@2.0.0"]).unwrap();
    assert_eq!(done.len(), 2);
    world.open("left").unwrap();

    for name in ["left", "right"] {
        let err = refused(&world, || world.roll_back(&[name]));
        let both = "Roll them back together: `betterstudio skills rollback left right`";
        assert!(err.message.ends_with(both), "{err:?}");
    }
    world.roll_back(&["right", "left"]).unwrap();
    assert_eq!(world.lock_text().unwrap(), lock);
    world.open("left").unwrap();
}

/// A rollback that would break another skill has no way out if that one has no version before.
#[test]
fn a_rollback_that_fits_nobody_is_refused() {
    let newcomer = make("other", "1.0.0").needs("right", "2.0.0", "3.0.0", false);
    let world = pair(&[&newcomer]);
    world.update(&["left", "right"]).unwrap();
    world.install("other").unwrap();
    let err = refused(&world, || world.roll_back(&["left", "right"]));
    assert!(err.message.contains("`other` needs `right`"), "{err:?}");
    assert!(
        err.message
            .contains("Rolling back `other` too wouldn't help"),
        "{err:?}"
    );
}

/// The new version needs a skill that isn't there, conflicts with one, or closes a circle.
#[test]
fn an_update_is_checked_like_an_install() {
    let [one, newer] = two("alpha");
    let (extra, other) = (make("extra", "1.0.0"), make("other", "1.0.0"));
    let start = |newer: &Make, there: &[&str]| {
        let world = world(&[&one, newer, &extra, &other]);
        let first = Some(version("1.0.0"));
        world.store().install(&id("alpha"), first, false).unwrap();
        there
            .iter()
            .for_each(|name| drop(world.install(name).unwrap()));
        world
    };
    let needs = newer.clone().needs("extra", "1.0.0", "2.0.0", false);
    let world = start(&needs, &[]);
    let err = refused(&world, || world.update(&["alpha"]));
    assert_eq!(reason(&err), "skill_missing");
    let way = "These work, in this order: `betterstudio skills install extra --version 1.0.0`, \
               `betterstudio skills update alpha@2.0.0`";
    assert!(err.message.ends_with(way), "{err:?}");
    world.install("extra").unwrap();
    world.update(&["alpha"]).unwrap();

    let world = start(&newer.clone().list("conflicts", &["other"]), &["other"]);
    let err = refused(&world, || world.update(&["alpha"]));
    assert_eq!(reason(&err), "conflict");

    // The limits of a new version count, and only for one that is new.
    let world = start(&newer.clone().words(2000), &[]);
    let err = refused(&world, || world.update(&["alpha"]));
    assert!(err.message.contains("may have at most 1700"), "{err:?}");
}

/// A skill that another one likes may move on without it, and that is said.
#[test]
fn who_does_without_the_new_version_is_named() {
    let [one, newer] = two("alpha");
    let fan = make("fan", "1.0.0").needs("alpha", "1.0.0", "2.0.0", true);
    let world = world(&[&one, &newer, &fan]);
    let first = Some(version("1.0.0"));
    world.store().install(&id("alpha"), first, false).unwrap();
    world.install("fan").unwrap();
    let done = world.update(&["alpha"]).unwrap().remove(0);
    let said = done.notes.join("\n");
    assert!(said.contains("now do without `alpha`"), "{said}");
    assert!(said.contains("`fan`"), "{said}");
    world.open("fan").unwrap();
}

/// While another skill can't be read, nobody can tell whether a new version conflicts with it. The
/// way back stays open.
#[test]
fn a_skill_that_cant_be_read_stops_updates_and_no_rollback() {
    let [one, newer] = two("alpha");
    let world = world(&[&one, &newer]);
    let first = Some(version("1.0.0"));
    world.store().install(&id("alpha"), first, false).unwrap();
    world.install_folder(&make("mine", "1.0.0")).unwrap();
    world.update(&["alpha"]).unwrap();
    fs::remove_dir_all(world.dir.path().join("home/.betterstudio")).unwrap();
    let err = refused(&world, || world.update(&["alpha@1.0.0"]));
    assert!(
        err.message.contains("while `mine` can't be read"),
        "{err:?}"
    );
    let done = world.roll_back(&["alpha"]).unwrap().remove(0);
    assert!(done.gaps[0].contains("`mine`"), "{done:?}");
}

/// Nothing changes with a lock file that isn't whole, or that is from a newer BetterStudio.
#[test]
fn a_lock_file_that_cant_be_read_stops_both() {
    let world = pair(&[]);
    world.update(&["left", "right"]).unwrap();
    let good = world.lock_text().unwrap();
    for bad in [
        good.replace("  \"skills\"", "<<<<<<< HEAD\n  \"skills\""),
        good.replace("\"format_version\": 1", "\"format_version\": 2"),
        good.replacen("\"sha256\": \"", "\"sha256\": \"x", 1),
        String::new(),
    ] {
        world.bring(&bad);
        refused(&world, || world.update(&["left@1.0.0", "right@1.0.0"]));
        refused(&world, || world.roll_back(&["left", "right"]));
        assert_eq!(world.lock_text().unwrap(), bad);
    }
    // It names a version that this BetterStudio doesn't have, as the one before.
    let other = "0".repeat(64);
    let before = make("right", "1.0.0").package().checksum();
    world.bring(good.replace(&before, &other));
    let err = refused(&world, || world.roll_back(&["left", "right"]));
    assert_eq!(reason(&err), "not_here");
}

/// `[[replace]]` for a part, written for these texts of it.
fn replace(path: &str, fits: &[&str], text: &str) -> String {
    let fits: Vec<_> = fits.iter().map(|fit| sha256_hex(fit.as_bytes())).collect();
    format!("[[replace]]\npath = {path:?}\nfits = {fits:?}\ntext = {text:?}\n")
}

/// Stage check 8: one text for the old version and one for the new.
#[test]
fn the_projects_own_changes_survive_an_update_and_a_rollback() {
    let one = make("alpha", "1.0.0").facts("Old.\n");
    let newer = make("alpha", "2.0.0").facts("New.\n");
    let world = world(&[&one, &newer]);
    let first = Some(version("1.0.0"));
    world.store().install(&id("alpha"), first, false).unwrap();
    let toml = "notes = \"Ours.\"\n".to_owned()
        + &replace(FACTS, &["Old.\n"], "Ours for the old.\n")
        + &replace(FACTS, &["New.\n"], "Ours for the new.\n");
    world.change("alpha", &toml);
    let file = fs::read(world.changes_path("alpha")).unwrap();
    let shown = || {
        let opened = world.open("alpha").unwrap();
        let (package, changes) = (
            &opened.packages[&id("alpha")],
            &opened.changes[&id("alpha")],
        );
        assert_eq!(changes.notes(), Some("Ours."));
        assert_eq!(fs::read(world.changes_path("alpha")).unwrap(), file);
        changes.text(package, FACTS).unwrap().to_owned()
    };
    assert_eq!(shown(), "Ours for the old.\n");
    let done = world.update(&["alpha"]).unwrap().remove(0);
    let note = "The project's own changes in betterstudio.overrides/alpha.toml fit this version";
    assert!(done.notes[0].starts_with(note), "{done:?}");
    assert_eq!(shown(), "Ours for the new.\n");
    world.roll_back(&["alpha"]).unwrap();
    assert_eq!(shown(), "Ours for the old.\n");
    // The package itself is never touched.
    assert_eq!(bytes(&world.copy("alpha"))[FACTS], b"Old.\n");

    let done = world.remove("alpha").unwrap();
    assert!(
        done.notes[0].contains("stay in betterstudio.overrides/alpha.toml"),
        "{done:?}"
    );
    assert_eq!(fs::read(world.changes_path("alpha")).unwrap(), file);
}

/// A skill that was removed left the project's changes to it. They count before it is there again.
#[test]
fn changes_that_wait_for_a_skill_count_for_an_install_and_for_advice() {
    let one = make("alpha", "1.0.0").facts("Old.\n");
    let newer = make("alpha", "2.0.0").facts("New.\n");
    let user = make("user", "1.0.0").needs("alpha", "1.0.0", "3.0.0", false);
    let world = world(&[&one, &newer, &user]);
    let first = Some(version("1.0.0"));
    world.store().install(&id("alpha"), first, false).unwrap();
    let lock = world.lock_text().unwrap();
    world.remove("alpha").unwrap();
    world.change("alpha", &replace(FACTS, &["Old.\n"], "Ours.\n"));

    let err = refused(&world, || world.install("alpha"));
    assert_eq!(reason(&err), "project_changes");
    assert!(
        err.message.contains("`alpha` 2.0.0 can't be installed"),
        "{err:?}"
    );
    // The advice is for the version they fit, though there is a newer one.
    let err = refused(&world, || world.install("user"));
    let advised = "`betterstudio skills install alpha --version 1.0.0`";
    assert!(err.message.ends_with(advised), "{err:?}");
    world.store().install(&id("alpha"), first, false).unwrap();
    world.install("user").unwrap();
    world.open("user").unwrap();

    // If they fit none, no install is advised that would be refused.
    world.remove("user").unwrap();
    world.remove("alpha").unwrap();
    world.change("alpha", &replace(FACTS, &["Other.\n"], "Ours.\n"));
    let err = refused(&world, || world.install("user"));
    assert!(!err.message.contains("skills install alpha"), "{err:?}");
    assert!(
        err.message.contains("the project's own changes don't fit"),
        "{err:?}"
    );

    // An update that needs it is told the version they fit too.
    world.change("alpha", &replace(FACTS, &["Old.\n"], "Ours.\n"));
    let alone = make("grows", "1.0.0");
    let grown = make("grows", "2.0.0").needs("alpha", "1.0.0", "3.0.0", false);
    let shelf = [&one, &newer, &alone, &grown].map(Make::package);
    let world = World {
        shelf: Shelf::with(shelf),
        ..world
    };
    let before = Some(version("1.0.0"));
    world.store().install(&id("grows"), before, false).unwrap();
    let err = refused(&world, || world.update(&["grows"]));
    assert!(err.message.contains(advised), "{err:?}");
    world.store().install(&id("alpha"), first, false).unwrap();
    world.update(&["grows"]).unwrap();
    world.open("grows").unwrap();

    // Putting back the files of a version that the lock file names isn't refused. It stops then.
    world.change("alpha", &replace(FACTS, &["Other.\n"], "Ours.\n"));
    world.bring(&lock);
    fs::remove_dir_all(world.copy("alpha")).unwrap();
    let done = world.install("alpha").unwrap();
    assert_eq!(done.what, What::PutBack);
    assert_eq!(reason(&done.stops[0]), "project_changes");
    assert_eq!(world.lock_text().unwrap(), lock);
}

/// `user` needs `alpha`, which Git took out of the lock file, and the project still has changes to it.
/// Every version that a refusal or the list names can then be installed.
#[test]
fn a_version_named_instead_fits_the_projects_changes() {
    let versions = ["1.0.0", "1.5.0", "2.0.0"];
    let ours = versions.map(|v| make("alpha", v).facts(&format!("{v}\n")));
    let user = make("user", "1.0.0").needs("alpha", "1.0.0", "2.0.0", false);
    let first = Some(version("1.0.0"));
    for fits in [&["1.0.0\n", "2.0.0\n"][..], &["1.0.0\n"]] {
        let world = world(&[&ours[0], &ours[1], &ours[2], &user]);
        let store = world.store();
        store.install(&id("alpha"), first, false).unwrap();
        world.install("user").unwrap();
        world.change("alpha", &replace(FACTS, fits, "Ours.\n"));
        let mut lock = world.lock();
        lock.skills.remove(&id("alpha"));
        world.bring(lock.to_text());

        let err = refused(&world, || world.install("alpha"));
        assert_eq!(reason(&err), "skill_version", "{fits:?}");
        assert!(err.message.contains("`user` needs `alpha`"), "{err:?}");
        let command = "`betterstudio skills install alpha --version 1.0.0`";
        assert!(
            err.message
                .ends_with(&format!("Install this one instead: {command}")),
            "{err:?}"
        );
        let listed = &store.look().unwrap()[&id("user")].stops[0].message;
        assert!(listed.contains(command), "{listed}");
        store.install(&id("alpha"), first, false).unwrap();
        world.open("user").unwrap();
    }

    // If they fit none that `user` can use, none is named.
    let world = world(&[&ours[0], &ours[1], &ours[2], &user]);
    world.store().install(&id("alpha"), first, false).unwrap();
    world.install("user").unwrap();
    world.change("alpha", &replace(FACTS, &["2.0.0\n"], "Ours.\n"));
    let mut lock = world.lock();
    lock.skills.remove(&id("alpha"));
    world.bring(lock.to_text());
    let err = refused(&world, || world.install("alpha"));
    assert_eq!(reason(&err), "skill_version");
    assert!(!err.message.contains("skills install"), "{err:?}");
}

/// Another computer gets the skill's files from its folder again, whatever became of the changes.
#[test]
fn a_folder_is_put_back_though_the_projects_changes_dont_fit() {
    let mine = make("mine", "1.0.0");
    let world = world(&[]);
    world.install_folder(&mine).unwrap();
    let lock = world.lock_text().unwrap();
    for changes in [
        replace(FACTS, &["Other.\n"], "Ours.\n"),
        "notes = 1\n".into(),
    ] {
        world.change("mine", &changes);
        fs::remove_dir_all(world.copy("mine")).unwrap();
        let done = world.install_folder(&mine).unwrap();
        assert_eq!(done.what, What::PutBack);
        assert_eq!(reason(&done.stops[0]), "project_changes");
        assert_eq!(world.lock_text().unwrap(), lock);
    }
}

/// Where the disk ignores capitals, such a file is used, so it isn't called unused.
#[test]
fn a_name_with_capitals_is_called_what_it_is_on_this_disk() {
    let world = world(&[&make("alpha", "1.0.0")]);
    world.install("alpha").unwrap();
    world.change("alpha", "notes = \"Ours.\"\n");
    let right = world.changes_path("alpha");
    let wrong = right.with_file_name("Alpha.toml");
    fs::rename(&right, &wrong).unwrap();
    let store = world.store();
    let look = store.look().unwrap();
    let text = store.unused_changes(&look).unwrap();
    if right.exists() {
        assert!(look[&id("alpha")].changes.is_some());
        assert!(text.contains("are used here"), "{text}");
        assert!(
            text.contains("Rename them to these: `alpha.toml`"),
            "{text}"
        );
        assert!(!text.contains("belong to no skill"), "{text}");
    } else {
        assert!(look[&id("alpha")].changes.is_none());
        assert!(text.contains("belong to no skill of this project: `Alpha.toml`"));
        // With both there, only the right one is used.
        world.change("alpha", "notes = \"Ours.\"\n");
        let text = store.unused_changes(&look).unwrap();
        assert!(text.contains("belong to no skill of this project: `Alpha.toml`"));
    }
}

/// A file that nothing uses is mentioned, and one with an odd name only counted.
#[test]
fn a_wrong_name_for_the_projects_changes_is_mentioned() {
    let world = world(&[&make("alpha", "1.0.0")]);
    let said = || {
        let store = world.store();
        store.unused_changes(&store.look().unwrap())
    };
    world.install("alpha").unwrap();
    assert_eq!(said(), None);
    world.change("alpha", "notes = \"Ours.\"\n");
    let folder = world.project().join("betterstudio.overrides");
    fs::write(folder.join(".gitkeep"), "").unwrap();
    assert_eq!(said(), None);
    fs::write(folder.join("alpha.toml.txt"), "").unwrap();
    fs::write(folder.join("alfa.toml"), "skill = \"alpha\"").unwrap();
    let text = said().unwrap();
    assert!(
        text.contains("of this project: `alfa.toml`, `alpha.toml.txt`. "),
        "{text}"
    );
    fs::write(folder.join(format!("{SECRET} now.toml")), "").unwrap();
    let text = said().unwrap();
    assert!(
        text.contains("and 1 with other signs in their names"),
        "{text}"
    );
    assert!(!text.contains(SECRET), "{text}");
    // Also of a skill that isn't in the project any more.
    world.remove("alpha").unwrap();
    assert!(said().unwrap().contains("`alpha.toml`,"));
}

/// The person says yes to one version taking the place of another, and Git brings a third meanwhile.
#[test]
fn a_yes_is_only_for_the_version_that_was_shown() {
    let [one, two] = two("mine");
    let three = make("mine", "3.0.0");
    let world = world(&[]);
    world.install_folder(&one).unwrap();
    let store = world.store();
    let shown = store.update_approved(two.package(), None).unwrap().was;
    world.update_folder(&three).unwrap();
    let err = refused(&world, || {
        store.update_approved(two.package(), shown.as_ref())
    });
    assert_eq!(reason(&err), "changed_meanwhile");
    assert!(err.message.contains("3.0.0"), "{err:?}");

    // Or another package with the very version that was shown.
    let mut lock = world.lock();
    let mine = lock.skills.get_mut(&id("mine")).unwrap();
    mine.previous = None;
    mine.current.clone_from(shown.as_ref().unwrap());
    mine.current.sha256 = "0".repeat(64);
    world.bring(lock.to_text());
    let err = refused(&world, || {
        store.update_approved(two.package(), shown.as_ref())
    });
    assert_eq!(reason(&err), "changed_meanwhile");
    assert!(!world.approvals().has(&two.package().checksum()).unwrap());
}

/// Whoever updated isn't told to go back in a way that would be refused.
#[test]
fn an_update_says_whether_there_is_a_way_back() {
    let [one, two] = two("mine");
    let world = world(&[]);
    let no_way = |done: &betterstudio_skill_store::Done| {
        let mut notes = done.notes.iter();
        notes.any(|note| note.starts_with("Rolling back to 1.0.0 would be refused"))
    };
    world.install_folder(&one).unwrap();
    let done = world.update_folder(&two).unwrap();
    assert!(done.can_go_back && !no_way(&done), "{done:?}");
    let done = world.roll_back(&["mine"]).unwrap().remove(0);
    assert!(!done.can_go_back && !no_way(&done), "{done:?}");

    let page = world.copy("mine").join(FACTS);
    let good = fs::read(&page).unwrap();
    fs::write(&page, "Changed.\n").unwrap();
    let done = world.update_folder(&two).unwrap();
    assert!(!done.can_go_back && no_way(&done), "{done:?}");
    refused(&world, || world.roll_back(&["mine"]));

    // The project's own changes can be in the way too.
    fs::write(&page, good).unwrap();
    world.roll_back(&["mine"]).unwrap();
    world.change("mine", &replace(FACTS, &["Newer.\n"], "Ours.\n"));
    let done = world.update_folder(&two).unwrap();
    assert!(!done.can_go_back && no_way(&done), "{done:?}");
    refused(&world, || world.roll_back(&["mine"]));

    // Or another skill, which the update was for.
    let user = make("user", "1.0.0").needs("mine", "2.0.0", "3.0.0", false);
    let world = support::world(&[&user]);
    world.install_folder(&two).unwrap();
    world.install("user").unwrap();
    let mut lock = world.lock();
    let pin = &mut lock.skills.get_mut(&id("mine")).unwrap().current;
    (pin.version, pin.sha256) = (version("1.0.0"), one.package().checksum());
    world.bring(lock.to_text());
    world.install_folder(&one).unwrap();
    let done = world.update_folder(&two).unwrap();
    assert!(!done.can_go_back && no_way(&done), "{done:?}");
    let err = refused(&world, || world.roll_back(&["mine"]));
    assert!(err.message.contains("`user` needs `mine`"), "{err:?}");

    // Two that go together have a way back together.
    let world = pair(&[]);
    for done in world.update(&["left", "right"]).unwrap() {
        assert!(done.can_go_back && !no_way(&done), "{done:?}");
    }
}

/// Changes that the other version doesn't fit are never dropped: whoever wants it hears it first.
#[test]
fn a_version_that_the_projects_changes_dont_fit_is_refused() {
    let one = make("alpha", "1.0.0").facts("Old.\n");
    let newer = make("alpha", "2.0.0").facts("New.\n");
    let user = make("user", "1.0.0").needs("alpha", "1.0.0", "3.0.0", false);
    let world = world(&[&one, &newer, &user]);
    let first = Some(version("1.0.0"));
    world.store().install(&id("alpha"), first, false).unwrap();
    world.install("user").unwrap();
    world.change("alpha", &replace(FACTS, &["Old.\n"], "Ours.\n"));
    world.open("user").unwrap();

    let err = refused(&world, || world.update(&["alpha"]));
    assert_eq!(reason(&err), "project_changes");
    let new = sha256_hex(b"New.\n");
    for part in [
        "betterstudio.overrides/alpha.toml, line 5",
        FACTS,
        &new,
        "2.0.0",
    ] {
        assert!(err.message.contains(part), "{part}: {err:?}");
    }
    // The person decides that the text is still right, and the update goes through.
    world.change("alpha", &replace(FACTS, &["Old.\n", "New.\n"], "Ours.\n"));
    let updated = world.lock_text().unwrap();
    world.update(&["alpha"]).unwrap();
    world.open("user").unwrap();

    // Or it only fits the new one by now.
    world.change("alpha", &replace(FACTS, &["New.\n"], "Ours.\n"));
    let err = refused(&world, || world.roll_back(&["alpha"]));
    assert_eq!(reason(&err), "project_changes");

    // If the mismatch comes another way, such as with Git, the skill stops, and so does its user.
    world.bring(&updated);
    let skill = world.look("alpha");
    assert_eq!(
        (skill.state, reason(&skill.stops[0])),
        (State::Stopped, "project_changes")
    );
    let err = world.open("alpha").unwrap_err();
    assert!(err.message.contains("line 5, `replace[0].fits`"), "{err:?}");
    let err = world.open("user").unwrap_err();
    assert!(
        err.message
            .contains("`alpha`, which it needs: the project's own"),
        "{err:?}"
    );
}

/// A part that the new version doesn't have, and a file nobody can read.
#[test]
fn changes_to_a_part_that_is_gone_or_a_broken_file_stop_too() {
    let one = make("alpha", "1.0.0").workflow("Work.\n");
    let newer = make("alpha", "2.0.0");
    let world = world(&[&one, &newer]);
    let first = Some(version("1.0.0"));
    world.store().install(&id("alpha"), first, false).unwrap();
    world.change("alpha", &replace(WORKFLOW, &["Work.\n"], "Ours.\n"));
    let err = refused(&world, || world.update(&["alpha"]));
    assert!(
        err.message.contains("isn't a part of version 2.0.0"),
        "{err:?}"
    );

    for bad in [
        "<<<<<<< HEAD\n",
        "tools = [\"studio.read\"]\n",
        "requires = []\n",
    ] {
        world.change("alpha", bad);
        assert_eq!(reason(&world.open("alpha").unwrap_err()), "project_changes");
        assert_eq!(
            reason(&refused(&world, || world.update(&["alpha"]))),
            "project_changes"
        );
    }
    // A skill that has none isn't touched by any of that.
    fs::remove_file(world.changes_path("alpha")).unwrap();
    world.update(&["alpha"]).unwrap();
}

/// The one use of a skill may have 4,000 tokens, and the project's own words count.
#[test]
fn the_projects_words_count_too() {
    let base = make("base", "1.0.0").words(635).workflow("Work.\n");
    let user = make("user", "1.0.0")
        .words(635)
        .needs("base", "1.0.0", "2.0.0", false);
    let install = |toml: Option<&str>| {
        let world = world(&[&base, &user]);
        world.install("base").unwrap();
        toml.into_iter().for_each(|toml| world.change("base", toml));
        world
            .install("user")
            .map(drop)
            .map_err(|err| reason(&err).to_owned())
    };
    assert_eq!(install(None), Ok(()));
    let long = Err("too_long_together".into());
    let notes = format!("notes = \"{}\"\n", "word ".repeat(100));
    assert_eq!(install(Some(&notes)), long);
    assert_eq!(install(Some("notes = \"Few.\"\n")), Ok(()));
    let words = |n| replace(WORKFLOW, &["Work.\n"], &"word ".repeat(n));
    assert_eq!(install(Some(&words(600))), long);
    assert_eq!(install(Some(&words(6))), Ok(()));
}

/// An editor may have a file open so that nobody can take it away.
#[cfg(windows)]
#[test]
fn a_file_held_open_stops_a_change_halfway() {
    use std::os::windows::fs::OpenOptionsExt;
    const READ: u32 = 1;
    let world = pair(&[]);
    let changed = world.copy("right").join(FACTS);
    world.update(&["left", "right"]).unwrap();
    fs::write(&changed, "Mine.\n").unwrap();
    // The changed copy can't be put aside, after the other skill's was written.
    let held = fs::File::options()
        .read(true)
        .share_mode(READ)
        .open(&changed);
    let lock = world.lock_text();
    let err = world.roll_back(&["left", "right"]).unwrap_err();
    assert!(err.message.contains("stay as they were"), "{err:?}");
    assert_eq!(world.lock_text(), lock);
    world.open("left").unwrap();
    drop(held);
    world.roll_back(&["left", "right"]).unwrap();
    world.open("left").unwrap();
}
