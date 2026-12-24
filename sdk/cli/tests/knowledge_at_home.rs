//! `betterstudio knowledge` with the snapshot in its usual folder, inside a home folder where
//! BetterStudio also keeps what the person approved.

mod support;

use std::fs;
use std::process::Command;

use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::testing::World;

#[test]
fn the_usual_folder_works_after_an_approval_but_not_in_a_project() {
    let dir = support::folder_outside_home();
    let home = dir.path().join("me");
    let (local, usual) = if cfg!(windows) {
        ("AppData/Local", "BetterStudio/knowledge")
    } else if cfg!(target_os = "macos") {
        ("Library/Application Support", "BetterStudio/knowledge")
    } else {
        (".local/share", "betterstudio/knowledge")
    };
    let local = home.join(local);
    World::as_pinned()
        .fetch(&Place::at(local.join(usual)).unwrap())
        .unwrap();
    // Each system's own name for the home folder. On Windows `HOME` means nothing.
    let (name, other) = if cfg!(windows) {
        ("USERPROFILE", "HOME")
    } else {
        ("HOME", "USERPROFILE")
    };
    let status = || {
        Command::new(env!("CARGO_BIN_EXE_betterstudio"))
            .args(["knowledge", "status"])
            .current_dir(dir.path())
            .env_remove("BETTERSTUDIO_KNOWLEDGE_DIR")
            .env_remove("XDG_DATA_HOME")
            .env(name, &home)
            .env_remove(other)
            .env("LOCALAPPDATA", &local)
            .output()
            .unwrap()
    };
    assert!(status().status.success(), "{:?}", status());

    let ours = home.join(".betterstudio");
    fs::create_dir_all(ours.join("imports")).unwrap();
    fs::write(ours.join("approved-skills.json"), "{}").unwrap();
    assert!(status().status.success(), "{:?}", status());

    fs::write(ours.join("project.json"), "{}").unwrap();
    let refused = status();
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");
    let said = String::from_utf8(refused.stderr).unwrap();
    assert!(said.contains("holds a project or repository"), "{said}");
}
