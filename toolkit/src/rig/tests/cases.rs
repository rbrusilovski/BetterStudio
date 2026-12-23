//! The places in `../cases.md`, and random ones, against what must be true of every answer.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::super::*;
use super::{R6_BODY, joins};
use serde_json::{Value, json};

const CASES: &str = include_str!("../cases.md");

/// A place: a list as the template gives it, but each instance counts from 0 and has a class only.
#[derive(Default)]
struct Scene {
    list: Vec<Value>,
}

impl Scene {
    fn add(&mut self, parent: Option<usize>, mut one: Value) -> usize {
        one["parent"] = json!(parent);
        self.list.push(one);
        self.list.len() - 1
    }

    fn part(&mut self, parent: usize, name: &str, anchored: bool) -> usize {
        let part = json!({ "name": name, "class": "Part", "kind": "part", "anchored": anchored });
        self.add(Some(parent), part)
    }

    fn joint(&mut self, parent: usize, how: &str, a: usize, b: usize) {
        let (kind, class) = match how {
            ">" | "off" => ("joint", "Motor6D"),
            "=" | "x" => ("link", "Weld"),
            _ => ("link", "HingeConstraint"),
        };
        let joint = self.add(Some(parent), joins(kind, class, a, b));
        self.list[joint]["enabled"] = json!(!["x", "off"].contains(&how));
    }

    /// `what` is as `cases.md` describes it.
    fn thing(&mut self, parent: Option<usize>, name: &str, what: &str) -> usize {
        let (what, without) = what.split_once(" without ").unwrap_or((what, ""));
        let is_joint = R6_BODY.iter().any(|(_, joint, _)| *joint == without);
        assert!(without.is_empty() || (is_joint && ["R6", "R6 Actor", "body"].contains(&what)));
        let holder = |class: &str| json!({ "name": name, "class": class });
        match what {
            "part" | "anchored" => self.part(parent.unwrap(), name, what == "anchored"),
            "Bone" => {
                let bone = json!({ "name": name, "class": what, "kind": "bone" });
                self.add(parent, bone)
            }
            "Humanoid" | "AnimationController" => {
                let mut one = json!({ "name": name, "class": what, "kind": "controller" });
                if what == "Humanoid" {
                    one["rig_type"] = json!("R6");
                }
                self.add(parent, one)
            }
            "car" => {
                let car = self.add(parent, holder("Model"));
                let chassis = self.part(car, "Chassis", false);
                let wheel = self.thing(Some(car), "Wheel", "Model");
                let tyre = self.part(wheel, "Tyre", false);
                let cap = self.part(wheel, "Cap", false);
                self.joint(wheel, ">", tyre, cap);
                self.joint(wheel, "~", chassis, tyre);
                car
            }
            "R6" | "R6 Actor" | "body" => {
                let class = if what == "R6 Actor" { "Actor" } else { "Model" };
                let body = self.add(parent, holder(class));
                if what != "body" {
                    self.thing(Some(body), "Humanoid", "Humanoid");
                }
                let mut place = HashMap::new();
                let root = self.part(body, "HumanoidRootPart", false);
                place.insert("HumanoidRootPart", root);
                for (limb, joint, on) in R6_BODY {
                    let part = self.part(body, limb, false);
                    place.insert(limb, part);
                    self.joint(
                        part,
                        if joint == without { "=" } else { ">" },
                        place[on],
                        part,
                    );
                    self.list.last_mut().unwrap()["name"] = json!(joint);
                }
                body
            }
            "Folder" | "Model" | "Actor" | "Tool" | "Accessory" => self.add(parent, holder(what)),
            _ => panic!("`{name} {what}` can't be read"),
        }
    }

    fn up(&self, i: usize) -> Option<usize> {
        self.list[i]["parent"].as_u64().map(|p| p as usize)
    }

    /// Its path below `top`.
    fn path(&self, i: usize, top: usize) -> String {
        let name = self.list[i]["name"].as_str().unwrap();
        match self.up(i) {
            _ if i == top => ".".into(),
            Some(up) if up != top => format!("{}.{name}", self.path(up, top)),
            _ => name.into(),
        }
    }

    /// The instance at `path` below `from`, or below the nearest thing above it that has one.
    fn find(&self, from: usize, path: &str) -> usize {
        let below =
            (0..self.list.len()).find(|i| self.is_in(*i, from) && self.path(*i, from) == path);
        below.unwrap_or_else(|| self.find(self.up(from).expect(path), path))
    }

    fn is_in(&self, i: usize, top: usize) -> bool {
        i == top || self.up(i).is_some_and(|up| self.is_in(up, top))
    }

    /// Reads a place as it is written in `cases.md`.
    fn read(lines: &[&str]) -> Self {
        let mut scene = Self::default();
        let mut above: Vec<usize> = Vec::new();
        let mut joints = Vec::new();
        for line in lines {
            let depth = (line.len() - line.trim_start().len()) / 2;
            let is_even = line.len() - line.trim_start().len() == 2 * depth;
            assert!(
                is_even && depth <= above.len(),
                "`{line}` isn't below anything"
            );
            above.truncate(depth);
            let mut parent = above.last().copied();
            let words: Vec<&str> = line.split_whitespace().collect();
            if [">", "off", "=", "~", "x"].contains(&words[1]) {
                // Its number is kept: the order is the place's own.
                let joint = scene.add(parent, json!({ "name": "" }));
                joints.push((joint, parent.unwrap(), words));
                continue;
            }
            let mut name = words[0];
            if let Some((within, own)) = name.rsplit_once('.') {
                (parent, name) = (Some(scene.find(parent.unwrap(), within)), own);
            }
            above.push(scene.thing(parent, name, &words[1..].join(" ")));
        }
        for (joint, parent, words) in joints {
            let (a, b) = (scene.find(parent, words[0]), scene.find(parent, words[2]));
            scene.joint(parent, words[1], a, b);
            scene.list[joint] = scene.list.pop().unwrap();
        }
        scene
    }

    /// What inspecting `top` says. The list is what the template would give for it.
    fn inspect(&self, top: usize) -> Rig {
        let inside: Vec<usize> = (0..self.list.len())
            .filter(|i| self.is_in(*i, top))
            .collect();
        let mut number: HashMap<usize, usize> = HashMap::new();
        for i in &inside {
            number.insert(*i, number.len() + 1);
        }
        let mut list: Vec<Value> = inside.iter().map(|i| self.list[*i].clone()).collect();
        for n in 0..inside.len() {
            for key in ["parent", "part1", "part2"] {
                let Some(to) = self.list[inside[n]][key].as_u64().map(|i| i as usize) else {
                    continue;
                };
                if key == "parent" && n == 0 {
                    list[0]["parent"] = Value::Null;
                    continue;
                }
                let next = list.len() + 1;
                let to = *number.entry(to).or_insert_with(|| {
                    let mut far = self.list[to].clone();
                    (far["name"], far["outside"]) = (json!(self.path(to, 0)), json!(true));
                    far["parent"] = Value::Null;
                    list.push(far);
                    next
                });
                list[n][key] = json!(to);
            }
        }
        let list: Vec<Instance> = serde_json::from_value(json!(list)).unwrap();
        let container = list[0].class == "Folder";
        Listing::new(list, container, None)
            .unwrap()
            .describe()
            .unwrap()
    }

    /// Checks what must be true of the answer for `top`, and for all it lists: each joint is in one
    /// thing listed or among `other_joints`, and what is listed leads on to it.
    fn check_reach(&self, top: usize) -> Result<(), String> {
        let joints: Vec<usize> = (0..self.list.len())
            .filter(|i| ["joint", "bone"].contains(&self.list[*i]["kind"].as_str().unwrap_or("")))
            .filter(|i| self.is_in(*i, top))
            .collect();
        let rig = self.inspect(top);
        let Some(not) = rig.not_a_rig else {
            let found = rig.joints.len();
            let wanted = joints.len();
            return (found == wanted)
                .then_some(())
                .ok_or(format!("{found} of {wanted} joints"));
        };
        if not.reason == "no_joints" {
            return joints
                .is_empty()
                .then_some(())
                .ok_or("says no joints".into());
        }
        let at = |end: &End| {
            let of = (0..self.list.len()).filter(|i| self.is_in(*i, top));
            let mut same = of.filter(|i| self.path(*i, top) == end.path);
            same.nth(end.nth.unwrap_or(1) - 1).unwrap()
        };
        let listed: Vec<usize> = not.rigs_inside.iter().map(at).collect();
        let others: BTreeSet<usize> = not.other_joints.iter().map(at).collect();
        if listed.is_empty() || listed.contains(&top) {
            return Err("lists nothing to go on with".into());
        }
        for joint in joints {
            let over = listed.iter().filter(|i| self.is_in(joint, **i)).count();
            if over + usize::from(others.contains(&joint)) != 1 {
                return Err(format!("{} is in {over} listed", self.path(joint, top)));
            }
        }
        for one in listed {
            if self
                .inspect(one)
                .not_a_rig
                .is_some_and(|not| not.reason == "no_joints")
            {
                return Err(format!("{} has no joints", self.path(one, top)));
            }
            self.check_reach(one)?;
        }
        Ok(())
    }
}

/// An answer in the words of `cases.md`.
fn in_words(rig: &Rig) -> String {
    let paths = |ends: &[End]| {
        let paths: Vec<&str> = ends.iter().map(|end| end.path.as_str()).collect();
        paths.join(", ")
    };
    let Some(not) = &rig.not_a_rig else {
        let several = rig.may_be_several.is_some();
        let mut said = vec![
            if several {
                "maybe several rigs"
            } else {
                "a rig"
            }
            .to_string(),
        ];
        said.extend(rig.faults.iter().map(|fault| {
            let kind = json!(fault.kind);
            format!("{} {}", kind.as_str().unwrap(), paths(&fault.at))
                .trim_end()
                .to_string()
        }));
        return said.join("; ");
    };
    if not.reason == "no_joints" {
        return "no joints".into();
    }
    let mut said = format!("holds {}", paths(&not.rigs_inside));
    if not.message.contains("holds others") {
        said += "; some hold others";
    }
    let shares = not.rigs_inside.iter().any(|end| end.nth.is_some());
    assert_eq!(
        shares,
        not.message.contains("share a path"),
        "{}",
        not.message
    );
    if shares {
        said += "; some share a path";
    }
    if !not.other_joints.is_empty() {
        let count = not.other_joints.len();
        assert!(
            not.message.contains(&format!(" {count} joint")),
            "{}",
            not.message
        );
        let s = if count == 1 { "" } else { "s" };
        said += &format!("; {count} other joint{s}");
    }
    said
}

#[test]
fn each_case_is_answered_as_written() {
    for heading in CASES.lines().filter(|line| line.starts_with('#')) {
        let is_known = ["# ", "## ", "### "]
            .iter()
            .any(|start| heading.starts_with(start));
        assert!(is_known, "`{heading}` can't be read");
    }
    let mut wrong = Vec::new();
    let mut count = 0;
    for case in CASES.split("\n### ").skip(1) {
        count += 1;
        let title = case.lines().next().unwrap();
        let place: Vec<&str> = case
            .lines()
            .filter_map(|l| l.strip_prefix("    "))
            .collect();
        let scene = Scene::read(&place);
        for line in case.lines().skip(1) {
            let is_known = ["    ", "- `", "## "]
                .iter()
                .any(|start| line.starts_with(start));
            assert!(
                line.is_empty() || is_known,
                "{title}: `{line}` can't be read"
            );
        }
        let mut wants: BTreeMap<&str, &str> = BTreeMap::new();
        for line in case.lines().filter_map(|line| line.strip_prefix("- ")) {
            let (paths, answer) = line.split_once(": ").unwrap();
            for path in paths.split(", ") {
                wants.insert(path.trim_matches('`'), answer);
            }
        }
        assert!(
            wants.contains_key("."),
            "{title}: nothing is written for `.`"
        );
        for (path, wanted) in &wants {
            let top = if *path == "." { 0 } else { scene.find(0, path) };
            let same = (0..scene.list.len()).filter(|i| scene.path(*i, 0) == *path);
            let said = match same.count() {
                1 => in_words(&scene.inspect(top)),
                _ => "refused, several have this path".into(),
            };
            if said != *wanted {
                wrong.push(format!(
                    "{title}\n  {path}\n  wants {wanted}\n  says  {said}"
                ));
            }
        }
        for one in scene
            .inspect(0)
            .not_a_rig
            .map_or(vec![], |not| not.rigs_inside)
        {
            if !wants.contains_key(one.path.as_str()) {
                wrong.push(format!("{title}\n  nothing is written for {}", one.path));
            }
        }
        if let Err(why) = scene.check_reach(0) {
            wrong.push(format!("{title}\n  {why}"));
        }
    }
    assert!(count > 40, "{count} cases were read");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The message counts them all, also when there are more than it lists.
#[test]
fn more_other_joints_than_are_listed_are_counted() {
    let mut place = vec!["All Folder", "  Car car", "  Post anchored", "  Sign part"];
    place.extend(std::iter::repeat_n("  Post > Sign", 60));
    let not = Scene::read(&place).inspect(0).not_a_rig.unwrap();
    assert_eq!(not.other_joints.len(), 50);
    assert!(
        not.message.contains(" 60 joints are in none"),
        "{}",
        not.message
    );
}

/// Whatever is in a place, every joint can be reached from the answer.
#[test]
fn every_joint_of_a_random_place_can_be_reached() {
    let mut state = 1_u64;
    let mut random = |below: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (state >> 33) as usize % below
    };
    for round in 0..4_000 {
        let mut scene = Scene::default();
        let top = ["Folder", "Model"][random(2)];
        let mut holders = vec![scene.thing(None, "Top", top)];
        let mut parts = Vec::new();
        for n in 0..4 + random(14) {
            let parent = holders[random(holders.len())];
            let kinds = [
                "Folder",
                "Folder",
                "Model",
                "Model",
                "Actor",
                "Tool",
                "part",
                "part",
                "part",
                "anchored",
                "anchored",
                "Humanoid",
                "AnimationController",
                "Bone",
            ];
            let kind = kinds[random(kinds.len())];
            let one = scene.thing(Some(parent), &format!("N{n}"), kind);
            if ["part", "anchored"].contains(&kind) {
                parts.push(one);
            }
            if !["Humanoid", "AnimationController"].contains(&kind) {
                holders.push(one);
            }
        }
        for _ in 0..if parts.is_empty() { 0 } else { 1 + random(6) } {
            let (a, b) = (parts[random(parts.len())], parts[random(parts.len())]);
            let how = [">", ">", ">", "=", "~"][random(5)];
            scene.joint(holders[random(holders.len())], how, a, b);
            let joint = scene.list.last_mut().unwrap();
            joint["name"] = json!(format!("J{}", random(1_000_000)));
            if random(8) == 0 {
                joint["part1"] = Value::Null;
            }
        }
        if let Err(why) = scene.check_reach(0) {
            let place: Vec<String> = scene.list.iter().map(Value::to_string).collect();
            panic!("round {round}: {why}\n{}", place.join("\n"));
        }
    }
}
