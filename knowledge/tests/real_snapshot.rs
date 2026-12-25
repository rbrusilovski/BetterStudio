//! Checks on this computer's real snapshot (`betterstudio knowledge fetch` first). They print
//! counts and names of records, never what is in them (decision 0016).
//!
//! `cargo test -p betterstudio-knowledge --test real_snapshot -- --ignored`

use std::collections::{BTreeMap, BTreeSet};

use betterstudio_knowledge::archive;
use betterstudio_knowledge::check::{Finding, KnownKind, Reason, Verdict};
use betterstudio_knowledge::compare::compare;
use betterstudio_knowledge::download::{Curl, Download as _};
use betterstudio_knowledge::leaks::Index;
use betterstudio_knowledge::lookup::{MOST_TOKENS, Query, Reader, Reference, Status};
use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::search::{Findings, Fits, Found, Question, SearchAnswer, Side};
use betterstudio_knowledge::sources::{RightLosses, Sources};
use betterstudio_knowledge::store::{DATABASE, EngineData, Snapshot};
use betterstudio_knowledge::worse::judge;
use betterstudio_skill_package::tokens;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Map, Value, json};
use yaml_rust2::parser::{Event, EventReceiver, Parser};
use yaml_rust2::scanner::TScalarStyle;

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

/// What an update is asked about has to be right in today's copy, or a loss there isn't noticed.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn every_exact_name_is_found_and_no_right_use_is_called_wrong() {
    let (_place, snapshot, _db) = snapshot();
    let changes = compare(&snapshot, &snapshot, &Findings::ours()).unwrap();
    let judged = judge(&snapshot, &snapshot, &changes, &RightLosses::default()).unwrap();
    println!("{:?}", judged.exact);
    assert_eq!(judged.exact.before, judged.exact.of);
    assert_eq!(judged.reasons(), [""; 0]);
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

/// Roblox's own files, read here without the crate's YAML reader and importer: every value as text,
/// except lists, maps and what isn't there.
#[derive(Default)]
struct Plain {
    open: Vec<(Value, Option<String>)>,
    done: Option<Value>,
}

impl Plain {
    fn read(text: &str) -> Value {
        let mut plain = Self::default();
        Parser::new_from_str(text).load(&mut plain, false).unwrap();
        plain.done.unwrap()
    }

    fn put(&mut self, value: Value) {
        match self.open.last_mut() {
            None => self.done = Some(value),
            Some((Value::Array(list), _)) => list.push(value),
            Some((Value::Object(map), key)) => match key.take() {
                Some(key) => drop(map.insert(key, value)),
                None => *key = Some(value.as_str().unwrap().into()),
            },
            Some(_) => unreachable!("only lists and maps are open"),
        }
    }
}

impl EventReceiver for Plain {
    fn on_event(&mut self, event: Event) {
        match event {
            Event::Scalar(text, style, ..) => {
                let nothing = ["", "~", "null", "Null", "NULL"].contains(&&*text);
                self.put(if nothing && style == TScalarStyle::Plain {
                    Value::Null
                } else {
                    text.into()
                });
            }
            Event::SequenceStart(..) => self.open.push((json!([]), None)),
            Event::MappingStart(..) => self.open.push((json!({}), None)),
            Event::SequenceEnd | Event::MappingEnd => {
                let (value, _) = self.open.pop().unwrap();
                self.put(value);
            }
            Event::Alias(_) => panic!("the files have no aliases"),
            _ => {}
        }
    }
}

const MEMBERS: [(&str, &str); 9] = [
    ("properties", "property"),
    ("methods", "method"),
    ("events", "event"),
    ("callbacks", "callback"),
    ("constructors", "constructor"),
    ("functions", "function"),
    ("constants", "constant"),
    ("math_operations", "math_operation"),
    ("items", "enum_item"),
];

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().trim().to_string()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// Without what an answer leaves out: nothing, and empty lists, maps and texts.
fn tidy(fields: Map<String, Value>) -> Value {
    let given = |name: &str, value: &Value| match value {
        Value::Null => false,
        Value::String(text) => !text.is_empty(),
        Value::Array(list) => !list.is_empty() || name == "capabilities",
        Value::Object(map) => !map.is_empty(),
        _ => true,
    };
    let kept = fields.into_iter();
    kept.filter(|(name, value)| given(name, value)).collect()
}

fn deprecated(entry: &Value) -> Value {
    let tagged = list(&entry["tags"]).iter().any(|tag| tag == "Deprecated");
    let says = text(&entry["deprecation_message"]);
    match (tagged, says.is_empty()) {
        (false, true) => Value::Null,
        (_, true) => json!({ "tagged": tagged }),
        _ => json!({ "tagged": tagged, "roblox_says": says }),
    }
}

/// What an answer has to say about one entry of the type `of`, worked out from the file alone.
/// Its `name` is left to the caller, since how to ask for it depends on every other name.
fn expected(of: &Value, entry: &Value, kind: &str, file: &str) -> Value {
    let is_type = of == entry;
    let mut rest = entry.as_object().unwrap().clone();
    let mut take = |field: &str| rest.remove(field).unwrap_or_default();
    let name = text(&take("name"));
    let mut fields = Map::new();
    fields.insert("source".into(), file.into());
    fields.insert("kind".into(), kind.into());
    fields.insert("deprecated".into(), deprecated(entry));
    take("deprecation_message");
    fields.insert("tags".into(), take("tags"));
    let says = [
        ("summary", text(&take("summary"))),
        ("text", text(&take("description"))),
    ];
    let says = says.map(|(field, says)| (field.into(), says.into()));
    fields.insert("roblox_says".into(), tidy(says.into_iter().collect()));
    take("code_samples");
    if is_type {
        take("type");
        // `inherits` is the whole line of classes above, which the caller adds.
        take("inherits");
        fields.insert("children".into(), take("descendants"));
        for (field, _) in MEMBERS {
            take(field);
        }
    } else {
        if !deprecated(of).is_null() {
            fields.insert("deprecated_types".into(), json!([text(&of["name"])]));
        }
        let (parameters, returns) = (take("parameters"), take("returns"));
        let mut not_given: Vec<&str> = Vec::new();
        let signature = match kind {
            "enum_item" => format!(
                "Enum.{}.{name} = {}",
                text(&of["name"]),
                text(&take("value"))
            ),
            "math_operation" => {
                let mut part = |field| text(&take(field));
                let (left, right) = (part("type_a"), part("type_b"));
                format!(
                    "{left} {} {right}: {}",
                    part("operation"),
                    part("return_type")
                )
            }
            "property" | "constant" => format!("{name}: {}", text(&take("type"))),
            _ => {
                if returns.is_null() && kind != "event" {
                    not_given.push("returns");
                }
                let some = list(&parameters).iter().map(|parameter| {
                    let mut some = text(&parameter["name"]);
                    if !parameter["type"].is_null() {
                        some += &format!(": {}", text(&parameter["type"]));
                    }
                    let default = parameter["default"].as_str().unwrap_or_default();
                    if !default.is_empty() {
                        some += &format!(" = {default}");
                    }
                    some
                });
                let some: Vec<String> = some.collect();
                let back = list(&returns)
                    .iter()
                    .map(|returned| text(&returned["type"]));
                let back: Vec<String> = back.collect();
                let back = match back.as_slice() {
                    [] => String::new(),
                    [one] => format!(": {one}"),
                    many => format!(": ({})", many.join(", ")),
                };
                format!("{name}({}){back}", some.join(", "))
            }
        };
        fields.insert("signature".into(), signature.into());
        for (field, all, label) in [
            ("parameters", &parameters, "name"),
            ("returns", &returns, "type"),
        ] {
            let said = list(all)
                .iter()
                .filter(|one| !text(&one["summary"]).is_empty());
            let said =
                said.map(|one| json!({label: one[label], "roblox_says": text(&one["summary"])}));
            fields.insert(field.into(), said.collect());
        }
        for field in ["security", "capabilities", "thread_safety"] {
            if !entry.as_object().unwrap().contains_key(field)
                && !["enum_item", "math_operation"].contains(&kind)
            {
                not_given.push(field);
            }
            fields.insert(field.into(), take(field));
        }
        fields.insert("not_given".into(), json!(not_given));
    }
    // Here even an empty text is something the file states.
    let stated = rest.into_iter().filter(|(_, value)| {
        let empty = value.as_object().is_some_and(Map::is_empty);
        !value.is_null() && !empty && value.as_array().is_none_or(|list| !list.is_empty())
    });
    fields.insert("other".into(), stated.collect());
    tidy(fields)
}

/// Everything an answer says about `name`, its long parts read to the end.
fn whole(reference: &Reference, name: &str) -> Vec<Value> {
    let mut query = Query {
        names: vec![name.into()],
        ..Query::default()
    };
    let first = reference.look_up(&query).unwrap().answers.remove(0);
    let mut matches = serde_json::to_value(&first.matches).unwrap();
    let mut more = first.more;
    while let Some(rest) = more.pop() {
        (query.read, query.from) = (Some(rest.read), Some(rest.from));
        let next = reference.look_up(&query).unwrap().answers.remove(0);
        for (all, part) in matches
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .zip(&next.matches)
        {
            let part = serde_json::to_value(part).unwrap();
            for list in ["members", "children"] {
                let entries = part[list].as_array().cloned().unwrap_or_default();
                if all[list].is_null() {
                    all[list] = json!([]);
                }
                let all = all[list].as_array_mut().unwrap();
                for entry in entries {
                    match all.last_mut() {
                        // One kind of members, begun in the part before.
                        Some(last) if list == "members" && last["kind"] == entry["kind"] => {
                            let names = entry["names"].as_array().cloned().unwrap();
                            last["names"].as_array_mut().unwrap().extend(names);
                        }
                        _ => all.push(entry),
                    }
                }
            }
            if let Some(text) = part["roblox_says"]["text"].as_str() {
                let before = all["roblox_says"]["text"].as_str().unwrap_or_default();
                all["roblox_says"]["text"] = format!("{before}{text}").into();
            }
        }
        more.extend(next.more);
    }
    let matches = matches.as_array().unwrap().iter();
    matches
        .map(|found| found.as_object().unwrap().clone())
        .map(tidy)
        .collect()
}

/// Check 5: every field of every entry, against Roblox's own files at the pinned commit, downloaded
/// again and read separately. What differs is counted by field, never shown.
#[test]
#[ignore = "needs the real knowledge snapshot and the internet"]
fn every_answer_says_what_robloxs_own_files_say() {
    const FOLDER: &str = "content/en-us/reference/engine/";
    let sources = Sources::pinned();
    let docs = sources
        .repositories
        .iter()
        .find(|repo| repo.takes(&format!("{FOLDER}classes/A.yaml")));
    let docs = docs.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let download = dir.path().join("docs");
    Curl.get(&docs.archive_url(), &download).unwrap();
    let (_, repo) = docs.name.split_once('/').unwrap_or(("", &docs.name));
    let files = archive::read(
        std::fs::File::open(&download).unwrap(),
        &format!("{repo}-{}", docs.commit),
        |path| path.starts_with(FOLDER) && path.ends_with(".yaml"),
    )
    .unwrap();
    let types: Vec<(String, Value)> = files
        .iter()
        .map(|(path, bytes)| {
            let read = Plain::read(std::str::from_utf8(bytes).unwrap());
            (path[FOLDER.len()..].to_string(), read)
        })
        .collect();
    let parents: BTreeMap<String, Vec<String>> = types
        .iter()
        .filter(|(_, of)| of["type"] == "class")
        .map(|(_, of)| {
            (
                text(&of["name"]),
                list(&of["inherits"]).iter().map(text).collect(),
            )
        })
        .collect();
    let above = |class: &str| {
        let mut line: Vec<String> = Vec::new();
        let mut next = parents[class].clone();
        while !next.is_empty() {
            line.extend(next.iter().cloned());
            next = next
                .iter()
                .filter_map(|class| parents.get(class))
                .flatten()
                .cloned()
                .collect();
            next.retain(|class| !line.contains(class));
        }
        line
    };

    let reference = Reader::default()
        .open(&Place::of_this_user().unwrap())
        .unwrap();
    assert!(reference.is_up_to_date(), "fetch it again first");
    let (mut entries, mut fields, mut wrong) = (0, 0, BTreeMap::<String, u32>::new());
    let mut compare = |ask: &str, wanted: Value| {
        let kind = &wanted["kind"];
        let same_kind =
            |found: &Value| found["kind"] == *kind && found["source"] == wanted["source"];
        let found: Vec<Value> = whole(&reference, ask)
            .into_iter()
            .filter(same_kind)
            .map(|mut found| {
                let found_fields = found.as_object_mut().unwrap();
                found_fields.remove("name");
                // Worked out from the other classes, not stated for this entry.
                found_fields.remove("hides");
                if let Some(text) = found["roblox_says"]["text"].as_str() {
                    found["roblox_says"]["text"] = text.trim().into();
                }
                found
            })
            .collect();
        entries += 1;
        fields += wanted.as_object().unwrap().len();
        if !found.contains(&wanted) {
            let near = found.first().cloned().unwrap_or(json!({}));
            let mut names: Vec<&String> = wanted.as_object().unwrap().keys().collect();
            names.extend(near.as_object().unwrap().keys());
            names.sort();
            names.dedup();
            for name in names {
                if near.get(name) != wanted.get(name) {
                    *wrong.entry(format!("{name} of a {kind}")).or_default() += 1;
                }
            }
        }
    };
    for (file, of) in &types {
        let (name, kind) = (text(&of["name"]), of["type"].as_str().unwrap());
        let word = format!("{}{}", kind[..1].to_uppercase(), &kind[1..]);
        let mut wanted = expected(of, of, kind, file);
        let mut members: Vec<Value> = Vec::new();
        for (field, kind) in MEMBERS {
            for entry in list(&of[field]) {
                let full = text(&entry["name"]);
                let short = match full.strip_prefix(&*name) {
                    Some(rest) if rest.starts_with(['.', ':']) => rest[1..].trim(),
                    _ => &full,
                };
                let ask = match (kind, &*word) {
                    ("math_operation", _) => {
                        let part = |field| text(&entry[field]);
                        format!(
                            "{} {} {}",
                            part("type_a"),
                            part("operation"),
                            part("type_b")
                        )
                    }
                    (_, "Global") => format!("Global.{short}"),
                    _ => format!("{word}.{name}.{short}"),
                };
                let listed = match kind {
                    "math_operation" => ask.clone(),
                    "enum_item" => format!("{short} = {}", text(&entry["value"])),
                    _ => short.to_string(),
                };
                match members.last_mut() {
                    Some(last) if last["kind"] == kind => {
                        last["names"].as_array_mut().unwrap().push(listed.into());
                    }
                    _ => members.push(json!({ "kind": kind, "names": [listed] })),
                }
                compare(&ask, expected(of, entry, kind, file));
            }
        }
        if !members.is_empty() {
            wanted["members"] = members.into();
        }
        if kind == "class" && !above(&name).is_empty() {
            wanted["inherits"] = json!(above(&name));
        }
        compare(&format!("{word}.{name}"), wanted);
    }
    println!(
        "{} files, {entries} entries, {fields} fields; different: {wrong:?}",
        types.len()
    );
    assert!(entries > 10_000 && wrong.is_empty());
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

fn ask(reader: &Reader, place: &Place, question: &str) -> SearchAnswer {
    let question = Question {
        question: question.into(),
        from: None,
        snapshot: None,
    };
    let answer = reader.search(place, &question).unwrap();
    let cost = tokens::count(&serde_json::to_string_pretty(&answer).unwrap());
    assert!(cost <= MOST_TOKENS, "{cost} tokens for {question:?}");
    answer
}

/// Checks 8 and 10, on the builder's own practice questions: a change to the search that makes it
/// worse shows here. The numbers it must reach are what it reached when it was written, less one
/// or two. They aren't the stage's pass mark, which other questions decide.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn practice_questions_find_their_page_or_nothing() {
    let (place, ..) = snapshot();
    let reader = Reader::default();
    let all: Value = serde_json::from_str(include_str!("practice-questions.json")).unwrap();
    let sets = [
        ("tuned", 34, 5, 6),
        ("fresh", 17, 5, 1),
        ("guides", 27, 0, 0),
    ];
    for (set, least_found, least_empty, most_found) in sets {
        let (mut found, mut answerable) = (0, 0);
        // For what the sources don't answer: how often it says so, says `weak`, and gives pages.
        let (mut empty, mut weak, mut wrong) = (0, 0, 0);
        for row in all[set].as_array().unwrap() {
            let question = row[0].as_str().unwrap();
            let wanted: Vec<&str> = row[1]
                .as_array()
                .unwrap()
                .iter()
                .map(|part| part.as_str().unwrap())
                .collect();
            let answer = ask(&reader, &place, question);
            if wanted.is_empty() {
                match answer.status {
                    Fits::NothingFound => empty += 1,
                    Fits::Weak => weak += 1,
                    Fits::Found => {
                        println!("gives pages: {question}");
                        wrong += 1;
                    }
                }
                continue;
            }
            answerable += 1;
            let right = answer.passages.iter().any(|passage| {
                let at = format!("{} {}", passage.source, passage.title);
                wanted.iter().any(|part| at.contains(part))
            });
            if right {
                found += 1;
            } else {
                println!("not found: {question}");
            }
        }
        println!(
            "{set}: found {found} of {answerable}. Without an answer: {empty} nothing found, \
             {weak} weak, {wrong} found"
        );
        assert!(found >= least_found, "{set}: {found}");
        assert!(
            empty >= least_empty && wrong <= most_found,
            "{set}: {empty}, {wrong}"
        );
    }
}

fn findings() -> Value {
    serde_json::from_str(include_str!("../src/search/findings.json")).unwrap()
}

/// Check 9: each listed disagreement is about the text that the pinned pages have. When a page has
/// changed, read it, correct what `findings.json` says of it, and put in the new fingerprint.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn listed_disagreements_are_about_the_pinned_pages() {
    let (place, _, _) = snapshot();
    let reader = Reader::default();
    for listed in list(&findings()["disagreements"]) {
        for side in list(&listed["positions"]) {
            let Some(page) = side["page"].as_str() else {
                continue;
            };
            let heading = side["heading"].as_str().unwrap();
            // Whoever is shown that part of the page is shown every side.
            let answer = ask(&reader, &place, listed["about"].as_str().unwrap());
            let mut shown = answer.disagreements.iter();
            let shown = shown.find(|shown| shown.about == listed["about"]);
            let shown = shown.unwrap_or_else(|| panic!("{listed}"));
            assert_eq!(shown.positions.len(), list(&listed["positions"]).len());
            assert_eq!(shown.missing, None, "{page}");
            for position in &shown.positions {
                assert_eq!(position.changed, None, "{page}, {heading}: read it again");
            }
        }
    }
}

/// Check 9: people word a question about them in many ways, and see every side each time.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn listed_disagreements_come_up_however_they_are_asked_about() {
    let (place, _, _) = snapshot();
    let reader = Reader::default();
    let mut missed = Vec::new();
    let mut asked = 0;
    for (about, questions) in [
        (
            "datamodel_type",
            &[
                "Does the Studio MCP server's inspect_instance tool need a datamodel_type?",
                "script_read fails, is there an argument I forgot?",
                "Which MCP tools require me to say which data model I mean?",
            ][..],
        ),
        (
            "make a mesh part",
            &[
                "How long does CreateMeshPartAsync take?",
                "is CreateMeshPartAsync slow for big meshes",
                "Does making a mesh part from code get slower with more triangles?",
            ],
        ),
        (
            "vertices",
            &[
                "How many vertices can an EditableMesh have?",
                "What is the vertex limit of a mesh?",
                "max vertices per mesh",
                "maximum vertex count for a MeshPart",
            ],
        ),
        (
            "texture image",
            &[
                "What's the maximum texture resolution?",
                "Can I use 4K textures?",
                "How big can a texture be in pixels?",
                "texture size limit",
            ],
        ),
        (
            "audio files",
            &[
                "How many audio files can I upload per month?",
                "What's the monthly limit on importing sounds?",
                "audio upload limit without ID verification",
            ],
        ),
        (
            "currencies",
            &[
                "How many currencies can I track with economy events?",
                "LogEconomyEvent currency limit",
                "Is there a maximum number of currency types in analytics?",
            ],
        ),
        (
            "publishing fee",
            &[
                "When do I get my publishing fee back?",
                "Is the 1,000 Robux fee for publishing a game refunded?",
                "publishing fee refund",
            ],
        ),
        (
            "require each other",
            &[
                "What happens if two ModuleScripts require each other?",
                "circular require between modules",
                "Is a cyclic module dependency an error?",
            ],
        ),
        (
            "Undo brings back",
            &[
                "If execute_luau deletes a part, can I undo it?",
                "Does ChangeHistoryService:Undo() restore destroyed instances through MCP?",
            ],
        ),
        (
            "ad campaign",
            &[
                "How many thumbnails can one ad campaign have?",
                "max images in an Ads Manager campaign",
            ],
        ),
        (
            "catalog table",
            &[
                "How many items does the avatar item analytics table show?",
                "Monitor your catalog: how many items are listed?",
            ],
        ),
    ] {
        for question in questions {
            let answer = ask(&reader, &place, question);
            let mut shown = answer.disagreements.iter();
            asked += 1;
            if !shown.any(|shown| shown.about.contains(about)) {
                missed.push(*question);
            }
        }
    }
    println!(
        "{} of {asked} brought it up. Not: {missed:#?}",
        asked - missed.len()
    );
    assert!(missed.len() * 10 <= asked, "{missed:#?}");
}

/// A finding that is there but never shown is no use: the words it is about bring it up.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn every_finding_can_be_found() {
    let (place, _, _) = snapshot();
    let reader = Reader::default();
    for finding in list(&findings()["findings"]) {
        let about = finding["about"].as_str().unwrap();
        let answer = ask(&reader, &place, about);
        let mut shown = answer.our_findings.iter();
        assert!(shown.any(|ours| finding["says"] == *ours.says), "{about}");
    }
    for ordinary in [
        "How do I use a script?",
        "What is a part?",
        "How do I make a game?",
        "How do I run a script on the server?",
        "Can a plugin read the scripts in a place?",
        "How do I weld a MeshPart to a character?",
        "How do I save a place to a file?",
    ] {
        let answer = ask(&reader, &place, ordinary);
        assert!(answer.our_findings.is_empty(), "{ordinary}");
        assert!(answer.disagreements.is_empty(), "{ordinary}");
    }
}

/// Whoever asks about something that BetterStudio measured is shown it, or told that it is there.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn a_finding_that_fits_is_shown_or_named() {
    let (place, _, _) = snapshot();
    let reader = Reader::default();
    let findings = findings();
    let mut missed = Vec::new();
    let questions = [
        (
            "mesh-limits",
            "What is the maximum number of vertices for an EditableMesh?",
        ),
        (
            "mesh-limits",
            "How many triangles can an EditableMesh have?",
        ),
        (
            "mesh-save-lost",
            "Is a mesh built in code still there after saving and reopening the place?",
        ),
        (
            "mesh-save-lost",
            "Do I lose meshes made with EditableMesh when I close Studio?",
        ),
        (
            "mesh-playtest",
            "Do meshes I build while editing show up in a playtest?",
        ),
        (
            "mesh-client-count",
            "How many EditableMesh objects can a client have?",
        ),
        (
            "mesh-empty-copy",
            "Why is the mesh from CreateEditableMeshAsync empty?",
        ),
        (
            "mesh-collision-readback",
            "Why does my MeshPart's Box collision read back as Hull?",
        ),
        (
            "surface-appearance-content",
            "Does CreateSurfaceAppearanceAsync accept content from CreateDataModelContentAsync?",
        ),
        (
            "surface-appearance-content",
            "Which images can a SurfaceAppearance take?",
        ),
        (
            "mcp-missing-path",
            "What does inspect_instance() return for a path that doesn't exist?",
        ),
        (
            "mcp-missing-path",
            "What happens when a path is missing in inspect_instance?",
        ),
        (
            "mcp-partial-luau",
            "If my Luau errors halfway through execute_luau(), are the earlier changes kept?",
        ),
        (
            "mcp-undo-recording",
            "Does one undo take back a whole execute_luau call?",
        ),
        (
            "mcp-float-readback",
            "Why does a transparency of 0.3 read back as a different number?",
        ),
        (
            "mcp-unique-id",
            "Is the uniqueId of an instance the same after I reopen the place?",
        ),
        (
            "mcp-script-read-format",
            "Does script_read() return line numbers?",
        ),
        (
            "script-sync-newlines",
            "What does Script Sync do with Windows line endings?",
        ),
        (
            "playtest-stopped-luau",
            "What happens to running Luau when a playtest stops?",
        ),
        (
            "cancelled-luau-windows",
            "Does cancelling execute_luau stop it on Windows?",
        ),
        (
            "position-precision",
            "How precise are positions far from the origin?",
        ),
        ("redo-emptied", "Does execute_luau clear the redo history?"),
    ];
    for (id, question) in questions {
        let finding = list(&findings["findings"]).iter().find(|of| of["id"] == id);
        let finding = finding.unwrap();
        let answer = ask(&reader, &place, question);
        let says = finding["says"].as_str().unwrap();
        let in_disagreements = answer.disagreements.iter().flat_map(|of| &of.positions);
        let shown = answer.our_findings.iter().any(|of| of.says == says)
            || in_disagreements.into_iter().any(|of| of.says == says);
        let left_out = answer.left_out.unwrap_or_default();
        if !shown && !left_out.contains(finding["about"].as_str().unwrap()) {
            missed.push(question);
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
    for question in [
        "What is the maximum number of vertices for an EditableMesh?",
        "How many currencies can I use with AnalyticsService:LogEconomyEvent()?",
    ] {
        assert!(
            !ask(&reader, &place, question).disagreements.is_empty(),
            "{question}"
        );
    }
}

/// What the reference has on a name is shown for any question with that name in it.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn a_name_in_a_question_is_always_answered_from_the_reference() {
    let (place, _, db) = snapshot();
    let reader = Reader::default();
    let names = strings(
        &db,
        "SELECT name || ' ' || record FROM symbol WHERE kind NOT IN ('math_operation', 'enum_item') AND name NOT GLOB '*[^A-Za-z0-9_.:]*' ORDER BY id",
    );
    let mut asked = 0;
    // Some of each kind, from all over the reference.
    for row in names.iter().step_by(names.len() / 200) {
        let (name, file) = row.split_once(' ').unwrap();
        let bare = name.rsplit([':', '.']).next().unwrap();
        let mut questions = vec![
            format!("Is `{name}` slow for my big zeppelin quest in Lisbon?"),
            format!("What does {name}() do?"),
            format!("How do I use `{bare}` in a script that runs on the server?"),
            format!("Can players change `{name}` while the game is running, and who sees it?"),
        ];
        let capitals = bare.chars().filter(char::is_ascii_uppercase).count();
        if name != bare || capitals > 1 {
            questions.push(format!(
                "Is {name} slow for my big zeppelin quest in Lisbon?"
            ));
        }
        if capitals > 1 {
            questions.push(format!(
                "is {bare} slow for my big zeppelin quest in Lisbon"
            ));
        }
        for (wording, question) in questions.iter().enumerate() {
            // What fails here must not print what the reference says: only where to look.
            let question = Question {
                question: question.clone(),
                from: None,
                snapshot: None,
            };
            let answer = reader.search(&place, &question).unwrap();
            let cost = tokens::count(&serde_json::to_string_pretty(&answer).unwrap());
            assert!(
                cost <= MOST_TOKENS,
                "{cost} tokens, wording {wording}, {file}"
            );
            let mut shown = answer
                .passages
                .iter()
                .filter_map(|of| of.look_up.as_deref());
            let of_name = |shown: &str| shown.rsplit([':', '.']).next() == Some(bare);
            assert!(shown.any(of_name), "no entry, wording {wording}, {file}");
            assert!(answer.status == Fits::Found, "wording {wording}, {file}");
            asked += 1;
        }
    }
    println!("{asked} questions with a name in them");
}

/// Check 8 on the real pages: what is only about the other side says so, and never goes first.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn real_pages_about_the_other_side_go_down_and_say_so() {
    let (place, _, _) = snapshot();
    let reader = Reader::default();
    let mut marked = 0;
    for (question, side) in [
        ("Can the client use HttpService requests?", Side::Client),
        ("Can the server read UserInputService?", Side::Server),
        (
            "How do I create a toolbar button in a published game?",
            Side::Game,
        ),
        ("Can the client use MemoryStoreService?", Side::Client),
        (
            "How do I show a loading screen from the server?",
            Side::Server,
        ),
        ("How do I add a widget window in a live game?", Side::Game),
    ] {
        let answer = ask(&reader, &place, question);
        let warned = |passage: &Found| {
            passage
                .careful
                .iter()
                .any(|line| line.contains("only names"))
        };
        assert!(!warned(&answer.passages[0]), "{question}");
        for passage in &answer.passages {
            let other = !passage.speaks_of.is_empty() && !passage.speaks_of.contains(&side);
            assert!(other || !warned(passage), "{question}: {}", passage.source);
            marked += usize::from(warned(passage));
        }
    }
    assert!(marked > 3, "{marked} passages were marked");
}

/// Check 9 on the real pages: whoever is shown the page with one side is shown the others, though
/// the question has other words than the disagreement.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn a_real_page_with_one_side_brings_the_others() {
    let (place, _, _) = snapshot();
    let reader = Reader::default();
    for (question, about) in [
        ("rigid accessory textures", "texture image"),
        ("tileable textures in Substance Designer", "texture image"),
        ("photogrammetry and UV mapping of furniture", "vertices"),
        (
            "Usage guide for assets: supported asset types and limits",
            "audio files",
        ),
        ("Economy dashboard charts", "currencies"),
        ("Anatomy of a module script", "require each other"),
        ("Growth limits for ads", "ad campaign"),
    ] {
        let answer = ask(&reader, &place, question);
        let mut shown = answer.disagreements.iter();
        let shown = shown.find(|shown| shown.about.contains(about));
        let shown = shown.unwrap_or_else(|| panic!("{question}"));
        assert!(shown.positions.len() > 1, "{question}");
    }
}

/// Everything a check finds in `script`, and how many uses it judged and didn't.
fn check(reference: &Reference, script: &str) -> (Vec<Finding>, u32, u32) {
    let mut all = Vec::new();
    let mut from = 0;
    loop {
        let checked = reference.check(script, KnownKind::default(), from).unwrap();
        all.extend(checked.findings);
        match checked.more {
            Some(more) => from = more.from as usize,
            None => return (all, checked.judged, checked.not_judged),
        }
    }
}

/// The Luau code blocks of a page, without what stands in front of each line of one in a list.
fn luau_blocks(page: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    // The fence it ends with, what stands before its lines, whether it is Luau, and its text.
    let mut open: Option<(&str, &str, bool, String)> = None;
    for line in page.split_inclusive('\n') {
        let text = line.trim_start_matches([' ', '\t']);
        let before = &line[..line.len() - text.len()];
        let fence = ["```", "~~~"].into_iter().find(|f| text.starts_with(f));
        match (&mut open, fence) {
            (Some((of, ..)), Some(fence)) if *of == fence => {
                let (_, _, is_luau, block) = open.take().unwrap();
                if is_luau {
                    blocks.push(block);
                }
            }
            (Some((_, before, _, block)), _) => {
                block.push_str(line.strip_prefix(*before).unwrap_or(line));
            }
            (None, Some(fence)) => {
                let language = text
                    .trim_start_matches(['`', '~'])
                    .split_whitespace()
                    .next();
                let language = language.unwrap_or_default().to_lowercase();
                let is_luau = ["lua", "luau"].contains(&&*language);
                open = Some((fence, before, is_luau, String::new()));
            }
            (None, None) => {}
        }
    }
    blocks
}

/// 2F, check 6: every Luau sample in the accepted sources. A builder has read each of these
/// mistakes: they are all about names that the pinned reference really doesn't have. A new one has
/// to be read before the number here changes.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn the_samples_have_only_the_mistakes_that_were_read() {
    let (place, _snapshot, db) = snapshot();
    let reference = Reader::default().open(&place).unwrap();
    assert!(reference.is_up_to_date(), "fetch it again first");
    let (mut judged, mut unsure) = (0, 0);
    let mut counts: BTreeMap<(Verdict, Reason), u32> = BTreeMap::new();
    let pages = strings(&db, "SELECT text FROM record ORDER BY id");
    let mut blocks: Vec<String> = pages.iter().flat_map(|page| luau_blocks(page)).collect();
    // What the reference says about an entry isn't in the text of its page.
    let entries = "SELECT coalesce(summary, '') || char(10) || coalesce(description, '')
        FROM symbol ORDER BY id";
    for entry in strings(&db, entries) {
        for block in luau_blocks(&entry) {
            if !blocks.contains(&block) {
                blocks.push(block);
            }
        }
    }
    for block in &blocks {
        let (findings, sure, not) = check(&reference, block);
        judged += sure;
        unsure += not;
        for finding in findings {
            let key = (finding.verdict, finding.reason);
            *counts.entry(key).or_default() += finding.times.unwrap_or(1);
        }
    }
    let blocks = blocks.len();
    println!("{blocks} blocks: {judged} uses judged, {unsure} not; {counts:?}");
    let mistakes: u32 = (counts.iter())
        .filter(|((verdict, _), _)| *verdict == Verdict::Mistake)
        .map(|(_, many)| many)
        .sum();
    assert_eq!((blocks, mistakes), (2082, 83));
    assert!(judged * 10 > (judged + unsure) * 6, "most uses are judged");
}

/// 2F, check 5: what Roblox's text says only works on one side. A builder has read each of these
/// sentences: all of them say so. A new one has to be read before the number here changes.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn only_the_sentences_about_a_side_that_were_read_count() {
    let (place, _snapshot, db) = snapshot();
    let reference = Reader::default().open(&place).unwrap();
    assert!(reference.is_up_to_date(), "fetch it again first");
    let members = "SELECT kind || ' ' || name FROM symbol
        WHERE kind IN ('class', 'property', 'event', 'method', 'callback') ORDER BY id";
    let mut found = 0;
    for entry in strings(&db, members) {
        let (kind, name) = entry.split_once(' ').unwrap();
        let script = match name.split_once(['.', ':']) {
            None => format!("game:GetService('{name}')"),
            Some((of, member)) if kind == "method" => {
                format!("local it: {of} = ...\nit:{member}()")
            }
            Some((of, member)) if kind == "event" => {
                format!("local it: {of} = ...\nprint(it.{member})")
            }
            Some((of, member)) => {
                format!("local it: {of} = ...\nprint(it.{member})\nit.{member} = 1")
            }
        };
        let (findings, ..) = check(&reference, &script);
        let mut sides = (findings.iter()).filter(|f| f.reason == Reason::MaybeWrongSide);
        if let Some(first) = sides.next() {
            assert!(first.roblox_says.is_some(), "{entry}");
            found += 1;
        }
    }
    println!("{found} entries only work on one side");
    assert_eq!(found, 124);
}

/// 2F, check 3: what is offered instead of something outdated. A builder has read each of these.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn only_the_replacements_that_were_read_are_offered() {
    let (place, _snapshot, db) = snapshot();
    let reference = Reader::default().open(&place).unwrap();
    assert!(reference.is_up_to_date(), "fetch it again first");
    let outdated = "SELECT s.kind || ' ' || s.name FROM symbol s
        JOIN engine_data t ON t.symbol = s.id AND t.field = 'tags'
            AND t.value LIKE '%\"Deprecated\"%'
        JOIN symbol e ON e.record = s.record AND e.position = 0
        WHERE s.kind != 'math_operation' ORDER BY s.id";
    let (mut asked, mut offered) = (0, 0);
    for entry in strings(&db, outdated) {
        let (kind, name) = entry.split_once(' ').unwrap();
        let script = match (kind, name.split_once(['.', ':'])) {
            ("class", _) => format!("Instance.new('{name}')"),
            ("enum", _) => format!("print(Enum.{name})"),
            ("function" | "constructor" | "constant", _) => format!("print({name})"),
            (_, Some((of, member))) if name.contains(':') => {
                format!("local it: {of} = ...\nit:{member}()")
            }
            (_, Some((of, member))) => format!("local it: {of} = ...\nprint(it.{member})"),
            _ => continue,
        };
        // The type above it can be outdated too.
        let line = script.lines().count() as u32;
        let (findings, ..) = check(&reference, &script);
        let mut findings = findings.into_iter();
        let Some(finding) = findings.find(|f| f.verdict == Verdict::Outdated && f.line == line)
        else {
            continue;
        };
        asked += 1;
        offered += u32::from(finding.right_name.is_some());
    }
    println!("{asked} outdated entries, {offered} with a name to use instead");
    // 10 more are only for Roblox's own scripts, which is a mistake.
    assert_eq!((asked, offered), (485, 200));
}

/// 2F, checks 1, 2 and 4: a name the reference has is never called a mistake where it belongs, and
/// the same one misspelled is never passed over. What only Roblox's own scripts may read is a
/// mistake as that, all of it and nothing else (check 5), unless a child can have its name.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn no_real_name_is_a_mistake_and_none_misspelled_is_missed() {
    let (place, _snapshot, db) = snapshot();
    let reference = Reader::default().open(&place).unwrap();
    let is_name = |name: &str| {
        !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !["and", "or", "not", "end", "nil"].contains(&name)
    };
    let mut every: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let of_objects = "SELECT name FROM symbol
        WHERE kind IN ('property', 'method', 'event', 'callback')
            AND id NOT LIKE '%/libraries/%' ORDER BY name";
    let of_types = "SELECT name FROM symbol
        WHERE kind IN ('function', 'constructor', 'constant')
            OR (kind = 'property' AND id LIKE '%/libraries/%') ORDER BY name";
    let of_enums = "SELECT 'Enum.' || e.name || '.' || i.name FROM symbol i JOIN symbol e
        ON e.record = i.record AND e.kind = 'enum' WHERE i.kind = 'enum_item' ORDER BY i.id";
    for (sql, by_type) in [(of_objects, true), (of_types, false), (of_enums, false)] {
        for full in strings(&db, sql) {
            let Some(at) = full.rfind(['.', ':']) else {
                continue;
            };
            let (owner, sign, name) = (&full[..at], &full[at..=at], &full[at + 1..]);
            if !is_name(name) || !owner.split('.').all(is_name) {
                continue;
            }
            let start = match by_type {
                true => format!("local it: {owner} = ...\n"),
                false => String::new(),
            };
            let on = if by_type { "it" } else { owner };
            let use_of = match sign {
                ":" => format!("{on}:{name}%()\n"),
                _ => format!("print({on}.{name}%)\n"),
            };
            every.entry(start).or_default().push(use_of);
        }
    }
    let security = "SELECT s.name || ' ' || e.value FROM symbol s
        JOIN engine_data e ON e.symbol = s.id AND e.field = 'security'
        JOIN engine_data t ON t.symbol = s.id AND t.field = 'tags'
            AND t.value NOT LIKE '%\"NotScriptable\"%'";
    let closed: BTreeSet<String> = (strings(&db, security).into_iter())
        .filter_map(|entry| {
            let (name, security) = entry.split_once(" {")?;
            let security: Value = serde_json::from_str(&format!("{{{security}")).unwrap();
            let open = ["None", "PluginSecurity", "LocalUserSecurity"];
            let is_open = open.contains(&security["read"].as_str().unwrap());
            (!is_open && !name.contains(' ')).then(|| name.to_string())
        })
        .collect();
    let (mut uses, mut judged, mut missed) = (0, 0, 0);
    let (mut wrong, mut not_for_scripts) = (Vec::new(), BTreeSet::new());
    for (start, lines) in &every {
        for lines in lines.chunks(200) {
            uses += lines.len();
            let right = start.clone() + &lines.concat().replace('%', "");
            let (findings, sure, _) = check(&reference, &right);
            judged += sure;
            for found in findings {
                if found.reason == Reason::NotForScripts {
                    // `local it: Widget = ...`
                    let owner = start.split([':', '=']).nth(1).unwrap_or_default().trim();
                    let name = found.written.trim_start_matches("it.");
                    not_for_scripts.insert(format!("{owner}.{name}"));
                } else if found.verdict == Verdict::Mistake {
                    wrong.push((found.written, found.reason));
                }
            }
            let misspelled = start.clone() + &lines.concat().replace('%', "Zq");
            let (findings, ..) = check(&reference, &misspelled);
            let found: BTreeSet<u32> = (findings.iter())
                .filter(|f| f.verdict != Verdict::Outdated)
                .flat_map(|f| f.also_on.iter().copied().chain([f.line]))
                .collect();
            missed += lines.len().saturating_sub(found.len());
        }
    }
    println!("{uses} real names, {judged} uses judged, {missed} misspelled ones missed");
    assert!(
        wrong.is_empty(),
        "{} called mistakes: {wrong:?}",
        wrong.len()
    );
    assert_eq!(not_for_scripts, closed);
    assert!(uses > 8_000, "{uses}");
    assert_eq!(missed, 0);
}

/// 2F, checks 1 and 2: a real name in the wrong place is never called made up. This one takes a
/// minute with `--release`, and many without.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn a_real_name_in_the_wrong_place_is_never_called_made_up() {
    let (place, _snapshot, db) = snapshot();
    let reference = Reader::default().open(&place).unwrap();
    let mut names: Vec<String> = strings(&db, "SELECT DISTINCT name FROM symbol")
        .iter()
        .map(|name| name.rsplit(['.', ':']).next().unwrap().to_string())
        .filter(|name| {
            name.starts_with(|c: char| c.is_ascii_alphabetic())
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !["and", "or", "not", "end", "nil"].contains(&&**name)
        })
        .collect();
    names.sort();
    names.dedup();
    let places = [
        "Instance.new('Folder'):%()",
        "workspace.ChildAdded:%()",
        "Vector3.zero:%()",
        "print(math.%)",
        "print(Enum.PartType.%)",
        "print(Enum.%)",
        "local it: Enum.% = nil",
        "local it: % = nil",
        "game:GetService('%')",
        "Instance.new('%')",
        "print(CFrame.%)",
        "%.new()",
    ];
    let mut counts: BTreeMap<(&str, String), usize> = BTreeMap::new();
    for place in places {
        for names in names.chunks(200) {
            let lines: Vec<String> = names.iter().map(|name| place.replace('%', name)).collect();
            let (findings, ..) = check(&reference, &lines.join("\n"));
            for finding in findings {
                let name = &names[finding.line as usize - 1];
                assert_ne!(finding.reason, Reason::MadeUp, "{place} with {name}");
                if finding.reason == Reason::Misplaced {
                    let says = &finding.says;
                    assert!(says.contains("elsewhere: `"), "{place} with {name}: {says}");
                }
                let key = (place, format!("{:?}", finding.reason));
                *counts.entry(key).or_default() += 1;
            }
        }
    }
    println!(
        "{} names in {} places: {counts:#?}",
        names.len(),
        places.len()
    );
}

/// 2F: names that BetterStudio saw working in real Studio and that the reference lacks.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn old_names_seen_working_in_studio_are_no_mistakes() {
    let (place, _snapshot, _db) = snapshot();
    let reference = Reader::default().open(&place).unwrap();
    for (script, expected) in [
        ("print(Enum.KeyCode.A:IsA('KeyCode'))", None),
        (
            "local h: Humanoid = ... h:SetClickToWalkEnabled(true)",
            None,
        ),
        ("local i: EnumItem = ... print(i:IsA('KeyCode'))", None),
        (
            "local i: Instance = ... i:SetClickToWalkEnabled(true)",
            Some((Reason::OnlyMentioned, "")),
        ),
        (
            "local p = RaycastParams.new() p.FilterType = Enum.RaycastFilterType.Blacklist",
            Some((Reason::OldName, "Enum.RaycastFilterType.Exclude")),
        ),
        (
            "game:GetService('Players').PlayerAdded:connect(print)",
            Some((Reason::OldName, "RBXScriptSignal:Connect")),
        ),
        // It can just as well be a child that is called that.
        (
            "workspace.Camera:MoveTo(Vector3.zero)",
            Some((Reason::MaybeChild, "")),
        ),
        // No script could read this one.
        (
            "print(workspace.streamingMinRadius)",
            Some((Reason::MaybeNotAllowed, "")),
        ),
        (
            "local p = Instance.new('Part') p.anchored = true",
            Some((Reason::OldName, "BasePart.Anchored")),
        ),
        // Seen only with BetterStudio's own tools, and nobody tried the other.
        (
            "print(Enum.PartType.Capsule)",
            Some((Reason::OnlyMentioned, "")),
        ),
        (
            "local a: AnimationTrack = ... a:play()",
            Some((Reason::MaybeOldName, "")),
        ),
        (
            "print(workspace:findfirstchild('A'))",
            Some((Reason::MadeUp, "")),
        ),
    ] {
        let (found, _, _) = check(&reference, script);
        let found: Vec<(Reason, &str)> = found
            .iter()
            .map(|found| {
                (
                    found.reason,
                    found.right_name.as_deref().unwrap_or_default(),
                )
            })
            .collect();
        assert_eq!(found, Vec::from_iter(expected), "{script}");
    }
}

/// As Studio showed them. When the pinned commits move, today's name can be gone.
#[test]
#[ignore = "needs the real knowledge snapshot"]
fn every_old_item_has_todays_name() {
    let (place, _snapshot, _db) = snapshot();
    let reference = Reader::default().open(&place).unwrap();
    for (of, old, today) in [
        ("AccessoryType", "TeeShirt", "TShirt"),
        ("AssetType", "TeeShirtAccessory", "TShirtAccessory"),
        ("AssetType", "TeeShirt", "TShirt"),
        ("AvatarAssetType", "TeeShirtAccessory", "TShirtAccessory"),
        ("Axis", "Back", "Z"),
        ("Axis", "Bottom", "Y"),
        ("Axis", "Front", "Z"),
        ("Axis", "Left", "X"),
        ("Axis", "Right", "X"),
        ("Axis", "Top", "Y"),
        ("ContextActionPriority", "Default", "Medium"),
        ("DomainType", "EXPERIENCE", "Experience"),
        ("DomainType", "OAUTH", "OAuth"),
        ("FluidForces", "Enabled", "Experimental"),
        ("FormFactor", "Block", "Brick"),
        ("InputType", "Action2", "NoInput"),
        ("InputType", "Action3", "NoInput"),
        ("InputType", "Action4", "NoInput"),
        ("KeyCode", "Touch", "TouchPosition"),
        ("KeyCode", "Unknown", "None"),
        ("Material", "Aluminum", "Foil"),
        ("RaycastFilterType", "Blacklist", "Exclude"),
        ("RaycastFilterType", "Whitelist", "Include"),
        ("SurfaceType", "Bumps", "Glue"),
        ("SurfaceType", "Spawn", "Smooth"),
    ] {
        let (found, _, _) = check(&reference, &format!("print(Enum.{of}.{old})"));
        assert_eq!(found.len(), 1, "{of}.{old}");
        assert_eq!(found[0].reason, Reason::OldName, "{of}.{old}");
        let expected = format!("Enum.{of}.{today}");
        assert_eq!(found[0].right_name.as_deref(), Some(&*expected));
    }
}
