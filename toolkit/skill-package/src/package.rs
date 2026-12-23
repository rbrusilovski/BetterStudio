//! One package, read and in the right form.

use std::collections::BTreeMap;
use std::path::Path;

use betterstudio_protocol::digest::sha256_hex;

use crate::finding::{Findings, Refused};
use crate::folder::{self, LineEndings, MOST_FILES};
use crate::forms::path_problem;
use crate::licenses::{self, Source};
use crate::manifest::{self, Manifest};
use crate::text::check_laid_out;
use crate::tree::Places;
use crate::{LICENSES_FILE, MANIFEST_FILE};

/// A package in memory: the bytes that were checked, so they are the ones to use.
///
/// It has the right form and holds exactly the files it lists. Whether it may be new to a project is
/// for [`Package::check`], and whether it is the one a lock file names for
/// [`Pin::check`](crate::Pin::check).
#[derive(Debug, Clone)]
pub struct Package {
    manifest: Manifest,
    sources: Vec<Source>,
    /// Every file, `skill.toml` and `licenses.json` included. The order is that of the checksum
    /// list: by the bytes of the path.
    files: BTreeMap<String, String>,
    /// The line of each field of `skill.toml`.
    pub(crate) places: Places,
    /// The same for `licenses.json`.
    pub(crate) source_places: Places,
}

impl Package {
    /// Reads a package from a folder on this computer. A file whose lines all end in CRLF is read
    /// as LF, because Git may have checked it out that way.
    pub fn read_folder(folder: &Path) -> Result<Self, Refused> {
        Self::read(folder, LineEndings::Folder)
    }

    /// Reads an installed copy, where every byte counts. Compare it with the lock file's
    /// [`Pin`](crate::Pin) next: this doesn't.
    pub fn read_copy(folder: &Path) -> Result<Self, Refused> {
        Self::read(folder, LineEndings::Copy)
    }

    fn read(folder: &Path, endings: LineEndings) -> Result<Self, Refused> {
        let folder = &folder::package_folder(folder)?;
        folder::refuse_newer(folder)?;
        let paths = folder::list(folder)?;
        Self::build(paths, |path, found| {
            folder::read(folder, path, endings, found)
        })
    }

    /// Reads a package from files that are already in memory, such as one built into BetterStudio.
    /// Line endings are read as [`Package::read_folder`] reads them, because a build on Windows can
    /// have checked the files out with CRLF.
    pub fn from_files<'a>(
        files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    ) -> Result<Self, Refused> {
        let files: BTreeMap<&str, &[u8]> = files.into_iter().collect();
        let mut found = Findings::default();
        if files.len() > MOST_FILES {
            found.folder(format!("the package has more than {MOST_FILES} files"));
        }
        for path in files.keys() {
            if let Some(problem) = path_problem(path) {
                found.folder(format!("a file can't be in a package: {problem}"));
            }
        }
        found.done()?;
        let paths = files.keys().map(|&path| path.to_owned()).collect();
        Self::build(paths, |path, found| {
            let bytes = files[path].to_vec();
            Ok(folder::text(path, Some(bytes), LineEndings::Folder, found))
        })
    }

    /// `paths` are sorted and in form. `read` gives one file's text, or none after saying why in the
    /// findings.
    fn build(
        paths: Vec<String>,
        read: impl Fn(&str, &mut Findings) -> Result<Option<String>, Refused>,
    ) -> Result<Self, Refused> {
        let read = |path: &str, found: &mut Findings| {
            let text = read(path, found)?;
            if let Some(text) = &text {
                check_laid_out(path, text, found);
            }
            Ok(text)
        };
        let mut found = Findings::default();
        for path in [MANIFEST_FILE, LICENSES_FILE] {
            if !paths.iter().any(|p| p == path) {
                found.file(path, "is missing: every package has it");
            }
        }
        found.done()?;

        let mut found = Findings::default();
        let text = read(MANIFEST_FILE, &mut found)?;
        found.done()?;
        let text = text.unwrap_or_default();
        let (manifest, places) = manifest::read(&text)?;

        // The list and the folder must agree before any other file is opened.
        let mut found = Findings::default();
        for path in &paths {
            let listed = path == MANIFEST_FILE
                || path == LICENSES_FILE
                || manifest.parts.iter().any(|part| part.path == *path);
            if !listed {
                found.file(path, "isn't listed in `skill.toml`");
            }
        }
        for (at, part) in manifest.parts.iter().enumerate() {
            if paths.binary_search(&part.path).is_err() {
                let field = format!("parts[{at}].path");
                places.refuse(&field, "names a file that isn't in the package", &mut found);
            }
        }
        found.done()?;

        let mut found = Findings::default();
        let mut files = BTreeMap::from([(MANIFEST_FILE.to_owned(), text)]);
        for path in paths {
            if path != MANIFEST_FILE
                && let Some(text) = read(&path, &mut found)?
            {
                files.insert(path, text);
            }
        }
        found.done()?;

        let (sources, source_places) = licenses::read(&files[LICENSES_FILE], &manifest)?;
        // Both ways in one go: a source spelled wrong in one file is missing in both, and only one of
        // the two is the mistake.
        let mut found = Findings::default();
        for (at, part) in manifest.parts.iter().enumerate() {
            for (nth, id) in part.sources.iter().enumerate() {
                if !sources.iter().any(|source| source.id == *id) {
                    let field = format!("parts[{at}].sources[{nth}]");
                    places.refuse(&field, "has no entry in `licenses.json`", &mut found);
                }
            }
        }
        for (at, source) in sources.iter().enumerate() {
            if !(manifest.parts.iter()).any(|part| part.sources.contains(&source.id)) {
                let field = format!("sources[{at}].id");
                source_places.refuse(&field, "is a source no part names", &mut found);
            }
        }
        found.done()?;
        Ok(Self {
            manifest,
            sources,
            files,
            places,
            source_places,
        })
    }

    /// What `skill.toml` says.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The outside sources in `licenses.json`.
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    /// Every file with its text, in the order of the checksum list.
    pub fn files(&self) -> impl ExactSizeIterator<Item = (&str, &str)> {
        let files = self.files.iter();
        files.map(|(path, text)| (path.as_str(), text.as_str()))
    }

    /// One file's text.
    pub fn text(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(String::as_str)
    }

    /// The line, from 1, of a field of `skill.toml`, such as `parts[2]`.
    pub fn line(&self, field: &str) -> Option<usize> {
        self.places.line(field)
    }

    /// The list the checksum is made from: for each file its SHA-256, two spaces, its path and a
    /// line feed.
    pub fn checksum_list(&self) -> String {
        let line =
            |(path, text): (&str, &str)| format!("{}  {path}\n", sha256_hex(text.as_bytes()));
        self.files().map(line).collect()
    }

    /// The package's checksum: the SHA-256 of [`Package::checksum_list`].
    pub fn checksum(&self) -> String {
        sha256_hex(self.checksum_list().as_bytes())
    }
}
