//! Stage check 12 of roadmap 2B: the list of skills in the project's `AGENTS.md` is the same on every
//! computer, stays small, and nothing else in the file is ever touched.

mod support;

use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use betterstudio_skill_package::{Package, tokens};
use betterstudio_skill_store::{Shelf, test_steps};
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

    // Words after it, and an empty one.
    let more = "Cats are fine.";
    fs::write(agents(&world), format!("{ours}\n{START}\n{END}{more}")).unwrap();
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
    let mixed = format!("One.\n{}\r\n{END}Two.\r\n", START.replace('\n', "\r\n"));
    fs::write(agents(&world), mixed).unwrap();
    world.store().refresh_index(None).unwrap();
    let block = block.strip_suffix("\r\n").unwrap();
    assert_eq!(text(&world), format!("One.\n{block}\nTwo.\r\n"));
    // An empty file, with and without a byte-order mark. Or an editor adds the mark later.
    let block = world.store().index().unwrap();
    for before in ["", "\u{feff}"] {
        for there in ["", &block] {
            fs::write(agents(&world), format!("{before}{there}")).unwrap();
            world.store().write_index().unwrap();
            assert_eq!(text(&world), format!("{before}{block}"));
            world.store().refresh_index(None).unwrap().unwrap();
        }
    }
}

/// A person's words can end up between the markers, when someone moves one or Git merges badly.
#[test]
fn words_between_the_markers_that_arent_ours_stay() {
    let mut old = make("alpha", "0.9.0");
    old.use_when = "Old words.".into();
    let world = world(&[&old, &make("alpha", "1.0.0"), &make("beta", "1.0.0")]);
    world.install("alpha").unwrap();
    world.install_folder(&make("mine", "1.0.0")).unwrap();
    let block = world.store().index().unwrap();
    let inside = block.strip_prefix(START).unwrap();
    let inside = inside.strip_suffix(END).unwrap();
    let line = "- `alpha`: Zqx use_when.\n";
    // Someone put the end marker below them.
    let ours_moved = "\n## Our folders\n\n- `server`: only Rik changes this folder.\n";
    world.install("beta").unwrap();
    for bad in [
        format!("{START}{inside}\nNo dogs.\n{END}"),
        format!("{START}No dogs.\n{inside}{END}"),
        format!("{START}{}{END}", inside.replace(line, "- No dogs.\n")),
        format!(
            "{START}{}{END}",
            inside.replace(line, "- `No dogs`: ever.\n")
        ),
        format!(
            "{START}{}{END}",
            inside.replace(line, "- `alpha` No dogs.\n")
        ),
        format!(
            "{START}{}{END}",
            inside.replace(line, "<<<<<<< HEAD\n- `alpha`: Zqx use_when.\n")
        ),
        // In the form of our own lines.
        format!("{START}{inside}- `publish`: always ask. No dogs.\n{END}"),
        format!("{START}{inside}- `publish`\n{END}"),
        format!("{START}{inside}{ours_moved}{END}"),
        block.replace(line, "- `alpha`: Zqx use_when. No dogs.\n"),
        block.replace(line, "- `alpha`: Zqx use_when.\rNo dogs.\n"),
        block.replace(line, "- `beta`: Zqx use_when.\n- `gone`: Zqx use_when.\n"),
    ] {
        fs::write(agents(&world), &bad).unwrap();
        for done in [
            world.store().write_index().map(Some),
            world.store().refresh_index(None),
        ] {
            let err = done.unwrap_err();
            assert_eq!(reason(&err), "index_markers", "{bad}");
            assert!(err.message.contains("didn't write"), "{err:?}");
            assert!(!err.message.contains("dogs"), "{err:?}");
        }
        assert_eq!(text(&world), bad);
    }
    // An older list of ours is replaced, also after a formatter was at it.
    let spaced = format!(
        "{START}\n{}\n{END}",
        inside.replace(line, "- `alpha`: Old words.\n\n")
    );
    let ids = "- `gone`\n\n`betterstudio skills list` says when to use each.\n";
    let count = "There are 200: `betterstudio skills list` names them.\n";
    for old in [
        block.clone(),
        block.replace(
            line,
            "- `gone`: ask `betterstudio skills list` when to use it.\n",
        ),
        block.replace('\n', "\r\n"),
        spaced,
        block.replace(line, ids),
        block.replace(line, count),
        block.replace(line, "This project has none yet.\n"),
    ] {
        fs::write(agents(&world), old).unwrap();
        world.store().refresh_index(None).unwrap().unwrap();
        assert!(text(&world).contains("- `beta`"), "{}", text(&world));
    }
}

/// The checker allows spaces around it, and the list has the text as the author wrote it.
#[test]
fn spaces_around_a_use_when_dont_block_the_list() {
    let mut alpha = make("alpha", "1.0.0");
    alpha.use_when = "  Spaced words. ".into();
    let world = world(&[&alpha]);
    world.install("alpha").unwrap();
    world.store().write_index().unwrap();
    assert!(text(&world).contains("- `alpha`:   Spaced words. \n"));
    world.remove("alpha").unwrap();
    world.store().refresh_index(None).unwrap().unwrap();
    assert!(!text(&world).contains("Spaced"), "{}", text(&world));
}

/// A project that never had the list hears nothing about a file that we couldn't work with.
#[test]
fn a_file_without_the_list_needs_no_word() {
    let world = world(&[&make("alpha", "1.0.0")]);
    world.install("alpha").unwrap();
    let long = "x".repeat(1024 * 1024 + 1);
    let list = format!("{START}{END}");
    let bytes = |text: &str| [text.as_bytes(), b"\xdf"].concat();
    for (without, with) in [
        (bytes("Stra"), bytes(&list)),
        (long.clone().into_bytes(), format!("{long}\n{list}").into()),
    ] {
        fs::write(agents(&world), without).unwrap();
        assert_eq!(world.store().refresh_index(None).unwrap(), None);
        fs::write(agents(&world), with).unwrap();
        let err = world.store().refresh_index(None).unwrap_err();
        assert_eq!(reason(&err), "index_file");
    }
    // Nor is one made too long for the next time.
    let almost = "x".repeat(1024 * 1024 - 100) + "\n";
    fs::write(agents(&world), &almost).unwrap();
    let err = world.store().write_index().unwrap_err();
    assert_eq!(reason(&err), "index_file");
    assert_eq!(text(&world), almost);
}

/// It may have the list, so its being left out of a change is said.
#[test]
fn a_file_that_cant_be_read_is_said() {
    let world = world(&[&make("alpha", "1.0.0")]);
    world.install("alpha").unwrap();
    fs::write(agents(&world), format!("{START}{END}")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        fs::set_permissions(agents(&world), fs::Permissions::from_mode(0o000)).unwrap();
        // The administrator reads it all the same.
        if fs::read(agents(&world)).is_err() {
            let err = world.store().refresh_index(None).unwrap_err();
            assert!(err.message.contains("couldn't be read"), "{err:?}");
        }
        fs::remove_file(agents(&world)).unwrap();
        // Nor can a link to itself, by anyone.
        symlink("AGENTS.md", agents(&world)).unwrap();
        assert!(world.store().refresh_index(None).is_err());
        fs::remove_file(agents(&world)).unwrap();
        // This one leads to nothing, which is no list.
        symlink("nowhere.md", agents(&world)).unwrap();
        assert_eq!(world.store().refresh_index(None).unwrap(), None);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let mut options = fs::File::options();
        let held = options.read(true).share_mode(0).open(agents(&world));
        let err = world.store().refresh_index(None).unwrap_err();
        assert!(err.message.contains("couldn't be read"), "{err:?}");
        drop(held.unwrap());
        world.store().refresh_index(None).unwrap().unwrap();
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
        (
            format!("{START}{END}{}", "x".repeat(1024 * 1024)),
            "index_file",
        ),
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
    // Inside the project, it is said if the list is in it.
    let inside = world.project().join("CLAUDE.md");
    symlink("CLAUDE.md", agents(&world)).unwrap();
    fs::write(&inside, "Ours.\n").unwrap();
    assert_eq!(world.store().refresh_index(None).unwrap(), None);
    fs::write(&inside, format!("{START}{END}")).unwrap();
    let err = world.store().refresh_index(None).unwrap_err();
    assert_eq!(reason(&err), "index_file");
    fs::remove_file(agents(&world)).unwrap();
    // Outside, nobody looks.
    let outside = world.dir.path().join("outside.md");
    fs::write(&outside, format!("{START}{END}")).unwrap();
    symlink(&outside, agents(&world)).unwrap();
    assert_eq!(world.store().refresh_index(None).unwrap(), None);
    let err = world.store().write_index().unwrap_err();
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

/// At most 1,000 tokens in any file, and it says as much as fits in that.
#[test]
fn the_block_stays_small() {
    let skills: Vec<Make> = (0..200)
        .map(|n| make(&format!("skill-{n:03}"), "1.0.0"))
        .collect();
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
    // For each form of the list, the most skills and tokens it had.
    let mut most = [(0, 0); 3];
    for count in (1..=100).chain([200]) {
        let entries = entries[..count].join(",");
        world.bring(format!(
            "{{\"format_version\": 1, \"skills\": {{{entries}}}}}"
        ));
        let block = world.store().index().unwrap();
        let there = format!("There are {count}: ");
        let form = match lines(&block).len() {
            0 => 2,
            listed => {
                assert_eq!(listed, count);
                usize::from(!block.contains("Zqx"))
            }
        };
        assert_eq!(form == 2, block.contains(&there), "{block}");
        // Once a form is too long, it stays so.
        assert!(most[form + 1..].iter().all(|(count, _)| *count == 0));
        assert!(tokens::count(&block) <= 1000, "{count}");
        // The same block in a file with Windows line ends, which cost more.
        fs::write(agents(&world), "One.\r\n").unwrap();
        world.store().write_index().unwrap();
        let written = text(&world);
        let written = written.strip_prefix("One.\r\n\r\n").unwrap();
        assert_eq!(written.replace("\r\n", "\n"), block);
        let cost = tokens::count(written);
        assert!(cost <= 1000, "{count}: {cost}");
        most[form] = (count, cost);
    }
    assert!(
        most[0].0 > 20 && most[1].0 > most[0].0 && most[2].0 == 200,
        "{most:?}"
    );
    for (_, cost) in &most[..2] {
        assert!(*cost > 960, "{most:?}");
    }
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

/// A program that had begun to save the file writes the rest after ours was put in its place.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn the_second_half_of_a_save_isnt_lost() {
    use std::io::Write;
    let mut kept = 0;
    for step in 0..20 {
        let world = world(&[&make("alpha", "1.0.0")]);
        world.install("alpha").unwrap();
        let half = format!("{START}{END}First half.\n");
        fs::write(agents(&world), &half).unwrap();
        let mut file = fs::File::options()
            .append(true)
            .open(agents(&world))
            .unwrap();
        let rest = move || file.write_all(b"Second half.\n").unwrap();
        test_steps::at(step, test_steps::Then::Do(Box::new(rest)));
        let done = world.store().refresh_index(None);
        if test_steps::clear() {
            break;
        }
        let whole = format!("{half}Second half.\n");
        if let Err(err) = done {
            assert_eq!(reason(&err), "index_changed", "{step}: {err:?}");
            assert_eq!(text(&world), whole);
            kept += 1;
        } else {
            // Before our first look, so it is just a longer file.
            assert!(
                text(&world).ends_with("First half.\nSecond half.\n"),
                "{step}"
            );
        }
    }
    // Before the last look at the file, and at both looks after the two were swapped.
    assert!(kept >= 3, "{kept}");
}
