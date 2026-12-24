//! Random projects, in memory: what a plan says must work, step by step, with the checks that the
//! commands make, and where there is none there hardly ever is a way.

use std::fmt::Write;

use betterstudio_protocol::OperationError;

use super::*;
use crate::computer::Computer;
use crate::fit::{Fit, Member, OwnChanges, Set};

/// The same numbers each time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, most: u64) -> u64 {
        // An LCG with Knuth's numbers. The upper bits are the good ones.
        self.0 = (self.0.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
        (self.0 >> 33) % most
    }
}

const NAMES: [&str; 6] = ["aa", "bb", "cc", "dd", "ee", "ff"];

/// Up to three versions of each skill, with a few needs and conflicts.
fn shelf(dice: &mut Dice) -> Shelf {
    let mut packages = Vec::new();
    for id in NAMES {
        for version in 1..=1 + dice.below(3) {
            let (mut needs, mut conflicts) = (String::new(), String::new());
            for other in NAMES.iter().filter(|other| **other != id) {
                match dice.below(18) {
                    roll @ 0..4 => {
                        let from = 1 + dice.below(2);
                        let below = from + 1 + dice.below(3);
                        write!(
                            needs,
                            "[[skills]]\nid = {other:?}\nfrom = \"{from}.0.0\"\n\
                             below = \"{below}.0.0\"\noptional = {}\n",
                            roll == 0
                        )
                        .unwrap();
                    }
                    4 if dice.below(4) == 0 => conflicts += &format!("{other:?},"),
                    _ => {}
                }
            }
            let mut toml = format!(
                "format_version = 1\nid = {id:?}\nversion = \"{version}.0.0\"\n\
                 status = \"preview\"\ntags = []\nrequires = []\noptional = []\nchanges = []\n\
                 mentions = []\nconflicts = [{conflicts}]\n"
            );
            for name in ["use_when", "not_when", "description", "outputs"] {
                toml += &format!("{name} = \"Words.\"\n");
            }
            toml += &needs;
            toml += "[[parts]]\npath = \"SKILL.md\"\nkind = \"entry\"\nsummary = \"Words.\"\n\
                     sources = []\n";
            let mut page = String::from("# Words\n");
            for heading in betterstudio_skill_package::HEADINGS {
                page += &format!("\n## {heading}\n\nWords.\n");
            }
            let files = [
                ("skill.toml", toml.as_bytes()),
                ("SKILL.md", page.as_bytes()),
                (
                    "licenses.json",
                    b"{\"format_version\": 1, \"sources\": []}\n",
                ),
            ];
            packages.push(Package::from_files(files).unwrap());
        }
    }
    Shelf::with(packages)
}

static NONE_WAITING: OwnChanges = OwnChanges::new();

/// As the command does.
fn install(set: &mut Set, shelf: &Shelf, package: &Package) -> Result<(), OperationError> {
    let m = package.manifest();
    let member = Member {
        version: m.version,
        own: false,
        package: Ok(package.clone()),
        changes: Ok(None),
    };
    assert!(set.insert(m.id.clone(), member).is_none(), "an update");
    let computer = Computer::default();
    let done = Fit::new(set, &NONE_WAITING, shelf, &computer, Some(&m.id)).newcomer(&m.id);
    if done.is_err() {
        set.remove(&m.id);
    }
    done
}

/// As the command does, all of them in one step.
fn update(set: &mut Set, shelf: &Shelf, packages: &[&Package]) -> Result<(), String> {
    let mut next = set.clone();
    for package in packages {
        let m = package.manifest();
        let there = next.get_mut(&m.id).expect("an install");
        assert_ne!(there.version, m.version, "nothing to do");
        there.version = m.version;
        there.package = Ok((*package).clone());
    }
    let view = fit::view(&next);
    for package in packages {
        let id = &package.manifest().id;
        if let Some(refusal) = fit::refusal(id, &view, shelf, false) {
            return Err(refusal.text(id, &view));
        }
    }
    drop(view);
    *set = next;
    Ok(())
}

/// Does what the message says. Every command in it must work, and it is an install or an update.
fn follow(set: &mut Set, shelf: &Shelf, message: &str) -> usize {
    let commands = message
        .split('`')
        .filter(|text| text.starts_with("betterstudio skills "));
    let mut steps = 0;
    for command in commands {
        steps += 1;
        let package = |id, version| {
            let version = SkillVersion::parse(version).unwrap();
            let package = shelf.version(&SkillId::parse(id).unwrap(), version);
            package.unwrap()
        };
        let done = match command.split(' ').collect::<Vec<_>>()[2..] {
            ["install", id, "--version", version] => {
                install(set, shelf, package(id, version)).map_err(|err| err.message)
            }
            ["update", ref wanted @ ..] => {
                let wanted = wanted.iter().map(|text| text.split_once('@').unwrap());
                let wanted: Vec<_> = wanted.map(|(id, version)| package(id, version)).collect();
                update(set, shelf, &wanted)
            }
            _ => panic!("{message}"),
        };
        if let Err(why) = done {
            panic!("{command}: {why}\n{message}");
        }
    }
    steps
}

/// Whether installing things in any order, with `updates` also updating one at a time, gets to a
/// project that `done` is happy with.
fn a_way(set: &Set, shelf: &Shelf, updates: bool, done: &dyn Fn(&Set) -> bool) -> bool {
    let key = |set: &Set| -> Vec<_> { set.iter().map(|(id, m)| (id.clone(), m.version)).collect() };
    let (mut seen, mut left) = (BTreeSet::from([key(set)]), vec![set.clone()]);
    while let Some(set) = left.pop() {
        if done(&set) {
            return true;
        }
        for package in shelf.ids().into_iter().flat_map(|id| shelf.of(id)) {
            let m = package.manifest();
            let mut next = set.clone();
            let went = match set.get(&m.id) {
                None => install(&mut next, shelf, package).is_ok(),
                Some(there) if there.version == m.version => false,
                Some(_) => updates && update(&mut next, shelf, &[package]).is_ok(),
            };
            if went && seen.insert(key(&next)) {
                left.push(next);
            }
        }
    }
    false
}

/// What the numbers at the end count.
#[derive(Debug, Default)]
struct Count {
    plans: usize,
    long: usize,
    updates: usize,
    none: usize,
    missed: usize,
    /// Only with an update on the way. No advice looks for all of these.
    missed_with_updates: usize,
}

/// What is said of `package`, which can't be used beside `set` because of its own needs, must be
/// true. `set` is with it if the project has it already.
fn is_true(set: &Set, shelf: &Shelf, package: &Package, message: &str, count: &mut Count) {
    let id = &package.manifest().id;
    let there = set.contains_key(id);
    let view = fit::view(set);
    let unmet: Vec<_> = (fit::needs(package).iter())
        .filter(|need| !need.optional && !fits(need, &view))
        .collect();
    // A newer BetterStudio is needed only if no released version is right.
    let right = |need: &&NeededSkill| !fit::fitting(&need.id, &[need], shelf).is_empty();
    let can = unmet.iter().copied().all(|need| right(&need));
    if !can {
        assert!(message.contains(NONE_FITS), "{message}");
    }
    let mut after = set.clone();
    let steps = follow(&mut after, shelf, message);
    let good = |set: &Set| {
        let view = fit::view(set);
        fit::needs(package)
            .iter()
            .all(|need| need.optional || fits(need, &view))
            && (there || !set.contains_key(id) && install(&mut set.clone(), shelf, package).is_ok())
    };
    if steps > 0 {
        count.plans += 1;
        count.long += usize::from(steps > 1);
        count.updates += usize::from(message.contains("skills update "));
        assert!(can && good(&after), "{message}");
    } else {
        count.none += 1;
        // Such as one that starts with a skill that nothing needs. The message only says that none
        // was found.
        if can && a_way(set, shelf, false, &good) {
            count.missed += 1;
        // Every fourth, because there are many more ways to look at.
        } else if can && count.none.is_multiple_of(4) && a_way(set, shelf, true, &good) {
            count.missed_with_updates += 1;
        }
        assert!(!can || message.contains("as things are: ") || message.contains("circle"));
    }
}

/// Tries to install eight skills at random. Every advice given on the way is followed.
fn project(dice: &mut Dice, shelf: &Shelf, count: &mut Count) -> Set {
    let mut set = Set::new();
    for _ in 0..8 {
        let id = SkillId::parse(NAMES[dice.below(6) as usize]).unwrap();
        if set.contains_key(&id) {
            continue;
        }
        let versions: Vec<_> = shelf.of(&id).collect();
        let package = versions[dice.below(versions.len() as u64) as usize];
        let Err(err) = install(&mut set, shelf, package) else {
            continue;
        };
        if err.message.starts_with("it needs the skill ") {
            is_true(&set, shelf, package, &err.message, count);
        }
        if follow(&mut set, shelf, &err.message) > 0 && !set.contains_key(&id) {
            // Unless another version of it was the advice, this very one can be installed now.
            install(&mut set, shelf, package).expect(&err.message);
        }
    }
    set
}

#[test]
fn every_plan_works_and_without_one_there_is_hardly_a_way() {
    let computer = Computer::default();
    let (mut new, mut there) = (Count::default(), Count::default());
    for seed in 0..300 {
        let mut dice = Dice(seed);
        let shelf = shelf(&mut dice);
        let set = project(&mut dice, &shelf, &mut new);
        let fit = Fit::new(&set, &NONE_WAITING, &shelf, &computer, None);
        for id in set.keys() {
            assert!(fit.offer(id).stops.is_empty(), "{:?}", fit.offer(id));
        }
        // Then as Git may merge it with another one, where a skill that is there gets the advice.
        let mut merged = project(&mut dice, &shelf, &mut new);
        merged.extend(set);
        let gone = merged.keys().nth(dice.below(6) as usize).cloned();
        gone.map(|id| merged.remove(&id));
        let fit = Fit::new(&merged, &NONE_WAITING, &shelf, &computer, None);
        for (id, member) in &merged {
            let own = |stop: &&OperationError| stop.message.starts_with("it needs the skill ");
            let stops = fit.offer(id).stops;
            let own: Vec<_> = stops
                .iter()
                .filter(own)
                .map(|s| s.message.as_str())
                .collect();
            if !own.is_empty() {
                let package = member.package.as_ref().unwrap();
                is_true(&merged, &shelf, package, &own.join("\n"), &mut there);
            }
        }
    }
    // So that the numbers can't quietly become none.
    assert!(new.plans > 200 && new.long > 50, "{new:?}");
    assert!(new.updates > 20 && there.updates > 5, "{new:?} {there:?}");
    assert!(new.missed_with_updates < 10, "{new:?}");
    assert!(new.none > 200 && new.missed < 10, "{new:?}");
    assert!(
        there.plans > 50 && there.none > 0 && there.missed == 0,
        "{there:?}"
    );
}

/// An update that can't be made alone is said with what has to go with it. That works too.
#[test]
fn what_goes_with_an_update_works() {
    let (mut alone, mut with, mut none) = (0, 0, 0);
    for seed in 0..300 {
        let mut dice = Dice(seed);
        let shelf = shelf(&mut dice);
        let mut set = project(&mut dice, &shelf, &mut Count::default());
        for package in shelf.ids().into_iter().flat_map(|id| shelf.of(id)) {
            let m = package.manifest();
            if set
                .get(&m.id)
                .is_none_or(|there| there.version == m.version)
            {
                continue;
            }
            let before = set.clone();
            if update(&mut set, &shelf, &[package]).is_ok() {
                alone += 1;
                continue;
            }
            let aim = Aim {
                update: vec![package],
                ..Aim::default()
            };
            let steps =
                Planner::new(&fit::view(&before), &NONE_WAITING, &shelf, &[], None, None).way(&aim);
            let Ok(steps) = steps else {
                none += 1;
                continue;
            };
            with += 1;
            follow(&mut set, &shelf, &fit::in_words(&steps));
            assert_eq!(set[&m.id].version, m.version);
        }
    }
    assert!(
        alone > 100 && with > 50 && none > 50,
        "{alone} {with} {none}"
    );
}

/// Git may leave a project whose skills don't go together. What is said of a skill that can't be
/// installed there works as well, and never updates that skill, which isn't there yet.
#[test]
fn what_an_install_into_a_merged_project_is_told_works() {
    let (mut told, mut said) = (0, 0);
    // In two of these, the new skill once was among those to update.
    for seed in 750..850 {
        let mut dice = Dice(seed);
        let shelf = shelf(&mut dice);
        let mut merged = project(&mut dice, &shelf, &mut Count::default());
        merged.extend(project(&mut dice, &shelf, &mut Count::default()));
        let gone = merged.keys().nth(dice.below(6) as usize).cloned();
        gone.map(|id| merged.remove(&id));
        for package in shelf.ids().into_iter().flat_map(|id| shelf.of(id)) {
            if merged.contains_key(&package.manifest().id) {
                continue;
            }
            if let Err(err) = install(&mut merged.clone(), &shelf, package) {
                said += 1;
                // Each line is about another problem, and starts from the project as it is.
                for line in err.message.lines() {
                    told += follow(&mut merged.clone(), &shelf, line);
                }
            }
        }
    }
    assert!(told > 20 && said > 100, "{told} {said}");
}
