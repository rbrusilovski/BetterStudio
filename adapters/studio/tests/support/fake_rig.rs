//! The fake Studio's answer to the inspect_rig template (roadmap 2A): for each test rig, what the
//! template itself said of it in the plain `luau` program (`fixtures/rigs/readings/`), and "nothing
//! there" for any other path. No real Studio.
//!
//! Logs `luau inspect_rig`. `rig=<what>`: `ambiguous` (the path names two instances), `too_large`,
//! `too_long` (its list would take too much), `not_edit` (it ran in another data model), `error` (the
//! template failed halfway), `garbled` (a list whose numbers lead nowhere) and `huge` (as many joints
//! as fit, each welded too).

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::Fake;

macro_rules! reading {
    ($name:literal) => {
        include_str!(concat!(
            "../../../../fixtures/rigs/readings/",
            $name,
            ".json"
        ))
    };
}

const READINGS: [&str; 20] = [
    reading!("broken-bone_misplaced"),
    reading!("broken-both_anchored"),
    reading!("broken-disabled"),
    reading!("broken-duplicate_joint"),
    reading!("broken-joined_to_itself"),
    reading!("broken-loop"),
    reading!("broken-missing_joint"),
    reading!("broken-missing_part"),
    reading!("broken-not_connected"),
    reading!("broken-part_outside"),
    reading!("broken-root_has_parent"),
    reading!("broken-same_name"),
    reading!("broken-two_parents"),
    reading!("broken-welded_together"),
    reading!("broken-wrong_parts"),
    reading!("broken-wrong_rig_type"),
    reading!("character"),
    reading!("crate"),
    reading!("folder"),
    reading!("machine"),
];

/// The settings a template reads: each word after `params.`, comments aside.
fn settings_read(code: &str) -> BTreeSet<&str> {
    let lines = code
        .lines()
        .filter(|line| !line.trim_start().starts_with("--"));
    let reads = lines.flat_map(|line| line.split("params.").skip(1));
    let word = |c: char| c != '_' && !c.is_ascii_alphanumeric();
    reads.filter_map(|rest| rest.split(word).next()).collect()
}

/// A chain of 6,600 parts, each joined and welded to the next.
fn huge() -> Value {
    let most = 6_600;
    let mut list = vec![json!({ "name": "Rig", "class": "Model" })];
    list.extend(
        (0..most).map(
            |i| json!({ "name": format!("P{i}"), "class": "Part", "kind": "part", "parent": 1 }),
        ),
    );
    for (class, kind) in [("Motor6D", "joint"), ("Weld", "link")] {
        list.extend((2..=most).map(|i| {
            json!({
                "name": class, "class": class, "kind": kind, "parent": 1, "enabled": true,
                "rigid": kind == "link", "part1": i, "part2": i + 1,
            })
        }));
    }
    json!(list)
}

impl Fake {
    fn rig(&self, what: &str) -> bool {
        self.options.rig.iter().any(|r| r == what)
    }

    pub fn inspect_rig(&mut self, code: &str) -> (bool, String) {
        let params = super::long_bracket_param(code).expect("the inspect_rig template's PARAMS");
        self.log("luau inspect_rig");
        // Real Luau would fail on a setting that wasn't sent.
        let sent: BTreeSet<&str> = params.as_object().unwrap().keys().map(|k| &**k).collect();
        assert_eq!(sent, settings_read(code), "sent, and read by the template");
        let readings = READINGS.iter().map(|r| serde_json::from_str::<Value>(r));
        let mut readings = readings.map(|r| r.expect("a reading"));
        let mut out = readings
            .find(|r| r["found"][0]["path"] == params["path"])
            .unwrap_or_else(|| {
                json!({ "template": "inspect_rig/1", "place_id": 0, "is_edit": true, "found": [] })
            });
        out["place_name"] = json!(self.place_name());
        if self.options.cloud {
            out["place_id"] = json!(123_456_789);
        }
        let mut without_nodes = |key: &str, value: Value| {
            out.as_object_mut().unwrap().remove("nodes");
            out[key] = value;
        };
        if self.rig("ambiguous") {
            let twin = json!({ "path": params["path"], "class_name": "Model" });
            without_nodes("found", json!([twin, twin]));
        }
        if self.rig("too_large") {
            without_nodes("instances", json!(20_001));
        }
        if self.rig("too_long") {
            without_nodes("too_long", json!(true));
        }
        if self.rig("huge") {
            without_nodes("nodes", huge());
        }
        if self.rig("error") {
            without_nodes("error", json!("The fake Studio can't read this"));
        }
        if self.rig("not_edit") {
            out["is_edit"] = json!(false);
        }
        if self.rig("garbled") {
            out["nodes"][1]["parent"] = json!(999);
        }
        (false, out.to_string())
    }
}
