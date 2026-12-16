//! Mappings: Rojo project files and Script Sync's `sync.json` (decision 0009 rules 3–5; roadmap
//! 1.6 plan, Phase 3.2). Every test name starts with `mapping_` so the phase's command selects
//! them.

mod support;

use std::fs;

use betterstudio_adapter_filesystem::mapping::{MappingErrorKind, SyncTool};
use betterstudio_adapter_filesystem::{
    FileMapping, MappedScript, Mapping, RunContext, ScriptClass, UnmappedReason, WarningReason,
};
use betterstudio_protocol::ErrorCode;
use support::{TestRoots, fixture, link_folder, write};

fn script(studio_path: &str, class: ScriptClass, run_context: Option<RunContext>) -> FileMapping {
    FileMapping::Mapped(MappedScript {
        studio_path: studio_path.to_string(),
        class,
        run_context,
    })
}

fn unmapped(reason: UnmappedReason) -> FileMapping {
    FileMapping::Unmapped(reason)
}

fn listed(mapping: &Mapping) -> Vec<(&str, &FileMapping)> {
    mapping
        .files()
        .iter()
        .map(|entry| (entry.path.as_str(), &entry.mapping))
        .collect()
}

fn warning_reasons(mapping: &Mapping) -> Vec<(WarningReason, Option<&str>)> {
    mapping
        .warnings()
        .iter()
        .map(|w| (w.reason, w.path.as_deref()))
        .collect()
}

#[test]
fn mapping_rojo_basic_follows_rojos_naming() {
    use ScriptClass::*;
    let roots = TestRoots::new(&fixture("rojo-basic"));
    let mapping = Mapping::load(&roots).unwrap();
    assert_eq!(mapping.tool(), Some(SyncTool::Rojo));
    assert_eq!(mapping.source_file(), Some("default.project.json"));
    assert_eq!(mapping.project_file(), Some("default.project.json"));
    assert_eq!(
        listed(&mapping),
        vec![
            (
                "src/Boot.server.luau",
                &script("ServerStorage.Boot", Script, None)
            ),
            (
                "src/client/Input.client.luau",
                &script(
                    "StarterPlayer.StarterPlayerScripts.Input",
                    LocalScript,
                    None
                )
            ),
            (
                "src/server/Door.server.luau",
                &script("ServerScriptService.Door", Script, None)
            ),
            (
                "src/server/Lights/Helper.luau",
                &script("ServerScriptService.Lights.Helper", ModuleScript, None)
            ),
            (
                "src/server/Lights/init.server.luau",
                &script("ServerScriptService.Lights", Script, None)
            ),
            (
                "src/shared/Config.luau",
                &script("ReplicatedStorage.Shared.Config", ModuleScript, None)
            ),
            (
                "src/shared/Util.lua",
                &script("ReplicatedStorage.Shared.Util", ModuleScript, None)
            ),
        ]
    );
    // `$properties` and `$ignoreUnknownInstances` are ignored with a warning.
    assert_eq!(
        warning_reasons(&mapping),
        vec![
            (WarningReason::Ignored, Some("Workspace")),
            (WarningReason::Ignored, Some("Workspace")),
        ]
    );
}

#[test]
fn mapping_rojo_lookup_of_unlisted_and_new_files() {
    use ScriptClass::*;
    let roots = TestRoots::new(&fixture("rojo-basic"));
    let mapping = Mapping::load(&roots).unwrap();
    let lookup = |path: &str| mapping.lookup(&roots, path).unwrap().mapping;
    assert_eq!(
        lookup("src/server/New.server.luau"),
        script("ServerScriptService.New", Script, None)
    );
    assert_eq!(
        lookup("src/server/Sub/Deep.client.luau"),
        script("ServerScriptService.Sub.Deep", LocalScript, None)
    );
    assert_eq!(
        lookup("./src/shared/../shared/Config.luau"),
        script("ReplicatedStorage.Shared.Config", ModuleScript, None)
    );
    // A new file whose name clashes, without regard to case, with an existing script.
    assert_eq!(
        lookup("src/server/door.luau"),
        unmapped(UnmappedReason::DuplicateName)
    );
    // A second init script in a folder that has one.
    assert_eq!(
        lookup("src/server/Lights/init.luau"),
        unmapped(UnmappedReason::DuplicateInit)
    );
    assert_eq!(
        lookup("src/server/Notes.txt"),
        unmapped(UnmappedReason::NotAScript)
    );
    assert_eq!(
        lookup("other/Thing.luau"),
        unmapped(UnmappedReason::NotInMapping)
    );
    assert_eq!(
        lookup("src/server/Two.Parts.luau"),
        unmapped(UnmappedReason::NameHasDot)
    );
    let entry = mapping.lookup(&roots, "src/shared/Config.luau").unwrap();
    assert_eq!(entry.path, "src/shared/Config.luau");
    let refused = mapping.lookup(&roots, "../escape.luau").unwrap_err();
    assert_eq!(refused.code, ErrorCode::PathOutsideProject);
}

#[test]
fn mapping_reverse_lookup_from_a_studio_path() {
    let roots = TestRoots::new(&fixture("rojo-basic"));
    let mapping = Mapping::load(&roots).unwrap();
    let path_of = |studio: &str| mapping.reverse(studio).map(|e| e.path.as_str());
    assert_eq!(
        path_of("ServerScriptService.Door"),
        Some("src/server/Door.server.luau")
    );
    assert_eq!(
        path_of("ServerScriptService.Lights"),
        Some("src/server/Lights/init.server.luau")
    );
    assert_eq!(
        path_of("replicatedstorage.shared.config"),
        Some("src/shared/Config.luau")
    );
    assert_eq!(path_of("ServerScriptService.Missing"), None);
}

#[test]
fn mapping_rojo_without_legacy_scripts_sets_run_context() {
    use RunContext::*;
    use ScriptClass::*;
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "default.project.json",
        r#"{ "name": "x", "emitLegacyScripts": false,
             "tree": { "$className": "DataModel",
                       "ServerScriptService": { "$path": "src" } } }"#,
    );
    write(dir.path(), "src/A.server.luau", "");
    write(dir.path(), "src/B.client.luau", "");
    write(dir.path(), "src/C.luau", "");
    let roots = TestRoots::new(dir.path());
    let mapping = Mapping::load(&roots).unwrap();
    assert_eq!(
        listed(&mapping),
        vec![
            (
                "src/A.server.luau",
                &script("ServerScriptService.A", Script, Some(Server))
            ),
            (
                "src/B.client.luau",
                &script("ServerScriptService.B", Script, Some(Client))
            ),
            (
                "src/C.luau",
                &script("ServerScriptService.C", ModuleScript, None)
            ),
        ]
    );
}

#[test]
fn mapping_rojo_outside_root_refuses_only_that_entry() {
    let roots = TestRoots::new(&fixture("rojo-outside-root"));
    let mapping = Mapping::load(&roots).unwrap();
    assert_eq!(
        listed(&mapping),
        vec![(
            "src/server/Main.server.luau",
            &script("ServerScriptService.Main", ScriptClass::Script, None)
        )]
    );
    assert_eq!(
        warning_reasons(&mapping),
        vec![(WarningReason::PathOutsideProject, Some("../outside-shared"))]
    );
}

#[test]
fn mapping_link_leading_outside_is_refused() {
    let outer = tempfile::tempdir().unwrap();
    let project = outer.path().join("game");
    let outside = outer.path().join("outside");
    write(&outside, "Hidden.server.luau", "print('outside')");
    write(&project, "src/Inside.server.luau", "");
    write(
        &project,
        ".betterstudio/sync.json",
        r#"{ "format_version": 1, "tool": "script_sync",
             "folders": [ { "dir": "src", "studio_path": "ServerScriptService" },
                          { "dir": "linked", "studio_path": "ServerStorage" } ] }"#,
    );
    link_folder(&outside, &project.join("src").join("Escape"));
    link_folder(&outside, &project.join("linked"));
    let roots = TestRoots::new(&project);
    let mapping = Mapping::load(&roots).unwrap();
    assert_eq!(
        listed(&mapping),
        vec![(
            "src/Inside.server.luau",
            &script(
                "ServerScriptService.Inside",
                ScriptClass::Script,
                Some(RunContext::Server)
            )
        )]
    );
    let reasons = warning_reasons(&mapping);
    assert!(
        reasons.contains(&(WarningReason::PathOutsideProject, Some("src/Escape"))),
        "{reasons:?}"
    );
    assert!(
        reasons.contains(&(WarningReason::PathOutsideProject, Some("linked"))),
        "{reasons:?}"
    );
    assert!(
        mapping
            .lookup(&roots, "src/Escape/Hidden.server.luau")
            .is_err()
    );
}

#[test]
fn mapping_script_sync_basic_follows_script_syncs_naming() {
    use RunContext::*;
    use ScriptClass::*;
    let roots = TestRoots::new(&fixture("script-sync-basic"));
    let mapping = Mapping::load(&roots).unwrap();
    assert_eq!(mapping.tool(), Some(SyncTool::ScriptSync));
    assert_eq!(mapping.source_file(), Some(".betterstudio/sync.json"));
    assert_eq!(mapping.project_file(), None);
    assert!(mapping.warnings().is_empty(), "{:?}", mapping.warnings());
    assert_eq!(
        listed(&mapping),
        vec![
            (
                "src/client/Camera.client.luau",
                &script(
                    "StarterPlayer.StarterPlayerScripts.Camera",
                    Script,
                    Some(Client)
                )
            ),
            (
                "src/client/Hud.local.luau",
                &script("StarterPlayer.StarterPlayerScripts.Hud", LocalScript, None)
            ),
            (
                "src/server/Config.luau",
                &script("ServerScriptService.Server.Config", ModuleScript, None)
            ),
            (
                "src/server/Door.server.luau",
                &script("ServerScriptService.Server.Door", Script, Some(Server))
            ),
            (
                "src/server/Old.legacy.luau",
                &script("ServerScriptService.Server.Old", Script, Some(Legacy))
            ),
            (
                "src/server/Tools/Hammer.luau",
                &script(
                    "ServerScriptService.Server.Tools.Hammer",
                    ModuleScript,
                    None
                )
            ),
            (
                "src/server/Tools/init.server.luau",
                &script("ServerScriptService.Server.Tools", Script, Some(Server))
            ),
        ]
    );
}

#[test]
fn mapping_script_sync_bad_names_are_unmapped_with_reasons() {
    use UnmappedReason::*;
    let roots = TestRoots::new(&fixture("script-sync-bad-names"));
    let mapping = Mapping::load(&roots).unwrap();
    assert_eq!(
        listed(&mapping),
        vec![
            // `DOOR` and `Door` clash without regard to case.
            ("src/DOOR.server.luau", &unmapped(DuplicateName)),
            ("src/Door.luau", &unmapped(DuplicateName)),
            (
                "src/Good.server.luau",
                &script(
                    "ServerScriptService.Game.Good",
                    ScriptClass::Script,
                    Some(RunContext::Server)
                )
            ),
            // `.lua` counts the same as `.luau`.
            ("src/Lamp.luau", &unmapped(DuplicateName)),
            ("src/Lamp.server.lua", &unmapped(DuplicateName)),
            (
                "src/Pack/Inner.luau",
                &script(
                    "ServerScriptService.Game.Pack.Inner",
                    ScriptClass::ModuleScript,
                    None
                )
            ),
            ("src/Pack/init.luau", &unmapped(DuplicateInit)),
            ("src/Pack/init.server.luau", &unmapped(DuplicateInit)),
            ("src/Tool.plugin.luau", &unmapped(Unsupported)),
            ("src/Two.Parts.luau", &unmapped(NameHasDot)),
        ]
    );
    assert_eq!(
        warning_reasons(&mapping),
        vec![(WarningReason::Unsupported, Some("src/Tool.plugin.luau"))]
    );
}

#[test]
fn mapping_case_only_clash_between_a_file_and_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        ".betterstudio/sync.json",
        r#"{ "format_version": 1, "tool": "script_sync",
             "folders": [ { "dir": "src", "studio_path": "ServerScriptService" } ] }"#,
    );
    write(dir.path(), "src/Door.luau", "");
    write(dir.path(), "src/door/Inner.luau", "");
    write(dir.path(), "src/Other.luau", "");
    let roots = TestRoots::new(dir.path());
    let mapping = Mapping::load(&roots).unwrap();
    assert_eq!(
        listed(&mapping),
        vec![
            ("src/Door.luau", &unmapped(UnmappedReason::DuplicateName)),
            (
                "src/Other.luau",
                &script("ServerScriptService.Other", ScriptClass::ModuleScript, None)
            ),
            (
                "src/door/Inner.luau",
                &unmapped(UnmappedReason::DuplicateName)
            ),
        ]
    );
    // A new file in the clashing folder is unmapped too.
    assert_eq!(
        mapping.lookup(&roots, "src/door/New.luau").unwrap().mapping,
        unmapped(UnmappedReason::DuplicateName)
    );
}

#[cfg(unix)]
#[test]
fn mapping_script_sync_refuses_characters_other_systems_cant_store() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        ".betterstudio/sync.json",
        r#"{ "format_version": 1, "tool": "script_sync",
             "folders": [ { "dir": "src", "studio_path": "ServerScriptService" } ] }"#,
    );
    write(dir.path(), "src/What?.luau", "");
    write(dir.path(), "src/a:b.server.luau", "");
    let roots = TestRoots::new(dir.path());
    let mapping = Mapping::load(&roots).unwrap();
    assert_eq!(
        listed(&mapping),
        vec![
            ("src/What?.luau", &unmapped(UnmappedReason::InvalidName)),
            (
                "src/a:b.server.luau",
                &unmapped(UnmappedReason::InvalidName)
            ),
        ]
    );
}

#[test]
fn mapping_paths_use_forward_slashes() {
    let roots = TestRoots::new(&fixture("script-sync-basic"));
    let mapping = Mapping::load(&roots).unwrap();
    assert!(!mapping.files().is_empty());
    for entry in mapping.files() {
        assert!(!entry.path.contains('\\'), "{}", entry.path);
    }
}

#[cfg(windows)]
#[test]
fn mapping_accepts_windows_separators() {
    let roots = TestRoots::new(&fixture("script-sync-basic"));
    let mapping = Mapping::load(&roots).unwrap();
    let entry = mapping
        .lookup(&roots, r"src\server\Tools\Hammer.luau")
        .unwrap();
    assert_eq!(entry.path, "src/server/Tools/Hammer.luau");
    assert_eq!(
        entry.mapping,
        script(
            "ServerScriptService.Server.Tools.Hammer",
            ScriptClass::ModuleScript,
            None
        )
    );
    // Windows names compare without case.
    let entry = mapping
        .lookup(&roots, r"SRC\Server\door.server.luau")
        .unwrap();
    assert!(entry.mapping.script().is_some(), "{entry:?}");
}

#[test]
fn mapping_without_a_sync_tool() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "src/A.server.luau", "");
    let roots = TestRoots::new(dir.path());
    let mapping = Mapping::load(&roots).unwrap();
    assert_eq!(mapping.tool(), None);
    assert_eq!(mapping.source_file(), None);
    assert!(mapping.files().is_empty());
    assert_eq!(
        mapping.lookup(&roots, "src/A.server.luau").unwrap().mapping,
        unmapped(UnmappedReason::NoSyncTool)
    );
}

#[test]
fn mapping_sync_json_naming_a_rojo_project() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        ".betterstudio/sync.json",
        r#"{ "format_version": 1, "tool": "rojo", "project_file": "game/place.project.json" }"#,
    );
    write(
        dir.path(),
        "game/place.project.json",
        r#"{ "tree": { "$className": "DataModel", "ServerScriptService": { "$path": "src" } } }"#,
    );
    write(dir.path(), "game/src/A.server.luau", "");
    let roots = TestRoots::new(dir.path());
    let mapping = Mapping::load(&roots).unwrap();
    assert_eq!(mapping.tool(), Some(SyncTool::Rojo));
    assert_eq!(mapping.source_file(), Some(".betterstudio/sync.json"));
    assert_eq!(mapping.project_file(), Some("game/place.project.json"));
    // `$path` is relative to the folder holding the project file.
    assert_eq!(
        listed(&mapping),
        vec![(
            "game/src/A.server.luau",
            &script("ServerScriptService.A", ScriptClass::Script, None)
        )]
    );
    // A missing project file is an error naming it.
    write(
        dir.path(),
        ".betterstudio/sync.json",
        r#"{ "format_version": 1, "tool": "rojo", "project_file": "nope.project.json" }"#,
    );
    let err = Mapping::load(&roots).unwrap_err();
    assert_eq!(err.file, "nope.project.json");
    assert_eq!(err.kind, MappingErrorKind::Missing);
}

#[test]
fn mapping_sync_json_is_refused_as_a_whole_without_echoing_contents() {
    let dir = tempfile::tempdir().unwrap();
    let roots = TestRoots::new(dir.path());
    let load = |text: &str| {
        write(dir.path(), ".betterstudio/sync.json", text);
        Mapping::load(&roots).unwrap_err()
    };
    let err = load(r#"{ "format_version": 2, "tool": "script_sync", "folders": [] }"#);
    assert_eq!(err.kind, MappingErrorKind::UnsupportedFormatVersion);
    assert_eq!(err.file, ".betterstudio/sync.json");
    assert_eq!(err.code(), ErrorCode::InvalidRequest);

    let err = load(
        r#"{ "format_version": 1, "tool": "script_sync", "folders": [], "zz_marker_field": 1 }"#,
    );
    assert!(
        matches!(err.kind, MappingErrorKind::InvalidShape { .. }),
        "{err:?}"
    );
    let shown = err.to_operation_error();
    assert!(!shown.message.contains("zz_marker"), "{}", shown.message);
    assert!(!shown.details.unwrap().to_string().contains("zz_marker"));

    let err = load(r#"{ "format_version": 1, "tool": "script_sync", zz_marker }"#);
    assert!(
        matches!(err.kind, MappingErrorKind::Malformed { line: 1, .. }),
        "{err:?}"
    );
    assert!(!err.to_string().contains("zz_marker"));

    let err = load(&format!(
        r#"{{ "format_version": 1, "x": {}1{} }}"#,
        "[".repeat(70),
        "]".repeat(70)
    ));
    assert_eq!(err.kind, MappingErrorKind::TooDeep);

    let err = load(&format!(
        r#"{{ "format_version": 1, "pad": "{}" }}"#,
        "a".repeat(1024 * 1024)
    ));
    assert_eq!(err.kind, MappingErrorKind::TooLarge);

    let err = load("[1, 2]");
    assert_eq!(err.kind, MappingErrorKind::NotAnObject);
}

#[test]
fn mapping_sync_json_refuses_bad_folders_and_keeps_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        ".betterstudio/sync.json",
        r#"{ "format_version": 1, "tool": "script_sync", "folders": [
            { "dir": "a", "studio_path": "ServerScriptService.A" },
            { "dir": "a/inner", "studio_path": "ServerScriptService.Inner" },
            { "dir": "b", "studio_path": "ServerScriptService.Same" },
            { "dir": "c", "studio_path": "serverscriptservice.same" },
            { "dir": "d", "studio_path": "Bad..Path" },
            { "dir": "../escape", "studio_path": "ServerStorage" },
            { "dir": "missing", "studio_path": "ServerStorage.Missing" },
            { "dir": "good", "studio_path": "ServerStorage.Good" }
        ] }"#,
    );
    for file in [
        "a/A.luau",
        "a/inner/I.luau",
        "b/B.luau",
        "c/C.luau",
        "d/D.luau",
        "good/G.luau",
    ] {
        write(dir.path(), file, "");
    }
    let roots = TestRoots::new(dir.path());
    let mapping = Mapping::load(&roots).unwrap();
    assert_eq!(
        listed(&mapping),
        vec![(
            "good/G.luau",
            &script("ServerStorage.Good.G", ScriptClass::ModuleScript, None)
        )]
    );
    assert_eq!(
        warning_reasons(&mapping),
        vec![
            (WarningReason::InvalidStudioPath, Some("d")),
            (WarningReason::PathOutsideProject, Some("../escape")),
            (WarningReason::MissingPath, Some("missing")),
            (WarningReason::OverlappingFolders, Some("a")),
            (WarningReason::DuplicateStudioPath, Some("b")),
        ]
    );
    assert_eq!(
        mapping.lookup(&roots, "a/A.luau").unwrap().mapping,
        unmapped(UnmappedReason::NotInMapping)
    );
}

#[test]
fn mapping_files_under_an_extra_root_are_outside_the_project_folder() {
    let outer = tempfile::tempdir().unwrap();
    let project = outer.path().join("game");
    let shared = outer.path().join("shared");
    write(&shared, "S.luau", "");
    write(&project, "src/A.luau", "");
    let shared_abs = fs::canonicalize(&shared).unwrap();
    let sync = serde_json::json!({
        "format_version": 1, "tool": "script_sync",
        "folders": [
            { "dir": "src", "studio_path": "ServerScriptService" },
            { "dir": shared_abs.to_str().unwrap(), "studio_path": "ServerStorage" }
        ]
    });
    write(&project, ".betterstudio/sync.json", &sync.to_string());
    let roots = TestRoots::with_extra(&project, &[&shared]);
    let mapping = Mapping::load(&roots).unwrap();
    assert_eq!(
        listed(&mapping),
        vec![(
            "src/A.luau",
            &script("ServerScriptService.A", ScriptClass::ModuleScript, None)
        )]
    );
    assert_eq!(mapping.warnings().len(), 1);
    assert_eq!(
        mapping.warnings()[0].reason,
        WarningReason::OutsideProjectFolder
    );
    let in_shared = shared_abs.join("S.luau");
    assert_eq!(
        mapping
            .lookup(&roots, in_shared.to_str().unwrap())
            .unwrap()
            .mapping,
        unmapped(UnmappedReason::OutsideProjectFolder)
    );
}

#[test]
fn mapping_rojo_unsupported_features_are_warnings() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "default.project.json",
        r#"{ "tree": { "$className": "DataModel",
               "ServerScriptService": { "$path": "src" },
               "Workspace": { "Map": { "$path": "map.rbxm" } },
               "Bad.Key": { "$path": "other" },
               "ReplicatedStorage": { "$path": { "optional": "not-there" } } },
             "globIgnorePaths": ["**/*.spec.luau"] }"#,
    );
    write(dir.path(), "src/Main.server.luau", "");
    write(dir.path(), "src/Tool.plugin.luau", "");
    write(dir.path(), "src/Main.meta.json", "{}");
    write(dir.path(), "src/Nested/default.project.json", "{}");
    write(dir.path(), "src/Nested/N.luau", "");
    write(dir.path(), "map.rbxm", "");
    write(dir.path(), "other/O.luau", "");
    let roots = TestRoots::new(dir.path());
    let mapping = Mapping::load(&roots).unwrap();
    assert_eq!(
        listed(&mapping),
        vec![
            ("other/O.luau", &unmapped(UnmappedReason::NameHasDot)),
            (
                "src/Main.server.luau",
                &script("ServerScriptService.Main", ScriptClass::Script, None)
            ),
            ("src/Nested/N.luau", &unmapped(UnmappedReason::Unsupported)),
            (
                "src/Tool.plugin.luau",
                &unmapped(UnmappedReason::Unsupported)
            ),
        ]
    );
    let reasons = warning_reasons(&mapping);
    for want in [
        (WarningReason::Ignored, Some("default.project.json")),
        (WarningReason::NameHasDot, Some("Bad.Key")),
        (WarningReason::Ignored, Some("src/Main.meta.json")),
        (WarningReason::Unsupported, Some("src/Nested")),
        (WarningReason::Unsupported, Some("src/Tool.plugin.luau")),
        (WarningReason::Unsupported, Some("map.rbxm")),
    ] {
        assert!(reasons.contains(&want), "{want:?} not in {reasons:?}");
    }
    // An optional `$path` that is missing isn't warned about.
    assert!(!reasons.iter().any(|(_, p)| *p == Some("not-there")));
}

#[test]
fn mapping_rojo_project_that_isnt_a_place() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "default.project.json",
        r#"{ "tree": { "$path": "src" } }"#,
    );
    write(dir.path(), "src/A.luau", "");
    let roots = TestRoots::new(dir.path());
    let mapping = Mapping::load(&roots).unwrap();
    assert!(mapping.files().is_empty());
    assert_eq!(
        warning_reasons(&mapping),
        vec![(WarningReason::NotAPlace, Some("default.project.json"))]
    );
}
