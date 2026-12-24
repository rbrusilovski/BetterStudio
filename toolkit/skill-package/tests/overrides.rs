//! A project's own changes to a skill: the file `betterstudio.overrides/<id>.toml`.

use std::fs;
use std::path::Path;

use betterstudio_protocol::digest::sha256_hex;
use betterstudio_skill_package::{Overrides, Package, Reason, Refused, SkillId};
use tempfile::TempDir;

const FIX: &str = "workflows/fix-and-recheck.md";

fn example() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/survey/2B-skill-format/example")
}

fn id() -> SkillId {
    SkillId::parse("mesh-check").unwrap()
}

fn package() -> Package {
    Package::read_folder(&example().join("mesh-check")).unwrap()
}

/// Reads this file as the project's changes to `mesh-check`.
fn read(text: &[u8]) -> Result<Overrides, Refused> {
    let project = TempDir::new().unwrap();
    let folder = project.path().join("betterstudio.overrides");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("mesh-check.toml"), text).unwrap();
    Overrides::read(project.path(), &id()).map(Option::unwrap)
}

/// With the fields that every file has.
fn changes(rest: &str) -> Result<Overrides, Refused> {
    read(format!("format_version = 1\nskill = \"mesh-check\"\n{rest}").as_bytes())
}

fn replace(path: &str, fits: &str, text: &str) -> String {
    format!("[[replace]]\npath = {path:?}\nfits = [{fits}]\ntext = {text:?}\n")
}

fn sha256() -> String {
    sha256_hex(package().text(FIX).unwrap().as_bytes())
}

#[test]
fn the_example_fits_its_package() {
    let changes = Overrides::read(&example(), &id()).unwrap().unwrap();
    let package = package();
    changes.check(&package).unwrap();
    assert!(changes.notes().unwrap().starts_with("Props in this game"));
    assert_eq!(changes.replaced().into_iter().collect::<Vec<_>>(), [FIX]);
    let ours = changes.text(&package, FIX).unwrap();
    assert!(ours.starts_with("# Fix and check again\n\n1. Fix the file in place."));
    assert_eq!(changes.text(&package, "SKILL.md"), None);
    assert_eq!(changes.text(&package, "no-such-part.md"), None);
}

/// Git on Windows can check the file out with CRLF.
#[test]
fn windows_line_endings_change_nothing() {
    let text =
        fs::read_to_string(example().join("betterstudio.overrides/mesh-check.toml")).unwrap();
    let plain = read(text.as_bytes()).unwrap();
    let windows = read(text.replace('\n', "\r\n").as_bytes()).unwrap();
    assert_eq!(windows.notes(), plain.notes());
    assert_eq!(windows.text(&package(), FIX), plain.text(&package(), FIX));
}

#[test]
fn a_project_without_changes_has_none() {
    let project = TempDir::new().unwrap();
    assert!(Overrides::read(project.path(), &id()).unwrap().is_none());
    fs::create_dir(project.path().join("betterstudio.overrides")).unwrap();
    assert!(Overrides::read(project.path(), &id()).unwrap().is_none());
    // One that only has the two fields changes nothing.
    let none = changes("").unwrap();
    none.check(&package()).unwrap();
    assert_eq!((none.notes(), none.replaced().len()), (None, 0));
}

/// The format has no field for what a skill may do, wherever someone tries.
#[test]
fn nothing_can_be_added_but_words() {
    let fits = format!("\"{}\"", sha256());
    let good = replace(FIX, &fits, "Ours.");
    changes(&good).unwrap();
    for field in [
        "tools = [\"studio.read_script\"]",
        "requires = [\"studio\"]",
        "changes = [\"scratch_files\"]",
        "mentions = [\"sync.write_script\"]",
        "skills = []",
        "permissions = \"all\"",
        "write = true",
    ] {
        for text in [format!("{field}\n{good}"), format!("{good}{field}\n")] {
            let err = changes(&text).unwrap_err();
            assert_eq!(err.reason, Reason::Broken);
            assert_eq!(err.findings.len(), 1);
            let message = &err.findings[0].message;
            assert_eq!(message, "has a field the format doesn't know");
        }
    }
    for table in [
        "[[tools]]\nname = \"studio.read_script\"\nversions = [1]\n",
        "[permissions]\n",
    ] {
        assert!(changes(&format!("{good}{table}")).is_err());
    }
}

#[test]
fn what_is_wrong_is_named_with_its_place() {
    let fits = format!("\"{}\"", sha256());
    let one = |path: &str, fits: &str, text: &str| replace(path, fits, text);
    let twice = one(FIX, &fits, "Ours.") + &one(FIX, &fits, "Ours too.");
    let long = "word ".repeat(200);
    for (rest, line, field, message) in [
        (
            one("SKILL.md", &fits, "a"),
            4,
            "replace[0].path",
            "the entry page can't be replaced",
        ),
        (
            one("skill.toml", &fits, "a"),
            4,
            "replace[0].path",
            "only a part can be replaced",
        ),
        (
            one("licenses.json", &fits, "a"),
            4,
            "replace[0].path",
            "only a part can be replaced",
        ),
        (
            one("../x.md", &fits, "a"),
            4,
            "replace[0].path",
            "isn't a path a package can have",
        ),
        (
            one(FIX, "", "a"),
            5,
            "replace[0].fits",
            "must have at least one checksum",
        ),
        (
            one(FIX, "\"abc\"", "a"),
            5,
            "replace[0].fits[0]",
            "must be a checksum",
        ),
        (
            one(FIX, &format!("{fits}, {fits}"), "a"),
            5,
            "replace[0].fits[1]",
            "is the same as",
        ),
        (
            twice,
            9,
            "replace[1].fits[0]",
            "isn't clear which text to use",
        ),
        (one(FIX, &fits, " \n"), 6, "replace[0].text", "is blank"),
        (
            one(FIX, &fits, "a").replace("\"a\"", "\"a\u{200b}\""),
            6,
            "replace[0].text",
            "U+200B",
        ),
        ("notes = \"a\\u001b\"\n".into(), 3, "notes", "U+001B"),
        ("notes = 3\n".into(), 3, "notes", "must be text in quotes"),
        (
            format!("notes = \"{long}\"\n"),
            3,
            "notes",
            "may have at most 300",
        ),
    ] {
        let err = changes(&rest).unwrap_err();
        let finding = &err.findings[0];
        assert_eq!(
            finding.file.as_deref(),
            Some("betterstudio.overrides/mesh-check.toml")
        );
        assert_eq!(
            (finding.line, finding.field.as_deref()),
            (Some(line), Some(field)),
            "{err}"
        );
        assert!(finding.message.contains(message), "{err}");
        assert!(!finding.named_by_package);
    }
}

#[test]
fn a_file_that_isnt_whole_is_refused() {
    let whole = |text: &[u8]| read(text).unwrap_err();
    for (text, message) in [
        (&b""[..], "`format_version`: is missing"),
        (b"<<<<<<< HEAD\nformat_version = 1\n", "isn't valid TOML"),
        (
            b"format_version = 1\nskill = \"other\"\n",
            "isn't the skill that the file is named for",
        ),
        (
            b"format_version = 1\nskill = \"mesh-check\"\nskill = \"mesh-check\"\n",
            "twice",
        ),
        (b"format_version = 1\n# \xff\n", "isn't UTF-8"),
        (&[b'#'; 64 * 1024 + 1], "is over 65536 bytes"),
    ] {
        let err = whole(text);
        assert!(err.to_string().contains(message), "{err}");
        assert!(!err.to_string().contains("the package's file"), "{err}");
    }
    let newer = whole(b"format_version = 2\nroles = []\n");
    assert_eq!(newer.reason, Reason::NewerFormat);
}

/// Which text goes with a version, and that none is left out quietly.
#[test]
fn every_replaced_part_has_one_text_for_this_version() {
    let (package, fits) = (package(), format!("\"{}\"", sha256()));
    let other = format!("\"{}\"", "0".repeat(64));
    let two = replace(FIX, &other, "For another.") + &replace(FIX, &fits, "For this.");
    let changed = changes(&two).unwrap();
    changed.check(&package).unwrap();
    assert_eq!(changed.text(&package, FIX), Some("For this."));

    let refused = |toml: &str| {
        let changes = changes(toml).unwrap();
        (changes.check(&package).unwrap_err().to_string(), changes)
    };
    let (none, changed) = refused(&replace(FIX, &other, "For another."));
    assert!(
        none.contains("line 5, `replace[0].fits`: no text for"),
        "{none}"
    );
    assert!(none.contains(&sha256()), "{none}");
    assert_eq!(changed.text(&package, FIX), None);
    let (gone, _) = refused(&replace("workflows/gone.md", &fits, "Ours."));
    assert!(
        gone.contains("`workflows/gone.md` isn't a part of version"),
        "{gone}"
    );
    // The limit of the part it takes the place of.
    let long = "word ".repeat(700);
    let (long, _) = refused(&(replace(FIX, &other, "Short.") + &replace(FIX, &fits, &long)));
    assert!(long.contains("`replace[1].text`"), "{long}");
    assert!(long.contains("may have at most 1500"), "{long}");
}

/// A link could lead out of the project.
#[cfg(unix)]
#[test]
fn a_link_is_never_followed() {
    use std::os::unix::fs::symlink;
    let project = TempDir::new().unwrap();
    let folder = project.path().join("betterstudio.overrides");
    symlink(example().join("betterstudio.overrides"), &folder).unwrap();
    let err = Overrides::read(project.path(), &id()).unwrap_err();
    assert!(err.to_string().contains("isn't a real folder"), "{err}");
    fs::remove_file(&folder).unwrap();
    fs::create_dir(&folder).unwrap();
    let file = example().join("betterstudio.overrides/mesh-check.toml");
    symlink(file, folder.join("mesh-check.toml")).unwrap();
    let err = Overrides::read(project.path(), &id()).unwrap_err();
    assert_eq!(err.reason, Reason::Unreadable, "{err}");
}
