//! Search by meaning on made-up sources with a made-up model (roadmap 2H). In that model all words
//! of a group mean the same, and no other word means anything.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use betterstudio_knowledge::download::Download;
use betterstudio_knowledge::error::{Error, ErrorKind, Result};
use betterstudio_knowledge::fetch::{self, remove_engine_data};
use betterstudio_knowledge::lookup::{MOST_TOKENS, Reader, Status};
use betterstudio_knowledge::meaning::{self, Model, ModelFile, Standing};
use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::search::{Findings, Fits, Question, SearchAnswer};
use betterstudio_knowledge::testing::World;
use betterstudio_protocol::digest::sha256_hex;
use betterstudio_skill_package::tokens;
use betterstudio_text_meaning::testing::groups;
use serde_json::{Value, json};
use tempfile::TempDir;

const GROUPS: &[&[&str]] = &[
    &["creak", "creaks", "creaking", "squeak", "squeaks", "noisy"],
    &["lubricate", "lubricant", "oil", "grease"],
    &["gust", "wind", "breeze"],
];

/// Shares no word with a question about creaking that wants grease.
const OILING: &str = "A dry spindle squeaks. Oil it.";
const ASKED: &str = "creaking grease";

struct Setup {
    dir: TempDir,
    world: World,
    model: Model,
    findings: Findings,
    /// Goes by words alone.
    by_words: Reader,
    reader: Reader,
}

impl Setup {
    /// The made-up sources with these pages beside them, and the model not fetched.
    fn new(pages: &[(&str, &str, &str)]) -> Self {
        let mut world = World::new();
        for (repo, path, text) in pages {
            world.put(repo, path, text);
        }
        world.publish();
        let (weights, tokenizer) = groups(GROUPS);
        let mut file = |name: &str, bytes: Vec<u8>| {
            let url = format!("https://example.com/{name}");
            let sha256 = sha256_hex(&bytes);
            world.answers.insert(url.clone(), bytes);
            ModelFile { url, sha256 }
        };
        let model = Model {
            weights: file("weights", weights),
            tokenizer: file("tokenizer", tokenizer),
        };
        let setup = Self {
            dir: tempfile::tempdir().unwrap(),
            world,
            by_words: Reader::default(),
            reader: Reader::with_model(model.clone()),
            model,
            findings: Findings::parse(r#"{"findings": [], "disagreements": []}"#).unwrap(),
        };
        setup.world.fetch(&setup.place()).unwrap();
        setup
    }

    fn with(mut self, findings: &Value) -> Self {
        self.findings = Findings::parse(&findings.to_string()).unwrap();
        self
    }

    /// Fetches the model and has it read the snapshot.
    fn on(self) -> Self {
        self.fetch_model(&self.world).unwrap();
        assert!(self.prepare().unwrap());
        assert_eq!(self.standing(), Standing::Ready);
        self
    }

    fn place(&self) -> Place {
        Place::at(self.dir.path().join("knowledge")).unwrap()
    }

    fn file(&self, name: &str) -> PathBuf {
        meaning::folder(&self.place()).join(name)
    }

    fn fetch_model(&self, download: &dyn Download) -> Result<bool> {
        fetch::fetch_model(&self.place(), &self.model, download, &mut |_| {})
    }

    fn prepare(&self) -> Result<bool> {
        meaning::prepare(&self.place(), &self.model, &self.findings, &mut |_| {})
    }

    fn standing(&self) -> Standing {
        let snapshot = self.place().open().unwrap();
        meaning::standing(&self.place(), &self.model, &snapshot, &self.findings).unwrap()
    }

    fn ask_with(&self, reader: &Reader, question: &str, from: Option<u32>) -> SearchAnswer {
        let question = Question {
            question: question.into(),
            from,
        };
        let answer = reader.search_with(&self.place(), &question, &self.findings);
        answer.unwrap()
    }

    fn ask(&self, question: &str) -> SearchAnswer {
        self.ask_with(&self.reader, question, None)
    }

    fn ask_by_words(&self, question: &str) -> SearchAnswer {
        self.ask_with(&self.by_words, question, None)
    }

    /// Checks that a search goes by words alone, and still answers.
    fn assert_only_words(&self) {
        assert_eq!(self.ask(ASKED).status, Fits::NothingFound);
        let whirring = "How do widgets whir?";
        assert_eq!(self.ask(whirring), self.ask_by_words(whirring));
        assert!(!self.ask(whirring).passages.is_empty());
    }
}

fn page(title: &str, text: &str) -> String {
    format!("---\ntitle: {title}\n---\n\n{text}\n")
}

fn oiling() -> Setup {
    Setup::new(&[(
        "docs",
        "content/en-us/oiling.md",
        &page("Widget care", OILING),
    )])
}

fn titles(answer: &SearchAnswer) -> Vec<&str> {
    let passages = answer.passages.iter();
    passages.map(|passage| passage.title.as_str()).collect()
}

fn is_marked(answer: &SearchAnswer, title: &str) -> bool {
    let mut passages = answer.passages.iter();
    let passage = passages.find(|passage| passage.title == title).unwrap();
    let careful = passage.careful.join(" ");
    careful.contains("not by the question's words")
}

#[test]
fn a_page_that_says_it_in_other_words_is_found_and_marked() {
    let setup = oiling().on();
    assert_eq!(setup.ask_by_words(ASKED).status, Fits::NothingFound);
    let answer = setup.ask(ASKED);
    assert_eq!(answer.status, Fits::Weak, "{answer:?}");
    assert_eq!(titles(&answer)[0], "Widget care");
    assert!(is_marked(&answer, "Widget care"));
    assert_eq!(answer.passages[0].lacks, ["creaking", "grease"]);
    assert!(answer.passages[0].read_on.is_some());
    assert!(answer.says.starts_with("Nothing shares enough words"));
    assert_eq!(answer.sources[0].file, answer.passages[0].source);
}

#[test]
fn what_is_not_alike_enough_adds_nothing() {
    let setup = oiling().on();
    // The model knows none of these words, or only one that no page is about.
    for question in ["zeppelin mooring mast", "gust zeppelin mast"] {
        let answer = setup.ask(question);
        assert_eq!(answer, setup.ask_by_words(question));
        assert_eq!(answer.status, Fits::NothingFound);
    }
}

#[test]
fn the_first_two_by_words_stay_and_one_page_takes_one_place() {
    let vane = |n: usize| {
        page(
            &format!("Vane {n}"),
            &format!("Vane {n} points near a tall mast."),
        )
    };
    let crane = |n: usize| page(&format!("Crane {n}"), &format!("Crane {n} lifts crates."));
    let vanes = (0..8).map(|n| ("docs", format!("content/en-us/vane{n}.md"), vane(n)));
    let cranes = (0..30).map(|n| ("docs", format!("content/en-us/crane{n}.md"), crane(n)));
    let mut pages: Vec<(&str, String, String)> = vanes.chain(cranes).collect();
    let twice = "## One\n\nA breeze, a gust.\n\n## Two\n\nA gust, a breeze.";
    pages.push(("docs", "content/en-us/air.md".into(), page("Air", twice)));
    let pages: Vec<(&str, &str, &str)> = pages
        .iter()
        .map(|(repo, path, text)| (*repo, path.as_str(), text.as_str()))
        .collect();
    let setup = Setup::new(&pages).on();
    let question = "vane points near a tall mast in wind";
    let (words, both) = (setup.ask_by_words(question), setup.ask(question));
    assert_eq!(words.status, both.status);
    assert_eq!(titles(&words)[..2], titles(&both)[..2]);
    let of_air = titles(&both)
        .iter()
        .filter(|title| title.starts_with("Air"))
        .count();
    assert_eq!(of_air, 1, "{:?}", titles(&both));
    assert_eq!(both.passages.len(), 5);
    // Every passage that the words found is still there, once.
    let rest = setup.ask_with(&setup.reader, question, both.more);
    let mut all = [titles(&both), titles(&rest)].concat();
    all.sort_unstable();
    let mut expected: Vec<String> = (0..8).map(|n| format!("Vane {n}")).collect();
    expected.insert(0, all[0].to_string());
    assert_eq!(all, expected);
    assert_eq!(rest.status, Fits::Found);
}

/// The oiling page in a listed disagreement.
fn with_disagreement() -> Value {
    json!({
        "findings": [{
            "id": "spindle-oil",
            "about": "How often a widget's spindle needs care",
            "says": "A spindle that was never cared for whirred for a week.",
            "applies_to": "widgets, while editing",
            "studio_build": "0.1.2.2",
            "system": "Windows",
            "date": "2026-01-01",
            "evidence": "docs/made-up.md"
        }],
        "disagreements": [{
            "about": "Whether a spindle needs care",
            "positions": [
                { "finding": "spindle-oil" },
                {
                    "page": "docs:content/en-us/oiling.md",
                    "heading": "",
                    "sha256": sha256_hex(OILING.as_bytes()),
                    "says": "It needs it.",
                    "applies_to": "widgets in a running game"
                }
            ]
        }]
    })
}

#[test]
fn a_listed_disagreement_of_an_alike_page_is_shown_but_never_makes_it_found() {
    let setup = oiling().with(&with_disagreement()).on();
    assert_eq!(setup.ask_by_words(ASKED).status, Fits::NothingFound);
    let answer = setup.ask(ASKED);
    assert_eq!(answer.disagreements.len(), 1);
    assert_eq!(answer.status, Fits::Weak);
}

#[test]
fn alike_passages_never_make_an_answer_found() {
    let findings = with_disagreement();
    let setup = oiling().with(&findings).on();
    let weak = "squeaks zeppelin";
    for question in [
        ASKED,
        weak,
        "How do widgets whir?",
        "Is a spindle cared for?",
        "spindel",
        "the noisy one",
        "Widget.Speed creaking",
        "oil",
    ] {
        let mut from = None;
        let words = setup.ask_by_words(question);
        loop {
            let both = setup.ask_with(&setup.reader, question, from);
            if both.status == Fits::Found {
                assert_eq!(words.status, Fits::Found, "{question}");
            }
            if from.is_none() {
                let same = words.status == both.status;
                let more = (words.status, both.status) == (Fits::NothingFound, Fits::Weak);
                assert!(same || more, "{question}: {words:?} {both:?}");
                assert_eq!(words.our_findings, both.our_findings, "{question}");
                assert_eq!(words.names, both.names, "{question}");
                let kept = |of| both.disagreements.contains(of);
                assert!(words.disagreements.iter().all(kept), "{question}");
            }
            from = both.more;
            if from.is_none() {
                break;
            }
        }
    }
}

/// Pages about wind that share no other word with a question.
fn windy() -> Vec<(&'static str, String, String)> {
    let page = |n: usize| {
        let text = format!("Gust number {n}, a breeze and wind.");
        let path = format!("content/en-us/air{n}.md");
        ("docs", path, page(&format!("Air {n}"), &text))
    };
    (0..4).map(page).collect()
}

/// The made-up sources with these pages beside them.
fn with_pages(pages: &[(&str, String, String)]) -> Setup {
    let pages: Vec<(&str, &str, &str)> = pages
        .iter()
        .map(|(repo, path, text)| (*repo, path.as_str(), text.as_str()))
        .collect();
    Setup::new(&pages)
}

#[test]
fn what_comes_after_the_words_own_passages_is_never_found() {
    let setup = with_pages(&windy()).on();
    let question = "Widget:Polish wind";
    let first = setup.ask(question);
    assert_eq!(first.status, Fits::Found);
    assert_eq!(
        (titles(&first)[0], first.passages.len()),
        ("Widget:Polish", 5)
    );
    for from in 1..5 {
        let rest = setup.ask_with(&setup.reader, question, Some(from));
        assert_eq!(rest.status, Fits::Weak, "{from}: {:?}", titles(&rest));
        assert!(!rest.passages.is_empty());
    }
    let after = setup.ask_with(&setup.reader, question, Some(5));
    assert_eq!(after.status, Fits::NothingFound);
}

/// Here only our finding makes the first answer `found`.
#[test]
fn passages_that_fit_weakly_still_do_when_read_on() {
    let mut pages = windy();
    for n in 0..2 {
        let text = format!("A spindle that was never cared for is in note {n}.");
        let path = format!("content/en-us/notes{n}.md");
        pages.push(("docs", path, page(&format!("Notes {n}"), &text)));
    }
    let findings = json!({ "findings": with_disagreement()["findings"], "disagreements": [] });
    let setup = with_pages(&pages).with(&findings).on();
    let question = "a spindle never cared for in the wind";
    let (words, both) = (setup.ask_by_words(question), setup.ask(question));
    assert_eq!((words.status, both.status), (Fits::Found, Fits::Found));
    assert_eq!(both.our_findings.len(), 1);
    let by_words = |from| setup.ask_with(&setup.by_words, question, Some(from));
    let rest = setup.ask_with(&setup.reader, question, Some(1));
    assert_eq!(by_words(1).status, Fits::Weak);
    assert!(
        rest.passages
            .iter()
            .any(|passage| !is_marked(&rest, &passage.title))
    );
    assert_eq!(rest.status, Fits::Weak);
}

#[test]
fn a_disagreement_that_the_words_bring_up_stays_when_its_page_loses_its_place() {
    let text = "A dry spindle wears.";
    let mut pages = windy();
    pages.push(("docs", "content/en-us/oiling.md".into(), page("Care", text)));
    for n in 0..4 {
        let path = format!("content/en-us/dry{n}.md");
        let text = format!("Number {n}: a dry spindle wears. Dry spindle wears.");
        pages.push(("docs", path, page(&format!("Dry spindle wears {n}"), &text)));
    }
    let mut findings = with_disagreement();
    findings["disagreements"][0]["positions"][1]["sha256"] = json!(sha256_hex(text.as_bytes()));
    let setup = with_pages(&pages).with(&findings).on();
    let question = "dry spindle wears in the wind";
    let (words, both) = (setup.ask_by_words(question), setup.ask(question));
    assert!(titles(&words).contains(&"Care"));
    assert!(!titles(&both).contains(&"Care"));
    assert_eq!(words.disagreements.len(), 1);
    assert_eq!(both.disagreements, words.disagreements);
}

#[test]
fn nothing_stands_beside_a_name_that_is_not_there() {
    let setup = oiling().on();
    for question in [
        "Does Widget:Creak() need grease for creaking?",
        "Does Creaker.Grease stop the creaking?",
        "Widget.Assemble creaking grease Widget.Squeal",
    ] {
        let answer = setup.ask(question);
        assert_eq!(answer, setup.ask_by_words(question), "{question}");
    }
    // Beside one that is there it may, after its entry.
    let answer = setup.ask("Does Widget:Polish() need grease for creaking?");
    assert_eq!(answer.passages[0].look_up.as_deref(), Some("Widget:Polish"));
    assert!(is_marked(&answer, "Widget care"));
}

#[test]
fn nothing_stands_beside_a_real_name_that_the_words_find_nothing_about() {
    let text = "name: Span\ntype: datatype\nmath_operations:\n  - operation: '*'\n    name: '*'\n    \
                type_a: Span\n    type_b: Span\n    return_type: Span\n";
    let span = "content/en-us/reference/engine/datatypes/Span.yaml".to_string();
    let guide = page("Widget care", OILING);
    let setup = with_pages(&[
        ("docs", span, text.into()),
        ("docs", "content/en-us/oiling.md".into(), guide),
    ])
    .on();
    // An operator is in the reference, and no passage is about it.
    let question = "creaking grease `*`";
    let answer = setup.ask(question);
    assert_eq!(answer.names[0].status, Status::Found);
    assert_eq!(answer.status, Fits::NothingFound);
    assert_eq!(answer, setup.ask_by_words(question));
    // Without the name there is something alike.
    assert!(is_marked(&setup.ask(ASKED), "Widget care"));
}

#[test]
fn without_the_model_or_with_a_damaged_one_the_words_answer() {
    let setup = oiling();
    assert_eq!(setup.standing(), Standing::NoModel);
    assert!(!meaning::has_model(&setup.place()));
    setup.assert_only_words();
    let setup = setup.on();
    assert_eq!(setup.ask(ASKED).status, Fits::Weak);
    for (name, standing) in [
        ("model_quantized.onnx", Standing::ModelDamaged),
        ("tokenizer.json", Standing::ModelDamaged),
        ("prepared", Standing::PreparedDamaged),
    ] {
        let good = fs::read(setup.file(name)).unwrap();
        let mut changed = good.clone();
        *changed.last_mut().unwrap() ^= 1;
        let long = [&good[..], b"0"].concat();
        for bad in [&changed[..], &good[..good.len() / 2], &long, b""] {
            fs::write(setup.file(name), bad).unwrap();
            assert_eq!(setup.standing(), standing, "{name}");
            // Also for a reader that already used it, as the daemon's.
            setup.assert_only_words();
        }
        fs::write(setup.file(name), &good).unwrap();
        assert_eq!(setup.standing(), Standing::Ready);
        assert_eq!(setup.ask(ASKED).status, Fits::Weak);
    }
    // Fetching and preparing again mends it.
    fs::write(setup.file("tokenizer.json"), "{}").unwrap();
    fs::write(setup.file("prepared"), "").unwrap();
    assert!(setup.fetch_model(&setup.world).unwrap());
    assert!(setup.prepare().unwrap());
    assert_eq!(setup.ask(ASKED).status, Fits::Weak);
    fs::remove_dir_all(setup.file("")).unwrap();
    setup.assert_only_words();
}

#[test]
fn the_model_is_fetched_once_and_only_kept_when_it_is_the_right_one() {
    let mut setup = oiling();
    let asked = || std::mem::take(&mut *setup.world.asked.lock().unwrap());
    asked();
    assert!(setup.fetch_model(&setup.world).unwrap());
    let urls = [&setup.model.weights.url, &setup.model.tokenizer.url];
    assert_eq!(asked().iter().collect::<Vec<_>>(), urls);
    assert!(!setup.fetch_model(&setup.world).unwrap());
    assert!(asked().is_empty());

    let good = fs::read(setup.file("model_quantized.onnx")).unwrap();
    fs::remove_file(setup.file("model_quantized.onnx")).unwrap();
    let url = setup.model.weights.url.clone();
    setup.world.answers.insert(url, b"another".to_vec());
    let err = setup.fetch_model(&setup.world).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Download);
    assert!(err.message.contains("isn't the file"), "{err}");
    assert!(!setup.file("model_quantized.onnx").exists());
    assert!(!setup.file("unfinished").exists());
    setup.world.offline = true;
    let err = setup.fetch_model(&setup.world).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Download);
    let err = setup.prepare().unwrap_err();
    assert_eq!(err.kind, ErrorKind::Damaged);
    setup.assert_only_words();
    fs::write(setup.file("model_quantized.onnx"), good).unwrap();
    assert!(setup.prepare().unwrap());
}

#[test]
fn asking_never_uses_the_internet() {
    let setup = oiling().on();
    setup.world.asked.lock().unwrap().clear();
    setup.ask(ASKED);
    assert!(setup.world.asked.lock().unwrap().is_empty());
}

#[test]
fn what_was_prepared_is_for_one_copy_one_model_and_one_list_of_findings() {
    let mut setup = oiling().on();
    assert!(!setup.prepare().unwrap(), "it was there already");
    let before = fs::read(setup.file("prepared")).unwrap();

    // Another copy, with one page that reads another way.
    let changed = page("Widget care", &format!("{OILING} Or else."));
    setup.world.put("docs", "content/en-us/oiling.md", &changed);
    setup.world.publish();
    setup.world.fetch(&setup.place()).unwrap();
    assert_eq!(setup.standing(), Standing::NotPrepared);
    setup.assert_only_words();
    assert!(setup.prepare().unwrap());
    assert_eq!(setup.ask(ASKED).status, Fits::Weak);
    let after = fs::read(setup.file("prepared")).unwrap();
    // What is for the other copy, in its place.
    fs::write(setup.file("prepared"), &before).unwrap();
    assert_eq!(setup.standing(), Standing::NotPrepared);
    setup.assert_only_words();
    fs::write(setup.file("prepared"), &after).unwrap();
    assert_eq!(setup.ask(ASKED).status, Fits::Weak);

    // Another list of findings, as another BetterStudio can have.
    let empty = std::mem::replace(
        &mut setup.findings,
        Findings::parse(&with_disagreement().to_string()).unwrap(),
    );
    (setup.reader, setup.by_words) = (Reader::with_model(setup.model.clone()), Reader::default());
    assert_eq!(setup.standing(), Standing::NotPrepared);
    setup.assert_only_words();
    setup.findings = empty;

    // Another model.
    let (weights, tokenizer) = groups(&GROUPS[..1]);
    setup.model.weights.sha256 = sha256_hex(&weights);
    setup.model.tokenizer.sha256 = sha256_hex(&tokenizer);
    fs::write(setup.file("model_quantized.onnx"), weights).unwrap();
    fs::write(setup.file("tokenizer.json"), tokenizer).unwrap();
    (setup.reader, setup.by_words) = (Reader::with_model(setup.model.clone()), Reader::default());
    assert_eq!(setup.standing(), Standing::NotPrepared);
    setup.assert_only_words();
    assert!(setup.prepare().unwrap());
    assert_eq!(setup.standing(), Standing::Ready);
}

#[test]
fn a_copy_without_the_engine_data_is_prepared_again_and_gives_the_same_numbers() {
    let setup = oiling().on();
    let numbers = |setup: &Setup| {
        let file = fs::read(setup.file("prepared")).unwrap();
        let first = file.iter().position(|byte| *byte == b'\n').unwrap();
        file[first + 1..].to_vec()
    };
    let before = numbers(&setup);
    remove_engine_data(&setup.place()).unwrap();
    assert_eq!(setup.standing(), Standing::NotPrepared);
    setup.assert_only_words();
    assert!(setup.prepare().unwrap());
    assert_eq!(setup.ask(ASKED).status, Fits::Weak);
    // So nothing of that data was in them.
    assert_eq!(numbers(&setup), before);
}

/// Looks at the folder in the middle of a download.
struct Meanwhile<'a> {
    setup: &'a Setup,
    looked: Mutex<bool>,
}

impl Download for Meanwhile<'_> {
    fn get(&self, _: &str, to: &std::path::Path) -> Result<()> {
        // Half of it, and then the computer is switched off.
        fs::write(to, "half").unwrap();
        let setup = self.setup;
        for busy in [setup.fetch_model(&setup.world), setup.prepare()] {
            assert_eq!(busy.unwrap_err().kind, ErrorKind::Busy);
        }
        setup.assert_only_words();
        *self.looked.lock().unwrap() = true;
        Err(Error::new(ErrorKind::Download, "it was cut off"))
    }
}

#[test]
fn only_one_prepares_at_a_time_and_the_words_answer_meanwhile() {
    let setup = oiling();
    let meanwhile = Meanwhile {
        setup: &setup,
        looked: Mutex::new(false),
    };
    setup.fetch_model(&meanwhile).unwrap_err();
    assert!(*meanwhile.looked.lock().unwrap());
    // What a program that was killed leaves is in nobody's way.
    fs::write(setup.file("unfinished"), "half").unwrap();
    let setup = setup.on();
    assert!(!setup.file("unfinished").exists());
}

#[test]
fn a_search_goes_on_while_it_is_prepared_again() {
    let mut setup = oiling().on();
    setup
        .world
        .put("docs", "content/en-us/new.md", &page("New", "A new page."));
    setup.world.publish();
    setup.world.fetch(&setup.place()).unwrap();
    let (place, model, findings) = (setup.place(), setup.model.clone(), &setup.findings);
    std::thread::scope(|scope| {
        let prepared =
            scope.spawn(move || meaning::prepare(&place, &model, findings, &mut |_| {}).unwrap());
        while !prepared.is_finished() {
            let answer = setup.ask(ASKED);
            assert!(answer.status != Fits::Found);
        }
        assert!(prepared.join().unwrap());
    });
    assert_eq!(setup.ask(ASKED).status, Fits::Weak);
}

/// Where a file can't be written, whatever the reason, such as a full disk.
#[test]
fn what_cannot_be_saved_is_said_and_leaves_nothing() {
    let setup = oiling();
    setup.fetch_model(&setup.world).unwrap();
    // A folder in the place of the file that is written first.
    fs::create_dir(setup.file("unfinished")).unwrap();
    let err = setup.prepare().unwrap_err();
    assert_eq!(err.kind, ErrorKind::Io);
    assert_eq!(setup.standing(), Standing::NotPrepared);
    setup.assert_only_words();
    fs::remove_dir(setup.file("unfinished")).unwrap();
    assert!(setup.prepare().unwrap());
}

#[test]
fn a_folder_with_something_else_in_it_or_in_a_project_is_left_alone() {
    let setup = oiling();
    fs::create_dir(setup.file("")).unwrap();
    fs::write(setup.file("thesis.txt"), "mine").unwrap();
    let err = setup.fetch_model(&setup.world).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Place);
    assert_eq!(fs::read_dir(setup.file("")).unwrap().count(), 1);
    fs::remove_file(setup.file("thesis.txt")).unwrap();
    fs::create_dir(setup.file(".git")).unwrap();
    let err = setup.fetch_model(&setup.world).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Place);
    assert!(err.message.contains("repository"), "{err}");
}

/// Somebody else could have made the folder, where others can write in the place it is in.
#[cfg(unix)]
#[test]
fn a_folder_that_is_a_link_or_that_others_can_write_in_is_never_used() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let setup = oiling().on();
    let (folder, theirs) = (setup.file(""), setup.dir.path().join("theirs"));
    let refused = || {
        assert_eq!(setup.standing(), Standing::NoModel);
        setup.assert_only_words();
        for err in [setup.fetch_model(&setup.world), setup.prepare()] {
            let err = err.unwrap_err();
            assert_eq!(err.kind, ErrorKind::Place);
            assert!(err.message.contains("somebody else"), "{err}");
        }
    };
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o777)).unwrap();
    refused();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(setup.standing(), Standing::Ready);
    // `file` ends in a slash, which would follow the link.
    let link = meaning::folder(&setup.place());
    fs::rename(&link, &theirs).unwrap();
    symlink(&theirs, &link).unwrap();
    refused();
    fs::remove_file(&link).unwrap();
    fs::remove_dir_all(&theirs).unwrap();
    fs::create_dir(&theirs).unwrap();
    symlink(&theirs, &link).unwrap();
    refused();
    assert_eq!(fs::read_dir(&theirs).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn nothing_is_written_through_a_link_or_waited_for() {
    let setup = oiling().on();
    let victim = setup.dir.path().join("mine.txt");
    fs::write(&victim, "mine").unwrap();
    let names = [
        "unfinished",
        "prepared",
        "model_quantized.onnx",
        "tokenizer.json",
        ".gitignore",
        "prepare.lock",
        "BetterStudio search by meaning.txt",
    ];
    for name in names {
        let _ = fs::remove_file(setup.file(name));
        std::os::unix::fs::symlink(&victim, setup.file(name)).unwrap();
        setup.ask(ASKED);
        let done = setup.fetch_model(&setup.world).and(setup.prepare());
        assert_eq!(fs::read_to_string(&victim).unwrap(), "mine", "{name}");
        if done.is_err() {
            fs::remove_file(setup.file(name)).unwrap();
            fs::write(setup.file("BetterStudio search by meaning.txt"), "").unwrap();
            setup.fetch_model(&setup.world).unwrap();
            setup.prepare().unwrap();
        }
        assert_eq!(setup.standing(), Standing::Ready, "{name}");
        assert_eq!(fs::read_to_string(&victim).unwrap(), "mine", "{name}");
    }
    // Opening a pipe to read it waits until somebody writes in it.
    fs::remove_file(setup.file("prepared")).unwrap();
    let pipe = std::process::Command::new("mkfifo")
        .arg(setup.file("prepared"))
        .status();
    assert!(pipe.unwrap().success());
    assert_eq!(setup.standing(), Standing::PreparedDamaged);
    setup.assert_only_words();
    assert!(setup.prepare().unwrap());
    assert_eq!(setup.ask(ASKED).status, Fits::Weak);
}

#[test]
fn an_answer_never_shows_fewer_passages_than_the_words_alone() {
    let mut pages = Vec::new();
    for n in 0..5 {
        let text = format!("A dry spindle wears, number {n}.");
        let path = format!("content/en-us/dry{n}.md");
        pages.push(("docs", path, page(&format!("Spindle {n}"), &text)));
    }
    // Pages that need far more room.
    for (repo, path, text) in windy() {
        pages.push((
            repo,
            path,
            format!("{text}{}", " Gusty blusters.".repeat(400)),
        ));
    }
    let mut findings = with_disagreement();
    findings["disagreements"] = json!([]);
    // It leaves just enough room for five short passages.
    let long = "A dry spindle wears, as was seen. ".repeat(155);
    findings["findings"][0]["says"] = json!(long);
    let setup = with_pages(&pages).with(&findings).on();
    let question = "dry spindle wears in the wind";
    let (words, both) = (setup.ask_by_words(question), setup.ask(question));
    assert_eq!((words.our_findings.len(), words.passages.len()), (1, 5));
    assert_eq!(both.passages.len(), 5, "{:?}", titles(&both));
}

#[test]
fn an_answer_keeps_its_limit_whatever_alike_pages_hold() {
    // Pages stuffed with words that mean the question, very long, and with long titles.
    let long = format!(
        "{} {}",
        "squeaks oil ".repeat(3_000),
        "\u{202e}\"\\ ".repeat(3_000)
    );
    let pages: Vec<(String, String)> = (0..12)
        .map(|n| {
            let title = format!("Squeaks {n} {}", "oil ".repeat(200));
            (
                format!("skills/s{n}/SKILL.md"),
                format!("# {title}\n\n{long}"),
            )
        })
        .collect();
    let pages: Vec<(&str, &str, &str)> = pages
        .iter()
        .map(|(path, text)| ("skills", path.as_str(), text.as_str()))
        .collect();
    let setup = Setup::new(&pages).with(&with_disagreement()).on();
    for question in [ASKED, "Is a spindle cared for, or is it creaking?", "oil"] {
        let (words, both) = (setup.ask_by_words(question), setup.ask(question));
        let cost = tokens::count(&serde_json::to_string_pretty(&both).unwrap());
        assert!(cost <= MOST_TOKENS, "{question}: {cost}");
        assert_eq!(words.our_findings, both.our_findings, "{question}");
        assert!(both.status == words.status || words.status == Fits::NothingFound);
        let first = |answer: &SearchAnswer| titles(answer).first().map(|title| title.to_string());
        if words.status != Fits::NothingFound {
            assert_eq!(first(&words), first(&both), "{question}");
        }
    }
}

#[test]
fn only_the_beginning_of_a_long_passage_is_read_by_the_model() {
    let filler = "crane ".repeat(260);
    let ask = |text: String| {
        let page = page("Long", &text);
        Setup::new(&[("docs", "content/en-us/long.md", &page)])
            .on()
            .ask("noisy")
    };
    assert_eq!(titles(&ask(format!("squeaks {filler}")))[0], "Long");
    // The honest limit of it: what is said late in a long passage isn't found by its meaning.
    let late = ask(format!("{filler} squeaks"));
    assert_eq!(late.status, Fits::NothingFound);
}
