//! Which outside files BetterStudio may fetch: decision 0016's accepted rows as data, at exact
//! commits, in `knowledge/sources.json`.

use std::collections::BTreeSet;

use betterstudio_protocol::time::has_rfc3339_shape;
use serde::Deserialize;

use crate::error::{Error, ErrorKind, Result};

/// The pinned sources this build fetches.
const PINNED: &str = include_str!("../sources.json");

/// The engine reference's folder in the creator docs.
pub const ENGINE_FOLDER: &str = "content/en-us/reference/engine/";
/// The file that names the Studio build the engine reference is for.
pub const STUDIO_VERSION: &str = "content/en-us/reference/engine/STUDIO_VERSION";

/// The file types decision 0016's evidence accepts (importer rule 1), besides [`STUDIO_VERSION`].
const FILE_TYPES: [&str; 6] = ["md", "mdx", "yaml", "luau", "lua", "py"];

/// `sources.json`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sources {
    /// `1`.
    pub format: u32,
    /// Every repository fetched, in the order it is imported.
    pub repositories: Vec<Repository>,
    /// What an update may lose without counting as worse, because its source is right to have
    /// removed it ([`crate::worse`]).
    #[serde(default)]
    pub right_losses: RightLosses,
}

/// Losses that a person looked at, each as `betterstudio knowledge changes --all` writes it. They
/// stay when the pins move on: another computer may update from an older copy.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RightLosses {
    /// Names of the engine reference.
    pub names: BTreeSet<String>,
    /// Ids of pages.
    pub pages: BTreeSet<String>,
}

/// How a repository's files are read and credited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// Roblox's creator docs and engine reference (rows 1, 2, 3a and 3b).
    CreatorDocs,
    /// The Luau language docs (row 7).
    Luau,
    /// A skill Roblox published (row 10).
    RobloxSkills,
    /// Skills from the community (rows 11 to 13).
    CommunitySkills,
}

/// One accepted repository at one commit.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repository {
    /// Short name, the first part of its records' ids.
    pub id: String,
    /// `owner/name` on GitHub.
    pub name: String,
    /// The branch decision 0016 names, where the license is checked as it is today.
    pub branch: String,
    /// The exact commit fetched.
    pub commit: String,
    /// That commit's date, UTC.
    pub commit_date: String,
    /// [`files_digest`] of every file taken at that commit.
    pub files_sha256: String,
    /// How its files are read and credited.
    pub kind: SourceKind,
    /// Decision 0016's row, for a repository that has just one.
    #[serde(default)]
    pub row: Option<String>,
    /// The accepted folders. A `*` stands for the rest of one folder's name.
    pub folders: Vec<String>,
    /// Files, and folders ending in `/`, that decision 0016 leaves out.
    #[serde(default)]
    pub skip: Vec<String>,
    /// Files whose text sounds like a license but, once read, only mentions one.
    #[serde(default)]
    pub reviewed_notices: Vec<String>,
    /// The words after `Copyright (c)` in its MIT license.
    pub copyright: Vec<String>,
    /// A sentence its credit must also carry.
    #[serde(default)]
    pub also_credit: Option<String>,
    /// License files and their SHA-256 (0016's fingerprints).
    pub licenses: Vec<LicenseFile>,
    /// Sentences that must still be there, word for word.
    #[serde(default)]
    pub sentences: Vec<Sentence>,
}

/// A license file's fingerprint.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LicenseFile {
    /// Its path in the repository.
    pub path: String,
    /// The SHA-256 decision 0016 was accepted on.
    pub sha256: String,
}

/// A sentence decision 0016 rests on.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sentence {
    /// The file it is in.
    pub path: String,
    /// The sentence.
    pub text: String,
}

impl Sources {
    /// The sources this build was made with.
    pub fn pinned() -> Self {
        Self::parse(PINNED).expect("knowledge/sources.json is checked by a test")
    }

    /// Reads a `sources.json`, refusing one that could fetch something other than what it says.
    pub fn parse(text: &str) -> Result<Self> {
        let bad = |what: String| Error::new(ErrorKind::Unreadable, format!("sources.json: {what}"));
        let sources: Sources = serde_json::from_str(text).map_err(|err| bad(err.to_string()))?;
        if sources.format != 1 {
            return Err(bad(format!("format {} isn't 1", sources.format)));
        }
        for (n, repo) in sources.repositories.iter().enumerate() {
            let hex = |text: &str, len| text.len() == len && text.bytes().all(is_lower_hex);
            let name_ok = repo.name.split('/').count() == 2
                && repo.name.split('/').all(is_plain_name)
                && is_plain_name(&repo.id)
                && is_plain_name(&repo.branch);
            if !name_ok {
                return Err(bad(format!("repository {n} has an odd name, id or branch")));
            }
            let id = &repo.id;
            if sources.repositories[..n].iter().any(|r| &r.id == id) {
                return Err(bad(format!("{id} is there twice")));
            }
            if !hex(&repo.commit, 40) || !hex(&repo.files_sha256, 64) {
                return Err(bad(format!("{id} needs a full commit and files_sha256")));
            }
            // The age of a snapshot is told from this.
            if !has_rfc3339_shape(&repo.commit_date) || !repo.commit_date.ends_with('Z') {
                return Err(bad(format!(
                    "{id} needs a commit_date such as 2026-01-02T03:04:05Z"
                )));
            }
            if repo.folders.is_empty() || repo.licenses.is_empty() || repo.copyright.is_empty() {
                return Err(bad(format!("{id} needs folders, licenses and copyright")));
            }
            if repo.folders.iter().any(|folder| !folder.ends_with('/')) {
                return Err(bad(format!("{id} has a folder that doesn't end in /")));
            }
            let skills = matches!(
                repo.kind,
                SourceKind::RobloxSkills | SourceKind::CommunitySkills
            );
            if skills != repo.row.is_some() {
                return Err(bad(format!(
                    "{id} needs a row exactly when it holds skills"
                )));
            }
        }
        Ok(sources)
    }
}

fn is_lower_hex(byte: u8) -> bool {
    matches!(byte, b'0'..=b'9' | b'a'..=b'f')
}

/// Letters, digits, `-`, `_` and `.`, not starting with a dot or a dash: safe in an address.
fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['.', '-'])
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

impl Repository {
    /// Whether decision 0016 accepts this file.
    pub fn takes(&self, path: &str) -> bool {
        if !self.folders.iter().any(|folder| is_under(folder, path)) {
            return false;
        }
        let skipped = |entry: &String| match entry.strip_suffix('/') {
            Some(_) => path.starts_with(entry.as_str()),
            None => path == entry,
        };
        if self.skip.iter().any(skipped) {
            return false;
        }
        let skills = self.row.is_some();
        if skills
            && path
                .split('/')
                .any(|part| part == "tests" || part == "evals")
        {
            return false;
        }
        if self.kind == SourceKind::CreatorDocs && path == STUDIO_VERSION {
            return true;
        }
        path.rsplit_once('.')
            .is_some_and(|(_, ending)| FILE_TYPES.contains(&ending))
    }

    /// The files the license check reads: license files and the ones with the sentences.
    pub fn terms_files(&self) -> Vec<&str> {
        let mut files: Vec<&str> = self
            .licenses
            .iter()
            .map(|file| file.path.as_str())
            .collect();
        for sentence in &self.sentences {
            if !files.contains(&sentence.path.as_str()) {
                files.push(&sentence.path);
            }
        }
        files
    }

    /// A file's address at the pinned commit, for people.
    pub fn link(&self, path: &str) -> String {
        format!(
            "https://github.com/{}/blob/{}/{}",
            self.name,
            self.commit,
            path.replace(' ', "%20")
        )
    }

    /// Where the pinned commit is downloaded: the address decision 0016 names, with the commit in
    /// place of the branch.
    pub fn archive_url(&self) -> String {
        format!(
            "https://codeload.github.com/{}/tar.gz/{}",
            self.name, self.commit
        )
    }

    /// Where one file is as it is today, for the license check.
    pub fn current_url(&self, path: &str) -> String {
        format!(
            "https://raw.githubusercontent.com/{}/{}/{path}",
            self.name, self.branch
        )
    }
}

/// Whether `path` is inside `folder`, whose name may end in `*` (`roblox*/`).
fn is_under(folder: &str, path: &str) -> bool {
    match folder.split_once('*') {
        None => path.starts_with(folder),
        Some((start, _)) => path
            .strip_prefix(start)
            .is_some_and(|rest| rest.contains('/')),
    }
}

/// One digest for a set of files: SHA-256 over each path and its own SHA-256, in path order.
/// GitHub may compress the same commit differently tomorrow, so the files are pinned, not the
/// archive around them.
pub fn files_digest<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> String {
    use betterstudio_protocol::digest::sha256_hex;
    let mut lines: Vec<String> = files
        .into_iter()
        .map(|(path, bytes)| format!("{path}\0{}\n", sha256_hex(bytes)))
        .collect();
    lines.sort();
    sha256_hex(lines.concat().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pinned_sources_are_valid() {
        let sources = Sources::parse(PINNED).unwrap();
        let names: Vec<&str> = sources
            .repositories
            .iter()
            .map(|repo| repo.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "Roblox/creator-docs",
                "luau-lang/site",
                "Roblox/roblox-studio-agent-plugin",
                "nonlooped/roblox-suite",
                "TabooHarmony/roblox-brain",
                "RobLe3/cc-blender-skill",
            ],
            "only decision 0016's accepted repositories"
        );
    }

    #[test]
    fn a_commit_date_in_another_form_is_refused() {
        let date = &Sources::pinned().repositories[0].commit_date;
        for other in ["2026-12-22", "2026-12-22T10:07:51+01:00", "22 December"] {
            let text = PINNED.replace(date.as_str(), other);
            let refused = Sources::parse(&text).unwrap_err();
            assert!(refused.message.contains("commit_date"), "{refused}");
        }
    }

    /// Decision 0016's table and its evidence hold the same folders, credits and fingerprints.
    #[test]
    fn the_pinned_sources_match_decision_0016() {
        let read = |path: &str| {
            std::fs::read_to_string(format!("{}/../docs/{path}", env!("CARGO_MANIFEST_DIR")))
                .unwrap()
        };
        let decision = read("decisions/0016-outside-sources.md");
        let evidence = read("survey/2C-source-terms.md");
        for repo in Sources::pinned().repositories {
            let row = decision
                .lines()
                .find(|line| line.starts_with('|') && line.contains(&format!("`{}`", repo.name)))
                .unwrap_or_else(|| panic!("{} isn't in 0016", repo.name));
            for folder in &repo.folders {
                assert!(row.contains(&format!("`{folder}`")), "{folder}");
            }
            for words in &repo.copyright {
                assert!(row.contains(words.as_str()), "{words}");
            }
            for file in &repo.licenses {
                assert!(evidence.contains(&file.sha256), "{}", file.path);
            }
            for sentence in &repo.sentences {
                assert!(evidence.contains(&sentence.text), "{}", sentence.path);
            }
        }
    }

    #[test]
    fn only_accepted_files_are_taken() {
        let sources = Sources::pinned();
        let takes = |id: &str, path: &str| {
            let repo = sources.repositories.iter().find(|r| r.id == id).unwrap();
            repo.takes(path)
        };
        for (id, path) in [
            ("creator-docs", "content/en-us/ui/labels.md"),
            (
                "creator-docs",
                "content/en-us/reference/engine/classes/Part.yaml",
            ),
            (
                "creator-docs",
                "content/en-us/reference/engine/STUDIO_VERSION",
            ),
            ("creator-docs", "content/en-us/tutorials/index.md"),
            ("luau", "src/content/docs/index.mdx"),
            ("roblox-suite", "roblox/SKILL.md"),
            ("roblox-suite", "roblox-core/scripts/Thing.luau"),
            ("roblox-brain", "skills/core/roblox-luau/SKILL.md"),
            ("cc-blender-skill", "knowledge/README.md"),
        ] {
            assert!(takes(id, path), "{id} {path}");
        }
        for (id, path) in [
            // Decision 0016's evidence: pages with their own terms.
            ("creator-docs", "content/en-us/education/index.md"),
            (
                "creator-docs",
                "content/en-us/resources/battle-royale/index.md",
            ),
            (
                "creator-docs",
                "content/en-us/resources/battle-royale/the-storm.md",
            ),
            ("creator-docs", "content/en-us/resources/npc-kit.md"),
            ("creator-docs", "content/en-us/resources/weapons-kit.md"),
            (
                "creator-docs",
                "content/en-us/resources/limited-use-license.md",
            ),
            (
                "creator-docs",
                "content/en-us/resources/builder-font-license.md",
            ),
            // Other file types and folders.
            (
                "creator-docs",
                "content/en-us/reference/cloud/cloud.docs.json",
            ),
            ("creator-docs", "content/en-us/ui/STUDIO_VERSION"),
            ("creator-docs", "content/en-us/assets/ui/a.png"),
            ("creator-docs", "content/ja-jp/ui/labels.md"),
            ("creator-docs", "README.md"),
            ("luau", "src/content/blog/post.md"),
            ("roblox-studio-agent-plugin", "evals/tools.md"),
            ("roblox-suite", "types/README.md"),
            ("roblox-suite", "roblox.md"),
            ("roblox-suite", "roblox-core/tests/Thing.spec.luau"),
            ("cc-blender-skill", "plugin/skills/a/evals/notes.md"),
            ("cc-blender-skill", "plugin/hooks/a.py"),
        ] {
            assert!(!takes(id, path), "{id} {path}");
        }
    }

    #[test]
    fn a_sources_file_that_could_fetch_something_else_is_refused() {
        for (from, to) in [
            ("\"Roblox/creator-docs\"", "\"Roblox/creator-docs/../x\""),
            ("09adc49c00d9de4b6f04a8fd1a7a327f57435b70", "main"),
            ("\"content/en-us/\"", "\"content/en-us\""),
            ("\"format\": 1", "\"format\": 2"),
            ("\"id\": \"luau\"", "\"id\": \"creator-docs\""),
            ("\"branch\": \"master\"", "\"branch\": \"-x\""),
        ] {
            let text = PINNED.replacen(from, to, 1);
            assert_ne!(text, PINNED, "{from}");
            assert!(Sources::parse(&text).is_err(), "{to}");
        }
    }
}
