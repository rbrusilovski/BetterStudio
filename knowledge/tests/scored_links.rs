//! An answer that is right counts as wrong when the scorer refuses its link (roadmap 2D, check
//! 13). So every link that BetterStudio gives must be one that the scorer takes.

use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::sources::Sources;
use betterstudio_knowledge::store::DATABASE;
use betterstudio_roblox_answers::source::page;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

/// Those of these links that the scorer refuses.
fn refused(links: impl Iterator<Item = String>) -> Vec<String> {
    links.filter(|link| page(link).is_none()).collect()
}

#[test]
fn the_scorer_takes_the_source_of_every_finding_and_disagreement() {
    let ours = include_str!("../src/search/findings.json");
    let ours: Value = serde_json::from_str(ours).unwrap();
    let list = |of: &Value, name: &str| of[name].as_array().unwrap().clone();

    let mut links: Vec<String> = Vec::new();
    for finding in list(&ours, "findings") {
        let record = finding["evidence"].as_str().unwrap();
        links.push(format!(
            "https://github.com/rbrusilovski/BetterStudio/blob/main/{record}"
        ));
    }
    let sources = Sources::pinned();
    for disagreement in list(&ours, "disagreements") {
        for side in list(&disagreement, "positions") {
            // The others are findings, which are all there already.
            if let Some(id) = side["page"].as_str() {
                let (repo, path) = id.split_once(':').unwrap();
                let repo = sources.repositories.iter().find(|of| of.id == repo);
                links.push(repo.unwrap().link(path));
            }
        }
    }
    assert!(links.len() > 40, "{}", links.len());
    assert_eq!(refused(links.into_iter()), Vec::<String>::new());
}

#[test]
#[ignore = "needs the real knowledge snapshot"]
fn the_scorer_takes_the_link_of_every_record() {
    let place = Place::of_this_user().unwrap();
    // It is whole, and the one in use.
    place.open_checked().unwrap();
    let mut folders = std::fs::read_dir(place.root())
        .unwrap()
        .map(|entry| entry.unwrap().path());
    let folder = folders.find(|path| path.join(DATABASE).is_file()).unwrap();
    let db = Connection::open_with_flags(folder.join(DATABASE), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap();
    let mut read = db.prepare("SELECT link FROM record").unwrap();
    let links = read.query_map([], |row| row.get(0)).unwrap();
    let links: Vec<String> = links.map(Result::unwrap).collect();
    assert!(links.len() > 2_000, "{}", links.len());
    // Only links are printed, which are public.
    assert_eq!(refused(links.into_iter()), Vec::<String>::new());
}
