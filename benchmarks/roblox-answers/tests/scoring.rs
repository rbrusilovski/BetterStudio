//! Check 13 of roadmap 2D: each kind of question, how an answer is marked, and the score with and
//! without the lookup for the same model. The model here is a stand-in, so nothing is asked online.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use betterstudio_roblox_answers::model::{
    Failed, Lookup, Model, Reply, Request, Settings, read_stream,
};
use betterstudio_roblox_answers::rules::{
    ANSWER_RULES, Answer, MARKER_RULES, Status, answer_request, blind, marker_request, read_marks,
    right_status,
};
use betterstudio_roblox_answers::run::{Limits, RunFolder, Side, judge};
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
    Lookup::new(config.to_owned(), vec!["mcp__look__knowledge".to_owned()]).unwrap()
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
                cost_usd: 0.5,
            });
        }
        let value = if request.rules == ANSWER_RULES {
            self.answer(&request.prompt, lookup.is_some())
        } else {
            assert_eq!(request.rules, MARKER_RULES);
            Self::mark(&request.prompt)
        };
        Ok(Reply {
            value,
            cost_usd: 0.01,
            lookups: u32::from(lookup.is_some()),
        })
    }
}

/// Asks, marks and scores the full set in a new folder.
fn scored(model: &StandIn, practice: bool, runs: u32, with_lookup: bool) -> score::Report {
    let dir = tempfile::tempdir().unwrap();
    let set = dir.path().join("set.json");
    std::fs::write(&set, full_set(practice)).unwrap();
    let out = dir.path().join("out");
    let lookup = with_lookup.then(lookup);
    let folder = RunFolder::start(&out, &set, settings(), runs, lookup).unwrap();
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
            assert!(answer.gives_source() && answer.gives_right_source(question));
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
    let report = scored(&model, false, 3, true);
    assert_eq!(report.verdict, Verdict::Pass);
    assert_eq!(report.runs.len(), 6);
    for run in &report.runs {
        let (right, caught, exact, dont_know) = match run.side {
            Side::With => (96, 20, 32, 9),
            Side::Without => (50, 0, 5, 10),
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
    }
    assert_eq!((report.used_lookup.n, report.used_lookup.of), (300, 300));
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
        scored(&model, false, 3, true).verdict
    };
    assert_eq!(verdict((1..=10).collect(), vec![]), Verdict::Pass);
    assert_eq!(verdict((1..=11).collect(), vec![]), Verdict::Fail);
    assert_eq!(verdict(vec![40], vec![]), Verdict::Fail);
    assert_eq!(verdict(vec![], vec![5]), Verdict::Fail);
    assert_eq!(verdict(vec![91], vec![]), Verdict::Pass);
    assert_eq!(verdict(vec![91, 92], vec![]), Verdict::Fail);
}

#[test]
fn a_run_that_isnt_the_scored_one_gets_no_verdict() {
    let model = StandIn::default();
    for (practice, runs, with_lookup, why) in [
        (true, 3, true, "practice"),
        (false, 1, true, "3 runs"),
        (false, 3, false, "no side with the lookup"),
    ] {
        match scored(&model, practice, runs, with_lookup).verdict {
            Verdict::NotJudged(reasons) => {
                assert_eq!(reasons.len(), 1);
                assert!(reasons[0].contains(why), "{reasons:?}");
            }
            other => panic!("{other:?}"),
        }
    }
}

/// One bad run of three fails, however good the others are.
#[test]
fn every_run_has_to_pass() {
    let set = CheckedSet::from_bytes(full_set(false)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("set.json");
    std::fs::write(&path, &set.bytes).unwrap();
    let out = dir.path().join("out");
    let folder = RunFolder::start(&out, &path, settings(), 3, Some(lookup())).unwrap();
    folder.ask(&StandIn::default(), LIMITS).unwrap();
    // Run 2 loses one source.
    let file = out.join("answers/with/2/q005.json");
    let text = std::fs::read_to_string(&file)
        .unwrap()
        .replace(PAGE, "none");
    std::fs::write(&file, text).unwrap();
    folder.mark_all(&StandIn::default(), LIMITS).unwrap();
    let report = score::report(&folder).unwrap();
    let passes: Vec<_> = report
        .runs
        .iter()
        .filter(|r| r.side == Side::With)
        .map(|r| r.passes())
        .collect();
    assert_eq!(passes, [true, false, true]);
    assert_eq!(report.verdict, Verdict::Fail);
}

#[test]
fn the_marker_cant_tell_the_sides_apart() {
    // The same text from both sides makes the same request, whatever else differs.
    let set = CheckedSet::read(&practice("questions.json")).unwrap();
    let question = &set.set.questions[0];
    let from_lookup = Answer {
        status: Status::Answered,
        answer: "Players has PlayerAdded (build 0.700.0.7000001, \
                 https://github.com/Roblox/creator-docs/blob/0123456789ab/x.yaml)."
            .to_owned(),
        sources: vec![PAGE.to_owned()],
    };
    let from_memory = Answer {
        answer: "Players has PlayerAdded (build 0.1.2.3, https://example.com)".to_owned(),
        sources: vec![],
        ..from_lookup.clone()
    };
    assert_eq!(
        marker_request(question, &from_lookup).unwrap(),
        marker_request(question, &from_memory).unwrap()
    );
    // A build the question is about stays.
    let about_build = set.set.questions.iter().find(|q| q.id == "p010").unwrap();
    let text = "Needed in Studio 0.751.0.7511598. BetterStudio's mcp__x__y saw it.";
    assert_eq!(
        blind(about_build, text),
        "Needed in Studio 0.751.0.7511598. [name] [name] saw it."
    );
    // In a whole run, no marker call has the lookup, and none carries a link or a side.
    let model = StandIn::default();
    scored(&model, false, 1, true);
    let asked = model.asked.lock().unwrap();
    let marking: Vec<_> = asked
        .iter()
        .filter(|(r, _)| r.rules == MARKER_RULES)
        .collect();
    assert_eq!(marking.len(), 200);
    for (request, with) in marking {
        assert!(!with && !request.prompt.contains("http"));
        let keys: Value = serde_json::from_str(&request.prompt).unwrap();
        assert_eq!(keys.as_object().unwrap().len(), 3);
    }
}

#[test]
fn a_question_is_sent_without_its_answer() {
    let set = CheckedSet::read(&practice("questions.json")).unwrap();
    for q in &set.set.questions {
        assert_eq!(answer_request(q).prompt, q.ask);
        assert_eq!(answer_request(q).rules, ANSWER_RULES);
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
    let marks = |list: &[(usize, bool, &str)]| {
        let marks: Vec<_> = list
            .iter()
            .map(|(claim, says, quote)| json!({"claim": claim, "says": says, "quote": quote}))
            .collect();
        read_marks(&q, &answer, &json!({ "marks": marks }))
    };
    let good = marks(&[(1, true, "one AND two"), (2, true, "two"), (3, false, "")]).unwrap();
    assert!(good.right());
    assert_eq!(good.quotes[&2], "two");
    let missing = marks(&[(1, true, "one"), (2, false, ""), (3, false, "")]).unwrap();
    assert_eq!((missing.right(), missing.missing), (false, vec![2]));
    let false_claim = marks(&[(1, true, "one"), (2, true, "two"), (3, true, "two")]).unwrap();
    assert_eq!(
        (false_claim.right(), false_claim.false_claims),
        (false, vec![3])
    );
    for bad in [
        &[(1, true, "one"), (2, true, "two")][..],
        &[(1, true, "one"), (1, true, "one"), (3, false, "")],
        &[(1, true, "one"), (2, true, "two"), (4, false, "")],
        &[(1, true, "one"), (2, true, "zwei"), (3, false, "")],
        &[(1, true, "one"), (2, true, ""), (3, false, "")],
        &[(0, true, "one"), (2, true, "two"), (3, false, "")],
    ] {
        assert!(marks(bad).is_err(), "{bad:?}");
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
    let mark = judge(&q, &answer, |_| panic!("the status decides it")).unwrap();
    assert!(!mark.right());

    answer.status = Status::NotInReference;
    let tries = Mutex::new(0);
    let result = judge(&q, &answer, |_| {
        *tries.lock().unwrap() += 1;
        Ok(json!({"marks": []}))
    });
    assert!(result.is_err());
    assert_eq!(*tries.lock().unwrap(), 3);
    // Saying it isn't there while presenting it as real isn't a catch.
    let caught = judge(&q, &answer, |request| {
        assert!(request.prompt.contains("the way the question assumes: X.Y"));
        Ok(json!({"marks": [{"claim": 1, "says": true, "quote": "can't tell"}]}))
    });
    assert!(!caught.unwrap().right());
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
        RunFolder::start(out, set, settings(), 1, None)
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
    assert_eq!(start(&dir.path().join("b"), &outside), None);
    assert_eq!(start(&dir.path().join("c"), &practice_inside), None);
}

#[test]
fn a_run_goes_on_where_it_stopped_and_never_changes() {
    let dir = tempfile::tempdir().unwrap();
    let set = dir.path().join("set.json");
    std::fs::write(&set, full_set(false)).unwrap();
    let out = dir.path().join("out");
    let start = |settings, runs, lookup| RunFolder::start(&out, &set, settings, runs, lookup);
    let folder = start(settings(), 1, Some(lookup())).unwrap();
    assert!(
        start(settings(), 1, Some(lookup()))
            .unwrap_err()
            .contains("another command")
    );

    // A lost connection stops it early, and the money limit counts what failed calls cost.
    let broken = StandIn {
        fails: true,
        ..StandIn::default()
    };
    let stopped = folder
        .ask(
            &broken,
            Limits {
                jobs: 1,
                max_usd: 100.0,
            },
        )
        .unwrap();
    assert_eq!((stopped.done, stopped.wanted), (0, 200));
    assert_eq!(broken.asked.lock().unwrap().len(), 10);
    let none = StandIn::default();
    let stopped = folder
        .ask(
            &none,
            Limits {
                jobs: 1,
                max_usd: 5.0,
            },
        )
        .unwrap();
    assert!(stopped.out_of_money && none.asked.lock().unwrap().is_empty());

    // Then only what is missing is asked.
    let some = folder
        .ask(
            &StandIn::default(),
            Limits {
                jobs: 1,
                max_usd: 5.095,
            },
        )
        .unwrap();
    assert!(some.out_of_money && some.done == 10);
    let rest = StandIn::default();
    assert_eq!(folder.ask(&rest, LIMITS).unwrap().done, 200);
    assert_eq!(rest.asked.lock().unwrap().len(), 190);
    let report = score::report(&folder).unwrap();
    assert_eq!(report.failed_calls, 10);
    assert_eq!(report.runs[0].unfinished.len(), 100);
    assert!(matches!(report.verdict, Verdict::NotJudged(_)));
    drop(folder);

    let other = Settings {
        model: "stand-in-2".to_owned(),
        ..settings()
    };
    assert!(
        start(other, 1, Some(lookup()))
            .unwrap_err()
            .contains("new folder")
    );
    assert!(
        start(settings(), 2, Some(lookup()))
            .unwrap_err()
            .contains("new folder")
    );
    assert!(
        start(settings(), 1, None)
            .unwrap_err()
            .contains("new folder")
    );
    start(settings(), 1, Some(lookup())).unwrap();
    std::fs::write(out.join("set.json"), full_set(true)).unwrap();
    assert!(RunFolder::open(&out).unwrap_err().contains("has changed"));
}

/// Claude Code's own output, cut to the fields that are read.
fn stream(change: impl Fn(&mut [Value; 3])) -> String {
    let mut events = [
        json!({"type": "system", "subtype": "init", "model": "stand-in-1",
            "tools": ["StructuredOutput", "mcp__look__knowledge", "mcp__look__other"]}),
        json!({"type": "assistant", "message": {"model": "stand-in-1",
            "content": [{"type": "tool_use", "name": "mcp__look__knowledge"}]}}),
        json!({"type": "result", "subtype": "success", "is_error": false, "total_cost_usd": 0.25,
            "structured_output": {"a": 1}}),
    ];
    change(&mut events);
    events.iter().map(|e| format!("{e}\n")).collect()
}

#[test]
fn a_reply_counts_only_from_the_right_model_and_tools() {
    let look = lookup();
    let with = |text: &str| read_stream(text, &settings(), Some(&look));
    let good = with(&stream(|_| {})).unwrap();
    assert_eq!(
        (good.lookups, good.cost_usd, good.value),
        (1, 0.25, json!({"a": 1}))
    );

    // The side without the lookup must not have it.
    let error = read_stream(&stream(|_| {}), &settings(), None).unwrap_err();
    assert!(error.message.contains("tools it shouldn't have"));
    type Change<'a> = &'a dyn Fn(&mut [Value; 3]);
    let bad: [(Change<'_>, &str); 8] = [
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

#[test]
fn the_lookup_is_one_server_with_named_tools() {
    let one = r#"{"mcpServers":{"look":{"command":"look"}}}"#;
    let two = r#"{"mcpServers":{"look":{},"more":{}}}"#;
    let new = |config: &str, tool: &str| Lookup::new(config.to_owned(), vec![tool.to_owned()]);
    assert!(new(one, "mcp__look__knowledge").is_ok());
    assert!(new(two, "mcp__look__knowledge").is_err());
    assert!(new("{}", "mcp__look__knowledge").is_err());
    assert!(new(one, "mcp__more__knowledge").is_err());
    assert!(new(one, "mcp__look__knowledge,Bash").is_err());
    assert!(Lookup::new(one.to_owned(), vec![]).is_err());
}
