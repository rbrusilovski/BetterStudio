//! Random projects, in memory: what a plan says must work, step by step, with the checks that the
//! commands make.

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

/// Does what the message says. Every command in it must work.
fn follow(set: &mut Set, shelf: &Shelf, message: &str) -> usize {
    let commands = message
        .split('`')
        .filter(|text| text.starts_with("betterstudio skills "));
    let mut steps = 0;
    for command in commands {
        steps += 1;
        match command.split(' ').collect::<Vec<_>>()[2..] {
            ["remove", id] => {
                let id = SkillId::parse(id).unwrap();
                let users = crate::fit::users_of(&id, set).require;
                assert!(users.is_empty(), "{command}: {users:?}\n{message}");
                set.remove(&id).expect(command);
            }
            ["install", id, "--version", version] => {
                let version = SkillVersion::parse(version).unwrap();
                let package = shelf.version(&SkillId::parse(id).unwrap(), version);
                if let Err(err) = install(set, shelf, package.unwrap()) {
                    panic!("{command}: {}\n{message}", err.message);
                }
            }
            _ => panic!("{command}"),
        }
    }
    steps
}

/// Tries to install eight skills at random. Every advice given on the way is followed.
fn project(dice: &mut Dice, shelf: &Shelf, count: &mut [usize; 2]) -> Set {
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
        let had: Vec<_> = set.keys().cloned().collect();
        let steps = follow(&mut set, shelf, &err.message);
        if steps == 0 {
            continue;
        }
        count[0] += 1;
        count[1] += usize::from(steps > 1);
        // Whatever the project had is still there.
        let lost: Vec<_> = had.iter().filter(|id| !set.contains_key(id)).collect();
        assert!(lost.is_empty(), "{lost:?}: {}", err.message);
        // Unless another version of it was the advice, this very one can be installed now.
        if !set.contains_key(&id) {
            install(&mut set, shelf, package).expect(&err.message);
        }
    }
    set
}

#[test]
fn every_plan_works_to_its_end() {
    let computer = Computer::default();
    let (mut new, mut there) = ([0; 2], [0; 2]);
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
        let fit = Fit::new(&merged, &shelf, &computer, None);
        for id in merged.keys() {
            let offer = fit.offer(id);
            // The advice about its own needs, and not about those of another one.
            let own = |stop: &&OperationError| stop.message.starts_with("it needs the skill ");
            let Some(stop) = offer.stops.iter().find(own) else {
                continue;
            };
            let mut set = merged.clone();
            let steps = follow(&mut set, &shelf, &stop.message);
            if steps > 0 {
                there[0] += 1;
                there[1] += usize::from(steps > 1);
                let view = fit::view(&set);
                let mut needs = needs_of(id, &view).iter();
                assert!(needs.all(|need| need.optional || fits(need, &view)));
                assert!(merged.keys().all(|id| set.contains_key(id)));
            }
        }
    }
    // So that the numbers can't quietly become none.
    assert!(new[0] > 300 && new[1] > 100, "{new:?}");
    assert!(there[0] > 10 && there[1] > 10, "{there:?}");
}
