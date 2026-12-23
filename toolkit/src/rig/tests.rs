//! The test rigs (`fixtures/rigs/`), as rig.inspect's own template read them in the plain `luau`
//! program, against the expected files; and small lists made here for what no test rig has.

use serde_json::{Value, json};

use super::*;
use expected::{differences, expected, file};

mod cases;
mod expected;

fn reading(name: &str) -> Rig {
    let read = file(&format!("readings/{name}.json"));
    let list: Vec<Instance> = serde_json::from_value(read["nodes"].clone()).unwrap();
    let primary = read["primary"].as_u64().map(|p| p as usize);
    let listing = Listing::new(list, read["container"] == true, primary);
    listing.unwrap().describe().unwrap()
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
    // There is one for every fault, except the one that the next test makes.
    let all = schemars::schema_for!(FaultKind).to_value();
    let mut without = all["oneOf"].as_array().unwrap().clone();
    without.retain(|kind| !rigs.contains_key(kind["const"].as_str().unwrap()));
    assert_eq!(without.len(), 1, "{without:?}");
    assert_eq!(without[0]["const"], "bone_misplaced");
}

/// Real Studio stops a script that puts a bone in a folder (seen 2026-12-23), so no test rig has one.
/// A saved place may still hold one; nobody has seen that.
#[test]
fn a_bone_in_a_folder_is_misplaced() {
    let bone_in = |class: &str| {
        let holder = json!({ "name": "Bones", "class": class, "parent": 3 });
        let bone = json!({ "name": "Finger", "class": "Bone", "kind": "bone", "parent": 5 });
        json!(two(vec![holder, bone]))
    };
    let fault =
        json!([{ "kind": "bone_misplaced", "joints": ["Finger"], "at": ["B.Bones.Finger"] }]);
    assert_eq!(differences(&bone_in("Folder"), &fault), [""; 0]);
    assert_eq!(differences(&bone_in("Attachment"), &json!([])), [""; 0]);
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

fn listing(list: Value, primary: Option<usize>) -> Option<Listing> {
    Listing::new(serde_json::from_value(list).unwrap(), false, primary)
}

/// A list as the template gives it, from JSON.
fn rig(list: Value) -> Rig {
    listing(list, None).unwrap().describe().unwrap()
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
        assert_eq!(listing(list, None), None, "{i} {key}");
    }
    assert_eq!(listing(json!([]), None), None);
    assert_eq!(listing(good, Some(9)), None);
}

/// A standard body, written out here on its own: `(part, joint, the part it is on)`.
const R6_BODY: [(&str, &str, &str); 6] = [
    ("Torso", "RootJoint", "HumanoidRootPart"),
    ("Head", "Neck", "Torso"),
    ("Left Arm", "Left Shoulder", "Torso"),
    ("Right Arm", "Right Shoulder", "Torso"),
    ("Left Leg", "Left Hip", "Torso"),
    ("Right Leg", "Right Hip", "Torso"),
];
const R15_BODY: [(&str, &str, &str); 15] = [
    ("LowerTorso", "Root", "HumanoidRootPart"),
    ("UpperTorso", "Waist", "LowerTorso"),
    ("Head", "Neck", "UpperTorso"),
    ("LeftUpperArm", "LeftShoulder", "UpperTorso"),
    ("LeftLowerArm", "LeftElbow", "LeftUpperArm"),
    ("LeftHand", "LeftWrist", "LeftLowerArm"),
    ("RightUpperArm", "RightShoulder", "UpperTorso"),
    ("RightLowerArm", "RightElbow", "RightUpperArm"),
    ("RightHand", "RightWrist", "RightLowerArm"),
    ("LeftUpperLeg", "LeftHip", "LowerTorso"),
    ("LeftLowerLeg", "LeftKnee", "LeftUpperLeg"),
    ("LeftFoot", "LeftAnkle", "LeftLowerLeg"),
    ("RightUpperLeg", "RightHip", "LowerTorso"),
    ("RightLowerLeg", "RightKnee", "RightUpperLeg"),
    ("RightFoot", "RightAnkle", "RightLowerLeg"),
];

/// Adds a character inside the instance `within`, with each joint of its body in the classes
/// `held_by` gives, and one more link for each class after the first.
fn add_character(
    list: &mut Vec<Value>,
    within: usize,
    rig_type: &str,
    body: &[(&str, &str, &str)],
    held_by: impl Fn(&str) -> Vec<&'static str>,
) {
    list.push(json!({
        "name": "Humanoid", "class": "Humanoid", "kind": "controller", "parent": within,
        "rig_type": rig_type,
    }));
    let mut place = std::collections::HashMap::from([("HumanoidRootPart", list.len() + 1)]);
    let mut root = part("HumanoidRootPart", false);
    root["parent"] = json!(within);
    list.push(root);
    for (name, joint, on) in body {
        let mut limb = part(name, false);
        limb["parent"] = json!(within);
        list.push(limb);
        let limb = list.len();
        place.insert(name, limb);
        for class in held_by(joint) {
            let is_joint = ["Motor6D", "AnimationConstraint"].contains(&class);
            let kind = if is_joint { "joint" } else { "link" };
            let mut held = joins(kind, class, place[on], limb);
            held["name"] = json!(joint);
            held["parent"] = json!(limb);
            list.push(held);
        }
    }
}

fn character(
    rig_type: &str,
    body: &[(&str, &str, &str)],
    held_by: impl Fn(&str) -> Vec<&'static str>,
) -> Vec<Value> {
    let mut list = vec![json!({ "name": "Rig", "class": "Model" })];
    add_character(&mut list, 1, rig_type, body, held_by);
    list
}

fn at(fault: &Fault) -> Vec<&str> {
    fault.at.iter().map(|end| end.path.as_str()).collect()
}

/// Both bodies, with the older joints and with the newer ones, which have a ball socket beside each.
#[test]
fn sound_characters_have_no_fault() {
    for (rig_type, body) in [("R6", &R6_BODY[..]), ("R15", &R15_BODY[..])] {
        for classes in [
            vec!["Motor6D"],
            vec!["AnimationConstraint", "BallSocketConstraint"],
        ] {
            let sound = rig(json!(character(rig_type, body, |_| classes.clone())));
            assert_eq!(kinds(&sound), [], "{rig_type} {classes:?}");
            assert_eq!(sound.joints.len(), body.len());
            assert_eq!(sound.roots.len(), 1);
            assert!(sound.missing_body_parts.is_empty());
        }
    }
}

#[test]
fn a_missing_joint_is_named_whatever_else_holds_the_limb() {
    for (rig_type, body) in [("R6", &R6_BODY[..]), ("R15", &R15_BODY[..])] {
        for (child, gone, parent) in body {
            for instead in ["BallSocketConstraint", "WeldConstraint"] {
                let held_by = |joint: &str| vec![if joint == *gone { instead } else { "Motor6D" }];
                let broken = rig(json!(character(rig_type, body, held_by)));
                assert_eq!(
                    kinds(&broken),
                    [FaultKind::MissingJoint],
                    "{gone} {instead}"
                );
                assert_eq!(at(&broken.faults[0]), [*parent, *child]);
            }
            // With nothing in its place, the limb falls off as well.
            let held_by = |joint: &str| {
                if joint == *gone {
                    vec![]
                } else {
                    vec!["Motor6D"]
                }
            };
            let broken = rig(json!(character(rig_type, body, held_by)));
            let both = [FaultKind::MissingJoint, FaultKind::NotConnected];
            assert_eq!(kinds(&broken), both, "{gone}");
        }
    }
}

#[test]
fn a_character_with_one_joint_changed_has_that_fault() {
    for (rig_type, body) in [("R6", &R6_BODY[..]), ("R15", &R15_BODY[..])] {
        let sound = character(rig_type, body, |_| vec!["Motor6D"]);
        let place = |name: &str| sound.iter().position(|one| one["name"] == name).unwrap();
        for (_, joint, on) in body {
            // Its two sides swapped.
            let mut swapped = sound.clone();
            let motor = &mut swapped[place(joint)];
            (motor["part1"], motor["part2"]) = (motor["part2"].clone(), motor["part1"].clone());
            let kind = match *on {
                "HumanoidRootPart" => FaultKind::RootHasParent,
                _ => FaultKind::WrongParts,
            };
            assert!(kinds(&rig(json!(swapped))).contains(&kind), "{joint}");

            // Another joint's name.
            let mut misnamed = sound.clone();
            let other = if *joint == "Neck" { body[0].1 } else { "Neck" };
            misnamed[place(joint)]["name"] = json!(other);
            assert_eq!(
                kinds(&rig(json!(misnamed))),
                [FaultKind::WrongParts],
                "{joint}"
            );

            // A name of its own is fine.
            let mut renamed = sound.clone();
            renamed[place(joint)]["name"] = json!("Motor");
            assert_eq!(kinds(&rig(json!(renamed))), [], "{joint}");
        }
    }
    // The left hand on the right arm.
    let mut list = character("R15", &R15_BODY, |_| vec!["Motor6D"]);
    let place = |name: &str| list.iter().position(|one| one["name"] == name).unwrap();
    let (wrist, arm) = (place("LeftWrist"), place("RightLowerArm"));
    list[wrist]["part1"] = json!(arm + 1);
    let both = [FaultKind::WrongParts, FaultKind::MissingJoint];
    assert_eq!(kinds(&rig(json!(list))), both);
}

/// A joint through a part of the character's own moves the limb too, and so does one to a part that
/// is welded to it.
#[test]
fn an_extra_part_between_two_standard_ones_is_no_missing_joint() {
    for (rig_type, body) in [("R6", &R6_BODY[..]), ("R15", &R15_BODY[..])] {
        for (child, joint, parent) in body {
            for (first, second, is_joined) in [
                ("Motor6D", "Motor6D", true),
                ("Motor6D", "Weld", true),
                ("Weld", "AnimationConstraint", true),
                ("Weld", "WeldConstraint", false),
                ("Motor6D", "BallSocketConstraint", false),
            ] {
                let held_by = |j: &str| if j == *joint { vec![] } else { vec!["Motor6D"] };
                let mut list = character(rig_type, body, held_by);
                let place = |name: &str| list.iter().position(|o| o["name"] == name).unwrap() + 1;
                let (from, to) = (place(parent), place(child));
                list.push(part("Extra", false));
                let extra = list.len();
                for (class, a, b) in [(first, from, extra), (second, extra, to)] {
                    let is_joint = ["Motor6D", "AnimationConstraint"].contains(&class);
                    let kind = if is_joint { "joint" } else { "link" };
                    list.push(joins(kind, class, a, b));
                }
                let kinds = kinds(&rig(json!(list)));
                let missing = kinds.contains(&FaultKind::MissingJoint);
                assert_eq!(missing, !is_joined, "{joint} {first} {second}: {kinds:?}");
                assert!(!is_joined || kinds.is_empty(), "{joint}: {kinds:?}");
            }
        }
    }
}

#[test]
fn a_body_without_a_humanoid_is_checked_too() {
    for instead in ["Motor6D", "BallSocketConstraint"] {
        let held_by = |joint: &str| {
            vec![if joint == "LeftElbow" {
                instead
            } else {
                "Motor6D"
            }]
        };
        let mut list = character("R15", &R15_BODY, held_by);
        let wanted = match instead {
            "Motor6D" => vec![],
            _ => vec![FaultKind::MissingJoint],
        };
        // Moved by an AnimationController, or by nothing: then it is only a thing with no meaning.
        for class in ["AnimationController", "Configuration"] {
            let mut mind = json!({ "name": class, "class": class, "parent": 1 });
            if class == "AnimationController" {
                mind["kind"] = json!("controller");
            }
            list[1] = mind;
            assert_eq!(kinds(&rig(json!(list))), wanted, "{class} {instead}");
        }
    }
}

/// Only the joint of that body and between those parts says why a limb has none.
#[test]
fn a_joint_elsewhere_doesnt_hide_a_missing_one() {
    let held_by = |joint: &str| vec![if joint == "Neck" { "Weld" } else { "Motor6D" }];
    let sound = character("R6", &R6_BODY, held_by);
    let has = |more: Vec<Value>| {
        let mut list = sound.clone();
        list.extend(more);
        kinds(&rig(json!(list))).contains(&FaultKind::MissingJoint)
    };
    let place = |name: &str| sound.iter().position(|one| one["name"] == name).unwrap() + 1;
    let next = sound.len() + 1;
    let neck = |a: Option<usize>, b: Option<usize>, enabled: bool| {
        let mut neck = motor(1, 1);
        (neck["part1"], neck["part2"]) = (json!(a), json!(b));
        (neck["name"], neck["enabled"]) = (json!("Neck"), json!(enabled));
        neck
    };
    let bone = |i| json!({ "name": "Neck", "class": "Bone", "kind": "bone", "parent": i });
    let torso = place("Torso");
    assert!(has(vec![]));
    assert!(has(vec![bone(torso), bone(torso)]), "two bones named Neck");
    let elsewhere = neck(Some(torso), Some(next), false);
    assert!(
        has(vec![part("Cape", false), elsewhere]),
        "a Neck that is off"
    );
    let elsewhere = neck(None, Some(next), true);
    assert!(
        has(vec![part("Cape", false), elsewhere]),
        "a Neck with no part"
    );
    // These are the joint itself, and have a fault of their own.
    assert!(!has(vec![neck(Some(torso), Some(place("Head")), false)]));
    assert!(!has(vec![neck(None, Some(place("Head")), true)]));
}

#[test]
fn a_weld_against_one_joint_of_a_ring_names_that_joint() {
    let joints = [(2, 3), (3, 4), (4, 2)];
    for (n, (a, b)) in joints.into_iter().enumerate() {
        let mut list = vec![part("A", true), part("B", false), part("C", false)];
        list.extend(joints.map(|(a, b)| motor(a, b)));
        list.push(joins("link", "Weld", a, b));
        let ring = rig(model(list));
        let welded = |f: &&Fault| f.kind == FaultKind::WeldedTogether;
        let fault = ring.faults.iter().find(welded).unwrap();
        assert_eq!(fault.joints, [n]);
    }
}

/// A pet's or a puppet's own neck isn't the character's, wherever it is in the list.
#[test]
fn a_joint_of_something_carried_doesnt_hide_a_missing_one() {
    let instead = |joint: &str| vec![if joint == "Neck" { "Weld" } else { "Motor6D" }];
    let add_pet = |list: &mut Vec<Value>, straight: bool| {
        list.push(holder("Model", "Pet", 1));
        let pet = list.len();
        list.push(within(part("Torso", false), pet));
        list.push(within(part("Head", false), pet));
        list.push(within(part("Stick", false), pet));
        if straight {
            list.push(motor(pet + 1, pet + 2));
        } else {
            list.extend([motor(pet + 1, pet + 3), motor(pet + 3, pet + 2)]);
        }
    };
    for straight in [true, false] {
        for is_first in [true, false] {
            for (held_by, wants) in [
                (&instead as &dyn Fn(&str) -> _, vec!["Torso", "Head"]),
                (&|_: &str| vec!["Motor6D"], vec![]),
            ] {
                let mut list = vec![json!({ "name": "Rig", "class": "Model" })];
                if is_first {
                    add_pet(&mut list, straight);
                }
                add_character(&mut list, 1, "R6", &R6_BODY, held_by);
                if !is_first {
                    add_pet(&mut list, straight);
                }
                let rig = rig(json!(list));
                let mut missing = rig.faults.iter();
                let missing = missing.find(|f| f.kind == FaultKind::MissingJoint);
                assert_eq!(missing.map_or(vec![], at), wants, "{straight} {is_first}");
            }
        }
    }
}

/// An `AnimationController` in a part leaves that part on its body, and makes no second character.
#[test]
fn a_controller_in_a_body_part_doesnt_cut_it_off() {
    let instead = |joint: &str| vec![if joint == "Neck" { "Weld" } else { "Motor6D" }];
    let mut list = character("R6", &R6_BODY, instead);
    let head = list.iter().position(|one| one["name"] == "Head").unwrap() + 1;
    list.push(json!({
        "name": "Face", "class": "AnimationController", "kind": "controller", "parent": head,
    }));
    let alone = rig(json!(list));
    assert_eq!(kinds(&alone), [FaultKind::MissingJoint]);
    assert_eq!(at(&alone.faults[0]), ["Torso", "Head"]);

    let mut wrapped = vec![holder("Model", "Wrapper", 1)];
    wrapped[0]["parent"] = Value::Null;
    for mut one in list {
        for key in ["parent", "part1", "part2"] {
            if let Some(i) = one[key].as_u64() {
                one[key] = json!(i + 1);
            }
        }
        wrapped.push(one);
    }
    wrapped[1]["parent"] = json!(1);
    let wrapped = rig(json!(wrapped));
    assert!(wrapped.is_rig, "{wrapped:?}");
    assert_eq!(kinds(&wrapped), [FaultKind::MissingJoint]);
}

#[test]
fn a_body_that_isnt_its_humanoids_is_said_and_still_checked() {
    for (says, body) in [("R15", &R6_BODY[..]), ("R6", &R15_BODY[..])] {
        let mixed = rig(json!(character(says, body, |_| vec!["Motor6D"])));
        assert_eq!(kinds(&mixed), [FaultKind::WrongRigType]);
        assert_eq!(at(&mixed.faults[0]), ["Humanoid"]);
        let held_by = |joint: &str| {
            if joint == "Neck" {
                vec!["Weld"]
            } else {
                vec!["Motor6D"]
            }
        };
        let mixed = rig(json!(character(says, body, held_by)));
        let both = [FaultKind::MissingJoint, FaultKind::WrongRigType];
        assert_eq!(kinds(&mixed), both);
    }
}

/// A new Humanoid says R6, whatever body it is in.
#[test]
fn a_creature_of_its_own_isnt_held_to_a_standard_body() {
    let creature = [
        ("Head", "Neck", "HumanoidRootPart"),
        ("Jaw", "JawJoint", "Head"),
        ("Tail", "TailJoint", "HumanoidRootPart"),
    ];
    let creature = rig(json!(character("R6", &creature, |_| vec!["Motor6D"])));
    assert_eq!(kinds(&creature), []);
    // One with most of the body, but no torso.
    let mut limbs = R6_BODY[1..].to_vec();
    for limb in &mut limbs {
        limb.2 = "HumanoidRootPart";
    }
    let limbs = rig(json!(character("R6", &limbs, |_| vec!["Motor6D"])));
    assert_eq!(kinds(&limbs), []);
    assert_eq!(limbs.missing_body_parts, ["Torso"]);
}

#[test]
fn a_character_in_a_plain_model_is_checked_and_so_is_a_rider() {
    let instead = |joint: &str| vec![if joint == "Neck" { "Weld" } else { "Motor6D" }];
    let mut list = vec![
        json!({ "name": "Wrapper", "class": "Model" }),
        json!({ "name": "Rig", "class": "Model", "parent": 1 }),
    ];
    add_character(&mut list, 2, "R6", &R6_BODY, instead);
    let wrapped = rig(json!(list));
    assert_eq!(kinds(&wrapped), [FaultKind::MissingJoint]);
    assert_eq!(at(&wrapped.faults[0]), ["Rig.Torso", "Rig.Head"]);

    // A rider inside a character, held by a joint to its root part.
    let mut list = character("R15", &R15_BODY, |_| vec!["Motor6D"]);
    list.push(json!({ "name": "Rider", "class": "Model", "parent": 1 }));
    let rider = list.len();
    add_character(&mut list, rider, "R6", &R6_BODY, instead);
    // The horse's own root part, and the rider's.
    list.push(motor(3, rider + 2));
    let ridden = rig(json!(list));
    let kinds = kinds(&ridden);
    assert!(kinds.contains(&FaultKind::MissingJoint), "{kinds:?}");
    assert!(!kinds.contains(&FaultKind::RootHasParent), "{kinds:?}");
    assert!(!kinds.contains(&FaultKind::WrongParts), "{kinds:?}");
}

fn inside(list: Vec<Value>) -> NotARig {
    let listing = Listing::new(serde_json::from_value(json!(list)).unwrap(), true, None);
    listing.unwrap().describe().unwrap().not_a_rig.unwrap()
}

fn names(inside: &NotARig) -> Vec<&str> {
    let ends = inside.rigs_inside.iter();
    ends.map(|end| end.path.as_str()).collect()
}

fn holder(class: &str, name: &str, parent: usize) -> Value {
    json!({ "name": name, "class": class, "parent": parent })
}

fn within(mut one: Value, parent: usize) -> Value {
    one["parent"] = json!(parent);
    one
}

/// A car: a chassis, and a wheel in a model of its own that turns by itself and is held by `held_by`.
fn add_car(list: &mut Vec<Value>, name: &str, parent: usize, held_by: Value) {
    let car = list.len() + 1;
    list.extend([
        holder("Model", name, parent),
        within(part("Chassis", false), car),
        holder("Model", "Wheel", car),
        within(part("Tyre", false), car + 2),
        within(part("Cap", false), car + 2),
        within(motor(car + 3, car + 4), car + 2),
    ]);
    let mut held_by = within(held_by, car + 2);
    (held_by["part1"], held_by["part2"]) = (json!(car + 1), json!(car + 3));
    list.push(held_by);
}

#[test]
fn a_folder_names_each_whole_rig_and_no_group_of_them() {
    let top = || json!({ "name": "All", "class": "Folder" });
    let hinge = || joins("link", "HingeConstraint", 1, 1);
    for held_by in [motor(1, 1), hinge()] {
        // Straight in the folder, and in a model that only groups them, with a character.
        let mut list = vec![top()];
        add_car(&mut list, "Car", 1, held_by.clone());
        list.push(holder("Model", "Map", 1));
        let map = list.len();
        for name in ["Red", "Blue", "Green"] {
            add_car(&mut list, name, map, held_by.clone());
        }
        let cars = ["Car", "Map.Red", "Map.Blue", "Map.Green"];
        assert_eq!(names(&inside(list.clone())), cars);
        list.push(holder("Model", "Rig", map));
        let rig = list.len();
        add_character(&mut list, rig, "R6", &R6_BODY, |_| vec!["Motor6D"]);
        let inside = inside(list);
        assert_eq!(names(&inside), [&cars[..], &["Map.Rig"]].concat());
        assert_eq!(inside.more_rigs, None);
    }
    // One without a model of its own.
    let loose = vec![top(), part("Loose", false), within(motor(2, 2), 2)];
    assert_eq!(names(&inside(loose)), ["Loose"]);
}

/// What reaches past a rig doesn't split it: a hitch, by a joint or a link, wherever it is in the list.
#[test]
fn a_hitch_leaves_the_truck_and_its_trailer_whole() {
    for hitch in [motor(1, 1), joins("link", "RopeConstraint", 1, 1)] {
        for is_first in [true, false] {
            let mut list = vec![json!({ "name": "All", "class": "Folder" })];
            let mut hitch = within(hitch.clone(), 1);
            let start = if is_first { 3 } else { 2 };
            (hitch["part1"], hitch["part2"]) = (json!(start + 1), json!(start + 8));
            if is_first {
                list.push(hitch.clone());
            }
            for name in ["Truck", "Trailer"] {
                add_car(&mut list, name, 1, joins("link", "HingeConstraint", 1, 1));
            }
            if !is_first {
                list.push(hitch);
            }
            assert_eq!(names(&inside(list)), ["Truck", "Trailer"]);
        }
    }
    // In a model with a part of their own, they can be one machine. It is named, and not what is in it.
    let mut list = vec![
        json!({ "name": "All", "class": "Folder" }),
        holder("Model", "Map", 1),
        within(part("Floor", true), 2),
    ];
    for name in ["Red", "Blue"] {
        let chassis = list.len() + 2;
        add_car(&mut list, name, 2, motor(1, 1));
        list.push(within(joins("link", "Weld", 3, chassis), 2));
    }
    add_car(&mut list, "Loose", 2, motor(1, 1));
    assert_eq!(names(&inside(list.clone())), ["Map"]);
    // Inspected, it says what it may be.
    list.remove(0);
    for one in &mut list {
        for key in ["parent", "part1", "part2"] {
            if let Some(i) = one[key].as_u64() {
                one[key] = json!(i - 1);
            }
        }
    }
    list[0]["parent"] = Value::Null;
    let map = rig(json!(list));
    assert!(map.is_rig && map.may_be_several.is_some());
}

/// A model that groups machines can't be told from one machine, so the answer says that it may be.
#[test]
fn a_model_that_may_hold_several_rigs_says_so() {
    let cars = |held_by: Value| {
        let mut list = vec![json!({ "name": "Garage", "class": "Model" })];
        for name in ["Red", "Blue", "Green"] {
            add_car(&mut list, name, 1, held_by.clone());
        }
        list
    };
    let garage = rig(json!(cars(motor(1, 1))));
    assert!(garage.may_be_several.is_some());
    // It may also be one that came apart, so that is still said.
    let apart = |f: &&FaultKind| **f == FaultKind::NotConnected;
    assert_eq!(kinds(&garage).iter().filter(apart).count(), 2);

    // Machines that differ, held by the ground, so that there is no fault.
    let machine = |list: &mut Vec<Value>, name: &str| {
        list.push(holder("Model", name, 1));
        let own = list.len();
        list.push(within(part(&format!("{name}Base"), true), own));
        list.push(within(part(&format!("{name}Arm"), false), own));
        list.push(within(motor(own + 1, own + 2), own));
    };
    let mut sound = vec![json!({ "name": "Yard", "class": "Model" })];
    machine(&mut sound, "Door");
    assert_eq!(rig(json!(sound)).may_be_several, None);
    machine(&mut sound, "Fan");
    let sound = rig(json!(sound));
    assert_eq!((kinds(&sound), sound.roots.len()), (vec![], 2));
    assert!(sound.may_be_several.is_some());

    // Cars moved by joints of the floor they share have one start, but wheels of one name.
    let mut fixed = cars(motor(1, 1));
    fixed.push(part("Floor", true));
    let floor = fixed.len();
    for car in 0..3 {
        fixed.push(motor(floor, 3 + 7 * car));
    }
    let fixed = rig(json!(fixed));
    assert_eq!(fixed.roots.len(), 1);
    assert!(fixed.may_be_several.is_some());

    // One with a wheel that has no joint of its own, and falls off.
    let mut wheel = vec![json!({ "name": "Cart", "class": "Model" })];
    machine(&mut wheel, "Cart");
    wheel.push(holder("Model", "Spare", 1));
    let spare = wheel.len();
    wheel.push(within(part("Tyre", false), spare));
    let wheel = rig(json!(wheel));
    assert_eq!(kinds(&wheel), [FaultKind::NotConnected]);
    // A sound machine may only stand there: no text may send an agent to weld it.
    let said = &wheel.faults[0].message;
    assert!(
        said.contains("they may stand there by themselves"),
        "{said}"
    );
    assert!(
        said.contains("Don't weld or anchor them because of this alone"),
        "{said}"
    );
    let said = wheel.may_be_several.unwrap();
    assert!(
        said.contains("`not_connected` can still mean only that it stands beside"),
        "{said}"
    );

    // A character is one, sound or with a limb off; so is a machine in one piece.
    let elbow = |joint: &str| match joint {
        "LeftElbow" => vec![],
        _ => vec!["Motor6D"],
    };
    let mut broken = character("R15", &R15_BODY, elbow);
    assert_eq!(rig(json!(broken)).may_be_several, None);
    broken.remove(1);
    broken.insert(
        1,
        json!({ "name": "Notes", "class": "Folder", "parent": 1 }),
    );
    let broken = rig(json!(broken));
    assert!(kinds(&broken).contains(&FaultKind::NotConnected));
    assert_eq!(broken.may_be_several, None);
    for name in ["character", "machine"] {
        assert_eq!(reading(name).may_be_several, None);
    }
}

#[test]
fn a_joint_between_two_characters_is_no_rig_of_its_own() {
    let mut list = vec![json!({ "name": "All", "class": "Folder" })];
    let mut roots = Vec::new();
    for name in ["X", "Y"] {
        list.push(holder("Model", name, 1));
        let rig = list.len();
        roots.push(rig + 2);
        add_character(&mut list, rig, "R6", &R6_BODY, |_| vec!["Motor6D"]);
    }
    list.push(motor(roots[0], roots[1]));
    assert_eq!(names(&inside(list)), ["X", "Y"]);
    // Nothing but such a joint: there is nothing smaller to inspect.
    let list = vec![
        json!({ "name": "All", "class": "Folder" }),
        part("A", false),
        part("B", false),
        motor(2, 3),
    ];
    let listing = Listing::new(serde_json::from_value(json!(list)).unwrap(), true, None);
    assert!(listing.unwrap().describe().unwrap().is_rig);
}

#[test]
fn more_rigs_than_are_named_are_counted() {
    let mut list = vec![json!({ "name": "All", "class": "Folder" })];
    for i in 0..60 {
        add_car(&mut list, &format!("Car{i}"), 1, motor(1, 1));
    }
    let inside = inside(list);
    assert_eq!((inside.rigs_inside.len(), inside.more_rigs), (50, Some(10)));
}

/// The template sends no such list, but what Studio answers is never trusted.
#[test]
fn an_odd_list_is_no_panic() {
    let mut list = character("R15", &R15_BODY, |_| vec!["Motor6D"]);
    list[1]["kind"] = Value::Null;
    list[2]["rig_type"] = json!("R15");
    rig(json!(list));
}

/// Every joint reaches from the end of one deep branch to the end of another, in a folder, where the
/// nearest thing over both is looked for.
#[test]
fn the_deepest_joints_in_a_folder_are_no_trouble() {
    let mut list = vec![holder("Folder", "", 1), holder("Model", "", 1)];
    list[0]["parent"] = Value::Null;
    let mut ends = Vec::new();
    for _ in 0..2 {
        for i in 0..2_800 {
            let above = if i == 0 { 2 } else { list.len() };
            list.push(holder("Folder", "", above));
        }
        let above = list.len();
        list.push(within(part("P", false), above));
        ends.push(list.len());
    }
    while list.len() < 20_000 {
        list.push(within(motor(ends[0], ends[1]), 2));
    }
    let started = std::time::Instant::now();
    assert_eq!(inside(list).rigs_inside.len(), 1);
    let took = started.elapsed();
    eprintln!("deepest: {took:?}");
    assert!(took.as_secs() < 3, "{took:?}");
}

/// As much as `rig.inspect` ever reads, in the shapes that are the hardest work. Each must end well
/// before a cancel is due, in this debug build too, with an answer of a limited size or none.
#[test]
fn the_biggest_lists_are_no_trouble() {
    let most = 20_000;
    let half = most / 2;
    let mut chain: Vec<Value> = (0..half).map(|_| part("P", false)).collect();
    chain.extend((2..=half).map(|i| motor(i, i + 1)));
    let last = half + 1;
    let mut round = chain.clone();
    round.push(motor(last, 2));

    // Every joint of a chain welded as well.
    let third = most / 3;
    let mut welded: Vec<Value> = (0..third).map(|i| part(&format!("P{i}"), false)).collect();
    welded.extend((2..=third).map(|i| motor(i, i + 1)));
    welded.extend((2..=third).map(|i| joins("link", "Weld", i, i + 1)));
    // Welds from the middle of a chain to every part of it: each has thousands of joints in between.
    let mut star = chain[..third].to_vec();
    star.extend((2..=third).map(|i| motor(i, i + 1)));
    star.extend((2..=third).map(|i| joins("link", "Weld", 2, i + 1)));

    let bone = |i: usize| json!({ "name": "Bone", "class": "Bone", "kind": "bone", "parent": i });
    let deep: Vec<Value> = (1..most).map(bone).collect();
    let nameless = (1..most).map(|i| json!({ "name": "", "class": "Folder", "parent": i }));
    let nameless: Vec<Value> = nameless.collect();
    // Few instances with a long path, which every joint names.
    let folder = |i: usize| json!({ "name": "F".repeat(100), "class": "Folder", "parent": i });
    let mut named: Vec<Value> = (1..=100).map(folder).collect();
    for name in ["A", "B"] {
        let mut one = part(name, false);
        one["parent"] = json!(101);
        named.push(one);
    }
    named.extend((104..most).map(|_| motor(102, 103)));
    let mind = |_| json!({ "name": "H", "class": "Humanoid", "kind": "controller", "parent": 1, "rig_type": "R6" });
    let mut minds: Vec<Value> = (0..half).map(mind).collect();
    minds.extend(
        (2..half)
            .map(|i| json!({ "name": "A", "class": "Animator", "kind": "animator", "parent": i })),
    );
    minds.push(bone(1));

    // Outside parts, which are named by their whole path.
    let outside = |name: &str| {
        let path = format!("{}{name}", "F".repeat(300_000));
        json!({ "name": path, "class": "Part", "kind": "part", "outside": true })
    };
    let mut far = vec![outside("A"), outside("B")];
    far.extend((4..most).map(|_| motor(2, 3)));
    // The same with few of them to a part, so that the most is left for the work after.
    let mut wide: Vec<Value> = (0..25).map(|i| outside(&i.to_string())).collect();
    wide.extend((0..most).map(|i| motor(2 + i % 25, 2 + (i + 1) % 25)));

    for (what, list, is_too_long) in [
        ("far", far, true),
        ("wide", wide, true),
        ("round", round, false),
        ("welded", welded, false),
        ("star", star, true),
        ("deep", deep, true),
        ("nameless", nameless, true),
        ("named", named, true),
        ("minds", minds, false),
    ] {
        let listing = listing(model(list), None).unwrap();
        let started = std::time::Instant::now();
        let described = listing.describe();
        let took = started.elapsed();
        eprintln!("{what}: {took:?}");
        assert!(took.as_secs() < 3, "{what}: {took:?}");
        assert_eq!(described.is_err(), is_too_long, "{what}");
        if let Ok(rig) = described {
            let bytes = serde_json::to_vec(&rig).unwrap().len();
            eprintln!("{what}: {bytes} bytes");
            assert!(bytes <= MOST_ANSWER_BYTES, "{what}: {bytes}");
        }
    }
}
