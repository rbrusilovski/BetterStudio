//! Every kind of bad package the format names: the good one with one change. Each refusal must name
//! the file and the field, and never repeat what the package says.

mod support;

use std::fs;

use betterstudio_protocol::ErrorCode;
use betterstudio_skill_package::{Package, Reason};
use support::{Copy, SECRET, operation, operations};

/// A change, the file and field its refusal must name, and words it must have.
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
            f.file.as_deref().unwrap_or_default() == *file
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

#[test]
fn files_a_package_cant_have() {
    refuse_each(&[
        (
            &|c| {
                c.write("run.sh", SECRET);
            },
            "run.sh",
            "",
            "only .md, .toml",
        ),
        (
            &|c| {
                c.write("a.exe", SECRET);
            },
            "a.exe",
            "",
            "only .md, .toml",
        ),
        (
            &|c| {
                c.write("noending", SECRET);
            },
            "noending",
            "",
            "only .md, .toml",
        ),
        (
            &|c| {
                c.write(".git/config.txt", SECRET);
            },
            ".git/config.txt",
            "",
            "start with a letter or digit",
        ),
        (
            &|c| {
                c.write(".DS_Store", SECRET);
            },
            ".DS_Store",
            "",
            "capital letter",
        ),
        (
            &|c| {
                c.write("Notes.md", SECRET);
            },
            "Notes.md",
            "",
            "capital letter",
        ),
        (
            &|c| {
                c.write("knowledge/skill.md", SECRET);
            },
            "knowledge/skill.md",
            "",
            "may be called that",
        ),
        (
            &|c| {
                c.write("a b.md", SECRET);
            },
            "a\\u{20}b.md",
            "",
            "may only hold",
        ),
        (
            &|c| {
                c.write("é.md", SECRET);
            },
            "\\u{e9}.md",
            "",
            "may only hold",
        ),
        (
            &|c| {
                c.write(&format!("{}/a.md", "x".repeat(77)), SECRET);
            },
            &format!("{}/a.md", "x".repeat(77)),
            "",
            "over 80 characters",
        ),
    ]);
}

/// Names that Windows itself won't write.
#[cfg(unix)]
#[test]
fn files_windows_cant_hold() {
    refuse_each(&[
        (
            &|c| {
                c.write("con.md", SECRET);
            },
            "con.md",
            "",
            "keeps for itself",
        ),
        (
            &|c| {
                c.write("nul/a.md", SECRET);
            },
            "nul/a.md",
            "",
            "keeps for itself",
        ),
        (
            &|c| {
                c.write("a./b.md", SECRET);
            },
            "a./b.md",
            "",
            "ends with a dot",
        ),
        (
            &|c| {
                c.write("a:b.md", SECRET);
            },
            "a:b.md",
            "",
            "may only hold",
        ),
        (
            &|c| {
                c.write("a\\b.md", SECRET);
            },
            "a\\b.md",
            "",
            "may only hold",
        ),
        (
            &|c| {
                c.write("a\n\u{1b}[2m.md", SECRET);
            },
            "a\\u{a}\\u{1b}[2m.md",
            "",
            "may only hold",
        ),
    ]);
}

/// Two names that differ only in capitals. Only some disks can hold both.
#[cfg(target_os = "linux")]
#[test]
fn names_that_differ_only_in_capitals() {
    refuse_each(&[
        (
            &|c| {
                c.write("skill.md", SECRET);
            },
            "skill.md",
            "",
            "may be called that",
        ),
        (
            &|c| {
                c.write("knowledge/Facts.csv", SECRET);
            },
            "knowledge/Facts.csv",
            "",
            "capital letter",
        ),
        (
            &|c| {
                c.write("Knowledge/facts.csv", SECRET);
            },
            "Knowledge/facts.csv",
            "",
            "capital letter",
        ),
    ]);
    use std::os::unix::ffi::OsStrExt;
    let copy = Copy::new();
    let name = std::ffi::OsStr::from_bytes(b"a\xff.md");
    fs::write(copy.path().join(name), "").unwrap();
    assert!(
        copy.read()
            .unwrap_err()
            .to_string()
            .contains("isn't Unicode text")
    );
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
            &|c| symlink("nowhere", c.path().join("gone.md")).unwrap(),
            "gone.md",
            "",
            "is a link",
        ),
        (
            &|c| symlink("/", c.path().join("root")).unwrap(),
            "root",
            "",
            "is a link",
        ),
        (
            &|c| symlink(".", c.path().join("knowledge/round")).unwrap(),
            "knowledge/round",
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
    assert!(refused.starts_with("round: is a link"), "{refused}");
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
    let copy = Copy::new();
    for n in 0..1500 {
        fs::create_dir_all(copy.path().join(format!("many/{n}"))).unwrap();
    }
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
                c.write("knowledge/facts.csv", "x".repeat(7501));
            },
            "knowledge/facts.csv",
            "",
            "over 7500 bytes",
        ),
        (
            &|c| {
                c.write("knowledge/facts.csv", "x".repeat(5_000_000));
            },
            "knowledge/facts.csv",
            "",
            "over 7500 bytes",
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

#[test]
fn a_newer_format_is_called_newer_whatever_else_it_has() {
    for (file, from, to) in [
        (
            "skill.toml",
            "format_version = 1",
            "format_version = 2\nzqx = 1",
        ),
        (
            "licenses.json",
            "\"format_version\": 1",
            "\"zqx\": 1, \"format_version\": 2",
        ),
    ] {
        let copy = Copy::new();
        copy.edit(file, from, to);
        let refused = copy.read().unwrap_err();
        assert_eq!(refused.reason, Reason::NewerFormat);
        assert_eq!(refused.findings.len(), 1);
        assert_eq!(refused.findings[0].file.as_deref(), Some(file));
        assert!(refused.to_string().contains("update BetterStudio"));
        assert_eq!(
            refused.to_operation_error().details.unwrap()["reason"],
            "newer_format"
        );
    }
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
    let long = format!("\"https://{}\"", "a".repeat(293));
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
