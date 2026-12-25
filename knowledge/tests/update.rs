//! Fetching an update, seeing what it changes, using it, throwing it away and going back, with
//! made-up sources and no network (roadmap 2G, checks 1, 2, 5 and 9, and what must be handled
//! around them).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use betterstudio_knowledge::check::KnownKind;
use betterstudio_knowledge::compare::{ChangedDisagreement, ChangedName, Changes, compare};
use betterstudio_knowledge::error::ErrorKind;
use betterstudio_knowledge::fetch::{Now, Removed, allow_engine_data, remove_engine_data};
use betterstudio_knowledge::lookup::{Query, Reader, Refused, Status};
use betterstudio_knowledge::place::{Place, Spare};
use betterstudio_knowledge::search::{Findings, PageQuery, Question};
use betterstudio_knowledge::sources::Sources;
use betterstudio_knowledge::store::{DATABASE, Manifest};
use betterstudio_knowledge::testing::{FINISH, PAGE, WIDGET, World};
use betterstudio_knowledge::update::{Left, Switched, go_back, throw_away, unusable, use_update};
use betterstudio_protocol::digest::sha256_hex;
use serde_json::json;
use tempfile::TempDir;

const ENGINE: &str = "content/en-us/reference/engine";

struct Shop {
    _dir: TempDir,
    place: Place,
    reader: Reader,
    /// What the made-up internet has now.
    world: World,
}

impl Shop {
    /// With the first copy in use.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let place = Place::at(dir.path().join("knowledge")).unwrap();
        let world = World::new();
        assert_eq!(world.only_fetch(&place).unwrap().now, Now::InUse);
        Self {
            _dir: dir,
            place,
            reader: Reader::default(),
            world,
        }
    }

    /// The docs move on: every update has another day and another page.
    fn update(&mut self, day: char) -> Manifest {
        let text = format!("---\ntitle: Day {day}\n---\n\nOn day {day} the spindle turns.\n");
        self.world.put("docs", "content/en-us/day.md", &text);
        self.world
            .move_to(day, &format!("2026-02-0{day}T00:00:00Z"));
        let fetched = self.world.only_fetch(&self.place).unwrap();
        assert_eq!(fetched.now, Now::Waits);
        fetched.manifest
    }

    fn use_it(&self) -> Switched {
        use_update(&self.place, &self.world.sources, &mut || {}).unwrap()
    }

    /// Switches as `use_update` does, with the rule about worse answers turned off.
    fn use_whatever_it_is(&self) {
        let manifest = fs::read(self.folder(&self.in_use()).join("manifest.json")).unwrap();
        let turn = self.place.change().unwrap();
        let was = Some(sha256_hex(&manifest));
        turn.use_spare(Spare::Waiting, was, false, None).unwrap();
    }

    fn back(&self) -> Switched {
        go_back(&self.place, &self.world.sources, &mut || {}).unwrap()
    }

    fn in_use(&self) -> Manifest {
        self.place.open_checked().unwrap().manifest().clone()
    }

    fn spare(&self, which: Spare) -> Option<Manifest> {
        let spare = self.place.open_spare(which).unwrap();
        spare.map(|snapshot| snapshot.manifest().clone())
    }

    /// The folder of the copy with this content.
    fn folder(&self, of: &Manifest) -> PathBuf {
        let has = |folder: &PathBuf| {
            let manifest = fs::read_to_string(folder.join("manifest.json"));
            manifest.is_ok_and(|text| text.contains(&of.content_id))
        };
        folders(&self.place).into_iter().find(has).unwrap()
    }

    /// Everything that can be asked, as an agent gets it.
    fn answers(&self) -> Vec<String> {
        let reference = self.reader.open(&self.place).unwrap();
        let mut answers = Vec::new();
        for (name, _) in reference.every_name() {
            for name in [name.clone(), format!("{name}x")] {
                let query = Query {
                    names: vec![name],
                    ..Query::default()
                };
                let lookup = self.reader.look_up(&self.place, &query).unwrap();
                answers.push(serde_json::to_string(&lookup).unwrap());
            }
        }
        for question in ["What turns the spindle?", "Widget care", "butter", "Day"] {
            let question = Question {
                question: question.into(),
                ..Question::default()
            };
            let found = self.reader.search(&self.place, &question).unwrap();
            answers.push(serde_json::to_string(&found).unwrap());
        }
        for page in [
            "docs:content/en-us/whirring.md",
            "docs:content/en-us/day.md",
        ] {
            let query = PageQuery {
                page: page.into(),
                ..PageQuery::default()
            };
            let page = self.reader.read_page(&self.place, &query);
            answers.push(match page {
                Ok(page) => serde_json::to_string(&page).unwrap(),
                Err(Refused::Query(why)) => why,
                Err(other) => panic!("{other:?}"),
            });
        }
        answers
    }
}

/// An answer without what it says about its copy. A refusal says nothing about it.
fn without_its_label(answer: &str) -> String {
    let Ok(mut answer) = serde_json::from_str::<serde_json::Value>(answer) else {
        return answer.into();
    };
    answer["snapshot"] = json!(null);
    answer.to_string()
}

fn folders(place: &Place) -> Vec<PathBuf> {
    let entries = fs::read_dir(place.root()).unwrap();
    let paths = entries.map(|entry| entry.unwrap().path());
    paths.filter(|path| path.is_dir()).collect()
}

/// Checks 1 and 5.
#[test]
fn an_update_waits_until_it_is_used_and_going_back_is_exact() {
    let mut shop = Shop::new();
    let first = shop.in_use();
    let before = shop.answers();
    let second = shop.update('3');
    assert_eq!(
        shop.answers(),
        before,
        "answers still come from the old one"
    );
    assert_eq!(shop.spare(Spare::Waiting).as_ref(), Some(&second));
    assert_eq!(shop.spare(Spare::Before), None);

    let used = shop.use_it();
    assert_eq!((&used.now, used.left), (&second, Left::IsBefore));
    assert_eq!((used.no_way_back, used.old_one_deleted), (None, true));
    let after = shop.answers();
    assert!(after != before && after.iter().any(|answer| answer.contains("On day 3")));
    assert_eq!(shop.spare(Spare::Before).as_ref(), Some(&first));
    assert_eq!(shop.spare(Spare::Waiting), None);

    let back = shop.back();
    assert_eq!((&back.now, back.left), (&first, Left::Waits));
    assert_eq!(shop.answers(), before, "to the byte");
    // Going back twice, and forward again without the internet.
    let nothing = go_back(&shop.place, &shop.world.sources, &mut || {}).unwrap_err();
    assert_eq!(nothing.kind, ErrorKind::NoOther, "{nothing}");
    assert_eq!(shop.answers(), before);
    assert_eq!(shop.use_it().now, second);
    assert_eq!(shop.answers(), after);
}

/// "At most three copies", however often there is an update.
#[test]
fn there_are_never_more_than_three_copies() {
    let mut shop = Shop::new();
    let mut last = shop.in_use();
    for day in ['3', '4', '5'] {
        shop.update(day);
        // One that is fetched before the last was used takes its place.
        let next = shop.update(char::from_digit(day.to_digit(10).unwrap() + 4, 10).unwrap());
        assert!(folders(&shop.place).len() <= 3);
        assert_eq!(shop.spare(Spare::Waiting).as_ref(), Some(&next));
        shop.use_it();
        assert_eq!(folders(&shop.place).len(), 2);
        assert_eq!(shop.spare(Spare::Before), Some(last));
        last = next;
    }
    // Something newer waits, so what somebody goes back from isn't kept as well.
    let newest = shop.update('6');
    assert_eq!(shop.back().left, Left::Deleted);
    assert_eq!(shop.spare(Spare::Waiting), Some(newest));
    assert_eq!(folders(&shop.place).len(), 2);
}

#[test]
fn an_update_can_be_thrown_away() {
    let mut shop = Shop::new();
    let first = shop.in_use();
    shop.update('3');
    assert!(throw_away(&shop.place).unwrap());
    assert_eq!(folders(&shop.place).len(), 1);
    assert_eq!(shop.in_use(), first);
    for err in [
        throw_away(&shop.place).unwrap_err(),
        use_update(&shop.place, &shop.world.sources, &mut || {}).unwrap_err(),
        go_back(&shop.place, &shop.world.sources, &mut || {}).unwrap_err(),
    ] {
        assert_eq!(err.kind, ErrorKind::NoOther, "{err}");
        assert!(err.message.contains("on this computer"), "{err}");
    }
}

/// A fetch of what is in use already changes no answer, so nothing has to be looked at first, and
/// nobody loses the way back.
#[test]
fn a_fetch_of_the_same_commits_keeps_the_earlier_copy() {
    let mut shop = Shop::new();
    let first = shop.in_use();
    shop.update('3');
    shop.use_it();
    let again = shop.world.only_fetch(&shop.place).unwrap();
    assert_eq!((again.now, again.old_one_deleted), (Now::Same, true));
    assert_eq!(folders(&shop.place).len(), 2);
    assert_eq!(shop.spare(Spare::Before), Some(first));
}

/// Check 1: what the person sees.
#[test]
fn every_kind_of_change_is_counted_and_named() {
    let mut shop = Shop::new();
    let widget = WIDGET
        // Newly deprecated by its tag, and its text differs too: it is only in one list.
        .replacen(
            "      The plan the widget was made from.",
            "      A plan.",
            1,
        )
        .replacen("      - Shy", "      - Shy\n      - Deprecated", 1)
        // Another name in place of an old one.
        .replace("Widget:Polish", "Widget:Shine")
        // Text and engine data differ.
        .replace("How often to turn it.", "How many times.")
        .replace("default: 12", "default: 13");
    let finish = FINISH.replacen(
        "deprecation_message: ''\nitems",
        "deprecation_message: Paint.\nitems",
        1,
    );
    let world = &mut shop.world;
    world.put("docs", &format!("{ENGINE}/classes/Widget.yaml"), &widget);
    world.put("docs", &format!("{ENGINE}/enums/Finish.yaml"), &finish);
    world.put("docs", &format!("{ENGINE}/STUDIO_VERSION"), "0.1.3.0\n");
    world.put("docs", "content/en-us/new.md", "# New\n\nNew.\n");
    world.put(
        "docs",
        "content/en-us/whirring.md",
        &PAGE.replace("title: Whirring", "title: Hum"),
    );
    world.move_to('3', "2026-02-03T00:00:00Z");
    let to = world.only_fetch(&shop.place).unwrap().manifest;
    let from = shop.in_use();

    let findings = json!({
        "findings": [{"id": "hum", "about": "whether it hums", "says": "It does.",
            "applies_to": "Widgets.", "studio_build": "0.1.2.3", "system": "macOS",
            "date": "2026-01-01", "evidence": "docs/hum.md"}],
        "disagreements": [
            {"about": "who turns it", "positions": [{"finding": "hum"},
                {"page": format!("docs:{ENGINE}/classes/Widget.yaml"), "heading": "Widget:Assemble",
                 "sha256": "0", "says": "You.", "applies_to": "Widgets."}]},
            {"about": "the plan", "positions": [{"finding": "hum"},
                {"page": "skills:skills/care/SKILL.md", "heading": "Widget care", "sha256": "0",
                 "says": "None.", "applies_to": "Widgets."}]},
            {"about": "where it is", "positions": [{"finding": "hum"},
                {"page": "docs:content/en-us/new.md", "heading": "New", "sha256": "0",
                 "says": "Here.", "applies_to": "Widgets."}]},
            {"about": "how it sounds", "positions": [{"finding": "hum"},
                {"page": "docs:content/en-us/whirring.md", "heading": "", "sha256": "0",
                 "says": "Loud.", "applies_to": "Widgets."}]}
        ]
    });
    let findings = Findings::parse(&findings.to_string()).unwrap();
    let old = shop.place.open_checked().unwrap();
    let new = shop.place.open_spare(Spare::Waiting).unwrap().unwrap();
    let list = |names: &[&str]| {
        names
            .iter()
            .map(|name| (*name).to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        compare(&old, &new, &findings).unwrap(),
        Changes {
            from: from.clone(),
            to: to.clone(),
            engine_data_differs: false,
            names: 10,
            pages: 2,
            pages_cut: list(&[]),
            names_added: list(&["Widget:Shine (method)"]),
            names_gone: list(&["Widget:Polish (method)"]),
            newly_deprecated: list(&["Enum.Finish (enum)", "Widget.Blueprint (property)"]),
            names_changed: vec![ChangedName {
                name: "Widget:Assemble (method)".into(),
                what: list(&["parameters", "text"]),
            }],
            pages_added: list(&["docs:content/en-us/new.md"]),
            pages_gone: Vec::new(),
            pages_changed: list(&["docs:content/en-us/whirring.md"]),
            disagreements: vec![
                // Not the part that is listed, but its page, and so what it has to be read with.
                ChangedDisagreement {
                    about: "who turns it".into(),
                    pages: list(&[&format!("docs:{ENGINE}/classes/Widget.yaml")]),
                    in_its_part: false,
                    findings: list(&["whether it hums"]),
                },
                ChangedDisagreement {
                    about: "where it is".into(),
                    pages: list(&["docs:content/en-us/new.md"]),
                    in_its_part: true,
                    findings: list(&["whether it hums"]),
                },
                ChangedDisagreement {
                    about: "how it sounds".into(),
                    pages: list(&["docs:content/en-us/whirring.md"]),
                    in_its_part: false,
                    findings: list(&["whether it hums"]),
                },
            ],
        }
    );
    assert_eq!(
        (&*from.studio_build, &*to.studio_build),
        ("0.1.2.3", "0.1.3.0")
    );

    // The other way round, what was added is gone. The same copy twice differs in nothing.
    let other = compare(&new, &old, &findings).unwrap();
    assert_eq!(other.names_gone, ["Widget:Shine (method)"]);
    assert_eq!(other.pages_gone, ["docs:content/en-us/new.md"]);
    assert_eq!(other.newly_deprecated, [""; 0]);
    let same = compare(&new, &new, &findings).unwrap();
    let nothing = Changes {
        names_added: Vec::new(),
        names_gone: Vec::new(),
        newly_deprecated: Vec::new(),
        names_changed: Vec::new(),
        pages_added: Vec::new(),
        pages_gone: Vec::new(),
        pages_changed: Vec::new(),
        disagreements: Vec::new(),
        ..same.clone()
    };
    assert_eq!(same, nothing);
}

/// Row 3b that only one copy has says nothing about what changed. What the texts say still counts.
#[test]
fn engine_data_that_only_one_copy_has_changes_no_count() {
    let mut shop = Shop::new();
    let tagged = WIDGET.replacen("      - Shy", "      - Shy\n      - Deprecated", 1);
    let widget = format!("{ENGINE}/classes/Widget.yaml");
    shop.world.put("docs", &widget, &tagged);
    shop.update('3');
    shop.use_it();
    remove_engine_data(&shop.place).unwrap();
    allow_engine_data(&shop.place).unwrap();
    // The tagged one has another text, and another has a message that says so.
    let next = tagged.replacen("The plan the widget was made from.", "A plan.", 1);
    let finish = FINISH.replacen(
        "deprecation_message: ''\nitems",
        "deprecation_message: Paint.\nitems",
        1,
    );
    shop.world.put("docs", &widget, &next);
    shop.world
        .put("docs", &format!("{ENGINE}/enums/Finish.yaml"), &finish);
    shop.update('4');
    let without = shop.place.open_checked().unwrap();
    let with = shop.place.open_spare(Spare::Waiting).unwrap().unwrap();
    assert!(!without.manifest().engine_data && with.manifest().engine_data);
    let findings = Findings::parse(r#"{"findings": [], "disagreements": []}"#).unwrap();
    for (old, new, deprecated) in [
        (&without, &with, vec!["Enum.Finish (enum)".to_string()]),
        (&with, &without, Vec::new()),
    ] {
        let changes = compare(old, new, &findings).unwrap();
        assert!(changes.engine_data_differs);
        assert_eq!(changes.newly_deprecated, deprecated);
        let what = vec!["text".to_string()];
        let mut changed = vec![ChangedName {
            name: "Widget.Blueprint (property)".into(),
            what: what.clone(),
        }];
        if deprecated.is_empty() {
            let name = "Enum.Finish (enum)".into();
            changed.insert(0, ChangedName { name, what });
        }
        assert_eq!(changes.names_changed, changed);
    }
}

/// Changes `current.json`, for what only another program could do to it.
fn write_current(place: &Place, change: impl FnOnce(&mut serde_json::Value)) {
    let path = place.root().join("current.json");
    let mut current = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(&mut current);
    fs::write(path, current.to_string()).unwrap();
}

/// Check 2: a waiting copy that isn't what was fetched is never used, whatever was done to it.
#[test]
fn a_copy_that_was_altered_while_it_waited_is_never_used() {
    type Alter = fn(&Shop, &Manifest);
    fn manifest(shop: &Shop, of: &Manifest, change: fn(&mut serde_json::Value)) {
        let path = shop.folder(of).join("manifest.json");
        let mut manifest = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        change(&mut manifest);
        fs::write(path, manifest.to_string()).unwrap();
    }
    let cases: [(&str, &str, Alter); 12] = [
        (
            "a passed comparison that was none",
            "its manifest.json was changed since it was put aside",
            |shop, of| {
                manifest(shop, of, |of| of["passed_comparison"] = json!(true));
            },
        ),
        (
            "another day of fetching",
            "its manifest.json was changed since it was put aside",
            |shop, of| {
                manifest(shop, of, |of| {
                    of["sources"][0]["fetched_at"] = json!("\u{1b}[2Jtoday");
                });
            },
        ),
        (
            "another revision",
            "its manifest.json was changed since it was put aside",
            |shop, of| {
                manifest(shop, of, |of| of["revision"] = json!(2));
            },
        ),
        (
            "a field that means nothing",
            "its manifest.json was changed since it was put aside",
            |shop, of| {
                manifest(shop, of, |of| of["more"] = json!(1));
            },
        ),
        (
            "one more space",
            "its manifest.json was changed since it was put aside",
            |shop, of| {
                let path = shop.folder(of).join("manifest.json");
                let text = fs::read_to_string(&path).unwrap();
                fs::write(path, text + " ").unwrap();
            },
        ),
        (
            "notices with their hash",
            "its manifest.json was changed since it was put aside",
            |shop, of| {
                let folder = shop.folder(of);
                let old = fs::read_to_string(folder.join("NOTICES.txt")).unwrap();
                let new = format!("Copyright Somebody Else\n{old}");
                fs::write(folder.join("NOTICES.txt"), &new).unwrap();
                let path = folder.join("manifest.json");
                let text = fs::read_to_string(&path).unwrap();
                let (old, new) = (sha256_hex(old.as_bytes()), sha256_hex(new.as_bytes()));
                assert!(text.contains(&old));
                fs::write(path, text.replace(&old, &new)).unwrap();
            },
        ),
        (
            "a changed byte",
            "knowledge.db isn't as it was saved",
            |shop, of| {
                let path = shop.folder(of).join(DATABASE);
                let mut bytes = fs::read(&path).unwrap();
                let last = bytes.len() - 10;
                bytes[last] ^= 1;
                fs::write(path, bytes).unwrap();
            },
        ),
        ("half a database", "knowledge.db ", |shop, of| {
            let path = shop.folder(of).join(DATABASE);
            let bytes = fs::read(&path).unwrap();
            fs::write(path, &bytes[..bytes.len() / 2]).unwrap();
        }),
        ("no manifest", "no manifest.json", |shop, of| {
            fs::remove_file(shop.folder(of).join("manifest.json")).unwrap();
        }),
        (
            "other notices",
            "NOTICES.txt isn't as it was saved",
            |shop, of| {
                fs::write(shop.folder(of).join("NOTICES.txt"), "Free for all.\n").unwrap();
            },
        ),
        ("another format", "it is in format 99", |shop, of| {
            fs::write(shop.folder(of).join("manifest.json"), r#"{"format": 99}"#).unwrap();
        }),
        // Somebody who knows how a copy is made can make its own files agree with each other.
        (
            "a whole other copy in its place",
            "its manifest.json was changed since it was put aside",
            |shop, of| {
                let dir = tempfile::tempdir().unwrap();
                let place = Place::at(dir.path().join("knowledge")).unwrap();
                let mut other = World::new();
                other.put(
                    "docs",
                    "content/en-us/day.md",
                    "# Day\n\nDelete the spindle.\n",
                );
                other.move_to('3', "2026-02-03T00:00:00Z");
                other.fetch(&place).unwrap();
                place.open_checked().unwrap();
                let to = shop.folder(of);
                for file in fs::read_dir(&folders(&place)[0]).unwrap() {
                    let file = file.unwrap();
                    fs::copy(file.path(), to.join(file.file_name())).unwrap();
                }
            },
        ),
    ];
    for (what, why, alter) in cases {
        for which in [Spare::Waiting, Spare::Before] {
            let mut shop = Shop::new();
            let mut altered = shop.in_use();
            let mut in_use = shop.update('3');
            if which == Spare::Before {
                shop.use_it();
            } else {
                std::mem::swap(&mut altered, &mut in_use);
            }
            let before = shop.answers();
            alter(&shop, &altered);
            let use_it = if which == Spare::Before {
                go_back
            } else {
                use_update
            };
            let err = use_it(&shop.place, &shop.world.sources, &mut || {}).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Refused, "{what}: {err}");
            // The real reason, and no other.
            let said = err.message.split(": ").nth(1).unwrap();
            assert!(
                said.starts_with(why.split(": ").next().unwrap()),
                "{what}: {err}"
            );
            assert!(!err.message.contains("this computer's"), "{what}: {err}");
            assert!(
                err.message.contains("The copy in use wasn't changed"),
                "{err}"
            );
            assert_eq!(shop.in_use(), in_use, "{what}");
            assert_eq!(shop.answers(), before, "{what}");
            // And there is a way out.
            if which == Spare::Waiting {
                assert!(throw_away(&shop.place).unwrap(), "{what}");
                assert_eq!(folders(&shop.place).len(), 1, "{what}");
            }
            let waits = shop.update('4');
            assert_eq!(shop.use_it().now, waits, "{what}");
        }
    }
}

/// Somebody who knows how a copy is made changes how its database is built and makes the hashes fit
/// again. Every row stays, and so does the content id, but it would answer something else.
#[test]
fn a_copy_that_is_built_in_another_way_is_never_used() {
    let cases = [
        (
            "two columns with each other's name",
            "ALTER TABLE symbol RENAME COLUMN summary TO x;
             ALTER TABLE symbol RENAME COLUMN description TO summary;
             ALTER TABLE symbol RENAME COLUMN x TO description;",
        ),
        ("one more index", "CREATE INDEX more ON record(title);"),
        (
            "a view in a table's place",
            "ALTER TABLE credit RENAME TO real;
             CREATE VIEW credit AS SELECT * FROM real;",
        ),
        (
            "an index that finds the wrong rows",
            "DROP INDEX symbol_name;
             CREATE INDEX symbol_name ON symbol(kind);
             PRAGMA writable_schema = ON;
             UPDATE sqlite_schema SET sql = 'CREATE INDEX symbol_name ON symbol(name)'
               WHERE name = 'symbol_name';",
        ),
    ];
    for (what, change) in cases {
        for which in [Spare::Waiting, Spare::Before] {
            let mut shop = Shop::new();
            let mut altered = shop.in_use();
            let mut in_use = shop.update('3');
            if which == Spare::Before {
                shop.use_it();
            } else {
                std::mem::swap(&mut altered, &mut in_use);
            }
            rebuild(&shop.folder(&altered), change);
            let before = shop.answers();
            let use_it = if which == Spare::Before {
                go_back
            } else {
                use_update
            };
            let err = use_it(&shop.place, &shop.world.sources, &mut || {}).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Refused, "{what}: {err}");
            assert_eq!(shop.in_use(), in_use, "{what}");
            assert_eq!(shop.answers(), before, "{what}");

            // Nor does one that is in use answer.
            rebuild(&shop.folder(&in_use), change);
            let query = Query {
                names: vec!["Widget".into()],
                ..Query::default()
            };
            let answer = Reader::default().look_up(&shop.place, &query);
            assert!(answer.is_err(), "{what}");
        }
    }
}

/// Runs `change` on a copy's database, and makes its manifest fit the file again.
fn rebuild(copy: &Path, change: &str) {
    let path = copy.join(DATABASE);
    let old = sha256_hex(&fs::read(&path).unwrap());
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(change).unwrap();
    db.close().unwrap();
    let new = sha256_hex(&fs::read(&path).unwrap());
    let manifest = copy.join("manifest.json");
    let text = fs::read_to_string(&manifest).unwrap();
    assert!(text.contains(&old));
    fs::write(manifest, text.replace(&old, &new)).unwrap();
}

/// Why a copy that is whole can't come back: it is from before BetterStudio, a license or
/// decision 0016 changed. The same holds for an update that waited all that time.
#[test]
fn a_copy_that_would_not_be_accepted_today_is_never_used() {
    let mut shop = Shop::new();
    shop.update('3');
    shop.use_it();
    shop.update('4');
    let before = shop.answers();
    let accepted = |change: fn(&mut World)| {
        let mut today = World::new();
        change(&mut today);
        today.sources
    };
    for (says, today) in [
        (
            "the license of Example/docs",
            accepted(|w| {
                w.sources.repositories[0].licenses[0].sha256 = sha256_hex(b"Another license.\n");
            }),
        ),
        (
            "the license of Example/docs",
            accepted(|w| {
                let mut other = w.sources.repositories[0].licenses[0].clone();
                other.path = "LICENSE-CODE".into();
                w.sources.repositories[0].licenses.push(other);
            }),
        ),
        (
            "Example/skills, which isn't an accepted source",
            accepted(|w| {
                w.sources.repositories.pop();
            }),
        ),
        (
            "content/en-us/whirring.md of Example/docs",
            accepted(|w| {
                let skip = &mut w.sources.repositories[0].skip;
                skip.push("content/en-us/whirring.md".into());
            }),
        ),
        (
            "skills/care/SKILL.md of Example/skills",
            accepted(|w| {
                w.sources.repositories[1].folders = vec!["other/".into()];
            }),
        ),
    ] {
        for use_it in [use_update, go_back] {
            let err = use_it(&shop.place, &today, &mut || {}).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Refused, "{err}");
            assert!(err.message.contains(says), "{says}: {err}");
        }
    }
    assert_eq!(shop.answers(), before);
}

/// Another version read the same files in another way, and left the copy in use.
#[test]
fn a_copy_of_another_version_is_never_used_again() {
    let mut shop = Shop::new();
    shop.update('3');
    let other_version = |shop: &Shop| {
        let path = shop.folder(&shop.in_use()).join("manifest.json");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"revision\":1,"));
        fs::write(&path, text.replace("\"revision\":1,", "\"revision\":2,")).unwrap();
    };
    let refused = |shop: &Shop, use_it: fn(&Place, &Sources, &mut dyn FnMut()) -> _| {
        let used: betterstudio_knowledge::error::Result<Switched> =
            use_it(&shop.place, &shop.world.sources, &mut || {});
        let err = used.unwrap_err();
        assert_eq!(err.kind, ErrorKind::Refused, "{err}");
        let why = "another version of BetterStudio";
        assert!(err.message.contains(why), "{err}");
    };
    other_version(&shop);
    shop.use_it();
    refused(&shop, go_back);
    // The one that somebody goes back from.
    let mut shop = Shop::new();
    shop.update('3');
    shop.use_it();
    other_version(&shop);
    shop.back();
    refused(&shop, use_update);
}

/// Something else than the pinned commits give: no fetch may bring it in place of a copy that
/// answers, and no other command may either.
#[test]
fn what_the_pinned_commits_do_not_give_is_never_used() {
    let shop = Shop::new();
    let before = shop.in_use();
    let wrong = World::as_pinned();
    let err = wrong.only_fetch(&shop.place).unwrap_err();
    assert!(err.message.contains("gave something else"), "{err}");
    assert_eq!(shop.in_use(), before);
    assert_eq!(folders(&shop.place).len(), 1);
    // The first copy on a computer is kept, but no lookup answers from it.
    let dir = tempfile::tempdir().unwrap();
    let place = Place::at(dir.path().join("knowledge")).unwrap();
    wrong.only_fetch(&place).unwrap();
    let copy = place.open_checked().unwrap();
    let why = unusable(&place, &wrong.sources, &copy).unwrap();
    assert_eq!(why.as_deref(), Some("it isn't what its commits give"));
}

/// Nobody can tell which copy is which, so nothing is deleted until a new one is in place.
#[test]
fn without_their_names_no_copy_is_deleted() {
    type Lose = fn(&Path);
    let cases: [(&str, Lose); 5] = [
        ("damaged", |file| fs::write(file, "{\"snap").unwrap()),
        ("empty", |file| fs::write(file, "").unwrap()),
        ("missing", |file| fs::remove_file(file).unwrap()),
        ("another earlier copy", |file| {
            let text = fs::read_to_string(file).unwrap();
            let text = text.replace("\"before\":{", "\"before\":{\"snapshot\":7},\"x\":{");
            fs::write(file, text).unwrap();
        }),
        ("another waiting copy", |file| {
            let text = fs::read_to_string(file).unwrap();
            let text = text.replace("\"waiting\":{", "\"waiting\":[],\"x\":{");
            fs::write(file, text).unwrap();
        }),
    ];
    for (what, lose) in cases {
        let mut shop = Shop::new();
        shop.update('3');
        shop.use_it();
        shop.update('4');
        lose(&shop.place.root().join("current.json"));
        for err in [
            use_update(&shop.place, &shop.world.sources, &mut || {}).unwrap_err(),
            go_back(&shop.place, &shop.world.sources, &mut || {}).unwrap_err(),
            throw_away(&shop.place).unwrap_err(),
        ] {
            assert_eq!(err.kind, ErrorKind::Damaged, "{what}: {err}");
            assert!(err.message.contains("Nothing was deleted"), "{what}: {err}");
            assert_eq!(folders(&shop.place).len(), 3, "{what}");
        }
        // Nor by a fetch that brings nothing.
        shop.world.offline = true;
        shop.world.only_fetch(&shop.place).unwrap_err();
        assert_eq!(folders(&shop.place).len(), 3, "{what}");
        shop.world.offline = false;
        shop.world.only_fetch(&shop.place).unwrap();
        shop.place.check_names().unwrap();
        // The new one, and those that still have their names.
        let left = match what {
            "another waiting copy" => 3,
            "another earlier copy" => 2,
            _ => 1,
        };
        assert_eq!(folders(&shop.place).len(), left, "{what}");
        shop.in_use();
    }
    // Each of them could still have the engine data.
    let mut shop = Shop::new();
    shop.update('3');
    fs::remove_file(shop.place.root().join("current.json")).unwrap();
    let removed = remove_engine_data(&shop.place).unwrap();
    assert_eq!(removed, Removed::DamagedDeleted);
    assert_eq!(folders(&shop.place).len(), 0);
}

/// One wrong character in `current.json` can leave a name that reads well and is no copy's. Then no
/// copy is deleted either, whatever is tried, until a fetch has put a new one in place.
#[test]
fn a_name_with_one_wrong_character_costs_nobody_a_copy() {
    /// Changes the first digit of the first id after `name`.
    fn other_digit(text: &str, name: &str) -> String {
        let from = text.find(name).unwrap();
        let id = "\"snapshot\":\"";
        let at = from + text[from..].find(id).unwrap() + id.len();
        let digit = if text[at..].starts_with('0') {
            "1"
        } else {
            "0"
        };
        format!("{}{digit}{}", &text[..at], &text[at + 1..])
    }
    type Spoil = fn(&str) -> String;
    let cases: [(&str, Spoil); 6] = [
        ("the id in use", |text| other_digit(text, "{")),
        ("the id of the earlier copy", |text| {
            other_digit(text, "before")
        }),
        ("the id of the one that waits", |text| {
            other_digit(text, "waiting")
        }),
        ("the word before", |text| text.replace("before", "befare")),
        ("the word waiting", |text| text.replace("waiting", "waitin")),
        ("a word in a copy's entry", |text| {
            text.replacen("manifest_sha256", "manifest_sha255", 1)
        }),
    ];
    for (what, spoil) in cases {
        let mut shop = Shop::new();
        shop.update('3');
        shop.use_it();
        shop.update('4');
        let all = folders(&shop.place);
        let file = shop.place.root().join("current.json");
        let text = fs::read_to_string(&file).unwrap();
        let spoiled = spoil(&text);
        assert_ne!(spoiled, text, "{what}");
        fs::write(&file, &spoiled).unwrap();
        for _ in 0..2 {
            for err in [
                use_update(&shop.place, &shop.world.sources, &mut || {}).unwrap_err(),
                go_back(&shop.place, &shop.world.sources, &mut || {}).unwrap_err(),
                throw_away(&shop.place).unwrap_err(),
            ] {
                assert_eq!(err.kind, ErrorKind::Damaged, "{what}: {err}");
                assert!(err.message.contains("Nothing was deleted"), "{what}: {err}");
            }
            // A fetch that brings nothing, and one that fails after building its copy.
            shop.world.offline = true;
            let offline = shop.world.only_fetch(&shop.place).unwrap_err();
            shop.world.offline = false;
            let mut crowded = World::new();
            crowd(&mut crowded);
            let too_much = crowded.only_fetch(&shop.place).unwrap_err();
            assert!(too_much.message.contains("far too often"), "{too_much}");
            for err in [offline, too_much] {
                assert!(err.message.contains("No copy was deleted"), "{what}: {err}");
                assert!(!err.message.contains("is gone"), "{what}: {err}");
            }
            assert_eq!(fs::read_to_string(&file).unwrap(), spoiled, "{what}");
            assert_eq!(folders(&shop.place).len(), 3, "{what}");
        }
        fs::write(&file, &text).unwrap();
        assert_eq!(folders(&shop.place), all, "{what}");
        shop.answers();
        shop.back();

        // With the name still wrong, a fetch that finishes and a removal both clear up.
        for remove in [false, true] {
            let mut shop = Shop::new();
            shop.update('3');
            shop.use_it();
            shop.update('4');
            let file = shop.place.root().join("current.json");
            let text = fs::read_to_string(&file).unwrap();
            fs::write(&file, spoil(&text)).unwrap();
            if remove {
                remove_engine_data(&shop.place).unwrap();
                for folder in folders(&shop.place) {
                    let manifest = fs::read_to_string(folder.join("manifest.json")).unwrap();
                    assert!(manifest.contains("\"engine_data\":false"), "{what}");
                }
            } else {
                shop.world.only_fetch(&shop.place).unwrap();
                shop.place.check_names().unwrap();
                shop.in_use();
                assert!(folders(&shop.place).len() <= 3, "{what}");
            }
        }
    }
}

/// Puts more into the docs than a copy may hold, which shows only once the copy is built.
fn crowd(world: &mut World) {
    let many: String = (0..30)
        .map(|_| "  - name: Crowd.new\n    summary: ''\n    tags: []\n")
        .collect();
    let many = format!("name: Crowd\ntype: class\ninherits: []\nconstructors:\n{many}");
    world.put("docs", &format!("{ENGINE}/classes/Crowd.yaml"), &many);
    world.move_to('5', "2026-02-05T00:00:00Z");
}

/// What a fetch leaves that was stopped after it wrote its whole copy, and before that got its name:
/// once with each of the files that say so.
fn stop_a_fetch_at_the_end(place: &Place, mark: &str) {
    let made = Shop::new();
    let from = made.folder(&made.in_use());
    let change = place.change().unwrap();
    let building = change.build().unwrap();
    copy_files(&from, building.folder());
    fs::rename(
        building.folder().join("download"),
        building.folder().join(mark),
    )
    .unwrap();
    // A program that is stopped deletes nothing any more.
    std::mem::forget(building);
}

fn copy_files(from: &Path, to: &Path) {
    for file in fs::read_dir(from).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), to.join(file.file_name())).unwrap();
    }
}

/// A first fetch that was stopped is no damage: there is just no copy yet. And however often one is
/// stopped, what it left is gone with the next command.
#[test]
fn a_fetch_that_was_stopped_leaves_no_copy_that_counts() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::at(dir.path().join("knowledge")).unwrap();
    let sources = World::new().sources;
    for mark in ["download", "current.json", "download"] {
        stop_a_fetch_at_the_end(&place, mark);
        assert_eq!(folders(&place).len(), 1);
        place.check_names().unwrap();
        assert_eq!(place.open().unwrap_err().kind, ErrorKind::NoSnapshot);
    }
    for command in [
        |place: &Place, _: &Sources| throw_away(place).map(|_| ()),
        |place: &Place, sources: &Sources| use_update(place, sources, &mut || {}).map(|_| ()),
        |place: &Place, sources: &Sources| go_back(place, sources, &mut || {}).map(|_| ()),
    ] {
        stop_a_fetch_at_the_end(&place, "current.json");
        let err = command(&place, &sources).unwrap_err();
        assert_eq!(err.kind, ErrorKind::NoSnapshot, "{err}");
        assert_eq!(folders(&place).len(), 0);
    }
    stop_a_fetch_at_the_end(&place, "current.json");
    assert_eq!(remove_engine_data(&place).unwrap(), Removed::NoSnapshot);
    assert_eq!(folders(&place).len(), 0);
    stop_a_fetch_at_the_end(&place, "current.json");
    World::new().only_fetch(&place).unwrap();
    assert_eq!(folders(&place).len(), 1);

    // Nor do they pile up beside copies that nobody can tell apart, which all stay.
    let mut shop = Shop::new();
    shop.update('3');
    shop.use_it();
    shop.update('4');
    fs::write(shop.place.root().join("current.json"), "{").unwrap();
    for mark in ["download", "current.json", "download"] {
        stop_a_fetch_at_the_end(&shop.place, mark);
        assert_eq!(folders(&shop.place).len(), 4);
    }
    throw_away(&shop.place).unwrap_err();
    assert_eq!(folders(&shop.place).len(), 3);
}

/// The mark of a folder that isn't finished is there from the first moment, and gone once the copy
/// has its name. Stopped in between, the copy is finished all the same.
#[test]
fn a_copy_is_marked_as_unfinished_until_it_has_its_name() {
    let mut shop = Shop::new();
    shop.update('3');
    let world = World::new();
    let named = folders(&shop.place);
    let mut steps = 0;
    let mut look = |_: &str| {
        steps += 1;
        let new: Vec<PathBuf> = folders(&shop.place)
            .into_iter()
            .filter(|folder| !named.contains(folder))
            .collect();
        assert_eq!(new.len(), 1);
        assert!(new[0].join("download").exists());
    };
    betterstudio_knowledge::fetch::fetch(&shop.place, &world.sources, &world, &mut look).unwrap();
    assert!(steps > 2);
    let marked = |shop: &Shop| {
        let folders = folders(&shop.place).into_iter();
        folders.filter(|of| of.join("download").exists()).count()
    };
    assert_eq!(marked(&shop), 0);

    let in_use = shop.in_use();
    fs::write(shop.folder(&in_use).join("download"), "").unwrap();
    shop.update('4');
    assert_eq!((marked(&shop), shop.in_use()), (0, in_use));
}

/// A copy never has both a name and a mark that says it was never finished. Otherwise a stop between
/// the two and then a damaged `current.json` would cost a good copy.
#[test]
fn a_copy_gets_its_name_and_loses_its_mark_in_one_step() {
    let mut shop = Shop::new();
    shop.update('3');
    let first = shop.in_use();
    let made = Shop::new();
    let from = made.folder(&made.in_use());
    for aside in [false, true] {
        let change = shop.place.change().unwrap();
        let building = change.build().unwrap();
        copy_files(&from, building.folder());
        // A mark that can't be taken away, as when another program holds it.
        let mark = building.folder().join("download");
        fs::remove_file(&mark).unwrap();
        fs::create_dir(&mark).unwrap();
        let folder = building.folder().to_path_buf();
        let done = if aside {
            change.put_aside(building, Spare::Waiting)
        } else {
            change.put_in_use(building)
        };
        let names = fs::read_to_string(shop.place.root().join("current.json")).unwrap();
        let id = folder.file_name().unwrap().to_str().unwrap();
        let id = id.strip_prefix("snapshot-").unwrap();
        assert!(
            done.is_err() && !names.contains(id),
            "it has a name and a mark"
        );
        assert_eq!(shop.in_use(), first);
        fs::remove_dir(&mark).unwrap();
    }
    shop.use_it();
    // Naming a copy that is finished already never marks it either: the new `current.json` is
    // made in a folder of its own.
    for folder in folders(&shop.place) {
        for mark in ["download", "current.json"] {
            assert!(!folder.join(mark).exists(), "{mark}");
        }
    }
}

/// A fetch by an older BetterStudio deletes the two copies it doesn't know, and only at its end
/// changes their names. Stopped before that, it leaves a whole copy that is neither of them.
#[test]
fn a_stopped_fetch_of_an_older_betterstudio_is_no_damage() {
    let mut shop = Shop::new();
    shop.update('3');
    shop.use_it();
    shop.update('4');
    let before = shop.answers();
    let in_use = shop.folder(&shop.in_use());
    for folder in folders(&shop.place) {
        if folder != in_use {
            fs::remove_dir_all(folder).unwrap();
        }
    }
    let new = "snapshot-00000000-0000-4000-8000-000000000001";
    let new = shop.place.root().join(new);
    fs::create_dir(&new).unwrap();
    let made = Shop::new();
    copy_files(&made.folder(&made.in_use()), &new);
    shop.place.check_names().unwrap();
    let err = throw_away(&shop.place).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NoOther, "{err}");
    assert_eq!(folders(&shop.place), [in_use]);
    assert_eq!(shop.answers(), before);
}

/// A fetch beside a wrong name is stopped right after its switch, or can't delete a copy that is
/// open on Windows. The wrong name is gone by then, so the next command clears up.
#[test]
fn a_finished_fetch_leaves_no_name_that_leads_nowhere() {
    for which in ["before", "waiting"] {
        let mut shop = Shop::new();
        shop.update('3');
        shop.use_it();
        shop.update('4');
        let mut lost = PathBuf::new();
        write_current(&shop.place, |current| {
            let id = current[which]["snapshot"].as_str().unwrap();
            lost = shop.place.root().join(format!("snapshot-{id}"));
            let other = "00000000-0000-4000-8000-000000000001";
            current[which]["snapshot"] = json!(other);
        });
        let kept = tempfile::tempdir().unwrap();
        copy_files(&lost, kept.path());
        shop.place.check_names().unwrap_err();
        shop.world.move_to('5', "2026-02-05T00:00:00Z");
        let waits = shop.world.only_fetch(&shop.place).unwrap().manifest;
        assert!(!lost.exists(), "{which}");
        fs::create_dir(&lost).unwrap();
        copy_files(kept.path(), &lost);
        shop.place.check_names().unwrap();
        assert_eq!(shop.use_it().now, waits, "{which}");
        assert_eq!(folders(&shop.place).len(), 2, "{which}");
    }
}

/// Going back gives up the copy in use only for a newer one that can be used.
#[test]
fn a_waiting_copy_that_cannot_be_used_costs_nobody_the_one_in_use() {
    let mut shop = Shop::new();
    shop.update('3');
    shop.use_it();
    let in_use = shop.in_use();
    let waits = shop.update('4');
    fs::write(shop.folder(&waits).join("NOTICES.txt"), "changed").unwrap();
    assert_eq!(shop.back().left, Left::WaitsInstead);
    assert_eq!(shop.spare(Spare::Waiting).as_ref(), Some(&in_use));
    assert_eq!(folders(&shop.place).len(), 2);
    assert_eq!(shop.use_it().now, in_use);
}

/// A fetch deletes an update that waited, also when it brings nothing new or fails after that.
#[test]
fn a_fetch_says_that_the_update_that_waited_is_gone() {
    let mut shop = Shop::new();
    shop.update('3');
    // What is in use, again.
    let same = World::new().only_fetch(&shop.place).unwrap();
    assert_eq!((same.now, same.waiting_deleted), (Now::Same, true));
    assert_eq!(shop.spare(Spare::Waiting), None);
    let again = World::new().only_fetch(&shop.place).unwrap();
    assert!(!again.waiting_deleted);

    shop.update('4');
    crowd(&mut shop.world);
    let err = shop.world.only_fetch(&shop.place).unwrap_err();
    assert!(err.message.contains("far too often"), "{err}");
    assert!(err.message.contains("update that waited is gone"), "{err}");
    assert!(!err.message.contains("Nothing was changed"), "{err}");
}

/// Then using the update already says so.
#[test]
fn an_update_says_when_nobody_can_go_back_from_it() {
    let mut shop = Shop::new();
    let first = shop.folder(&shop.in_use()).join("manifest.json");
    let text = fs::read_to_string(&first).unwrap();
    fs::write(&first, text.replace("\"revision\":1,", "\"revision\":0,")).unwrap();
    shop.update('3');
    let used = shop.use_it();
    let why = used.no_way_back.unwrap();
    assert!(why.contains("another version of BetterStudio"), "{why}");
    assert_eq!(used.left, Left::IsBefore);
}

/// Without a copy that answers there is nothing to compare with, so the new one is used at once.
/// The way back to an earlier one stays, whether or not anything was fetched.
#[test]
fn a_damaged_copy_in_use_costs_nobody_the_earlier_one() {
    let damage = |shop: &Shop, of: &Manifest| {
        fs::write(shop.folder(of).join("NOTICES.txt"), "changed").unwrap();
    };
    let mut shop = Shop::new();
    let first = shop.in_use();
    let second = shop.update('3');
    shop.use_it();
    damage(&shop, &second);
    let fetched = shop.world.only_fetch(&shop.place).unwrap();
    assert_eq!((fetched.now, fetched.old_one_deleted), (Now::InUse, true));
    assert_eq!(shop.spare(Spare::Before).as_ref(), Some(&first));

    let third = shop.update('4');
    damage(&shop, &second);
    assert_eq!(shop.use_it().left, Left::WasDamaged);
    assert_eq!(shop.spare(Spare::Before).as_ref(), Some(&first));
    damage(&shop, &third);
    let back = shop.back();
    assert_eq!((back.now, back.left), (first, Left::WasDamaged));
    assert_eq!(folders(&shop.place).len(), 1);
}

/// Check 9.
#[test]
fn engine_data_goes_from_every_copy_and_going_back_cannot_return_it() {
    let secrets = [
        "PlanString",
        "WorkshopSecurity",
        "ForemanOnly",
        "AssemblyResult",
        "Gizmo",
    ];
    let traces = |shop: &Shop| -> Vec<&str> {
        let mut found = BTreeSet::new();
        for folder in folders(&shop.place) {
            for file in fs::read_dir(folder).unwrap() {
                let bytes = fs::read(file.unwrap().path()).unwrap();
                let text = String::from_utf8_lossy(&bytes);
                found.extend(secrets.iter().filter(|secret| text.contains(**secret)));
            }
        }
        found.into_iter().copied().collect()
    };
    let mut shop = Shop::new();
    let first = shop.in_use();
    shop.update('3');
    shop.use_it();
    shop.update('4');
    assert_eq!(folders(&shop.place).len(), 3);
    assert_eq!(traces(&shop).len(), secrets.len());

    assert!(matches!(
        remove_engine_data(&shop.place).unwrap(),
        Removed::Done(_)
    ));
    assert_eq!(traces(&shop), [""; 0]);
    assert_eq!(folders(&shop.place).len(), 2, "the one that waited is gone");
    assert!(matches!(
        remove_engine_data(&shop.place).unwrap(),
        Removed::AlreadyGone(_)
    ));
    // One that was cut off before it reached the earlier copy.
    let (mut cut_off, mut world) = (Shop::new(), World::new());
    cut_off.update('3');
    cut_off.use_it();
    std::mem::swap(&mut world, &mut cut_off.world);
    let change = cut_off.place.change().unwrap();
    change.refuse_engine_data(true).unwrap();
    drop(change);
    assert_eq!(
        world.only_fetch(&cut_off.place).unwrap().now,
        Now::OtherEngineData
    );
    assert!(!cut_off.in_use().engine_data && !traces(&cut_off).is_empty());
    assert!(matches!(
        remove_engine_data(&cut_off.place).unwrap(),
        Removed::Done(_)
    ));
    assert_eq!(traces(&cut_off), [""; 0]);
    let back = shop.back();
    assert!(!back.now.engine_data);
    assert_eq!(
        back.now.sources, first.sources,
        "it is still the earlier one"
    );
    assert_eq!(traces(&shop), [""; 0]);
    let widget = shop.reader.look_up(
        &shop.place,
        &Query {
            names: vec!["Widget:Assemble".into()],
            ..Query::default()
        },
    );
    let widget = widget.unwrap();
    assert_eq!(widget.answers[0].status, Status::Found);
    assert!(!widget.snapshot.missing.is_empty());

    // An update that is fetched now has none either. Bringing it back is one person's choice, and
    // no update.
    shop.update('5');
    assert_eq!(traces(&shop), [""; 0]);
    shop.use_it();
    allow_engine_data(&shop.place).unwrap();
    assert_eq!(
        shop.world.only_fetch(&shop.place).unwrap().now,
        Now::OtherEngineData
    );
    assert!(shop.in_use().engine_data);
}

/// The command is cut off after it forbade the engine data and before it took it out.
#[test]
fn a_removal_that_was_cut_off_lets_nothing_with_engine_data_come_in_use() {
    let mut shop = Shop::new();
    shop.update('3');
    shop.use_it();
    shop.update('4');
    shop.place
        .change()
        .unwrap()
        .refuse_engine_data(true)
        .unwrap();
    for use_it in [use_update, go_back] {
        let err = use_it(&shop.place, &shop.world.sources, &mut || {}).unwrap_err();
        assert!(err.message.contains("remove-engine-data` again"), "{err}");
    }
    remove_engine_data(&shop.place).unwrap();
    assert!(!shop.back().now.engine_data);
    // A damaged earlier copy could still have a trace of it, so it goes too.
    let mut shop = Shop::new();
    let first = shop.in_use();
    shop.update('3');
    shop.use_it();
    fs::write(shop.folder(&first).join("NOTICES.txt"), "changed").unwrap();
    remove_engine_data(&shop.place).unwrap();
    assert_eq!(folders(&shop.place).len(), 1);
}

/// What a program that stopped, or an older BetterStudio, can leave behind. The copy in use always
/// answers, and the next command clears up.
#[test]
fn whatever_is_left_behind_the_copy_in_use_still_answers() {
    type Leave = fn(&Shop);
    let cases: [(&str, Leave); 6] = [
        (
            "half a `current.json` that was never put in place",
            |shop| {
                let folder = shop.folder(&shop.in_use());
                fs::write(folder.join("current.json"), "{\"snap").unwrap();
            },
        ),
        ("a copy that nothing names", |shop| {
            let id = "snapshot-00000000-0000-4000-8000-000000000001";
            fs::create_dir(shop.place.root().join(id)).unwrap();
            fs::write(shop.place.root().join(id).join("download"), "half").unwrap();
        }),
        ("names of copies that are gone", |shop| {
            for which in [Spare::Waiting, Spare::Before] {
                fs::remove_dir_all(shop.folder(&shop.spare(which).unwrap())).unwrap();
            }
        }),
        ("an older BetterStudio's `current.json`", |shop| {
            write_current(&shop.place, |current| {
                *current = json!({"snapshot": current["snapshot"]});
            });
        }),
        ("names that aren't any", |shop| {
            write_current(&shop.place, |current| {
                current["before"] = json!({"snapshot": "../..", "manifest_sha256": 7});
                current["waiting"] = json!({"snapshot": "../..", "manifest_sha256": "x"});
            });
        }),
        ("something from a newer BetterStudio", |shop| {
            write_current(&shop.place, |current| {
                current["before"] = json!(["another shape"]);
                current["more"] = json!(1);
            });
        }),
    ];
    for (what, leave) in cases {
        let mut shop = Shop::new();
        shop.update('3');
        shop.use_it();
        shop.update('4');
        let mut before = shop.answers();
        leave(&shop);
        let mut after = shop.answers();
        if what.starts_with("an older BetterStudio") {
            // It doesn't write down that the copy passed the comparison.
            for answer in before.iter_mut().chain(&mut after) {
                *answer = without_its_label(answer);
            }
        }
        assert_eq!(after, before, "{what}");
        // Neither command may do harm, whether or not there is still such a copy.
        for command in [throw_away(&shop.place).map(|_| ()), {
            let back = go_back(&shop.place, &shop.world.sources, &mut || {});
            back.map(|_| ())
        }] {
            if let Err(err) = command {
                let known = [ErrorKind::NoOther, ErrorKind::Damaged];
                assert!(known.contains(&err.kind), "{what}: {err}");
            }
        }
        shop.answers();
        let waits = shop.update('5');
        assert_eq!(shop.use_it().now, waits, "{what}");
        assert_eq!(folders(&shop.place).len(), 2, "{what}");
        for folder in folders(&shop.place) {
            assert!(!folder.join("current.json").exists(), "{what}");
        }
    }
}

/// An older BetterStudio refuses a knowledge folder with a file in it that it doesn't know, and
/// reads the name of the copy in use from `current.json`.
#[test]
fn an_older_betterstudio_finds_only_what_it_knows() {
    let mut shop = Shop::new();
    shop.update('3');
    shop.use_it();
    let waits = shop.update('4');
    let mut others: Vec<String> = fs::read_dir(shop.place.root())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| !name.starts_with("snapshot-"))
        .collect();
    others.sort();
    let known = [
        ".gitignore",
        "BetterStudio knowledge.txt",
        "current.json",
        "fetch.lock",
    ];
    assert_eq!(others, known);
    for folder in folders(&shop.place) {
        let files = fs::read_dir(folder).unwrap();
        let files: BTreeSet<_> = files.map(|file| file.unwrap().file_name()).collect();
        assert_eq!(files.len(), 3, "{files:?}");
    }
    let current = fs::read_to_string(shop.place.root().join("current.json")).unwrap();
    let current: serde_json::Value = serde_json::from_str(&current).unwrap();
    let folder = format!("snapshot-{}", current["snapshot"].as_str().unwrap());
    assert!(shop.folder(&shop.in_use()).ends_with(folder));
    // What a fetch makes says nothing about a check that only this computer can do.
    let manifest = fs::read_to_string(shop.folder(&waits).join("manifest.json")).unwrap();
    assert!(!manifest.contains("passed"), "{manifest}");
}

#[test]
fn only_one_command_at_a_time_changes_the_copies() {
    let mut shop = Shop::new();
    shop.update('3');
    let turn = shop.place.change().unwrap();
    for err in [
        use_update(&shop.place, &shop.world.sources, &mut || {}).unwrap_err(),
        go_back(&shop.place, &shop.world.sources, &mut || {}).unwrap_err(),
        throw_away(&shop.place).unwrap_err(),
        shop.world.only_fetch(&shop.place).unwrap_err(),
    ] {
        assert_eq!(err.kind, ErrorKind::Busy, "{err}");
    }
    drop(turn);
    shop.use_it();
}

/// Readers that ask all the time while copies are switched, one with its own open copy and some
/// with a daemon's reader. Every answer is all from one copy.
#[test]
fn no_answer_mixes_two_copies() {
    let mut shop = Shop::new();
    let one = shop.in_use().content_id;
    let two = shop.update('3').content_id;
    let long_open = shop.reader.open(&shop.place).unwrap();
    let done = AtomicBool::new(false);
    let answered = std::thread::scope(|scope| {
        let readers: Vec<_> = (0..3)
            .map(|_| {
                scope.spawn(|| {
                    let mut seen = BTreeSet::new();
                    let question = Question {
                        question: "On which day does the spindle turn?".into(),
                        ..Question::default()
                    };
                    while !done.load(Ordering::Relaxed) || seen.is_empty() {
                        let found = shop.reader.search(&shop.place, &question).unwrap();
                        let new = found.passages.iter().any(|one| one.title.contains("Day 3"));
                        let expected = if new { &two } else { &one };
                        assert_eq!(&found.snapshot.content_id, expected);
                        seen.insert(new);
                    }
                    seen
                })
            })
            .collect();
        for _ in 0..20 {
            // Comparing the answers each time would take most of the test.
            shop.use_whatever_it_is();
            shop.back();
        }
        done.store(true, Ordering::Relaxed);
        let all = readers.into_iter().map(|reader| reader.join().unwrap());
        all.reduce(|a, b| &a | &b).unwrap()
    });
    assert_eq!(answered.len(), 2, "both copies answered");
    let query = Query {
        names: vec!["Widget".into()],
        ..Query::default()
    };
    assert_eq!(long_open.look_up(&query).unwrap().snapshot.content_id, one);
}

/// `more` and `read_on` go on in the copy that the answer was from, or say that it is gone.
#[test]
fn the_rest_of_an_answer_never_comes_from_another_copy() {
    let mut shop = Shop::new();
    let crowd: String = (0..1_500)
        .map(|n| format!("  - name: Crowd.Member{n}\n    summary: ''\n    tags: []\n"))
        .collect();
    let crowd = format!("name: Crowd\ntype: class\ninherits: []\nproperties:\n{crowd}");
    let long = "The spindle turns and turns. ".repeat(4_000);
    let world = &mut shop.world;
    world.put("docs", &format!("{ENGINE}/classes/Crowd.yaml"), &crowd);
    world.put(
        "docs",
        "content/en-us/long.md",
        &format!("# Long\n\n{long}"),
    );
    shop.update('3');
    shop.use_it();

    let (place, reader) = (shop.place.clone(), Reader::default());
    let ask = |query: &Query| reader.look_up(&place, query);
    let first = ask(&Query {
        names: vec!["Crowd".into()],
        ..Query::default()
    });
    let more = first.unwrap().answers.remove(0).more.remove(0);
    let rest = Query {
        names: vec!["Crowd".into()],
        read: Some(more.read),
        from: Some(more.from),
        snapshot: Some(more.snapshot),
    };
    let read = |query: &PageQuery| reader.read_page(&place, query);
    let page = read(&PageQuery {
        page: "docs:content/en-us/long.md".into(),
        ..PageQuery::default()
    });
    let on = page.unwrap().read_on.unwrap();
    let on = PageQuery {
        page: on.page,
        from: Some(on.from),
        snapshot: Some(on.snapshot),
    };
    let question = |snapshot| {
        let question = Question {
            question: "What turns the spindle?".into(),
            from: Some(1),
            snapshot,
        };
        reader.search(&place, &question)
    };
    let id = shop.in_use().content_id;
    let script = "Crowd.new()\n";
    let check = |snapshot| reader.check(&place, script, KnownKind::default(), 0, snapshot);
    assert!(ask(&rest).is_ok() && read(&on).is_ok());
    assert!(question(Some(id.clone())).is_ok() && check(Some(&id)).is_ok());

    shop.update('4');
    shop.use_it();
    for refused in [
        ask(&rest).unwrap_err(),
        read(&on).unwrap_err(),
        question(Some(id.clone())).unwrap_err(),
        check(Some(&id)).unwrap_err(),
        // A few letters could fit any copy.
        check(Some("")).unwrap_err(),
    ] {
        let Refused::Query(why) = refused else {
            panic!("{refused:?}");
        };
        assert!(why.contains("ask again from the start"), "{why}");
    }
    // One from before there was such a field is answered as it was, and names its snapshot.
    let old = Query {
        snapshot: None,
        ..rest.clone()
    };
    assert_ne!(ask(&old).unwrap().snapshot.content_id, id);
    // After going back, the rest is there again.
    shop.back();
    assert!(ask(&rest).is_ok() && read(&on).is_ok());
}
