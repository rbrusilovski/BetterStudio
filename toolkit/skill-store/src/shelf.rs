//! The skills that come with BetterStudio.

use std::sync::OnceLock;

use betterstudio_skill_package::{Package, Pin, SkillId, SkillVersion, Stage};

/// Every version of every skill that BetterStudio has released, each as its files: the path in the
/// package and `include_bytes!` of it. A released version is never changed or taken away, or the
/// projects that use it lose it (0019 rule 6). None is released yet.
static RELEASED: &[&[(&str, &[u8])]] = &[];

/// Names a folder of packages that count as released, in a build with `test-support`.
#[cfg(feature = "test-support")]
pub const TEST_SKILLS_ENV: &str = "BETTERSTUDIO_TEST_SKILLS";

/// The skills that BetterStudio carries. They need nobody's approval.
#[derive(Debug, Clone, Default)]
pub struct Shelf {
    packages: Vec<Package>,
}

impl Shelf {
    /// The released skills.
    ///
    /// # Panics
    ///
    /// If one of them is broken. A test of this crate reads them all.
    pub fn released() -> &'static Self {
        static SHELF: OnceLock<Shelf> = OnceLock::new();
        SHELF.get_or_init(|| {
            #[cfg(feature = "test-support")]
            if let Some(folder) = std::env::var_os(TEST_SKILLS_ENV) {
                return Self::from_folder(folder.as_ref());
            }
            let read = |files: &&[(&str, &[u8])]| Package::from_files(files.iter().copied());
            Self {
                packages: (RELEASED.iter().map(read))
                    .collect::<Result<_, _>>()
                    .expect("a released skill is good"),
            }
        })
    }

    /// The packages in the folders in `folder`, as if BetterStudio came with them.
    #[cfg(feature = "test-support")]
    pub fn from_folder(folder: &std::path::Path) -> Self {
        let folders = std::fs::read_dir(folder).expect("the test's skills can be listed");
        let read = |entry: std::io::Result<std::fs::DirEntry>| {
            Package::read_folder(&entry.expect("a folder").path()).expect("a good package")
        };
        Self::with(folders.map(read))
    }

    /// These packages, as if BetterStudio came with them.
    #[cfg(feature = "test-support")]
    pub fn with(packages: impl IntoIterator<Item = Package>) -> Self {
        Self {
            packages: packages.into_iter().collect(),
        }
    }

    /// Exactly this version, by its checksum too.
    pub fn exact(&self, id: &SkillId, pin: &Pin) -> Option<&Package> {
        self.of(id)
            .find(|p| p.manifest().version == pin.version && p.checksum() == pin.sha256)
    }

    /// This version of the skill.
    pub fn version(&self, id: &SkillId, version: SkillVersion) -> Option<&Package> {
        self.of(id).find(|p| p.manifest().version == version)
    }

    /// Whether the version isn't through its checks yet.
    pub(crate) fn is_candidate(package: &Package) -> bool {
        package.manifest().status == Stage::Candidate
    }

    /// The version to install when nobody names one: the newest that is through its checks.
    pub fn newest(&self, id: &SkillId) -> Option<&Package> {
        self.of(id)
            .filter(|p| !Self::is_candidate(p))
            .max_by_key(|p| p.manifest().version)
    }

    /// Every version of one skill.
    pub fn of(&self, id: &SkillId) -> impl Iterator<Item = &Package> {
        let packages = self.packages.iter();
        packages.filter(move |p| p.manifest().id == *id)
    }

    /// The IDs, in order.
    pub fn ids(&self) -> std::collections::BTreeSet<&SkillId> {
        self.packages.iter().map(|p| &p.manifest().id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a release must hold to: every skill is good, and no version is there twice.
    #[test]
    fn every_released_skill_is_good() {
        let mut seen = std::collections::BTreeSet::new();
        for files in RELEASED {
            let package = Package::from_files(files.iter().copied()).unwrap();
            let m = package.manifest();
            package.check(&[]).unwrap();
            assert!(seen.insert((m.id.clone(), m.version)), "{} twice", m.id);
        }
    }
}
