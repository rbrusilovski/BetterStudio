//! `.betterstudio/sync.json`: the sync tool and mapping a person declares (decision 0009 rule 3).
//!
//! The file's types live in `betterstudio-protocol`, so the SDK can publish their schema
//! (`sync-mapping`). The rules a mapping must meet live here once, in [`validate_sync_file`]:
//! the loader applies them when it reads the file, and the CLI's `sync map` applies them before
//! it writes one.

use std::fmt;

pub use betterstudio_protocol::{
    SYNC_MAPPING_FORMAT_VERSION as SYNC_FORMAT_VERSION, SyncFile, SyncFolder,
};

use crate::roots;

/// Where the file lives, relative to the project folder.
pub const SYNC_FILE: &str = ".betterstudio/sync.json";

/// Whether `path` is a dot path of non-empty names, such as `ServerScriptService.Server`.
pub fn is_dot_path(path: &str) -> bool {
    !path.is_empty() && path.split('.').all(|name| !name.is_empty())
}

/// Whether this build reads a `sync.json` with this `format_version`.
pub(crate) fn format_version_supported(version: u64) -> bool {
    version == u64::from(SYNC_FORMAT_VERSION)
}

/// Which `sync.json` rule a [`SyncMappingProblem`] breaks (decision 0009 rule 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SyncMappingRule {
    /// `format_version` isn't one this build reads.
    UnsupportedFormatVersion,
    /// A folder's `studio_path` isn't a dot path of non-empty names.
    InvalidStudioPath,
    /// Two folders' `dir`s overlap: one is the other or inside it.
    OverlappingFolders,
    /// Two folders name the same `studio_path`, compared case-insensitively as Studio does.
    DuplicateStudioPath,
}

impl SyncMappingRule {
    /// A short snake_case name.
    pub fn as_str(self) -> &'static str {
        match self {
            SyncMappingRule::UnsupportedFormatVersion => "unsupported_format_version",
            SyncMappingRule::InvalidStudioPath => "invalid_studio_path",
            SyncMappingRule::OverlappingFolders => "overlapping_folders",
            SyncMappingRule::DuplicateStudioPath => "duplicate_studio_path",
        }
    }
}

impl fmt::Display for SyncMappingRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One way a `sync.json` mapping breaks decision 0009 rule 3's rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncMappingProblem {
    /// The rule broken.
    pub rule: SyncMappingRule,
    /// The folders involved, as indexes into the mapping's `folders`, ascending: none for
    /// [`SyncMappingRule::UnsupportedFormatVersion`], one for
    /// [`SyncMappingRule::InvalidStudioPath`], two for a pair.
    pub folders: Vec<usize>,
    /// What is wrong, for people, naming the `dir`s involved as written.
    pub message: String,
}

/// Checks a `sync.json` mapping against decision 0009 rule 3, returning every problem found, in
/// order (empty when the mapping is valid). It reads no file and checks no path against the
/// roots: callers resolve each `dir` through [`crate::RootCheck`] themselves, and should pass
/// the resolved project-relative form (as the loader does) so two spellings of one folder
/// compare equal.
///
/// - `format_version` must be [`SYNC_FORMAT_VERSION`]. When it isn't, that is the only problem
///   reported, since the other rules may not apply to another version.
/// - For `script_sync`, each `studio_path` must be a dot path ([`is_dot_path`]); a folder that
///   breaks this is reported alone and not compared with the others.
/// - No two of the remaining folders may overlap. `dir`s are compared as `/`-separated parts
///   (a `\` counts as `/`, and empty and `.` parts are dropped, so `./a/` is `a`), case-
///   insensitively where this OS's file system is, one being the other or inside it.
/// - No two of them may name the same `studio_path`, compared case-insensitively. A pair that
///   both overlaps and shares a `studio_path` is reported once, as overlapping.
///
/// A `rojo` mapping has only the `format_version` rule.
pub fn validate_sync_file(file: &SyncFile) -> Vec<SyncMappingProblem> {
    if !format_version_supported(u64::from(file.format_version())) {
        return vec![SyncMappingProblem {
            rule: SyncMappingRule::UnsupportedFormatVersion,
            folders: Vec::new(),
            message: format!(
                "format_version {} isn't one this build reads (it reads {SYNC_FORMAT_VERSION})",
                file.format_version()
            ),
        }];
    }
    let SyncFile::ScriptSync { folders, .. } = file else {
        return Vec::new();
    };
    let mut problems = Vec::new();
    let mut compared: Vec<(usize, String, String)> = Vec::new();
    for (index, folder) in folders.iter().enumerate() {
        if !is_dot_path(&folder.studio_path) {
            problems.push(SyncMappingProblem {
                rule: SyncMappingRule::InvalidStudioPath,
                folders: vec![index],
                message: format!(
                    "`{}`'s studio_path {:?} isn't a dot path of non-empty names",
                    folder.dir, folder.studio_path
                ),
            });
            continue;
        }
        compared.push((
            index,
            normalise_dir(&folder.dir),
            folder.studio_path.to_lowercase(),
        ));
    }
    for (i, a) in compared.iter().enumerate() {
        for b in &compared[i + 1..] {
            let overlap =
                roots::strip_dir(&a.1, &b.1).is_some() || roots::strip_dir(&b.1, &a.1).is_some();
            let rule = if overlap {
                SyncMappingRule::OverlappingFolders
            } else if a.2 == b.2 {
                SyncMappingRule::DuplicateStudioPath
            } else {
                continue;
            };
            let why = match rule {
                SyncMappingRule::OverlappingFolders => "overlap",
                _ => "name the same studio_path",
            };
            problems.push(SyncMappingProblem {
                rule,
                folders: vec![a.0, b.0],
                message: format!("`{}` and `{}` {why}", folders[a.0].dir, folders[b.0].dir),
            });
        }
    }
    problems
}

/// Whether two `sync.json` `dir`s name the same folder, compared as [`validate_sync_file`]
/// compares them (`/`-separated parts, a `\` counting as `/`, empty and `.` parts dropped,
/// case-insensitively where this OS's file system is). `sync map` uses it to replace an entry
/// for the folder it is given instead of adding a second one.
pub fn same_sync_dir(a: &str, b: &str) -> bool {
    let (a, b) = (normalise_dir(a), normalise_dir(b));
    if a == "." || b == "." {
        return a == b;
    }
    roots::strip_dir(&a, &b).is_some_and(|rest| rest.is_empty())
        && roots::strip_dir(&b, &a).is_some_and(|rest| rest.is_empty())
}

/// A `dir` as `/`-separated parts with empty and `.` parts dropped; `.` for none.
fn normalise_dir(dir: &str) -> String {
    let parts: Vec<&str> = dir
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn script_sync_shape_round_trips() {
        let value = json!({
            "format_version": 1,
            "tool": "script_sync",
            "folders": [{ "dir": "src/server", "studio_path": "ServerScriptService.Server" }]
        });
        let file: SyncFile = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(
            file,
            SyncFile::ScriptSync {
                format_version: 1,
                folders: vec![SyncFolder {
                    dir: "src/server".into(),
                    studio_path: "ServerScriptService.Server".into()
                }]
            }
        );
        assert_eq!(serde_json::to_value(&file).unwrap(), value);
    }

    #[test]
    fn rojo_shape_and_unknown_fields() {
        let file: SyncFile = serde_json::from_value(
            json!({ "format_version": 1, "tool": "rojo", "project_file": "game.project.json" }),
        )
        .unwrap();
        assert_eq!(
            file,
            SyncFile::Rojo {
                format_version: 1,
                project_file: Some("game.project.json".into())
            }
        );
        for bad in [
            json!({ "format_version": 1, "tool": "rojo", "extra": true }),
            json!({ "format_version": 1, "tool": "script_sync", "folders": [], "x": 1 }),
            json!({ "format_version": 1, "tool": "script_sync",
                    "folders": [{ "dir": "a", "studio_path": "B", "c": 1 }] }),
            json!({ "format_version": 1, "tool": "argon" }),
            json!({ "format_version": 1 }),
        ] {
            assert!(
                serde_json::from_value::<SyncFile>(bad.clone()).is_err(),
                "{bad}"
            );
        }
    }

    fn folder(dir: &str, studio_path: &str) -> SyncFolder {
        SyncFolder {
            dir: dir.into(),
            studio_path: studio_path.into(),
        }
    }

    fn script_sync(folders: Vec<SyncFolder>) -> SyncFile {
        SyncFile::ScriptSync {
            format_version: SYNC_FORMAT_VERSION,
            folders,
        }
    }

    fn rules(problems: &[SyncMappingProblem]) -> Vec<(SyncMappingRule, Vec<usize>)> {
        problems
            .iter()
            .map(|p| (p.rule, p.folders.clone()))
            .collect()
    }

    #[test]
    fn validate_accepts_separate_folders() {
        let file = script_sync(vec![
            folder("scripts/ServerScriptService", "ServerScriptService"),
            folder("scripts/Server", "ServerStorage.Server"),
            folder("shared", "ReplicatedStorage.Shared"),
        ]);
        assert_eq!(validate_sync_file(&file), Vec::new());
        let rojo = SyncFile::Rojo {
            format_version: SYNC_FORMAT_VERSION,
            project_file: None,
        };
        assert_eq!(validate_sync_file(&rojo), Vec::new());
    }

    #[test]
    fn validate_refuses_another_format_version_alone() {
        let file = SyncFile::ScriptSync {
            format_version: 2,
            folders: vec![folder("a", ""), folder("a", "A")],
        };
        assert_eq!(
            rules(&validate_sync_file(&file)),
            vec![(SyncMappingRule::UnsupportedFormatVersion, vec![])]
        );
        let rojo = SyncFile::Rojo {
            format_version: 0,
            project_file: None,
        };
        assert_eq!(
            rules(&validate_sync_file(&rojo)),
            vec![(SyncMappingRule::UnsupportedFormatVersion, vec![])]
        );
    }

    #[test]
    fn validate_duplicate_studio_path_ignores_case() {
        let file = script_sync(vec![
            folder("a", "ServerScriptService.Server"),
            folder("b", "serverscriptservice.server"),
        ]);
        let problems = validate_sync_file(&file);
        assert_eq!(
            rules(&problems),
            vec![(SyncMappingRule::DuplicateStudioPath, vec![0, 1])]
        );
        assert_eq!(problems[0].message, "`a` and `b` name the same studio_path");
    }

    #[test]
    fn validate_overlap_compares_whole_parts() {
        let file = script_sync(vec![
            folder("scripts", "A"),
            folder("./scripts/ServerScriptService/", "B"),
            folder("scripts/Server", "C"),
            folder("other", "D"),
            folder("other\\inner", "D"),
        ]);
        assert_eq!(
            rules(&validate_sync_file(&file)),
            vec![
                (SyncMappingRule::OverlappingFolders, vec![0, 1]),
                (SyncMappingRule::OverlappingFolders, vec![0, 2]),
                // Overlapping and the same studio_path: reported once, as overlapping.
                (SyncMappingRule::OverlappingFolders, vec![3, 4]),
            ]
        );
        // The project folder itself overlaps everything.
        let file = script_sync(vec![folder(".", "A"), folder("x", "B")]);
        assert_eq!(
            rules(&validate_sync_file(&file)),
            vec![(SyncMappingRule::OverlappingFolders, vec![0, 1])]
        );
    }

    #[test]
    fn validate_overlap_follows_the_file_systems_case_rule() {
        let file = script_sync(vec![folder("Scripts", "A"), folder("scripts/x", "B")]);
        let expected = if roots::CASE_INSENSITIVE {
            vec![(SyncMappingRule::OverlappingFolders, vec![0, 1])]
        } else {
            vec![]
        };
        assert_eq!(rules(&validate_sync_file(&file)), expected);
    }

    #[test]
    fn same_sync_dir_compares_whole_folders_as_validation_does() {
        assert!(same_sync_dir("scripts/server", "./scripts/server/"));
        assert!(same_sync_dir("scripts\\server", "scripts/server"));
        assert!(!same_sync_dir("scripts", "scripts/server"));
        assert!(!same_sync_dir("scripts/server", "scripts"));
        assert!(!same_sync_dir(
            "scripts/Server",
            "scripts/ServerScriptService"
        ));
        assert!(same_sync_dir(".", "./"));
        assert!(!same_sync_dir(".", "scripts"));
        assert_eq!(
            same_sync_dir("Scripts/Server", "scripts/server"),
            roots::CASE_INSENSITIVE
        );
    }

    #[test]
    fn validate_reports_a_bad_studio_path_alone() {
        let file = script_sync(vec![
            folder("a", "Server..Bad"),
            folder("a/b", "Fine"),
            folder("c", ""),
        ]);
        let problems = validate_sync_file(&file);
        assert_eq!(
            rules(&problems),
            vec![
                (SyncMappingRule::InvalidStudioPath, vec![0]),
                (SyncMappingRule::InvalidStudioPath, vec![2]),
            ]
        );
        assert_eq!(problems[0].rule.as_str(), "invalid_studio_path");
    }

    #[test]
    fn dot_paths() {
        assert!(is_dot_path("ServerScriptService"));
        assert!(is_dot_path("ServerScriptService.Server"));
        for bad in ["", ".", "A.", ".A", "A..B"] {
            assert!(!is_dot_path(bad), "{bad}");
        }
    }
}
