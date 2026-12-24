//! Fetching, replacing and trimming a snapshot, with made-up sources and no network (roadmap 2D,
//! checks 1, 2 and 4, and what must be handled around them).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use betterstudio_knowledge::error::ErrorKind;
use betterstudio_knowledge::fetch::{Removed, allow_engine_data, remove_engine_data};
use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::store::{DATABASE, EngineData, Snapshot};
use betterstudio_knowledge::testing::{PAGE, SKILL, World};
use tempfile::TempDir;

const WIDGET_ID: &str = "docs:content/en-us/reference/engine/classes/Widget.yaml";
const PAGE_ID: &str = "docs:content/en-us/whirring.md";
const SKILL_ID: &str = "skills:skills/care/SKILL.md";

fn place() -> (TempDir, Place) {
    let dir = tempfile::tempdir().unwrap();
    let place = Place::at(dir.path().join("knowledge")).unwrap();
    (dir, place)
}

/// The snapshot folders on disk.
fn folders(place: &Place) -> Vec<PathBuf> {
    fs::read_dir(place.root())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect()
}

fn fields(snapshot: &Snapshot, symbol: &str) -> serde_json::Value {
    match snapshot.engine_data(symbol).unwrap() {
        Some(EngineData::Fields(fields)) => fields.into(),
        other => panic!("{symbol}: {other:?}"),
    }
}

#[test]
fn a_fetch_takes_only_what_is_accepted_and_says_where_each_record_is_from() {
    let (_dir, place) = place();
    let world = World::new();
    let manifest = world.fetch(&place).unwrap().manifest;
    assert_eq!(manifest.studio_build, "0.1.2.3");
    assert_eq!(
        manifest
            .sources
            .iter()
            .map(|s| s.records)
            .collect::<Vec<_>>(),
        [3, 1],
        "not the skipped folder, the picture, the tests or the other folder"
    );
    let snapshot = place.open().unwrap();
    snapshot.verify().unwrap();

    let page = snapshot.record(PAGE_ID).unwrap().unwrap();
    assert_eq!(
        (&*page.kind, &*page.words, &*page.title),
        ("page", "roblox", "Whirring")
    );
    assert!(page.text.starts_with("\nWidgets whir"));
    let link = format!(
        "https://github.com/Example/docs/blob/{}/content/en-us/whirring.md",
        "1".repeat(40)
    );
    assert_eq!(page.link, link);
    assert_eq!(page.source.commit, "1".repeat(40));
    assert!(
        page.source.fetched_at.starts_with("20"),
        "{}",
        page.source.fetched_at
    );
    assert_eq!(
        page.credits,
        [
            (
                "text".to_string(),
                "CC BY 4.0".to_string(),
                format!(
                    "Based on \"Whirring\" ({link}) by Roblox Corporation, CC BY 4.0 \
                     (https://creativecommons.org/licenses/by/4.0/). Changed by BetterStudio. Not \
                     endorsed by Roblox."
                )
            ),
            (
                "code samples".into(),
                "MIT".into(),
                format!(
                    "From \"Whirring\" ({link}). Copyright (c) 2026 Example. MIT License, full \
                     text in NOTICES.txt."
                )
            ),
        ]
    );

    let widget = snapshot.record(WIDGET_ID).unwrap().unwrap();
    let covers: Vec<&str> = widget
        .credits
        .iter()
        .map(|(covers, ..)| &**covers)
        .collect();
    assert_eq!(covers, ["code samples", "names and text", "engine data"]);
    assert_eq!(
        snapshot
            .record("docs:content/en-us/private/secret.md")
            .unwrap(),
        None
    );

    let notices = fs::read_to_string(folders(&place)[0].join("NOTICES.txt")).unwrap();
    assert!(notices.contains("Made-up license A"));
    assert!(notices.contains("Copyright (c) 2026 Somebody"));
}

#[test]
fn engine_data_is_kept_as_written_and_apart_from_the_text() {
    let (_dir, place) = place();
    World::new().fetch(&place).unwrap();
    let snapshot = place.open().unwrap();
    assert_eq!(
        fields(&snapshot, &format!("{WIDGET_ID}#Widget:Assemble")),
        serde_json::json!({
            "parameters": [
                {"name": "spindle", "type": "Spindle", "default": null},
                {"name": "turns", "type": "int", "default": "12"}
            ],
            "returns": [{"type": "AssemblyResult"}],
            "tags": ["Deprecated"],
            "security": "None"
        }),
        "every field but the written text, which is row 3a"
    );
    // A property that looks open to read but whose capability closes it: both are there.
    let blueprint = fields(&snapshot, &format!("{WIDGET_ID}#Widget.Blueprint"));
    assert_eq!(blueprint["security"]["read"], "None");
    assert_eq!(blueprint["capabilities"][0], "ForemanOnly");
    // A property and an event with one name are two entries.
    assert_eq!(
        fields(&snapshot, &format!("{WIDGET_ID}#Widget.Speed"))["type"],
        "float"
    );
    let event = fields(&snapshot, &format!("{WIDGET_ID}#Widget.Speed~2"));
    assert!(event.get("type").is_none(), "{event}");
    assert_eq!(fields(&snapshot, WIDGET_ID)["inherits"][0], "Gizmo");
    assert_eq!(snapshot.engine_data("docs:nothing").unwrap(), None);
}

#[test]
fn a_community_page_is_marked_and_loses_what_cites_a_refused_source() {
    let (_dir, place) = place();
    World::new().fetch(&place).unwrap();
    let skill = place.open().unwrap().record(SKILL_ID).unwrap().unwrap();
    assert_eq!(skill.words, "community");
    assert_eq!(
        skill.leads,
        [
            "https://devforum.roblox.com/t/made-up/1",
            "https://devforum.roblox.com/t/made-up/2"
        ]
    );
    assert!(SKILL.contains("butter") && !skill.text.contains("butter"));
    assert!(
        !skill.text.contains("nobody here has tested"),
        "the rest of that passage"
    );
    assert!(skill.text.contains("Oil the spindle") && skill.text.contains("Never lend"));
    assert_eq!(skill.credits.len(), 1);
}

#[test]
fn a_community_page_that_repeats_the_docs_also_credits_them() {
    let (_dir, place) = place();
    let mut world = World::new();
    world.put("skills", "skills/copy/SKILL.md", PAGE);
    let long = PAGE.lines().filter(|line| line.len() >= 40).count();
    assert!(long < 3, "the made-up page alone is under the threshold");
    let more = "A third long line that both of these made-up pages share, word for word.\n";
    world.put(
        "docs",
        "content/en-us/whirring.md",
        &format!("{PAGE}{more}"),
    );
    world.put("skills", "skills/copy/SKILL.md", &format!("{PAGE}{more}"));
    world.publish();
    world.fetch(&place).unwrap();
    let copy = place
        .open()
        .unwrap()
        .record("skills:skills/copy/SKILL.md")
        .unwrap()
        .unwrap();
    assert_eq!(copy.credits.len(), 2);
    assert!(
        copy.credits
            .iter()
            .any(|(_, _, line)| line.contains("2023 Roblox Corporation"))
    );
}

#[test]
fn two_computers_get_the_same_snapshot_and_a_different_commit_shows() {
    let ((_a, one), (_b, two)) = (place(), place());
    let mut world = World::new();
    let first = world.fetch(&one).unwrap().manifest;
    let second = world.fetch(&two).unwrap().manifest;
    assert_eq!(first.content_id, second.content_id);
    world.put(
        "docs",
        "content/en-us/whirring.md",
        "---\ntitle: Whirring\n---\nNew.\n",
    );
    world.publish();
    assert_ne!(
        world.fetch(&two).unwrap().manifest.content_id,
        first.content_id
    );
}

/// Everything that must stop a fetch, and that each leaves the snapshot in use as it was.
#[test]
fn a_fetch_that_must_stop_changes_nothing() {
    let (_dir, place) = place();
    let good = World::new().fetch(&place).unwrap().manifest;
    type Break = fn(&mut World);
    let cases: [(&str, ErrorKind, &str, Break); 12] = [
        (
            "the license changed today",
            ErrorKind::TermsChanged,
            "as it is today",
            |w| {
                let url = w.sources.repositories[1].current_url("LICENSE");
                w.answers.insert(url, b"No longer free.\n".to_vec());
            },
        ),
        (
            "the license differs at the commit",
            ErrorKind::TermsChanged,
            "pinned commit",
            |w| {
                let url = w.sources.repositories[0].current_url("LICENSE");
                let today = w.answers[&url].clone();
                w.put("docs", "LICENSE", "Another license.\n");
                w.publish();
                w.answers.insert(url, today);
            },
        ),
        (
            "a sentence changed today",
            ErrorKind::TermsChanged,
            "sentence",
            |w| {
                let url = w.sources.repositories[0].current_url("README.md");
                w.answers
                    .insert(url, b"The text is free for some to use.\n".to_vec());
            },
        ),
        (
            "the license is gone",
            ErrorKind::TermsChanged,
            "ask Rik or Tay",
            |w| {
                let url = w.sources.repositories[0].current_url("LICENSE");
                w.answers.remove(&url);
            },
        ),
        (
            "a page has its own license",
            ErrorKind::TermsChanged,
            "own license",
            |w| {
                w.put(
                    "docs",
                    "content/en-us/new.md",
                    "This page is licensed\nunder other terms.\n",
                );
                w.publish();
            },
        ),
        (
            "the download changed",
            ErrorKind::Download,
            "isn't what",
            |w| {
                w.put("docs", "content/en-us/whirring.md", "Something else.\n");
                w.publish_without_pinning();
            },
        ),
        (
            "the download was cut short",
            ErrorKind::Download,
            "cut short",
            |w| {
                let url = w.sources.repositories[1].archive_url();
                let half = w.answers[&url].len() / 2;
                w.answers.get_mut(&url).unwrap().truncate(half);
            },
        ),
        (
            "the pinned commit is gone",
            ErrorKind::TermsChanged,
            "the pinned commit 1111",
            |w| {
                let url = w.sources.repositories[0].archive_url();
                w.answers.remove(&url);
            },
        ),
        (
            "the internet is off",
            ErrorKind::Download,
            "internet",
            |w| w.offline = true,
        ),
        (
            "a reference file in a new shape",
            ErrorKind::Unreadable,
            "Widget.yaml",
            |w| {
                w.put(
                    "docs",
                    "content/en-us/reference/engine/classes/Widget.yaml",
                    "type: class\n",
                );
                w.publish();
            },
        ),
        (
            "a file that isn't text",
            ErrorKind::Unreadable,
            "no Studio build",
            |w| {
                w.put(
                    "docs",
                    "content/en-us/reference/engine/STUDIO_VERSION",
                    "soon\n",
                );
                w.publish();
            },
        ),
        (
            "no Studio build at all",
            ErrorKind::Unreadable,
            "STUDIO_VERSION",
            |w| {
                w.sources.repositories[0]
                    .skip
                    .push("content/en-us/reference/engine/STUDIO_VERSION".into());
                w.publish();
            },
        ),
    ];
    for (what, kind, says, break_it) in cases {
        let mut world = World::new();
        break_it(&mut world);
        let err = world.fetch(&place).unwrap_err();
        assert_eq!(err.kind, kind, "{what}: {err}");
        assert!(err.message.contains(says), "{what}: {err}");
        let snapshot = place.open().unwrap();
        snapshot.verify().unwrap();
        assert_eq!(snapshot.manifest(), &good, "{what}");
        assert_eq!(
            folders(&place).len(),
            1,
            "{what}: nothing half-made is left"
        );
    }
}

#[test]
fn what_a_cut_off_fetch_left_is_never_used_and_goes_at_the_next_one() {
    let (_dir, place) = place();
    let world = World::new();
    world.fetch(&place).unwrap();
    // As a fetch killed halfway leaves it: a folder nothing names, with half a download.
    let left = place
        .root()
        .join("snapshot-00000000-0000-4000-8000-000000000001");
    fs::create_dir(&left).unwrap();
    fs::write(left.join("download"), "half").unwrap();
    // A file in there that isn't ours stays, whatever it is called.
    let theirs = place
        .root()
        .join("snapshot-00000000-0000-4000-8000-000000000002");
    fs::create_dir(&theirs).unwrap();
    fs::write(theirs.join("my notes.txt"), "mine").unwrap();
    // macOS adds this when somebody opens the folder.
    fs::write(place.root().join(".DS_Store"), "x").unwrap();
    place.open_checked().unwrap();
    world.fetch(&place).unwrap();
    assert!(!left.exists() && theirs.join("my notes.txt").exists());
}

/// Every file under a folder, with its text.
fn everything_in(folder: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(everything_in(&path));
            found.push((path, String::new()));
        } else {
            let text = fs::read_to_string(&path).unwrap();
            found.push((path, text));
        }
    }
    found.sort();
    found
}

#[test]
fn a_folder_with_someone_elses_things_is_refused_untouched() {
    type Fill = fn(&Path);
    let cases: [(&str, Fill); 5] = [
        ("folders named by an id", |dir| {
            let project = dir.join("00000000-0000-4000-8000-000000000001");
            fs::create_dir(&project).unwrap();
            fs::write(project.join("work.txt"), "mine").unwrap();
        }),
        ("a .gitignore", |dir| {
            fs::write(dir.join(".gitignore"), "*.log\n").unwrap()
        }),
        ("a current.json", |dir| {
            fs::write(dir.join("current.json"), "{}").unwrap()
        }),
        ("folders named like ours", |dir| {
            let folder = dir.join("snapshot-00000000-0000-4000-8000-000000000001");
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("manifest.json"), "mine").unwrap();
        }),
        ("a file", |dir| {
            fs::write(dir.join("notes.txt"), "mine").unwrap()
        }),
    ];
    for (what, fill) in cases {
        let (_dir, place) = place();
        fs::create_dir(place.root()).unwrap();
        fill(place.root());
        let before = everything_in(place.root());
        let world = World::new();
        for err in [
            world.fetch(&place).unwrap_err(),
            remove_engine_data(&place).unwrap_err(),
            allow_engine_data(&place).unwrap_err(),
        ] {
            assert_eq!(err.kind, ErrorKind::Place, "{what}: {err}");
        }
        assert!(world.asked.lock().unwrap().is_empty(), "{what}");
        assert_eq!(everything_in(place.root()), before, "{what}");
    }
    // Something added to our own folder later is refused too, and an empty folder is fine.
    let (_dir, place) = place();
    fs::create_dir(place.root()).unwrap();
    World::new().fetch(&place).unwrap();
    fs::write(place.root().join("notes.txt"), "mine").unwrap();
    assert_eq!(
        World::new().fetch(&place).unwrap_err().kind,
        ErrorKind::Place
    );
    place.open_checked().unwrap();
}

#[test]
fn a_second_fetch_at_the_same_time_is_told_to_wait() {
    let (_dir, place) = place();
    let turn = place.change().unwrap();
    let err = World::new().fetch(&place).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Busy);
    assert_eq!(
        remove_engine_data(&place).unwrap_err().kind,
        ErrorKind::Busy
    );
    drop(turn);
    World::new().fetch(&place).unwrap();
}

#[test]
fn lookups_keep_working_while_snapshots_are_replaced() {
    let (_dir, place) = place();
    let world = World::new();
    world.fetch(&place).unwrap();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let readers: Vec<_> = (0..3)
            .map(|_| {
                scope.spawn(|| {
                    let mut read = 0;
                    while !done.load(Ordering::Relaxed) || read == 0 {
                        let snapshot = place.open_checked().unwrap();
                        assert!(snapshot.record(PAGE_ID).unwrap().is_some());
                        read += 1;
                    }
                })
            })
            .collect();
        for _ in 0..15 {
            world.fetch(&place).unwrap();
        }
        done.store(true, Ordering::Relaxed);
        for reader in readers {
            reader.join().unwrap();
        }
    });
}

fn change(folder: &Path, from: &str, to: &str) {
    let path = folder.join("manifest.json");
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains(from));
    fs::write(path, text.replacen(from, to, 1)).unwrap();
}

#[test]
fn no_snapshot_and_a_damaged_one_say_what_to_do() {
    let (_dir, place) = place();
    let err = place.open().unwrap_err();
    assert_eq!(err.kind, ErrorKind::NoSnapshot);
    assert!(err.message.contains("betterstudio knowledge fetch"));

    let world = World::new();
    type Damage = fn(&Place, PathBuf);
    let cases: [(&str, Damage); 10] = [
        ("a changed byte", |_, folder| {
            let path = folder.join(DATABASE);
            let mut bytes = fs::read(&path).unwrap();
            let last = bytes.len() - 10;
            bytes[last] ^= 1;
            fs::write(path, bytes).unwrap();
        }),
        ("half a database", |_, folder| {
            let path = folder.join(DATABASE);
            let bytes = fs::read(&path).unwrap();
            fs::write(path, &bytes[..bytes.len() / 2]).unwrap();
        }),
        ("no database", |_, folder| {
            fs::remove_file(folder.join(DATABASE)).unwrap()
        }),
        ("no manifest", |_, folder| {
            fs::remove_file(folder.join("manifest.json")).unwrap()
        }),
        ("another Studio build", |_, folder| {
            change(&folder, "0.1.2.3", "0.1.2.4")
        }),
        ("another commit", |_, folder| {
            change(&folder, "1111", "1112")
        }),
        ("engine data denied", |_, folder| {
            change(&folder, "\"engine_data\":true", "\"engine_data\":false");
        }),
        ("another format", |_, folder| {
            fs::write(folder.join("manifest.json"), r#"{"format": 99}"#).unwrap();
        }),
        ("no folder", |_, folder| fs::remove_dir_all(folder).unwrap()),
        ("a pointer out of the folder", |place, _| {
            fs::write(
                place.root().join("current.json"),
                r#"{"snapshot": "../.."}"#,
            )
            .unwrap();
        }),
    ];
    for (what, damage) in cases {
        world.fetch(&place).unwrap();
        damage(&place, folders(&place).remove(0));
        let err = place.open().and_then(|s| s.verify()).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Damaged, "{what}: {err}");
        assert!(
            err.message.contains("betterstudio knowledge fetch"),
            "{what}: {err}"
        );
        // And doing it helps.
        world.fetch(&place).unwrap();
        place.open().unwrap().verify().unwrap();
    }
}

/// Check 4.
#[test]
fn removing_engine_data_leaves_everything_else_and_lasts() {
    let (_dir, place) = place();
    let world = World::new();
    let before = world.fetch(&place).unwrap().manifest;
    let open_before = place.open().unwrap();
    let text_of = |snapshot: &Snapshot| snapshot.record(PAGE_ID).unwrap();
    let page = text_of(&open_before);
    drop(open_before);

    let Removed::Done(after) = remove_engine_data(&place).unwrap() else {
        panic!("it was there");
    };
    assert!(before.engine_data && !after.engine_data);
    assert_eq!(
        (after.symbols, &after.sources),
        (before.symbols, &before.sources)
    );
    let snapshot = place.open().unwrap();
    snapshot.verify().unwrap();
    assert_eq!(text_of(&snapshot), page);
    let method = format!("{WIDGET_ID}#Widget:Assemble");
    assert_eq!(
        snapshot.engine_data(&method).unwrap(),
        Some(EngineData::Removed)
    );
    let widget = snapshot.record(WIDGET_ID).unwrap().unwrap();
    assert!(
        widget
            .credits
            .iter()
            .all(|(covers, ..)| covers != "engine data")
    );

    // Not a trace of a type, a parameter name or a security level in any file.
    let kept = folders(&place);
    assert_eq!(kept.len(), 1, "the old snapshot is gone from the disk");
    for file in fs::read_dir(&kept[0]).unwrap() {
        let bytes = fs::read(file.unwrap().path()).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        for secret in [
            "PlanString",
            "WorkshopSecurity",
            "ForemanOnly",
            "AssemblyResult",
            "Gizmo",
        ] {
            assert!(!text.contains(secret), "{secret}");
        }
    }
    drop(snapshot);

    // Again changes nothing, and a later fetch doesn't bring it back until it is asked to.
    assert_eq!(
        remove_engine_data(&place).unwrap(),
        Removed::AlreadyGone(after.clone())
    );
    let fetched = world.fetch(&place).unwrap().manifest;
    assert_eq!(
        fetched.content_id, after.content_id,
        "as if it had never been fetched"
    );
    allow_engine_data(&place).unwrap();
    assert_eq!(
        world.fetch(&place).unwrap().manifest.content_id,
        before.content_id
    );
}

#[test]
fn without_engine_data_no_list_tells_how_many_there_were() {
    let (_dir, place) = place();
    let mut world = World::new();
    let widget = "content/en-us/reference/engine/classes/Widget.yaml";
    // One method's parameters and returned value have no text about them, and another's have
    // empty text, which is how Roblox mostly writes it.
    let text = betterstudio_knowledge::testing::WIDGET
        .replace("        summary: |\n          The spindle to turn.\n", "")
        .replace("        summary: |\n          How often to turn it.\n", "")
        .replace("        summary: |\n          How it went.\n", "");
    world.put("docs", widget, &text);
    world.publish();
    world.fetch(&place).unwrap();
    let lists = |place: &Place, name: &str| {
        let db = folders(place)[0].join(DATABASE);
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY;
        let db = rusqlite::Connection::open_with_flags(db, flags).unwrap();
        db.query_row(
            "SELECT parameter_text || return_text FROM symbol WHERE name = ?1",
            [name],
            |row| row.get::<_, String>(0),
        )
        .unwrap()
    };
    assert_eq!(lists(&place, "Widget:Assemble"), "[null,null][null]");
    assert_eq!(lists(&place, "Widget:Polish"), r#"[""][""]"#);
    remove_engine_data(&place).unwrap();
    assert_eq!(lists(&place, "Widget:Assemble"), "[][]");
    assert_eq!(lists(&place, "Widget:Polish"), "[][]");
    place.open_checked().unwrap();
    let removed = place.open().unwrap().manifest().content_id.clone();
    assert_eq!(world.fetch(&place).unwrap().manifest.content_id, removed);
}

#[test]
fn a_page_that_took_its_facts_from_refused_api_data_is_marked_but_whole() {
    let (_dir, place) = place();
    let mut world = World::new();
    let data = "https://luau-lsp.pages.dev/type-definitions/globalTypes.d.luau";
    let took = format!("# Gone\n\nSources: the docs and `{data}`.\n\n- Widget.Hum is gone.\n");
    let tool = "# Tools\n\nRun `luau-lsp analyze` before you commit.\n";
    world.put("skills", "skills/gone/SKILL.md", &took);
    world.put("skills", "skills/tools/SKILL.md", tool);
    world.publish();
    world.fetch(&place).unwrap();
    let snapshot = place.open().unwrap();
    let record = |id: &str| snapshot.record(id).unwrap().unwrap();
    let gone = record("skills:skills/gone/SKILL.md");
    assert_eq!((gone.leads, gone.text), (vec![data.to_string()], took));
    assert_eq!(record("skills:skills/tools/SKILL.md").leads, [""; 0]);
}

#[test]
fn what_the_computer_adds_to_a_folder_doesnt_stop_a_removal() {
    let (_dir, place) = place();
    World::new().fetch(&place).unwrap();
    for name in [".DS_Store", "Thumbs.db"] {
        fs::write(folders(&place)[0].join(name), "x").unwrap();
    }
    assert!(matches!(
        remove_engine_data(&place).unwrap(),
        Removed::Done(_)
    ));
    assert_eq!(folders(&place).len(), 1);
    // A person's own file stays, and doesn't make it fail either: the data is gone.
    allow_engine_data(&place).unwrap();
    World::new().fetch(&place).unwrap();
    let old = folders(&place).remove(0);
    fs::write(old.join("notes.txt"), "mine").unwrap();
    assert!(matches!(
        remove_engine_data(&place).unwrap(),
        Removed::Done(_)
    ));
    assert_eq!(fs::read_dir(&old).unwrap().count(), 1);
    // It is named, because it could be a copy with the data in it.
    assert_eq!(place.added_by_a_person().unwrap(), [old.join("notes.txt")]);
    // Something odd with a snapshot's name is named too, and stops nothing.
    let odd = place
        .root()
        .join("snapshot-00000000-0000-4000-8000-000000000000");
    fs::write(&odd, "x").unwrap();
    let named = place.added_by_a_person().unwrap();
    assert!(named.contains(&odd) && named.contains(&old.join("notes.txt")));
    fs::remove_file(&odd).unwrap();
    assert!(matches!(
        remove_engine_data(&place).unwrap(),
        Removed::AlreadyGone(_)
    ));
}

#[test]
fn what_an_earlier_version_left_of_the_engine_data_is_removed_again() {
    let (_dir, place) = place();
    World::new().fetch(&place).unwrap();
    remove_engine_data(&place).unwrap();
    let manifest = folders(&place)[0].join("manifest.json");
    let text = fs::read_to_string(&manifest).unwrap();
    assert!(text.contains("\"revision\":1,"));
    fs::write(&manifest, text.replace("\"revision\":1,", "")).unwrap();
    assert!(matches!(
        remove_engine_data(&place).unwrap(),
        Removed::Done(_)
    ));
    assert_eq!(place.added_by_a_person().unwrap(), [] as [PathBuf; 0]);
}

/// `status` compares the revision, so it must change whenever the rows do.
#[test]
fn the_same_sources_give_the_same_rows_until_the_revision_is_raised() {
    let (_dir, place) = place();
    let manifest = World::new().fetch(&place).unwrap().manifest;
    assert_eq!(
        (manifest.revision, &*manifest.content_id),
        (
            1,
            "83fd9c8ca25ef007b94959cfbd0796fb97e627898a1beaa605aee0db0a7b1a2e"
        ),
        "if the made-up sources changed, only put the new id here. If the code gives other rows \
         for the same sources, raise store::REVISION too"
    );
}

#[test]
fn removing_engine_data_works_without_a_good_snapshot_too() {
    let (_dir, place) = place();
    let world = World::new();
    assert_eq!(remove_engine_data(&place).unwrap(), Removed::NoSnapshot);
    assert!(!world.fetch(&place).unwrap().manifest.engine_data);

    allow_engine_data(&place).unwrap();
    world.fetch(&place).unwrap();
    let database = folders(&place)[0].join(DATABASE);
    let mut bytes = fs::read(&database).unwrap();
    let middle = bytes.len() / 2;
    bytes.truncate(middle);
    fs::write(&database, bytes).unwrap();
    assert_eq!(remove_engine_data(&place).unwrap(), Removed::DamagedDeleted);
    assert!(folders(&place).is_empty());
}

#[test]
fn the_snapshot_is_never_kept_where_git_could_take_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for mark in [".git", ".betterstudio"] {
        let project = root.join(format!("with{mark}"));
        fs::create_dir_all(project.join(mark)).unwrap();
        for folder in [project.join("knowledge"), project.join("a/b/knowledge")] {
            let err = Place::at(folder).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Place, "{err}");
        }
    }
    // A worktree has a .git file, not a folder.
    let worktree = root.join("worktree");
    fs::create_dir(&worktree).unwrap();
    fs::write(worktree.join(".git"), "gitdir: elsewhere").unwrap();
    assert!(Place::at(worktree.join("knowledge")).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&worktree, root.join("link")).unwrap();
        assert!(Place::at(root.join("link/knowledge")).is_err());
        // Only following this one shows the repository: nothing above the link's own name has it.
        fs::create_dir(worktree.join("inside")).unwrap();
        std::os::unix::fs::symlink(worktree.join("inside"), root.join("deep")).unwrap();
        assert!(Place::at(root.join("deep/knowledge")).is_err());
    }
    // `..` after a folder that isn't there yet leads into the repository once it is made. Windows
    // takes the two out before it looks.
    for back in ["nope/../worktree/knowledge", "nope/a/../../worktree/k"] {
        assert!(Place::at(root.join(back)).is_err(), "{back}");
    }
    // After one that is there, it is followed as usual.
    let beside = root.join("beside");
    fs::create_dir(&beside).unwrap();
    assert!(Place::at(beside.join("../worktree/knowledge")).is_err());
    Place::at(beside.join("../knowledge")).unwrap();
    assert!(Place::at("knowledge".into()).is_err(), "a relative folder");

    // And if a repository is made around it later, Git ignores it.
    let (_dir, place) = place();
    World::new().fetch(&place).unwrap();
    assert_eq!(
        fs::read_to_string(place.root().join(".gitignore")).unwrap(),
        "*\n"
    );
}

#[test]
fn a_fetch_asks_only_the_two_addresses_it_should() {
    let (_dir, place) = place();
    let world = World::new();
    world.fetch(&place).unwrap();
    let asked = world.asked.lock().unwrap();
    assert_eq!(asked.len(), 5, "{asked:?}");
    for url in asked.iter() {
        assert!(
            url.starts_with("https://raw.githubusercontent.com/Example/")
                || url.starts_with("https://codeload.github.com/Example/"),
            "{url}"
        );
    }
}
