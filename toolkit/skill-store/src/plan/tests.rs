//! Random projects, in memory: what a plan says must work, step by step, with the checks that the
//! commands make, and where there is none there hardly ever is a way.

use std::fmt::Write;

use betterstudio_protocol::OperationError;

use super::*;
use crate::computer::Computer;
use crate::fit::{Fit, Member, Set};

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

/// As the command does.
fn install(set: &mut Set, shelf: &Shelf, package: &Package) -> Result<(), OperationError> {
    let m = package.manifest();
    let member = Member {
        version: m.version,
        own: false,
        package: Ok(package.clone()),
    };
    assert!(set.insert(m.id.clone(), member).is_none(), "an update");
    let computer = Computer::default();
    let done = Fit::new(set, shelf, &computer, Some(&m.id)).newcomer(&m.id);
    if done.is_err() {
        set.remove(&m.id);
    }
    done
}

/// Does what the message says. Every command in it must work, and it is always an install.
fn follow(set: &mut Set, shelf: &Shelf, message: &str) -> usize {
    let commands = message
        .split('`')
        .filter(|text| text.starts_with("betterstudio skills "));
    let mut steps = 0;
    for command in commands {
        steps += 1;
        let ["install", id, "--version", version] = command.split(' ').collect::<Vec<_>>()[2..]
        else {
            panic!("{message}");
        };
        let version = SkillVersion::parse(version).unwrap();
        let package = shelf.version(&SkillId::parse(id).unwrap(), version);
        if let Err(err) = install(set, shelf, package.unwrap()) {
            panic!("{command}: {}\n{message}", err.message);
        }
    }
    steps
}

/// Whether installing things, in any order, gets to a project that `done` is happy with.
fn a_way(set: &Set, shelf: &Shelf, done: &dyn Fn(&Set) -> bool) -> bool {
    let key = |set: &Set| -> Vec<_> { set.iter().map(|(id, m)| (id.clone(), m.version)).collect() };
    let (mut seen, mut left) = (BTreeSet::from([key(set)]), vec![set.clone()]);
    while let Some(set) = left.pop() {
        if done(&set) {
            return true;
        }
        for id in shelf.ids().into_iter().filter(|id| !set.contains_key(id)) {
            for package in shelf.of(id) {
                let mut next = set.clone();
                if install(&mut next, shelf, package).is_ok() && seen.insert(key(&next)) {
                    left.push(next);
                }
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
    none: usize,
    missed: usize,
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
    // An update is needed only if a released version is right, and BetterStudio's only if not.
    let mut can = true;
    for need in &unmet {
        let right = !fit::fitting(&need.id, &[need], shelf).is_empty();
        can &= right && !view.contains_key(&need.id);
    }
    let old = unmet
        .iter()
        .any(|need| fit::fitting(&need.id, &[need], shelf).is_empty());
    if old {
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
        assert!(can && good(&after), "{message}");
    } else {
        count.none += 1;
        // Such as one that starts with a skill that nothing needs. The message only says that none
        // was found.
        if can && a_way(set, shelf, &good) {
            count.missed += 1;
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
        let fit = Fit::new(&set, &shelf, &computer, None);
        for id in set.keys() {
            assert!(fit.offer(id).stops.is_empty(), "{:?}", fit.offer(id));
        }
        // Then as Git may merge it with another one, where a skill that is there gets the advice.
        let mut merged = project(&mut dice, &shelf, &mut new);
        merged.extend(set);
        let gone = merged.keys().nth(dice.below(6) as usize).cloned();
        gone.map(|id| merged.remove(&id));
        let fit = Fit::new(&merged, &shelf, &computer, None);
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
    assert!(new.none > 200 && new.missed < 10, "{new:?}");
    assert!(
        there.plans > 50 && there.none > 10 && there.missed == 0,
        "{there:?}"
    );
}
