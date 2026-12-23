//! Stage check 6 of roadmap 2B: what a skill needs, what it can do without, and skills that don't
//! fit together.

mod support;

use betterstudio_protocol::ErrorCode;
use betterstudio_skill_store::{INSTRUCTION_TOKENS, State};
use support::{Make, World, id, make, reason, version, world};

fn stops(world: &World, name: &str) -> String {
    let skill = world.look(name);
    assert_eq!(skill.state, State::Stopped, "{skill:?}");
    let all: Vec<_> = skill.stops.iter().map(|s| s.message.as_str()).collect();
    all.join("\n")
}

/// A project with these skills, as after Git merged two lock files: nobody looked whether they fit.
fn merged(skills: &[&Make]) -> World {
    let world = world(skills);
    let one_by_one = |make: &&Make| {
        let sha256 = make.package().checksum();
        format!(
            "{:?}: {{ \"version\": {:?}, \"sha256\": {sha256:?}, \"from\": \"betterstudio\" }}",
            make.id, make.version
        )
    };
    let entries: Vec<_> = skills.iter().map(one_by_one).collect();
    let entries = entries.join(",");
    world.bring(format!(
        "{{ \"format_version\": 1, \"skills\": {{ {entries} }} }}"
    ));
    world
}

#[test]
fn a_missing_need_stops_it_and_a_missing_optional_one_is_reported() {
    let strict = make("strict", "1.0.0").list("requires", &["blender"]);
    let easy = make("easy", "1.0.0").list("optional", &["blender", "new_thing"]);
    let mut world = world(&[&strict, &easy]);
    let advice = "install Blender 5.2 or later";
    (world.computer.needs).insert("blender".into(), Some(advice.into()));

    // It installs, because another computer of the project may have it, and says so.
    let done = world.install("strict").unwrap();
    assert!(done.notes[0].contains("can't be used on this computer yet"));
    assert!(done.notes[0].contains(advice));
    assert!(stops(&world, "strict").contains(advice));
    let err = world.open("strict").unwrap_err();
    assert_eq!(err.code, ErrorCode::CapabilityUnavailable);
    assert_eq!(reason(&err), "need_missing");
    assert!(err.message.contains(advice), "{err:?}");

    world.install("easy").unwrap();
    assert_eq!(world.look("easy").state, State::Ready);
    let gaps = world.open("easy").unwrap().gaps;
    assert!(gaps[0].contains("`blender`") && gaps[0].contains(advice));
    // A name that only a newer BetterStudio knows counts as missing.
    assert!(gaps[1].contains("`new_thing`") && gaps[1].contains("update BetterStudio"));

    world.computer.needs.insert("blender".into(), None);
    world.open("strict").unwrap();
    assert_eq!(world.open("easy").unwrap().gaps.len(), 1);
}

#[test]
fn a_tool_runs_in_a_version_that_was_tested_or_still_fits() {
    let skill = make("alpha", "1.0.0").tool("mesh.look", &[2, 3], false);
    let choice = |versions: &[u32], since: Option<(u32, u32)>| {
        let mut world = world(&[&skill]);
        for &version in versions {
            world.operation("mesh.look", version, &[], &[]);
        }
        if let Some((version, since)) = since {
            world.fits_since("mesh.look", version, since);
        }
        world.install("alpha").unwrap();
        world.open("alpha").map(|opened| {
            let choice = opened.tools["mesh.look"];
            (choice.version.get(), choice.tested)
        })
    };
    assert_eq!(choice(&[1, 2, 3, 4], None).unwrap(), (3, true));
    // Tested wins over newer.
    assert_eq!(choice(&[2, 4], Some((4, 1))).unwrap(), (2, true));
    // Only the tool's author can say that a later one fits, and only back to a tested one.
    assert_eq!(choice(&[4], Some((4, 3))).unwrap(), (4, false));
    assert_eq!(choice(&[5], Some((5, 1))).unwrap(), (5, false));
    for refused in [
        choice(&[4], None),
        choice(&[5], Some((5, 4))),
        choice(&[1], None),
    ] {
        let err = refused.unwrap_err();
        assert_eq!(reason(&err), "tool_version");
        assert!(err.message.contains("version 2, 3"), "{err:?}");
    }
    let err = choice(&[], None).unwrap_err();
    assert_eq!(reason(&err), "tool_missing");
    assert!(err.message.contains("update BetterStudio"), "{err:?}");
}

/// The skill was installed when this BetterStudio didn't have the tool yet, so nobody could compare
/// what the two say.
#[test]
fn a_tool_that_needs_more_than_the_skill_says_never_runs() {
    let must = make("must", "1.0.0").tool("mesh.look", &[1], false);
    let may = make("may", "1.0.0").tool("mesh.look", &[1], true);
    let mut world = world(&[&must, &may]);
    for name in ["must", "may"] {
        world.install(name).unwrap();
    }
    world.operation("mesh.look", 1, &["blender"], &[]);
    world.computer.needs.insert("blender".into(), None);
    assert_eq!(reason(&world.open("must").unwrap_err()), "undeclared");
    let opened = world.open("may").unwrap();
    assert!(opened.tools.is_empty());
    assert!(opened.gaps[0].contains("without declaring `blender`"));
}

#[test]
fn an_optional_tool_without_what_it_needs_is_reported() {
    let skill = make("alpha", "1.0.0")
        .tool("mesh.look", &[1], true)
        .list("optional", &["blender"]);
    let mut world = world(&[&skill]);
    world.operation("mesh.look", 1, &["blender"], &[]);
    let advice = Some("install Blender".to_owned());
    world.computer.needs.insert("blender".into(), advice);
    world.install("alpha").unwrap();
    let opened = world.open("alpha").unwrap();
    assert!(opened.tools.is_empty());
    assert!(opened.gaps.iter().any(|gap| gap.contains("`mesh.look`")));
}

#[test]
fn a_needed_skill_comes_first_and_stays() {
    let base = make("base", "1.2.0");
    let user = make("user", "1.0.0").needs("base", "1.0.0", "2.0.0", false);
    let fan = make("fan", "1.0.0").needs("base", "1.0.0", "2.0.0", true);
    let world = world(&[&base, &make("base", "2.0.0"), &user, &fan]);
    let err = world.install("user").unwrap_err();
    assert_eq!(reason(&err), "skill_missing");
    assert!(err.message.contains("install that first"), "{err:?}");
    assert_eq!(world.lock_text(), None);

    // Without it, the one that only likes it works.
    let done = world.install("fan").unwrap();
    assert!(done.notes[0].contains("does without something optional"));
    world.open("fan").unwrap();

    // The newest doesn't fit. For the one that only likes it, that is no reason to refuse.
    world.install("base").unwrap();
    assert_eq!(reason(&world.install("user").unwrap_err()), "skill_version");
    assert!(world.open("fan").unwrap().gaps[0].contains("this project has 2.0.0"));
    world.remove("base").unwrap();

    let old = Some(version("1.2.0"));
    world.store().install(&id("base"), old, false).unwrap();
    world.install("user").unwrap();
    let opened = world.open("user").unwrap();
    assert_eq!(opened.packages.len(), 2);
    let err = world.remove("base").unwrap_err();
    assert_eq!(reason(&err), "needed");
    assert!(err.message.contains("`user`") && !err.message.contains("`fan`"));

    // Gone anyway, as after a merge: the one that needs it stops and names it.
    let mut lock = world.lock();
    lock.skills.remove(&id("base"));
    world.bring(lock.to_text());
    assert!(stops(&world, "user").contains("needs the skill `base`"));
    // What comes back must fit the one that is waiting for it.
    let err = world.install("base").unwrap_err();
    assert_eq!(reason(&err), "skill_version");
    assert!(err.message.contains("`user` needs `base`"), "{err:?}");
}

/// A stop goes up to everything that relies on it, and says where it is.
#[test]
fn a_skill_stops_when_one_it_needs_does() {
    let base = make("base", "1.0.0").list("requires", &["blender"]);
    let middle = make("middle", "1.0.0").needs("base", "1.0.0", "2.0.0", false);
    let top = make("top", "1.0.0").needs("middle", "1.0.0", "2.0.0", false);
    let fan = make("fan", "1.0.0").needs("middle", "1.0.0", "2.0.0", true);
    let world = world(&[&base, &middle, &top, &fan]);
    for name in ["base", "middle", "top", "fan"] {
        world.install(name).unwrap();
    }
    assert!(stops(&world, "top").contains("`base`, which it needs"));
    assert!(world.open("fan").unwrap().gaps[0].contains("`middle`, which can't be used"));

    std::fs::write(world.copy("base").join("SKILL.md"), "Changed.\n").unwrap();
    let err = world.open("top").unwrap_err();
    assert_eq!(reason(&err), "changed");
    assert!(err.message.contains("needs `base`") && err.message.contains("SKILL.md"));
}

#[test]
fn skills_that_conflict_are_refused_whichever_says_so() {
    let cat = make("cat", "1.0.0").list("conflicts", &["dog"]);
    let dog = make("dog", "1.0.0");
    for (first, second) in [("cat", "dog"), ("dog", "cat")] {
        let world = world(&[&cat, &dog]);
        world.install(first).unwrap();
        let before = world.lock_text();
        let err = world.install(second).unwrap_err();
        assert_eq!(reason(&err), "conflict");
        assert!(err.message.contains("`cat`") && err.message.contains("`dog`"));
        assert_eq!(world.lock_text(), before);
    }
    // Two good lock files that Git merged.
    let world = merged(&[&cat, &dog]);
    for name in ["cat", "dog"] {
        assert!(stops(&world, name).contains("conflict"));
        assert_eq!(reason(&world.open(name).unwrap_err()), "conflict");
    }
    // The way out.
    world.remove("cat").unwrap();
    world.open("dog").unwrap();
}

/// While one skill can't be read, nobody can tell whether it conflicts with a new one.
#[test]
fn nothing_is_added_beside_a_skill_that_cant_be_read() {
    let world = world(&[&make("alpha", "1.0.0"), &make("beta", "1.0.0")]);
    world.install("alpha").unwrap();
    std::fs::remove_file(world.copy("alpha").join("SKILL.md")).unwrap();
    let err = world.install("beta").unwrap_err();
    assert!(err.message.contains("while `alpha` can't be read"));
    assert!(
        err.message.contains("install alpha` puts it back"),
        "{err:?}"
    );
    world.install("alpha").unwrap();
    world.install("beta").unwrap();
    // The ones already there go on, and say it.
    std::fs::remove_file(world.copy("alpha").join("SKILL.md")).unwrap();
    assert!(world.open("beta").unwrap().gaps[0].contains("`alpha`"));
    assert!(world.remove("beta").unwrap().notes[0].contains("`alpha`"));
}

#[test]
fn circles_are_refused_and_never_followed() {
    let one = make("one", "1.0.0").needs("two", "1.0.0", "2.0.0", false);
    let two = make("two", "1.0.0").needs("three", "1.0.0", "2.0.0", true);
    let three = make("three", "1.0.0").needs("one", "1.0.0", "2.0.0", false);
    let user = make("user", "1.0.0").needs("one", "1.0.0", "2.0.0", false);
    let all = [&one, &two, &three, &user];
    // Not "install the other first", round and round.
    let fresh = world(&all);
    for name in ["one", "two", "three", "user"] {
        let err = fresh.install(name).unwrap_err();
        assert_eq!(reason(&err), "circle", "{name}");
        for id in ["`one`", "`two`", "`three`"] {
            assert!(err.message.contains(id), "{err:?}");
        }
        assert!(!err.message.contains("`user`,"), "{err:?}");
    }
    let world = merged(&all);
    for name in ["one", "two", "three", "user"] {
        assert_eq!(reason(&world.open(name).unwrap_err()), "circle");
    }
}

/// A long chain is followed without running out of room, and quickly.
#[test]
fn a_chain_of_two_hundred_skills_is_fine() {
    let name = |nth: usize| format!("link-{nth}");
    let makes: Vec<Make> = (0..200)
        .map(|nth| match nth {
            0 => make(&name(0), "1.0.0"),
            _ => make(&name(nth), "1.0.0").needs(&name(nth - 1), "1.0.0", "2.0.0", false),
        })
        .collect();
    let world = merged(&makes.iter().collect::<Vec<_>>());
    let started = std::time::Instant::now();
    assert_eq!(world.open(&name(199)).unwrap().packages.len(), 200);
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
}

#[test]
fn skills_that_are_too_long_together_are_refused() {
    let base = make("base", "1.0.0").words(600);
    let user = make("user", "1.0.0")
        .words(600)
        .needs("base", "1.0.0", "2.0.0", false);
    let small = make("small", "1.0.0")
        .words(200)
        .needs("base", "1.0.0", "2.0.0", false);
    let third = make("third", "1.0.0")
        .words(200)
        .needs("user", "1.0.0", "2.0.0", false);
    let world = world(&[&base, &user, &small, &third]);
    world.install("base").unwrap();
    world.install("small").unwrap();
    world.install("user").unwrap();
    let err = world.install("third").unwrap_err();
    assert_eq!(reason(&err), "too_long_together");
    let most = INSTRUCTION_TOKENS.to_string();
    assert!(err.message.contains(&most), "{err:?}");
}
