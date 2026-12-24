//! Stage check 12 of roadmap 2B: the list of skills in the project's `AGENTS.md` is the same on every
//! computer, stays small, and nothing else in the file is ever touched.

mod support;

use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use betterstudio_skill_package::{Package, tokens};
use betterstudio_skill_store::{INDEX_TOKENS, Shelf, test_steps};
use support::{Make, World, make, reason, world};

const START: &str = "<!-- betterstudio-skills:start v1. Written by `betterstudio skills index \
                     --write`. Changes in here are lost. -->\n";
const END: &str = "<!-- betterstudio-skills:end -->\n";

fn agents(world: &World) -> PathBuf {
    world.project().join("AGENTS.md")
}

fn text(world: &World) -> String {
    fs::read_to_string(agents(world)).unwrap()
}

/// The lines of the skills in a block.
fn lines(block: &str) -> Vec<&str> {
    block
        .lines()
        .filter(|line| line.starts_with("- "))
        .collect()
}

/// The words are fixed: another project's block, written by another BetterStudio, is the same.
#[test]
fn the_block_is_the_one_on_the_format_page() {
    let page = "../../docs/survey/2B-skill-format/example";
    let mut world = world(&[]);
    let package = Package::read_folder(format!("{page}/mesh-check").as_ref()).unwrap();
    world.shelf = Shelf::with([package]);
    world.bring(fs::read(format!("{page}/betterstudio.lock.json")).unwrap());
    let block = world.store().index().unwrap();
    let wanted = fs::read_to_string(format!("{page}/AGENTS-block.md")).unwrap();
    assert_eq!(block, wanted.replace("\r\n", "\n"));
    let made = world.store().write_index().unwrap();
    assert_eq!(made.before, None);
    assert_eq!(text(&world), block);
}

#[test]
fn only_the_text_between_the_markers_changes() {
    let world = world(&[&make("alpha", "1.0.0"), &make("beta", "1.0.0")]);
    world.install("alpha").unwrap();
    let ours = "# Our rules\n\nNo dogs. \t\n\n\n";
    fs::write(agents(&world), ours).unwrap();
    // Nothing is there to bring up to date until a person puts it there.
    assert_eq!(world.store().refresh_index(None).unwrap(), None);
    assert_eq!(text(&world), ours);

    let done = world.store().write_index().unwrap();
    assert_eq!(done.before.unwrap(), ours.as_bytes());
    let block = world.store().index().unwrap();
    assert_eq!(text(&world), format!("{ours}\n{block}"));
    assert_eq!(lines(&block), ["- `alpha`: Zqx use_when."]);

    // Words after it, and changes in it.
    let more = "Cats are fine.";
    fs::write(agents(&world), format!("{ours}\n{START}Mine.\n{END}{more}")).unwrap();
    world.install("beta").unwrap();
    // A dry run says what would be, and leaves it.
    let lock = world.lock_text().unwrap();
    let before = text(&world);
    let planned = world.store().refresh_index(Some(lock.as_bytes()));
    let planned = planned.unwrap().unwrap();
    assert_eq!(text(&world), before);
    let done = world.store().refresh_index(None).unwrap().unwrap();
    assert_eq!(done, planned);
    let block = world.store().index().unwrap();
    assert_eq!(lines(&block).len(), 2);
    assert_eq!(text(&world), format!("{ours}\n{block}{more}"));
    assert_eq!(done.after, text(&world).as_bytes());
    // Again, and nothing is written.
    let written = || fs::metadata(agents(&world)).unwrap().modified().unwrap();
    let before = written();
    let done = world.store().refresh_index(None).unwrap().unwrap();
    assert_eq!(done.before.unwrap(), done.after);
    assert_eq!(written(), before);

    world.remove("alpha").unwrap();
    world.remove("beta").unwrap();
    world.store().refresh_index(None).unwrap();
    assert!(text(&world).contains("has none yet"), "{}", text(&world));
    assert!(world.leftovers().is_empty());
}

#[test]
fn the_files_line_ends_stay_as_they_are() {
    let world = world(&[&make("alpha", "1.0.0")]);
    world.install("alpha").unwrap();
    let block = world.store().index().unwrap().replace('\n', "\r\n");
    for (before, after) in [
        ("One.\r\n", format!("One.\r\n\r\n{block}")),
        ("One.\r\nTwo.", format!("One.\r\nTwo.\r\n\r\n{block}")),
    ] {
        fs::write(agents(&world), before).unwrap();
        world.store().write_index().unwrap();
        assert_eq!(text(&world), after);
        world.store().write_index().unwrap();
        assert_eq!(text(&world), after);
    }
    // A file with both keeps both.
    let mixed = format!("One.\n{}Old.\r\n{END}Two.\r\n", START.replace('\n', "\r\n"));
    fs::write(agents(&world), mixed).unwrap();
    world.store().refresh_index(None).unwrap();
    let block = block.strip_suffix("\r\n").unwrap();
    assert_eq!(text(&world), format!("One.\n{block}\nTwo.\r\n"));
    // An empty file, with and without a byte-order mark.
    for before in ["", "\u{feff}"] {
        fs::write(agents(&world), before).unwrap();
        world.store().write_index().unwrap();
        let block = world.store().index().unwrap();
        assert_eq!(text(&world), format!("{before}{block}"));
    }
}

/// When it isn't sure where the block is, nothing is written.
#[test]
fn a_file_that_isnt_as_expected_is_left_alone() {
    let world = world(&[&make("alpha", "1.0.0")]);
    world.install("alpha").unwrap();
    let newer = START.replace("v1", "v2");
    let words = START.replace("v1", "vx");
    let in_a_line = format!("See {START}{END}");
    let end_in_a_line = format!("{START}See {END}");
    let same_line = format!("{} {END}", START.trim_end());
    for (bad, wanted) in [
        (START.to_owned(), "index_markers"),
        (END.to_owned(), "index_markers"),
        (format!("{END}{START}"), "index_markers"),
        (format!("{START}{END}{START}{END}"), "index_markers"),
        (format!("{START}{START}{END}"), "index_markers"),
        (format!("{START}{END}{END}"), "index_markers"),
        (
            format!("{START}{END}<!-- betterstudio-skills:other -->\n"),
            "index_markers",
        ),
        (format!("{newer}{END}"), "index_markers"),
        (format!("{words}{END}"), "index_markers"),
        (in_a_line, "index_markers"),
        (end_in_a_line, "index_markers"),
        (same_line, "index_markers"),
        ("x".repeat(1024 * 1024 + 1), "index_file"),
    ] {
        fs::write(agents(&world), &bad).unwrap();
        for done in [
            world.store().write_index().map(Some),
            world.store().refresh_index(None),
        ] {
            let err = done.unwrap_err();
            assert_eq!(reason(&err), wanted, "{err:?}");
        }
        assert_eq!(text(&world), bad);
    }
    let latin = b"Stra\xdfe\n";
    fs::write(agents(&world), latin).unwrap();
    let err = world.store().write_index().unwrap_err();
    assert_eq!(reason(&err), "index_file");
    assert_eq!(fs::read(agents(&world)).unwrap(), latin);
    fs::remove_file(agents(&world)).unwrap();
    fs::create_dir(agents(&world)).unwrap();
    let err = world.store().write_index().unwrap_err();
    assert_eq!(reason(&err), "index_file");
}

#[cfg(unix)]
#[test]
fn a_link_isnt_followed_and_the_mode_stays() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let world = world(&[&make("alpha", "1.0.0")]);
    world.install("alpha").unwrap();
    let outside = world.dir.path().join("outside.md");
    fs::write(&outside, format!("{START}{END}")).unwrap();
    symlink(&outside, agents(&world)).unwrap();
    let err = world.store().refresh_index(None).unwrap_err();
    assert_eq!(reason(&err), "index_file");
    assert_eq!(
        fs::read_to_string(&outside).unwrap(),
        format!("{START}{END}")
    );
    fs::remove_file(agents(&world)).unwrap();
    fs::rename(&outside, agents(&world)).unwrap();
    fs::set_permissions(agents(&world), fs::Permissions::from_mode(0o660)).unwrap();
    world.store().refresh_index(None).unwrap();
    let mode = fs::metadata(agents(&world)).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o660);
    assert!(text(&world).contains("- `alpha`"));
}

/// A skill from a folder shows only its ID, also where a person approved it.
#[test]
fn the_same_lock_file_gives_the_same_block_or_none() {
    let shipped = make("alpha", "1.0.0");
    let here = world(&[&shipped]);
    here.install("alpha").unwrap();
    here.install_folder(&make("mine", "1.0.0")).unwrap();
    let block = here.store().index().unwrap();
    assert_eq!(
        lines(&block),
        [
            "- `alpha`: Zqx use_when.",
            "- `mine`: ask `betterstudio skills list` when to use it."
        ]
    );
    // A computer where nobody approved it, and that has no copies.
    let there = world(&[&shipped]);
    there.bring(here.lock_text().unwrap());
    assert_eq!(there.store().index().unwrap(), block);

    // An older BetterStudio can't make the line, and leaves the block that another one made.
    let older = world(&[]);
    older.bring(here.lock_text().unwrap());
    fs::write(agents(&older), &block).unwrap();
    let err = older.store().refresh_index(None).unwrap_err();
    assert_eq!(reason(&err), "index_line");
    assert!(err.message.contains("`alpha` 1.0.0"), "{err:?}");
    assert_eq!(text(&older), block);
    // As one that says something untrue about where a skill is from.
    here.bring(here.lock_text().unwrap().replace("folder", "betterstudio"));
    let err = here.store().index().unwrap_err();
    assert_eq!(reason(&err), "index_line");
    assert!(err.message.contains("`mine` 1.0.0"), "{err:?}");
}

#[test]
fn the_block_stays_small() {
    let made = |count: usize| -> Vec<Make> {
        (0..count)
            .map(|n| make(&format!("skill-{n}"), "1.0.0"))
            .collect()
    };
    let mut said = Vec::new();
    for count in [20, 60, 200] {
        let skills = made(count);
        let world = world(&skills.iter().collect::<Vec<_>>());
        let entries: Vec<_> = (skills.iter())
            .map(|skill| {
                let sha256 = skill.package().checksum();
                let id = &skill.id;
                format!(
                    "{id:?}: {{\"version\": \"1.0.0\", \"sha256\": {sha256:?}, \"from\": \"betterstudio\"}}"
                )
            })
            .collect();
        let entries = entries.join(",");
        world.bring(format!(
            "{{\"format_version\": 1, \"skills\": {{{entries}}}}}"
        ));
        let block = world.store().index().unwrap();
        assert!(tokens::count(&block) <= INDEX_TOKENS, "{count}");
        said.push((lines(&block).len(), block.contains("Zqx")));
        if lines(&block).is_empty() {
            assert!(block.contains("There are 200: "), "{block}");
        }
    }
    assert_eq!(said, [(20, true), (60, false), (0, false)]);
}

/// Someone saves the file while the block is being written: what they wrote stays.
#[test]
fn an_edit_at_the_same_moment_isnt_lost() {
    let mut reached = 0;
    for step in 0..20 {
        let world = world(&[&make("alpha", "1.0.0")]);
        world.install("alpha").unwrap();
        fs::write(agents(&world), format!("{START}{END}")).unwrap();
        let theirs = format!("Mine.\n{START}{END}");
        let (path, words) = (agents(&world), theirs.clone());
        let written = Rc::new(Cell::new(true));
        let result = Rc::clone(&written);
        let other = move || result.set(fs::write(path, words).is_ok());
        test_steps::at(step, test_steps::Then::Do(Box::new(other)));
        let done = world.store().refresh_index(None);
        if test_steps::clear() {
            break;
        }
        reached += 1;
        // Windows keeps others out for the moment, and tells them.
        if !written.get() {
            continue;
        }
        let now = text(&world);
        if now.starts_with("Mine.") {
            continue;
        }
        // Else it says so, and keeps what they wrote.
        let err = done.unwrap_err();
        assert!(reason(&err).starts_with("index_"), "{err:?}");
        let skills = world.project().join(".betterstudio/skills");
        let kept = fs::read_dir(skills)
            .unwrap()
            .flatten()
            .any(|entry| fs::read_to_string(entry.path()).is_ok_and(|text| text == theirs));
        assert!(kept, "step {step}");
    }
    assert!(reached > 3, "{reached}");
}
