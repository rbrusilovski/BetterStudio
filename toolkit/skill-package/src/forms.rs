//! The fixed forms of the format's names.

use std::fmt;

use crate::ENTRY_FILE;

/// A skill's ID: 2 to 40 of `a-z 0-9 -`, starting with a letter, with no `--`, no `-` at the end,
/// and no Windows device name. So it is safe as a file name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SkillId(String);

impl SkillId {
    /// Checks the form.
    pub fn parse(value: &str) -> Option<Self> {
        let ok = (2..=40).contains(&value.len())
            && value.starts_with(|c: char| c.is_ascii_lowercase())
            && is_word(value)
            && !value.contains("--")
            && !value.ends_with('-')
            && !is_device_name(value);
        ok.then(|| Self(value.to_owned()))
    }

    /// The ID as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SkillId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A skill's version: three whole numbers from 0 to 99999, compared from the left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SkillVersion([u32; 3]);

impl SkillVersion {
    /// Checks the form, such as `1.4.0`. Extra zeros in front are refused.
    pub fn parse(value: &str) -> Option<Self> {
        let mut numbers = value.split('.').map(|part| {
            let ok = (1..=5).contains(&part.len())
                && part.bytes().all(|b| b.is_ascii_digit())
                && (part == "0" || !part.starts_with('0'));
            ok.then(|| part.parse().ok()).flatten()
        });
        let version = [numbers.next()??, numbers.next()??, numbers.next()??];
        numbers.next().is_none().then_some(Self(version))
    }
}

impl fmt::Display for SkillVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// One or more of `a-z 0-9 -`: a tag's characters.
pub(crate) fn is_word(value: &str) -> bool {
    let ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    !value.is_empty() && value.bytes().all(ok)
}

/// 64 of `0-9 a-f`.
pub(crate) fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A name Windows keeps for itself, also with an ending (`con.md`). `value` has no capitals.
fn is_device_name(value: &str) -> bool {
    let stem = value.split('.').next().unwrap_or(value);
    match stem.strip_prefix("com").or(stem.strip_prefix("lpt")) {
        Some(digit) => digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit(),
        None => matches!(stem, "con" | "prn" | "aux" | "nul"),
    }
}

/// The longest path in a package, in characters.
pub(crate) const MOST_PATH_CHARS: usize = 80;

const ENDINGS: [&str; 6] = [".md", ".toml", ".json", ".csv", ".txt", ".luau"];

/// What is wrong with a file's path in a package, if anything.
pub(crate) fn path_problem(path: &str) -> Option<&'static str> {
    if path == ENTRY_FILE {
        return None;
    }
    if path.chars().count() > MOST_PATH_CHARS {
        return Some("the path is over 80 characters");
    }
    for name in path.split('/') {
        if name.eq_ignore_ascii_case(ENTRY_FILE) {
            return Some(
                "only the entry page, `SKILL.md` in the package's own folder, may be called that",
            );
        }
        if name.bytes().any(|b| b.is_ascii_uppercase()) {
            return Some("the path has a capital letter, and only `SKILL.md` may");
        }
        let ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b);
        if !name.bytes().all(ok) {
            return Some(
                "each name in a path may only hold `a-z 0-9 - _ .`, with `/` between folders",
            );
        }
        if !name.starts_with(|c: char| c.is_ascii_alphanumeric()) {
            return Some("each name in a path must start with a letter or digit");
        }
        if name.ends_with('.') {
            return Some("a name in the path ends with a dot, which Windows can't hold");
        }
        if is_device_name(name) {
            return Some("the path has a name Windows keeps for itself, such as `con` or `nul`");
        }
    }
    if !ENDINGS.iter().any(|ending| path.ends_with(ending)) {
        return Some("only .md, .toml, .json, .csv, .txt and .luau files are allowed");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_ids() {
        let longest = "a".repeat(40);
        for good in [
            "ab",
            "mesh-check",
            "a1",
            "con-x",
            "com10",
            "console",
            &longest,
        ] {
            assert!(SkillId::parse(good).is_some(), "{good}");
        }
        let too_long = "a".repeat(41);
        for bad in [
            "", "a", &too_long, "1a", "-ab", "ab-", "a--b", "Ab", "a_b", "a.b", "a/b", "..",
            "ab\n", "añ", "con", "nul", "aux", "prn", "com1", "lpt9", "com0",
        ] {
            assert!(SkillId::parse(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn versions() {
        for good in ["0.0.0", "1.4.0", "99999.99999.99999", "10.20.30"] {
            assert_eq!(SkillVersion::parse(good).unwrap().to_string(), good);
        }
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.",
            ".1.2",
            "01.2.3",
            "1.00.3",
            "100000.0.0",
            "1.2.3-a",
            "+1.2.3",
            "1. 2.3",
            "1.2.3\n",
            "v1.2.3",
            "１.2.3",
        ] {
            assert!(SkillVersion::parse(bad).is_none(), "{bad:?}");
        }
        let v = |text| SkillVersion::parse(text).unwrap();
        assert!(v("1.10.0") > v("1.9.99999"));
        assert!(v("2.0.0") > v("1.99999.0"));
    }

    #[test]
    fn paths() {
        let longest = format!("{}/{}.md", "a".repeat(38), "b".repeat(38));
        assert_eq!(longest.len(), 80);
        for good in [
            "SKILL.md",
            "a.md",
            "knowledge/mesh-faults.md",
            "a/b/c_d.1.luau",
            "0/1.txt",
            "knowledge/skill.toml",
            "console/com10.md",
            &longest,
        ] {
            assert_eq!(path_problem(good), None, "{good}");
        }
        let too_long = format!("a{longest}");
        for bad in [
            "",
            "/a.md",
            "a//b.md",
            "a/",
            "../a.md",
            "a/../b.md",
            "./a.md",
            ".git/a.md",
            "a\\b.md",
            "c:/a.md",
            "C:\\a.md",
            "a.md:x.md",
            "-a.md",
            "_a.md",
            "a./b.md",
            "a.md.",
            "a.md ",
            " a.md",
            "a b.md",
            "A.md",
            "a/B/c.md",
            "Skill.md",
            "skill.md",
            "x/SKILL.md",
            "x/skill.md",
            "skill.md/a.md",
            "con.md",
            "nul/a.md",
            "a/com1.tar.md",
            "lpt0.md",
            "a",
            "a.exe",
            "a.py",
            "a.MD",
            "md",
            "é.md",
            "a\n.md",
            "a\0.md",
            &too_long,
        ] {
            assert!(path_problem(bad).is_some(), "{bad:?}");
        }
    }
}
