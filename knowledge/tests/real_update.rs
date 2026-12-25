//! Check 8 of roadmap 2G, on the real sources: from one commit of Roblox's docs to another, use it,
//! and go back. It downloads about 10 MB for each commit into a folder of its own, which it deletes.
//!
//! Which commits is said outside the repository, oldest first, each as `<commit>@<date>`, or
//! `pinned` for the one this build pins:
//!
//! ```sh
//! BETTERSTUDIO_TRIAL_DOCS="<commit>@<date> pinned <commit>@<date>" \
//!   cargo test -p betterstudio-knowledge --test real_update --release -- --ignored --nocapture
//! ```
//!
//! Answers are compared whole, with what they say about the copy's age. That is the same all through
//! this short test. Where a copy turns old between two answers, the warning about it also makes the
//! rest of some answers shorter: this test doesn't cover that.
//!
//! It prints counts and our own questions only. Nothing that is fetched may be printed, not even when it fails.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::time::Instant;

use betterstudio_knowledge::archive;
use betterstudio_knowledge::compare::compare;
use betterstudio_knowledge::download::{Curl, Download};
use betterstudio_knowledge::fetch::{Now, fetch};
use betterstudio_knowledge::lookup::{Query, Reader};
use betterstudio_knowledge::place::{Place, Spare};
use betterstudio_knowledge::search::{Findings, PageQuery, Question};
use betterstudio_knowledge::sources::{Sources, files_digest};
use betterstudio_knowledge::update::{go_back, use_update};
use betterstudio_knowledge::worse::judge;
use serde_json::Value;

/// The pinned sources, with the docs at another commit.
fn sources(at: &str, scratch: &Path) -> Sources {
    let mut sources = Sources::pinned();
    if at == "pinned" {
        return sources;
    }
    let (commit, date) = at.split_once('@').expect("<commit>@<date>");
    let docs = &mut sources.repositories[0];
    (docs.commit, docs.commit_date) = (commit.into(), date.into());
    let file = scratch.join(commit);
    Curl.get(&docs.archive_url(), &file).unwrap();
    let archive = BufReader::new(File::open(&file).unwrap());
    let files = archive::read(archive, &format!("creator-docs-{commit}"), |path| {
        docs.takes(path)
    });
    let files = files.unwrap_or_else(|err| panic!("{:?}", err.kind));
    docs.files_sha256 = files_digest(files.iter().map(|(path, bytes)| (&**path, &**bytes)));
    sources
}

/// 50 lookups, 50 questions and 10 pages, each spread over everything there is.
fn answers(place: &Place) -> Vec<String> {
    let reader = Reader::default();
    let reference = reader.open(place).unwrap();
    let names: Vec<String> = reference.every_name().into_iter().map(|of| of.0).collect();
    let mut answers = Vec::new();
    for at in 0..50 {
        let query = Query {
            names: vec![names[at * names.len() / 50].clone()],
            ..Query::default()
        };
        let found = reader.look_up(place, &query).unwrap();
        answers.push(serde_json::to_string(&found).unwrap());
    }
    let questions = include_str!("practice-questions.json");
    let questions: Value = serde_json::from_str(questions).unwrap();
    let lists = [&questions["tuned"], &questions["fresh"]].into_iter();
    let texts = lists.flat_map(|list| list.as_array().unwrap());
    let texts: Vec<&str> = texts.map(|asked| asked[0].as_str().unwrap()).collect();
    let mut pages = Vec::new();
    for question in &texts[..50] {
        let question = Question {
            question: (*question).into(),
            ..Question::default()
        };
        let found = reader.search(place, &question).unwrap();
        pages.extend(found.passages.iter().filter_map(|of| of.read_on.clone()));
        answers.push(serde_json::to_string(&found).unwrap());
    }
    pages.dedup_by(|a, b| a.page == b.page);
    for on in &pages[..10] {
        let query = PageQuery {
            page: on.page.clone(),
            ..PageQuery::default()
        };
        let page = reader.read_page(place, &query).unwrap();
        answers.push(serde_json::to_string(&page).unwrap());
    }
    answers
}

fn is_checked(place: &Place) -> bool {
    let query = Query {
        names: vec!["workspace".into()],
        ..Query::default()
    };
    let answer = Reader::default().look_up(place, &query).unwrap();
    answer.snapshot.checked
}

#[test]
#[ignore = "downloads the real sources; needs BETTERSTUDIO_TRIAL_DOCS"]
fn a_real_update_can_be_used_and_taken_back() {
    let list = std::env::var("BETTERSTUDIO_TRIAL_DOCS").expect("BETTERSTUDIO_TRIAL_DOCS");
    let dir = tempfile::tempdir().unwrap();
    let place = Place::at(dir.path().join("knowledge")).unwrap();
    let all: Vec<Sources> = list
        .split_whitespace()
        .map(|at| sources(at, dir.path()))
        .collect();
    assert!(all.len() >= 2, "at least two commits");
    let get = |sources: &Sources| fetch(&place, sources, &Curl, &mut |_| {});
    let first = get(&all[0]).unwrap();
    assert_eq!(first.now, Now::InUse);
    let mut in_use = first.manifest;
    for next in &all[1..] {
        let before = answers(&place);
        let fetched = get(next).unwrap();
        assert_eq!(fetched.now, Now::Waits);
        assert!(
            answers(&place) == before,
            "an answer changed before it was used"
        );
        {
            let old = place.open_checked().unwrap();
            let new = place.open_spare(Spare::Waiting).unwrap().unwrap();
            let changes = compare(&old, &new, &Findings::ours()).unwrap();
            let started = Instant::now();
            let judged = judge(&old, &new, &changes, &Sources::pinned().right_losses).unwrap();
            let took = started.elapsed();
            println!(
                "{} to {}, Studio {} to {}: names {} added, {} gone, {} newly deprecated, {} \
                 otherwise changed; pages {} added, {} gone, {} changed, {} \
                 cut by more than half; {} disagreements to read again",
                &old.manifest().sources[0].commit[..12],
                &new.manifest().sources[0].commit[..12],
                old.manifest().studio_build,
                new.manifest().studio_build,
                changes.names_added.len(),
                changes.names_gone.len(),
                changes.newly_deprecated.len(),
                changes.names_changed.len(),
                changes.pages_added.len(),
                changes.pages_gone.len(),
                changes.pages_changed.len(),
                changes.pages_cut.len(),
                changes.disagreements.len(),
            );
            // The questions, findings and disagreements are our own words.
            println!(
                "  right pages {:?}, rightly nothing {:?}, lost: {:?}; findings and disagreements \
                 {:?}, lost: {:?}; {} of {} names and {} of {} pages lost; exact {:?}, lost: {:?}; \
                 judged in {took:.1?}",
                judged.right_page,
                judged.right_nothing,
                judged.questions_lost,
                judged.ours,
                judged.ours_lost,
                judged.names_lost.len(),
                judged.names,
                judged.pages_lost.len(),
                judged.pages,
                judged.exact,
                judged.exact_lost,
            );
            assert_eq!(judged.reasons(), [""; 0], "an ordinary update is refused");
        }
        let used = use_update(&place, &Sources::pinned(), &mut || {}).unwrap();
        assert_eq!((&used.now, used.no_way_back), (&fetched.manifest, None));
        assert!(used.compared);
        assert!(
            is_checked(&place),
            "it passed, and an answer says that nobody checked it"
        );
        let after = answers(&place);
        assert!(after != before, "it answers from the copy before");
        let back = go_back(&place, &Sources::pinned(), &mut || {}).unwrap();
        assert_eq!(back.now, in_use);
        assert!(answers(&place) == before, "an answer isn't what it was");
        assert_eq!(
            use_update(&place, &Sources::pinned(), &mut || {})
                .unwrap()
                .now,
            fetched.manifest
        );
        assert!(answers(&place) == after, "an answer isn't what it was");
        in_use = fetched.manifest;
        println!("  content id {}", in_use.content_id);
    }
    let folders = std::fs::read_dir(place.root()).unwrap();
    let folders = folders.filter(|entry| entry.as_ref().unwrap().path().is_dir());
    assert_eq!(folders.count(), 2);
}
