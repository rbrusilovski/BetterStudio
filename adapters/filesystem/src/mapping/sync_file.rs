//! `.betterstudio/sync.json`: the sync tool and mapping a person declares (decision 0009 rule 3).
//!
//! The file's types live in `betterstudio-protocol`, so the SDK can publish their schema
//! (`sync-mapping`) and the CLI's `sync map` can write the file, without depending on this crate.

pub use betterstudio_protocol::{
    SYNC_MAPPING_FORMAT_VERSION as SYNC_FORMAT_VERSION, SyncFile, SyncFolder,
};

/// Where the file lives, relative to the project folder.
pub const SYNC_FILE: &str = ".betterstudio/sync.json";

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
