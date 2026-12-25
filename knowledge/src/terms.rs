//! Checks that every source is still on the terms decision 0016 accepted (its evidence, importer
//! rules 2 and 5): license files by fingerprint, the README sentences word for word, and no page
//! with terms of its own that nobody has looked at.

use betterstudio_protocol::digest::sha256_hex;

use crate::archive::{Files, shown};
use crate::error::{Error, ErrorKind, Result};
use crate::sources::{LicenseFile, Repository, Sources};
use crate::store::SnapshotSource;

/// Words that show a page may name its own license. A page with one is refused until a person has
/// read it and put it in `sources.json`, under `skip` or `reviewed_notices`.
const NOTICE_WORDS: [&str; 16] = [
    "licensed under",
    "license under",
    "can be used under",
    "limited use license",
    "spdx-license",
    "creative commons",
    "copyright (c)",
    "©",
    "all rights reserved",
    "mit license",
    "apache license",
    "general public license",
    "mozilla public license",
    "cc-by",
    "cc by",
    "public domain",
];

/// Checks the license files and sentences, given each file's bytes. `when` says which copy this
/// is, such as "today" or "at the pinned commit".
pub fn check_terms(repo: &Repository, files: &Files, when: &str) -> Result<()> {
    let changed = |path: &str, what: &str| {
        Error::new(
            ErrorKind::TermsChanged,
            format!(
                "stopped: {what} in {}'s {path}, {when}. Decision 0016 rests on it, so ask Rik or \
                 Tay before fetching again. Nothing was changed on this computer",
                repo.name
            ),
        )
    };
    let get = |path: &str| {
        files
            .get(path)
            .ok_or_else(|| changed(path, "there is no file any more"))
    };
    for license in &repo.licenses {
        if sha256_hex(get(&license.path)?) != license.sha256 {
            return Err(changed(&license.path, "the license has changed"));
        }
    }
    for sentence in &repo.sentences {
        let text = one_space(&String::from_utf8_lossy(get(&sentence.path)?));
        if !text.contains(&one_space(&sentence.text)) {
            return Err(changed(
                &sentence.path,
                "a sentence that gives permission has changed or gone",
            ));
        }
    }
    Ok(())
}

/// Refuses a file that seems to name its own license and that nobody has read yet.
pub fn check_notices(repo: &Repository, files: &Files) -> Result<()> {
    for (path, bytes) in files {
        if repo.reviewed_notices.contains(path) {
            continue;
        }
        let text = one_space(&String::from_utf8_lossy(bytes)).to_lowercase();
        if let Some(words) = NOTICE_WORDS.iter().find(|words| text.contains(*words)) {
            return Err(Error::new(
                ErrorKind::TermsChanged,
                format!(
                    "stopped: {} in {} may have its own license (it says \"{words}\"). A person \
                     must read it, then add it to skip or reviewed_notices in \
                     knowledge/sources.json. Nothing was changed on this computer",
                    shown(path),
                    repo.name
                ),
            ));
        }
    }
    Ok(())
}

/// Why decision 0016, as this BetterStudio has it (`accepted`), no longer takes a copy that was
/// fetched earlier: a source or a file it has refused since, or a license that isn't the one a copy
/// was made under. `None` when it still does. `notices` is the copy's `NOTICES.txt`, and `files` has
/// each of its files with the source's short name.
pub fn refused_since(
    accepted: &Sources,
    sources: &[SnapshotSource],
    files: &[(String, String)],
    notices: &str,
) -> Option<String> {
    for source in sources {
        let name = &source.repository;
        let mut known = accepted.repositories.iter();
        let Some(repo) = known.find(|repo| &repo.name == name) else {
            return Some(format!(
                "it has files of {}, which isn't an accepted source",
                shown(name)
            ));
        };
        for license in &repo.licenses {
            if !has_license(notices, repo, &source.commit, license) {
                return Some(format!(
                    "the license of {name} isn't the one it was made under"
                ));
            }
        }
        let mut its = files.iter().filter(|(id, _)| *id == source.id);
        if let Some((_, path)) = its.find(|(_, path)| !repo.takes(path)) {
            return Some(format!(
                "it has {} of {name}, which isn't accepted any more",
                shown(path)
            ));
        }
    }
    None
}

/// The line above each source in `NOTICES.txt`.
pub(crate) fn above_a_source() -> String {
    "=".repeat(72)
}

/// The line above each license there.
pub(crate) fn above_a_license(path: &str) -> String {
    format!("--- {path} ---")
}

/// Whether `notices` has exactly this license for this source. A fetch leaves out the white space
/// at its end.
fn has_license(notices: &str, repo: &Repository, commit: &str, license: &LicenseFile) -> bool {
    let head = format!(
        "\n{}\nhttps://github.com/{} at {commit}\n",
        above_a_source(),
        repo.name
    );
    let Some((_, of_repo)) = notices.split_once(&head) else {
        return false;
    };
    let next = format!("\n{}\n", above_a_source());
    let of_repo = of_repo.split(&next).next().unwrap_or_default();
    let head = format!("\n{}\n\n", above_a_license(&license.path));
    let Some((_, text)) = of_repo.split_once(&head) else {
        return false;
    };
    let others = repo.licenses.iter().map(|other| &other.path);
    let ends = others.filter_map(|path| text.find(&format!("\n{}\n\n", above_a_license(path))));
    let text = text[..ends.min().unwrap_or(text.len())].trim_end();
    ["", "\n", "\n\n", "\n\n\n", "\r\n", "\r\n\r\n"]
        .iter()
        .any(|end| sha256_hex(format!("{text}{end}").as_bytes()) == license.sha256)
}

/// `text` with every run of white space as one space, so a re-wrapped line still matches.
fn one_space(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
