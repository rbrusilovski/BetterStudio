//! An update that makes answers worse is never used, and one that doesn't is (roadmap 2G, checks 3,
//! 4 and 6), with made-up sources and no network. The questions, findings and disagreements are the
//! real ones: they are BetterStudio's own.

use std::fs;

use betterstudio_knowledge::error::ErrorKind;
use betterstudio_knowledge::fetch::Now;
use betterstudio_knowledge::lookup::{Query, Reader, SnapshotUsed};
use betterstudio_knowledge::place::{Place, Spare};
use betterstudio_knowledge::store::Manifest;
use betterstudio_knowledge::testing::World;
use betterstudio_knowledge::update::{Left, go_back, unusable, use_update};
use betterstudio_protocol::digest::sha256_hex;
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
        let err = use_update(&self.place, &self.world.sources).unwrap_err();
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
        let id = self.in_use().content_id;
        let folders = fs::read_dir(self.place.root()).unwrap();
        let mut manifests = folders
            .map(|entry| entry.unwrap().path().join("manifest.json"))
            .filter_map(|path| fs::read_to_string(path).ok());
        let manifest = manifests.find(|text| text.contains(&id)).unwrap();
        let was = Some(sha256_hex(manifest.as_bytes()));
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
    let cases: [(&str, &[&str], Change); 6] = [
        (
            "names",
            &["3 of 111 names are gone", "`Enum.Many.Item97 (enum_item)`"],
            |shop| shop.world = with_items(std::mem::take(&mut shop.world), 0..97),
        ),
        (
            "pages",
            &[
                "3 of 108 pages are gone",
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
    let cases: [(&str, Change); 4] = [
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
        let used = use_update(&shop.place, &shop.world.sources).unwrap();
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
    use_update(&shop.place, &shop.world.sources).unwrap();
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
    let used = |shop: &Shop| use_update(&shop.place, &shop.world.sources).unwrap();
    let back = |shop: &Shop| go_back(&shop.place, &shop.world.sources).unwrap();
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
    let id = shop.in_use().content_id;
    for entry in fs::read_dir(shop.place.root()).unwrap() {
        let manifest = entry.unwrap().path().join("manifest.json");
        if fs::read_to_string(&manifest).is_ok_and(|text| text.contains(&id)) {
            fs::write(manifest, "{").unwrap();
        }
    }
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
    use_update(&shop.place, &shop.world.sources).unwrap();
    let second = shop.in_use();
    shop.world = with_items(std::mem::take(&mut shop.world), 0..50);
    shop.update('5');
    let back = go_back(&shop.place, &shop.world.sources).unwrap();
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
