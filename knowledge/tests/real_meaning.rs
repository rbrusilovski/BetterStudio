//! Checks of the search by meaning on this computer's real snapshot with the real model
//! (`betterstudio knowledge fetch-model` first). They print counts and names of records, never what
//! is in them (decision 0016).
//!
//! `cargo test -p betterstudio-knowledge --test real_meaning --release -- --ignored --nocapture`

use std::io::Write as _;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use betterstudio_knowledge::lookup::{MOST_TOKENS, Reader, Status};
use betterstudio_knowledge::meaning::{self, Model, Standing};
use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::search::{Findings, Fits, Question, SearchAnswer};
use betterstudio_knowledge::store::DATABASE;
use betterstudio_skill_package::tokens;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

/// Asks each question by words alone and by meaning too, on every processor, and gives both answers
/// to `look`.
fn both(questions: &[String], look: impl Fn(&str, &SearchAnswer, &SearchAnswer) + Sync) {
    let place = Place::of_this_user().unwrap();
    let snapshot = place.open().unwrap();
    let standing = meaning::standing(&place, &Model::pinned(), &snapshot, &Findings::ours());
    assert_eq!(standing.unwrap(), Standing::Ready);
    drop(snapshot);
    // A model that isn't there leaves the words alone.
    let mut none = Model::pinned();
    none.weights.sha256.clear();
    let next = AtomicUsize::new(0);
    let slowest = Mutex::new([Duration::ZERO; 2]);
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|scope| {
        for _ in 0..threads.min(4) {
            scope.spawn(|| {
                let readers = [Reader::with_model(none.clone()), Reader::default()];
                // The first question of each also reads the files.
                for reader in &readers {
                    let question = Question {
                        question: "warm up".into(),
                        from: None,
                    };
                    reader.search(&place, &question).unwrap();
                }
                while let Some(question) = questions.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let [words, both] = [0, 1].map(|which| {
                        let start = Instant::now();
                        let asked = Question {
                            question: question.clone(),
                            from: None,
                        };
                        let answer = readers[which].search(&place, &asked).unwrap();
                        let mut slowest = slowest.lock().unwrap();
                        slowest[which] = slowest[which].max(start.elapsed());
                        answer
                    });
                    look(question, &words, &both);
                }
            });
        }
    });
    let [words, both] = slowest.into_inner().unwrap();
    println!(
        "{} questions. The slowest took {words:?} by words, {both:?} by meaning too",
        questions.len()
    );
}

/// What must hold for any question.
fn check(question: &str, words: &SearchAnswer, both: &SearchAnswer) {
    let cost = tokens::count(&serde_json::to_string_pretty(both).unwrap());
    assert!(cost <= MOST_TOKENS, "{cost} tokens for {question:?}");
    let same = words.status == both.status;
    let more = (words.status, both.status) == (Fits::NothingFound, Fits::Weak);
    assert!(same || more, "{question:?}");
    assert_eq!(words.names, both.names, "{question:?}");
    assert_eq!(words.our_findings, both.our_findings, "{question:?}");
    let kept = |of| both.disagreements.contains(of);
    assert!(words.disagreements.iter().all(kept), "{question:?}");
    assert!(both.passages.len() >= words.passages.len(), "{question:?}");
    let is_there = |status: Status| matches!(status, Status::Found | Status::Several);
    if !words.names.iter().all(|name| is_there(name.status)) {
        assert_eq!(words, both, "{question:?}");
    }
}

/// Check 6 of 2H: every name of the reference, and names made up from them.
#[test]
#[ignore = "needs the real knowledge snapshot and the model"]
fn exact_names_still_come_first() {
    let place = Place::of_this_user().unwrap();
    let mut folders = std::fs::read_dir(place.root()).unwrap();
    let database = folders.find_map(|entry| {
        let file = entry.unwrap().path().join(DATABASE);
        file.is_file().then_some(file)
    });
    let open = OpenFlags::SQLITE_OPEN_READ_ONLY;
    let db = Connection::open_with_flags(database.unwrap(), open).unwrap();
    let mut read = db
        .prepare("SELECT DISTINCT name FROM symbol WHERE kind != 'enum_item' ORDER BY id")
        .unwrap();
    let rows = read.query_map([], |row| row.get::<_, String>(0)).unwrap();
    let real: Vec<String> = rows.map(Result::unwrap).collect();
    // The member of one type on another, and a member with a letter twice.
    let parts = |name: &str| {
        let at = name.find(['.', ':'])?;
        Some((name[..at].to_string(), name[at..].to_string()))
    };
    let members: Vec<(String, String)> = real.iter().filter_map(|name| parts(name)).collect();
    let made_up = members
        .iter()
        .enumerate()
        .step_by(5)
        .map(|(at, (of, member))| {
            if at % 2 == 0 {
                format!("{}{member}", members[at * 7 % members.len()].0)
            } else {
                let (start, end) = member.split_at(2);
                format!("{of}{start}{}{end}", &start[1..])
            }
        });
    let made_up: Vec<String> = made_up.collect();
    println!("{} names, and {} made up", real.len(), made_up.len());
    let (changed, length) = (AtomicUsize::new(0), AtomicUsize::new(0));
    both(&[real, made_up].concat(), |name, words, both| {
        check(name, words, both);
        // The same passage. How much of a long one is quoted depends on those beside it.
        let mut first = [
            words.passages.first().cloned(),
            both.passages.first().cloned(),
        ];
        let quotes = first.each_mut().map(|first| {
            let first = first.as_mut()?;
            first.read_on = None;
            Some(std::mem::take(&mut first.quote))
        });
        assert_eq!(first[0], first[1], "{name}");
        if let [Some(alone), Some(beside)] = quotes
            && alone != beside
        {
            let [alone, beside] = [&alone, &beside].map(|quote| quote.trim_end_matches('…'));
            let same = alone.starts_with(beside) || beside.starts_with(alone);
            assert!(same, "{name}");
            length.fetch_add(1, Ordering::Relaxed);
        }
        changed.fetch_add(
            usize::from(words.passages != both.passages),
            Ordering::Relaxed,
        );
    });
    println!("{changed:?} answers have other passages, {length:?} quote more or less of the first");
}

/// What BetterStudio wrote itself needs the most room, so there the fewest passages fit.
#[test]
#[ignore = "needs the real knowledge snapshot and the model"]
fn our_own_subjects_never_lose_what_the_words_find() {
    let ours: Value = serde_json::from_str(include_str!("../src/search/findings.json")).unwrap();
    let ours = ["findings", "disagreements"].map(|of| ours[of].as_array().unwrap().clone());
    let about = ours.concat();
    let about = about.iter().map(|of| of["about"].as_str().unwrap().into());
    both(&about.collect::<Vec<_>>(), check);
}

/// The questions in this file, one on each line, or else the practice questions of the word search.
const QUESTIONS_ENV: &str = "BETTERSTUDIO_QUESTIONS";
/// Where to write both answers to each. They hold text of the sources: outside every repository.
const ANSWERS_ENV: &str = "BETTERSTUDIO_ANSWERS";

/// What must hold for any question, and the answers for comparing them with something else.
#[test]
#[ignore = "needs the real knowledge snapshot and the model"]
fn plain_questions_never_lose_what_the_words_find() {
    let questions: Vec<String> = match std::env::var_os(QUESTIONS_ENV) {
        Some(file) => {
            let all = std::fs::read_to_string(file).unwrap();
            all.lines().map(String::from).collect()
        }
        None => {
            let all: Value = serde_json::from_str(include_str!("practice-questions.json")).unwrap();
            let sets = ["tuned", "fresh"].map(|set| all[set].as_array().unwrap().clone());
            let rows = sets.concat();
            rows.iter()
                .map(|row| row[0].as_str().unwrap().into())
                .collect()
        }
    };
    let rows = Mutex::new(Vec::new());
    both(&questions, |question, words, both| {
        check(question, words, both);
        let row = json!({ "question": question, "words": words, "both": both });
        rows.lock().unwrap().push(row);
    });
    if let Some(file) = std::env::var_os(ANSWERS_ENV) {
        let mut file = std::fs::File::create(file).unwrap();
        for row in rows.into_inner().unwrap() {
            writeln!(file, "{row}").unwrap();
        }
    }
}
