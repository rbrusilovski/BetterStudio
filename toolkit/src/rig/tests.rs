//! The test rigs (`fixtures/rigs/`), as rig.inspect's own template read them in the plain `luau`
//! program, against the expected files; and small lists made here for what no test rig has.

use serde_json::{Value, json};

use super::*;
use expected::{differences, expected, file};

mod expected;

fn reading(name: &str) -> Rig {
    let read = file(&format!("readings/{name}.json"));
    let list: Vec<Instance> = serde_json::from_value(read["nodes"].clone()).unwrap();
    let primary = read["primary"].as_u64().map(|p| p as usize);
    describe(&list, read["container"] == true, primary).unwrap()
}

#[test]
fn the_character_and_the_machine_are_described_as_expected() {
    for name in ["character", "machine"] {
        let (rig, expected) = (reading(name), expected(name));
        assert_eq!(differences(&json!(rig), &expected), [""; 0], "{name}");
        assert!(rig.not_a_rig.is_none() && rig.animated_by[0].has_animator);
        assert!(rig.missing_body_parts.is_empty());
        let counts = &rig.counts;
        let count = counts.motor6d + counts.bone + counts.animation_constraint;
        assert_eq!(count, rig.joints.len());
    }
    let turn = &reading("machine").joints[0];
    let attachment = |end: &Option<End>| end.as_ref().unwrap().attachment.clone().unwrap();
    assert_eq!(attachment(&turn.parent), "Base.TurnRigAttachment");
    assert_eq!(attachment(&turn.child), "Dreh.Tisch.TurnRigAttachment");
}

#[test]
fn each_broken_rig_has_its_fault_and_no_other() {
    let expected = expected("broken");
    let rigs = expected["rigs"].as_object().unwrap();
    for (name, wants) in rigs {
        let rig = reading(&format!("broken-{name}"));
        assert_eq!(differences(&json!(rig), wants), [""; 0], "{name}");
        assert!(rig.faults.iter().any(|f| json!(f.kind) == json!(name)));
        assert!(rig.faults.iter().all(|f| !f.message.is_empty()));
    }
    // There is one for every fault.
    let all = schemars::schema_for!(FaultKind).to_value();
    assert_eq!(all["oneOf"].as_array().unwrap().len(), rigs.len());
}

#[test]
fn what_isnt_a_rig_says_so_plainly() {
    for name in ["crate", "folder"] {
        let rig = reading(name);
        assert_eq!(differences(&json!(rig), &expected(name)), [""; 0], "{name}");
        assert!(rig.joints.is_empty() && rig.faults.is_empty());
        let message = rig.not_a_rig.unwrap().message;
        assert!(message.starts_with("This isn't"), "{message}");
    }
}

/// The comparison itself must be able to fail.
#[test]
fn a_wrong_answer_differs_from_the_expected_file() {
    let good = json!(reading("character"));
    let changes: [fn(&mut Value); 4] = [
        |rig| rig["joints"][3]["type"] = json!("Bone"),
        |rig| rig["joints"][3]["child"]["path"] = json!("Head"),
        |rig| drop(rig["joints"].as_array_mut().unwrap().pop()),
        |rig| rig["is_rig"] = json!(false),
    ];
    for change in changes {
        let mut rig = good.clone();
        change(&mut rig);
        assert_eq!(differences(&rig, &expected("character")).len(), 1);
    }
}

/// A list as the template gives it, from JSON.
fn rig(list: Value) -> Rig {
    let list: Vec<Instance> = serde_json::from_value(list).unwrap();
    describe(&list, false, None).unwrap()
}

fn part(name: &str, anchored: bool) -> Value {
    json!({ "name": name, "class": "Part", "kind": "part", "parent": 1, "anchored": anchored })
}

fn joins(kind: &str, class: &str, a: usize, b: usize) -> Value {
    json!({
        "name": class, "class": class, "kind": kind, "parent": 1, "enabled": true,
        "rigid": class.starts_with("Weld"), "part1": a, "part2": b,
    })
}

fn motor(a: usize, b: usize) -> Value {
    joins("joint", "Motor6D", a, b)
}

/// A model with `rest` in it.
fn model(rest: Vec<Value>) -> Value {
    let mut list = vec![json!({ "name": "M", "class": "Model" })];
    list.extend(rest);
    json!(list)
}

fn kinds(rig: &Rig) -> Vec<FaultKind> {
    rig.faults.iter().map(|f| f.kind).collect()
}

/// Two parts and the joint from the first to the second, and `rest`.
fn two(rest: Vec<Value>) -> Rig {
    let mut list = vec![part("A", true), part("B", false), motor(2, 3)];
    list.extend(rest);
    rig(model(list))
}

#[test]
fn what_only_looks_wrong_isnt_called_that() {
    let fine: Vec<(&str, Vec<Value>)> = vec![
        ("nothing more", vec![]),
        ("an anchored part of its own", vec![part("C", true)]),
        (
            "a part welded on twice",
            vec![
                part("C", false),
                joins("link", "Weld", 3, 5),
                joins("link", "WeldConstraint", 3, 5),
            ],
        ),
        (
            "a hinge beside the joints",
            vec![
                part("C", false),
                motor(3, 5),
                joins("link", "HingeConstraint", 2, 5),
            ],
        ),
        (
            "a hat not put on yet",
            vec![
                json!({ "name": "Hat", "class": "Accessory", "parent": 1 }),
                json!({ "name": "Handle", "class": "Part", "kind": "part", "parent": 5 }),
            ],
        ),
        (
            "bones of two parts with the same name",
            vec![
                json!({ "name": "Tip", "class": "Bone", "kind": "bone", "parent": 2 }),
                json!({ "name": "Tip", "class": "Bone", "kind": "bone", "parent": 3 }),
            ],
        ),
        ("a weld that is off", {
            let mut weld = joins("link", "Weld", 2, 3);
            weld["enabled"] = json!(false);
            vec![weld]
        }),
    ];
    for (what, rest) in fine {
        assert_eq!(kinds(&two(rest)), [], "{what}");
    }
    // Welded to an anchored part outside, a part doesn't fall.
    let outside = json!({
        "name": "Workspace.Wall", "class": "Part", "kind": "part", "outside": true,
    });
    let held = vec![part("C", false), outside, joins("link", "Weld", 5, 6)];
    assert_eq!(kinds(&two(held)), []);
}

#[test]
fn faults_no_test_rig_has_are_found_too() {
    // The weld is through a third part.
    let through = two(vec![
        part("C", false),
        joins("link", "Weld", 2, 5),
        joins("link", "WeldConstraint", 5, 3),
    ]);
    assert_eq!(kinds(&through), [FaultKind::WeldedTogether]);
    assert_eq!(through.faults[0].joints, [0]);

    let bone =
        |parent: usize| json!({ "name": "Tip", "class": "Bone", "kind": "bone", "parent": parent });
    let twins = two(vec![bone(3), bone(5)]);
    assert_eq!(kinds(&twins), [FaultKind::SameName]);

    // An attachment in no part, and one that isn't there.
    let mut cut = joins("joint", "AnimationConstraint", 3, 3);
    cut["part2"] = Value::Null;
    cut["attachment2"] = json!(5);
    let holder = json!({ "name": "Lost", "class": "Attachment", "parent": 1 });
    let cut = two(vec![holder, cut]);
    assert_eq!(kinds(&cut), [FaultKind::MissingPart]);
    let child = cut.joints[1].child.as_ref().unwrap();
    assert_eq!(
        (child.path.as_str(), child.class_name.as_str()),
        ("Lost", "Attachment")
    );

    // A joint that is off joins nothing twice.
    let mut off = motor(2, 3);
    off["enabled"] = json!(false);
    assert_eq!(kinds(&two(vec![off])), [FaultKind::Disabled]);
}

#[test]
fn a_group_that_falls_off_is_one_fault_and_the_root_part_stays() {
    // The bigger half has no root part, so it is the one that is loose.
    let mut list = vec![
        json!({ "name": "Humanoid", "class": "Humanoid", "kind": "controller", "parent": 1, "rig_type": "R6" }),
        part("Torso", false),
        part("Head", false),
        part("HumanoidRootPart", false),
        motor(3, 4),
    ];
    list[4]["name"] = json!("Neck");
    let rig = rig(model(list));
    assert_eq!(kinds(&rig), [FaultKind::NotConnected]);
    assert_eq!(rig.faults[0].at[0].path, "Torso");
    // Three of seven are there: too few to call the others missing.
    assert!(rig.missing_body_parts.is_empty());
}

#[test]
fn parts_that_share_a_path_are_told_apart() {
    let rig = two(vec![part("B", true), motor(2, 5)]);
    let child = |n: usize| rig.joints[n].child.as_ref().unwrap().nth;
    assert_eq!((child(0), child(1)), (Some(1), Some(2)));
    assert!(kinds(&rig).contains(&FaultKind::SameName));
}

#[test]
fn a_model_that_holds_two_characters_isnt_one_rig() {
    let inside = |name: &str| json!({ "name": name, "class": "Model", "parent": 1 });
    let mind = |parent: usize| json!({ "name": "H", "class": "Humanoid", "kind": "controller", "parent": parent });
    let bone =
        |parent: usize| json!({ "name": "Tip", "class": "Bone", "kind": "bone", "parent": parent });
    let list = vec![inside("X"), inside("Y"), mind(2), mind(3), bone(2), bone(3)];
    let why = rig(model(list)).not_a_rig.unwrap();
    assert_eq!(why.reason, "holds_rigs");
    assert_eq!(why.rigs_inside.len(), 2);
}

#[test]
fn a_list_whose_numbers_lead_nowhere_is_refused() {
    let garbled = Err(NoAnswer::Garbled);
    let good = model(vec![part("A", true), part("B", false), motor(2, 3)]);
    for (i, key, value) in [
        (1, "parent", json!(9)),
        (1, "parent", json!(0)),
        (1, "parent", json!(2)),
        (1, "parent", Value::Null),
        (3, "part2", json!(0)),
        (3, "part1", json!(5)),
        (3, "attachment1", json!(5)),
    ] {
        let mut list = good.clone();
        list[i][key] = value;
        let list: Vec<Instance> = serde_json::from_value(list).unwrap();
        assert_eq!(describe(&list, false, None), garbled, "{i} {key}");
    }
    assert_eq!(describe(&[], false, None), garbled);
    let list: Vec<Instance> = serde_json::from_value(good).unwrap();
    assert_eq!(describe(&list, false, Some(9)), garbled);
}

/// As much as `rig.inspect` ever reads, in the shapes that are the hardest work.
#[test]
fn the_biggest_lists_are_no_trouble() {
    let most = 20_000;
    let half = most / 2;
    let mut chain: Vec<Value> = (0..half).map(|_| part("P", false)).collect();
    chain.extend((2..=half).map(|i| motor(i, i + 1)));
    chain.push(motor(half + 1, 2));
    assert_eq!(
        kinds(&rig(model(chain))),
        [FaultKind::Loop, FaultKind::SameName]
    );

    let bone = |i: usize| json!({ "name": "Bone", "class": "Bone", "kind": "bone", "parent": i });
    let deep: Vec<Value> = (1..most).map(bone).collect();
    let deep: Vec<Instance> = serde_json::from_value(model(deep)).unwrap();
    assert_eq!(describe(&deep, false, None), Err(NoAnswer::TooDeep));
}
