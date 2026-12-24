//! A project's own changes to a skill (0019 rule 10): notes, and texts that take the place of parts.
//!
//! They are in a file of the project, apart from the package, and nothing here writes one. They
//! change what an agent reads, and never what the skill may do: the format has no field for a tool
//! or a need, and a field it doesn't know is refused.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use betterstudio_protocol::digest::sha256_hex;

use crate::check::over;
use crate::finding::{Finding, Findings, Reason, Refused};
use crate::folder::{LineEndings, MOST_FILE_BYTES, read_at_most, text};
use crate::forms::{SkillId, is_sha256};
use crate::manifest::{part_path, skill_id, tables};
use crate::package::Package;
use crate::text::{describe, is_refused};
use crate::tree::{Document, Item, Places, Reader, Table, Value};
use crate::{ENTRY_FILE, LICENSES_FILE, MANIFEST_FILE};

/// The folder of a project's changes, in its main folder. Each skill's are in `<id>.toml`.
pub const OVERRIDES_FOLDER: &str = "betterstudio.overrides";
/// The most tokens in a project's notes to one skill.
pub const NOTES_TOKENS: usize = 300;

/// A project's own changes to one skill, for every version of it.
#[derive(Debug, Clone)]
pub struct Overrides {
    source: String,
    notes: Option<String>,
    replace: Vec<Replacement>,
    places: Places,
}

/// A text that takes the place of one part.
#[derive(Debug, Clone)]
struct Replacement {
    path: String,
    /// The checksums of the parts it was written for.
    fits: Vec<String>,
    text: String,
}

impl Overrides {
    /// The changes to the skill `id` in the project whose main folder is `project`, if it has any.
    ///
    /// Which version they are for isn't looked at here: that is [`Overrides::check`].
    pub fn read(project: &Path, id: &SkillId) -> Result<Option<Self>, Refused> {
        let folder = project.join(OVERRIDES_FOLDER);
        let file = format!("{OVERRIDES_FOLDER}/{id}.toml");
        let unreadable = |err: &io::Error| {
            let message = format!("couldn't be read: {err}");
            about(Reason::Unreadable, &file, message)
        };
        // A link could lead out of the project.
        match fs::symlink_metadata(&folder) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                let message = "isn't a real folder, so the project's changes can't be read";
                return Err(about(Reason::Broken, OVERRIDES_FOLDER, message.into()));
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(unreadable(&err)),
        }
        // CRLF can take up to twice the room, and doesn't count.
        let bytes = match read_at_most(&folder.join(format!("{id}.toml")), 2 * MOST_FILE_BYTES) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            read => read.map_err(|err| unreadable(&err))?,
        };
        Self::parse(&file, id, bytes).map(Some)
    }

    /// The changes to the skill `id` from the text of such a file, as [`Overrides::source`] gave it.
    pub fn from_text(id: &SkillId, text: &str) -> Result<Self, Refused> {
        let bytes = (text.len() <= 2 * MOST_FILE_BYTES).then(|| text.as_bytes().to_vec());
        Self::parse(&format!("{OVERRIDES_FOLDER}/{id}.toml"), id, bytes)
    }

    /// The text of the file they are from, with plain line endings.
    pub fn source(&self) -> &str {
        &self.source
    }

    fn parse(file: &str, id: &SkillId, bytes: Option<Vec<u8>>) -> Result<Self, Refused> {
        Self::parse_file(file, id, bytes).map_err(|mut err| {
            // It is the project's own file, not one of a package.
            for finding in &mut err.findings {
                finding.named_by_package = false;
            }
            err
        })
    }

    /// No bytes mean that there were too many.
    fn parse_file(file: &str, id: &SkillId, bytes: Option<Vec<u8>>) -> Result<Self, Refused> {
        let mut found = Findings::default();
        let source = text(file, bytes, LineEndings::Folder, &mut found);
        found.done()?;
        let source = source.unwrap_or_default();
        let mut found = Findings::default();
        let document = Document::from_toml(file, &source)?;
        let (reader, mut top) = document.open(&mut found)?;
        let skill = top.take(&reader, "skill", &mut found);
        let skill = skill.and_then(|item| skill_id(&reader, item, &mut found));
        if skill.is_some_and(|skill| skill != *id) {
            let message = "isn't the skill that the file is named for";
            reader.refuse("skill", message, &mut found);
        }
        let notes = top.take_optional(&reader, "notes");
        let notes = notes.and_then(|item| laid_out(&reader, item, &mut found));
        if let Some(message) = notes.as_deref().and_then(|notes| over(notes, NOTES_TOKENS)) {
            reader.refuse("notes", message, &mut found);
        }
        let replace = top.take_optional(&reader, "replace");
        let replace = tables(&reader, replace, &mut found, replacement);
        top.finish(&reader, &mut found);
        found.done()?;
        let replace = replace.unwrap_or_default();
        // With every entry there, each has its own number.
        let mut found = Findings::default();
        let mut seen = BTreeSet::new();
        for (at, one) in replace.iter().enumerate() {
            for (nth, sha256) in one.fits.iter().enumerate() {
                if !seen.insert((&one.path, sha256)) {
                    let field = format!("replace[{at}].fits[{nth}]");
                    let message = "is in an earlier `[[replace]]` for the same part too, so it \
                                   isn't clear which text to use";
                    reader.refuse(&field, message, &mut found);
                }
            }
        }
        found.done()?;
        Ok(Self {
            source,
            notes,
            replace,
            places: reader.into_places(),
        })
    }

    /// Checks that they can be used with this version of the skill: that every part they replace is
    /// there, and that one of the texts for it was written for the part as it is.
    pub fn check(&self, package: &Package) -> Result<(), Refused> {
        let mut found = Findings::default();
        let version = package.manifest().version;
        let mut seen = BTreeSet::new();
        for (at, one) in self.replace.iter().enumerate() {
            if !seen.insert(&one.path) {
                continue;
            }
            let part = (package.manifest().parts.iter()).find(|part| part.path == one.path);
            let (Some(part), Some(text)) = (part, package.text(&one.path)) else {
                let message = format!("`{}` isn't a part of version {version}", one.path);
                let field = format!("replace[{at}].path");
                self.places.refuse(&field, message, &mut found);
                continue;
            };
            let Some((at, fits)) = self.fitting(&one.path, text) else {
                let message = format!(
                    "no text for `{}` was written for the one in version {version}, whose \
                     checksum is {}",
                    one.path,
                    sha256_hex(text.as_bytes())
                );
                let field = format!("replace[{at}].fits");
                self.places.refuse(&field, message, &mut found);
                continue;
            };
            if let Some(message) = over(&fits.text, part.kind.most_tokens()) {
                let field = format!("replace[{at}].text");
                self.places.refuse(&field, message, &mut found);
            }
        }
        found.done()
    }

    /// The replacement for a part with this text, and its place in the file.
    fn fitting(&self, path: &str, text: &str) -> Option<(usize, &Replacement)> {
        // Most parts have none, and a checksum takes a moment.
        if !self.replace.iter().any(|one| one.path == path) {
            return None;
        }
        let sha256 = sha256_hex(text.as_bytes());
        let mut texts = self.replace.iter().enumerate();
        texts.find(|(_, one)| one.path == path && one.fits.contains(&sha256))
    }

    /// The project's notes, to be shown right after the entry page.
    pub fn notes(&self) -> Option<&str> {
        self.notes.as_deref()
    }

    /// The text to show in place of the part `path` of this package, if there is one.
    pub fn text(&self, package: &Package, path: &str) -> Option<&str> {
        let (_, one) = self.fitting(path, package.text(path)?)?;
        Some(&one.text)
    }

    /// The parts they replace, in the order of their paths.
    pub fn replaced(&self) -> BTreeSet<&str> {
        self.replace.iter().map(|one| one.path.as_str()).collect()
    }
}

fn about(reason: Reason, file: &str, message: String) -> Refused {
    let finding = Finding {
        file: Some(file.into()),
        message,
        ..Finding::default()
    };
    Refused::one(reason, finding)
}

fn replacement(r: &Reader, table: &mut Table, f: &mut Findings) -> Option<Replacement> {
    let path = table.take(r, "path", f).and_then(|item| {
        let field = item.field.clone();
        let path = part_path(r, item, f)?;
        let message = match path.as_str() {
            ENTRY_FILE => "the entry page can't be replaced. `notes` are shown right after it",
            MANIFEST_FILE | LICENSES_FILE => "only a part can be replaced, and this is none",
            _ => return Some(path),
        };
        r.refuse(&field, message, f);
        None
    });
    let fits = table.take(r, "fits", f).and_then(|item| {
        let field = item.field.clone();
        let form = "a checksum: 64 of `0-9 a-f`";
        let fits = r.formed_list(item, form, |t| is_sha256(t).then(|| t.to_owned()), f)?;
        if fits.is_empty() {
            r.refuse(&field, "must have at least one checksum", f);
        }
        Some(fits)
    });
    let text = table.take(r, "text", f).and_then(|i| laid_out(r, i, f));
    Some(Replacement {
        path: path?,
        fits: fits?,
        text: text?,
    })
}

/// Text that may have line feeds and tabs, and otherwise only what a part may.
fn laid_out(r: &Reader, item: Item, f: &mut Findings) -> Option<String> {
    let Value::Text(text) = item.node.value else {
        r.refuse(&item.field, "must be text in quotes", f);
        return None;
    };
    let bad = text
        .chars()
        .find(|&c| c != '\n' && c != '\t' && is_refused(c));
    let message = match bad {
        Some(c) => format!("has the character {}, which isn't allowed", describe(c)),
        None if text.trim().is_empty() => "is blank".into(),
        None => return Some(text),
    };
    r.refuse(&item.field, message, f);
    None
}
