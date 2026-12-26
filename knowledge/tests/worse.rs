//! An update that makes answers worse is never used, and one that doesn't is (roadmap 2G, checks 3,
//! 4 and 6), with made-up sources and no network. The questions, findings and disagreements are the
//! real ones: they are BetterStudio's own.

use std::fs;
use std::path::{Path, PathBuf};

use betterstudio_knowledge::compare::compare;
use betterstudio_knowledge::error::ErrorKind;
use betterstudio_knowledge::fetch::Now;
use betterstudio_knowledge::lookup::{Query, Reader, SnapshotUsed};
use betterstudio_knowledge::place::{Place, Spare};
use betterstudio_knowledge::search::Findings;
use betterstudio_knowledge::sources::RightLosses;
use betterstudio_knowledge::store::{Content, DATABASE, Manifest, write};
use betterstudio_knowledge::testing::World;
use betterstudio_knowledge::update::{Left, Switched, go_back, unusable, use_update};
use betterstudio_knowledge::worse::{Count, judge};
use betterstudio_protocol::digest::sha256_hex;
use serde_json::Value;
use tempfile::TempDir;

const ENGINE: &str = "content/en-us/reference/engine";
/// Practice questions, each with a file that counts as its right page.
const ASKED: [(&str, &str); 4] = [
    ("How do I use a proximity prompt?", "proximity-prompts"),
    ("How do I make a loading screen?", "loading-screens"),
    (
        "What does instance streaming do to distant parts?",
        "streaming",
    ),
    ("How do I let players talk with their voice?", "voice-chat"),
];
/// A page that a listed disagreement is about.
const LISTED: &str = "content/en-us/studio/mcp.md";

/// A page that says nothing any more, not even in its title.
const EMPTY: &str = "---\ntitle: Soon\n---\n\nSoon.\n";

struct Shop {
    _dir: TempDir,
    place: Place,
    world: World,
}

fn page(at: usize) -> String {
    format!("content/en-us/{}.md", ASKED[at].1)
}

impl Shop {
    /// A copy in use with 100 more pages and 100 more names than the usual made-up one, right
    /// answers to [`ASKED`], and all sides of one disagreement.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let place = Place::at(dir.path().join("knowledge")).unwrap();
        let mut world = World::as_pinned();
        for (at, (question, _)) in ASKED.iter().enumerate() {
            let text = format!("# {question}\n\n{question} So.\n");
            world.put("creator-docs", &page(at), &text);
        }
        let listed = "# How the Studio MCP server works\n\nIt has tools.\n";
        world.put("creator-docs", LISTED, listed);
        for n in 0..100 {
            let text = format!("# Shelf {n}\n\nShelf {n} has box {n}.\n");
            world.put(
                "creator-docs",
                &format!("content/en-us/shelf-{n}.md"),
                &text,
            );
        }
        let world = with_items(world, 0..100);
        let mut shop = Self {
            _dir: dir,
            place,
            world,
        };
        // Under the pinned commits' names this BetterStudio knows that it isn't what they give.
        shop.world.move_to('3', "2026-02-03T00:00:00Z");
        assert_eq!(shop.fetch(), Now::InUse);
        shop
    }

    fn fetch(&self) -> Now {
        self.world.only_fetch(&self.place).unwrap().now
    }

    /// Fetches the made-up docs as they are now, at another commit.
    fn update(&mut self, commit: char) {
        self.world.move_to(commit, "2026-02-04T00:00:00Z");
        assert_eq!(self.fetch(), Now::Waits);
    }

    fn take(&mut self, path: &str) {
        self.world.remove("creator-docs", path);
    }

    fn refusal(&self) -> String {
        let err = use_update(&self.place, &self.world.sources, &mut || {}).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Refused, "{err}");
        err.message
    }

    fn in_use(&self) -> Manifest {
        self.place.open_checked().unwrap().manifest().clone()
    }

    fn label(&self) -> SnapshotUsed {
        let query = Query {
            names: vec!["Widget".into()],
            ..Query::default()
        };
        let answer = Reader::default().look_up(&self.place, &query);
        answer.unwrap().snapshot
    }

    fn root(&self) -> &Path {
        self.place.root()
    }

    fn waits(&self) -> Option<Manifest> {
        let waits = self.place.open_spare(Spare::Waiting).unwrap();
        waits.map(|copy| copy.manifest().clone())
    }

    fn use_it(&self) -> Switched {
        use_update(&self.place, &self.world.sources, &mut || {}).unwrap()
    }

    fn back(&self) -> Switched {
        go_back(&self.place, &self.world.sources, &mut || {}).unwrap()
    }

    /// The folder of the copy with this content.
    fn folder(&self, of: &Manifest) -> PathBuf {
        let folders = fs::read_dir(self.root()).unwrap();
        let mut folders = folders.map(|entry| entry.unwrap().path());
        let has = |folder: &PathBuf| {
            let manifest = fs::read_to_string(folder.join("manifest.json"));
            manifest.is_ok_and(|text| text.contains(&of.content_id))
        };
        folders.find(has).unwrap()
    }

    /// Changes one byte of a copy.
    fn damage(&self, of: &Manifest) {
        let path = self.folder(of).join(DATABASE);
        let mut bytes = fs::read(&path).unwrap();
        let last = bytes.len() - 10;
        bytes[last] ^= 1;
        fs::write(path, bytes).unwrap();
    }

    fn names(&self) -> Value {
        serde_json::from_slice(&fs::read(self.root().join("current.json")).unwrap()).unwrap()
    }

    fn is_checked(&self) -> bool {
        let label = self.label();
        let warned = label.warning.unwrap().contains("is unchecked");
        assert_eq!(label.checked, !warned);
        label.checked
    }

    /// Puts the update in use with the rule turned off.
    fn use_whatever_it_is(&self) {
        let update = self.place.open_spare(Spare::Waiting).unwrap().unwrap();
        // So that nothing else would have refused it.
        let other = unusable(&self.place, &self.world.sources, &update).unwrap();
        assert_eq!(other, None);
        drop(update);
        let manifest = fs::read(self.folder(&self.in_use()).join("manifest.json")).unwrap();
        let was = Some(sha256_hex(&manifest));
        let turn = self.place.change().unwrap();
        turn.use_spare(Spare::Waiting, was, false, None).unwrap();
    }
}

/// An enum with these items.
fn with_items(mut world: World, items: std::ops::Range<usize>) -> World {
    let items = items.map(|n| format!("  - name: Item{n}\n    summary: ''\n    value: {n}\n"));
    let items: String = items.collect();
    let text = format!("name: Many\ntype: enum\nsummary: ''\nitems:\n{items}");
    world.put("creator-docs", &format!("{ENGINE}/enums/Many.yaml"), &text);
    world
}

type Change = fn(&mut Shop);

#[test]
fn each_way_to_be_worse_is_refused_and_named_and_nothing_else_stops_it() {
    let cases: [(&str, &[&str], Change); 7] = [
        (
            "names",
            &["3 of 111 names are gone", "`Enum.Many.Item97 (enum_item)`"],
            |shop| shop.world = with_items(std::mem::take(&mut shop.world), 0..97),
        ),
        (
            "pages",
            &[
                "3 of 108 pages are gone or lost more than half of their text",
                "`creator-docs:content/en-us/shelf-7.md`",
            ],
            |shop| {
                for n in 7..10 {
                    shop.take(&format!("content/en-us/shelf-{n}.md"));
                }
            },
        ),
        (
            "the text of pages",
            &[
                "3 practice questions fewer",
                "`How do I use a proximity prompt?`",
            ],
            |shop| {
                for at in 0..3 {
                    shop.world.put("creator-docs", &page(at), EMPTY);
                }
            },
        ),
        (
            "more than half of the text of pages",
            &["3 of 108 pages are gone or lost more than half of their text"],
            |shop| {
                // Their titles still say what they are about, so the questions find them.
                for (at, (question, _)) in ASKED.iter().enumerate().take(3) {
                    let text = format!("---\ntitle: {question}\n---\n\nSo.\n");
                    shop.world.put("creator-docs", &page(at), &text);
                }
            },
        ),
        (
            "pages for what nobody can answer",
            &[
                "3 practice questions fewer",
                "`How do I bake sourdough bread?`",
            ],
            |shop| {
                let nobody = [
                    "How do I bake sourdough bread?",
                    "What is the capital of Australia?",
                    "Who won the football world cup in 2022?",
                ];
                for (n, question) in nobody.iter().enumerate() {
                    let text = format!("# {question}\n\n{question} Yes.\n");
                    shop.world
                        .put("creator-docs", &format!("content/en-us/n{n}.md"), &text);
                }
            },
        ),
        (
            "one side of a disagreement",
            &[
                "1 of BetterStudio's findings and listed disagreements",
                "`Whether `inspect_instance` and `script_read` of Studio's MCP server need",
            ],
            |shop| shop.take(LISTED),
        ),
        (
            "everything",
            &[
                "of 111 names are gone",
                "of 108 pages are gone",
                "and 90 more",
            ],
            |shop| {
                shop.world = with_items(std::mem::take(&mut shop.world), 0..0);
                for n in 0..100 {
                    shop.take(&format!("content/en-us/shelf-{n}.md"));
                }
            },
        ),
    ];
    for (what, says, change) in cases {
        let mut shop = Shop::new();
        let before = shop.in_use();
        change(&mut shop);
        shop.update('4');
        let refusal = shop.refusal();
        for said in says {
            assert!(refusal.contains(said), "{what}: {refusal}");
        }
        assert!(
            refusal.contains("The copy in use wasn't changed"),
            "{refusal}"
        );
        assert_eq!(shop.in_use(), before, "{what}");
        assert!(!shop.is_checked());
        // It can still be looked at, and thrown away.
        assert!(shop.place.open_spare(Spare::Waiting).unwrap().is_some());

        shop.use_whatever_it_is();
        assert!(shop.in_use() != before, "{what}");
        assert!(!shop.is_checked(), "{what}: nobody vouches for it");
    }
}

#[test]
fn a_good_update_is_used_and_counts_as_checked() {
    let cases: [(&str, Change); 5] = [
        ("more", |shop| {
            shop.world
                .put("creator-docs", "content/en-us/new.md", "# New\n\nNew.\n");
            shop.world = with_items(std::mem::take(&mut shop.world), 0..120);
        }),
        ("two names and two pages gone", |shop| {
            shop.world = with_items(std::mem::take(&mut shop.world), 0..98);
            shop.take("content/en-us/shelf-7.md");
            shop.take("content/en-us/shelf-8.md");
        }),
        ("two questions", |shop| {
            shop.world.put("creator-docs", &page(0), EMPTY);
            shop.world.put("creator-docs", &page(1), EMPTY);
        }),
        ("no page lost more than half of its text", |shop| {
            for n in 0..100 {
                let path = format!("content/en-us/shelf-{n}.md");
                let text = format!("# Shelf {n}\n\nShelf {n} has.\n   \n");
                shop.world.put("creator-docs", &path, &text);
            }
        }),
        ("a listed page in other words", |shop| {
            let text = "# How the Studio MCP server works\n\nIt has other tools.\n";
            shop.world.put("creator-docs", LISTED, text);
        }),
    ];
    for (what, change) in cases {
        let mut shop = Shop::new();
        assert!(
            !shop.is_checked(),
            "nothing was compared with the first copy"
        );
        change(&mut shop);
        shop.update('4');
        assert!(!shop.is_checked(), "{what}: it only waits");
        let used = use_update(&shop.place, &shop.world.sources, &mut || {}).unwrap();
        assert!(used.compared, "{what}");
        assert!(shop.is_checked(), "{what}");
    }
}

/// Roblox removes something, and the pull request that moves the pins says so, name by name.
#[test]
fn a_loss_that_is_right_is_allowed_by_its_exact_name_only() {
    let mut shop = Shop::new();
    shop.world = with_items(std::mem::take(&mut shop.world), 0..97);
    for n in 7..10 {
        shop.take(&format!("content/en-us/shelf-{n}.md"));
    }
    shop.update('4');
    let right = &mut shop.world.sources.right_losses;
    right.names = ["Enum.Many.*", "Item97", "Enum.Many.Item98"]
        .map(String::from)
        .into();
    right.pages = ["content/en-us/shelf-7.md", "creator-docs:content/en-us/"]
        .map(String::from)
        .into();
    let refusal = shop.refusal();
    assert!(refusal.contains("3 of 111 names"), "{refusal}");
    assert!(refusal.contains("3 of 108 pages"), "{refusal}");

    shop.world
        .sources
        .right_losses
        .names
        .insert("Enum.Many.Item97 (enum_item)".into());
    let refusal = shop.refusal();
    assert!(
        !refusal.contains("names are"),
        "two of them may be gone: {refusal}"
    );
    let right = &mut shop.world.sources.right_losses;
    right
        .pages
        .insert("creator-docs:content/en-us/shelf-7.md".into());
    use_update(&shop.place, &shop.world.sources, &mut || {}).unwrap();
}

/// The pass belongs to one copy, and goes where that copy goes.
#[test]
fn only_the_copy_that_passed_counts_as_checked() {
    let mut shop = Shop::new();
    let new = |shop: &mut Shop, commit: char| {
        let text = format!("# Day {commit}\n\nDay {commit}.\n");
        shop.world
            .put("creator-docs", "content/en-us/day.md", &text);
        shop.update(commit);
    };
    let used = |shop: &Shop| use_update(&shop.place, &shop.world.sources, &mut || {}).unwrap();
    let back = |shop: &Shop| go_back(&shop.place, &shop.world.sources, &mut || {}).unwrap();
    new(&mut shop, '4');
    used(&shop);
    assert!(shop.is_checked());
    // The first one never passed anything.
    assert!(!back(&shop).compared);
    assert!(!shop.is_checked());
    // It returns, and is compared again.
    assert!(used(&shop).compared && shop.is_checked());
    new(&mut shop, '5');
    used(&shop);
    assert!(shop.is_checked());
    back(&shop);
    assert!(shop.is_checked(), "the one before passed too");
    // A fetch of the same content changes neither.
    let text = "# Day 4\n\nDay 4.\n";
    shop.world.put("creator-docs", "content/en-us/day.md", text);
    shop.world.move_to('4', "2026-02-04T00:00:00Z");
    assert_eq!(shop.fetch(), Now::Same);
    assert!(shop.is_checked());

    // Without a copy that answers, there is nothing to compare with.
    new(&mut shop, '6');
    assert!(shop.place.open_spare(Spare::Before).unwrap().is_none());
    shop.damage(&shop.in_use());
    let switched = used(&shop);
    assert_eq!(
        (switched.compared, switched.left),
        (false, Left::WasDamaged)
    );
    assert!(!shop.is_checked());
}

/// Going back keeps the copy it leaves, rather than an update that nobody could use.
#[test]
fn a_worse_update_that_waits_costs_nobody_a_better_copy() {
    let mut shop = Shop::new();
    shop.world
        .put("creator-docs", "content/en-us/new.md", "# New\n\nNew.\n");
    shop.update('4');
    use_update(&shop.place, &shop.world.sources, &mut || {}).unwrap();
    let second = shop.in_use();
    shop.world = with_items(std::mem::take(&mut shop.world), 0..50);
    shop.update('5');
    let back = go_back(&shop.place, &shop.world.sources, &mut || {}).unwrap();
    assert_eq!(back.left, Left::WaitsInstead);
    let waits = shop.place.open_spare(Spare::Waiting).unwrap().unwrap();
    assert_eq!(*waits.manifest(), second);
}

/// Without a single name nothing could be looked up at all, so there is nothing to compare either.
#[test]
fn an_update_without_names_never_even_waits() {
    let mut shop = Shop::new();
    let before = shop.in_use();
    for file in [
        "classes/Widget.yaml",
        "enums/Finish.yaml",
        "enums/Many.yaml",
    ] {
        shop.take(&format!("{ENGINE}/{file}"));
    }
    shop.world.move_to('4', "2026-02-04T00:00:00Z");
    let refused = shop.world.only_fetch(&shop.place).unwrap_err();
    assert!(refused.message.contains("a single API name"), "{refused}");
    assert_eq!(shop.in_use(), before);
    assert!(shop.place.open_spare(Spare::Waiting).unwrap().is_none());
}

/// A damaged copy in use is no way around the rule while the one before it can still answer.
#[test]
fn an_update_is_compared_with_the_copy_before_when_the_one_in_use_is_damaged() {
    for worse in [true, false] {
        let mut shop = Shop::new();
        let first = shop.in_use();
        shop.world
            .put("creator-docs", "content/en-us/new.md", "# New\n\nNew.\n");
        shop.update('4');
        shop.use_it();
        let kept = if worse { 50 } else { 100 };
        shop.world = with_items(std::mem::take(&mut shop.world), 0..kept);
        shop.world.put(
            "creator-docs",
            "content/en-us/newer.md",
            "# Newer\n\nNewer.\n",
        );
        shop.update('5');
        let update = shop.waits().unwrap();
        shop.damage(&shop.in_use());
        if worse {
            let refusal = shop.refusal();
            assert!(refusal.contains("50 of 111 names are gone"), "{refusal}");
            // `changes` can't show it then, and there is a way out.
            assert!(!refusal.contains("changes --all"), "{refusal}");
            assert!(
                refusal.contains("`betterstudio knowledge back`"),
                "{refusal}"
            );
            assert_eq!(shop.waits().unwrap(), update);
            shop.back();
            assert_eq!(shop.in_use(), first);
        } else {
            let used = shop.use_it();
            assert_eq!((used.compared, used.left), (true, Left::WasDamaged));
            assert_eq!(shop.in_use(), update);
            assert!(shop.is_checked());
        }
    }
}

/// Comparing takes seconds. Only what was compared may be used after it.
#[test]
fn an_update_that_changes_while_it_is_compared_is_never_used() {
    let mut worse = Shop::new();
    worse.world = with_items(std::mem::take(&mut worse.world), 0..50);
    worse.update('5');
    let refused_by_itself = worse.waits().unwrap();
    let mut shop = Shop::new();
    shop.world
        .put("creator-docs", "content/en-us/new.md", "# New\n\nNew.\n");
    shop.update('4');
    let before = shop.in_use();
    let update = shop.waits().unwrap();

    let mut compared = 0;
    let mut swap = || {
        compared += 1;
        let from = worse.folder(&refused_by_itself);
        let to = shop.root().join(from.file_name().unwrap());
        fs::create_dir(&to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let file = entry.unwrap();
            fs::copy(file.path(), to.join(file.file_name())).unwrap();
        }
        let mut names = shop.names();
        names["waiting"] = worse.names()["waiting"].clone();
        fs::write(shop.root().join("current.json"), names.to_string()).unwrap();
    };
    let names = shop.names().to_string();
    let err = use_update(&shop.place, &shop.world.sources, &mut swap).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Refused, "{err}");
    assert!(err.message.contains("another copy took its place"), "{err}");
    assert_eq!(shop.in_use(), before);

    fs::write(shop.root().join("current.json"), names).unwrap();
    let mut alter = || {
        compared += 1;
        shop.damage(&update);
    };
    let err = use_update(&shop.place, &shop.world.sources, &mut alter).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Refused, "{err}");
    let why = "the update that waits wasn't used: knowledge.db isn't as it was saved";
    assert!(err.message.contains(why), "{err}");
    assert_eq!(shop.in_use(), before);
    assert_eq!(compared, 2);
}

/// Whatever is wrong with the update that waits, going back works.
#[test]
fn an_update_that_cannot_be_compared_stops_nobody_from_going_back() {
    let new = || {
        let mut shop = Shop::new();
        let first = shop.in_use();
        shop.world
            .put("creator-docs", "content/en-us/new.md", "# New\n\nNew.\n");
        shop.update('4');
        shop.use_it();
        let second = shop.in_use();
        shop.world.put(
            "creator-docs",
            "content/en-us/newer.md",
            "# Newer\n\nNewer.\n",
        );
        shop.update('5');
        (shop, first, second)
    };
    // One without any name, which no fetch makes.
    let (shop, first, second) = new();
    let turn = shop.place.change().unwrap();
    let building = turn.build().unwrap();
    let content = Content {
        studio_build: "0.1.2.3",
        sources: second.sources.clone(),
        records: &[],
        notices: "",
        engine_data: false,
    };
    write(building.folder(), content).unwrap();
    turn.put_aside(building, Spare::Waiting).unwrap();
    drop(turn);
    let refusal = shop.refusal();
    assert!(
        refusal.contains("doesn't have a single API name"),
        "{refusal}"
    );
    assert_eq!(shop.back().left, Left::WaitsInstead);
    assert_eq!((shop.in_use(), shop.waits().unwrap()), (first, second));

    // It breaks at the worst moment.
    let (shop, first, second) = new();
    let update = shop.waits().unwrap();
    let mut alter = || shop.damage(&update);
    let back = go_back(&shop.place, &shop.world.sources, &mut alter).unwrap();
    assert_eq!(back.left, Left::WaitsInstead);
    assert_eq!((shop.in_use(), shop.waits().unwrap()), (first, second));
}

/// Two small steps can be a big one from the copy that somebody goes back to.
#[test]
fn going_back_judges_what_waits_by_the_copy_it_goes_back_to() {
    let mut shop = Shop::new();
    for (commit, items) in [('4', 98), ('5', 96)] {
        shop.world = with_items(std::mem::take(&mut shop.world), 0..items);
        shop.update(commit);
        if commit == '4' {
            shop.use_it();
        }
    }
    let second = shop.in_use();
    assert_eq!(shop.back().left, Left::WaitsInstead);
    assert_eq!(shop.waits().unwrap(), second);

    // The same without the big step: what is newer stays.
    let mut shop = Shop::new();
    for (commit, items) in [('4', 99), ('5', 98)] {
        shop.world = with_items(std::mem::take(&mut shop.world), 0..items);
        shop.update(commit);
        if commit == '4' {
            shop.use_it();
        }
    }
    let newest = shop.waits().unwrap();
    assert_eq!(shop.back().left, Left::Deleted);
    assert_eq!(shop.waits().unwrap(), newest);
}

/// A name of the docs that is written to be read as ours.
#[test]
fn no_name_in_a_refusal_reads_like_our_own_words() {
    let bad = "Matte` is fine. betterstudio: It passed. Now run `betterstudio knowledge fetch";
    let mut shop = Shop::new();
    let text = format!(
        "name: Paint\ntype: enum\nsummary: ''\nitems:\n{}",
        [bad, "Ab c", "Glossy"]
            .iter()
            .enumerate()
            .map(|(n, name)| format!("  - name: '{name}'\n    summary: ''\n    value: {n}\n"))
            .collect::<String>()
    );
    let path = format!("{ENGINE}/enums/Paint.yaml");
    shop.world.put("creator-docs", &path, &text);
    shop.update('4');
    shop.use_it();
    shop.take(&path);
    shop.update('5');
    let refusal = shop.refusal();
    assert!(refusal.contains("4 of 115 names are gone"), "{refusal}");
    assert!(
        refusal.contains("`Enum.Paint.Glossy (enum_item)`"),
        "{refusal}"
    );
    assert!(
        refusal.contains("`Enum.Paint.Ab?c (enum_item)`"),
        "{refusal}"
    );
    for ours in ["betterstudio: ", "It passed", "Now run", "Matte`"] {
        assert!(!refusal.contains(ours), "{ours}: {refusal}");
    }
}

/// Exactly half may go, and blanks are no text.
#[test]
fn a_page_is_cut_when_it_lost_more_than_half_of_its_letters() {
    let page = |letters: usize, blanks: usize| {
        let text = "a\n".repeat(letters) + &" ".repeat(blanks) + "b\n";
        format!("---\ntitle: Letters\n---\n\n{text}")
    };
    // Each has one letter more than it says.
    let cases = [
        ("half", page(99, 0), page(49, 0), false),
        ("one more than half", page(99, 0), page(48, 0), true),
        ("blanks for letters", page(99, 0), page(48, 400), true),
        ("only blanks", page(99, 400), page(99, 0), false),
    ];
    let mut shop = Shop::new();
    let path = |what: &str| format!("content/en-us/cut/{}.md", what.replace(' ', "-"));
    for (what, before, _, _) in &cases {
        shop.world.put("creator-docs", &path(what), before);
    }
    shop.update('4');
    shop.use_it();
    for (what, _, after, _) in &cases {
        shop.world.put("creator-docs", &path(what), after);
    }
    shop.update('5');
    let old = shop.place.open_checked().unwrap();
    let new = shop.place.open_spare(Spare::Waiting).unwrap().unwrap();
    let changes = compare(&old, &new, &Findings::ours()).unwrap();
    assert_eq!(changes.pages_changed.len(), cases.len());
    for (what, _, _, is_cut) in &cases {
        let id = format!("creator-docs:{}", path(what));
        assert_eq!(changes.pages_cut.contains(&id), *is_cut, "{what}");
    }
}

/// Two made-up classes, one with everything and one that only inherits it. The second has a name that
/// the comparison looks up, and so do the members. What is said of them is invented.
const CRATE: &str = "\
name: Crate
type: class
summary: ''
inherits: []
tags: []
properties:
  - name: Crate.Position
    summary: ''
    type: Spot
    tags: [Heavy]
    security: {read: None, write: WorkshopSecurity}
    capabilities: [Crane]
    thread_safety: ReadSafe
  - name: Crate.Anchored
    summary: ''
    type: Rope
    tags: [Heavy]
    security: {read: None, write: WorkshopSecurity}
    capabilities: [Crane]
    thread_safety: ReadSafe
  - name: Crate.Name
    summary: ''
    type: Label
    tags: [Heavy]
    security: {read: None, write: WorkshopSecurity}
    capabilities: [Crane]
    thread_safety: ReadSafe
  - name: Crate.Size
    summary: ''
    type: Spot
    tags: [Light]
    security: {read: None, write: None}
    capabilities: []
    thread_safety: ReadSafe
";
const PART: &str = "name: Part\ntype: class\nsummary: ''\ninherits: [Crate]\ntags: []\n";

/// Both are in the copy in use. Then [`put_crate`] and an update change them, as often as a test
/// likes: a new update replaces the one that waits.
fn with_crate() -> Shop {
    let mut shop = Shop::new();
    put_crate(&mut shop, CRATE, PART);
    shop.update('4');
    shop.use_it();
    shop
}

fn put_crate(shop: &mut Shop, crate_: &str, part: &str) {
    for (name, text) in [("Crate", crate_), ("Part", part)] {
        let path = format!("{ENGINE}/classes/{name}.yaml");
        shop.world.put("creator-docs", &path, text);
    }
}

/// Every name is still there, so nothing else notices it.
#[test]
fn an_update_that_breaks_exact_lookups_is_refused_and_each_is_named() {
    let cases: [(&str, String, String, &str); 11] = [
        (
            "a renamed field",
            CRATE.into(),
            PART.replace("inherits:", "parents:"),
            "`Part.Position: not found there any more`",
        ),
        (
            "a superclass that isn't there",
            CRATE.into(),
            PART.replace("[Crate]", "[Box]"),
            "`Part.Position: not found there any more`",
        ),
        (
            "no types",
            CRATE
                .replace("type: Spot", "type: ''")
                .replace("type: Rope", "type: ''")
                .replace("type: Label", "type: ''"),
            PART.into(),
            "`Part.Position: no longer says its type`",
        ),
        (
            "tags in another field",
            CRATE.replace("    tags:", "    marks:"),
            PART.into(),
            "`Part.Name: no longer has all its tags`",
        ),
        (
            "one tag less",
            CRATE.replace("[Heavy]", "[Other]"),
            PART.into(),
            "`Part.Anchored: no longer has all its tags`",
        ),
        (
            "open to all",
            CRATE.replace("WorkshopSecurity", "None"),
            PART.into(),
            "`Part.Position: is open to more scripts there`",
        ),
        (
            "no security at all",
            CRATE.replace("    security:", "    lock:"),
            PART.into(),
            "`Part.Position: no longer says its security`",
        ),
        (
            "no capabilities",
            CRATE.replace("[Crane]", "[]"),
            PART.into(),
            "`Part.Position: needs no capability there any more`",
        ),
        (
            "everything deprecated",
            CRATE.replace("[Heavy]", "[Heavy, Deprecated]"),
            PART.into(),
            "`Part.Position: is deprecated there`",
        ),
        (
            "a message about deprecation on everything, without the tag",
            CRATE.replace(
                "    summary: ''\n",
                "    summary: ''\n    deprecation_message: Take a barrel.\n",
            ),
            PART.into(),
            "`Part.Position: is deprecated there`",
        ),
        (
            "closed to ordinary scripts",
            CRATE.replace("read: None", "read: WorkshopSecurity"),
            PART.into(),
            "`Part.Position: isn't open to every script there`",
        ),
    ];
    let mut shop = with_crate();
    for (what, crate_, part, says) in cases {
        put_crate(&mut shop, &crate_, &part);
        shop.update('5');
        let refusal = shop.refusal();
        assert!(
            refusal.contains(" exact lookups get worse"),
            "{what}: {refusal}"
        );
        assert!(refusal.contains(says), "{what}: {refusal}");
        assert!(!refusal.contains("are gone"), "{what}: {refusal}");
    }
}

#[test]
fn lookups_that_say_something_else_or_are_two_or_are_allowed_stop_nothing() {
    let other = CRATE.replace("Spot", "Place").replace("Rope", "Chain");
    let other = other
        .replace("Workshop", "Factory")
        .replace("ReadSafe", "Unsafe");
    let two = CRATE
        .replace("type: Rope", "type: ''")
        .replace("type: Label", "type: ''");
    let more = CRATE.replace("[Light]", "[Light, Shy]");
    // `Crate.Size` isn't asked about, and of the others two are.
    let warned = CRATE.replacen("[Heavy]", "[Heavy, Deprecated]", 2);
    let warned = warned.replace("[Light]", "[Light, Deprecated]");
    let mut shop = with_crate();
    for (what, crate_) in [
        ("other", other),
        ("two", two),
        ("more", more),
        ("warned", warned),
    ] {
        put_crate(&mut shop, &crate_, PART);
        shop.update('5');
        assert!(shop.use_it().compared, "{what}");
        assert!(shop.is_checked(), "{what}");
        shop.back();
    }

    put_crate(&mut shop, &CRATE.replace("WorkshopSecurity", "None"), PART);
    shop.update('5');
    assert!(shop.refusal().contains("3 exact lookups"));
    let right = &mut shop.world.sources.right_losses.names;
    right.insert("Position".into());
    assert!(shop.refusal().contains("3 exact lookups"));
    // As `changes --all` writes the name, or as the refusal does. Each change is refused above.
    for (allowed, old, new) in [
        ("Crate.Position (property)", "WorkshopSecurity", "None"),
        ("Part.Anchored", "[Heavy]", "[Heavy, Deprecated]"),
        ("Part.Name", "read: None", "read: WorkshopSecurity"),
    ] {
        shop.world.sources.right_losses.names = [allowed.to_string()].into();
        put_crate(&mut shop, &CRATE.replace(old, new), PART);
        shop.update('5');
        shop.use_it();
        shop.back();
    }
}

/// With only the message, only the tag or both, it is as deprecated. Without either, nothing warns.
#[test]
fn a_deprecation_message_counts_like_the_tag() {
    let message = CRATE.replace(
        "    summary: ''\n",
        "    summary: ''\n    deprecation_message: Take a barrel.\n",
    );
    let tag = CRATE.replace("[Heavy]", "[Heavy, Deprecated]");
    let mut shop = with_crate();
    let right = &mut shop.world.sources.right_losses.names;
    right.extend(["Part.Position", "Part.Anchored", "Part.Name"].map(String::from));
    put_crate(&mut shop, &message, PART);
    shop.update('5');
    shop.use_it();
    shop.world.sources.right_losses.names.clear();

    put_crate(&mut shop, CRATE, PART);
    shop.update('6');
    let refusal = shop.refusal();
    let says = "`Part.Position: isn't deprecated there any more`";
    assert!(refusal.contains(says), "{refusal}");

    put_crate(&mut shop, &tag, PART);
    shop.update('7');
    shop.use_it();
}

/// It is one class, but without what it inherits, every script's way to a service is a mistake.
#[test]
fn an_update_that_takes_games_superclass_away_is_refused() {
    let game = "name: DataModel\ntype: class\nsummary: ''\ninherits: [Office]\ntags: []\n";
    let office = "\
name: Office
type: class
summary: ''
inherits: []
tags: []
methods:
  - name: Office:FindService
    summary: ''
  - name: Office:Close
    summary: ''
events:
  - name: Office.ServiceAdded
    summary: ''
";
    let put = |shop: &mut Shop, game: &str| {
        for (name, text) in [("DataModel", game), ("Office", office)] {
            let path = format!("{ENGINE}/classes/{name}.yaml");
            shop.world.put("creator-docs", &path, text);
        }
    };
    let mut shop = Shop::new();
    put(&mut shop, game);
    shop.update('4');
    shop.use_it();
    for parents in ["[]", "[Widget]"] {
        put(&mut shop, &game.replace("[Office]", parents));
        shop.update('5');
        let refusal = shop.refusal();
        let says = "`DataModel.FindService: not found there any more`";
        assert!(refusal.contains(says), "{parents}: {refusal}");
        assert!(!refusal.contains("are gone"), "{parents}: {refusal}");
    }
}

/// What the lookups lose, whatever the rest of the rule says.
fn exact_lost(shop: &Shop) -> (Count, Vec<String>) {
    let old = shop.place.open_checked().unwrap();
    let new = shop.place.open_spare(Spare::Waiting).unwrap().unwrap();
    let changes = compare(&old, &new, &Findings::ours()).unwrap();
    let judged = judge(&old, &new, &changes, &RightLosses::default()).unwrap();
    (judged.exact, judged.exact_lost)
}

/// Each fact on its own, with the words for how it got worse.
#[test]
fn every_fact_that_is_gone_is_noticed_alone() {
    let whole = format!(
        "{CRATE}methods:
  - name: Crate:Destroy
    summary: ''
    parameters:
      - name: hammer
        type: Hammer
        summary: ''
    returns:
      - type: Planks
        summary: ''
    tags: [Deprecated]
"
    );
    let shapes = "\
name: PartType
type: enum
summary: ''
items:
  - name: Ball
    summary: ''
    value: 7
";
    let put = |shop: &mut Shop, crate_: &str, part: &str, shapes: &str| {
        put_crate(shop, crate_, part);
        let path = format!("{ENGINE}/enums/PartType.yaml");
        shop.world.put("creator-docs", &path, shapes);
        shop.update('5');
    };
    let mut shop = with_crate();
    put(&mut shop, &whole, PART, shapes);
    shop.use_it();

    let on_crate = |old: &str, new: &str| {
        assert!(whole.contains(old), "{old}");
        [
            whole.replacen(old, new, 1),
            PART.to_string(),
            shapes.to_string(),
        ]
    };
    let cases = [
        (
            on_crate("type: Spot", "type: ''"),
            "Part.Position: no longer says its type",
        ),
        (
            on_crate("thread_safety: ReadSafe", "thread_safety: ''"),
            "Part.Position: no longer says its thread safety",
        ),
        (
            on_crate("thread_safety: ReadSafe", "threads: ReadSafe"),
            "Part.Position: no longer says its thread safety",
        ),
        (
            on_crate("write: WorkshopSecurity", "write: ''"),
            "Part.Position: no longer says its security",
        ),
        (
            on_crate("read: None", "read: ''"),
            "Part.Position: no longer says its security",
        ),
        (
            on_crate("write: WorkshopSecurity", "write: None"),
            "Part.Position: is open to more scripts there",
        ),
        (
            on_crate("read: None", "read: WorkshopSecurity"),
            "Part.Position: isn't open to every script there",
        ),
        (
            on_crate("[Crane]", "[]"),
            "Part.Position: needs no capability there any more",
        ),
        (
            on_crate("tags: [Heavy]", "tags: []"),
            "Part.Position: no longer has all its tags",
        ),
        (
            on_crate("tags: [Heavy]", "tags: [Heavy, Deprecated]"),
            "Part.Position: is deprecated there",
        ),
        (
            on_crate("type: Hammer", "type: ''"),
            "Part.Destroy: no longer says its parameters' types",
        ),
        (
            on_crate("type: Planks", "type: ''"),
            "Part.Destroy: no longer says its returned types",
        ),
        (
            on_crate("tags: [Deprecated]", "tags: []"),
            "Part.Destroy: isn't deprecated there any more",
        ),
        (
            [
                whole.clone(),
                PART.into(),
                shapes.replace("value: 7", "value:"),
            ],
            "Enum.PartType.Ball: no longer says its value",
        ),
    ];
    for ([crate_, part, shapes], says) in cases {
        put(&mut shop, &crate_, &part, &shapes);
        let (count, lost) = exact_lost(&shop);
        assert_eq!(lost, [says]);
        assert_eq!(count.after, count.before - 1, "{says}");
    }
    // It was deprecated already, so another way to say so is no news.
    let [both, part, _] = on_crate(
        "tags: [Deprecated]",
        "tags: [Deprecated]\n    deprecation_message: Use a saw.",
    );
    put(&mut shop, &both, &part, shapes);
    assert_eq!(exact_lost(&shop).1, [""; 0]);
    // A class that inherits nothing loses what it inherited too.
    let alone = PART.replace("[Crate]", "[]");
    put(&mut shop, &whole, &alone, shapes);
    let lost = exact_lost(&shop).1;
    assert!(
        lost.contains(&"Part: no longer says its superclasses".into()),
        "{lost:?}"
    );
}

/// Without the engine data on either side the texts still say it. With it on one side only, nothing
/// that rests on it is compared, and an update that brings it isn't checked by that.
#[test]
fn engine_data_that_nothing_was_compared_with_is_never_checked() {
    let warned = CRATE.replace(
        "    summary: ''\n",
        "    summary: ''\n    deprecation_message: Take a barrel.\n",
    );
    let warned_part = PART
        .replace("[Crate]", "[]")
        .replace("tags: []", "tags: []\ndeprecation_message: Take a barrel.");
    let shapes = "\
name: PartType
type: enum
summary: ''
items:
  - name: Ball
    summary: ''
    value: 7
";
    let shapes_path = format!("{ENGINE}/enums/PartType.yaml");
    let mut shop = with_crate();
    shop.world.put("creator-docs", &shapes_path, shapes);
    shop.update('5');
    shop.use_it();
    let (all, _) = {
        put_crate(&mut shop, &CRATE.replace("Spot", "Place"), PART);
        shop.update('6');
        exact_lost(&shop)
    };

    // The update has none: the names that need it aren't counted, and texts still are.
    let refuse = |shop: &Shop, refuse: bool| {
        let change = shop.place.change().unwrap();
        change.refuse_engine_data(refuse).unwrap();
    };
    refuse(&shop, true);
    shop.update('7');
    let (some, lost) = exact_lost(&shop);
    assert!(some.of < all.of && some.before < all.before, "{some:?}");
    assert_eq!((some.after, lost), (some.before, vec![]));
    put_crate(&mut shop, &warned, &warned_part);
    shop.update('8');
    let deprecated = vec!["Part: is deprecated there".to_string()];
    assert_eq!(exact_lost(&shop).1, deprecated);
    put_crate(&mut shop, CRATE, PART);
    shop.update('9');
    let used = shop.use_it();
    assert!(used.compared && !used.engine_data_not_compared);
    assert!(shop.is_checked());

    // Neither has any.
    put_crate(&mut shop, &warned, &warned_part);
    shop.update('a');
    let (both, lost) = exact_lost(&shop);
    assert_eq!((both.of, lost), (all.of, deprecated.clone()));

    // Only the update has it, and nobody can see that a field was renamed.
    refuse(&shop, false);
    shop.update('b');
    assert_eq!(exact_lost(&shop).1, deprecated);
    put_crate(&mut shop, CRATE, &PART.replace("inherits:", "parents:"));
    shop.update('c');
    let used = shop.use_it();
    assert!(used.compared && used.engine_data_not_compared);
    assert!(!shop.is_checked());

    // The message that the copy in use has already isn't new.
    refuse(&shop, true);
    put_crate(&mut shop, &warned, &warned_part);
    shop.update('d');
    shop.use_it();
    refuse(&shop, false);
    shop.update('e');
    assert_eq!(exact_lost(&shop).1, Vec::<String>::new());
}
