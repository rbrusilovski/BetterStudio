//! Stage check 6 of roadmap 2B: what a skill needs, what it can do without, and skills that don't
//! fit together.

mod support;

use std::time::{Duration, Instant};

use betterstudio_protocol::ErrorCode;
use betterstudio_skill_store::{INSTRUCTION_TOKENS, Shelf, State, What};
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
    let said = done.sentences();
    assert!(said[0].contains("can't be used on this computer yet") && said[0].contains(advice));
    // And again each time, not only the first.
    let again = world.install("strict").unwrap();
    assert_eq!((again.what, again.sentences()), (What::Nothing, said));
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

/// Rik's rule of 2026-12-24: a skill may run a tool that changes the project or the place, and never
/// one for an upload or for what can't be undone.
#[test]
fn some_tools_are_run_by_no_skill() {
    use betterstudio_protocol::SideEffects::{
        ChangesDaemon, ChangesProject, External, Irreversible, ReadOnly,
    };
    for (name, effects, runs) in [
        ("model.build", ReadOnly, true),
        ("model.build", ChangesProject, true),
        ("model.build", ChangesDaemon, false),
        ("model.build", External, false),
        ("model.build", Irreversible, false),
        // It uploads nothing itself, but that is what it is for.
        ("asset.import_by_hand", ReadOnly, false),
    ] {
        let must = make("must", "1.0.0").tool(name, &[1], false);
        let may = make("may", "1.0.0").tool(name, &[1], true);
        let mut world = world(&[&must, &may]);
        world.operation(name, 1, &[], &[]);
        world.computer.operations.last_mut().unwrap().side_effects = effects;
        for skill in ["must", "may"] {
            world.install(skill).unwrap();
        }
        let opened = world.open("may").unwrap();
        if runs {
            let changes = effects != ReadOnly;
            assert_eq!(opened.tools[name].changes, changes);
            assert_eq!(world.open("must").unwrap().tools[name].changes, changes);
            continue;
        }
        let err = world.open("must").unwrap_err();
        assert_eq!(reason(&err), "never_for_a_skill", "{effects:?}");
        assert!(opened.tools.is_empty());
        assert!(
            opened.gaps[0].contains("no skill can run it"),
            "{:?}",
            opened.gaps
        );
    }
    // Nor does a skill run itself or another one.
    let own = make("own", "1.0.0").tool("skills.run", &[1], false);
    let mut world = world(&[&own]);
    world.operation("skills.run", 1, &[], &[]);
    let err = world.install("own").unwrap_err();
    assert!(err.message.contains("isn't a tool that"), "{err:?}");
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
    assert!(done.gaps[0].contains("does without something optional"));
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

/// A long chain is followed without running out of room, and four times the length takes about four
/// times as long. It isn't held to a number of seconds, because a slow computer fails that.
#[test]
fn a_chain_of_two_hundred_skills_is_fine() {
    let name = |nth: usize| format!("link-{nth}");
    let link = |nth| match nth {
        0 => make(&name(0), "1.0.0"),
        _ => make(&name(nth), "1.0.0").needs(&name(nth - 1), "1.0.0", "2.0.0", false),
    };
    let chains = [50, 200].map(|length| {
        let makes: Vec<Make> = (0..length).map(link).collect();
        let world = merged(&makes.iter().collect::<Vec<_>>());
        let last = name(length - 1);
        // The first time writes the copies, which takes as long as the disk wants.
        assert_eq!(world.open(&last).unwrap().packages.len(), length);
        (world, last)
    });
    // In turns, and the fastest of each, so that what else the computer does counts for little. On a
    // busy one that takes more rounds.
    let mut fastest = [Duration::MAX; 2];
    let all = Instant::now();
    let grows_evenly = |[short, long]: [Duration; 2]| long < short * 9;
    let mut round = 0;
    while round < 5 || (!grows_evenly(fastest) && all.elapsed() < Duration::from_secs(60)) {
        round += 1;
        for (fastest, (world, last)) in fastest.iter_mut().zip(&chains) {
            let started = Instant::now();
            world.open(last).unwrap();
            *fastest = started.elapsed().min(*fastest);
        }
    }
    // With the square of the length it would be 16 times as long.
    assert!(grows_evenly(fastest), "{fastest:?} for 50 and 200");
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

/// Installs a skill, and first what the messages say that it needs, until it can be used.
fn follow(world: &World, name: &str, wanted: Option<&str>) {
    for _ in 0..10 {
        let done = (world.store()).install(&id(name), wanted.map(version), false);
        let message = match done.and_then(|_| world.open(name)) {
            Ok(_) => return,
            Err(err) => err.message,
        };
        let commands = message.split('`').filter(|text| text.contains("skills "));
        let commands: Vec<_> = commands.collect();
        assert!(!commands.is_empty(), "nothing to do: {message}");
        for command in commands {
            match command.split(' ').collect::<Vec<_>>()[2..] {
                ["install", other, "--version", version] => follow(world, other, Some(version)),
                _ => panic!("{command}"),
            }
        }
    }
    panic!("round and round");
}

#[test]
fn the_advice_about_a_needed_skill_leads_to_one_that_works() {
    let user = make("user", "1.0.0").needs("base", "1.0.0", "2.0.0", false);
    let deep = make("base", "1.5.0").needs("floor", "1.0.0", "1.1.0", false);
    let floors = [make("floor", "1.0.5"), make("floor", "1.2.0")];
    let world = world(&[
        &user,
        &make("base", "1.2.0"),
        &deep,
        &make("base", "3.0.0"),
        &floors[0],
        &floors[1],
    ]);
    let err = world.install("user").unwrap_err();
    assert!(!err.message.contains("needs it needs"), "{err:?}");
    assert!(err.message.contains("needs the skill `base`"), "{err:?}");
    follow(&world, "user", None);
    assert_eq!(world.look("base").pin.version, version("1.5.0"));
    assert_eq!(world.look("floor").pin.version, version("1.0.5"));

    // Nothing of ours fits, or there is none of ours.
    let far = make("far", "1.0.0").needs("base", "7.0.0", "8.0.0", false);
    let odd = make("odd", "1.0.0").needs("elsewhere", "1.0.0", "2.0.0", false);
    let err = world.install_folder(&far).unwrap_err();
    assert!(err.message.contains("update BetterStudio"), "{err:?}");
    let err = world.install_folder(&odd).unwrap_err();
    assert!(err.message.contains("ask the person"), "{err:?}");
}

/// Skills that Git merged into circles: BetterStudio's own commands get out of each, and what is
/// needed from outside stays as long as that is there.
#[test]
fn every_merged_circle_can_be_undone() {
    let need = |name: &str, other: &str| make(name, "1.0.0").needs(other, "1.0.0", "2.0.0", false);
    let like = |make: Make, other: &str| make.needs(other, "1.0.0", "2.0.0", true);
    let pair = [need("aa", "zz"), need("zz", "aa")];
    let used = [
        need("aa", "zz"),
        need("zz", "aa"),
        need("user", "aa"),
        need("top", "user"),
    ];
    let both = [
        need("aa", "zz"),
        need("zz", "aa"),
        need("user", "aa"),
        need("other", "zz"),
        need("third", "other"),
    ];
    let mixed = [
        need("aa", "bb"),
        like(make("bb", "1.0.0"), "cc"),
        need("cc", "aa"),
    ];
    let two = [
        need("aa", "bb"),
        need("bb", "aa").needs("cc", "1.0.0", "2.0.0", false),
        need("cc", "dd"),
        need("dd", "cc"),
    ];
    let circles: [&[Make]; 5] = [&pair, &used, &both, &mixed, &two];
    for skills in circles {
        let world = merged(&skills.iter().collect::<Vec<_>>());
        let mut steps = 0;
        // As the message says: what "can go now", or what is to be removed first.
        while let Some((_, skill)) = (world.store().look().unwrap().into_iter())
            .find(|(_, skill)| skill.stops.iter().any(|stop| reason(stop) == "circle"))
        {
            let stop = skill.stops.iter().find(|stop| reason(stop) == "circle");
            let message = &stop.unwrap().message;
            let named = message
                .split_once("can go now: ")
                .or_else(|| message.split_once("remove these first, in this order: "));
            let name = named.unwrap().1.split('`').nth(1).unwrap();
            // What needs it, however far off, comes before it.
            world.remove(name).unwrap();
            steps += 1;
            assert!(steps < 10, "round and round: {message}");
        }
    }
    let world = merged(&used.iter().collect::<Vec<_>>());
    let err = world.remove("aa").unwrap_err();
    assert!(
        err.message.contains("`user`") && !err.message.contains("`zz`"),
        "{err:?}"
    );
    let done = world.remove("zz").unwrap();
    let steps = "in this order: `top`, `user`, `aa`.";
    assert!(done.notes[0].ends_with(steps), "{done:?}");
    for name in ["top", "user", "aa"] {
        world.remove(name).unwrap();
    }
}

/// The two skills aren't linked if neither can use the version of the other.
#[test]
fn only_versions_that_fit_make_a_circle() {
    let aa = make("aa", "1.0.0").needs("bb", "1.0.0", "2.0.0", false);
    let back = |version| make("bb", version).needs("aa", "1.0.0", "2.0.0", false);
    // The newest one needs `aa` back, and `aa` can't use it.
    let one = world(&[&aa, &make("bb", "1.0.0"), &back("2.0.0")]);
    follow(&one, "aa", None);
    assert_eq!(one.look("bb").pin.version, version("1.0.0"));
    // The same with a version that fits, while an older one is no trouble.
    let one = world(&[&aa, &make("bb", "1.0.0"), &back("1.5.0")]);
    follow(&one, "aa", None);
    assert_eq!(one.look("bb").pin.version, version("1.0.0"));
    // The only one that fits does, and this is said before anything is installed.
    let one = world(&[&aa, &back("1.0.0"), &make("bb", "2.0.0")]);
    assert_eq!(reason(&one.install("aa").unwrap_err()), "circle");
}

#[test]
fn a_skill_that_only_likes_one_in_a_circle_works_without() {
    let one = make("one", "1.0.0").needs("two", "1.0.0", "2.0.0", false);
    let two = make("two", "1.0.0").needs("one", "1.0.0", "2.0.0", false);
    let fan = make("fan", "1.0.0").needs("one", "1.0.0", "2.0.0", true);
    let late = make("late", "1.0.0").needs("one", "1.0.0", "2.0.0", true);
    let mut world = merged(&[&one, &two, &fan]);
    // One more that the project doesn't have.
    world.shelf = Shelf::with([&one, &two, &fan, &late].map(Make::package));
    for name in ["fan", "late"] {
        if name == "late" {
            world.install(name).unwrap();
        }
        let opened = world.open(name).unwrap();
        assert!(opened.gaps[0].contains("circle"), "{:?}", opened.gaps);
        assert_eq!(opened.packages.len(), 1);
    }
}

/// Far more than a project would have. In a release build it takes a tenth of this.
#[test]
fn hundreds_of_linked_skills_are_looked_at_in_time() {
    let name = |nth: usize| format!("link-{nth}");
    let chain = (0..400).map(|nth| match nth {
        0 => make(&name(0), "1.0.0").list("requires", &["blender"]),
        _ => make(&name(nth), "1.0.0").needs(&name(nth - 1), "1.0.0", "2.0.0", false),
    });
    let ring = (0..300).map(|nth| {
        make(&name(nth), "1.0.0").needs(&name((nth + 1) % 300), "1.0.0", "2.0.0", false)
    });
    // Each likes the hundred before it, the most a package can.
    let web = (0..300usize).map(|nth| {
        let before = nth.saturating_sub(100)..nth;
        before.fold(make(&name(nth), "1.0.0"), |make, other| {
            make.needs(&name(other), "1.0.0", "2.0.0", true)
        })
    });
    let all: [Vec<Make>; 3] = [chain.collect(), ring.collect(), web.collect()];
    for makes in &all {
        let world = merged(&makes.iter().collect::<Vec<_>>());
        let started = Instant::now();
        let skills = world.store().look().unwrap();
        assert_eq!(skills.len(), makes.len());
        let took = started.elapsed();
        assert!(took.as_secs() < 15, "{took:?}");
        // What is wrong further down is given in short.
        assert!(skills.values().all(|skill| skill.stops.len() <= 12));
    }
}

/// `from` counts and `below` doesn't, for each way that two skills can meet.
#[test]
fn a_version_outside_the_range_never_counts() {
    let user = make("user", "1.0.0").needs("base", "1.2.0", "2.0.0", false);
    for (there, fits) in [
        ("1.1.9", false),
        ("1.2.0", true),
        ("1.99999.0", true),
        ("2.0.0", false),
        ("10.0.0", false),
    ] {
        let base = make("base", there);
        let both = merged(&[&user, &base]);
        let opened = both.open("user");
        assert_eq!(opened.is_ok(), fits, "{there}");
        // It keeps only what it can use.
        assert_eq!(both.remove("base").is_err(), fits, "{there}");
        // Whichever is installed first.
        let first = world(&[&user, &base]);
        first.install("base").unwrap();
        assert_eq!(first.install("user").is_ok(), fits, "{there}");
        if fits {
            continue;
        }
        assert_eq!(reason(&opened.unwrap_err()), "skill_version", "{there}");
        let alone = merged(&[&user]);
        let err = alone.install_folder(&base).unwrap_err();
        assert_eq!(reason(&err), "skill_version", "{there}: {err:?}");
    }
}

/// The message about a skill that can't be installed. It never says to remove anything, and nothing
/// changed.
fn refusal(world: &World, name: &str) -> String {
    let before = world.lock_text();
    let message = world.install(name).unwrap_err().message;
    // Only as what a person may choose, for a skill that can't be read.
    let choice = message.find("Or a person may decide that the project does without ");
    let (advice, _) = message.split_at(choice.unwrap_or(message.len()));
    assert!(!advice.to_lowercase().contains("remove"), "{message}");
    assert_eq!(world.lock_text(), before);
    message
}

/// The needed version is an update away, which another skill can go with. If the one that is there is
/// a person's own, nothing changes it into BetterStudio's.
#[test]
fn nothing_has_to_go_for_a_needed_skill() {
    let user = make("user", "1.0.0").needs("base", "2.0.0", "3.0.0", false);
    let other = make("other", "1.0.0").needs("base", "1.0.0", "3.0.0", false);
    let bases = [make("base", "1.0.0"), make("base", "2.0.0")];
    let there =
        "and this project has 1.0.0. Do this first: `betterstudio skills update base@2.0.0`";
    let world = world(&[&other, &user, &bases[0], &bases[1]]);
    let old = Some(version("1.0.0"));
    world.store().install(&id("base"), old, false).unwrap();
    world.install("other").unwrap();
    let message = refusal(&world, "user");
    assert!(message.ends_with(there), "{message}");

    // The project's own `base`, with an ID that BetterStudio has too by now.
    let mut world = support::world(&[&user]);
    world.install_folder(&bases[0]).unwrap();
    world.shelf = Shelf::with([&user, &bases[1]].map(Make::package));
    let own = "and this project has 1.0.0. That one is the project's own, from a folder. \
               BetterStudio's skill of the same name is another one, and no update will change one \
               into the other";
    let message = refusal(&world, "user");
    assert!(message.ends_with(own), "{message}");
    let two = Some(version("2.0.0"));
    let err = world.store().install(&id("base"), two, false).unwrap_err();
    assert!(
        err.message
            .contains("no update will change one into the other"),
        "{err:?}"
    );

    // The one that likes another version does without, and isn't told to change it back and forth.
    let fan = make("fan", "1.0.0").needs("base", "2.0.0", "3.0.0", true);
    world.shelf = Shelf::with([&fan, &bases[1]].map(Make::package));
    let gaps = world.install("fan").unwrap().gaps;
    assert!(gaps[0].ends_with(own), "{gaps:?}");
    // And whoever takes it out hears that nothing here brings it back.
    let done = world.store().remove(&id("base"), true).unwrap();
    assert!(
        done.notes[0].contains("only the earlier betterstudio.lock.json"),
        "{done:?}"
    );
}

/// Why a needed skill can't be had is what the install of it would be refused for. BetterStudio is
/// only too old if it has no version in the range.
#[test]
fn the_real_reason_is_said_when_a_need_cant_be_met() {
    let need = |name: &str, other: &str| make(name, "1.0.0").needs(other, "1.0.0", "2.0.0", false);
    let base = || make("base", "1.0.0");
    let base_1 = "`base` 1.0.0 can't be installed: ";
    let cases: [(&str, Vec<Make>, String); 6] = [
        (
            "it conflicts with one that is there",
            vec![base().list("conflicts", &["there"]), need("user", "base")],
            format!("{base_1}`base` and `there` conflict"),
        ),
        (
            "the skill conflicts with what the needed one needs",
            vec![
                base().needs("floor", "1.0.0", "2.0.0", false),
                make("floor", "1.0.0"),
                need("user", "base").list("conflicts", &["floor"]),
            ],
            "`floor` 1.0.0 can't be installed: `floor` and `user` conflict".into(),
        ),
        (
            "too long together",
            vec![
                base().words(600).needs("floor", "1.0.0", "2.0.0", false),
                make("floor", "1.0.0").words(600),
                need("user", "base").words(600),
            ],
            "`user` and the skills it needs have about".into(),
        ),
        (
            "the needed one needs a skill that BetterStudio doesn't have",
            vec![
                base().needs("elsewhere", "1.0.0", "2.0.0", false),
                need("user", "base"),
            ],
            "`base` needs the skill `elsewhere`, version 1.0.0 or later, but earlier than 2.0.0: \
             BetterStudio doesn't come with it: ask the person"
                .into(),
        ),
        (
            "the newer one can't be used either",
            vec![
                base().list("conflicts", &["there"]),
                make("base", "1.5.0").needs("floor", "3.0.0", "4.0.0", false),
                make("floor", "1.0.0"),
                need("user", "base"),
            ],
            "`base` needs the skill `floor`, version 3.0.0 or later, but earlier than 4.0.0. No \
             version in this BetterStudio is one of those"
                .into(),
        ),
        (
            "the two needs want different versions of a third",
            vec![
                base().needs("floor", "1.0.0", "2.0.0", false),
                make("also", "1.0.0").needs("floor", "2.0.0", "3.0.0", false),
                make("floor", "1.0.0"),
                make("floor", "2.0.0"),
                need("user", "base").needs("also", "1.0.0", "2.0.0", false),
            ],
            "No way was found to install all that is missing as things are: `also` needs the skill \
             `floor`, version 2.0.0 or later, but earlier than 3.0.0, and not 1.0.0"
                .into(),
        ),
    ];
    for (what, makes, why) in cases {
        let there = make("there", "1.0.0");
        let world = world(&makes.iter().chain([&there]).collect::<Vec<_>>());
        world.install("there").unwrap();
        let message = refusal(&world, "user");
        assert!(message.contains(&why), "{what}: {message}");
        assert!(
            message.contains("No way was found to install"),
            "{what}: {message}"
        );
        assert!(
            !message.contains("`betterstudio skills install"),
            "{what}: {message}"
        );
        let old = message.contains("update BetterStudio");
        assert_eq!(old, why.contains("No version"), "{what}: {message}");
    }
}

/// Another skill in the project waits for a version too, and both have to be able to use the one
/// that is advised.
#[test]
fn a_version_is_picked_that_every_skill_can_use() {
    let need = |name: &str, below| make(name, "1.0.0").needs("base", "1.0.0", below, false);
    let bases = [make("base", "1.0.0"), make("base", "2.0.0")];
    let (waits, user) = (need("waits", "2.0.0"), need("user", "3.0.0"));
    let mut world = merged(&[&waits]);
    world.shelf = Shelf::with([&waits, &user, &bases[0], &bases[1]].map(Make::package));
    let message = refusal(&world, "user");
    assert!(
        message.contains("install base --version 1.0.0`"),
        "{message}"
    );
    world.shelf = Shelf::with([&waits, &user, &bases[1]].map(Make::package));
    let message = refusal(&world, "user");
    let why = "no version is right for that and for what these need: `waits`";
    assert!(message.contains(why), "{message}");
}

/// The other version of a refused skill that would do, with what that one needs.
#[test]
fn another_version_is_said_to_be_instead() {
    let waits = make("waits", "1.0.0").needs("base", "1.0.0", "2.0.0", false);
    // It needs the skill back that can't use it, which the project has.
    let new = make("base", "2.0.0").needs("waits", "1.0.0", "2.0.0", false);
    let old = make("base", "1.0.0");
    let deep = make("base", "1.0.0").needs("floor", "1.0.0", "2.0.0", false);
    let floor = make("floor", "1.0.0");
    let base = "`betterstudio skills install base --version 1.0.0`";
    let one = format!(". Install this one instead: {base}");
    let two = format!(
        ". Install these instead, in this order: `betterstudio skills install floor --version \
         1.0.0`, {base}"
    );
    for (old, instead) in [(&old, one), (&deep, two)] {
        let mut world = merged(&[&waits]);
        world.shelf = Shelf::with([&waits, &new, old, &floor].map(Make::package));
        let message = refusal(&world, "base");
        let why = "`waits` needs `base`, version 1.0.0 or later, but earlier than 2.0.0, and this \
                   is 2.0.0";
        assert!(
            message.contains(why) && message.ends_with(&instead),
            "{message}"
        );
        assert!(!message.contains("this project has"), "{message}");
    }
}

/// Every one of a skill's own needs is named, so the one with the reason is too.
#[test]
fn the_reason_is_never_cut() {
    let name = |nth: usize| format!("base-{nth}");
    let user = (0..30).fold(make("user", "1.0.0"), |make, nth| {
        make.needs(&name(nth), "1.0.0", "2.0.0", false)
    });
    let mut bases: Vec<_> = (0..29).map(|nth| make(&name(nth), "1.0.0")).collect();
    bases.push(make(&name(29), "1.0.0").list("conflicts", &["there"]));
    let there = make("there", "1.0.0");
    let world = world(&bases.iter().chain([&user, &there]).collect::<Vec<_>>());
    world.install("there").unwrap();
    let message = refusal(&world, "user");
    assert!(
        message.contains("`base-29` and `there` conflict"),
        "{message}"
    );
}

/// A skill that can't be read is what is in the way, whatever else would be.
#[test]
fn a_circle_isnt_blamed_while_a_skill_cant_be_read() {
    let one = make("one", "1.0.0").needs("two", "1.0.0", "2.0.0", false);
    let two = make("two", "1.0.0").needs("one", "1.0.0", "2.0.0", false);
    let world = world(&[&one, &two, &make("there", "1.0.0")]);
    world.install("there").unwrap();
    std::fs::remove_file(world.copy("there").join("SKILL.md")).unwrap();
    assert!(refusal(&world, "one").contains("while `there` can't be read"));
}

/// Far more versions than can be tried. It ends, and names something that is in the way.
#[test]
fn a_search_without_an_end_is_given_up() {
    let name = |nth: usize| format!("base-{nth}");
    let user = (0..12).fold(make("user", "1.0.0"), |make, nth| {
        make.needs(&name(nth), "1.0.0", "99.0.0", false)
    });
    let user = user.needs("last", "1.0.0", "2.0.0", false);
    let mut makes: Vec<_> = (0..12)
        .flat_map(|nth| (1..=9).map(move |v| make(&name(nth), &format!("{v}.0.0"))))
        .collect();
    makes.push(make("last", "1.0.0").list("conflicts", &["there"]));
    makes.push(make("there", "1.0.0"));
    makes.push(user);
    let world = world(&makes.iter().collect::<Vec<_>>());
    world.install("there").unwrap();
    let started = Instant::now();
    let message = refusal(&world, "user");
    assert!(message.contains("No way was found"), "{message}");
    assert!(message.contains("conflict"), "{message}");
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
}

/// Of two needs, the one that is no trouble isn't blamed.
#[test]
fn only_the_need_that_cant_be_met_is_blamed() {
    let user = make("user", "1.0.0")
        .needs("good", "1.0.0", "2.0.0", false)
        .needs("bad", "1.0.0", "2.0.0", false);
    let bad = make("bad", "1.0.0").list("conflicts", &["there"]);
    let world = world(&[&user, &make("good", "1.0.0"), &bad, &make("there", "1.0.0")]);
    world.install("there").unwrap();
    let message = refusal(&world, "user");
    let lines: Vec<_> = message.lines().collect();
    assert!(
        lines[0].ends_with(
            "`good`, version 1.0.0 or later, but earlier than 2.0.0, which isn't in this project"
        ),
        "{message}"
    );
    assert!(lines[1].contains("`bad` and `there` conflict"), "{message}");
}

/// Whatever would refuse the needed skill is said instead of the way to it.
#[test]
fn a_needed_skill_that_would_be_refused_isnt_advised() {
    let user = make("user", "1.0.0").needs("base", "1.0.0", "2.0.0", false);
    let own = make("own", "1.0.0");
    let mut world = world(&[&user, &make("base", "1.0.0")]);
    world.install_folder(&own).unwrap();
    // As in a second clone, where nobody approved the project's own skill yet.
    std::fs::remove_file(world.copy("own").join("SKILL.md")).unwrap();
    let message = refusal(&world, "user");
    assert!(message.contains("while `own` can't be read"), "{message}");
    assert!(message.contains("Put it right first: "), "{message}");
    assert!(
        message.ends_with("That is their choice, never an agent's"),
        "{message}"
    );
    world.install_folder(&own).unwrap();
    assert!(refusal(&world, "user").contains("install that first: "));

    // Its page names an operation that came later, which the command refuses.
    let name = "mesh.look";
    world.operation(name, 1, &[], &[]);
    let base = make("base", "1.0.0").body("Run mesh.look.");
    world.shelf = Shelf::with([&user, &base].map(Make::package));
    let message = refusal(&world, "user");
    let why = format!("names `{name}`, which is in neither");
    assert!(message.contains(&why), "{message}");
}

/// A version that nobody has checked yet is only advised with a word about that.
#[test]
fn a_candidate_is_named_as_one() {
    let user = make("user", "1.0.0").needs("base", "1.0.0", "2.0.0", false);
    let world = world(&[&user, &make("base", "1.0.0").status("candidate")]);
    let message = refusal(&world, "user");
    assert!(
        message.contains("(a candidate, which isn't through its checks yet)"),
        "{message}"
    );
}

/// The project has a version of the needed skill that doesn't fit and needs the first one back.
/// That is no circle, because neither would be used by the other.
#[test]
fn a_version_that_doesnt_fit_is_no_part_of_a_circle() {
    let user = make("user", "1.0.0").needs("base", "2.0.0", "3.0.0", false);
    let old = make("base", "1.0.0").needs("user", "1.0.0", "2.0.0", false);
    let both = merged(&[&user, &old]);
    assert_eq!(reason(&both.open("user").unwrap_err()), "skill_version");
    // `base` has what it needs, so it keeps that. Nothing keeps `base`.
    assert_eq!(reason(&both.remove("user").unwrap_err()), "needed");
    both.remove("base").unwrap();
}

/// The newest version that fits would close a circle or lacks something itself, so an older one is
/// named.
#[test]
fn a_version_that_leads_nowhere_is_never_advised() {
    let user = make("user", "1.0.0").needs("base", "1.0.0", "9.0.0", false);
    let far = make("base", "4.0.0").needs("mid", "1.0.0", "2.0.0", false);
    let mid = make("mid", "1.0.0").needs("user", "1.0.0", "2.0.0", false);
    let lacks = make("base", "3.0.0").needs("floor", "5.0.0", "6.0.0", false);
    let world = world(&[
        &user,
        &far,
        &mid,
        &lacks,
        &make("base", "2.0.0"),
        &make("floor", "1.0.0"),
    ]);
    let err = world.install("user").unwrap_err();
    assert!(
        err.message
            .contains(": install that first: `betterstudio skills install base --version 2.0.0`"),
        "{err:?}"
    );
    follow(&world, "user", None);
}

/// The lock file names a version that another skill can't use, as after a bad merge. The person
/// hears it before the yes.
#[test]
fn a_person_hears_which_skills_cant_use_this_version() {
    let user = make("user", "1.0.0").needs("base", "2.0.0", "3.0.0", false);
    let base = make("base", "1.0.0");
    let mut world = merged(&[&user, &base]);
    world.shelf = Shelf::with([user.package()]);
    let done = (world.store())
        .install_approved(base.package(), true)
        .unwrap();
    let problems = done.problems().join("\n");
    assert!(
        problems.contains("`user` needs `base`, version 2.0.0 or later"),
        "{problems}"
    );
}

/// A message about another skill may be shown on one line, where a command would run into the rest.
#[cfg(unix)]
#[test]
fn the_command_that_finds_a_file_is_only_given_where_it_has_its_own_line() {
    let world = world(&[&make("alpha", "1.0.0"), &make("beta", "1.0.0")]);
    world.install("alpha").unwrap();
    std::fs::write(world.copy("alpha").join("Zqx odd"), "").unwrap();
    let whole = world.open("alpha").unwrap_err().message;
    assert!(
        whole.lines().any(|line| line.starts_with("find . ")),
        "{whole}"
    );
    assert!(whole.contains("a person can run this"), "{whole}");
    let err = world.install("beta").unwrap_err().message;
    assert!(!err.contains("find . "), "{err}");
    assert!(
        err.contains("`betterstudio skills inspect alpha` says how"),
        "{err}"
    );
    assert!(err.contains("install alpha` puts it back"), "{err}");
}

/// The lock file names a version that makes another skill too long to be used with it.
#[test]
fn a_person_hears_which_skills_get_too_long_with_this_version() {
    let long = |name: &str| make(name, "1.0.0").words(600);
    let floor = long("floor");
    let base = long("base").needs("floor", "1.0.0", "2.0.0", false);
    let user = long("user").needs("base", "1.0.0", "2.0.0", false);
    let mut world = merged(&[&user, &base, &floor]);
    world.shelf = Shelf::with([&user, &floor].map(Make::package));
    let done = world
        .store()
        .install_approved(base.package(), true)
        .unwrap();
    let problems = done.problems().join("\n");
    assert!(
        problems.contains("`user` and the skills it needs have about"),
        "{problems}"
    );
}
