//! `.betterstudio/sync.json`: the sync tool and mapping a person declares (decision 0009 rule 3).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where the file lives, relative to the project folder.
pub const SYNC_FILE: &str = ".betterstudio/sync.json";

/// The only `format_version` this build reads and writes.
pub const SYNC_FORMAT_VERSION: u32 = 1;

/// `.betterstudio/sync.json`: which sync tool a project uses and, for Script Sync, which folders
/// map to which Studio instances (decision 0009 rule 3). Written by `betterstudio sync map`
/// with the person's permission; unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "tool", rename_all = "snake_case", deny_unknown_fields)]
pub enum SyncFile {
    /// Roblox Studio's built-in Script Sync, which keeps its own mapping inside the place, where
    /// BetterStudio can't read it, so the person declares it here.
    ScriptSync {
        /// Always `1`.
        format_version: u32,
        /// The synced folders. `dir`s may not overlap, and two entries may not name the same
        /// `studio_path`.
        folders: Vec<SyncFolder>,
    },
    /// Rojo, with its project file.
    Rojo {
        /// Always `1`.
        format_version: u32,
        /// The Rojo project file, relative to the project folder. Default `default.project.json`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_file: Option<String>,
    },
}

impl SyncFile {
    /// The file's `format_version`.
    pub fn format_version(&self) -> u32 {
        match self {
            SyncFile::ScriptSync { format_version, .. } | SyncFile::Rojo { format_version, .. } => {
                *format_version
            }
        }
    }
}

/// One folder Script Sync keeps in step with a Studio instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncFolder {
    /// The folder, relative to the project folder, with `/` separators.
    pub dir: String,
    /// The Studio instance whose children are the folder's contents, as a dot path such as
    /// `ServerScriptService.Server`.
    pub studio_path: String,
}

/// Whether `path` is a dot path of non-empty names, such as `ServerScriptService.Server`.
pub fn is_dot_path(path: &str) -> bool {
    !path.is_empty() && path.split('.').all(|name| !name.is_empty())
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

    #[test]
    fn dot_paths() {
        assert!(is_dot_path("ServerScriptService"));
        assert!(is_dot_path("ServerScriptService.Server"));
        for bad in ["", ".", "A.", ".A", "A..B"] {
            assert!(!is_dot_path(bad), "{bad}");
        }
    }
}
