//! Stage checks 4 and 5 of roadmap 2B: the exact version in the lock file, the same bytes on a
//! second computer or a clear refusal, and a changed copy that is never used.

mod support;

use std::fs;

use betterstudio_protocol::ErrorCode;
use betterstudio_skill_package::{LOCK_FILE, Origin, Package};
use betterstudio_skill_store::{State, What};
use support::{SECRET, World, id, make, reason, version, world};

#[test]
fn installing_records_the_exact_version_and_checksum() {
    let (one, two) = (make("alpha", "1.0.0"), make("alpha", "1.10.0"));
    let world = world(&[&one, &two, &make("alpha", "1.9.0")]);
    // Trying it first changes nothing.
    let plan = world.store().install(&id("alpha"), None, true).unwrap();
    assert_eq!((plan.what, plan.before), (What::Installed, None));
    assert_eq!(world.lock_text(), None);
    assert!(!world.project().join(".betterstudio/skills").exists());

    let done = world.install("alpha").unwrap();
    assert_eq!(done.what, What::Installed);
    assert_eq!(done.after, plan.after);
    // The newest by number, not by letters.
    let pin = &world.lock().skills[&id("alpha")].current;
    assert_eq!(pin.version, version("1.10.0"));
    assert_eq!(pin.sha256, two.package().checksum());
    assert_eq!(pin.from, Origin::Betterstudio);
    // What the copy holds, and what a use gives, is the package.
    let files = |package: &Package| -> Vec<(String, String)> {
        (package.files())
            .map(|(p, t)| (p.into(), t.into()))
            .collect()
    };
    let copy = Package::read_copy(&world.copy("alpha")).unwrap();
    assert_eq!(files(&copy), files(&two.package()));
    let opened = world.open("alpha").unwrap();
    assert_eq!(files(&opened.packages[&id("alpha")]), files(&two.package()));

    // Again: nothing to do, and nothing done.
    let before = world.lock_text();
    assert_eq!(world.install("alpha").unwrap().what, What::Nothing);
    assert_eq!(world.lock_text(), before);
    assert_eq!(world.leftovers(), [""; 0]);
}

#[test]
fn a_named_version_is_installed_and_another_one_is_an_update() {
    let world = world(&[&make("alpha", "1.0.0"), &make("alpha", "2.0.0")]);
    let install = |v| world.store().install(&id("alpha"), Some(version(v)), false);
    assert_eq!(
        reason(&install("3.0.0").unwrap_err()),
        "version_not_released"
    );
    install("1.0.0").unwrap();
    let err = install("2.0.0").unwrap_err();
    assert_eq!(reason(&err), "already_installed");
    assert!(err.message.contains("Remove `alpha` first"), "{err:?}");
    // Without a version it means the one the project has, never the newest.
    assert_eq!(
        world.install("alpha").unwrap().pin.version,
        version("1.0.0")
    );
}

#[test]
fn a_candidate_must_be_named() {
    let dir = tempfile::tempdir().unwrap();
    let folder = make("alpha", "1.0.0").write(dir.path());
    let toml = fs::read_to_string(folder.join("skill.toml")).unwrap();
    let toml = toml.replace("\"preview\"", "\"candidate\"");
    fs::write(folder.join("skill.toml"), toml).unwrap();
    let mut world = world(&[]);
    world.shelf = betterstudio_skill_store::Shelf::from_folder(dir.path());
    let err = world.install("alpha").unwrap_err();
    assert_eq!(reason(&err), "version_not_released");
    assert!(err.message.contains("1.0.0"), "{err:?}");
    let named = Some(version("1.0.0"));
    world.store().install(&id("alpha"), named, false).unwrap();
}

/// A computer with the same lock file and the same BetterStudio gets the same bytes, also when a
/// newer version is out.
#[test]
fn a_second_computer_gets_the_same_bytes() {
    let old = make("alpha", "1.0.0");
    let first = world(&[&old]);
    first.install("alpha").unwrap();
    let second = world(&[&old, &make("alpha", "1.1.0")]);
    second.bring(first.lock_text().unwrap());

    assert_eq!(second.look("alpha").state, State::Ready);
    let opened = second.open("alpha").unwrap();
    let package = &opened.packages[&id("alpha")];
    assert_eq!(package.checksum(), old.package().checksum());
    // The use put the copy back, and never touched the lock file.
    assert!(second.copy("alpha").is_dir());
    assert_eq!(second.lock_text(), first.lock_text());

    fs::remove_dir_all(second.copy("alpha")).unwrap();
    assert_eq!(second.install("alpha").unwrap().what, What::PutBack);
    assert_eq!(second.lock_text(), first.lock_text());
}

/// Git on Windows can check the lock file out with CRLF, and a package's folder too.
#[test]
fn windows_line_endings_change_nothing() {
    let released = make("alpha", "1.0.0");
    let first = world(&[&released]);
    first.install("alpha").unwrap();
    let second = world(&[&released]);
    let crlf = first.lock_text().unwrap().replace('\n', "\r\n");
    second.bring(&crlf);
    assert_eq!(second.install("alpha").unwrap().what, What::PutBack);
    second.open("alpha").unwrap();
    assert_eq!(second.lock_text().unwrap(), crlf);

    let dir = tempfile::tempdir().unwrap();
    let beta = make("beta", "1.0.0");
    let folder = beta.write(dir.path());
    for file in [
        "skill.toml",
        "SKILL.md",
        "knowledge/facts.md",
        "licenses.json",
    ] {
        let text = fs::read_to_string(folder.join(file)).unwrap();
        fs::write(folder.join(file), text.replace('\n', "\r\n")).unwrap();
    }
    let package = Package::read_folder(&folder).unwrap();
    second.store().install_approved(package, false).unwrap();
    let pin = second.lock().skills[&id("beta")].current.clone();
    assert_eq!(pin.sha256, beta.package().checksum());
    // In the copy the same change is a change.
    let page = second.copy("beta").join("SKILL.md");
    let text = fs::read_to_string(&page).unwrap();
    fs::write(&page, text.replace('\n', "\r\n")).unwrap();
    let err = second.open("beta").unwrap_err();
    assert_eq!(reason(&err), "changed");
    assert!(err.message.contains("SKILL.md: was changed"), "{err:?}");
}

#[test]
fn a_version_this_computer_lacks_is_a_clear_refusal() {
    let alpha = make("alpha", "1.0.0");
    let first = world(&[&alpha]);
    first.install("alpha").unwrap();
    first.install_folder(&make("beta", "1.0.0")).unwrap();

    // An older BetterStudio, and a person who approved nothing.
    let second = world(&[]);
    second.bring(first.lock_text().unwrap());
    for (name, state, code, says) in [
        (
            "alpha",
            State::NotHere,
            ErrorCode::CapabilityUnavailable,
            "update BetterStudio",
        ),
        (
            "beta",
            State::NeedsApproval,
            ErrorCode::ApprovalRequired,
            "Ask the person for its folder",
        ),
    ] {
        let skill = second.look(name);
        let err = second.open(name).unwrap_err();
        assert_eq!((skill.state, err.code), (state, code));
        assert!(skill.package.is_none());
        let pin = &second.lock().skills[&id(name)].current;
        for text in [&skill.stops[0].message, &err.message] {
            assert!(text.contains(says), "{text}");
            assert!(
                text.contains(&pin.sha256) && text.contains("1.0.0"),
                "{text}"
            );
            assert!(!text.contains(SECRET), "{text}");
        }
        // Asking to install it by its ID gives the same answer.
        assert_eq!(reason(&second.install(name).unwrap_err()), reason(&err));
    }
}

/// The word in the lock file is no reason to trust a package, and neither is a copy that is there.
#[test]
fn a_copy_nobody_approved_is_never_used() {
    let first = world(&[]);
    first.install_folder(&make("beta", "1.0.0")).unwrap();
    let copy = first.copy("beta");
    // Someone sends the whole project, copies and all, and says that it came with BetterStudio.
    fs::remove_dir_all(first.dir.path().join("home")).unwrap();
    fs::create_dir(first.dir.path().join("home")).unwrap();
    assert!(copy.is_dir());
    assert_eq!(first.look("beta").state, State::NeedsApproval);
    first.bring(first.lock_text().unwrap().replace("folder", "betterstudio"));
    let skill = first.look("beta");
    assert_eq!(skill.state, State::NotHere);
    assert!(!format!("{skill:?}").contains(SECRET));
    assert!(first.open("beta").is_err());
    assert!(first.install("beta").is_err());

    // The person says yes here too. The project stays as it is.
    let before = first.lock_text();
    let done = first.install_folder(&make("beta", "1.0.0")).unwrap();
    assert_eq!(done.what, What::Nothing);
    assert_eq!(first.lock_text(), before);
    first.open("beta").unwrap();
}

#[test]
fn the_same_version_with_other_files_is_refused() {
    let world = world(&[&make("alpha", "1.0.0")]);
    world.install_folder(&make("beta", "1.0.0")).unwrap();
    let before = world.lock_text();
    let other = make("beta", "1.0.0").words(1);
    let err = world.install_folder(&other).unwrap_err();
    assert_eq!(reason(&err), "other_checksum");
    // An ID that BetterStudio's own skill has.
    let err = world.install_folder(&make("alpha", "9.0.0")).unwrap_err();
    assert_eq!(reason(&err), "id_taken");
    assert_eq!(world.lock_text(), before);
    // A refused package isn't approved either.
    let approved = world.approvals().has(&other.package().checksum());
    assert_eq!(approved, Ok(false));
}

/// Stage check 5.
#[test]
fn one_changed_added_or_removed_file_stops_the_skill_and_is_named() {
    type Change = fn(&World);
    let changes: [(Change, &str); 6] = [
        (
            |w| {
                let file = w.copy("alpha").join("knowledge/facts.md");
                let mut bytes = fs::read(&file).unwrap();
                bytes[0] ^= 1;
                fs::write(file, bytes).unwrap();
            },
            "\"knowledge/facts.md\": was changed",
        ),
        (
            |w| {
                let file = w.copy("alpha").join("skill.toml");
                let text = fs::read_to_string(&file).unwrap();
                fs::write(file, text.replace("1.0.0", "1.0.1")).unwrap();
            },
            "skill.toml: was changed",
        ),
        (
            |w| fs::remove_file(w.copy("alpha").join("SKILL.md")).unwrap(),
            "SKILL.md: is missing",
        ),
        (
            |w| fs::write(w.copy("alpha").join("more.md"), "").unwrap(),
            "\"more.md\": was added",
        ),
        // The list beside the copy is no reason to believe a copy: here it is changed to match.
        (
            |w| {
                let copy = w.copy("alpha");
                fs::write(copy.join("SKILL.md"), "New.\n").unwrap();
                fs::write(copy.with_extension("sha256"), "none\n").unwrap();
            },
            "SKILL.md: was changed",
        ),
        (
            |w| {
                fs::remove_dir_all(w.copy("alpha")).unwrap();
                fs::write(w.copy("alpha"), "a file").unwrap();
            },
            "isn't",
        ),
    ];
    for from_folder in [false, true] {
        for (nth, (change, named)) in changes.iter().enumerate() {
            let alpha = make("alpha", "1.0.0");
            let world = match from_folder {
                true => world(&[]),
                false => world(&[&alpha]),
            };
            match from_folder {
                true => world.install_folder(&alpha).unwrap(),
                false => world.install("alpha").unwrap(),
            };
            world.open("alpha").unwrap();
            change(&world);
            let skill = world.look("alpha");
            assert_eq!(skill.state, State::Changed, "{nth}");
            assert!(skill.package.is_none());
            let err = world.open("alpha").unwrap_err();
            assert_eq!(reason(&err), "changed");
            // Without its list, the copy of a package from a folder can only say what is wrong.
            if !(from_folder && nth == 4) {
                assert!(err.message.contains(named), "{nth}: {}", err.message);
            }
            assert!(err.message.contains("Nothing was repaired"), "{err:?}");
            assert!(!err.message.contains(SECRET), "{err:?}");

            // Installing it again is a choice someone makes. The changed files are kept.
            let done = match from_folder {
                true => world.install_folder(&alpha).unwrap(),
                false => world.install("alpha").unwrap(),
            };
            assert_eq!(done.what, What::PutBack);
            assert!(done.notes[0].contains("changed ones are kept in"));
            world.open("alpha").unwrap();
        }
    }
}

#[test]
fn removing_leaves_the_others_as_they_are() {
    let world = world(&[&make("alpha", "1.0.0"), &make("beta", "1.0.0")]);
    world.install("alpha").unwrap();
    let only_alpha = world.lock_text();
    world.install("beta").unwrap();
    assert_eq!(world.remove("beta").unwrap().what, What::Removed);
    assert_eq!(world.lock_text(), only_alpha);
    assert_eq!(reason(&world.open("beta").unwrap_err()), "not_installed");
    assert_eq!(reason(&world.remove("beta").unwrap_err()), "not_installed");
    world.remove("alpha").unwrap();
    assert_eq!(world.lock().skills.len(), 0);
}

/// Nothing is used or changed with a lock file that can't be read whole, and the file is left alone.
#[test]
fn a_bad_lock_file_stops_everything_and_is_kept() {
    let world = world(&[&make("alpha", "1.0.0"), &make("beta", "1.0.0")]);
    world.install("alpha").unwrap();
    let good = world.lock_text().unwrap();
    let marks = format!("<<<<<<< HEAD\n{good}=======\n{good}>>>>>>> theirs\n");
    let newer = good.replace("\"format_version\": 1", "\"format_version\": 2");
    let cut = &good[..good.len() / 2];
    for (text, says) in [
        (marks.as_str(), "finish the merge first"),
        (&newer, "update BetterStudio"),
        (cut, LOCK_FILE),
        ("", LOCK_FILE),
        (&" ".repeat(1024 * 1024 + 1), "over 1048576 bytes"),
    ] {
        world.bring(text);
        for err in [
            world.store().look().unwrap_err(),
            world.open("alpha").unwrap_err(),
            world.install("beta").unwrap_err(),
            world.remove("alpha").unwrap_err(),
            world.install_folder(&make("gamma", "1.0.0")).unwrap_err(),
        ] {
            assert!(err.message.contains(says), "{err:?}");
        }
        assert_eq!(world.lock_text().unwrap(), text);
    }
}

#[cfg(unix)]
#[test]
fn a_link_is_never_written_through() {
    use std::os::unix::fs::symlink;
    let outside = tempfile::tempdir().unwrap();
    let alpha = make("alpha", "1.0.0");
    // The lock file.
    let one = world(&[&alpha]);
    fs::write(outside.path().join("target"), "mine").unwrap();
    symlink(outside.path().join("target"), one.lock_path()).unwrap();
    assert!(one.install("alpha").is_err());
    assert_eq!(fs::read(outside.path().join("target")).unwrap(), b"mine");
    // Each folder on the way to a copy.
    for link in [
        ".betterstudio",
        ".betterstudio/skills",
        ".betterstudio/skills/alpha",
    ] {
        let world = world(&[&alpha]);
        let to = tempfile::tempdir().unwrap();
        let link = world.project().join(link);
        let _ = fs::remove_dir(&link);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(to.path(), &link).unwrap();
        let err = world.install("alpha").unwrap_err();
        assert!(err.message.contains("isn't a real folder"), "{err:?}");
        assert_eq!(fs::read_dir(to.path()).unwrap().count(), 0);
        assert_eq!(world.lock_text(), None);
    }
}

#[test]
fn a_damaged_or_newer_list_of_approvals_is_refused_and_kept() {
    let world = world(&[&make("alpha", "1.0.0")]);
    world.install("alpha").unwrap();
    world.install_folder(&make("beta", "1.0.0")).unwrap();
    let file = world
        .dir
        .path()
        .join("home/.betterstudio/approved-skills.json");
    let good = fs::read_to_string(&file).unwrap();
    assert!(!good.contains(SECRET));
    for (text, name) in [
        ("{", "approvals_broken"),
        ("{\"format_version\": 1}", "approvals_broken"),
        (&good.replace(": 1,", ": 2,"), "approvals_newer"),
    ] {
        fs::write(&file, text).unwrap();
        assert_eq!(world.look("beta").state, State::Unreadable);
        assert_eq!(reason(&world.open("beta").unwrap_err()), name);
        // BetterStudio's own skills need no approval.
        world.open("alpha").unwrap();
        assert!(world.install_folder(&make("beta", "1.0.0")).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
    }
}
