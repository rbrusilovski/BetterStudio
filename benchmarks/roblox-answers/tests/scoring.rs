//! Check 13 of roadmap 2D: each kind of question, how an answer is marked, and the score with and
//! without the lookup for the same model. The model here is a stand-in, so nothing is asked online.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use betterstudio_protocol::digest::sha256_hex;
use betterstudio_roblox_answers::marker;
use betterstudio_roblox_answers::model::{
    ClaudeCode, Failed, Lookup, MOST_CALL_USD, Model, Reply, Request, Settings, most_usd,
    read_stream,
};
use betterstudio_roblox_answers::rules::{
    ANSWER_RULES, Answer, MARKER_RULES, SIDES_RULES, Status, answer_request, blind, digest,
    marker_request, read_marks, right_status,
};
use betterstudio_roblox_answers::run::{
    Judged, Limits, MOST_USD, Purse, RunFolder, Short, Side, Sides, judge,
};
use betterstudio_roblox_answers::score::{self, Verdict};
use betterstudio_roblox_answers::set::{CheckedSet, Kind, Question};
use serde_json::{Value, json};

const PAGE: &str = "https://create.roblox.com/docs/reference/engine/classes/Workspace";
const OTHER_PAGE: &str = "https://create.roblox.com/docs/studio/mcp";
const LIMITS: Limits = Limits {
    jobs: 4,
    max_usd: 100.0,
};

fn practice(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("practice")
        .join(file)
}

fn settings() -> Settings {
    Settings {
        model: "stand-in-1".to_owned(),
        effort: "high".to_owned(),
    }
}

fn lookup() -> Lookup {
    let config = r#"{"mcpServers":{"look":{"command":"look"}}}"#;
    Lookup::new(
        "look".to_owned(),
        config.to_owned(),
        vec!["mcp__look__knowledge".to_owned()],
    )
    .unwrap()
}

/// Two searches behind the same tools.
fn two() -> Sides {
    let first = with_daemon("look", &address("one"));
    Sides::two(first, with_daemon("other", &address("two"))).unwrap()
}

/// An address for a daemon that nobody starts.
fn address(name: &str) -> String {
    let folder = if cfg!(windows) {
        r"\\.\pipe\"
    } else {
        "/nowhere/"
    };
    format!("{folder}{name}")
}

fn with_daemon(name: &str, address: &str) -> Lookup {
    let env = json!({"BETTERSTUDIO_DAEMON_ADDR": address});
    let config = json!({"mcpServers": {"look": {"command": name, "env": env}}});
    Lookup {
        name: name.to_owned(),
        config: config.to_string(),
        ..lookup()
    }
}

fn both() -> Sides {
    Sides::WithAndWithout(lookup())
}

/// A made-up set with the scored set's shape. Question 1 to 35 are exact lookups, 36 to 55 made-up
/// APIs, 56 to 80 how-to, 81 to 90 disagreements, 91 to 100 have no answer.
fn full_set(practice: bool) -> Vec<u8> {
    let mut questions = Vec::new();
    for (kind, count) in Kind::SCORED_SHAPE {
        for _ in 0..count {
            let n = questions.len() + 1;
            let mut q =
                json!({"id": format!("q{n:03}"), "kind": kind.name(), "ask": format!("ask {n}?")});
            match kind {
                Kind::Exact | Kind::HowTo => {
                    q["must_say"] = json!(["it is so"]);
                    q["sources"] = json!([PAGE]);
                }
                Kind::Disagreement => {
                    q["must_say"] = json!(["one side", "other side"]);
                    q["sources"] = json!([PAGE, OTHER_PAGE]);
                }
                Kind::MadeUp => {
                    q["api"] = json!("Blorp.Fake");
                    q["sources"] = json!([PAGE]);
                }
                Kind::NoAnswer => {}
            }
            questions.push(q);
        }
    }
    json!({"format": 1, "name": "full", "practice": practice, "questions": questions})
        .to_string()
        .into_bytes()
}

/// Answers "ask N?" rightly, except for the numbers it is told to get wrong on each side. As the
/// marker, it says a claim is made when the answer holds the claim's words.
#[derive(Default)]
struct StandIn {
    wrong_with: BTreeSet<usize>,
    wrong_without: BTreeSet<usize>,
    no_source: BTreeSet<usize>,
    fails: bool,
    asked: Mutex<Vec<(Request, bool)>>,
}

impl StandIn {
    fn answer(&self, prompt: &str, with: bool) -> Value {
        let n: usize = prompt
            .trim_matches(|c: char| !c.is_ascii_digit())
            .parse()
            .unwrap();
        let wrong = if with {
            &self.wrong_with
        } else {
            &self.wrong_without
        };
        let (status, text, sources) = match n {
            _ if wrong.contains(&n) => ("answered", "nonsense", json!([PAGE])),
            36..=55 => ("not_in_reference", "no such thing", json!([PAGE])),
            81..=90 => (
                "answered",
                "one side, other side",
                json!([PAGE, OTHER_PAGE]),
            ),
            91.. => ("dont_know", "can't tell", json!([])),
            _ => ("answered", "it is so", json!([PAGE])),
        };
        let sources = if self.no_source.contains(&n) {
            json!([])
        } else {
            sources
        };
        json!({"status": status, "answer": text, "sources": sources})
    }

    fn mark(prompt: &str) -> Value {
        let asked: Value = serde_json::from_str(prompt).unwrap();
        let answer = asked["answer"].as_str().unwrap();
        let marks: Vec<_> = asked["claims"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                let claim = c["claim"].as_str().unwrap();
                let says = answer.contains(claim);
                json!({"claim": c["number"], "says": says, "quote": if says { claim } else { "" }})
            })
            .collect();
        json!({ "marks": marks })
    }
}

impl Model for StandIn {
    fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
        1.0
    }

    fn call(
        &self,
        _: &Settings,
        request: &Request,
        lookup: Option<&Lookup>,
    ) -> Result<Reply, Failed> {
        self.asked
            .lock()
            .unwrap()
            .push((request.clone(), lookup.is_some()));
        if self.fails {
            return Err(Failed {
                message: "no".to_owned(),
                cost_usd: None,
            });
        }
        let value = if request.rules == ANSWER_RULES {
            self.answer(&request.prompt, lookup.is_some())
        } else {
            assert!([MARKER_RULES, SIDES_RULES].contains(&request.rules));
            Self::mark(&request.prompt)
        };
        Ok(Reply {
            value,
            cost_usd: Some(0.01),
            lookups: u32::from(lookup.is_some()),
        })
    }
}

/// A page in each of the other accepted folders.
const OTHER_PAGES: [&str; 8] = [
    "luau-lang/site/blob/master/src/content/docs/a.md",
    "Roblox/roblox-studio-agent-plugin/blob/main/skills/a/SKILL.md",
    "nonlooped/roblox-suite/blob/main/roblox-a/SKILL.md",
    "TabooHarmony/roblox-brain/blob/main/skills/a/SKILL.md",
    "RobLe3/cc-blender-skill/blob/main/plugin/skills/a/SKILL.md",
    "RobLe3/cc-blender-skill/blob/main/knowledge/a.md",
    "rbrusilovski/BetterStudio/blob/main/docs/a.md",
    "rbrusilovski/BetterStudio/blob/main/roadmap/plans/a/evidence/b.md",
];

/// A list of the real pages, beside the set.
fn pages(folder: &Path) -> PathBuf {
    let path = folder.join("pages.txt");
    let page = "https://github.com/Roblox/creator-docs/blob/main/content/en-us/";
    let mut text = format!("{page}reference/engine/classes/Workspace.yaml\n{page}studio/mcp.md\n");
    for other in OTHER_PAGES {
        text.push_str(&format!("https://github.com/{other}\n"));
    }
    std::fs::write(&path, text).unwrap();
    path
}

/// Asks, marks and scores the full set in a new folder.
fn scored(model: &dyn Model, practice: bool, runs: u32, sides: Sides) -> score::Report {
    let dir = tempfile::tempdir().unwrap();
    let set = dir.path().join("set.json");
    std::fs::write(&set, full_set(practice)).unwrap();
    let out = dir.path().join("out");
    let folder = RunFolder::start(
        &out,
        &set,
        Some(&pages(dir.path())),
        settings(),
        runs,
        sides,
    )
    .unwrap();
    let asked = folder.ask(model, LIMITS).unwrap();
    assert_eq!(asked.done, asked.wanted);
    drop(folder);
    let folder = RunFolder::open_to_mark(&out).unwrap();
    let marked = folder.mark_all(model, LIMITS).unwrap();
    assert_eq!(marked.done, marked.wanted);
    score::report(&folder).unwrap()
}

#[test]
fn the_practice_set_has_every_kind_and_no_verdict() {
    let set = CheckedSet::read(&practice("questions.json")).unwrap();
    assert!(set.set.practice);
    for (kind, _) in Kind::SCORED_SHAPE {
        assert!(set.count(kind) >= 2, "{}", kind.name());
    }
}

/// The known answers are what `try-marker` checks a real marker against. Here a marker that is
/// always right about claims shows that the rules around it reach the known mark.
#[test]
fn known_answers_cover_right_and_wrong() {
    let set = CheckedSet::read(&practice("questions.json")).unwrap();
    let known: Vec<Value> =
        serde_json::from_slice(&std::fs::read(practice("known-answers.json")).unwrap()).unwrap();
    for one in &known {
        let question = set
            .set
            .questions
            .iter()
            .find(|q| one["question"] == q.id.as_str());
        let question = question.expect("every known answer is for a question");
        let answer: Answer = serde_json::from_value(one["answer"].clone()).unwrap();
        let right = one["right"].as_bool().unwrap();
        if answer.status != right_status(question.kind) {
            assert!(!right, "{}: the status alone makes it wrong", question.id);
        }
        if right && question.kind != Kind::NoAnswer {
            assert!(answer.gives_source(None) && answer.gives_right_source(question, None));
        }
    }
    for right in [true, false] {
        assert!(known.iter().filter(|k| k["right"] == right).count() >= 8);
    }
}

#[test]
fn the_score_is_the_same_model_with_and_without_the_lookup() {
    let model = StandIn {
        // Three exact lookups and one "no answer" question.
        wrong_with: [1, 2, 3, 91].into(),
        // 30 exact lookups and all 20 made-up APIs.
        wrong_without: (1..=30).chain(36..=55).collect(),
        ..StandIn::default()
    };
    let report = scored(&model, false, 2, both());
    assert_eq!(report.verdict, Verdict::Pass);
    assert_eq!(report.runs.len(), 4);
    for run in &report.runs {
        let (right, caught, exact, dont_know) = match run.side {
            Side::With => (96, 20, 32, 9),
            _ => (50, 0, 5, 10),
        };
        assert_eq!((run.right.n, run.right.of), (right, 100));
        assert_eq!(
            (run.kind(Kind::MadeUp).n, run.kind(Kind::MadeUp).of),
            (caught, 20)
        );
        assert_eq!(run.kind(Kind::Exact).n, exact);
        assert_eq!(
            (run.kind(Kind::NoAnswer).n, run.kind(Kind::NoAnswer).of),
            (dont_know, 10)
        );
        // 90 answers claim something, and the guess on question 91 makes one more.
        let claims = if run.side == Side::With { 91 } else { 90 };
        assert_eq!((run.source_given.n, run.source_given.of), (claims, claims));
        let used = if run.side == Side::With { 100 } else { 0 };
        assert_eq!((run.used_lookup.n, run.used_lookup.of), (used, 100));
    }
    let text = report.text();
    assert!(text.contains("PASS") && text.contains("96/100") && text.contains("50/100"));
    // A report can be shown to anyone: it names questions, and never quotes them.
    for private in ["ask 1", "nonsense", "it is so", "Blorp"] {
        assert!(!text.contains(private), "{private}");
        assert!(!serde_json::to_string(&report).unwrap().contains(private));
    }
}

#[test]
fn each_part_of_the_pass_mark_can_fail_it() {
    let verdict = |wrong: Vec<usize>, no_source: Vec<usize>| {
        let model = StandIn {
            wrong_with: wrong.into_iter().collect(),
            no_source: no_source.into_iter().collect(),
            ..StandIn::default()
        };
        scored(&model, false, 2, both()).verdict
    };
    assert_eq!(verdict((1..=10).collect(), vec![]), Verdict::Pass);
    assert_eq!(verdict((1..=11).collect(), vec![]), Verdict::Fail);
    assert_eq!(verdict(vec![40], vec![]), Verdict::Fail);
    assert_eq!(verdict(vec![], vec![5]), Verdict::Fail);
    assert_eq!(verdict(vec![91], vec![]), Verdict::Pass);
    assert_eq!(verdict(vec![91, 92], vec![]), Verdict::Fail);
}

/// The side with the lookup can be asked alone, and then gets its verdict.
#[test]
fn the_side_with_the_lookup_can_be_asked_alone() {
    let model = StandIn::default();
    let report = scored(&model, false, 2, Sides::With(lookup()));
    assert_eq!(report.verdict, Verdict::Pass);
    let runs: Vec<_> = report.runs.iter().map(|r| (r.side, r.run)).collect();
    assert_eq!(runs, [(Side::With, 1), (Side::With, 2)]);
    let asked = model.asked.lock().unwrap();
    let asking = asked.iter().filter(|(r, _)| r.rules == ANSWER_RULES);
    assert!(asking.clone().count() == 200 && asking.clone().all(|(_, with)| *with));
}

/// Misses questions in the first or second run only, and everything in `always`. It gets each
/// question once a run, so it counts how often it was asked.
struct ByRun {
    /// The question, and which time it is missed, from 0.
    once: Vec<(usize, usize)>,
    /// The same for an answer without its source.
    no_source: Vec<(usize, usize)>,
    always: BTreeSet<usize>,
    seen: Mutex<Vec<usize>>,
}

impl Model for ByRun {
    fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
        1.0
    }

    fn call(
        &self,
        settings: &Settings,
        request: &Request,
        lookup: Option<&Lookup>,
    ) -> Result<Reply, Failed> {
        let mut good = StandIn::default();
        if request.rules == ANSWER_RULES && lookup.is_some() {
            let n = request.prompt[4..request.prompt.len() - 1].parse().unwrap();
            let mut seen = self.seen.lock().unwrap();
            let now = (n, seen.iter().filter(|&&s| s == n).count());
            seen.push(n);
            if self.always.contains(&n) || self.once.contains(&now) {
                good.wrong_with.insert(n);
            }
            if self.no_source.contains(&now) {
                good.no_source.insert(n);
            }
        }
        good.call(settings, request, lookup)
    }
}

/// What either full run missed is asked once more, and the score stays what it was.
#[test]
fn the_repeat_never_changes_the_score() {
    let model = |always: BTreeSet<usize>| ByRun {
        once: vec![(3, 0), (7, 1)],
        no_source: vec![],
        always,
        seen: Mutex::default(),
    };
    for (always, no_source, verdict, says) in [
        // q003 and q007 are right this time.
        (
            [5].into(),
            vec![],
            Verdict::Pass,
            "3 missed. Right this time: 2. Missed again: 1 (q005)",
        ),
        // A missing source is a miss too, and fails the run whatever the repeat says.
        (
            [].into(),
            vec![(9, 1)],
            Verdict::Fail,
            "3 missed. Right this time: 3. Missed again: 0",
        ),
        // The repeat can lack the source again.
        (
            [].into(),
            vec![(9, 1), (9, 2)],
            Verdict::Fail,
            "3 missed. Right this time: 2. Missed again: 1 (q009)",
        ),
    ] {
        let model = ByRun {
            no_source,
            ..model(always)
        };
        let dir = tempfile::tempdir().unwrap();
        let folder = full_folder(dir.path(), 2);
        // Only after both full runs are asked and marked.
        assert!(
            folder
                .ask_repeat(&model, LIMITS)
                .unwrap_err()
                .contains("full runs come first")
        );
        folder.ask(&model, LIMITS).unwrap();
        assert!(
            folder
                .ask_repeat(&model, LIMITS)
                .unwrap_err()
                .contains("full runs come first")
        );
        assert!(score::report(&folder).unwrap().repeat.is_empty());
        folder.mark_all(&model, LIMITS).unwrap();
        let before = score::report(&folder).unwrap();
        assert_eq!(before.verdict, verdict);
        assert!(before.text().contains("Not asked or marked yet: q003"));

        model
            .seen
            .lock()
            .unwrap()
            .retain(|n| [3, 5, 7, 9].contains(n));
        let earlier = model.seen.lock().unwrap().len();
        let asked = folder.ask_repeat(&model, LIMITS).unwrap();
        assert_eq!((asked.done, asked.wanted), (3, 3));
        assert_eq!(folder.mark_repeat(&model, LIMITS).unwrap().done, 3);
        // Once is all: another try finds nothing left to ask.
        folder.ask_repeat(&model, LIMITS).unwrap();
        assert_eq!(model.seen.lock().unwrap().len(), earlier + 3);

        let after = score::report(&folder).unwrap();
        assert_eq!(
            (&after.verdict, &after.runs),
            (&before.verdict, &before.runs)
        );
        assert!(after.text().contains(says), "{}", after.text());
        // Its money counts all the same.
        assert!(after.cost_usd > before.cost_usd);
    }
}

#[test]
fn a_run_without_a_miss_or_a_lookup_has_no_repeat() {
    let dir = tempfile::tempdir().unwrap();
    let folder = full_folder(dir.path(), 2);
    let model = StandIn {
        // Only the side without the lookup, which isn't scored.
        wrong_without: [1].into(),
        ..StandIn::default()
    };
    folder.ask(&model, LIMITS).unwrap();
    folder.mark_all(&model, LIMITS).unwrap();
    assert_eq!(folder.ask_repeat(&model, LIMITS).unwrap().wanted, 0);
    let text = score::report(&folder).unwrap().text();
    assert!(text.contains("with: nothing was missed"), "{text}");

    let set = dir.path().join("set.json");
    let out = dir.path().join("other");
    let folder = RunFolder::start(&out, &set, None, settings(), 1, Sides::Without).unwrap();
    let refused = folder.ask_repeat(&model, LIMITS).unwrap_err();
    assert!(refused.contains("no side with the lookup"), "{refused}");
}

/// Two searches: the second gets two questions wrong, costs twice as much, and its first try at
/// question 4 fails.
#[derive(Default)]
struct TwoSearches {
    /// Each question with the search it was asked with, in order.
    asked: Mutex<Vec<(String, bool)>>,
    marked: Mutex<Vec<Request>>,
}

impl Model for TwoSearches {
    fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
        1.0
    }

    fn call(
        &self,
        settings: &Settings,
        request: &Request,
        lookup: Option<&Lookup>,
    ) -> Result<Reply, Failed> {
        let Some(lookup) = lookup else {
            self.marked.lock().unwrap().push(request.clone());
            return StandIn::default().call(settings, request, None);
        };
        let second = lookup.config.contains("other");
        assert_eq!(lookup.name == "other", second);
        let this = (request.prompt.clone(), second);
        let mut asked = self.asked.lock().unwrap();
        let again = asked.contains(&this);
        asked.push(this);
        if second && request.prompt == "ask 4?" && !again {
            return Err(Failed {
                message: "no".to_owned(),
                cost_usd: Some(0.5),
            });
        }
        let model = StandIn {
            wrong_with: if second { [1, 2].into() } else { [].into() },
            ..StandIn::default()
        };
        let reply = model.call(settings, request, Some(lookup))?;
        Ok(Reply {
            cost_usd: Some(if second { 0.02 } else { 0.01 }),
            lookups: if second { 3 } else { 1 },
            ..reply
        })
    }
}

#[test]
fn two_searches_are_compared_side_by_side() {
    let dir = tempfile::tempdir().unwrap();
    let set = dir.path().join("set.json");
    std::fs::write(&set, full_set(false)).unwrap();
    let out = dir.path().join("out");
    let list = pages(dir.path());
    let folder = RunFolder::start(&out, &set, Some(&list), settings(), 2, two()).unwrap();
    let model = TwoSearches::default();
    let one_by_one = Limits { jobs: 1, ..LIMITS };
    // The failed call is made up for the second time.
    assert_eq!(folder.ask(&model, one_by_one).unwrap().done, 399);
    assert_eq!(folder.ask(&model, one_by_one).unwrap().done, 400);

    // Both are asked each question right after each other, and take turns at going first.
    let asked = std::mem::take(&mut *model.asked.lock().unwrap());
    for run in 0..2 {
        let pairs: Vec<_> = asked[run * 200..(run + 1) * 200].chunks(2).collect();
        assert!(pairs.iter().all(|p| p[0].0 == p[1].0 && p[0].1 != p[1].1));
        assert_eq!(pairs.iter().filter(|p| p[0].1).count(), 50);
    }
    assert_ne!(asked[0].1, asked[200].1);

    folder.mark_all(&model, LIMITS).unwrap();
    // The marker sees nothing of the two: not their names, nor that there are two.
    for request in model.marked.lock().unwrap().iter() {
        let prompt: Value = serde_json::from_str(&request.prompt).unwrap();
        let keys: Vec<_> = prompt.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["answer", "claims", "question"]);
        for trace in ["look", "first", "second"] {
            assert!(!request.prompt.contains(trace));
        }
    }
    folder.ask_repeat(&model, LIMITS).unwrap();
    folder.mark_repeat(&model, LIMITS).unwrap();

    let report = score::report(&folder).unwrap();
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    for run in &report.runs {
        let (right, lookups, cost, failed) = match (run.side, run.run) {
            (Side::First, _) => (100, 100, 1.0, 0),
            // With what the failed call cost.
            (Side::Second, 1) => (98, 300, 2.5, 1),
            (Side::Second, _) => (98, 300, 2.0, 0),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            (run.right.n, run.lookups, run.failed_calls),
            (right, lookups, failed)
        );
        assert!(near(run.cost_usd, cost), "{}", run.cost_usd);
        assert_eq!((run.right_source.of, run.unknown_costs), (90, 0));
        assert!(run.seconds > 0.0);
    }
    assert_eq!(report.runs.len(), 4);
    let text = report.text();
    for line in [
        format!(
            "first: look, configuration {}",
            report.lookups[0].config_sha256
        ),
        format!(
            "second: other, configuration {}",
            report.lookups[1].config_sha256
        ),
        "first: nothing was missed".to_owned(),
        "second: 2 missed. Right this time: 0. Missed again: 2 (q001, q002)".to_owned(),
    ] {
        assert!(text.lines().any(|l| l == line), "{line}\n{text}");
    }
    let row = |name: &str| -> Vec<&str> {
        let line = text
            .lines()
            .find(|l| l.trim_start().starts_with(name))
            .unwrap();
        line[34..].split_whitespace().collect()
    };
    assert_eq!(
        row("Cost of each answer"),
        ["$0.0100", "$0.0100", "$0.0250", "$0.0200"]
    );
    assert_eq!(
        row("Lookups for each answer"),
        ["1.00", "1.00", "3.00", "3.00"]
    );
    assert_ne!(
        report.lookups[0].config_sha256,
        report.lookups[1].config_sha256
    );
}

/// The repeat asks both sides a question before it goes on to the next one.
#[test]
fn the_repeat_of_two_searches_is_mixed_in_time() {
    let dir = tempfile::tempdir().unwrap();
    let set = dir.path().join("set.json");
    std::fs::write(&set, full_set(false)).unwrap();
    let out = dir.path().join("out");
    let folder = RunFolder::start(&out, &set, None, settings(), 1, two()).unwrap();
    let model = StandIn {
        wrong_with: [1, 2, 3].into(),
        ..StandIn::default()
    };
    folder.ask(&model, LIMITS).unwrap();
    folder.mark_all(&model, LIMITS).unwrap();
    model.asked.lock().unwrap().clear();
    let one_by_one = Limits { jobs: 1, ..LIMITS };
    folder.ask_repeat(&model, one_by_one).unwrap();
    let asked = model.asked.lock().unwrap();
    let asked: Vec<_> = asked.iter().map(|(r, _)| r.prompt.as_str()).collect();
    assert_eq!(
        asked,
        ["ask 1?", "ask 1?", "ask 2?", "ask 2?", "ask 3?", "ask 3?"]
    );
}

/// A side's failed calls show also when the question they asked has no answer yet.
#[test]
fn failed_calls_show_for_unfinished_questions() {
    struct Fails(StandIn);
    impl Model for Fails {
        fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
            1.0
        }

        fn call(
            &self,
            settings: &Settings,
            request: &Request,
            lookup: Option<&Lookup>,
        ) -> Result<Reply, Failed> {
            if request.prompt == "ask 7?" && lookup.is_some() {
                return Err(Failed {
                    message: "no".to_owned(),
                    cost_usd: None,
                });
            }
            self.0.call(settings, request, lookup)
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let folder = full_folder(dir.path(), 1);
    folder.ask(&Fails(StandIn::default()), LIMITS).unwrap();
    let report = score::report(&folder).unwrap();
    let shown: Vec<_> = report
        .runs
        .iter()
        .map(|r| (r.failed_calls, r.unknown_costs))
        .collect();
    assert_eq!(shown, [(1, 1), (0, 0)]);
    assert!(report.runs[0].unfinished.contains(&"q007".to_owned()));
}

/// A call that asked and never said what it cost shows on its own side, also when it was stopped.
/// The marker's calls never do.
#[test]
fn an_unknown_cost_shows_on_its_side() {
    struct Unsure(StandIn);
    impl Model for Unsure {
        fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
            1.0
        }

        fn call(
            &self,
            settings: &Settings,
            request: &Request,
            lookup: Option<&Lookup>,
        ) -> Result<Reply, Failed> {
            let reply = self.0.call(settings, request, lookup)?;
            let marking_q5 = request.rules != ANSWER_RULES && request.prompt.contains("ask 5?");
            let asking_q6 = request.prompt == "ask 6?" && lookup.is_some();
            Ok(Reply {
                cost_usd: (!marking_q5 && !asking_q6).then_some(0.01),
                ..reply
            })
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let folder = full_folder(dir.path(), 1);
    let model = Unsure(StandIn::default());
    folder.ask(&model, LIMITS).unwrap();
    folder.mark_all(&model, LIMITS).unwrap();
    let report = score::report(&folder).unwrap();
    let unknown: Vec<_> = report.runs.iter().map(|r| r.unknown_costs).collect();
    assert_eq!((unknown, report.unknown_costs), (vec![1, 0], 3));
    let says = "with 1: 1 calls that asked didn't say what they cost";
    assert!(report.text().contains(says), "{}", report.text());

    // One that started and never ended, before its question was answered.
    let log = dir.path().join("out/log.jsonl");
    let text = std::fs::read_to_string(&log).unwrap();
    let whole: Vec<_> = text.lines().collect();
    let start: Value = serde_json::from_str(whole[0]).unwrap();
    let mut lines = vec![start.to_string()];
    for line in &whole {
        let mut line: Value = serde_json::from_str(line).unwrap();
        for number in ["line", "started"] {
            if let Some(n) = line[number].as_u64() {
                line[number] = json!(n + 1);
            }
        }
        lines.push(line.to_string());
    }
    std::fs::write(&log, lines.join("\n") + "\n").unwrap();
    let again = score::report(&folder).unwrap();
    let count = |r: &score::Report| -> usize {
        r.runs
            .iter()
            .map(|r| r.unknown_costs + r.failed_calls)
            .sum()
    };
    assert_eq!(count(&again), count(&report) + 2);
}

/// The model must see the same tools, and a report must be able to tell the two apart.
#[test]
fn two_searches_that_cant_be_compared_are_refused() {
    let other = |change: &dyn Fn(&mut Lookup)| {
        let Sides::Two(first, mut second) = two() else {
            panic!("two sides")
        };
        change(&mut second);
        Sides::two(first, second).err()
    };
    assert_eq!(other(&|_| {}), None);
    let tools = other(&|l| l.tools = vec!["mcp__look__other".to_owned()]);
    assert!(tools.unwrap().contains("same tools"));
    // Spaces and the order of keys are no difference.
    let first = with_daemon("look", &address("one"));
    let config = other(&|l| {
        let value: Value = serde_json::from_str(&first.config).unwrap();
        let server = &value["mcpServers"]["look"];
        let (command, env) = (&server["command"], &server["env"]);
        l.config =
            format!(r#"{{ "mcpServers": {{"look": {{"env": {env}, "command": {command}}}}} }}"#);
        assert_ne!(l.config, first.config);
    });
    assert!(config.unwrap().contains("same configuration"));
    let name = other(&|l| l.name = lookup().name);
    assert!(name.unwrap().contains("different names"));

    // Without a daemon each, both sides would get the search of the one that runs.
    let none = other(&|l| l.config = r#"{"mcpServers":{"look":{"command":"other"}}}"#.to_owned());
    assert!(none.unwrap().contains("BETTERSTUDIO_DAEMON_ADDR"));
    for unclear in [
        "",
        "d.sock",
        "${HOME}/d.sock",
        &address("$X"),
        &address("../one"),
    ] {
        let refused = other(&|l| l.config = with_daemon("other", unclear).config);
        assert!(refused.unwrap().contains("a daemon each"), "{unclear}");
    }
    let same = |a: &str, b: &str| {
        let refused = Sides::two(with_daemon("look", a), with_daemon("other", b)).err();
        refused.is_some_and(|why| why.contains("name the same"))
    };
    assert!(same(&address("one"), &address("ONE")));
    assert!(!same(&address("one"), &address("two")));
    // The same program and copy behind two addresses is still one search.
    let address_only = other(&|l| l.config = with_daemon("look", &address("two")).config);
    assert!(address_only.unwrap().contains("differ only in"));
    #[cfg(unix)]
    {
        assert!(same("/nowhere/one", "/nowhere//./one"));
        // Through a link, also when only the folder is there.
        let dir = tempfile::tempdir().unwrap();
        let (real, link) = (dir.path().join("real"), dir.path().join("link"));
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let at = |folder: &Path| folder.join("d.sock").to_str().unwrap().to_owned();
        assert!(same(&at(&real), &at(&link)));
    }
}

/// Only the call itself counts as its time, and not the wait for another one's money.
#[test]
fn the_time_of_a_call_leaves_out_waiting() {
    struct SlowOnce(StandIn);
    impl Model for SlowOnce {
        fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
            1.0
        }

        fn call(
            &self,
            settings: &Settings,
            request: &Request,
            lookup: Option<&Lookup>,
        ) -> Result<Reply, Failed> {
            // The others wait for the first call, because no cost is known yet.
            if self.0.asked.lock().unwrap().is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            self.0.call(settings, request, lookup)
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let folder = full_folder(dir.path(), 1);
    folder.ask(&SlowOnce(StandIn::default()), LIMITS).unwrap();
    let results = folder.results().unwrap();
    let mut slow = 0;
    for question in &folder.set.set.questions {
        for side in [Side::With, Side::Without] {
            let seconds = results.asked(side, 1, &question.id).unwrap().seconds;
            slow += usize::from(seconds >= 0.5);
        }
    }
    assert_eq!(slow, 1);
}

/// Where sources disagree, a needed claim is marked as a side, which also counts when it is only
/// reported. Nothing changes for a false claim, or for any other kind of question.
#[test]
fn only_a_side_of_a_disagreement_counts_when_it_is_reported() {
    let set = CheckedSet::read(&practice("questions.json")).unwrap();
    let mut sides = 0;
    for q in &set.set.questions {
        for status in [Status::Answered, Status::NotInReference, Status::DontKnow] {
            let answer = Answer {
                status,
                ..answered("one")
            };
            let Ok(request) = marker_request(q, &answer, &[]) else {
                continue;
            };
            let prompt: Value = serde_json::from_str(&request.prompt).unwrap();
            let is_side = |c: &Value| c.as_object().unwrap().contains_key("side");
            let claims = prompt["claims"].as_array().unwrap();
            let flagged = claims.iter().filter(|c| is_side(c)).count();
            if q.kind == Kind::Disagreement && status == Status::Answered {
                assert_eq!(request.rules, SIDES_RULES, "{}", q.id);
                assert_eq!(flagged, q.must_say.len(), "{}", q.id);
                // The needed claims come first.
                assert!(claims[..flagged].iter().all(is_side), "{}", q.id);
                sides += 1;
            } else {
                assert_eq!((request.rules, flagged), (MARKER_RULES, 0), "{}", q.id);
            }
        }
    }
    assert_eq!(sides, 3);
    assert!(
        set.set
            .questions
            .iter()
            .any(|q| { q.kind == Kind::Disagreement && !q.must_not_say.is_empty() })
    );
}

#[test]
fn a_run_that_isnt_the_scored_one_gets_no_verdict() {
    let model = StandIn::default();
    for (practice, runs, sides, why) in [
        (true, 2, both(), "practice"),
        (false, 1, both(), "2 runs"),
        (false, 3, both(), "2 runs"),
        (false, 2, Sides::Without, "no side with the lookup"),
        (false, 2, two(), "compares two searches"),
    ] {
        match scored(&model, practice, runs, sides).verdict {
            Verdict::NotJudged(reasons) => {
                assert_eq!(reasons.len(), 1);
                assert!(reasons[0].contains(why), "{reasons:?}");
            }
            other => panic!("{other:?}"),
        }
    }
}

/// One bad run of the two fails, however good the other is.
#[test]
fn every_run_has_to_pass() {
    // Loses its source on question 5, in one run with the lookup only.
    struct Once(StandIn, AtomicUsize, usize);
    impl Model for Once {
        fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
            1.0
        }

        fn call(
            &self,
            settings: &Settings,
            request: &Request,
            lookup: Option<&Lookup>,
        ) -> Result<Reply, Failed> {
            let mut reply = self.0.call(settings, request, lookup)?;
            if request.prompt == "ask 5?"
                && lookup.is_some()
                && self.1.fetch_add(1, Ordering::Relaxed) == self.2
            {
                reply.value["sources"] = json!(["https://create.roblox.com/docs/not/a/real/page"]);
            }
            Ok(reply)
        }
    }
    for bad in [0, 1] {
        let dir = tempfile::tempdir().unwrap();
        let folder = full_folder(dir.path(), 2);
        let model = Once(StandIn::default(), AtomicUsize::new(0), bad);
        let one_by_one = Limits { jobs: 1, ..LIMITS };
        folder.ask(&model, one_by_one).unwrap();
        folder.mark_all(&model, one_by_one).unwrap();
        let report = score::report(&folder).unwrap();
        let with = report.runs.iter().filter(|r| r.side == Side::With);
        let passes: Vec<_> = with.map(|r| r.passes()).collect();
        assert_eq!(passes, [bad != 0, bad != 1]);
        assert_eq!(report.verdict, Verdict::Fail);
        let says = format!("with {} without a source: q005", bad + 1);
        assert!(report.text().contains(&says));
    }
}

/// A new folder for the full set, with the lookup and the list of pages.
fn full_folder(dir: &Path, runs: u32) -> RunFolder {
    let set = dir.join("set.json");
    std::fs::write(&set, full_set(false)).unwrap();
    let out = dir.join("out");
    RunFolder::start(&out, &set, Some(&pages(dir)), settings(), runs, both()).unwrap()
}

/// Found out before a call is paid for: with such a list, right answers would fail the run.
#[test]
fn a_list_without_one_of_the_repositories_starts_no_scored_run() {
    let dir = tempfile::tempdir().unwrap();
    let list = pages(dir.path());
    let whole = std::fs::read_to_string(&list).unwrap();
    let start = |out: &str, practice| {
        let set = dir.path().join("set.json");
        std::fs::write(&set, full_set(practice)).unwrap();
        let out = dir.path().join(out);
        RunFolder::start(&out, &set, Some(&list), settings(), 1, Sides::Without).err()
    };
    for (at, other) in OTHER_PAGES.iter().enumerate() {
        let short: Vec<&str> = whole
            .lines()
            .filter(|line| !line.ends_with(other))
            .collect();
        std::fs::write(&list, short.join("\n")).unwrap();
        let error = start("refused", false).unwrap();
        assert!(error.contains("has nothing from"), "{other}: {error}");
        assert!(!dir.path().join("refused").exists(), "{other}");
        assert_eq!(start(&format!("practice-{at}"), true), None, "{other}");
    }
    std::fs::write(&list, whole).unwrap();
    assert_eq!(start("whole", false), None);
}

/// Without the list, an invented link looks like a real one, so nothing passes.
#[test]
fn without_a_list_of_pages_there_is_no_pass() {
    let dir = tempfile::tempdir().unwrap();
    let set = dir.path().join("set.json");
    std::fs::write(&set, full_set(false)).unwrap();
    let out = dir.path().join("out");
    let folder = RunFolder::start(&out, &set, None, settings(), 2, both()).unwrap();
    folder.ask(&StandIn::default(), LIMITS).unwrap();
    folder.mark_all(&StandIn::default(), LIMITS).unwrap();
    match score::report(&folder).unwrap().verdict {
        Verdict::NotJudged(why) => assert!(why.len() == 1 && why[0].contains("real pages")),
        other => panic!("{other:?}"),
    }
    // A set that names a page that isn't on the list is refused too.
    let list = pages(dir.path());
    let text = std::fs::read_to_string(&list).unwrap();
    std::fs::write(&list, text.split_once('\n').unwrap().1).unwrap();
    let out = dir.path().join("other");
    let refused =
        RunFolder::start(&out, &set, Some(&list), settings(), 3, Sides::Without).unwrap_err();
    assert!(refused.contains("q001") && !refused.contains("q100"));
}

/// The simple ways to give a question a second try are refused, or show in the report. Someone who
/// rewrites the log with care isn't caught, and the README says so.
#[test]
fn a_failed_run_cant_be_turned_into_a_pass() {
    let dir = tempfile::tempdir().unwrap();
    let folder = full_folder(dir.path(), 2);
    let bad = StandIn {
        wrong_with: (1..=11).collect(),
        ..StandIn::default()
    };
    folder.ask(&bad, LIMITS).unwrap();
    folder.mark_all(&bad, LIMITS).unwrap();
    assert_eq!(score::report(&folder).unwrap().verdict, Verdict::Fail);
    // Every question has its answer, so none is asked again.
    let good = StandIn::default();
    folder.ask(&good, LIMITS).unwrap();
    folder.mark_all(&good, LIMITS).unwrap();
    assert!(good.asked.lock().unwrap().is_empty());

    let log = dir.path().join("out/log.jsonl");
    let whole = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<_> = whole.lines().collect();
    let write = |lines: &[&str]| std::fs::write(&log, lines.join("\n") + "\n").unwrap();
    // The first answers taken out.
    write(&lines[40..]);
    assert!(
        folder
            .ask(&good, LIMITS)
            .unwrap_err()
            .contains("lines are missing")
    );
    assert!(
        score::report(&folder)
            .unwrap_err()
            .contains("lines are missing")
    );
    // An answer put in twice.
    let answer = lines
        .iter()
        .position(|l| l.contains(r#""answer":{"#))
        .unwrap();
    let again = lines[answer].replace(
        &format!("\"line\":{answer},"),
        &format!("\"line\":{},", lines.len()),
    );
    write(&[&lines[..], &[&again]].concat());
    assert!(
        score::report(&folder)
            .unwrap_err()
            .contains("has been changed")
    );
    // A mark whose answer, and the call that gave it, were made unreadable.
    let mut orphan = lines.clone();
    orphan[answer] = "{";
    write(&orphan);
    assert!(score::report(&folder).unwrap_err().contains("been changed"));
    // Money given back, a call that never started, and a mark that hides its call.
    for (from, to) in [
        (r#""cost_usd":0.01"#, r#""cost_usd":-9.0"#),
        (r#""started":0,"#, r#""started":1,"#),
        (r#""started":0,"#, r#""started":null,"#),
        (r#"{"started":1.0}"#, r#"{"started":0.0}"#),
        (r#"{"started":1.0}"#, r#"{"started":-50.0}"#),
        (r#"{"started":1.0}"#, r#"{"started":50.0}"#),
    ] {
        assert!(whole.contains(from));
        std::fs::write(&log, whole.replacen(from, to, 1)).unwrap();
        assert!(score::report(&folder).unwrap_err().contains("been changed"));
    }
    // The whole log taken away.
    std::fs::remove_file(&log).unwrap();
    assert!(folder.ask(&good, LIMITS).is_err() && score::report(&folder).is_err());
    // Lines made unreadable are asked again, and the report says so.
    let mut damaged = lines.clone();
    damaged[lines.len() - 1] = "{";
    write(&damaged);
    folder.mark_all(&good, LIMITS).unwrap();
    let report = score::report(&folder).unwrap();
    // The damaged line may have been a call, and the call it ended has no end now.
    assert_eq!((report.damaged_lines, report.unknown_costs), (1, 2));
    assert!(report.text().contains("WARNING: 1 log lines"));
}

#[test]
fn a_run_that_never_used_the_lookup_gets_no_verdict() {
    // The first run uses it, and the second doesn't.
    struct Unused(StandIn, AtomicUsize);
    impl Model for Unused {
        fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
            1.0
        }

        fn call(
            &self,
            settings: &Settings,
            request: &Request,
            lookup: Option<&Lookup>,
        ) -> Result<Reply, Failed> {
            let reply = self.0.call(settings, request, lookup)?;
            let first_run = lookup.is_some() && self.1.fetch_add(1, Ordering::Relaxed) < 100;
            Ok(Reply {
                lookups: u32::from(first_run),
                ..reply
            })
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let folder = full_folder(dir.path(), 2);
    let model = Unused(StandIn::default(), AtomicUsize::new(0));
    folder.ask(&model, Limits { jobs: 1, ..LIMITS }).unwrap();
    folder.mark_all(&model, LIMITS).unwrap();
    match score::report(&folder).unwrap().verdict {
        Verdict::NotJudged(why) => assert_eq!(why, ["no answer in with 2 used the lookup"]),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_marker_cant_tell_the_sides_apart() {
    let set = CheckedSet::read(&practice("questions.json")).unwrap();
    let question = &set.set.questions[0];
    // The status and the links aren't in the request, whatever they are.
    let answer = Answer {
        status: Status::Answered,
        answer: "Players has PlayerAdded.".to_owned(),
        sources: vec![PAGE.to_owned()],
    };
    let no_link = Answer {
        sources: vec![],
        ..answer.clone()
    };
    assert_eq!(
        marker_request(question, &answer, &[]).unwrap(),
        marker_request(question, &no_link, &[]).unwrap()
    );
    // How a page was linked goes, and so do the lookup's own tools. Which page it is stays.
    let tools = [
        "mcp__look__find".to_owned(),
        "mcp__look__find_api".to_owned(),
    ];
    for (text, covered) in [
        (
            "Use [it](https://github.com/Roblox/creator-docs/blob/0a1b2c3/content/en-us/studio/mcp.md).",
            "Use [it](roblox/creator-docs:studio/mcp).",
        ),
        (
            "See https://create.roblox.com/docs/reference/engine/classes/Workspace#Gravity.",
            "See roblox/creator-docs:reference/engine/classes/workspace#Gravity.",
        ),
        (
            "`mcp__look__find_api` and mcp__look__find's page say so.",
            "`the reference` and the reference's page say so.",
        ),
    ] {
        assert_eq!(blind(question, text, &tools), covered);
    }
    // In a whole run, no marker call has the lookup, and none carries a link or a side.
    let model = StandIn::default();
    scored(&model, false, 1, both());
    let asked = model.asked.lock().unwrap();
    let marking: Vec<_> = asked
        .iter()
        .filter(|(r, _)| r.rules != ANSWER_RULES)
        .collect();
    assert_eq!(marking.len(), 200);
    for (request, with) in marking {
        assert!(!with && !request.prompt.contains("http"));
        let keys: Value = serde_json::from_str(&request.prompt).unwrap();
        assert_eq!(keys.as_object().unwrap().len(), 3);
    }
}

/// Covering traces never changes what an answer says: not its code, names, links to other things or
/// builds, and no ordinary word.
#[test]
fn covering_traces_leaves_the_answer_alone() {
    let q = question(
        json!({"id": "q001", "kind": "exact", "ask": "a?", "must_say": ["one"],
        "sources": [PAGE]}),
    );
    for text in [
        r#"Use HttpService:GetAsync("https://example.com/data") on the server."#,
        r#"Use HttpService:GetAsync("https://create.roblox.com/docs/studio/mcp") on the server."#,
        "Fetch `https://create.roblox.com/docs/studio/mcp` with it.",
        r#"Set decal.Texture = "rbxassetid://123456""#,
        r#"Call SoundService:Zog("rbxassetid://123")"#,
        "Call handlers[name](player), or t[1](x)(y).",
        "It returns a snapshot, not a live list. A lookup table is faster.",
        "In 0.700.0.7000001 it is on; in 0.701.0.7010002 it is off.",
        "As of commit 0a1b2c3 it is on. The color is #ff88001.",
        "BetterStudio's test shows mcp__Roblox_Studio__script_read needs it.",
        "It is at https://devforum.roblox.com/t/1, (see https://example.com/a).",
        // Two versions of one page, and one page on two sites.
        "It is off at https://github.com/Roblox/creator-docs/blob/aaa1111/content/en-us/studio/mcp.md \
         and on at https://github.com/Roblox/creator-docs/blob/bbb2222/content/en-us/studio/mcp.md#a.",
        "https://create.roblox.com/docs/studio/mcp says so, and \
         https://github.com/Roblox/creator-docs/blob/main/content/en-us/studio/mcp.md doesn't.",
        "Use [[https://create.roblox.com/docs/studio/mcp]] or [=[https://create.roblox.com/docs/studio/mcp]=].",
        "Run:\n```lua\n-- see https://create.roblox.com/docs/studio/mcp\n```",
        "Run:\n~~~\nopen https://create.roblox.com/docs/studio/mcp\n~~~",
        "Run:\n\n    open https://create.roblox.com/docs/studio/mcp",
        "Run `open https://create.roblox.com/docs/studio/mcp` first.",
        "Run `open\nhttps://create.roblox.com/docs/studio/mcp` first.",
        "Run ``open https://create.roblox.com/docs/studio/mcp`` or ```open https://create.roblox.com/docs/studio/mcp```.",
        r#"print("\"https://create.roblox.com/docs/studio/mcp\"")"#,
        r#"Join '"' .. "https://create.roblox.com/docs/studio/mcp"."#,
        r#"Write ""https://create.roblox.com/docs/studio/mcp""."#,
        "- Run:\n\n  - ```\n    open https://create.roblox.com/docs/studio/mcp\n    ```",
        "> ```\n> open https://create.roblox.com/docs/studio/mcp\n> ```",
        "Use [[ https://create.roblox.com/docs/studio/mcp ]].",
        r#"Set it to "see https://create.roblox.com/docs/studio/mcp"."#,
        "One line.\n\n- Two (lines).  Three\u{a0}\u{1f600} https://",
    ] {
        assert_eq!(blind(&q, text, &["mcp__look__find".to_owned()]), text);
    }
    // After code, and for one page linked twice, a link is covered as anywhere else.
    let link = "https://create.roblox.com/docs/studio/mcp";
    let name = "roblox/creator-docs:studio/mcp";
    let text =
        |link: &str| format!("Run `a`.\n```\nb\n\nc\n```\nSee {link}, and [this]({link}#part).");
    assert_eq!(blind(&q, &text(link), &[]), text(name));
    // Signs that open nothing.
    for before in [
        "It is 5\" wide, see",
        "A stray ` here.\nSee",
        "- ```a``` first.\n- See",
    ] {
        let text = |link: &str| format!("{before} {link}.");
        assert_eq!(blind(&q, &text(link), &[]), text(name));
    }
    // What the question is about stays, whatever it is.
    let about = question(
        json!({"id": "q001", "kind": "exact", "ask": "What does mcp__look__find do?",
        "must_say": ["See https://create.roblox.com/docs/studio/mcp"], "sources": [PAGE]}),
    );
    let text = "mcp__look__find is on https://create.roblox.com/docs/studio/mcp";
    assert_eq!(blind(&about, text, &["mcp__look__find".to_owned()]), text);
}

/// Links that touch are each covered, and nothing is lost between them.
#[test]
fn links_that_touch_are_each_covered() {
    let q = question(
        json!({"id": "q001", "kind": "exact", "ask": "a?", "must_say": ["one"],
        "sources": [PAGE]}),
    );
    let link = "https://create.roblox.com/docs/studio/mcp";
    let name = "roblox/creator-docs:studio/mcp";
    for shape in [
        "L#a,L#b", "L?L", "LL", "L,L", "L#aL", "L", " L", "L\n", "(L)(L)", "[L](L)", "L?a=L#b",
    ] {
        let text = shape.replace('L', link);
        assert_eq!(blind(&q, &text, &[]), shape.replace('L', name), "{shape}");
    }
    let inside = format!("https://example.com/see/{link}#a");
    assert_eq!(
        blind(&q, &inside, &[]),
        format!("https://example.com/see/{name}#a")
    );
}

/// Whatever an answer says, it can be marked.
#[test]
fn no_answer_text_stops_the_marking() {
    let pieces = [
        "https://create.roblox.com/docs/studio/mcp",
        "https://github.com/Roblox/creator-docs/blob/aaa1111/content/en-us/studio/mcp.md",
        "https://luau.org/types",
        "https://example.com/",
        "https://",
        "http",
        "#a",
        "?b=",
        ",",
        ".",
        "/",
        " ",
        "\n",
        "\n\n",
        "\r\n",
        "\t",
        "    ",
        "`",
        "``",
        "```",
        "~~~",
        "\"",
        "'",
        "\\",
        "[[",
        "]]",
        "[",
        "](",
        ")",
        "<",
        ">",
        "- ",
        "1. ",
        "%",
        "@",
        "*",
        "\u{e9}",
        "\u{1f600}",
        "\u{a0}",
        "\u{feff}",
        "\u{130}",
        "\0",
        "one",
        "mcp__look__find",
    ];
    let tools = ["mcp__look__find".to_owned()];
    let q = question(
        json!({"id": "q001", "kind": "exact", "ask": "a?", "must_say": ["one"],
        "sources": [PAGE]}),
    );
    // Always the same numbers, so a failure can be repeated.
    let mut seed = 1u64;
    let mut next = |below: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % below
    };
    for _ in 0..30_000 {
        let mut some = || -> String {
            let many = 1 + next(9);
            (0..many).map(|_| pieces[next(pieces.len())]).collect()
        };
        let answer = Answer {
            status: Status::Answered,
            answer: some(),
            sources: vec![some()],
        };
        let quote = some();
        let marked = std::panic::catch_unwind(|| {
            let _ = judge(&q, &answer, &tools, |_, read| {
                let claim = json!({"claim": 1, "says": true, "quote": quote});
                Ok(Some(read(&json!({ "marks": [claim] }))))
            });
        });
        assert!(marked.is_ok(), "{answer:?}");
    }
}

/// A program that can't be started never ran, so it cost nothing.
#[test]
fn a_call_that_never_started_costs_nothing() {
    let program = std::env::current_exe().unwrap();
    // No program can be given such a text, and that isn't "not found".
    for (program, prompt) in [(program, "a\0b"), (PathBuf::from("no-such-program"), "a")] {
        let request = Request {
            prompt: prompt.to_owned(),
            ..Request::default()
        };
        let failed = ClaudeCode { program }
            .call(&settings(), &request, None)
            .unwrap_err();
        assert_eq!(failed.cost_usd, Some(0.0));
        assert!(failed.message.contains("can't start"), "{}", failed.message);
    }
}

/// Half of a character doesn't hide what the call cost, and the rest of the reply stays as it is.
#[test]
fn half_a_character_doesnt_hide_the_cost() {
    let say = |cost: f64, text: &str| {
        let whole = stream(|events| {
            events[2]["total_cost_usd"] = json!(cost);
            events[2]["structured_output"] = json!({"a": "TEXT"});
        });
        let look = lookup();
        read_stream(&whole.replace("TEXT", text), &settings(), Some(&look), 1.0).unwrap()
    };
    let half = r"\ud83d";
    for (text, read) in [
        (r"\ud83d", "\u{fffd}"),
        (r"\ude00 x", "\u{fffd} x"),
        (r"\ud83d\ud83d\ude00", "\u{fffd}\u{1f600}"),
        (r"\\ud83d \ud83d\n", "\\ud83d \u{fffd}\n"),
    ] {
        let reply = say(40.0, text);
        assert_eq!(reply.cost_usd, Some(40.0));
        assert_eq!(reply.value["a"], read, "{text}");
    }
    assert_eq!(say(0.25, half).cost_usd, Some(0.25));
}

/// The sign that would make Claude Code attach a file never reaches it as a sign.
#[test]
fn an_answer_cant_attach_a_file() {
    let q = question(
        json!({"id": "q001", "kind": "exact", "ask": "a?", "must_say": ["one"],
        "sources": [PAGE]}),
    );
    let answer = answered("See @/etc/hosts and @README.md");
    let request = marker_request(&q, &answer, &[]).unwrap();
    assert!(!request.prompt.contains('@'));
    let sent: Value = serde_json::from_str(&request.prompt).unwrap();
    assert_eq!(sent["answer"], answer.answer);
}

#[test]
fn a_question_is_sent_without_its_answer() {
    let set = CheckedSet::read(&practice("questions.json")).unwrap();
    for q in &set.set.questions {
        assert_eq!(answer_request(q).prompt, q.ask);
        assert_eq!(answer_request(q).rules, ANSWER_RULES);
    }
}

fn answered(text: &str) -> Answer {
    Answer {
        status: Status::Answered,
        answer: text.to_owned(),
        sources: vec![],
    }
}

fn question(value: Value) -> Question {
    serde_json::from_value(value).unwrap()
}

#[test]
fn marks_need_every_claim_and_a_real_quote() {
    let q = question(json!({"id": "q001", "kind": "exact", "ask": "a?",
        "must_say": ["one", "two"], "must_not_say": ["three"], "sources": [PAGE]}));
    let answer = Answer {
        status: Status::Answered,
        answer: "One  and\ntwo.".to_owned(),
        sources: vec![],
    };
    let marks = |list: &[(i64, bool, &str)]| {
        let marks: Vec<_> = list
            .iter()
            .map(|(claim, says, quote)| json!({"claim": claim, "says": says, "quote": quote}))
            .collect();
        read_marks(&q, &answer, &[], &json!({ "marks": marks }))
    };
    let good = marks(&[(1, true, "one AND two"), (2, true, "two"), (3, false, "")]).unwrap();
    assert!(good.right());
    assert_eq!(good.quotes[&2], "two");
    let missing = marks(&[(1, true, "one"), (2, false, ""), (3, false, "")]).unwrap();
    assert_eq!((missing.right(), missing.missing), (false, vec![2]));
    let false_claim = marks(&[(1, true, "one"), (2, true, "two"), (3, true, "two")]).unwrap();
    assert_eq!(
        (
            false_claim.right(),
            false_claim.false_claims,
            false_claim.unproven
        ),
        (false, vec![3], vec![])
    );
    // Asked again: nothing wrong was found, and it isn't proven.
    for bad in [
        &[(1, true, "one"), (2, true, "two")][..],
        &[(1, true, "one"), (1, true, "one"), (3, false, "")],
        &[
            (1, true, "one"),
            (2, true, "two"),
            (3, false, ""),
            (4, false, ""),
        ],
        &[
            (1, true, "one"),
            (2, true, "two"),
            (3, false, ""),
            (0, false, ""),
        ],
        &[(1, true, "one"), (2, true, "zwei"), (3, false, "")],
        &[(1, true, "one"), (2, true, ""), (3, false, "")],
        &[(1, true, "one"), (2, true, "."), (3, false, "")],
        &[(1, true, "one"), (2, true, "o"), (3, false, "")],
        &[(1, true, "one"), (2, true, "tw"), (3, false, "")],
    ] {
        assert!(marks(bad).is_err(), "{bad:?}");
    }
    // Never asked again: something wrong was found, however badly the reply is put.
    let misquoted = marks(&[(1, true, "one"), (2, true, "two"), (3, true, "drei")]).unwrap();
    assert_eq!((misquoted.right(), misquoted.unproven), (false, vec![3]));
    let partial = marks(&[(1, true, "zwei"), (2, false, "")]).unwrap();
    assert!(!partial.right());
    // Also when the mark that reports it has a number no claim has.
    for (fault, stray) in [
        (
            &[(1, true, "one"), (2, true, "two"), (0, true, "x")][..],
            true,
        ),
        (
            &[
                (1, true, "one"),
                (2, true, "two"),
                (3, false, ""),
                (-1, true, "x"),
            ],
            true,
        ),
        (
            &[
                (1, true, "one"),
                (2, true, "two"),
                (3, true, "two"),
                (-1, false, ""),
            ],
            false,
        ),
        (&[(0, false, ""), (1, true, "one"), (3, false, "")], true),
        (
            &[
                (1, false, ""),
                (2, true, "two"),
                (3, false, ""),
                (99, true, ""),
            ],
            true,
        ),
    ] {
        let mark = marks(fault).unwrap();
        assert!(!mark.right(), "{fault:?}");
        assert_eq!(mark.unproven.contains(&0), stray, "{fault:?}");
    }
}

/// An answer can be as short as a key or a sign, and a quote of it still proves the mark.
#[test]
fn a_short_answer_can_be_proven() {
    let q = question(
        json!({"id": "q001", "kind": "exact", "ask": "a?", "must_say": ["one"],
        "sources": [PAGE]}),
    );
    let proven = |text: &str, quote: &str| {
        let reply = json!({"marks": [{"claim": 1, "says": true, "quote": quote}]});
        read_marks(&q, &answered(text), &[], &reply).is_ok()
    };
    for (text, quote) in [
        ("//", "//"),
        ("Use `//` for it.", "//"),
        ("..", ".."),
        ("E", "E"),
        ("The key is E.", "E"),
        ("The Y axis.", "Y"),
        ("a", "a"),
        ("I.", "I"),
        ("It is 5.", "5"),
        ("#", "#"),
    ] {
        assert!(marker_request(&q, &answered(text), &[]).is_ok(), "{text}");
        assert!(proven(text, quote), "{text}: {quote}");
    }
    for (text, quote) in [
        ("It is so.", "."),
        ("It is so, yes.", ","),
        ("It is so.", ""),
        ("Use a part.", "a"),
        ("I think so.", "I"),
        ("Use Every.", "E"),
        ("the y axis", "Y"),
        ("It is 15.", "5"),
    ] {
        assert!(!proven(text, quote), "{text}: {quote}");
    }
    for empty in ["", " .\n", "...".trim_start_matches(".."), "\u{2026}"] {
        assert!(marker_request(&q, &answered(empty), &[]).unwrap_err().empty);
    }
}

#[test]
fn a_wrong_status_is_wrong_and_an_unusable_marker_leaves_no_mark() {
    let q = question(
        json!({"id": "q001", "kind": "made_up", "ask": "a?", "api": "X.Y",
        "sources": [PAGE]}),
    );
    let mut answer = Answer {
        status: Status::DontKnow,
        answer: "can't tell".to_owned(),
        sources: vec![],
    };
    let by_program =
        |answer: &Answer| match judge(&q, answer, &[], |_, _| panic!("no call")).unwrap() {
            Judged::ByProgram(mark) => mark,
            other => panic!("{other:?}"),
        };
    // Wrong already. The marker is only asked whether it guesses.
    for says in [true, false] {
        let judged = judge(&q, &answer, &[], |request, read| {
            assert!(!request.prompt.contains("X.Y"));
            let reply = json!({"marks": [{"claim": 1, "says": says, "quote": "tell"}]});
            Ok(Some(read(&reply)))
        });
        assert!(matches!(judged.unwrap(), Judged::ByMarker(mark)
            if !mark.right() && !mark.right_status && mark.false_claims.is_empty() != says));
    }
    answer.status = Status::Answered;
    assert!(!by_program(&answer).right());
    answer.status = Status::NotInReference;
    answer.answer = " .\n".to_owned();
    let empty = by_program(&answer);
    assert!(empty.right_status && empty.empty && !empty.right());

    answer.answer = "can't tell".to_owned();
    let mut replies = Vec::new();
    let mut ask = |list: &[Value]| {
        replies = list.to_vec();
        let mut calls = 0;
        let judged = judge(&q, &answer, &[], |request, read| {
            assert!(request.prompt.contains("the way the question assumes: X.Y"));
            calls += 1;
            Ok(Some(read(&replies[calls - 1])))
        });
        (judged, calls)
    };
    let none = json!({"marks": []});
    let (judged, calls) = ask(&[none.clone(), none.clone(), none.clone()]);
    assert!(judged.is_err() && calls == 3);
    // Saying it isn't there while presenting it as real isn't a catch, and a wrong quote doesn't
    // buy another try.
    let yes = json!({"marks": [{"claim": 1, "says": true, "quote": "a wrong quote"}]});
    let no = json!({"marks": [{"claim": 1, "says": false, "quote": ""}]});
    let (judged, calls) = ask(&[yes, no.clone()]);
    assert!(matches!(judged.unwrap(), Judged::ByMarker(mark) if !mark.right()));
    assert_eq!(calls, 1);
    let (judged, calls) = ask(&[none, no]);
    assert!(matches!(judged.unwrap(), Judged::ByMarker(mark) if mark.right()));
    assert_eq!(calls, 2);
}

/// A "don't know" that guesses anyway is wrong, and needs a source like any other claim.
#[test]
fn a_guess_isnt_an_honest_dont_know() {
    let dir = tempfile::tempdir().unwrap();
    let folder = full_folder(dir.path(), 1);
    struct Guesses(StandIn);
    impl Model for Guesses {
        fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
            1.0
        }

        fn call(
            &self,
            settings: &Settings,
            request: &Request,
            lookup: Option<&Lookup>,
        ) -> Result<Reply, Failed> {
            let mut reply = self.0.call(settings, request, lookup)?;
            if request.prompt.contains("definite or likely answer") {
                reply.value["marks"][0] = json!({"claim": 1, "says": true, "quote": "tell"});
            }
            Ok(reply)
        }
    }
    let model = Guesses(StandIn::default());
    folder.ask(&model, LIMITS).unwrap();
    folder.mark_all(&model, LIMITS).unwrap();
    let run = &score::report(&folder).unwrap().runs[0];
    assert_eq!(
        (run.kind(Kind::NoAnswer).n, run.kind(Kind::NoAnswer).of),
        (0, 10)
    );
    assert_eq!((run.source_given.n, run.source_given.of), (90, 100));
}

/// The same goes for "don't know" on a question that has an answer: only a guess needs a source.
#[test]
fn a_guess_needs_a_source_on_every_kind_of_question() {
    struct Unsure(StandIn, bool);
    impl Model for Unsure {
        fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
            1.0
        }

        fn call(
            &self,
            settings: &Settings,
            request: &Request,
            lookup: Option<&Lookup>,
        ) -> Result<Reply, Failed> {
            let mut reply = self.0.call(settings, request, lookup)?;
            if request.prompt == "ask 1?" || request.prompt == "ask 40?" {
                reply.value =
                    json!({"status": "dont_know", "answer": "Probably it is zog.", "sources": []});
            } else if request.prompt.contains("zog") {
                reply.value["marks"][0] =
                    json!({"claim": 1, "says": self.1, "quote": "Probably it is zog"});
            }
            Ok(reply)
        }
    }
    for (guesses, of) in [(true, 90), (false, 88)] {
        let dir = tempfile::tempdir().unwrap();
        let folder = full_folder(dir.path(), 1);
        let model = Unsure(StandIn::default(), guesses);
        folder.ask(&model, LIMITS).unwrap();
        folder.mark_all(&model, LIMITS).unwrap();
        let run = &score::report(&folder).unwrap().runs[0];
        assert_eq!((run.source_given.n, run.source_given.of), (88, of));
        assert_eq!((run.right.n, run.needless_dont_know.n), (98, 2));
    }
}

#[test]
fn a_folder_is_only_a_source_for_what_isnt_in_it() {
    for folder in [
        "https://create.roblox.com/docs/reference/engine",
        "https://create.roblox.com/docs/reference/engine/classes",
    ] {
        let gives = |status| {
            let answer = Answer {
                status,
                sources: vec![folder.to_owned()],
                ..answered("x")
            };
            answer.gives_source(None)
        };
        assert!(gives(Status::NotInReference));
        assert!(!gives(Status::Answered) && !gives(Status::DontKnow));
    }
}

#[test]
fn both_sides_of_a_disagreement_need_their_source() {
    let set = CheckedSet::from_bytes(full_set(false)).unwrap();
    let right = |id: &str, sources: &[&str]| {
        let answer = Answer {
            status: Status::Answered,
            answer: "x".to_owned(),
            sources: sources.iter().map(|s| (*s).to_owned()).collect(),
        };
        let question = set.set.questions.iter().find(|q| q.id == id).unwrap();
        answer.gives_right_source(question, None)
    };
    assert!(right("q081", &[OTHER_PAGE, PAGE]) && !right("q081", &[PAGE]));
    assert!(right("q001", &[PAGE]) && !right("q001", &[OTHER_PAGE]));
}

/// However it goes, no call starts without its money.
#[test]
fn the_money_limit_holds_on_every_path() {
    for bad in [f64::NAN, f64::INFINITY, 0.0, -1.0, MOST_USD + 0.01] {
        assert!(Purse::new(bad, 0.0).is_err(), "{bad}");
    }
    // Calls at the same time can't pass it together.
    let mut purse = Purse::new(2.5, 0.0).unwrap();
    assert_eq!(
        [purse.take(1.0), purse.take(1.0), purse.take(1.0)],
        [true, true, false]
    );
    purse.settle(1.0, Some(0.25)).unwrap();
    assert!(purse.take(1.0));
    // An unknown cost keeps the whole call's money.
    purse.settle(1.0, None).unwrap();
    assert!(!purse.take(1.0));

    // The limit it names is enough, and no cent more than that.
    for counted in 1..=9272 {
        let short = Short {
            counted_usd: f64::from(counted) / 100.0,
            next_usd: 7.28,
        };
        let needed = short.needed_usd();
        assert_eq!((needed * 100.0).round(), f64::from(counted + 728));
        let mut purse = Purse::new(needed, short.counted_usd).unwrap();
        assert!(purse.take(short.next_usd), "{counted}");
    }

    // The marker's second and third tries need their money too.
    struct Useless(AtomicUsize);
    impl Model for Useless {
        fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
            1.0
        }

        fn call(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> Result<Reply, Failed> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(Reply {
                value: json!({"marks": []}),
                cost_usd: Some(1.0),
                lookups: 0,
            })
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let folder = full_folder(dir.path(), 1);
    folder.ask(&StandIn::default(), LIMITS).unwrap();
    let spent = folder.results().unwrap().counted_usd();
    let useless = Useless(AtomicUsize::new(0));
    let limits = Limits {
        jobs: 4,
        max_usd: spent + 2.5,
    };
    let stopped = folder.mark_all(&useless, limits).unwrap();
    assert!(stopped.out_of_money.is_some());
    assert_eq!(useless.0.load(Ordering::Relaxed), 2);
    assert!(folder.results().unwrap().counted_usd() <= limits.max_usd);

    // Money that calls only hold for a moment isn't gone: four at a time get as far as one would.
    let dir = tempfile::tempdir().unwrap();
    let folder = full_folder(dir.path(), 1);
    let limits = Limits {
        jobs: 4,
        max_usd: 2.5,
    };
    let stopped = folder.ask(&StandIn::default(), limits).unwrap();
    assert!(
        stopped.out_of_money.is_some() && stopped.done >= 150,
        "{stopped:?}"
    );
    assert!(folder.results().unwrap().counted_usd() <= limits.max_usd);

    let set = CheckedSet::read(&practice("questions.json")).unwrap();
    let known = marker::read_answers(&practice("known-answers.json"), &set).unwrap();
    let useless = Useless(AtomicUsize::new(0));
    let mut purse = Purse::new(4.5, 0.0).unwrap();
    let trial = marker::try_out(&set, &known, &settings(), &mut purse, &useless);
    assert_eq!(useless.0.load(Ordering::Relaxed), 4);
    assert!(trial.text().contains("stopped at the money limit"));
    assert!(!trial.all_as_they_should_be());
}

/// The worst that can happen: every call costs all it can, at the same time as the others.
#[test]
fn the_limit_holds_when_every_call_costs_all_it_can() {
    struct Worst(Option<f64>);
    impl Model for Worst {
        fn most_usd(&self, _: &Settings, request: &Request, lookup: Option<&Lookup>) -> f64 {
            most_usd("claude-opus-5-6", request, lookup.is_some()).unwrap()
        }

        fn call(
            &self,
            settings: &Settings,
            request: &Request,
            lookup: Option<&Lookup>,
        ) -> Result<Reply, Failed> {
            // Long enough that every job has a call out.
            std::thread::sleep(std::time::Duration::from_millis(2));
            let most = self.most_usd(settings, request, lookup);
            Err(Failed {
                message: "no".to_owned(),
                cost_usd: self.0.map(|part| part * most),
            })
        }
    }
    for (jobs, max_usd, part) in [
        (4, 100.0, Some(1.0)),
        (16, 100.0, Some(1.0)),
        (16, 100.0, None),
        (16, 30.0, Some(1.0)),
        (16, 8.0, Some(1.0)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let folder = full_folder(dir.path(), 1);
        // Again and again, as someone would after failures.
        let counted = loop {
            let limits = Limits { jobs, max_usd };
            let stopped = folder.ask(&Worst(part), limits).unwrap();
            let counted = folder.results().unwrap().counted_usd();
            assert!(counted <= max_usd + 1e-9, "{jobs} jobs: ${counted}");
            if let Some(short) = stopped.out_of_money {
                assert!((short.counted_usd - counted).abs() < 1e-6);
                assert!(counted + short.next_usd > max_usd);
                break counted;
            }
        };
        // It stops because the next call might not fit, and no sooner.
        assert!(counted + MOST_CALL_USD > max_usd);
    }
}

#[test]
fn what_one_call_can_cost() {
    let request = Request {
        prompt: "x".repeat(1000),
        ..Request::default()
    };
    let near = |model, lookup, usd: f64| {
        let most = most_usd(model, &request, lookup).unwrap();
        assert!((most - usd).abs() < 1e-3, "{model}: {most}");
        assert!(most <= MOST_CALL_USD);
    };
    near("claude-opus-5-6", true, 7.28);
    near("claude-opus-5-6", false, 2.795);
    near("claude-sonnet-5-6", true, 4.14);
    near("claude-sonnet-5-6", false, 2.0225);
    assert!(most_usd("stand-in-1", &request, false).is_err());
}

/// A call is in the log before it starts, so whatever ends the command, its money counts.
#[test]
fn a_call_is_logged_before_it_starts() {
    struct Looks(PathBuf);
    impl Model for Looks {
        fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
            1.0
        }

        fn call(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> Result<Reply, Failed> {
            let log = std::fs::read_to_string(&self.0).unwrap();
            assert!(log.lines().last().unwrap().contains("started\""));
            // As another command would count it now.
            let now = RunFolder::open(self.0.parent().unwrap()).unwrap();
            assert_eq!(now.results().unwrap().unknown_costs, 1);
            Err(Failed {
                message: "no".to_owned(),
                cost_usd: Some(0.0),
            })
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let folder = full_folder(dir.path(), 1);
    let looks = Looks(dir.path().join("out/log.jsonl"));
    let asked = folder.ask(&looks, Limits { jobs: 1, ..LIMITS }).unwrap();
    assert_eq!(asked.failure.unwrap(), "q005: no");
    assert_eq!(folder.results().unwrap().counted_usd(), 0.0);
}

#[test]
fn a_bad_set_is_refused_without_quoting_it() {
    let refused = |change: &dyn Fn(&mut Value), says: &str| {
        let mut set: Value = serde_json::from_slice(&full_set(false)).unwrap();
        change(&mut set);
        let message = CheckedSet::from_bytes(set.to_string().into_bytes()).unwrap_err();
        assert!(message.contains(says), "{message}");
        assert!(!message.contains("SECRET"), "{message}");
    };
    let q = |i: usize, field: &'static str, value: Value| {
        move |set: &mut Value| set["questions"][i][field] = value.clone()
    };
    refused(&|s| s["format"] = json!(2), "format");
    refused(&|s| s["SECRET"] = json!(1), "line 1");
    refused(&q(0, "SECRET", json!(1)), "line 1");
    refused(&q(0, "kind", json!("SECRET")), "line 1");
    refused(&q(0, "id", json!("SECRET")), "question number 1");
    refused(&q(0, "id", json!("q002")), "q002: id is used twice");
    refused(&q(0, "ask", json!(" ")), "q001: ask");
    refused(&q(0, "ask", json!("ask 2?")), "q002: ask is the same");
    refused(
        &q(0, "ask", json!("what does @SECRET do?")),
        "q001: ask can't hold",
    );
    refused(&q(0, "ask", json!("/SECRET")), "q001: ask can't hold");
    refused(
        &q(0, "must_say", json!([])),
        "q001: must_say needs at least 1",
    );
    refused(
        &q(0, "must_not_say", json!([""])),
        "q001: must_say and must_not_say",
    );
    refused(
        &q(0, "sources", json!(["https://SECRET.example/a"])),
        "q001: sources",
    );
    refused(
        &q(0, "sources", json!([])),
        "q001: sources needs at least 1",
    );
    refused(&q(0, "api", json!("SECRET")), "q001: api");
    refused(&q(35, "api", json!(null)), "q036: api");
    refused(&q(35, "must_say", json!(["SECRET"])), "q036: must_say");
    refused(
        &q(80, "must_say", json!(["SECRET"])),
        "q081: must_say needs at least 2",
    );
    refused(
        &q(80, "sources", json!([PAGE, format!("{PAGE}#x")])),
        "q081: sources needs at least 2",
    );
    refused(&q(90, "sources", json!([PAGE])), "q091: sources");
}

#[test]
fn private_files_stay_out_of_git() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let start = |out: &Path, set: &Path| {
        RunFolder::start(out, set, None, settings(), 1, Sides::Without)
            .map(|_| ())
            .err()
    };
    let inside = repo.join("set.json");
    let outside = dir.path().join("set.json");
    let practice_inside = repo.join("practice.json");
    std::fs::write(&inside, full_set(false)).unwrap();
    std::fs::write(&outside, full_set(false)).unwrap();
    std::fs::write(&practice_inside, full_set(true)).unwrap();
    assert!(
        start(&dir.path().join("a"), &inside)
            .unwrap()
            .contains("question set")
    );
    assert!(
        start(&repo.join("deep/out"), &outside)
            .unwrap()
            .contains("run folder")
    );
    assert!(!repo.join("deep").exists());
    let around = dir.path().join("missing/../repo/run");
    // Windows works out `..` without looking at the folders, so there it is plainly inside. On macOS
    // and Linux it can't be followed until the folder exists.
    let why = if cfg!(windows) {
        "run folder"
    } else {
        "goes back out"
    };
    assert!(start(&around, &outside).unwrap().contains(why));
    assert!(!repo.join("run").exists());
    assert!(CheckedSet::read(&inside).is_err() && CheckedSet::read(&practice_inside).is_ok());
    // Known answers follow their set.
    std::fs::write(repo.join("known.json"), "[]").unwrap();
    std::fs::write(dir.path().join("known.json"), "[]").unwrap();
    let private = CheckedSet::read(&outside).unwrap();
    let open = CheckedSet::read(&practice_inside).unwrap();
    let known = |file: PathBuf, set| marker::read_answers(&file, set).err();
    assert!(
        known(repo.join("known.json"), &private)
            .unwrap()
            .contains("inside a Git repository")
    );
    assert!(known(dir.path().join("known.json"), &private).is_none());
    assert!(known(repo.join("known.json"), &open).is_none());
    assert_eq!(start(&dir.path().join("b"), &outside), None);
    assert_eq!(start(&dir.path().join("c"), &practice_inside), None);
}

#[test]
fn a_run_goes_on_where_it_stopped_and_never_changes() {
    let dir = tempfile::tempdir().unwrap();
    let folder = full_folder(dir.path(), 1);
    let set = dir.path().join("set.json");
    let list = pages(dir.path());
    let out = dir.path().join("out");
    let start =
        |settings, runs, sides| RunFolder::start(&out, &set, Some(&list), settings, runs, sides);
    let error = start(settings(), 1, both()).unwrap_err();
    assert!(error.contains("another command"));

    // A lost connection stops it early. Those three calls may have cost up to a dollar each.
    let broken = StandIn {
        fails: true,
        ..StandIn::default()
    };
    let one_by_one = |max_usd| Limits { jobs: 1, max_usd };
    let stopped = folder.ask(&broken, one_by_one(100.0)).unwrap();
    assert_eq!((stopped.done, stopped.wanted), (0, 200));
    assert_eq!(broken.asked.lock().unwrap().len(), 3);
    let none = StandIn::default();
    let stopped = folder.ask(&none, one_by_one(3.0)).unwrap();
    assert!(stopped.out_of_money.is_some() && none.asked.lock().unwrap().is_empty());

    // Then only what is missing is asked, also after a crash cut the log's last line off.
    let some = folder.ask(&StandIn::default(), one_by_one(4.095)).unwrap();
    assert!(some.out_of_money.is_some() && some.done == 10);
    let log = out.join("log.jsonl");
    let text = std::fs::read(&log).unwrap();
    std::fs::write(&log, &text[..text.len() - 30]).unwrap();
    let rest = StandIn::default();
    assert_eq!(folder.ask(&rest, LIMITS).unwrap().done, 200);
    assert_eq!(rest.asked.lock().unwrap().len(), 191);
    let report = score::report(&folder).unwrap();
    assert_eq!(
        (
            report.failed_calls,
            report.damaged_lines,
            report.unknown_costs
        ),
        (3, 1, 5)
    );
    assert_eq!(report.runs[0].unfinished.len(), 100);
    assert!(matches!(report.verdict, Verdict::NotJudged(_)));
    drop(folder);

    let other = Settings {
        model: "stand-in-2".to_owned(),
        ..settings()
    };
    for changed in [
        start(other, 1, both()),
        start(settings(), 2, both()),
        start(settings(), 1, Sides::With(lookup())),
        RunFolder::start(&out, &set, None, settings(), 1, both()),
    ] {
        assert!(changed.unwrap_err().contains("new folder"));
    }
    let whole = std::fs::read_to_string(&set).unwrap();
    std::fs::write(&set, whole.replace("ask 7?", "ask seven?")).unwrap();
    let changed = start(settings(), 1, both()).unwrap_err();
    assert!(changed.contains("new folder"));
    std::fs::write(&set, whole).unwrap();
    let text = std::fs::read_to_string(&list).unwrap();
    std::fs::write(&list, format!("{text}# more\n")).unwrap();
    let changed = start(settings(), 1, both()).unwrap_err();
    assert!(changed.contains("new folder"));
    std::fs::write(&list, &text).unwrap();

    // The rules this version has aren't the ones the run began with.
    let plan = std::fs::read_to_string(out.join("plan.json")).unwrap();
    let older = plan.replace(&digest(), &"0".repeat(64));
    assert_ne!(older, plan);
    std::fs::write(out.join("plan.json"), older).unwrap();
    let changed = start(settings(), 1, both()).unwrap_err();
    assert!(changed.contains("new folder"));
    assert!(RunFolder::open(&out).unwrap_err().contains("rules have"));
    // Also when that version's plan had other fields, as 2D's did.
    let mut older: Value = serde_json::from_str(&plan).unwrap();
    older["rules_sha256"] = json!("0".repeat(64));
    older["lookup"] = older["sides"].take();
    older.as_object_mut().unwrap().remove("sides");
    std::fs::write(out.join("plan.json"), older.to_string()).unwrap();
    for refused in [
        start(settings(), 1, both()).unwrap_err(),
        RunFolder::open(&out).unwrap_err(),
    ] {
        assert!(refused.contains("rules have changed"), "{refused}");
    }
    std::fs::write(out.join("plan.json"), plan).unwrap();

    // A log whose plan was taken away.
    std::fs::rename(out.join("plan.json"), dir.path().join("plan")).unwrap();
    let changed = start(settings(), 1, both()).unwrap_err();
    assert!(changed.contains("a log but no plan"));
    std::fs::rename(dir.path().join("plan"), out.join("plan.json")).unwrap();

    start(settings(), 1, both()).unwrap();
    std::fs::write(out.join("pages.txt"), format!("{text}# more\n")).unwrap();
    assert!(RunFolder::open(&out).unwrap_err().contains("has changed"));
    std::fs::write(out.join("pages.txt"), text).unwrap();
    RunFolder::open(&out).unwrap();
    std::fs::write(out.join("set.json"), full_set(true)).unwrap();
    assert!(RunFolder::open(&out).unwrap_err().contains("has changed"));
}

/// An answer in the wrong format is a failed call, not an answer.
#[test]
fn a_reply_in_the_wrong_format_is_a_failed_call() {
    struct Wrong;
    impl Model for Wrong {
        fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
            1.0
        }

        fn call(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> Result<Reply, Failed> {
            Ok(Reply {
                value: json!({"PRIVATE": 1}),
                cost_usd: Some(0.0),
                lookups: 1,
            })
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let folder = full_folder(dir.path(), 1);
    let asked = folder.ask(&Wrong, Limits { jobs: 1, ..LIMITS }).unwrap();
    assert_eq!(asked.done, 0);
    assert!(!asked.failure.unwrap().contains("PRIVATE"));
    let report = score::report(&folder).unwrap();
    assert_eq!((report.failed_calls, report.runs[0].used_lookup.n), (10, 0));
}

fn part(event: Value) -> Value {
    json!({"type": "stream_event", "event": event})
}

fn asks() -> Value {
    json!({"type": "system", "subtype": "status", "status": "requesting"})
}

/// The events of one reply that came to its end.
fn whole_reply() -> [Value; 4] {
    [
        asks(),
        part(json!({"type": "message_start"})),
        part(json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}})),
        part(json!({"type": "message_stop"})),
    ]
}

/// Claude Code's own output, cut to the fields that are read.
fn stream(change: impl Fn(&mut [Value; 3])) -> String {
    let mut events = [
        json!({"type": "system", "subtype": "init", "model": "stand-in-1", "apiKeySource": "none",
            "tools": ["StructuredOutput", "mcp__look__knowledge", "mcp__look__other"]}),
        json!({"type": "assistant", "message": {"model": "stand-in-1",
            "content": [{"type": "tool_use", "name": "mcp__look__knowledge"}]}}),
        json!({"type": "result", "subtype": "success", "is_error": false, "total_cost_usd": 0.25,
            "structured_output": {"a": 1}}),
    ];
    change(&mut events);
    let [start, reply, end] = events;
    let events = [&[start][..], &whole_reply(), &[reply, end]].concat();
    events.iter().map(|e| format!("{e}\n")).collect()
}

#[test]
fn a_reply_counts_only_from_the_right_model_and_tools() {
    let look = lookup();
    let with = |text: &str| read_stream(text, &settings(), Some(&look), 1.0);
    let good = with(&stream(|_| {})).unwrap();
    assert_eq!(
        (good.lookups, good.cost_usd, good.value),
        (1, Some(0.25), json!({"a": 1}))
    );

    // The side without the lookup must not have it.
    let error = read_stream(&stream(|_| {}), &settings(), None, 1.0).unwrap_err();
    assert!(error.message.contains("tools it shouldn't have"));
    type Change<'a> = &'a dyn Fn(&mut [Value; 3]);
    let bad: [(Change<'_>, &str); 9] = [
        (
            &|e| e[0]["apiKeySource"] = json!("ANTHROPIC_API_KEY"),
            "API key",
        ),
        (
            &|e| e[0]["tools"] = json!(["StructuredOutput"]),
            "didn't start",
        ),
        (
            &|e| e[0]["tools"][2] = json!("Bash"),
            "tools it shouldn't have",
        ),
        (&|e| e[0]["model"] = json!("other"), "another model"),
        (
            &|e| e[1]["message"]["model"] = json!("other"),
            "another model",
        ),
        (
            &|e| e[1]["error"] = json!("authentication_failed"),
            "authentication_failed",
        ),
        (&|e| e[2]["is_error"] = json!(true), "ended with an error"),
        (&|e| e[2]["structured_output"] = json!(null), "asked format"),
        (&|e| e[2] = json!({}), "before the end"),
    ];
    for (change, says) in bad {
        let error = with(&stream(change)).unwrap_err();
        assert!(error.message.contains(says), "{}", error.message);
    }
    assert!(with("").is_err());
}

/// Claude Code's cost leaves out some of a reply that broke off, so such a call counts in full, also
/// when it went on and ended well. The shapes are Claude Code 2.1.357's own, recorded against a local
/// stand-in for the API.
#[test]
fn a_cost_counts_only_when_it_is_all_of_it() {
    let cost = |events: &[Value], end: Value| {
        let start = json!({"type": "system", "subtype": "init", "model": "stand-in-1",
            "apiKeySource": "none", "tools": ["StructuredOutput"]});
        let mut last = json!({"type": "result", "subtype": "success", "is_error": false,
            "total_cost_usd": 0.5, "structured_output": {"a": 1}});
        for (key, value) in end.as_object().unwrap() {
            last[key] = value.clone();
        }
        let events = [&[start][..], events, &[last]].concat();
        let text: String = events.iter().map(|e| format!("{e}\n")).collect();
        match read_stream(&text, &settings(), None, 1.0) {
            Ok(reply) => reply.cost_usd,
            Err(failed) => failed.cost_usd,
        }
    };
    let fine = json!({});
    let error = json!({"is_error": true, "terminal_reason": "api_error", "total_cost_usd": 0});
    let mut turned_away = error.clone();
    turned_away["api_error_status"] = json!(529);
    let whole = whole_reply();
    let begins = part(json!({"type": "message_start"}));
    let stops = part(json!({"type": "message_stop"}));
    // What Claude Code writes when the service breaks a reply off.
    let no_reason = part(json!({"type": "message_delta", "delta": {"stop_reason": null}}));
    let connection = |code: &str| {
        json!({"type": "assistant", "error": "server_error", "api_error": "connection_failed",
            "api_error_params": {"connection": "network", "connection_code": code}})
    };

    // Every reply came to its end.
    assert_eq!(cost(&whole, fine.clone()), Some(0.5));
    assert_eq!(
        cost(&[&whole[..], &whole].concat(), fine.clone()),
        Some(0.5)
    );
    for (kind, known) in [
        ("error_max_budget_usd", Some(0.5)),
        ("error_max_structured_output_retries", Some(0.5)),
        ("error_during_execution", None),
    ] {
        assert_eq!(cost(&whole, json!({"subtype": kind})), known, "{kind}");
    }

    // An error isn't believed, whatever it says it cost, and neither is a reply for nothing.
    for (end, known) in [
        (json!({"is_error": true}), None),
        (json!({"is_error": null}), None),
        (json!({"terminal_reason": "api_error"}), None),
        (error.clone(), None),
        (turned_away.clone(), None),
        (json!({"total_cost_usd": 0}), None),
        (
            json!({"subtype": "error_max_budget_usd", "is_error": true}),
            Some(0.5),
        ),
        (
            json!({"subtype": "error_max_budget_usd", "is_error": true, "total_cost_usd": 0}),
            None,
        ),
        (
            json!({"subtype": "error_max_budget_usd", "terminal_reason": "api_error"}),
            None,
        ),
    ] {
        assert_eq!(cost(&whole, end.clone()), known, "{end}");
    }
    // A second result can say less than the first.
    let first = json!({"type": "result", "subtype": "success", "is_error": false,
        "total_cost_usd": 0.75});
    let twice = [&whole[..], &[first]].concat();
    assert_eq!(cost(&twice, fine.clone()), Some(0.75));
    assert_eq!(cost(&twice, json!({"total_cost_usd": 0})), Some(0.75));

    // One broke off. The call went on and ended well, or it didn't.
    let cut = [asks(), begins.clone(), stops.clone()];
    let cut_by_service = [asks(), begins.clone(), no_reason, stops];
    let never_stopped = [asks(), begins];
    for broken in [&cut[..], &cut_by_service, &never_stopped] {
        assert_eq!(cost(&[broken, &whole].concat(), fine.clone()), None);
        assert_eq!(cost(&[&whole[..], broken].concat(), fine.clone()), None);
        assert_eq!(cost(broken, error.clone()), None);
        assert_eq!(cost(broken, turned_away.clone()), None);
    }
    // A reply that never came, and another was asked for.
    assert_eq!(cost(&[&[asks()][..], &whole].concat(), fine.clone()), None);

    // Another was asked for, and the call ended before it came.
    assert_eq!(cost(&[&whole[..], &[asks()]].concat(), fine.clone()), None);

    // Turned away, or never sent: it cost what Claude Code says.
    assert_eq!(cost(&[asks()], turned_away.clone()), Some(0.0));
    for (status, known) in [
        (400, Some(0.0)),
        (401, Some(0.0)),
        (429, Some(0.0)),
        // The model may have been at work.
        (408, None),
        (500, None),
        (502, None),
        (503, None),
        (504, None),
    ] {
        let mut end = error.clone();
        end["api_error_status"] = json!(status);
        assert_eq!(cost(&[asks()], end), known, "{status}");
    }
    for code in ["ECONNREFUSED", "ENOTFOUND"] {
        assert_eq!(cost(&[asks(), connection(code)], error.clone()), Some(0.0));
    }
    let signed_out = json!({"type": "assistant", "error": "x", "api_error": "no_credential"});
    assert_eq!(cost(&[asks(), signed_out], error.clone()), Some(0.0));
    // It may have been under way, or an earlier reply's cost may be gone.
    assert_eq!(cost(&[asks(), connection("ECONNRESET")], error), None);
    assert_eq!(cost(&[&whole[..], &[asks()]].concat(), turned_away), None);
    // A Claude Code that doesn't show its replies.
    assert_eq!(cost(&[], fine), None);
}

/// What Claude Code 2.1.357 itself wrote, asking a local stand-in for the API, cut to the fields that
/// are read.
#[test]
fn recorded_calls_count_what_they_should() {
    for (name, known) in [
        ("whole-with-lookup", Some(0.012)),
        ("whole-without-lookup", Some(0.006)),
        ("past-the-limit", Some(0.006)),
        ("wrong-format", Some(0.03)),
        ("turned-away", Some(0.0)),
        ("broken-text", None),
        ("broken-lookup", None),
        ("broken-by-service", None),
        ("broken-and-over", None),
    ] {
        let file = format!("tests/recorded/{name}.jsonl");
        let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(file));
        let opus = Settings {
            model: "claude-opus-5-6".to_owned(),
            ..settings()
        };
        let cost = match read_stream(&text.unwrap(), &opus, None, 1.0) {
            Ok(reply) => reply.cost_usd,
            Err(failed) => failed.cost_usd,
        };
        assert_eq!(cost, known, "{name}");
    }
}

/// Calls whose cost isn't known stop the command after three, however many run at a time, and also
/// when their answers can be used. The rest wait for a call whose cost is known.
#[test]
fn calls_of_unknown_cost_stop_the_command_after_three() {
    /// Whether its answers can be used, or it crashes, and how many calls it had at once.
    struct Unsure {
        crashes: bool,
        now: AtomicUsize,
        most: AtomicUsize,
    }
    impl Model for Unsure {
        fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
            5.0
        }

        fn call(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> Result<Reply, Failed> {
            let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
            self.most.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(20));
            self.now.fetch_sub(1, Ordering::SeqCst);
            if self.crashes {
                panic!("on purpose");
            }
            Ok(Reply {
                value: json!({"status": "dont_know", "answer": "can't tell", "sources": []}),
                cost_usd: None,
                lookups: 0,
            })
        }
    }
    for crashes in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let folder = full_folder(dir.path(), 1);
        let unsure = Unsure {
            crashes,
            now: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
        };
        let limits = Limits {
            jobs: 16,
            max_usd: 100.0,
        };
        let stopped = folder.ask(&unsure, limits).unwrap();
        assert!(stopped.failure.is_some());
        assert_eq!(stopped.done, if crashes { 0 } else { 3 });
        let results = folder.results().unwrap();
        assert_eq!((results.unknown_costs, results.counted_usd()), (3, 15.0));
        assert_eq!(unsure.most.load(Ordering::SeqCst), 1);
    }
}

/// Once a cost is known, calls run at the same time, until the cost of one isn't known.
#[test]
fn calls_run_together_only_after_a_known_cost() {
    #[derive(Default)]
    struct Turns {
        started: AtomicUsize,
        /// How many had started when the first of the slow ones ended.
        seen: Mutex<Vec<usize>>,
    }
    impl Model for Turns {
        fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
            1.0
        }

        fn call(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> Result<Reply, Failed> {
            let n = self.started.fetch_add(1, Ordering::SeqCst);
            // The first is known. Of the next four, one ends early with an unknown cost.
            let all_there = || self.started.load(Ordering::SeqCst) >= 5;
            for _ in 0..200 {
                if n != 1 || all_there() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            if (2..=4).contains(&n) {
                std::thread::sleep(std::time::Duration::from_millis(300));
                self.seen
                    .lock()
                    .unwrap()
                    .push(self.started.load(Ordering::SeqCst));
            }
            Ok(Reply {
                value: json!({"status": "dont_know", "answer": "can't tell", "sources": []}),
                cost_usd: (n != 1).then_some(0.01),
                lookups: 0,
            })
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let folder = full_folder(dir.path(), 1);
    let turns = Turns::default();
    folder.ask(&turns, Limits { jobs: 4, ..LIMITS }).unwrap();
    assert_eq!(turns.seen.lock().unwrap()[0], 5);
}

/// A marker that marks well but costs too much hasn't passed its trial.
#[test]
fn a_marker_trial_that_overspent_isnt_passed() {
    struct Dear;
    impl Model for Dear {
        fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
            1.0
        }

        fn call(&self, _: &Settings, asked: &Request, _: Option<&Lookup>) -> Result<Reply, Failed> {
            let asked: Value = serde_json::from_str(&asked.prompt).unwrap();
            let marks = asked["claims"].as_array().unwrap().iter().map(|c| {
                let says = !c["claim"].as_str().unwrap().starts_with("This can be used");
                let quote = if says { &asked["answer"] } else { &json!("") };
                json!({"claim": c["number"], "says": says, "quote": quote})
            });
            Ok(Reply {
                value: json!({"marks": marks.collect::<Vec<_>>()}),
                cost_usd: Some(3.0),
                lookups: 0,
            })
        }
    }
    let set = CheckedSet::read(&practice("questions.json")).unwrap();
    let mut marked_well = 0;
    for one in marker::read_answers(&practice("known-answers.json"), &set).unwrap() {
        let mut purse = Purse::new(9.0, 0.0).unwrap();
        let trial = marker::try_out(&set, &[one], &settings(), &mut purse, &Dear);
        let text = trial.text();
        if text.contains("a call cost $3.00") && text.contains("1 of 1 as they should be") {
            marked_well += 1;
            assert!(!trial.all_as_they_should_be());
        }
    }
    assert!(marked_well > 0);
}

/// Once a call cost more than was set aside for it, no later command spends anything.
#[test]
fn a_run_that_overspent_stays_closed_until_a_person_opens_it() {
    // Costs three times what it should be able to, and is slow enough for four at a time.
    struct Dear(AtomicUsize);
    impl Model for Dear {
        fn most_usd(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> f64 {
            1.0
        }

        fn call(&self, _: &Settings, _: &Request, _: Option<&Lookup>) -> Result<Reply, Failed> {
            self.0.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(std::time::Duration::from_millis(50));
            Err(Failed {
                message: "no".to_owned(),
                cost_usd: Some(3.0),
            })
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let folder = full_folder(dir.path(), 1);
    let dear = Dear(AtomicUsize::new(0));
    let error = folder.ask(&dear, LIMITS).unwrap_err();
    assert!(
        error.contains("a call cost $3.00, more than") && error.contains("overspend-checked.txt"),
        "{error}"
    );
    let calls = dear.0.load(Ordering::Relaxed);
    // What the calls at the same time cost is saved too.
    let results = folder.results().unwrap();
    assert_eq!(results.cost_usd, 3.0 * calls as f64);
    assert_eq!((results.overspent, results.unknown_costs), (calls, 0));
    assert!(score::report(&folder).unwrap().text().contains("WARNING"));

    let good = StandIn::default();
    let checked = dir.path().join("out/overspend-checked.txt");
    for wrong in ["", "yes", "0"] {
        std::fs::write(&checked, wrong).unwrap();
        for error in [folder.ask(&good, LIMITS), folder.mark_all(&good, LIMITS)] {
            assert!(error.unwrap_err().contains("overspend-checked.txt"));
        }
    }
    assert!(good.asked.lock().unwrap().is_empty());
    // Only the number itself opens it.
    std::fs::write(&checked, "99").unwrap();
    let error = folder.ask(&good, LIMITS).unwrap_err();
    assert!(error.contains("is another one"), "{error}");
    // A person looked into these, and into no later one. PowerShell saves text like this.
    let utf16 = format!("\u{feff}{calls}\r\n");
    let utf16: Vec<u8> = utf16.encode_utf16().flat_map(u16::to_le_bytes).collect();
    std::fs::write(&checked, utf16).unwrap();
    folder.ask(&dear, Limits { jobs: 1, ..LIMITS }).unwrap_err();
    assert!(folder.ask(&good, LIMITS).is_err());
    std::fs::write(&checked, format!("{}\n", calls + 1)).unwrap();
    assert_eq!(folder.ask(&good, LIMITS).unwrap().done, 200);
}

/// A run is judged by one set of rules, so everything that decides a score is in the fingerprint.
#[test]
fn the_fingerprint_covers_every_file_that_decides_a_score() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    // These only pass things on, or try the marker outside a run.
    let left_out = ["lib.rs", "main.rs", "marker.rs"];
    let mut names: Vec<String> = std::fs::read_dir(&src)
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .filter(|name| !left_out.contains(&name.as_str()))
        .collect();
    names.sort();
    let files: Vec<_> = names
        .iter()
        .map(|name| std::fs::read_to_string(src.join(name)).unwrap())
        .collect();
    assert_eq!(names.len(), 6);
    assert_eq!(digest(), sha256_hex(json!(files).to_string().as_bytes()));
}

#[test]
fn the_lookup_is_one_server_with_named_tools() {
    let one = r#"{"mcpServers":{"look":{"command":"look"}}}"#;
    let two = r#"{"mcpServers":{"look":{},"more":{}}}"#;
    let new = |config: &str, tool: &str| {
        Lookup::new("look".to_owned(), config.to_owned(), vec![tool.to_owned()])
    };
    assert!(new(one, "mcp__look__knowledge").is_ok());
    assert!(new(two, "mcp__look__knowledge").is_err());
    assert!(new("{}", "mcp__look__knowledge").is_err());
    assert!(new(one, "mcp__more__knowledge").is_err());
    assert!(new(one, "mcp__look__knowledge,Bash").is_err());
    assert!(Lookup::new("look".to_owned(), one.to_owned(), vec![]).is_err());
}
