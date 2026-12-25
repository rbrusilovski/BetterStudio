//! How much a snapshot may hold, so that no page of a source can make every answer slow or fill
//! this computer's memory (roadmap 2G, check 7).
//!
//! `fetch` checks this once on the finished copy, before the copy can be used, so every way to ask
//! is covered: the commands, the daemon and MCP. It counts what the names and the search really
//! get: after the files are read, with every heading that is repeated and every kind of text.
//!
//! The limits are about half as much again as the pinned sources have. A source that honestly
//! grows past one is refused with a message that says so. Then somebody looks at it, and raises
//! the number here.

use std::collections::HashMap;

use crate::error::{Error, ErrorKind, Result};
use crate::lookup::names::Names;
use crate::search::{self, Size};
use crate::sources::{Repository, SourceKind, Sources};
use crate::store::Snapshot;

/// What Roblox's docs may put in the search. The pinned ones have 19,538 parts, 15.7 MB, 1.96
/// million words and 30,806 different ones.
const MOST_OF_DOCS: Size = Size {
    parts: 29_000,
    bytes: 23_500_000,
    words: 2_900_000,
    different: 46_000,
};
/// The same for each other source. The largest has 912 parts, 0.8 MB, 95,960 words and 5,797
/// different ones.
const MOST_OF_OTHERS: Size = Size {
    parts: 1_800,
    bytes: 1_500_000,
    words: 190_000,
    different: 12_000,
};
/// The names of the engine reference. The pinned one has 10,088.
const MOST_NAMES: usize = 15_000;
/// How often one type has one name. Now that is up to 6, for the forms of one constructor. A
/// lookup shows all of them.
const MOST_WITH_ONE_NAME: usize = 20;
/// The classes that one class inherits from, over all steps. Now that is up to 6. Every name that
/// is looked up goes through all of them.
const MOST_ABOVE: usize = 20;

/// Refuses `snapshot` when it holds far more than its `sources` ever had.
pub(crate) fn check(snapshot: &Snapshot, sources: &Sources) -> Result<()> {
    let docs = |of: &&Repository| of.kind == SourceKind::CreatorDocs;
    let docs = sources.repositories.iter().find(docs);
    let docs = docs.map_or("", |of| of.id.as_str());
    let refused = |source: &str, what: &str| {
        let name = sources.repositories.iter().find(|of| of.id == source);
        let name = name.map_or(source, |of| of.name.as_str());
        Err(Error::new(
            ErrorKind::Unreadable,
            format!("stopped: {name} has {what}. The copy in use, if any, wasn't changed"),
        ))
    };
    let names = Names::read(snapshot)?;
    if names.len() > MOST_NAMES {
        return refused(docs, "far more names in its reference than it ever had");
    }
    let mut times: HashMap<(usize, &str), usize> = HashMap::new();
    for at in 0..names.len() {
        let times = times
            .entry((names.get(at).owner, names.short(at)))
            .or_default();
        *times += 1;
        if *times > MOST_WITH_ONE_NAME {
            return refused(docs, "one name far too often on one page of its reference");
        }
        if names.get(at).owner == at && names.ancestors(at).len() > MOST_ABOVE {
            return refused(docs, "a class that inherits from far too many others");
        }
    }
    for (source, size) in search::sizes(snapshot, &names)? {
        if let Some(what) = far_more(size, source == docs) {
            return refused(&source, &format!("far more {what} than it ever had"));
        }
    }
    Ok(())
}

/// What a source of this size has too much of.
fn far_more(size: Size, is_docs: bool) -> Option<&'static str> {
    let most = if is_docs {
        MOST_OF_DOCS
    } else {
        MOST_OF_OTHERS
    };
    let all = [
        ("parts", size.parts, most.parts),
        ("text", size.bytes, most.bytes),
        ("words", size.words, most.words),
        ("different words", size.different, most.different),
    ];
    let over = all.into_iter().find(|(_, has, most)| has > most);
    over.map(|(what, ..)| what)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::Place;
    use crate::sources::ENGINE_FOLDER;
    use crate::testing::World;

    /// What fetching the made-up sources with these files more says is wrong with them.
    fn refused(repo: &str, files: impl IntoIterator<Item = (String, String)>) -> String {
        let folder = tempfile::tempdir().unwrap();
        let place = Place::at(folder.path().join("knowledge")).unwrap();
        let mut world = World::new();
        for (path, text) in files {
            world.put(repo, &path, &text);
        }
        world.publish();
        let fetched = world.fetch(&place);
        let in_use = place.look(Snapshot::open).is_ok();
        assert_eq!(fetched.is_ok(), in_use, "a refused copy was put in use");
        fetched.map_or_else(|err| err.to_string(), |_| String::new())
    }

    fn page(text: impl Into<String>) -> [(String, String); 1] {
        [("skills/more/SKILL.md".into(), text.into())]
    }

    fn class(name: &str, rest: &str) -> (String, String) {
        let path = format!("{ENGINE_FOLDER}classes/{name}.yaml");
        (path, format!("name: {name}\ntype: class\n{rest}"))
    }

    #[test]
    fn far_more_than_a_source_ever_had_is_refused() {
        let some = MOST_OF_OTHERS.parts - 100;
        // Pages with the same text are only counted once.
        let headings = |page, many| format!("# Care\nOil it {page} times.\n").repeat(many);
        let pages = |parts: usize| {
            (0..parts.div_ceil(400)).map(move |page| {
                let many = (parts - page * 400).min(400);
                (format!("skills/{page}/SKILL.md"), headings(page, many))
            })
        };
        assert_eq!(refused("skills", pages(some)), "");
        let said = refused("skills", pages(some + 200));
        assert!(said.contains("Example/skills has far more parts"), "{said}");
        let one_word = "a ".repeat(MOST_OF_OTHERS.words);
        assert!(refused("skills", page(one_word)).contains("far more words"));
        let different: String = (0..MOST_OF_OTHERS.different)
            .map(|n| format!("w{n} "))
            .collect();
        assert!(refused("skills", page(different)).contains("far more different words"));
        let long = format!("{} ", "a".repeat(999)).repeat(MOST_OF_OTHERS.bytes / 1_000);
        assert!(refused("skills", page(long)).contains("far more text"));
    }

    /// Each limit is only so far from what the pinned sources have.
    #[test]
    fn docs_may_have_more_but_only_so_much() {
        let has = Size {
            parts: 19_538,
            bytes: 15_743_461,
            words: 1_962_400,
            different: 30_806,
        };
        assert_eq!(far_more(has, true), None);
        assert_eq!(far_more(has, false), Some("parts"));
        for (what, twice) in [
            (
                "parts",
                Size {
                    parts: has.parts * 2,
                    ..has
                },
            ),
            (
                "text",
                Size {
                    bytes: has.bytes * 2,
                    ..has
                },
            ),
            (
                "words",
                Size {
                    words: has.words * 2,
                    ..has
                },
            ),
            (
                "different words",
                Size {
                    different: has.different * 2,
                    ..has
                },
            ),
        ] {
            assert_eq!(far_more(twice, true), Some(what));
        }
    }

    /// The same words are counted wherever a source puts them, and however it writes them.
    #[test]
    fn all_that_the_search_gets_is_counted() {
        let size = |text: &str| {
            let folder = tempfile::tempdir().unwrap();
            let place = Place::at(folder.path().join("knowledge")).unwrap();
            let mut world = World::new();
            let (path, text) = class("Gizmo", text);
            world.put("docs", &path, &text);
            world.publish();
            world.fetch(&place).unwrap();
            let snapshot = place.look(Snapshot::open).unwrap();
            let names = Names::read(&snapshot).unwrap();
            search::sizes(&snapshot, &names).unwrap()["docs"]
        };
        let without = size("");
        let more = |text: &str| {
            let with = size(text);
            let more = [
                with.parts - without.parts,
                with.words - without.words,
                with.different - without.different,
            ];
            (more, with.bytes - without.bytes)
        };
        let heading = "zyx ".repeat(10);
        // Under two headings of ten words, each cut has them again, and its title a second time.
        let long = format!(
            "  # {heading}\n  ## {heading}\n{}",
            "  qwe\n\n".repeat(1_500)
        );
        for field in ["summary", "description", "deprecation_message"] {
            let ([parts, words, different], bytes) = more(&format!("{field}: |\n{long}"));
            assert_eq!((parts, different), (3, 2), "{field}");
            assert!(words >= 1_500 + 4 * 2 * 20 && bytes > 7_500, "{field}");
            let escaped = r"\x71\x77\x65 ".repeat(50);
            let (counted, _) = more(&format!("{field}: \"{escaped}\""));
            assert_eq!(counted, [0, 50, 1], "{field}");
        }
    }

    #[test]
    fn a_reference_has_only_so_many_names() {
        let speeds = |many: usize, name: fn(usize) -> String| {
            let members = (0..many).map(|n| format!("  - name: Gizmo.{}\n", name(n)));
            let members: String = members.collect();
            refused("docs", [class("Gizmo", &format!("properties:\n{members}"))])
        };
        assert_eq!(speeds(300, |n| format!("Speed{n}")), "");
        let said = speeds(MOST_NAMES, |n| format!("Speed{n}"));
        assert!(said.contains("far more names"), "{said}");
        assert_eq!(speeds(MOST_WITH_ONE_NAME, |_| "Speed".into()), "");
        // A name that ends in a space is looked up without it.
        let said = speeds(MOST_WITH_ONE_NAME + 1, |n| {
            format!("Speed{}", " ".repeat(n % 2))
        });
        assert!(said.contains("one name far too often"), "{said}");
        let items = "  - name: Shiny\n".repeat(MOST_WITH_ONE_NAME + 1);
        let path = format!("{ENGINE_FOLDER}enums/Gloss.yaml");
        let text = format!("name: Gloss\ntype: enum\nitems:\n{items}");
        assert!(refused("docs", [(path, text)]).contains("one name far too often"));
    }

    /// Each name that is looked up goes through all classes above its own.
    #[test]
    fn a_class_can_only_have_so_many_above_it() {
        let under =
            |n: usize, above: &str| class(&format!("C{n}"), &format!("inherits: [{above}]"));
        let chain = |long| {
            let classes = (0..=long).map(|n| match n {
                last if last == long => under(n, ""),
                _ => under(n, &format!("C{}", n + 1)),
            });
            refused("docs", classes)
        };
        assert_eq!(chain(MOST_ABOVE), "");
        assert!(chain(MOST_ABOVE + 1).contains("inherits from far too many"));
        // Two that inherit from each other are no reason to go on for ever, and neither are many
        // ways to one class.
        assert_eq!(refused("docs", [under(0, "C1"), under(1, "C0")]), "");
        // Two classes in each layer, and each inherits both of the next.
        let layers = (0..MOST_ABOVE).map(|n| {
            let next = (n / 2 + 1) * 2;
            let both = format!("C{next}, C{}, C{next}", next + 1);
            under(n, if next < MOST_ABOVE { &both } else { "" })
        });
        assert_eq!(refused("docs", layers), "");
    }
}
