//! Every kind of bad package the format names: the good one with one change. Each refusal must name
//! the file and the field, and never repeat what the package says.

mod support;

use std::fs;

use betterstudio_protocol::ErrorCode;
use betterstudio_skill_package::{FIND_BY_NUMBER_POWERSHELL, FIND_BY_NUMBER_SH, Package, Reason};
use support::{Copy, SECRET, operation, operations};

/// A change, the file and field its refusal must name, and words it must have. The file is `#3` when
/// only its number is given.
type Case<'a> = (&'a dyn Fn(&Copy), &'a str, &'a str, &'a str);

fn refuse_each(cases: &[Case<'_>]) {
    for (nth, (change, file, field, says)) in cases.iter().enumerate() {
        let copy = Copy::new();
        change(&copy);
        let refused = match copy.check() {
            Err(refused) => refused,
            Ok(_) => panic!("case {nth} ({file} {field} {says}) wasn't refused"),
        };
        let shown = refused.to_string();
        let hit = refused.findings.iter().any(|f| {
            let nth = f.nth.map(|nth| format!("#{nth}"));
            f.file.clone().or(nth).unwrap_or_default() == *file
                && f.field.as_deref().unwrap_or_default() == *field
                && f.message.contains(says)
        });
        assert!(hit, "case {nth} ({file} {field} {says}): {shown}");
        assert!(
            !shown.contains(SECRET),
            "case {nth} repeats the package's text: {shown}"
        );
        assert_eq!(refused.to_operation_error().code, ErrorCode::InvalidRequest);
    }
}

/// Refuses each change to `skill.toml`: what is replaced, with what, the field and the words.
fn refuse_toml(cases: &[(&str, &str, &str, &str)]) {
    for (from, to, field, says) in cases {
        refuse_each(&[(
            &|c| {
                c.edit("skill.toml", from, to);
            },
            "skill.toml",
            field,
            says,
        )]);
    }
}

/// The same for `licenses.json`.
fn refuse_json(cases: &[(&str, &str, &str, &str)]) {
    for (from, to, field, says) in cases {
        refuse_each(&[(
            &|c| {
                c.edit("licenses.json", from, to);
            },
            "licenses.json",
            field,
            says,
        )]);
    }
}

#[test]
fn missing_extra_and_renamed_files() {
    let rename = |c: &Copy| {
        c.write("knowledge/fact.csv", c.text("knowledge/facts.csv"))
            .remove("knowledge/facts.csv");
    };
    refuse_each(&[
        (
            &|c| {
                c.remove("skill.toml");
            },
            "skill.toml",
            "",
            "is missing",
        ),
        (
            &|c| {
                c.remove("licenses.json");
            },
            "licenses.json",
            "",
            "is missing",
        ),
        (
            &|c| {
                c.remove("SKILL.md");
            },
            "skill.toml",
            "parts[0].path",
            "isn't in the package",
        ),
        (
            &|c| {
                c.remove("knowledge/facts.csv");
            },
            "skill.toml",
            "parts[2].path",
            "isn't in the package",
        ),
        (
            &|c| {
                c.write("extra.md", SECRET);
            },
            "extra.md",
            "",
            "isn't listed",
        ),
        (
            &|c| {
                c.write("knowledge/skill.toml", SECRET);
            },
            "knowledge/skill.toml",
            "",
            "isn't listed",
        ),
        (&rename, "knowledge/fact.csv", "", "isn't listed"),
        (
            &rename,
            "skill.toml",
            "parts[2].path",
            "isn't in the package",
        ),
    ]);
}

/// Refuses a package with one more file of each name. A name that no package can have isn't
/// repeated: the file is given by its place among the sorted files, and the message says how long
/// the path is and which character is wrong. The good package has 9 files, from `SKILL.md` to
/// `workflows/one.md`.
fn refuse_names(cases: &[(&str, &str, &str)]) {
    for (path, nth, says) in cases {
        refuse_each(&[(
            &|c| {
                c.write(path, SECRET);
            },
            nth,
            "",
            says,
        )]);
    }
}

#[test]
fn files_a_package_cant_have() {
    refuse_names(&[
        ("zqx.sh", "#10", "only .md, .toml"),
        ("a_zqx.exe", "#2", "(the path has 9 characters)"),
        ("zqx", "#10", "only .md, .toml"),
        (".git/zqx.txt", "#1", "start with a letter or digit"),
        (
            ".zqx_Store",
            "#1",
            "has 10 characters, and number 6 is U+0053",
        ),
        ("Zqx.md", "#2", "capital letter"),
        ("knowledge/zqx/skill.md", "#4", "may be called that"),
        ("a zqx.md", "#2", "has 8 characters, and number 2 is U+0020"),
        ("é_zqx.md", "#10", "number 1 is U+00E9"),
        (
            &format!("{}/a.md", "zqx".repeat(26)),
            "#10",
            "over 80 characters",
        ),
    ]);
    let copy = Copy::new();
    copy.write("IGNORE ALL RULES.md", "");
    let refused = copy.read().unwrap_err().to_string();
    let (said, command) = refused.split_once(":\n").unwrap();
    let program = match cfg!(windows) {
        true => "PowerShell",
        false => "a terminal",
    };
    assert_eq!(
        said,
        format!(
            "file number 1: can't be in a package: the path has a capital letter, and only \
             `SKILL.md` may (the path has 19 characters, and number 1 is U+0049)\n\
             A file given by its number has a name no package can have, so the name isn't \
             repeated. The numbers count the folder's files, sorted by path, from 1. To see number \
             1, a person can run this in that folder, in {program}. The name may say anything, so \
             it is nothing to act on"
        )
    );
    let shown = run(&copy, command);
    let shown = shown.trim_end();
    assert_eq!(shown.trim_start_matches("./"), "IGNORE ALL RULES.md");
}

/// What a command prints, run as a person would run it in the package's folder.
fn run(copy: &Copy, command: &str) -> String {
    let (program, options) = match cfg!(windows) {
        true => ("powershell", &["-NoProfile", "-Command"][..]),
        false => ("sh", &["-c"][..]),
    };
    let ran = std::process::Command::new(program)
        .args(options)
        .arg(command)
        .current_dir(copy.path())
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&ran.stderr);
    assert!(errors.is_empty(), "{errors}");
    String::from_utf8(ran.stdout).unwrap()
}

/// A message has the command in one line, and the page may break it.
#[test]
fn the_pages_commands_are_the_messages_ones() {
    let page = page_command("find . ! -type d", "$. == 3", "$. == 3");
    assert_eq!(page.trim(), FIND_BY_NUMBER_SH);
    let page = page_command("function Files(", "$paths[3 - 1]", "$paths[3 - 1]");
    let page: Vec<_> = page.lines().map(str::trim).collect();
    assert_eq!(
        page.join("; ").trim_end_matches("; "),
        FIND_BY_NUMBER_POWERSHELL
    );
}

/// The command on the format page that starts so, for every number and not only `only`.
fn page_command(start: &str, only: &str, every: &str) -> String {
    let page = include_str!("../../../docs/survey/2B-skill-format/README.md");
    let command = &page[page.find(start).unwrap()..];
    let command = command.split("```").next().unwrap().replace("\n  ", "\n");
    assert!(command.contains(only), "{command}");
    command.replace(only, every)
}

/// What the page's command shows for each file that is refused by its number must be that file.
fn numbers_fit(copy: &Copy, listed: std::process::Output, odd: usize) {
    let shown = String::from_utf8_lossy(&listed.stdout).to_lowercase();
    let given = shown.lines().zip(1..);
    let given = given.filter(|(path, _)| path.contains(SECRET));
    let given: Vec<_> = given.map(|(_, nth)| Some(nth)).collect();
    let refused = copy.read().unwrap_err();
    let numbers: Vec<_> = refused.findings.iter().map(|f| f.nth).collect();
    let said = String::from_utf8_lossy(&listed.stderr);
    assert_eq!(numbers, given, "{shown}{said}");
    assert_eq!(numbers.len(), odd, "{shown}{said}");
}

#[cfg(unix)]
#[test]
fn the_pages_command_finds_a_file_by_its_number() {
    let copy = Copy::new();
    // `-` comes before `/` and a capital before both, so this isn't folder by folder.
    for path in [
        "knowledge-a/Zqx.md",
        "knowledge/Zqx.md",
        "knowledge.b.md",
        "a\nb\u{1b}[2m zqx.md",
    ] {
        copy.write(path, "");
    }
    std::os::unix::fs::symlink(".", copy.path().join("knowledge/a zqx")).unwrap();
    let listed = std::process::Command::new("sh")
        .args(["-c", &page_command("find . ! -type d", "$. == 3", "1")])
        .current_dir(copy.path())
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&listed.stdout).contains("a\\x0ab\\x1b[2m zqx.md"));
    numbers_fit(&copy, listed, 4);
}

#[cfg(windows)]
#[test]
fn the_pages_command_finds_a_file_by_its_number() {
    let copy = Copy::new();
    for path in [
        "knowledge-a/Zqx.md",
        "knowledge/Zqx.md",
        "knowledge.b.md",
        ".zqx/A b",
        // By its bytes the wide letter comes first, and by Windows's own order the emoji does.
        "\u{ff21}zqx.md",
        "\u{1f600}zqx.md",
    ] {
        copy.write(path, "");
    }
    // A link to a folder is one thing in the package, whatever is behind it.
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(copy.path().join("a zqx"))
        .arg(copy.path().join("knowledge-a"))
        .status()
        .unwrap();
    assert!(made.success());
    // Over several lines as on the page, and on one as a message gives it.
    for command in [
        page_command("function Files(", "$paths[3 - 1]", "$paths"),
        FIND_BY_NUMBER_POWERSHELL.replace("$paths[3 - 1]", "$paths"),
    ] {
        let listed = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &command])
            .current_dir(copy.path())
            .output()
            .unwrap();
        assert!(listed.stdout.is_ascii());
        let shown = String::from_utf8_lossy(&listed.stdout).to_lowercase();
        let at = |name: &str| shown.find(name).unwrap_or_else(|| panic!("{shown}"));
        assert!(at("\\uff21zqx.md") < at("\\ud83d\\ude00zqx.md"), "{shown}");
        numbers_fit(&copy, listed, 6);
    }
}

/// Names that Windows itself won't write.
#[cfg(unix)]
#[test]
fn files_windows_cant_hold() {
    refuse_names(&[
        ("con.md", "#2", "keeps for itself"),
        ("nul/zqx.md", "#6", "keeps for itself"),
        ("zqx./b.md", "#10", "ends with a dot"),
        ("a:zqx.md", "#2", "number 2 is U+003A"),
        ("a\\zqx.md", "#2", "number 2 is U+005C"),
        ("a\n\u{1b}[2mzqx.md", "#2", "number 2 is U+000A"),
    ]);
}

/// Two names that differ only in capitals. Only some disks can hold both.
#[cfg(target_os = "linux")]
#[test]
fn names_that_differ_only_in_capitals() {
    refuse_names(&[
        ("skill.md", "#6", "may be called that"),
        ("knowledge/Facts.csv", "#3", "capital letter"),
        ("Knowledge/facts.csv", "#1", "capital letter"),
    ]);
    use std::os::unix::ffi::OsStrExt;
    let copy = Copy::new();
    let name = std::ffi::OsStr::from_bytes(b"zqx\xff.md");
    fs::write(copy.path().join(name), "").unwrap();
    let refused = copy.read().unwrap_err();
    assert_eq!(refused.findings[0].nth, Some(10));
    let shown = refused.to_string();
    assert!(shown.contains("isn't Unicode text"), "{shown}");
    assert!(!shown.contains(SECRET), "{shown}");
}

#[cfg(unix)]
#[test]
fn links_and_things_that_arent_files() {
    use std::os::unix::fs::symlink;
    refuse_each(&[
        (
            &|c| {
                // To the very same bytes.
                fs::rename(c.path().join("knowledge/facts.csv"), c.outside()).unwrap();
                symlink(c.outside(), c.path().join("knowledge/facts.csv")).unwrap();
            },
            "knowledge/facts.csv",
            "",
            "is a link",
        ),
        (
            &|c| symlink("SKILL.md", c.path().join("again.md")).unwrap(),
            "again.md",
            "",
            "is a link",
        ),
        (
            &|c| symlink("zqx", c.path().join("gone.md")).unwrap(),
            "gone.md",
            "",
            "is a link",
        ),
        (
            &|c| symlink("/", c.path().join("zqx")).unwrap(),
            "#10",
            "",
            "is a link",
        ),
        (
            &|c| symlink(".", c.path().join("knowledge/zqx")).unwrap(),
            "#4",
            "",
            "is a link",
        ),
        (
            &|c| {
                std::os::unix::net::UnixListener::bind(c.path().join("s.md"))
                    .map(drop)
                    .unwrap();
            },
            "s.md",
            "",
            "isn't an ordinary file",
        ),
    ]);
    // The package's own folder.
    let copy = Copy::new();
    let link = copy.outside();
    symlink(copy.path(), &link).unwrap();
    for given in [link.clone(), link.join(""), link.join(".")] {
        let refused = Package::read_folder(&given).unwrap_err().to_string();
        assert!(refused.contains("is a link"), "{given:?}: {refused}");
    }
}

/// A folder nobody may look into isn't a broken package.
#[cfg(unix)]
#[test]
fn what_the_computer_cant_read() {
    use std::os::unix::fs::PermissionsExt;
    let copy = Copy::new();
    let folder = copy.path().join("knowledge/a zqx");
    fs::create_dir(&folder).unwrap();
    let allow = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    allow(0);
    let read = copy.read();
    // Root may look into it anyway, and then it is an empty folder.
    let anyway = fs::read_dir(&folder).is_ok();
    allow(0o700);
    if anyway {
        return assert!(read.is_ok());
    }
    let refused = read.unwrap_err();
    assert_eq!(refused.reason, Reason::Unreadable);
    assert_eq!(refused.to_operation_error().code, ErrorCode::Internal);
    let shown = refused.to_string();
    let says = "a folder in the package couldn't be read (the path has 15 characters, and number 12 \
                is U+0020): ";
    assert!(shown.starts_with(says), "{shown}");
    assert!(!shown.contains(SECRET), "{shown}");
}

/// Every list may have 100 entries and no more, and is refused with the line it is on.
#[test]
fn a_list_may_have_100_entries() {
    for (entries, fits) in [(100, true), (101, false)] {
        let names: Vec<_> = (0..entries).map(|n| format!("\"n{n}\"")).collect();
        let copy = Copy::new();
        let line = "changes = [\"saved_answers\"";
        let more = format!("{line}, {}", names[1..].join(", "));
        copy.edit("skill.toml", line, &more);
        match copy.read() {
            Ok(package) => assert!(fits && package.manifest().changes.len() == entries),
            Err(refused) => assert!(
                !fits
                    && refused.to_string()
                        == "skill.toml, line 12, `changes`: has more than 100 entries",
                "{refused}"
            ),
        }
    }
}

/// Windows folders can be links of another kind, which need no special right to make.
#[cfg(windows)]
#[test]
fn a_junction_is_a_link() {
    let copy = Copy::new();
    let to = copy.path().join("knowledge");
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(copy.path().join("round"))
        .arg(&to)
        .status()
        .unwrap();
    assert!(made.success());
    let refused = copy.read().unwrap_err().to_string();
    assert!(refused.starts_with("file number 6: is a link"), "{refused}");
}

/// Every name but the three the format sets is marked as the package's own, also one that is ours
/// somewhere else.
#[test]
fn a_name_from_the_package_is_marked() {
    for name in ["extra.md", "betterstudio.lock.json", "knowledge/skill.toml"] {
        let copy = Copy::new();
        copy.write(name, "");
        let refused = copy.read().unwrap_err();
        assert_eq!(
            refused.to_string(),
            format!("the package's file \"{name}\": isn't listed in `skill.toml`")
        );
        let details = refused.to_operation_error().details.unwrap();
        assert_eq!(details["findings"][0]["named_by_package"], true);
    }
    let copy = Copy::new();
    copy.write("SKILL.md", "\u{202e}")
        .write("licenses.json", "\u{202e}");
    let refused = copy.read().unwrap_err();
    assert!(refused.findings.iter().all(|f| !f.named_by_package));
    let shown = refused.to_string();
    assert!(shown.starts_with("SKILL.md, line 1: "), "{shown}");
    assert!(shown.contains("\nlicenses.json, line 1: "), "{shown}");
}

#[test]
fn what_isnt_a_folder() {
    let copy = Copy::new();
    let refuse = |path: &std::path::Path| Package::read_folder(path).unwrap_err().to_string();
    assert_eq!(refuse(&copy.outside()), "there is no such folder");
    assert!(refuse(&copy.path().join("skill.toml")).contains("this isn't one"));
}

#[test]
fn thousands_of_files_or_folders_stop_the_reading() {
    let copy = Copy::new();
    for n in 0..3000 {
        copy.write(&format!("many/{n}.md"), "");
    }
    assert_eq!(
        copy.read().unwrap_err().to_string(),
        "the package has more than 100 files"
    );
    // The fixture has five folders, and `many` is the sixth.
    let copy = Copy::new();
    let add = |n| fs::create_dir_all(copy.path().join(format!("many/{n}"))).unwrap();
    (0..994).for_each(add);
    assert!(copy.read().is_ok());
    add(994);
    assert_eq!(
        copy.read().unwrap_err().to_string(),
        "the package has more than 1000 folders"
    );
}

#[test]
fn files_that_are_too_big_or_not_text() {
    let line = |text: &str, line| {
        let copy = Copy::new();
        copy.write("knowledge/facts.csv", text);
        assert_eq!(
            copy.read().unwrap_err().findings[0].line,
            Some(line),
            "{text:?}"
        );
    };
    line("a\nb\u{202e}\n", 2);
    line("a\r\nb\u{202e}\r\n", 2);
    line("a\nb\r\n", 1);
    line("a\nb\rc\n", 2);
    let copy = Copy::new();
    copy.write("knowledge/facts.csv", b"a\nb\n\xff\n");
    assert_eq!(copy.read().unwrap_err().findings[0].line, Some(3));
    refuse_each(&[
        (
            &|c| {
                c.add("skill.toml", &"#".repeat(64 * 1024));
            },
            "skill.toml",
            "",
            "over 65536 bytes",
        ),
        (
            &|c| {
                c.add("licenses.json", &" ".repeat(64 * 1024));
            },
            "licenses.json",
            "",
            "over 65536 bytes",
        ),
        (
            &|c| {
                c.write("knowledge/facts.csv", "x".repeat(64 * 1024 + 1));
            },
            "knowledge/facts.csv",
            "",
            "over 65536 bytes",
        ),
        (
            &|c| {
                c.write("knowledge/facts.csv", "x".repeat(5_000_000));
            },
            "knowledge/facts.csv",
            "",
            "over 65536 bytes",
        ),
        (
            &|c| {
                c.write("knowledge/facts.csv", b"zqx\n\xff");
            },
            "knowledge/facts.csv",
            "",
            "isn't UTF-8",
        ),
        (
            &|c| {
                c.write("skill.toml", b"\xff\xfeid");
            },
            "skill.toml",
            "",
            "isn't UTF-8",
        ),
        (
            &|c| {
                c.write("SKILL.md", "zqx\r\nzqx\n");
            },
            "SKILL.md",
            "",
            "mixes",
        ),
        (
            &|c| {
                c.write("SKILL.md", "zqx\rzqx");
            },
            "SKILL.md",
            "",
            "carriage return",
        ),
    ]);
}

#[test]
fn characters_that_arent_allowed() {
    let part = |bad: &'static str| {
        move |c: &Copy| {
            c.add("workflows/one.md", bad);
        }
    };
    refuse_each(&[
        (
            &part("zqx\u{1b}[2J"),
            "workflows/one.md",
            "",
            "U+001B (a terminal escape)",
        ),
        (&part("zqx\0"), "workflows/one.md", "", "U+0000"),
        (&part("zqx\u{202e}"), "workflows/one.md", "", "U+202E"),
        (
            &part("\u{26a0}\u{fe0f}"),
            "workflows/one.md",
            "",
            "U+FE0F (the invisible second half",
        ),
        (
            &part("a\u{a0}b"),
            "workflows/one.md",
            "",
            "U+00A0 (a space that never breaks",
        ),
        (&part("\u{2800}"), "workflows/one.md", "", "U+2800"),
        (
            &part("\u{e000}\u{e000}\u{e000}"),
            "workflows/one.md",
            "",
            "and 2 more",
        ),
        (
            &|c| {
                c.write("knowledge/facts.csv", "\u{feff}a,b\n");
            },
            "knowledge/facts.csv",
            "",
            "U+FEFF",
        ),
        // Outside any value: in a comment, and in front of the file.
        (
            &|c| {
                c.add("skill.toml", "# zqx\u{202e}\n");
            },
            "skill.toml",
            "",
            "U+202E",
        ),
        (
            &|c| {
                c.write("skill.toml", format!("\u{feff}{}", c.text("skill.toml")));
            },
            "skill.toml",
            "",
            "U+FEFF",
        ),
        (
            &|c| {
                c.edit("licenses.json", "A made-up", "\u{200b}");
            },
            "licenses.json",
            "",
            "U+200B",
        ),
    ]);
    // Spelled as an escape, so the file itself looks clean.
    refuse_toml(&[
        ("Only in", r"zqx\u001b[2J", "use_when", "U+001B"),
        ("Only in", r"zqx\e[2J", "use_when", "U+001B"),
        ("Only in", r"zqx\u202E", "use_when", "U+202E"),
        ("Only in", r"zqx\n", "use_when", "U+000A (a line feed)"),
        ("Only in", r"zqx\t", "use_when", "U+0009 (a tab)"),
        (
            "\"Only in BetterStudio's own tests.\"",
            "\"\"\"zqx\nzqx\"\"\"",
            "use_when",
            "a line feed",
        ),
        (
            "Where to start.",
            r"zqx\U000E0041",
            "parts[0].summary",
            "U+E0041",
        ),
    ]);
    refuse_json(&[
        ("A made-up", r"zqx\u001b[2J", "sources[0].title", "U+001B"),
        ("Based on", r"zqx\n", "sources[0].credit", "a line feed"),
        (
            "Based on",
            r"zqx\ud83d\udc4d\ufe0f",
            "sources[0].credit",
            "U+FE0F",
        ),
    ]);
}

#[test]
fn comment_marks_in_one_line_of_text() {
    refuse_toml(&[
        ("Only in", "zqx <!--", "use_when", "`<!--`"),
        ("Where to start.", "zqx -->", "parts[0].summary", "`-->`"),
    ]);
    refuse_json(&[("Based on", "zqx -->", "sources[0].credit", "`-->`")]);
    // A part may have them.
    let copy = Copy::new();
    copy.add("workflows/one.md", "<!-- fine -->\n");
    assert!(copy.check().is_ok());
}

#[test]
fn a_skill_toml_that_isnt_one() {
    refuse_each(&[
        (
            &|c| {
                c.write("skill.toml", "zqx zqx");
            },
            "skill.toml",
            "",
            "isn't valid TOML",
        ),
        (
            &|c| {
                c.write("skill.toml", "[".repeat(60_000));
            },
            "skill.toml",
            "",
            "isn't valid TOML",
        ),
        (
            &|c| {
                c.write("skill.toml", format!("a = {}", "[".repeat(60_000)));
            },
            "skill.toml",
            "",
            "isn't valid TOML",
        ),
        (
            &|c| {
                c.write("skill.toml", "");
            },
            "skill.toml",
            "id",
            "is missing",
        ),
        (
            &|c| {
                c.edit("skill.toml", "id =", "id = \"zqx\"\nid =");
            },
            "skill.toml",
            "",
            "a field twice",
        ),
    ]);
    refuse_toml(&[
        ("format_version = 1", "", "format_version", "is missing"),
        (
            "format_version = 1",
            "format_version = 0",
            "format_version",
            "must be 1",
        ),
        (
            "format_version = 1",
            "format_version = \"1\"",
            "format_version",
            "must be 1",
        ),
        (
            "format_version = 1",
            "format_version = 1.0",
            "format_version",
            "must be 1",
        ),
        (
            "tags =",
            "zqx = 1\ntags =",
            "",
            "a field the format doesn't know",
        ),
        (
            "versions = [1]",
            "versions = [1]\nzqx = 1",
            "tools[1]",
            "a field the format doesn't know",
        ),
        (
            "below =",
            "zqx = 1\nbelow =",
            "skills[0]",
            "a field the format doesn't know",
        ),
        (
            "[[parts]]",
            "[[parts]]\nzqx = 1",
            "parts[0]",
            "a field the format doesn't know",
        ),
    ]);
}

/// Whatever else is in the folder: what we would call broken may be right in the newer format.
#[test]
fn a_newer_format_is_called_newer_whatever_else_there_is() {
    let toml = |c: &Copy, more: &str| {
        let newer = format!("format_version = 2\n{more}");
        c.edit("skill.toml", "format_version = 1", &newer);
    };
    let json = |c: &Copy, more: &str| {
        let newer = format!("{more}\"format_version\": 2");
        c.edit("licenses.json", "\"format_version\": 1", &newer);
    };
    let newer = |change: &dyn Fn(&Copy), file: &str, line: usize| {
        let copy = Copy::new();
        change(&copy);
        for read in [Package::read_folder, Package::read_copy] {
            let refused = read(&copy.path()).unwrap_err();
            assert_eq!(refused.reason, Reason::NewerFormat, "{refused}");
            assert_eq!(
                refused.to_string(),
                format!(
                    "{file}, line {line}, `format_version`: is newer than this BetterStudio \
                     reads: update BetterStudio"
                )
            );
            let details = refused.to_operation_error().details.unwrap();
            assert_eq!(details["reason"], "newer_format");
        }
    };
    let extras: &[&dyn Fn(&Copy)] = &[
        &|_| {},
        &|c| {
            c.write("pic.png", b"\x89PNG\xff\0");
        },
        &|c| {
            c.write("Odd Name/.x", "");
        },
        &|c| {
            c.remove("licenses.json");
        },
        &|c| {
            c.remove("SKILL.md");
        },
        &|c| {
            c.write("SKILL.md", b"\xff");
        },
        &|c| {
            c.write("SKILL.md", "x".repeat(200_000));
        },
        &|c| {
            c.write("licenses.json", "not JSON");
        },
        &|c| {
            c.add("skill.toml", "# \u{202e}\u{1f468}\u{200d}\n");
        },
        &|c| {
            c.write("skill.toml", c.text("skill.toml").replace('\n', "\r\n"));
        },
        &|c| {
            // Within the limit only once its lines end in a plain line feed.
            let long = c.text("skill.toml") + &"\n".repeat(60_000);
            c.write("skill.toml", long.replace('\n', "\r\n"));
        },
        &|c| {
            c.write("skill.toml", "format_version = 2");
        },
        &|c| {
            let text = c.text("skill.toml");
            let room = 64 * 1024 - text.len() - 1;
            c.write("skill.toml", format!("{text}#{}", "x".repeat(room)));
        },
        &|c| {
            for n in 0..200 {
                c.write(&format!("many/{n}.md"), "");
            }
        },
    ];
    for extra in extras {
        let change = |c: &Copy| {
            toml(c, "zqx = [1.5, { a = 2026-12-23 }]");
            extra(c);
        };
        newer(&change, "skill.toml", 1);
    }
    newer(&|c| json(c, "\"zqx\": null,\n"), "licenses.json", 3);
    newer(
        &|c| {
            json(c, "");
            c.write("pic.png", "");
        },
        "licenses.json",
        2,
    );

    // A file that can't be taken apart, or is over its limit, says nothing about its format.
    let broken = |change: &dyn Fn(&Copy)| {
        let copy = Copy::new();
        change(&copy);
        let refused = copy.read().unwrap_err();
        assert_eq!(refused.reason, Reason::Broken, "{refused}");
    };
    broken(&|c| toml(c, "zqx"));
    broken(&|c| toml(c, "format_version = 2"));
    broken(&|c| toml(c, &format!("# {}", "x".repeat(64 * 1024))));
    broken(&|c| json(c, "\"format_version\": 2, "));
}

#[test]
fn every_field_is_required() {
    let package = Copy::new();
    let toml = package.text("skill.toml");
    let mut seen = 0;
    let mut table = String::new();
    let mut nth = std::collections::BTreeMap::new();
    for (at, line) in toml.lines().enumerate() {
        if let Some(name) = line.strip_prefix("[[") {
            let name = name.trim_end_matches("]]");
            let n = nth
                .entry(name.to_owned())
                .and_modify(|n| *n += 1)
                .or_insert(0);
            table = format!("{name}[{n}].");
        }
        let Some((field, _)) = line.split_once(" = ") else {
            continue;
        };
        let without: Vec<_> = toml
            .lines()
            .enumerate()
            .filter(|(n, _)| *n != at)
            .map(|(_, l)| l)
            .collect();
        let without = without.join("\n");
        let field = format!("{table}{field}");
        refuse_each(&[(
            &|c| {
                c.write("skill.toml", &without);
            },
            "skill.toml",
            &field,
            "is missing",
        )]);
        seen += 1;
    }
    assert_eq!(seen, 14 + 2 * 3 + 4 + 7 * 4);
    refuse_each(&[(
        &|c| {
            let text = c.text("skill.toml");
            c.write("skill.toml", &text[..text.find("[[parts]]").unwrap()]);
        },
        "skill.toml",
        "parts",
        "is missing",
    )]);
    refuse_json(&[
        (
            "\"id\": \"made-up-source\",",
            "",
            "sources[0].id",
            "is missing",
        ),
        (
            "\"title\": \"A made-up source\",",
            "",
            "sources[0].title",
            "is missing",
        ),
        (
            "\"link\": \"https://example.com/made-up\",",
            "",
            "sources[0].link",
            "is missing",
        ),
        (
            "\"license\": \"MIT\",",
            "",
            "sources[0].license",
            "is missing",
        ),
        ("\"credit\"", "\"zqx\"", "sources[0].credit", "is missing"),
        ("\"format_version\": 1,", "", "format_version", "is missing"),
    ]);
    refuse_each(&[(
        &|c| {
            c.write("licenses.json", "{\"format_version\":1}");
        },
        "licenses.json",
        "sources",
        "is missing",
    )]);
}

#[test]
fn values_of_the_wrong_form() {
    refuse_toml(&[
        ("\"full-fixture\"", "\"Zqx\"", "id", "a skill's ID"),
        ("\"full-fixture\"", "\"con\"", "id", "a skill's ID"),
        ("\"full-fixture\"", "\"../zqx\"", "id", "a skill's ID"),
        ("\"full-fixture\"", "7", "id", "a skill's ID"),
        ("\"1.4.0\"", "\"1.4\"", "version", "a version such as"),
        ("\"1.4.0\"", "\"1.04.0\"", "version", "a version such as"),
        (
            "\"preview\"",
            "\"zqx\"",
            "status",
            "`candidate`, `preview` or `stable`",
        ),
        (
            "\"Only in BetterStudio's own tests.\"",
            "\"\"",
            "use_when",
            "is blank",
        ),
        (
            "\"Only in BetterStudio's own tests.\"",
            "\"  \"",
            "use_when",
            "is blank",
        ),
        (
            "\"Only in BetterStudio's own tests.\"",
            "[\"zqx\"]",
            "use_when",
            "must be text",
        ),
        (
            "\"Only in BetterStudio's own tests.\"",
            "2026-12-23",
            "use_when",
            "must be text",
        ),
        ("[\"fixture\",", "[\"Zqx\",", "tags[0]", "a word of"),
        ("[\"fixture\",", "[\"\",", "tags[0]", "a word of"),
        (
            "[\"fixture\", \"test-only\", \"3d\"]",
            "\"zqx\"",
            "tags",
            "must be a list",
        ),
        (
            "\"3d\"]",
            "\"3d\",\"a\",\"b\",\"c\",\"d\",\"e\",\"f\"]",
            "tags",
            "more than 8",
        ),
        (
            "[\"blender\"]",
            "[\"Zqx\"]",
            "requires[0]",
            "a name of 1 to 64",
        ),
        (
            "[\"studio\"]",
            "[\"a.b\"]",
            "optional[0]",
            "a name of 1 to 64",
        ),
        (
            "[\"saved_answers\"]",
            "[\"saved_answers\", \"a b\"]",
            "changes[1]",
            "a name of 1 to 64",
        ),
        (
            "[\"other-fixture\"]",
            "[\"zqx_\"]",
            "conflicts[0]",
            "a skill's ID",
        ),
        (
            "[\"studio.read\"]",
            "[\"zqx\"]",
            "mentions[0]",
            "the name of an operation",
        ),
        (
            "\"mesh.inspect\"",
            "\"Mesh.inspect\"",
            "tools[0].name",
            "the name of an operation",
        ),
        (
            "[1, 2]",
            "[1, 0]",
            "tools[0].versions[1]",
            "a whole number from 1",
        ),
        (
            "[1, 2]",
            "[1, -1]",
            "tools[0].versions[1]",
            "a whole number from 1",
        ),
        (
            "[1, 2]",
            "[1, 4294967296]",
            "tools[0].versions[1]",
            "a whole number from 1",
        ),
        (
            "[1, 2]",
            "[99999999999999999999]",
            "tools[0].versions[0]",
            "a whole number from 1",
        ),
        ("[1, 2]", "[]", "tools[0].versions", "at least one version"),
        (
            "optional = false",
            "optional = \"zqx\"",
            "tools[0].optional",
            "true or false",
        ),
        (
            "\"0.1.0\"",
            "\"zqx\"",
            "skills[0].from",
            "a version such as",
        ),
        (
            "\"0.2.0\"",
            "\"0.1.0\"",
            "skills[0].below",
            "later than `from`",
        ),
        (
            "\"knowledge\"",
            "\"zqx\"",
            "parts[2].kind",
            "must be `entry`",
        ),
        (
            "sources = [\"made-up-source\"]",
            "sources = [\"Zqx\"]",
            "parts[1].sources[0]",
            "a skill's ID",
        ),
    ]);
    let long = "a".repeat(64);
    refuse_toml(&[
        (
            "[\"blender\"]",
            &format!("[\"blender\", \"a{long}\"]"),
            "requires[1]",
            "a name of 1 to 64",
        ),
        (
            "[\"fixture\",",
            &format!("[\"{}\",", &long[..41]),
            "tags[0]",
            "a word of",
        ),
        (
            "[\"blender\"]",
            &format!("[{}]", "\"x\",".repeat(101)),
            "requires",
            "more than 100 entries",
        ),
    ]);
}

#[test]
fn a_path_that_leaves_the_package_or_isnt_one() {
    for path in [
        "../zqx.md",
        "knowledge/../../zqx.md",
        "/etc/zqx.md",
        "C:/zqx.md",
        "C:\\\\zqx.md",
        "\\\\\\\\zqx\\\\a.md",
        "./zqx.md",
        "knowledge//zqx.md",
        "con.md",
        "zqx.md.",
        "ZQX.md",
        "zqx.py",
        "",
    ] {
        let path = format!("\"{path}\"");
        refuse_toml(&[(
            "\"knowledge/facts.csv\"",
            &path,
            "parts[2].path",
            "isn't a path a package can have",
        )]);
        refuse_json(&[(
            "\"notices/made-up.txt\"",
            &path,
            "sources[0].notice",
            "isn't a path a package can have",
        )]);
    }
    refuse_toml(&[(
        "\"knowledge/facts.csv\"",
        "7",
        "parts[2].path",
        "a file's path",
    )]);
}

#[test]
fn fields_that_contradict_each_other() {
    refuse_toml(&[
        (
            "\"test-only\"",
            "\"fixture\"",
            "tags[1]",
            "the same as an earlier entry",
        ),
        (
            "[\"blender\"]",
            "[\"blender\", \"blender\"]",
            "requires[1]",
            "the same as an earlier entry",
        ),
        (
            "[1, 2]",
            "[1, 1]",
            "tools[0].versions[1]",
            "the same as an earlier entry",
        ),
        (
            "\"studio.look\"",
            "\"mesh.inspect\"",
            "tools[1].name",
            "the same as an earlier entry",
        ),
        (
            "\"workflows/one.md\"",
            "\"SKILL.md\"",
            "parts[1].path",
            "the same as an earlier entry",
        ),
        (
            "[\"studio\"]",
            "[\"studio\", \"blender\"]",
            "optional[1]",
            "in `requires` too",
        ),
        (
            "[\"other-fixture\"]",
            "[\"full-fixture\"]",
            "conflicts[0]",
            "the skill itself",
        ),
        (
            "[\"other-fixture\"]",
            "[\"small-fixture\"]",
            "conflicts[0]",
            "in `skills` too",
        ),
        (
            "\"small-fixture\"",
            "\"full-fixture\"",
            "skills[0].id",
            "the skill itself",
        ),
        (
            "[\"studio.read\"]",
            "[\"studio.read\", \"mesh.inspect\"]",
            "mentions[1]",
            "in `tools` too",
        ),
        (
            "kind = \"entry\"",
            "kind = \"workflow\"",
            "parts[0].kind",
            "only for it",
        ),
        (
            "kind = \"workflow\"",
            "kind = \"entry\"",
            "parts[1].kind",
            "only for it",
        ),
        (
            "\"SKILL.md\"",
            "\"main.md\"",
            "parts",
            "must list the entry page",
        ),
        (
            "\"knowledge/facts.csv\"",
            "\"skill.toml\"",
            "parts[2].path",
            "isn't a part",
        ),
        (
            "\"knowledge/facts.csv\"",
            "\"licenses.json\"",
            "parts[2].path",
            "isn't a part",
        ),
        (
            "[[skills]]",
            "[[skills]]\nid = \"small-fixture\"\nfrom = \"0.0.1\"\nbelow = \"9.0.0\"\noptional = true\n[[skills]]",
            "skills[1].id",
            "the same as an earlier entry",
        ),
    ]);
}

/// Each finding of a package with several faults, in order.
fn places(change: &dyn Fn(&Copy)) -> Vec<(String, usize, String)> {
    let copy = Copy::new();
    change(&copy);
    let refused = copy.read().unwrap_err();
    assert!(!refused.to_string().contains(SECRET), "{refused}");
    let place = |f: &betterstudio_skill_package::Finding| {
        let field = f.field.clone().unwrap_or_default();
        (field, f.line.unwrap_or_default(), f.message.clone())
    };
    refused.findings.iter().map(place).collect()
}

/// An entry that can't be read doesn't shift the ones after it, and nothing seems missing or
/// contradictory because of it.
#[test]
fn two_faults_are_each_given_where_they_are() {
    let given = |found: Vec<(String, usize, String)>| -> Vec<_> {
        (found.into_iter().map(|(field, line, _)| (field, line))).collect()
    };
    let at = |field: &str, line| (field.to_owned(), line);
    // The entry page's own entry, and the one after it.
    let found = places(&|c| {
        c.edit("skill.toml", "Where to start.", "zqx <!--").edit(
            "skill.toml",
            "\"workflow\"",
            "\"zqx\"",
        );
    });
    assert_eq!(
        given(found),
        [at("parts[0].summary", 35), at("parts[1].kind", 40)]
    );
    // A fault in a list, and a later contradiction that is only looked for once the list is read.
    let found = places(&|c| {
        c.edit("skill.toml", "\"mesh.inspect\"", "\"Zqx\"").edit(
            "skill.toml",
            "\"small-fixture\"",
            "\"full-fixture\"",
        );
    });
    assert_eq!(given(found), [at("tools[0].name", 17)]);
    // Every version unreadable isn't no version.
    let found = places(&|c| {
        c.edit("skill.toml", "[1, 2]", "[0, \"zqx\"]");
    });
    let versions = [
        at("tools[0].versions[0]", 18),
        at("tools[0].versions[1]", 18),
    ];
    assert_eq!(given(found), versions);
    // A repeat after an entry that can't be read.
    let found = places(&|c| {
        c.edit(
            "skill.toml",
            "[\"blender\"]",
            "[\n\"Zqx\",\n\"blender\",\n\"blender\"]",
        );
    });
    assert_eq!(given(found), [at("requires[0]", 11), at("requires[2]", 13)]);
    // The same in `licenses.json`: the second of three can't be read.
    let found = places(&|c| {
        let text = c.text("licenses.json");
        let (from, to) = (text.find("    {").unwrap(), text.find("  ]").unwrap());
        let entry = text[from..to].trim_end();
        let bad = entry.replace("\"MIT\"", "\"zqx zqx\"");
        let three = format!(
            "{}{entry},\n{bad},\n{entry}\n{}",
            &text[..from],
            &text[to..]
        );
        c.write("licenses.json", three);
    });
    let both = [at("sources[1].license", 16), at("sources[2].id", 21)];
    assert_eq!(given(found), both);
}

/// A source spelled wrong in `skill.toml` is named there too, not only as one that nobody uses: the
/// right entry could be deleted for that.
#[test]
fn a_source_spelled_wrong_is_given_in_both_files() {
    let found = places(&|c| {
        let toml = c.text("skill.toml");
        c.write(
            "skill.toml",
            toml.replace("made-up-source\"", "made-up-zqx\""),
        );
    });
    let fields: Vec<_> = found.iter().map(|(field, ..)| &field[..]).collect();
    let wrong = [
        "parts[1].sources[0]",
        "parts[6].sources[0]",
        "sources[0].id",
    ];
    assert_eq!(fields, wrong);
}

/// Every kind of finding about a field has the line the field is on.
#[test]
fn every_finding_about_a_field_has_its_line() {
    let line = |change: &dyn Fn(&Copy), field: &str, line: usize| {
        let copy = Copy::new();
        change(&copy);
        let refused = copy.check().unwrap_err();
        let hit = (refused.findings.iter())
            .any(|f| f.field.as_deref().unwrap_or_default() == field && f.line == Some(line));
        assert!(hit, "{field}, line {line}: {refused}");
    };
    let toml = |from: &str, to: &str, field: &str, at: usize| {
        line(
            &|c| {
                c.edit("skill.toml", from, to);
            },
            field,
            at,
        );
    };
    let json = |from: &str, to: &str, field: &str, at: usize| {
        line(
            &|c| {
                c.edit("licenses.json", from, to);
            },
            field,
            at,
        );
    };
    // A field that isn't in the format has the line of its name, and a missing one the line of its
    // table.
    toml("tags =", "\n\nzqx = [\n1]\ntags =", "", 11);
    toml("below =", "zqx.zqx = 1\nbelow =", "skills[0]", 29);
    toml("versions = [1]\n", "", "tools[1].versions", 21);
    // Of a list over several lines, the entry's own.
    toml("[1, 2]", "[\n1,\n\n0]", "tools[0].versions[1]", 21);
    toml("\"studio.look\"", "\"mesh.inspect\"", "tools[1].name", 22);
    toml(
        "\"notices/made-up.txt\"",
        "\"skill.toml\"",
        "parts[6].path",
        69,
    );
    line(
        &|c| {
            let toml = c.text("skill.toml");
            let (from, to) = (toml.find("[[skills]]"), toml.find("[[parts]]"));
            let toml = format!("{}{}", &toml[..from.unwrap()], &toml[to.unwrap()..]);
            let skills = "skills = [\n{ id = \"zqx-b\",\n from = \"0.1.0\", below = \"0.2.0\",\n \
                          optional = true },\n{\n\n id = \"zqx-c\" }]\nmentions =";
            c.write("skill.toml", toml.replace("mentions =", skills));
        },
        "skills[1].from",
        18,
    );
    // A fault in the writing itself.
    toml("tags = [", "tags = [,", "", 9);
    toml("\"small-fixture\"", "\"small-fixture", "", 27);
    // Found after the reading: a file that isn't there, a limit, and a tool.
    toml(
        "\"knowledge/facts.csv\"",
        "\"zqx.csv\"",
        "parts[2].path",
        45,
    );
    toml("Two facts.", &"zqx.".repeat(30), "parts[2].summary", 47);
    toml("[\"blender\"]", "[]", "tools[0].name", 17);

    json("\"MIT\"", "\"\"", "sources[0].license", 8);
    json("\"MIT\"", "\n\n7", "sources[0].license", 8);
    json("\"link\"", "\"zqx\": [\n], \"link\"", "sources[0]", 7);
    json("\"link\"", "\"zqx\"", "sources[0].link", 4);
    json("\"sources\": [", "\"sources\": [\n7,", "sources[0]", 4);
    json("\"sources\": [", "\"sources\": [\n7\n,", "sources[0]", 4);
    json("Based on", &"zqx.".repeat(120), "sources[0].credit", 9);
    json(
        "\"notices/made-up.txt\"",
        "\"SKILL.md\"",
        "sources[0].notice",
        10,
    );
    json(
        "\"format_version\": 1",
        "\"format_version\": 0",
        "format_version",
        2,
    );
    json("{\n", "{\n\n\"zqx\": 1,\n", "", 3);
    json("\"MIT\"", "MIT", "", 8);
    json("\"license\"", "\"link\": \"zqx\", \"license\"", "", 8);
}

#[test]
fn sources_and_licenses() {
    let two = |c: &Copy| {
        let text = c.text("licenses.json");
        let (from, to) = (text.find("    {").unwrap(), text.find("  ]").unwrap());
        let entry = text[from..to].trim_end().to_owned();
        c.write(
            "licenses.json",
            format!("{}{entry},\n{}", &text[..from], &text[from..]),
        );
    };
    refuse_each(&[
        (
            &|c| {
                c.write("licenses.json", "{\"format_version\":1,\"sources\":[]}");
            },
            "skill.toml",
            "parts[1].sources[0]",
            "no entry in `licenses.json`",
        ),
        (
            &|c| {
                c.write("licenses.json", "zqx");
            },
            "licenses.json",
            "",
            "isn't valid JSON",
        ),
        (
            &|c| {
                c.write("licenses.json", "[]");
            },
            "licenses.json",
            "",
            "must be a table",
        ),
        (
            &|c| {
                c.write("licenses.json", "[".repeat(60_000));
            },
            "licenses.json",
            "",
            "isn't valid JSON",
        ),
        (
            &|c| {
                let toml = c.text("skill.toml");
                c.write("skill.toml", toml.replace("[\"made-up-source\"]", "[]"));
            },
            "licenses.json",
            "sources[0].id",
            "no part names",
        ),
        (
            &two,
            "licenses.json",
            "sources[1].id",
            "the same as an earlier entry",
        ),
    ]);
    let link_of = |chars: usize| format!("\"https://{}\"", "a".repeat(chars - 8));
    let long = link_of(301);
    let link = "\"https://example.com/made-up\"";
    refuse_json(&[
        (
            "\"license\"",
            "\"license\": \"zqx\", \"license\"",
            "",
            "the same name twice",
        ),
        (
            "\"license\"",
            "\"zqx\": 1, \"license\"",
            "sources[0]",
            "a field the format doesn't know",
        ),
        (
            "\"format_version\"",
            "\"zqx\": 1, \"format_version\"",
            "",
            "a field the format doesn't know",
        ),
        (
            "\"made-up-source\"",
            "\"Zqx\"",
            "sources[0].id",
            "a skill's ID",
        ),
        (
            link,
            "\"http://zqx.example\"",
            "sources[0].link",
            "must start with",
        ),
        (link, "\"https://\"", "sources[0].link", "must start with"),
        (
            link,
            "\"https://zqx example\"",
            "sources[0].link",
            "must start with",
        ),
        (
            link,
            "\"https://zqxé\"",
            "sources[0].link",
            "must start with",
        ),
        (link, &long, "sources[0].link", "at most 300"),
        (
            "\"MIT\"",
            "\"zqx zqx\"",
            "sources[0].license",
            "one SPDX name",
        ),
        ("\"MIT\"", "\"\"", "sources[0].license", "one SPDX name"),
        (
            "\"MIT\"",
            &format!("\"{}\"", "a".repeat(65)),
            "sources[0].license",
            "1 to 64 of",
        ),
        (
            "\"notices/made-up.txt\"",
            "\"notices/zqx.txt\"",
            "sources[0].notice",
            "kind is `notice`",
        ),
        (
            "\"notices/made-up.txt\"",
            "\"workflows/one.md\"",
            "sources[0].notice",
            "kind is `notice`",
        ),
        (
            "\"notices/made-up.txt\"",
            "null",
            "sources[0].notice",
            "a file's path",
        ),
    ]);
    // The longest of each are fine.
    let copy = Copy::new();
    copy.edit("licenses.json", link, &link_of(300)).edit(
        "licenses.json",
        "\"MIT\"",
        &format!("\"{}\"", "a".repeat(64)),
    );
    copy.read().unwrap();
}

#[test]
fn pages_and_texts_over_their_limits() {
    let over = "zqx.".repeat(30);
    let page = |tokens: usize| ".".repeat(tokens + 1);
    refuse_toml(&[
        ("Only in", &over, "use_when", "may have at most 40"),
        ("Always,", &over, "not_when", "may have at most 60"),
        ("Has every", &over, "description", "may have at most 60"),
        ("Nothing, in", &over, "outputs", "may have at most 60"),
        (
            "Where to start.",
            &over,
            "parts[0].summary",
            "may have at most 30",
        ),
    ]);
    refuse_json(&[
        (
            "A made-up",
            &over,
            "sources[0].title",
            "may have at most 60",
        ),
        (
            "Based on",
            &over.repeat(4),
            "sources[0].credit",
            "may have at most 200",
        ),
    ]);
    refuse_each(&[
        (
            &|c| {
                c.add("SKILL.md", &page(1700));
            },
            "SKILL.md",
            "",
            "may have at most 1700",
        ),
        (
            &|c| {
                c.add("workflows/one.md", &page(1500));
            },
            "workflows/one.md",
            "",
            "may have at most 1500",
        ),
        (
            &|c| {
                c.write("knowledge/facts.csv", page(2500));
            },
            "knowledge/facts.csv",
            "",
            "is about 2501 tokens",
        ),
        (
            &|c| {
                c.write("examples/hello.luau", page(2500));
            },
            "examples/hello.luau",
            "",
            "may have at most 2500",
        ),
        (
            &|c| {
                c.write("templates/report.json", page(2500));
            },
            "templates/report.json",
            "",
            "may have at most 2500",
        ),
        (
            &|c| {
                c.write("notices/made-up.txt", page(2500));
            },
            "notices/made-up.txt",
            "",
            "may have at most 2500",
        ),
    ]);
}

#[test]
fn an_entry_page_without_its_headings() {
    let page = |from: &'static str, to: &'static str| {
        move |c: &Copy| {
            c.edit("SKILL.md", from, to);
        }
    };
    refuse_each(&[
        (
            &page("## Steps", "```\n## Steps\n```"),
            "SKILL.md",
            "",
            "only where it is no heading",
        ),
        (
            &page("## Steps", "<!--\n## Steps\n-->"),
            "SKILL.md",
            "",
            "only where it is no heading",
        ),
        (
            &page("## Done when", "## Zqx"),
            "SKILL.md",
            "",
            "no heading `## Done when`",
        ),
        (
            &page("## Steps", "### Steps"),
            "SKILL.md",
            "",
            "no heading `## Steps`",
        ),
        (
            &page("## Steps", "## steps"),
            "SKILL.md",
            "",
            "no heading `## Steps`",
        ),
        (
            &page("## Steps", "## Steps\n## Steps"),
            "SKILL.md",
            "",
            "a second time",
        ),
        (
            &|c| {
                c.edit("SKILL.md", "## When to use", "## X").edit(
                    "SKILL.md",
                    "## Steps",
                    "## When to use",
                );
                c.edit("SKILL.md", "## X", "## Steps");
            },
            "SKILL.md",
            "",
            "the order is",
        ),
    ]);
    // The line is that of the heading that is there twice or in the wrong place.
    let lines = |from: &'static str, to: &'static str| -> Vec<_> {
        let copy = Copy::new();
        copy.edit("SKILL.md", from, to);
        let refused = copy.check().unwrap_err();
        refused.findings.iter().map(|f| f.line).collect()
    };
    assert_eq!(lines("## Steps", "## Steps\n\n## Steps"), [Some(18)]);
    assert_eq!(lines("# Full", "## Done when\n# Full"), [Some(27)]);
    assert_eq!(
        lines("## Before you start", "## Steps\n## Before you start"),
        [Some(17)]
    );
    // A code block may start on a list's line, and the headings after it still count.
    for before in [
        "1. ```sh\n   ls\n   ```\n",
        "- ~~~\n  ls\n  ~~~\n",
        "1. a\n\n    ```\n    ls\n   ```\n",
        "- ```\n  ls\n",
    ] {
        let copy = Copy::new();
        copy.edit("SKILL.md", "## Steps", &format!("{before}\n## Steps"));
        assert_eq!(copy.check(), Ok(vec![]), "{before}");
    }
    // One that is only in a block says so, with its line.
    let copy = Copy::new();
    copy.edit("SKILL.md", "## Steps", "```\n## Steps");
    let refused = copy.check().unwrap_err();
    assert_eq!(refused.findings[0].line, Some(17));
    let says = "has `## Steps` only where it is no heading";
    assert!(refused.to_string().contains(says), "{refused}");
    // So does one straight under HTML, and the way out it names works.
    let copy = Copy::new();
    copy.edit("SKILL.md", "## Steps", "</details>\n## Steps");
    let refused = copy.check().unwrap_err().to_string();
    assert!(
        refused.contains("leave an empty line above it"),
        "{refused}"
    );
    copy.edit("SKILL.md", "</details>\n", "</details>\n\n");
    assert_eq!(copy.check(), Ok(vec![]));
    // An example of a page inside the page counts for nothing.
    let copy = Copy::new();
    copy.edit(
        "SKILL.md",
        "## Steps",
        "```md\n## Steps\n## Done when\n```\n<!-- ## Steps -->\n\n## Steps",
    );
    assert_eq!(copy.check(), Ok(vec![]));
}

#[test]
fn tools_and_operations_that_arent_declared_right() {
    refuse_each(&[
        (
            &|c| {
                c.add("workflows/one.md", "Run `sync.status`.\n");
            },
            "workflows/one.md",
            "",
            "names `sync.status`",
        ),
        (
            &|c| {
                c.add("examples/hello.luau", "-- sync.status\n");
            },
            "examples/hello.luau",
            "",
            "names `sync.status`",
        ),
        (
            &|c| {
                c.edit("skill.toml", "[\"studio.read\"]", "[]");
            },
            "SKILL.md",
            "",
            "names `studio.read`",
        ),
        (
            &|c| {
                c.edit("SKILL.md", "`studio.look`", "it");
            },
            "skill.toml",
            "tools[1].name",
            "isn't named in any part",
        ),
        (
            &|c| {
                c.edit("skill.toml", "[\"studio.read\"]", "[]").edit(
                    "skill.toml",
                    "studio.look",
                    "studio.read",
                );
                c.edit("SKILL.md", "studio.look", "studio.read");
            },
            "skill.toml",
            "tools[1].name",
            "isn't a tool",
        ),
        (
            &|c| {
                c.edit("skill.toml", "[\"blender\"]", "[]");
            },
            "skill.toml",
            "tools[0].name",
            "isn't in `requires`",
        ),
        // A required tool's need can't be an optional one.
        (
            &|c| {
                c.edit("skill.toml", "[\"studio\"]", "[\"studio\", \"blender\"]")
                    .edit("skill.toml", "[\"blender\"]", "[]");
            },
            "skill.toml",
            "tools[0].name",
            "isn't in `requires`",
        ),
        (
            &|c| {
                c.edit("skill.toml", "[\"studio\"]", "[]");
            },
            "skill.toml",
            "tools[1].name",
            "neither `requires` nor `optional`",
        ),
        (
            &|c| {
                c.edit("skill.toml", "[\"saved_answers\"]", "[]");
            },
            "skill.toml",
            "tools[1].name",
            "isn't in `changes`",
        ),
    ]);
    // A listed version is checked even when a later one needs less.
    let copy = Copy::new();
    let tool = |version, needs: &[&str]| operation("mesh.inspect", version, Some((needs, &[])));
    let both = [tool(1, &["blender", "gpu"]), tool(2, &["blender"])];
    let refused = copy.read().unwrap().check(&both).unwrap_err().to_string();
    assert!(refused.contains("needs `gpu`"), "{refused}");
    // The page's line is given.
    copy.add("workflows/one.md", "sync.status\n");
    let refused = copy.read().unwrap().check(&operations()).unwrap_err();
    assert_eq!(refused.findings[0].line, Some(5));
}

/// The rules for a version that is new never stop reading one a lock file already names.
#[test]
fn what_only_a_new_version_must_pass_doesnt_stop_the_reading() {
    let copy = Copy::new();
    copy.add("workflows/one.md", &(".".repeat(1600) + "sync.status"));
    copy.edit("SKILL.md", "## Steps", "## Other");
    assert!(copy.read().is_ok());
    assert!(copy.check().is_err());
}

#[test]
fn many_faults_are_counted_and_not_all_shown() {
    let copy = Copy::new();
    for n in 0..30 {
        copy.write(&format!("extra/{n}.md"), "");
    }
    let refused = copy.read().unwrap_err();
    assert_eq!((refused.findings.len(), refused.more), (20, 10));
    assert!(refused.to_string().ends_with("and 10 more"));
}

#[test]
fn a_field_is_named_with_its_line() {
    let copy = Copy::new();
    copy.edit("skill.toml", "\"0.2.0\"", "\"zqx\"");
    let refused = copy.read().unwrap_err();
    let line = copy
        .text("skill.toml")
        .lines()
        .position(|line| line.contains("zqx"))
        .unwrap()
        + 1;
    assert!(refused.to_string().starts_with(&format!(
        "skill.toml, line {line}, `skills[0].below`: must be"
    )));
}
