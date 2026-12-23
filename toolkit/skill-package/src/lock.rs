//! The project's lock file.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::FORMAT_VERSION;
use crate::finding::{Finding, Findings, Reason, Refused};
use crate::forms::{SkillId, SkillVersion, is_sha256};
use crate::manifest::skill_version;
use crate::package::Package;
use crate::tree::{Document, Reader, Table};

/// The lock file's name, in the project's main folder.
pub const LOCK_FILE: &str = "betterstudio.lock.json";
/// The largest lock file, in bytes. It must never go down (see [`MOST_FILES`](crate::MOST_FILES)).
pub const MOST_LOCK_BYTES: usize = 1024 * 1024;

/// A project's lock file. Its `Err` is always about the whole file: none of it may be used.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LockFile {
    /// Each skill of the project.
    pub skills: BTreeMap<SkillId, Locked>,
}

/// One skill in the lock file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    /// The version the project uses.
    pub current: Pin,
    /// The one from before its last update, which a rollback puts back.
    pub previous: Option<Pin>,
}

/// One exact version of a skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    /// The version.
    pub version: SkillVersion,
    /// The package's checksum, as [`Package::checksum`] gives it.
    pub sha256: String,
    /// Where it came from. Never a reason to trust it: anyone who can edit the file can write it.
    pub from: Origin,
}

/// Where a package came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// `betterstudio`: it comes with BetterStudio.
    Betterstudio,
    /// `folder`: a person installed it from a folder.
    Folder,
}

impl Origin {
    /// The word in the lock file.
    pub fn word(self) -> &'static str {
        match self {
            Self::Betterstudio => "betterstudio",
            Self::Folder => "folder",
        }
    }
}

impl LockFile {
    /// Reads a lock file from its bytes. The caller reads at most [`MOST_LOCK_BYTES`] and one more.
    ///
    /// Skills out of order are taken: a merge can leave them so, and it changes nothing. Whether the
    /// skills still fit together isn't checked here.
    pub fn parse(bytes: &[u8]) -> Result<Self, Refused> {
        if bytes.len() > MOST_LOCK_BYTES {
            return Err(whole(None, format!("is over {MOST_LOCK_BYTES} bytes")));
        }
        let Ok(text) = str::from_utf8(bytes) else {
            return Err(whole(None, "isn't UTF-8 text".into()));
        };
        if text.trim().is_empty() {
            let message = "is empty. If the project has no skills, delete it".into();
            return Err(whole(None, message));
        }
        if text.starts_with('\u{feff}') {
            let message = "starts with a byte-order mark: save it as UTF-8 without one".into();
            return Err(whole(Some(1), message));
        }
        // JSON can't have such a line, so this only says better what is wrong.
        let marks = ["<<<<<<<", "|||||||", ">>>>>>>"];
        if let Some(at) = (text.lines()).position(|line| marks.iter().any(|m| line.starts_with(m)))
        {
            let message = "has Git's conflict marks: finish the merge first".into();
            return Err(whole(Some(at + 1), message));
        }
        let mut found = Findings::default();
        let (reader, mut top) = Document::from_json(LOCK_FILE, text)?.open(&mut found)?;
        let skills = top.take(&reader, "skills", &mut found);
        let skills = skills.and_then(|item| reader.table(item, &mut found));
        top.finish(&reader, &mut found);
        let mut file = Self::default();
        for (at, (id, node)) in skills.into_iter().flat_map(|s| s.entries).enumerate() {
            let Some(id) = SkillId::parse(&id) else {
                let message = format!("entry {}, counted from 0, isn't under a skill's ID", at);
                let mut finding = reader.finding("skills", message);
                finding.line = Some(node.line);
                found.add(finding);
                continue;
            };
            let item = reader.item(format!("skills.{id}"), node);
            let table = reader.table(item, &mut found);
            if let Some(locked) = table.and_then(|table| locked(&reader, table, &mut found)) {
                file.skills.insert(id, locked);
            }
        }
        found.done()?;
        Ok(file)
    }

    /// The file's text: skills in the order of their IDs, plain line endings, and the same bytes on
    /// every computer. One that would be over [`MOST_LOCK_BYTES`] is written without spaces and
    /// lines, so what could be read can always be written again.
    pub fn to_text(&self) -> String {
        #[derive(Serialize)]
        struct File<'a> {
            format_version: i64,
            skills: BTreeMap<&'a str, Entry<'a>>,
        }
        #[derive(Serialize)]
        struct Entry<'a> {
            version: String,
            sha256: &'a str,
            from: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            previous: Option<Box<Entry<'a>>>,
        }
        fn entry<'a>(pin: &'a Pin, previous: Option<&'a Pin>) -> Entry<'a> {
            Entry {
                version: pin.version.to_string(),
                sha256: &pin.sha256,
                from: pin.from.word(),
                previous: previous.map(|pin| Box::new(entry(pin, None))),
            }
        }
        let skills = self.skills.iter();
        let file = File {
            format_version: FORMAT_VERSION,
            skills: skills
                .map(|(id, l)| (id.as_str(), entry(&l.current, l.previous.as_ref())))
                .collect(),
        };
        let fine = "plain values always serialize";
        let text = serde_json::to_string_pretty(&file).expect(fine) + "\n";
        if text.len() > MOST_LOCK_BYTES {
            return serde_json::to_string(&file).expect(fine);
        }
        text
    }
}

fn whole(line: Option<usize>, message: String) -> Refused {
    let finding = Finding {
        file: Some(LOCK_FILE.into()),
        line,
        message,
        ..Finding::default()
    };
    Refused::one(Reason::Broken, finding)
}

fn locked(r: &Reader, mut table: Table, f: &mut Findings) -> Option<Locked> {
    let current = pin(r, &mut table, f);
    let previous = match table.take_optional(r, "previous") {
        None => Some(None),
        Some(item) => r.table(item, f).and_then(|mut table| {
            let previous = pin(r, &mut table, f);
            table.finish(r, f);
            previous.map(Some)
        }),
    };
    let field = table.field.clone();
    table.finish(r, f);
    let (current, previous) = (current?, previous?);
    if let Some(previous) = &previous
        && previous.version == current.version
        && previous.sha256 != current.sha256
    {
        let message = "is the same version as the current one, with another checksum";
        r.refuse(&format!("{field}.previous"), message, f);
    }
    Some(Locked { current, previous })
}

fn pin(r: &Reader, table: &mut Table, f: &mut Findings) -> Option<Pin> {
    let version = table.take(r, "version", f);
    let version = version.and_then(|i| skill_version(r, i, f));
    let sha256 = table.take(r, "sha256", f).and_then(|i| {
        let form = "a checksum: 64 of `0-9 a-f`";
        r.formed(i, form, |t| is_sha256(t).then(|| t.to_owned()), f)
    });
    let from = table.take(r, "from", f).and_then(|i| {
        let all = [Origin::Betterstudio, Origin::Folder];
        let form = "`betterstudio` or `folder`";
        r.formed(i, form, |t| all.into_iter().find(|w| w.word() == t), f)
    });
    Some(Pin {
        version: version?,
        sha256: sha256?,
        from: from?,
    })
}

impl Pin {
    /// Refuses a package that isn't the one this names under `id`: its checksum, and the ID and
    /// version in its own `skill.toml`.
    pub fn check(&self, id: &SkillId, package: &Package) -> Result<(), Refused> {
        let manifest = package.manifest();
        let mut found = Findings::default();
        if manifest.id != *id {
            let message = "isn't the ID the package was asked for by";
            package.places.refuse("id", message, &mut found);
        }
        if manifest.version != self.version {
            let message = "isn't the version the package was asked for by";
            package.places.refuse("version", message, &mut found);
        }
        if package.checksum() != self.sha256 {
            found.folder("the package's checksum isn't the expected one: a file was changed");
        }
        found.done()
    }
}
