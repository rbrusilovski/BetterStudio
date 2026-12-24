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

pub const FACTS: &str = "knowledge/facts.md";
pub const WORKFLOW: &str = "workflows/work.md";

/// A small package, written with the fields a test gives.
#[derive(Clone)]
pub struct Make {
    pub id: String,
    pub version: String,
    pub status: &'static str,
    pub use_when: String,
    /// The lists of `skill.toml`, as TOML, such as `conflicts` and `["other"]`.
    pub lists: BTreeMap<&'static str, String>,
    /// Whole tables, as TOML.
    pub tables: String,
    pub body: String,
    /// The texts of `knowledge/facts.md` and, if it has one, of `workflows/work.md`.
    pub facts: String,
    pub workflow: Option<String>,
}

pub fn make(id: &str, version: &str) -> Make {
    Make {
        id: id.into(),
        version: version.into(),
        status: "preview",
        use_when: format!("{SECRET} use_when."),
        lists: BTreeMap::new(),
        tables: String::new(),
        body: String::new(),
        facts: format!("{SECRET} facts\n"),
        workflow: None,
    }
}

impl Make {
    pub fn status(mut self, status: &'static str) -> Self {
        self.status = status;
        self
    }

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

    pub fn facts(mut self, text: &str) -> Self {
        self.facts = text.into();
        self
    }

    pub fn workflow(mut self, text: &str) -> Self {
        self.workflow = Some(text.into());
        self
    }

    /// Each file's path and text.
    fn files(&self) -> Vec<(&'static str, String)> {
        let mut toml = format!(
            "format_version = 1\nid = {:?}\nversion = {:?}\nstatus = {:?}\nuse_when = {:?}\n",
            self.id, self.version, self.status, self.use_when
        );
        for name in ["not_when", "description", "outputs"] {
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
        let workflow = self.workflow.as_ref().map(|_| (WORKFLOW, "workflow"));
        let parts = [("SKILL.md", "entry"), (FACTS, "knowledge")];
        for (path, kind) in parts.into_iter().chain(workflow) {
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
        let licenses = "{\"format_version\": 1, \"sources\": []}\n";
        let mut files = vec![
            ("skill.toml", toml),
            ("SKILL.md", page),
            (FACTS, self.facts.clone()),
            ("licenses.json", licenses.into()),
        ];
        files.extend(self.workflow.clone().map(|text| (WORKFLOW, text)));
        files
    }

    pub fn write(&self, folder: &Path) -> PathBuf {
        let folder = folder.join(format!("{}-{}", self.id, self.version));
        for (path, text) in self.files() {
            let path = folder.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        folder
    }

    /// Made in memory: a disk is slow to write the files of hundreds, above all on Windows.
    pub fn package(&self) -> Package {
        let files = self.files();
        Package::from_files(files.iter().map(|(path, text)| (*path, text.as_bytes()))).unwrap()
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
    for folder in ["project/.betterstudio", "home"] {
        fs::create_dir_all(dir.path().join(folder)).unwrap();
    }
    World {
        shelf: Shelf::with(released.iter().map(|make| make.package())),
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

    /// Each is an ID, or an ID and a version with an `@` between them.
    pub fn update(&self, names: &[&str]) -> Result<Vec<Done>, OperationError> {
        let wanted = names.iter().map(|text| match text.split_once('@') {
            Some((name, wanted)) => (id(name), Some(version(wanted))),
            None => (id(text), None),
        });
        self.store().update(&wanted.collect::<Vec<_>>(), false)
    }

    /// As a person who said yes.
    pub fn update_folder(&self, make: &Make) -> Result<Done, OperationError> {
        let shown = self.store().update_approved(make.package(), None)?;
        (self.store()).update_approved(make.package(), shown.was.as_ref())
    }

    pub fn roll_back(&self, names: &[&str]) -> Result<Vec<Done>, OperationError> {
        let ids: Vec<_> = names.iter().map(|name| id(name)).collect();
        self.store().roll_back(&ids, false)
    }

    pub fn version(&self, name: &str) -> String {
        self.lock().skills[&id(name)].current.version.to_string()
    }

    pub fn changes_path(&self, name: &str) -> PathBuf {
        let folder = self.project().join("betterstudio.overrides");
        fs::create_dir_all(&folder).unwrap();
        folder.join(format!("{name}.toml"))
    }

    /// Writes the project's own changes to a skill, after the two fields that every file has.
    pub fn change(&self, name: &str, toml: &str) {
        let text = format!("format_version = 1\nskill = {name:?}\n{toml}");
        fs::write(self.changes_path(name), text).unwrap();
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
