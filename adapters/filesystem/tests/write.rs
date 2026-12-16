//! Safe script writes (decision 0009 rule 9, steps 1, 2 and 5; roadmap 1.6 plan, Phase 3.3).
//! Every test name starts with `write_` so the phase's command selects them.

mod support;

use std::fs;
use std::path::Path;

use betterstudio_adapter_filesystem::write::TEMP_SUFFIX;
use betterstudio_adapter_filesystem::{
    Mapping, UnmappedReason, WriteError, WriteOutcome, file_revision, prepare_write, write_script,
};
use betterstudio_protocol::ErrorCode;
use support::{TestRoots, link_folder, write};

const MARKER: &str = "print('do-not-echo-this')";

/// A Script Sync project with `src` mapped to `ServerScriptService` and one script in it.
fn project(dir: &Path) -> TestRoots {
    write(
        dir,
        ".betterstudio/sync.json",
        r#"{ "format_version": 1, "tool": "script_sync",
             "folders": [ { "dir": "src", "studio_path": "ServerScriptService" } ] }"#,
    );
    write(dir, "src/Door.server.luau", "print('door')\n");
    TestRoots::new(dir)
}

fn leftover_temp_files(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(folder) = stack.pop() {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if entry.file_name().to_string_lossy().ends_with(TEMP_SUFFIX) {
                found.push(path.display().to_string());
            }
        }
    }
    found
}

fn snapshot(path: &Path) -> (Vec<u8>, std::time::SystemTime) {
    (
        fs::read(path).unwrap(),
        fs::metadata(path).unwrap().modified().unwrap(),
    )
}

#[test]
fn write_creates_a_new_file_and_its_folders() {
    let dir = tempfile::tempdir().unwrap();
    let roots = project(dir.path());
    let mapping = Mapping::load(&roots).unwrap();
    let content = "print('new')\n";
    let outcome = write_script(
        &roots,
        &mapping,
        "src/Tools/Hammer.server.luau",
        content,
        None,
    )
    .unwrap();
    assert_eq!(
        outcome,
        WriteOutcome::Written {
            path: "src/Tools/Hammer.server.luau".to_string(),
            created: true,
            revision_before: None,
            revision_after: file_revision(content.as_bytes()),
        }
    );
    assert_eq!(
        fs::read(dir.path().join("src/Tools/Hammer.server.luau")).unwrap(),
        content.as_bytes()
    );
    assert!(leftover_temp_files(dir.path()).is_empty());
}

#[test]
fn write_modifies_a_file_at_the_expected_revision() {
    let dir = tempfile::tempdir().unwrap();
    let roots = project(dir.path());
    let mapping = Mapping::load(&roots).unwrap();
    let before = file_revision(b"print('door')\n");
    let prepared = prepare_write(&roots, &mapping, "src/Door.server.luau", Some(&before)).unwrap();
    assert_eq!(prepared.path(), "src/Door.server.luau");
    assert_eq!(prepared.script().studio_path, "ServerScriptService.Door");
    assert_eq!(prepared.revision_before(), Some(&before));
    assert_eq!(prepared.current_bytes(), Some(&b"print('door')\n"[..]));
    let outcome = prepared.commit(&roots, "print('open')\n").unwrap();
    assert_eq!(
        outcome,
        WriteOutcome::Written {
            path: "src/Door.server.luau".to_string(),
            created: false,
            revision_before: Some(before),
            revision_after: file_revision(b"print('open')\n"),
        }
    );
    assert_eq!(
        fs::read(dir.path().join("src/Door.server.luau")).unwrap(),
        b"print('open')\n"
    );
    assert!(leftover_temp_files(dir.path()).is_empty());
}

#[test]
fn write_stale_revision_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let roots = project(dir.path());
    let mapping = Mapping::load(&roots).unwrap();
    let file = dir.path().join("src/Door.server.luau");
    let before = snapshot(&file);
    let current = file_revision(b"print('door')\n");

    // A wrong revision, and no revision for a file that exists (never overwrite blind).
    for expected in [Some(file_revision(b"something else")), None] {
        let err = write_script(
            &roots,
            &mapping,
            "src/Door.server.luau",
            MARKER,
            expected.as_ref(),
        )
        .unwrap_err();
        assert_eq!(
            err,
            WriteError::Stale {
                path: "src/Door.server.luau".to_string(),
                expected: expected.clone(),
                current: Some(current.clone()),
            }
        );
        assert_eq!(err.code(), ErrorCode::StaleRevision);
        let shown = err.to_operation_error();
        assert!(!shown.message.contains("do-not-echo"));
        assert!(!shown.details.unwrap().to_string().contains("do-not-echo"));
        assert_eq!(snapshot(&file), before, "the file changed");
    }

    // A revision for a file that doesn't exist.
    let err = write_script(&roots, &mapping, "src/New.luau", MARKER, Some(&current)).unwrap_err();
    assert!(
        matches!(err, WriteError::Stale { current: None, .. }),
        "{err:?}"
    );
    assert!(!dir.path().join("src/New.luau").exists());

    // The file changes between the check and the commit.
    let prepared = prepare_write(&roots, &mapping, "src/Door.server.luau", Some(&current)).unwrap();
    fs::write(&file, "print('edited by a person')\n").unwrap();
    let edited = snapshot(&file);
    let err = prepared.commit(&roots, MARKER).unwrap_err();
    assert_eq!(err.code(), ErrorCode::StaleRevision);
    assert_eq!(snapshot(&file), edited);
    assert!(leftover_temp_files(dir.path()).is_empty());
}

#[test]
fn write_outside_the_roots_is_refused() {
    let outer = tempfile::tempdir().unwrap();
    let game = outer.path().join("game");
    let roots = project(&game);
    let mapping = Mapping::load(&roots).unwrap();
    let outside = outer.path().join("Outside.server.luau");
    for input in [
        "../Outside.server.luau".to_string(),
        "src/../../Outside.server.luau".to_string(),
        outside.to_str().unwrap().to_string(),
    ] {
        let err = write_script(&roots, &mapping, &input, MARKER, None).unwrap_err();
        assert_eq!(
            err.code(),
            ErrorCode::PathOutsideProject,
            "{input}: {err:?}"
        );
        assert!(!outside.exists());
    }
}

#[test]
fn write_through_a_link_that_leads_outside_is_refused() {
    let outer = tempfile::tempdir().unwrap();
    let game = outer.path().join("game");
    let elsewhere = outer.path().join("elsewhere");
    write(&elsewhere, "Hidden.server.luau", "print('outside')\n");
    let roots = project(&game);
    link_folder(&elsewhere, &game.join("src").join("Escape"));
    let mapping = Mapping::load(&roots).unwrap();
    let target = elsewhere.join("Hidden.server.luau");
    let before = snapshot(&target);
    for expected in [None, Some(file_revision(b"print('outside')\n"))] {
        let err = write_script(
            &roots,
            &mapping,
            "src/Escape/Hidden.server.luau",
            MARKER,
            expected.as_ref(),
        )
        .unwrap_err();
        assert_eq!(err.code(), ErrorCode::PathOutsideProject, "{err:?}");
    }
    let err =
        write_script(&roots, &mapping, "src/Escape/New.server.luau", MARKER, None).unwrap_err();
    assert_eq!(err.code(), ErrorCode::PathOutsideProject, "{err:?}");
    assert_eq!(snapshot(&target), before);
    assert!(!elsewhere.join("New.server.luau").exists());
    assert!(leftover_temp_files(&elsewhere).is_empty());
}

#[test]
fn write_keeps_crlf_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let roots = project(dir.path());
    let mapping = Mapping::load(&roots).unwrap();
    let content = "local a = 1\r\nprint(a)\r\n";
    let outcome = write_script(&roots, &mapping, "src/Crlf.luau", content, None).unwrap();
    let WriteOutcome::Written { revision_after, .. } = outcome else {
        panic!("{outcome:?}");
    };
    let bytes = fs::read(dir.path().join("src/Crlf.luau")).unwrap();
    assert_eq!(bytes, content.as_bytes());
    assert_eq!(revision_after, file_revision(content.as_bytes()));
}

#[test]
fn write_to_a_read_only_file_is_permission_denied() {
    let dir = tempfile::tempdir().unwrap();
    let roots = project(dir.path());
    let mapping = Mapping::load(&roots).unwrap();
    let file = dir.path().join("src/Door.server.luau");
    let mut permissions = fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions.clone()).unwrap();
    let before = snapshot(&file);
    let err = write_script(
        &roots,
        &mapping,
        "src/Door.server.luau",
        MARKER,
        Some(&file_revision(b"print('door')\n")),
    )
    .unwrap_err();
    assert_eq!(
        err,
        WriteError::PermissionDenied {
            path: "src/Door.server.luau".to_string()
        }
    );
    assert_eq!(err.code(), ErrorCode::PermissionDenied);
    assert_eq!(snapshot(&file), before);
    assert!(leftover_temp_files(dir.path()).is_empty());
    // Let the temporary folder be removed on Windows.
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&file, permissions).unwrap();
}

#[test]
fn write_refuses_paths_that_arent_mapped_scripts() {
    let dir = tempfile::tempdir().unwrap();
    let roots = project(dir.path());
    write(dir.path(), "notes/Readme.luau", "");
    fs::create_dir_all(dir.path().join("src/Folder.luau")).unwrap();
    let mapping = Mapping::load(&roots).unwrap();
    let cases = [
        ("src/Notes.txt", UnmappedReason::NotAScript),
        ("notes/Readme.luau", UnmappedReason::NotInMapping),
        ("src/Two.Parts.luau", UnmappedReason::NameHasDot),
        ("src/Tool.plugin.luau", UnmappedReason::Unsupported),
        ("src/door.luau", UnmappedReason::DuplicateName),
    ];
    for (input, reason) in cases {
        let err = write_script(&roots, &mapping, input, MARKER, None).unwrap_err();
        assert_eq!(
            err,
            WriteError::NotMapped {
                path: input.to_string(),
                reason
            },
            "{input}"
        );
        assert_eq!(err.code(), ErrorCode::InvalidRequest);
        let now = fs::read_to_string(dir.path().join(input)).unwrap_or_default();
        assert!(!now.contains("do-not-echo"), "{input} was written");
    }
    let err = write_script(&roots, &mapping, "src/Folder.luau", MARKER, None).unwrap_err();
    assert_eq!(
        err,
        WriteError::IsFolder {
            path: "src/Folder.luau".to_string()
        }
    );
    assert!(leftover_temp_files(dir.path()).is_empty());
}

#[test]
fn write_with_no_sync_tool_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "src/A.luau", "");
    let roots = TestRoots::new(dir.path());
    let mapping = Mapping::load(&roots).unwrap();
    let err = write_script(&roots, &mapping, "src/B.luau", MARKER, None).unwrap_err();
    assert_eq!(
        err,
        WriteError::NotMapped {
            path: "src/B.luau".to_string(),
            reason: UnmappedReason::NoSyncTool
        }
    );
}
