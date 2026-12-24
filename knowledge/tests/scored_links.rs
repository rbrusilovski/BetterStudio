//! An answer that is right counts as wrong when the scorer refuses its link (roadmap 2D, check
//! 13). So the scorer must take the link of every page. The six index pages of the engine
//! reference are the exception: they only count for an API that isn't there. A test in
//! `src/search/findings.rs` does the same for our own findings and the listed disagreements.

use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::store::DATABASE;
use betterstudio_roblox_answers::source::page;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

#[test]
#[ignore = "needs the real knowledge snapshot"]
fn the_scorer_takes_the_link_of_every_record() {
    let place = Place::of_this_user().unwrap();
    place.open_checked().unwrap();
    // A fetch that was stopped can have left another one beside the one in use.
    let in_use = std::fs::read(place.root().join("current.json")).unwrap();
    let in_use: Value = serde_json::from_slice(&in_use).unwrap();
    let folder = format!("snapshot-{}", in_use["snapshot"].as_str().unwrap());
    let folder = place.root().join(folder);
    let db = Connection::open_with_flags(folder.join(DATABASE), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap();
    let mut read = db.prepare("SELECT link FROM record").unwrap();
    let links = read.query_map([], |row| row.get(0)).unwrap();
    let links: Vec<String> = links.map(Result::unwrap).collect();
    assert!(links.len() > 2_000, "{}", links.len());
    // Only links are printed, which are public.
    let refused: Vec<String> = links
        .into_iter()
        .filter(|link| page(link).is_none())
        .collect();
    assert_eq!(refused, Vec::<String>::new());
}
