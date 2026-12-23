//! Reading a lock file, all or nothing.

mod support;

use std::fs;

use betterstudio_skill_package::{
    LOCK_FILE, LockFile, MOST_LOCK_BYTES, Origin, Package, Reason, SkillId,
};
use support::{Copy, SECRET, fixtures};

fn good() -> String {
    fs::read_to_string(fixtures().join(LOCK_FILE)).unwrap()
}

#[test]
fn a_good_lock_file_names_the_fixtures() {
    // Git on Windows can check it out with CRLF.
    for text in [good(), good().replace('\n', "\r\n")] {
        let lock = LockFile::parse(text.as_bytes()).unwrap();
        assert_eq!(lock.skills.len(), 2);
        for (id, locked) in &lock.skills {
            let package = Package::read_copy(&fixtures().join(id.as_str())).unwrap();
            locked.current.check(id, &package).unwrap();
        }
        let id = |id| SkillId::parse(id).unwrap();
        let (full, small) = (
            &lock.skills[&id("full-fixture")],
            &lock.skills[&id("small-fixture")],
        );
        assert_eq!(
            (full.current.from, small.current.from),
            (Origin::Folder, Origin::Betterstudio)
        );
        assert_eq!(full.previous.as_ref().unwrap().version.to_string(), "1.3.0");
        assert_eq!(small.previous, None);
    }
}

#[test]
fn the_records_example_is_good() {
    let example =
        include_str!("../../../docs/survey/2B-skill-format/example/betterstudio.lock.json");
    let lock = LockFile::parse(example.as_bytes()).unwrap();
    assert_eq!(lock.skills.keys().next().unwrap().as_str(), "mesh-check");
}

/// So two computers that record the same skills never differ.
#[test]
fn it_is_written_as_the_example_and_the_fixture_are() {
    let example =
        include_str!("../../../docs/survey/2B-skill-format/example/betterstudio.lock.json");
    for text in [good(), example.to_owned()] {
        let plain = text.replace("\r\n", "\n");
        assert_eq!(LockFile::parse(text.as_bytes()).unwrap().to_text(), plain);
    }
    let none = LockFile::default();
    assert_eq!(LockFile::parse(none.to_text().as_bytes()).unwrap(), none);
}

#[test]
fn no_skills_and_skills_out_of_order_are_fine() {
    let none = LockFile::parse(br#"{"format_version":1,"skills":{}}"#).unwrap();
    assert_eq!(none, LockFile::default());
    let text = good().replace("full-fixture", "z-fixture");
    assert_eq!(LockFile::parse(text.as_bytes()).unwrap().skills.len(), 2);
}

/// It says nothing wrong: a rollback would only change nothing.
#[test]
fn a_previous_that_is_the_current_one_is_accepted() {
    let sha = |lock: &LockFile| {
        let locked = &lock.skills[&SkillId::parse("full-fixture").unwrap()];
        (locked.current.clone(), locked.previous.clone().unwrap())
    };
    let (current, previous) = sha(&LockFile::parse(good().as_bytes()).unwrap());
    let same = good()
        .replace(&previous.sha256, &current.sha256)
        .replace("1.3.0", "1.4.0");
    let (current, previous) = sha(&LockFile::parse(same.as_bytes()).unwrap());
    assert_eq!(current, previous);
}

#[test]
fn a_lock_file_may_have_a_megabyte() {
    let text = good();
    let full = text.clone() + &" ".repeat(MOST_LOCK_BYTES - text.len());
    assert!(LockFile::parse(full.as_bytes()).is_ok());
    let refused = LockFile::parse((full + " ").as_bytes()).unwrap_err();
    assert!(refused.to_string().contains("is over 1048576 bytes"));
}

/// Refuses the good file with one change, and returns what it said.
fn refuse(from: &str, to: &str) -> String {
    let text = good();
    assert!(text.contains(from), "{from:?}");
    let refused = LockFile::parse(text.replacen(from, to, 1).as_bytes());
    let refused = match refused {
        Err(refused) => refused,
        Ok(_) => panic!("{from:?} to {to:?} wasn't refused"),
    };
    assert_eq!(refused.findings[0].file.as_deref(), Some(LOCK_FILE));
    let shown = refused.to_string();
    assert!(!shown.contains(SECRET), "repeats a value: {shown}");
    shown
}

#[test]
fn a_wrong_value_refuses_the_whole_file_without_repeating_it() {
    let sha = "beb392900a9c7939d4ebe4473005226a4fb0d42ffd8fb140630165148476a17f";
    let upper = sha.to_uppercase();
    for (from, to, says) in [
        ("\"full-fixture\"", "\"../zqx\"", "`skills`: entry 0"),
        ("\"small-fixture\"", "\"Zqx\"", "`skills`: entry 1"),
        ("\"small-fixture\"", "\"con\"", "`skills`: entry 1"),
        (
            "\"1.4.0\"",
            "\"../zqx\"",
            "`skills.full-fixture.version`: must be",
        ),
        ("\"1.4.0\"", "1", "`skills.full-fixture.version`: must be"),
        (
            "\"1.3.0\"",
            "\"zqx\"",
            "`skills.full-fixture.previous.version`: must be",
        ),
        (sha, "zqx", "`skills.full-fixture.sha256`: must be"),
        (sha, &upper, "`skills.full-fixture.sha256`: must be"),
        (sha, &sha[1..], "`skills.full-fixture.sha256`: must be"),
        (
            "\"folder\"",
            "\"zqx\"",
            "`skills.full-fixture.from`: must be",
        ),
        (
            "\"betterstudio\"",
            "\"BetterStudio\"",
            "`skills.small-fixture.from`: must be",
        ),
        (
            "\"from\": \"folder\",",
            "\"from\": \"folder\", \"zqx\": 1,",
            "`skills.full-fixture`: has a field",
        ),
        (
            "\"version\": \"1.3.0\"",
            "\"zqx\": 1, \"version\": \"1.3.0\"",
            "`skills.full-fixture.previous`: has a field",
        ),
        (
            "\"skills\"",
            "\"zqx\": 1, \"skills\"",
            "line 3: has a field",
        ),
        (
            "\"version\": \"1.4.0\",",
            "",
            "`skills.full-fixture.version`: is missing",
        ),
        (
            "\"previous\": {",
            "\"previous\": null, \"zqx\": {",
            "`skills.full-fixture.previous`: must be a table",
        ),
        ("\"skills\"", "\"Skills\"", "`skills`: is missing"),
        (
            "1.3.0",
            "1.4.0",
            "`skills.full-fixture.previous`: is the same version",
        ),
        (
            "\"format_version\": 1",
            "\"format_version\": 0",
            "`format_version`: must be 1",
        ),
    ] {
        let shown = refuse(from, to);
        assert!(shown.contains(says), "{says}: {shown}");
    }
}

#[test]
fn every_wrong_value_has_its_line() {
    for (from, to, line) in [
        ("\"full-fixture\"", "\"../zqx\"", 4),
        ("\"1.4.0\"", "7", 5),
        ("\"1.3.0\"", "\"zqx\"", 9),
        ("\"betterstudio\"", "\"zqx\"", 17),
        ("\"version\": \"1.3.0\",", "", 8),
        ("1.3.0", "1.4.0", 8),
        ("\"skills\"", "\"zqx\": 1,\n\"skills\"", 3),
        ("\"1.3.0\"", "zqx", 9),
    ] {
        let shown = refuse(from, to);
        let place = format!("betterstudio.lock.json, line {line}, ");
        let place = place.trim_end_matches(", ");
        assert!(shown.starts_with(place), "{to}, line {line}: {shown}");
    }
}

#[test]
fn a_name_given_twice_refuses_the_whole_file() {
    for (from, to) in [
        ("small-fixture", "full-fixture"),
        // Spelled differently, but the same once read.
        ("small-fixture", "\\u0066ull-fixture"),
        ("\"version\"", "\"version\": \"0.0.1\", \"version\""),
        ("\"skills\"", "\"skills\": {}, \"skills\""),
    ] {
        let shown = refuse(from, to);
        assert!(shown.contains("gives the same name twice"), "{shown}");
    }
}

#[test]
fn a_file_git_didnt_finish_merging() {
    let skill = "    \"small-fixture\"";
    let shown = refuse(
        skill,
        &format!("<<<<<<< HEAD\n=======\n>>>>>>> zqx\n{skill}"),
    );
    assert!(
        shown.starts_with("betterstudio.lock.json, line 14: has Git's conflict marks"),
        "{shown}"
    );
    // With only the middle mark left it is still no JSON.
    assert!(refuse(skill, &format!("=======\n{skill}")).contains("isn't valid JSON"));
}

#[test]
fn a_newer_format_is_called_newer() {
    let text = good().replace(
        "\"format_version\": 1",
        "\"format_version\": 2, \"new\": []",
    );
    let refused = LockFile::parse(text.as_bytes()).unwrap_err();
    assert_eq!(refused.reason, Reason::NewerFormat);
    assert!(refused.to_string().contains("update BetterStudio"));
}

#[test]
fn what_isnt_a_lock_file() {
    let refuse = |bytes: &[u8]| LockFile::parse(bytes).unwrap_err().to_string();
    for nothing in ["", " \n"] {
        assert!(refuse(nothing.as_bytes()).contains("is empty. If the project has no skills"));
    }
    let marked = format!("\u{feff}{}", good());
    assert!(refuse(marked.as_bytes()).contains("save it as UTF-8 without one"));
    assert!(refuse(b"[]").contains("must be a table"));
    assert!(refuse(b"\xff").contains("isn't UTF-8"));
    assert!(refuse(&good().as_bytes()[..100]).contains("isn't valid JSON"));
    assert!(refuse((good() + "{}").as_bytes()).contains("isn't valid JSON"));
    assert!(refuse(&vec![b'['; 100_000]).contains("isn't valid JSON"));
    assert!(refuse(&vec![b' '; MOST_LOCK_BYTES + 1]).contains("is over"));
}

#[test]
fn a_package_that_isnt_the_locked_one() {
    let lock = LockFile::parse(good().as_bytes()).unwrap();
    let id = SkillId::parse("full-fixture").unwrap();
    let pin = &lock.skills[&id].current;
    let refuse = |change: &dyn Fn(&Copy), says: &str| {
        let copy = Copy::new();
        change(&copy);
        let package = Package::read_copy(&copy.path()).unwrap();
        let shown = pin.check(&id, &package).unwrap_err().to_string();
        assert!(shown.contains(says), "{shown}");
    };
    refuse(
        &|c| {
            c.add("SKILL.md", " ");
        },
        "checksum isn't the expected one",
    );
    refuse(
        &|c| {
            c.edit("skill.toml", "1.4.0", "1.4.1");
        },
        "`version`: isn't the version",
    );
    refuse(
        &|c| {
            c.edit("skill.toml", "full-fixture", "zqx-fixture");
        },
        "`id`: isn't the ID",
    );
    // A lock file that gives the right checksum under another name.
    let package = Copy::new().read().unwrap();
    let other = SkillId::parse("other-fixture").unwrap();
    assert!(
        pin.check(&other, &package)
            .unwrap_err()
            .to_string()
            .contains("`id`")
    );
}

/// One written without lines can be larger than allowed once it has them.
#[test]
fn what_could_be_read_can_be_written() {
    let mut lock = LockFile::parse(good().as_bytes()).unwrap();
    let locked = lock.skills.values().next().unwrap().clone();
    let mut nth = 0;
    while lock.to_text().contains('\n') {
        for _ in 0..100 {
            let id = SkillId::parse(&format!("skill-{nth}")).unwrap();
            lock.skills.insert(id, locked.clone());
            nth += 1;
        }
    }
    let text = lock.to_text();
    assert!(text.len() < MOST_LOCK_BYTES);
    assert_eq!(LockFile::parse(text.as_bytes()).unwrap(), lock);
}
