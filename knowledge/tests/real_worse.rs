//! Check 4 of roadmap 2G, by its builder, on the real sources: bad updates of Roblox's docs are
//! refused for the right reason, and good ones aren't. Each is the pinned commit with some files
//! changed. It downloads about 10 MB into a folder of its own, which it deletes.
//!
//! ```sh
//! cargo test -p betterstudio-knowledge --test real_worse --release -- --ignored --nocapture
//! ```
//!
//! It prints counts and our own words only. Nothing that is fetched may be printed, not even when
//! it fails.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;

use betterstudio_knowledge::archive;
use betterstudio_knowledge::compare::compare;
use betterstudio_knowledge::download::{Curl, Download};
use betterstudio_knowledge::error::{ErrorKind, Result};
use betterstudio_knowledge::fetch::{Now, fetch};
use betterstudio_knowledge::place::{Place, Spare};
use betterstudio_knowledge::search::Findings;
use betterstudio_knowledge::sources::{RightLosses, Sources, files_digest};
use betterstudio_knowledge::testing::tar_gz;
use betterstudio_knowledge::update::{go_back, unusable, use_update};
use betterstudio_knowledge::worse::judge;

/// The internet, asked only once for each address.
#[derive(Default)]
struct Once(Mutex<BTreeMap<String, Vec<u8>>>);

impl Download for Once {
    fn get(&self, url: &str, to: &Path) -> Result<()> {
        let mut known = self.0.lock().unwrap();
        if let Some(bytes) = known.get(url) {
            fs::write(to, bytes).unwrap();
            return Ok(());
        }
        Curl.get(url, to)?;
        known.insert(url.into(), fs::read(to).unwrap());
        Ok(())
    }
}

type Files = BTreeMap<String, String>;

const ENGINE: &str = "content/en-us/reference/engine/";

fn is_page(path: &str) -> bool {
    path.starts_with("content/") && path.ends_with(".md") && !path.starts_with(ENGINE)
}

/// Deletes each file that `which` says, by its path and its number.
fn delete(files: &mut Files, which: impl Fn(&str, usize) -> bool) {
    let paths: Vec<String> = files.keys().cloned().collect();
    for (at, path) in paths.iter().enumerate() {
        if which(path, at) {
            files.remove(path);
        }
    }
}

/// Takes the text of each page that `which` says, by its number among the pages. The files stay.
fn empty(files: &mut Files, which: impl Fn(usize) -> bool) {
    let pages = files.iter_mut().filter(|(path, _)| is_page(path));
    for (at, (_, text)) in pages.enumerate() {
        if which(at) {
            *text = "---\ntitle: Empty\n---\n".into();
        }
    }
}

/// Keeps this many characters of each guide's text, and all of what stands before it.
fn cut(files: &mut Files, keep: impl Fn(usize) -> usize) {
    for (_, text) in files.iter_mut().filter(|(path, _)| is_page(path)) {
        let before = text
            .strip_prefix("---\n")
            .and_then(|rest| rest.find("\n---\n"));
        let start = before.map_or(0, |at| at + "---\n\n---\n".len());
        let all = text[start..].chars().count();
        *text =
            text[..start].to_string() + &text[start..].chars().take(keep(all)).collect::<String>();
    }
}

/// Changes each line of the engine reference.
fn each_line(files: &mut Files, change: impl Fn(&str) -> String) {
    let of_engine = |path: &String| path.starts_with(ENGINE) && path.ends_with(".yaml");
    for (_, text) in files.iter_mut().filter(|(path, _)| of_engine(path)) {
        *text = text.lines().map(|line| change(line) + "\n").collect();
    }
}

fn practice() -> Vec<(String, Vec<String>)> {
    let all = include_str!("practice-questions.json");
    let all: serde_json::Value = serde_json::from_str(all).unwrap();
    let lists = [&all["tuned"], &all["fresh"]].into_iter();
    let rows = lists.flat_map(|list| list.as_array().unwrap());
    rows.map(|row| serde_json::from_value(row.clone()).unwrap())
        .collect()
}

#[test]
#[ignore = "downloads the real sources"]
fn a_real_update_that_is_worse_is_refused_and_a_good_one_is_not() {
    type Change = fn(&mut Files);
    let cases: [(&str, Option<&str>, Change); 18] = [
        ("enums gone", Some("names are gone"), |files| {
            delete(files, |path, at| {
                path.starts_with(&format!("{ENGINE}enums/")) && at % 10 == 0
            });
        }),
        ("one page in 30 gone", Some("pages are gone"), |files| {
            delete(files, |path, at| is_page(path) && at % 30 == 0);
        }),
        (
            "pages without their text",
            Some("practice questions fewer"),
            |files| empty(files, |_| true),
        ),
        (
            "every second page without its text",
            Some("practice questions fewer"),
            |files| empty(files, |at| at % 2 == 0),
        ),
        (
            "the other half without their text",
            Some("practice questions fewer"),
            |files| empty(files, |at| at % 2 == 1),
        ),
        (
            "every page cut after 300 characters",
            Some("lost more than half of their text"),
            |files| cut(files, |_| 300),
        ),
        (
            "pages that answer what nobody can",
            Some("practice questions fewer"),
            |files| {
                let nobody = practice().into_iter().filter(|(_, pages)| pages.is_empty());
                for (at, (question, _)) in nobody.enumerate() {
                    let text = format!("---\ntitle: {question}\n---\n\n{question} Yes.\n");
                    files.insert(format!("content/en-us/more/{at}.md"), text);
                }
            },
        ),
        (
            "one side of a disagreement gone",
            Some("no longer come up"),
            |files| {
                files.remove("content/en-us/studio/mcp.md").unwrap();
            },
        ),
        // From here every name and page is still there, and only exact lookups change.
        ("a renamed field", Some("exact lookups"), |files| {
            each_line(files, |line| line.replace("inherits:", "superclasses:"));
        }),
        ("nothing has a type", Some("exact lookups"), |files| {
            each_line(files, |line| match line.split_once(" type: ") {
                Some((before, _)) => format!("{before} type: ''"),
                None => line.into(),
            });
        }),
        (
            "everything is open to all",
            Some("exact lookups"),
            |files| {
                each_line(files, |line| match line.split_once(": ") {
                    Some((before, level)) if level.ends_with("Security") => {
                        format!("{before}: None")
                    }
                    _ => line.into(),
                });
            },
        ),
        ("everything is closed", Some("exact lookups"), |files| {
            each_line(files, |line| match line.split_once(": ") {
                Some((before, "None")) if before.ends_with("read") || before.ends_with("write") => {
                    format!("{before}: PluginSecurity")
                }
                _ => line.into(),
            });
        }),
        ("everything is deprecated", Some("exact lookups"), |files| {
            each_line(files, |line| line.replace("tags: []", "tags: [Deprecated]"));
        }),
        (
            "one class in ten inherits nothing",
            Some("exact lookups"),
            |files| {
                let classes = format!("{ENGINE}classes/");
                let classes = files
                    .iter_mut()
                    .filter(|(path, _)| path.starts_with(&classes));
                for (_, text) in classes.step_by(10) {
                    *text = text.replace("\ninherits:\n", "\ninherits: []\nformer:\n");
                }
            },
        ),
        ("nothing but new days", None, |files| {
            files.insert("content/en-us/new.md".into(), "# New\n\nNew.\n".into());
        }),
        ("one page in 70 gone", None, |files| {
            let sides = ["mcp.md", "analytics", "ads", "assets", "publish"];
            delete(files, |path, at| {
                is_page(path) && at % 70 == 0 && !sides.iter().any(|side| path.contains(side))
            });
        }),
        ("some enums gone", None, |files| {
            delete(files, |path, at| {
                path.starts_with(&format!("{ENGINE}enums/")) && at % 40 == 0
            });
        }),
        ("every page in other words", None, |files| {
            for (path, text) in files.iter_mut() {
                if is_page(path) {
                    *text = text.replace(" that ", " which ") + "\nThis page was read again.\n";
                }
            }
        }),
    ];

    let dir = tempfile::tempdir().unwrap();
    let place = Place::at(dir.path().join("knowledge")).unwrap();
    let internet = Once::default();
    let get = |sources: &Sources| fetch(&place, sources, &internet, &mut |_| {}).unwrap();
    let pinned = Sources::pinned();
    assert_eq!(get(&pinned).now, Now::InUse);
    let docs = &pinned.repositories[0];
    let file = dir.path().join("docs");
    internet.get(&docs.archive_url(), &file).unwrap();
    let terms = docs.terms_files();
    let folder = format!("creator-docs-{}", docs.commit);
    let files = archive::read(fs::File::open(&file).unwrap(), &folder, |path| {
        docs.takes(path) || terms.contains(&path)
    });
    let files = files.unwrap_or_else(|err| panic!("{:?}", err.kind));
    let files = files.into_iter();
    let files: Files = files
        .map(|(path, bytes)| (path, String::from_utf8(bytes).unwrap()))
        .collect();

    let mut wrong = Vec::new();
    for (at, (what, expected, change)) in cases.into_iter().enumerate() {
        let mut files = files.clone();
        change(&mut files);
        let mut sources = pinned.clone();
        let docs = &mut sources.repositories[0];
        docs.commit = format!("{at:040x}");
        let taken = files.iter().filter(|(path, _)| docs.takes(path));
        docs.files_sha256 = files_digest(taken.map(|(path, text)| (&**path, text.as_bytes())));
        let list: Vec<(&str, &str)> = files.iter().map(|(a, b)| (&**a, &**b)).collect();
        let archive = tar_gz(&format!("creator-docs-{}", docs.commit), &list);
        internet
            .0
            .lock()
            .unwrap()
            .insert(docs.archive_url(), archive);
        assert_eq!(get(&sources).now, Now::Waits, "{what}");

        let old = place.open_checked().unwrap();
        let new = place.open_spare(Spare::Waiting).unwrap().unwrap();
        // Nothing else would refuse it.
        assert_eq!(unusable(&place, &pinned, &new).unwrap(), None, "{what}");
        let changes = compare(&old, &new, &Findings::ours()).unwrap();
        let judged = judge(&old, &new, &changes, &RightLosses::default()).unwrap();
        drop((old, new));
        println!(
            "{what}: {} right pages, {} rightly nothing, {} of ours, {} names and {} pages gone, {} \
             exact ones worse: {:?}",
            judged.right_page.after,
            judged.right_nothing.after,
            judged.ours.after,
            judged.names_lost.len(),
            judged.pages_lost.len(),
            judged.exact_lost.len(),
            judged.reasons()
        );
        let used = use_update(&place, &pinned, &mut || {});
        let is_right = match (&used, expected) {
            (Ok(_), None) => true,
            (Err(err), Some(why)) => err.kind == ErrorKind::Refused && err.message.contains(why),
            _ => false,
        };
        if !is_right {
            wrong.push(what);
        }
        if used.is_ok() {
            go_back(&place, &pinned, &mut || {}).unwrap();
        }
    }
    assert_eq!(wrong, [""; 0]);
}
