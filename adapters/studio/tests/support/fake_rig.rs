//! The fake Studio's answer to the inspect_rig template (roadmap 2A): for each test rig, what the
//! template itself said of it in the plain `luau` program (`fixtures/rigs/readings/`), and "nothing
//! there" for any other path. No real Studio.
//!
//! Logs `luau inspect_rig`. `rig=<what>`: `ambiguous` (the path names two instances), `too_large`,
//! `not_edit` (it ran in another data model), `error` (the template failed halfway) and `garbled` (a
//! list whose numbers lead nowhere).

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

const READINGS: [&str; 18] = [
    reading!("broken-bone_misplaced"),
    reading!("broken-both_anchored"),
    reading!("broken-disabled"),
    reading!("broken-duplicate_joint"),
    reading!("broken-joined_to_itself"),
    reading!("broken-loop"),
    reading!("broken-missing_part"),
    reading!("broken-not_connected"),
    reading!("broken-part_outside"),
    reading!("broken-root_has_parent"),
    reading!("broken-same_name"),
    reading!("broken-two_parents"),
    reading!("broken-welded_together"),
    reading!("broken-wrong_parts"),
    reading!("character"),
    reading!("crate"),
    reading!("folder"),
    reading!("machine"),
];

impl Fake {
    fn rig(&self, what: &str) -> bool {
        self.options.rig.iter().any(|r| r == what)
    }

    pub fn inspect_rig(&mut self, code: &str) -> (bool, String) {
        let params = super::long_bracket_param(code).expect("the inspect_rig template's PARAMS");
        self.log("luau inspect_rig");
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
