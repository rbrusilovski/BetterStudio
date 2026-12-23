//! Checks on this computer's real snapshot (`betterstudio knowledge fetch` first). They print
//! counts and names of records, never what is in them (decision 0016).
//!
//! `cargo test -p betterstudio-knowledge --test real_snapshot -- --ignored`

use std::collections::BTreeMap;

use betterstudio_knowledge::leaks::Index;
use betterstudio_knowledge::lookup::{MOST_TOKENS, Query, Reader, Status};
use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::sources::Sources;
use betterstudio_knowledge::store::{DATABASE, EngineData, Snapshot};
use betterstudio_skill_package::tokens;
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

/// Checks 5, 6 and 12: every name there is can be asked for, is found first and fits. The snapshot
/// is the one lookups trust.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn every_real_name_can_be_looked_up() {
    let place = Place::of_this_user().unwrap();
    let reference = Reader::default().open(&place).unwrap();
    assert!(reference.is_up_to_date(), "fetch it again first");
    let every = reference.every_name();
    let mut longest = 0;
    for (ask, id) in &every {
        let query = Query {
            names: vec![ask.clone()],
            ..Query::default()
        };
        let lookup = reference.look_up(&query).unwrap();
        let answer = &lookup.answers[0];
        assert_eq!(answer.status, Status::Found, "{id}");
        assert_eq!(&answer.matches[0].name, ask, "{id}");
        assert!(answer.close_names.is_empty(), "{id}");
        assert!(!lookup.sources.is_empty(), "{id} has no source");
        let text = serde_json::to_string_pretty(&lookup).unwrap();
        longest = longest.max(tokens::count(&text));
    }
    println!(
        "{} names, all found; the longest answer is {longest} tokens",
        every.len()
    );
    assert!(every.len() > 10_000 && longest <= MOST_TOKENS);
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

/// How one short name and its type are written down.
type Row = fn(&str, &str) -> String;

/// Check 3, on every real engine fact, written the ways people write them. `knowledge/README.md`
/// gives these shares.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn engine_facts_are_found_as_often_as_the_readme_says() {
    let (_place, snapshot, db) = snapshot();
    let index = Index::new(&snapshot).unwrap();
    // For each way of writing: how many there are, and how many were found.
    let mut ways: BTreeMap<&str, (u32, u32)> = BTreeMap::new();
    let mut tables: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let ids = strings(&db, "SELECT id FROM symbol WHERE kind <> 'math_operation'");
    let names = strings(
        &db,
        "SELECT name FROM symbol WHERE kind <> 'math_operation'",
    );
    for (id, name) in ids.iter().zip(&names) {
        let Some(EngineData::Fields(fields)) = snapshot.engine_data(id).unwrap() else {
            panic!("no engine data");
        };
        let mut write = |way, text: String| {
            let found = index.scan(&text).iter().any(|f| f.engine_data);
            let counts = ways.entry(way).or_default();
            *counts = (counts.0 + 1, counts.1 + u32::from(found));
        };
        let member = name.rsplit(['.', ':']).next().unwrap();
        let texts = |field: &str, part: &str| -> Vec<String> {
            let list = fields.get(field).and_then(|v| v.as_array());
            list.into_iter()
                .flatten()
                .map(|p| p.get(part).unwrap_or(p).as_str().unwrap_or_default().into())
                .collect()
        };
        let kinds = texts("parameters", "type");
        let both: Vec<String> = texts("parameters", "name")
            .iter()
            .zip(&kinds)
            .map(|(name, kind)| format!("{name}: {kind}"))
            .collect();
        let both = both.join(", ");
        match kinds.len() {
            0 => {}
            1 => write("full signature, one parameter", format!("`{name}({both})`")),
            2 => write("full signature, two", format!("`{name}({both})`")),
            _ => write("full signature, three or more", format!("`{name}({both})`")),
        }
        match kinds.len() {
            0 => {}
            1 => write(
                "short signature, one parameter",
                format!("`{member}({both})`"),
            ),
            _ => write(
                "short signature, two or more",
                format!("`{member}({both})`"),
            ),
        }
        let returns = texts("returns", "type").join(", ");
        if returns.contains(char::is_alphabetic) {
            write("return type", format!("{name}() -> {returns}"));
            write(
                "return type in words",
                format!("`{name}` returns a `{returns}`"),
            );
        }
        if let Some(kind) = fields.get("type").and_then(|v| v.as_str()) {
            write("full name and type", format!("{name}: {kind}"));
            write("short name and type alone", format!("{member}: {kind}"));
            let class = id.split('#').next().unwrap().to_string();
            let names = tables.entry(class).or_default();
            names.insert(member.to_lowercase(), kind.to_string());
        }
        if let Some(value) = fields.get("value").and_then(|v| v.as_str()) {
            let class = id.split('#').next().unwrap();
            let owner = class.rsplit('/').next().unwrap().trim_end_matches(".yaml");
            write("enum value", format!("Enum.{owner}.{member} = {value}"));
        }
        for parent in texts("inherits", "") {
            write("parent, extends", format!("class {name} extends {parent}"));
            write("parent, colon", format!("{name} : {parent}"));
        }
        for tag in texts("tags", "") {
            write("tag", format!("| {name} | {tag} |"));
        }
        for capability in texts("capabilities", "") {
            write("capability", format!("{name} (capability: {capability})"));
            write("capability, beside", format!("{name}: {capability}"));
        }
        if let Some(safety) = fields.get("thread_safety").and_then(|v| v.as_str()) {
            write("thread safety", format!("{name} | {safety}"));
        }
        let security = fields.get("security");
        let levels = [security, security.and_then(|s| s.get("read"))];
        for level in levels.into_iter().flatten().filter_map(|l| l.as_str()) {
            if level == "None" {
                write("no security", format!("{name}: security None"));
            } else {
                write("security", format!("{name} ({level})"));
            }
        }
    }
    let mut lists = |way, text: String| {
        let found = index.scan(&text).iter().any(|f| f.engine_data);
        let counts = ways.entry(way).or_default();
        *counts = (counts.0 + 1, counts.1 + u32::from(found));
    };
    for rows in tables.values().filter(|rows| rows.len() >= 4) {
        let layouts: [(&str, Row); 10] = [
            ("short names, in a table", |n, k| format!("| {n} | {k} |\n")),
            ("short names, the type below", |n, k| format!("{n}\n{k}\n")),
            ("short names as headings, the type below", |n, k| {
                format!("### {n}\n\n`{k}`\n\n")
            }),
            ("short names, in printed pairs", |n, k| {
                format!("  [\n    \"{n}\",\n    \"{k}\"\n  ],\n")
            }),
            ("short names, in an HTML table", |n, k| {
                format!("<tr>\n<td>{n}</td>\n<td><code>{k}</code></td>\n</tr>\n")
            }),
            ("short names, in JSON on one line", |n, k| {
                format!(r#"{{"name":"{n}","type":"{k}"}},"#)
            }),
            ("short names, in JSON, a line for each field", |n, k| {
                format!("{{\n  \"property\": \"{n}\",\n  \"Type\": \"{k}\"\n}},\n")
            }),
            ("short names, in JSON, by name", |n, k| {
                format!("\"{n}\": {{\n  \"type\": \"{k}\"\n}},\n")
            }),
            ("short names, in JSON, with more fields", |n, k| {
                format!("{{\n  \"Name\": \"{n}\",\n  \"about\": \"x\",\n  \"Type\": \"{k}\"\n}},\n")
            }),
            ("short names, in a Luau table", |n, k| {
                format!("{{\n  name = \"{n}\",\n  type = \"{k}\",\n}},\n")
            }),
        ];
        for (way, row) in layouts {
            lists(
                way,
                rows.iter().map(|(name, kind)| row(name, kind)).collect(),
            );
        }
    }
    for (way, (all, found)) in &ways {
        println!("{way}: {found} of {all}");
        // The ways the README says are mostly missed.
        let missed = [
            "short signature, one parameter",
            "short name and type alone",
            "no security",
            "tag",
        ];
        if !missed.contains(way) {
            assert!(found * 100 >= all * 92, "{way}");
        }
    }
}
