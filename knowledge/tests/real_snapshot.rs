//! Checks on this computer's real snapshot (`betterstudio knowledge fetch` first). They print
//! counts and names of records, never what is in them (decision 0016).
//!
//! `cargo test -p betterstudio-knowledge --test real_snapshot -- --ignored`

use std::collections::BTreeMap;

use betterstudio_knowledge::leaks::Index;
use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::sources::Sources;
use betterstudio_knowledge::store::{DATABASE, Snapshot};
use rusqlite::{Connection, OpenFlags};

fn snapshot() -> (Place, Snapshot, Connection) {
    let place = Place::of_this_user().unwrap();
    let snapshot = place.open().unwrap();
    let folder = std::fs::read_dir(place.root())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.join(DATABASE).is_file())
        .unwrap();
    let db = Connection::open_with_flags(folder.join(DATABASE), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap();
    (place, snapshot, db)
}

fn strings(db: &Connection, sql: &str) -> Vec<String> {
    let mut statement = db.prepare(sql).unwrap();
    let rows = statement.query_map([], |row| row.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

/// Checks 1 and 2.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn only_accepted_files_at_the_pinned_commits_each_with_a_credit() {
    let (_place, snapshot, db) = snapshot();
    snapshot.verify().unwrap();
    let pinned = Sources::pinned();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for id in strings(&db, "SELECT id FROM record ORDER BY id") {
        let record = snapshot.record(&id).unwrap().unwrap();
        let (repo, path) = id.split_once(':').unwrap();
        let repo = pinned.repositories.iter().find(|r| r.id == repo).unwrap();
        assert!(repo.takes(path), "{id} isn't in a folder 0016 accepts");
        assert_eq!(record.source.commit, repo.commit, "{id}");
        assert!(
            record.link.contains(&repo.commit),
            "{id} has no link to its commit"
        );
        assert!(!record.source.fetched_at.is_empty(), "{id} has no date");
        assert!(["roblox", "community"].contains(&&*record.words), "{id}");
        assert!(!record.credits.is_empty(), "{id} has no credit");
        for (covers, license, credit) in &record.credits {
            assert!(
                !covers.is_empty() && !license.is_empty() && credit.len() > 20,
                "{id}"
            );
        }
        *counts.entry(repo.id.clone()).or_default() += 1;
    }
    println!("records: {counts:?}");
    assert_eq!(counts.len(), pinned.repositories.len());
}

/// Check 3, on real text: a sentence of each kind is found, and the finding doesn't show it.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn a_planted_real_sentence_is_found() {
    let (_place, snapshot, db) = snapshot();
    let index = Index::new(&snapshot).unwrap();
    let mut looked = 0;
    for words in ["roblox", "community"] {
        let sql = format!(
            "SELECT text FROM record WHERE words = '{words}' AND length(text) > 2000 ORDER BY id"
        );
        for text in strings(&db, &sql).iter().step_by(20) {
            let Some(line) = text.lines().find(|line| {
                line.split_whitespace().count() > 25 && !line.contains(['|', '<', '`', '{'])
            }) else {
                continue;
            };
            looked += 1;
            let planted = format!("fn a() {{}}\n/// {line}\n");
            assert!(
                !index.scan(&planted).is_empty(),
                "a planted {words} line got past"
            );
        }
    }
    println!("planted {looked} real sentences, all found");
    assert!(looked > 20);
}
