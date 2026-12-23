//! A copy of `fixtures/skills/full-fixture` to change, and the operations a check knows.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use betterstudio_protocol::OperationDescriptor;
use betterstudio_skill_package::{Finding, Package, Refused};
use serde_json::json;
use tempfile::TempDir;

/// Put in every value a bad package gets, so a test can see that no message repeats one.
pub const SECRET: &str = "zqx";

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/skills")
}

/// A changeable copy of the good package that has everything.
pub struct Copy(TempDir);

impl Copy {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        copy(
            &fixtures().join("full-fixture"),
            &dir.path().join("package"),
        );
        Self(dir)
    }

    pub fn path(&self) -> PathBuf {
        self.0.path().join("package")
    }

    /// Outside the package, for a link to point to.
    pub fn outside(&self) -> PathBuf {
        self.0.path().join("outside.md")
    }

    pub fn write(&self, path: &str, content: impl AsRef<[u8]>) -> &Self {
        let path = self.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        self
    }

    pub fn text(&self, path: &str) -> String {
        fs::read_to_string(self.path().join(path)).unwrap()
    }

    /// Replaces the first `from`, which must be there.
    pub fn edit(&self, path: &str, from: &str, to: &str) -> &Self {
        let text = self.text(path);
        assert!(text.contains(from), "{path} has no {from:?}");
        self.write(path, text.replacen(from, to, 1))
    }

    pub fn add(&self, path: &str, more: &str) -> &Self {
        self.write(path, self.text(path) + more)
    }

    pub fn remove(&self, path: &str) -> &Self {
        fs::remove_file(self.path().join(path)).unwrap();
        self
    }

    pub fn read(&self) -> Result<Package, Refused> {
        Package::read_folder(&self.path())
    }

    /// As `skills check` does it.
    pub fn check(&self) -> Result<Vec<Finding>, Refused> {
        self.read()?.check(&operations())
    }
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to);
        } else {
            fs::copy(entry.path(), to).unwrap();
        }
    }
}

pub fn operation(
    name: &str,
    version: u32,
    tool: Option<(&[&str], &[&str])>,
) -> OperationDescriptor {
    let facts = |names: &[&str]| -> Vec<_> {
        (names
            .iter()
            .map(|n| json!({ "name": n, "description": "" })))
        .collect()
    };
    let mut descriptor = json!({
        "name": name, "version": version, "description": "", "side_effects": "read_only",
        "required_access": "read_only", "needs_approval": false, "duration": "seconds", "cost": "",
        "needs_editor": false, "input_schema": {}, "output_schema": {},
    });
    if let Some((needs, changes)) = tool {
        descriptor["tool"] = json!({
            "needs": facts(needs), "changes": facts(changes),
            "limits": { "time_seconds": 1, "answer_bytes": 1 },
        });
    }
    serde_json::from_value(descriptor).unwrap()
}

/// What this BetterStudio has, for the tests.
pub fn operations() -> Vec<OperationDescriptor> {
    vec![
        operation("mesh.inspect", 1, Some((&["blender"], &["saved_answers"]))),
        operation("studio.look", 1, Some((&["studio"], &["saved_answers"]))),
        operation("studio.read", 1, None),
        operation("studio.read", 2, None),
        operation("sync.status", 1, None),
    ]
}
