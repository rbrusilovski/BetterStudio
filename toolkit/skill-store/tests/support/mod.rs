//! A project, a home folder and small packages to install.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use betterstudio_protocol::{OperationError, OperationName, OperationVersion};
use betterstudio_skill_package::{LOCK_FILE, LockFile, Package, SkillId, SkillVersion};
use betterstudio_skill_store::{Approvals, Computer, Done, Opened, Shelf, Skill, Store};
use tempfile::TempDir;

#[path = "../../../skill-package/tests/support/mod.rs"]
pub mod packages;

/// In every text of a package, so a test can see that none got out.
pub const SECRET: &str = "Zqx";

/// A small package, written with the fields a test gives.
#[derive(Clone)]
pub struct Make {
    pub id: String,
    pub version: String,
    /// The lists of `skill.toml`, as TOML, such as `conflicts` and `["other"]`.
    pub lists: BTreeMap<&'static str, String>,
    /// Whole tables, as TOML.
    pub tables: String,
    pub body: String,
}

pub fn make(id: &str, version: &str) -> Make {
    Make {
        id: id.into(),
        version: version.into(),
        lists: BTreeMap::new(),
        tables: String::new(),
        body: String::new(),
    }
}

impl Make {
    pub fn list(mut self, name: &'static str, items: &[&str]) -> Self {
        self.lists.insert(name, format!("{items:?}"));
        self
    }

    /// Needs another skill from version `from` to below `below`.
    pub fn needs(mut self, id: &str, from: &str, below: &str, optional: bool) -> Self {
        self.tables += &format!(
            "[[skills]]\nid = {id:?}\nfrom = {from:?}\nbelow = {below:?}\noptional = {optional}\n"
        );
        self
    }

    /// Runs a tool, which its page names.
    pub fn tool(mut self, name: &str, versions: &[u32], optional: bool) -> Self {
        self.tables += &format!(
            "[[tools]]\nname = {name:?}\nversions = {versions:?}\noptional = {optional}\n"
        );
        self.body += &format!("Run `{name}`.\n");
        self
    }

    /// More text on the entry page.
    pub fn body(mut self, text: &str) -> Self {
        self.body += text;
        self.body += "\n";
        self
    }

    /// More words on the entry page.
    pub fn words(mut self, words: usize) -> Self {
        self.body += &"word ".repeat(words);
        self.body += "\n";
        self
    }

    pub fn write(&self, folder: &Path) -> PathBuf {
        let mut toml = format!(
            "format_version = 1\nid = {:?}\nversion = {:?}\nstatus = \"preview\"\n",
            self.id, self.version
        );
        for name in ["use_when", "not_when", "description", "outputs"] {
            toml += &format!("{name} = \"{SECRET} {name}.\"\n");
        }
        for name in [
            "tags",
            "requires",
            "optional",
            "changes",
            "conflicts",
            "mentions",
        ] {
            let list = self.lists.get(name).map_or("[]", String::as_str);
            toml += &format!("{name} = {list}\n");
        }
        toml += &self.tables;
        for (path, kind) in [("SKILL.md", "entry"), ("knowledge/facts.md", "knowledge")] {
            toml += &format!(
                "[[parts]]\npath = {path:?}\nkind = {kind:?}\nsummary = \"{SECRET} page.\"\n\
                 sources = []\n"
            );
        }
        let mut page = format!("# {SECRET}\n\nSee knowledge/facts.md.\n");
        for heading in betterstudio_skill_package::HEADINGS {
            page += &format!("\n## {heading}\n\n{SECRET}\n");
        }
        page += &self.body;
        let folder = folder.join(format!("{}-{}", self.id, self.version));
        fs::create_dir_all(folder.join("knowledge")).unwrap();
        fs::write(folder.join("skill.toml"), toml).unwrap();
        fs::write(folder.join("SKILL.md"), page).unwrap();
        fs::write(
            folder.join("knowledge/facts.md"),
            format!("{SECRET} facts\n"),
        )
        .unwrap();
        fs::write(
            folder.join("licenses.json"),
            "{\"format_version\": 1, \"sources\": []}\n",
        )
        .unwrap();
        folder
    }

    pub fn package(&self) -> Package {
        let dir = tempfile::tempdir().unwrap();
        Package::read_folder(&self.write(dir.path())).unwrap()
    }
}

pub fn id(id: &str) -> SkillId {
    SkillId::parse(id).unwrap()
}

pub fn version(version: &str) -> SkillVersion {
    SkillVersion::parse(version).unwrap()
}

/// One computer with one project on it.
pub struct World {
    pub dir: TempDir,
    pub shelf: Shelf,
    pub computer: Computer,
}

/// A computer whose BetterStudio comes with these skills.
pub fn world(released: &[&Make]) -> World {
    let dir = tempfile::tempdir().unwrap();
    for folder in ["project/.betterstudio", "home", "shelf"] {
        fs::create_dir_all(dir.path().join(folder)).unwrap();
    }
    for make in released {
        make.write(&dir.path().join("shelf"));
    }
    World {
        shelf: Shelf::from_folder(&dir.path().join("shelf")),
        computer: Computer::default(),
        dir,
    }
}

impl World {
    pub fn project(&self) -> PathBuf {
        self.dir.path().join("project")
    }

    pub fn approvals(&self) -> Approvals {
        Approvals::in_folder(self.dir.path().join("home/.betterstudio"))
    }

    pub fn store(&self) -> Store<'_> {
        Store::new(
            &self.project(),
            &self.shelf,
            Ok(self.approvals()),
            &self.computer,
        )
    }

    pub fn lock_path(&self) -> PathBuf {
        self.project().join(LOCK_FILE)
    }

    pub fn lock_text(&self) -> Option<String> {
        fs::read_to_string(self.lock_path()).ok()
    }

    pub fn lock(&self) -> LockFile {
        LockFile::parse(self.lock_text().unwrap().as_bytes()).unwrap()
    }

    pub fn install(&self, name: &str) -> Result<Done, OperationError> {
        self.store().install(&id(name), None, false)
    }

    /// As a person who said yes.
    pub fn install_folder(&self, make: &Make) -> Result<Done, OperationError> {
        self.store().install_approved(make.package(), false)
    }

    pub fn remove(&self, name: &str) -> Result<Done, OperationError> {
        self.store().remove(&id(name), false)
    }

    pub fn open(&self, name: &str) -> Result<Opened, OperationError> {
        self.store().open(&id(name))
    }

    pub fn look(&self, name: &str) -> Skill {
        self.store().look().unwrap().remove(&id(name)).unwrap()
    }

    /// The folder of a skill's copy.
    pub fn copy(&self, name: &str) -> PathBuf {
        let sha256 = &self.lock().skills[&id(name)].current.sha256;
        self.project()
            .join(".betterstudio/skills")
            .join(name)
            .join(sha256)
    }

    /// Sets the project's lock file, as Git would when it brings someone else's.
    pub fn bring(&self, text: impl AsRef<[u8]>) {
        fs::write(self.lock_path(), text).unwrap();
    }

    pub fn operation(&mut self, name: &str, version: u32, needs: &[&str], changes: &[&str]) {
        let made = packages::operation(name, version, Some((needs, changes)));
        self.computer.operations.push(made);
    }

    pub fn fits_since(&mut self, name: &str, version: u32, since: u32) {
        let number = |n| OperationVersion::new(n).unwrap();
        let name = OperationName::parse(name).unwrap();
        self.computer
            .fits_since
            .insert((name, number(version)), number(since));
    }

    /// What nothing should ever leave behind.
    pub fn leftovers(&self) -> Vec<String> {
        let folder = self.project().join(".betterstudio/skills");
        let names = fs::read_dir(folder).into_iter().flatten();
        names
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.starts_with(".new-"))
            .collect()
    }
}

/// The reason in the error's details, which programs look at.
pub fn reason(err: &OperationError) -> &str {
    err.details.as_ref().unwrap()["reason"].as_str().unwrap()
}
