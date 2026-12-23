//! Compares a rig's answer with its file in `fixtures/rigs/`. Shared by the tests here and by the live
//! test in the Studio adapter, so it knows only JSON.

use serde_json::{Value, json};

/// The expected file `<name>.expected.json`.
pub fn expected(name: &str) -> Value {
    file(&format!("{name}.expected.json"))
}

/// A file of `fixtures/rigs/`.
pub fn file(name: &str) -> Value {
    // Both crates that use this are at different depths, so look upwards for it.
    let above = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors();
    let mut files = above.map(|folder| folder.join("fixtures/rigs").join(name));
    let file = files.find(|file| file.is_file());
    let file = file.unwrap_or_else(|| panic!("no fixtures/rigs/{name}"));
    serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap()
}

/// What `rig`, an answer as JSON, says that `expected` doesn't, or the other way round; empty when they
/// agree. `expected` is a rig's whole file, or for a broken rig its list of faults.
pub fn differences(rig: &Value, expected: &Value) -> Vec<String> {
    let mut wrong = Vec::new();
    let mut same = |what: &str, got: Value, wanted: Value| {
        if got != wanted {
            wrong.push(format!("{what}: got {got}, expected {wanted}"));
        }
    };
    if expected.is_array() {
        same("is_rig", rig["is_rig"].clone(), json!(true));
        same("faults", faults(rig), wanted(expected));
        return wrong;
    }
    same("is_rig", rig["is_rig"].clone(), expected["is_rig"].clone());
    if expected["is_rig"] == false {
        let why = &rig["not_a_rig"];
        same("reason", why["reason"].clone(), expected["reason"].clone());
        let holds = sorted(items(&expected["holds"]).cloned());
        same("rigs_inside", sorted(paths(&why["rigs_inside"])), holds);
        return wrong;
    }
    let joints = items(&rig["joints"]).map(|j| {
        json!([
            j["type"],
            j["name"],
            j["parent"]["path"],
            j["child"]["path"]
        ])
    });
    let listed = sorted(items(&expected["joints"]).cloned());
    same("joints", sorted(joints), listed);
    same("faults", faults(rig), wanted(&expected["faults"]));
    same(
        "roots",
        sorted(paths(&rig["roots"])),
        json!([expected["root"]]),
    );
    let by = &rig["animated_by"];
    let by_path = sorted(paths(by));
    same("animated_by", by_path, expected["animated_by"].clone());
    let rig_type = by[0]["rig_type"].clone();
    same("rig_type", rig_type, expected["rig_type"].clone());
    wrong
}

fn items(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array().into_iter().flatten()
}

fn paths(ends: &Value) -> impl Iterator<Item = Value> {
    items(ends).map(|end| end["path"].clone())
}

fn sorted(values: impl Iterator<Item = Value>) -> Value {
    let mut values: Vec<Value> = values.collect();
    values.sort_by_key(Value::to_string);
    json!(values)
}

/// The faults as the expected files write them.
fn faults(rig: &Value) -> Value {
    sorted(items(&rig["faults"]).map(|fault| {
        let name = |n: &Value| rig["joints"][n.as_u64().unwrap() as usize]["name"].clone();
        json!({
            "kind": fault["kind"],
            "joints": sorted(items(&fault["joints"]).map(name)),
            "at": sorted(paths(&fault["at"])),
        })
    }))
}

fn wanted(faults: &Value) -> Value {
    sorted(items(faults).map(|fault| {
        json!({
            "kind": fault["kind"],
            "joints": sorted(items(&fault["joints"]).cloned()),
            "at": sorted(items(&fault["at"]).cloned()),
        })
    }))
}
