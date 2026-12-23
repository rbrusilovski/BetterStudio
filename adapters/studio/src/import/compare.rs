//! Compares a model as Studio has it with what the file says it should be (decision 0018 rule 6).

use std::collections::BTreeMap;

use betterstudio_protocol::evidence::EvidenceResult;
use serde::Deserialize;
use serde_json::{Value, json};

use super::plan::{Frame, ImportPlan, Maps, Part, Vec3, length, sub};
use super::{BuiltObject, Difference};

/// How far a position or a size may be off, in studs (0018 rule 7). The little more is for the
/// rounding of 0.001 itself in the number format Studio uses.
const STUDS: f64 = 0.001 + 1e-6;
/// How far a rotation's numbers may be off.
const TURN: f64 = 1e-4;
/// How far a picture's bytes may be off.
const SHADE: u8 = 8;

/// One instance as `import_read.luau` describes it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Instance {
    pub(crate) name: String,
    pub(crate) class: String,
    parent: Option<usize>,
    pivot: Option<[f64; 12]>,
    frame: Option<[f64; 12]>,
    offset: Option<[f64; 12]>,
    size: Option<Vec3>,
    empty: Option<bool>,
    collision: Option<String>,
    collides: Option<bool>,
    anchored: Option<bool>,
    material: Option<String>,
    color: Option<[u8; 3]>,
    transparency: Option<f64>,
    double_sided: Option<bool>,
    triangles: Option<usize>,
    /// Each map's size and sampled pixels, `false` for one that couldn't be read.
    #[serde(default)]
    maps: Value,
    unreadable: Option<String>,
}

/// A kind of thing that is compared, and the name of its evidence check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Aspect {
    Names,
    Positions,
    Sizes,
    Triangles,
    Collision,
    Materials,
}

impl Aspect {
    const ALL: [Aspect; 6] = [
        Aspect::Names,
        Aspect::Positions,
        Aspect::Sizes,
        Aspect::Triangles,
        Aspect::Collision,
        Aspect::Materials,
    ];

    fn name(self) -> &'static str {
        match self {
            Aspect::Names => "names_and_parents",
            Aspect::Positions => "positions",
            Aspect::Sizes => "sizes",
            Aspect::Triangles => "triangles",
            Aspect::Collision => "collision",
            Aspect::Materials => "materials",
        }
    }
}

/// What one kind of comparison found, for the evidence record.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    /// Such as `positions`.
    pub name: &'static str,
    /// `pass` only if every one was read and matched.
    pub result: EvidenceResult,
    /// How many were to match.
    pub expected: usize,
    /// How many did.
    pub matched: usize,
}

#[derive(Debug, Default)]
pub(crate) struct Comparison {
    pub(crate) differences: Vec<Difference>,
    pub(crate) objects: Vec<BuiltObject>,
    pub(crate) checks: Vec<Checked>,
    /// Parts that are there but hold no mesh any more.
    pub(crate) empty_parts: usize,
    tally: BTreeMap<Aspect, Tally>,
}

#[derive(Debug, Default)]
struct Tally {
    expected: usize,
    differs: usize,
    unread: usize,
}

/// Which instance is which node of the plan, by its place in the tree and its name. Among several
/// with one name it takes the one most like it, so a swapped order isn't a difference.
pub(crate) fn match_up(plan: &ImportPlan, instances: &[Instance]) -> Vec<Option<usize>> {
    let mut children: BTreeMap<(usize, &str), Vec<usize>> = BTreeMap::new();
    for (i, instance) in instances.iter().enumerate() {
        if let Some(parent) = instance.parent {
            let key = (parent, instance.name.as_str());
            children.entry(key).or_default().push(i);
        }
    }
    let mut matched: Vec<Option<usize>> = Vec::with_capacity(plan.nodes.len());
    for (n, node) in plan.nodes.iter().enumerate() {
        let found = match node.parent {
            None => (!instances.is_empty()).then_some(0),
            Some(parent) => matched[parent].and_then(|parent| {
                let same_name = children.get_mut(&(parent, node.name.as_str()))?;
                let (at, _) = same_name
                    .iter()
                    .enumerate()
                    .map(|(at, i)| (at, unlikeness(plan, n, &instances[*i])))
                    .min_by(|a, b| a.1.total_cmp(&b.1))?;
                Some(same_name.remove(at))
            }),
        };
        matched.push(found);
    }
    matched
}

fn unlikeness(plan: &ImportPlan, node: usize, instance: &Instance) -> f64 {
    let node = &plan.nodes[node];
    let is_part = node.part.is_some();
    if (instance.class == "MeshPart") != is_part {
        return f64::MAX;
    }
    let (wanted, found) = match &node.part {
        Some(part) => (part.frame, instance.frame),
        None => (node.pivot, instance.pivot),
    };
    let mut off = found.map_or(1e9, |found| {
        let found = Frame::from_components(&found);
        let turned = wanted.rotation.iter().zip(&found.rotation);
        length(sub(found.position, wanted.position))
            + turned.map(|(a, b)| length(sub(*a, *b))).sum::<f64>()
    });
    if let (Some(part), Some(size)) = (&node.part, instance.size) {
        off += length(sub(part.size, size));
        if instance.triangles != Some(plan.shapes[part.shape].triangles) {
            off += 0.01;
        }
        if instance.color != Some(part.color) {
            off += 0.001;
        }
    }
    off
}

/// Compares the whole model. `solid` says, for an instance, whether a ray hit it where the file has
/// a surface.
pub(crate) fn compare(
    plan: &ImportPlan,
    instances: &[Instance],
    matched: &[Option<usize>],
    solid: &BTreeMap<usize, bool>,
) -> Comparison {
    let mut c = Comparison::default();
    for aspect in Aspect::ALL {
        c.tally.insert(aspect, Tally::default());
    }
    // A part's texture maps are an instance of their own in Studio.
    let mut looks: BTreeMap<usize, &Instance> = BTreeMap::new();
    let mut known: Vec<bool> = vec![false; instances.len()];
    for (node, found) in plan.nodes.iter().zip(matched) {
        let Some(found) = *found else { continue };
        known[found] = true;
        if node.part.as_ref().is_some_and(|part| plan.wears_maps(part))
            && let Some(look) = instances
                .iter()
                .position(|i| i.class == "SurfaceAppearance" && i.parent == Some(found))
        {
            known[look] = true;
            looks.insert(found, &instances[look]);
        }
    }
    for (n, (node, found)) in plan.nodes.iter().zip(matched).enumerate() {
        let at = Place {
            name: &node.name,
            index: n,
        };
        c.expect(Aspect::Names);
        let wanted_class = if node.part.is_some() {
            "MeshPart"
        } else {
            "Model"
        };
        let Some(found) = *found else {
            c.differs(
                Aspect::Names,
                &at,
                "missing",
                json!(wanted_class),
                Value::Null,
            );
            c.objects
                .push(BuiltObject::missing(n, &node.name, node.parent));
            let has: &[Aspect] = match node.part {
                Some(_) => &Aspect::ALL[1..],
                None => &[Aspect::Positions],
            };
            for aspect in has {
                c.expect(*aspect);
                c.unread(*aspect);
            }
            continue;
        };
        let seen = &instances[found];
        let before = c.differences.len();
        if let Some(why) = &seen.unreadable {
            c.differs(Aspect::Names, &at, "unreadable", Value::Null, json!(why));
        } else if seen.class != wanted_class {
            c.differs(
                Aspect::Names,
                &at,
                "class",
                json!(wanted_class),
                json!(seen.class),
            );
        }
        if n == 0 && seen.name != plan.name {
            c.differs(
                Aspect::Names,
                &at,
                "name",
                json!(plan.name),
                json!(seen.name),
            );
        }
        let mut origin = seen.pivot.map(|p| Frame::from_components(&p).position);
        match &node.part {
            None => c.place(&at, ["position", "rotation"], &node.pivot, seen.pivot),
            Some(part) => {
                c.part(plan, &at, part, seen, looks.get(&found).copied());
                let named = c.differences.len() > before;
                c.solid(&at, solid.get(&found).copied(), named);
                origin = seen.frame.zip(seen.offset).map(|(frame, offset)| {
                    let offset = Frame::from_components(&offset).position;
                    Frame::from_components(&frame).point(offset)
                });
            }
        }
        let matches = c.differences.len() == before;
        c.objects.push(BuiltObject {
            index: n,
            name: node.name.clone(),
            parent: node.parent,
            class: seen.class.clone(),
            matches,
            position: origin,
            size: seen.size,
            triangles: seen.triangles,
            collision: seen.collision.clone(),
            solid: solid.get(&found).copied(),
            empty: seen.empty.unwrap_or(false),
        });
    }
    for (i, instance) in instances.iter().enumerate() {
        if !known[i] {
            let at = Place {
                name: &instance.name,
                index: i,
            };
            c.differs(
                Aspect::Names,
                &at,
                "unexpected",
                Value::Null,
                json!(instance.class),
            );
        }
    }
    c.checks = c
        .tally
        .iter()
        .map(|(aspect, tally)| Checked {
            name: aspect.name(),
            result: if tally.differs > 0 {
                EvidenceResult::Fail
            } else if tally.unread > 0 {
                EvidenceResult::Inconclusive
            } else {
                EvidenceResult::Pass
            },
            expected: tally.expected,
            matched: (tally.expected).saturating_sub(tally.differs + tally.unread),
        })
        .collect();
    c
}

struct Place<'a> {
    name: &'a str,
    index: usize,
}

impl Comparison {
    fn expect(&mut self, aspect: Aspect) {
        self.tally.entry(aspect).or_default().expected += 1;
    }

    fn unread(&mut self, aspect: Aspect) {
        self.tally.entry(aspect).or_default().unread += 1;
    }

    fn differs(&mut self, aspect: Aspect, at: &Place<'_>, what: &str, wanted: Value, found: Value) {
        self.tally.entry(aspect).or_default().differs += 1;
        self.differences.push(Difference {
            object: at.name.to_string(),
            index: at.index,
            what: what.into(),
            expected: wanted,
            found,
        });
    }

    /// One value that must be there and `same`.
    fn value<T: serde::Serialize>(
        &mut self,
        aspect: Aspect,
        at: &Place<'_>,
        what: &str,
        wanted: &T,
        found: Option<&T>,
        same: impl Fn(&T, &T) -> bool,
    ) {
        self.expect(aspect);
        if !found.is_some_and(|found| same(wanted, found)) {
            self.differs(aspect, at, what, json!(wanted), json!(found));
        }
    }

    fn place(&mut self, at: &Place<'_>, what: [&str; 2], wanted: &Frame, found: Option<[f64; 12]>) {
        let found = found.map(|c| Frame::from_components(&c));
        let place = found.map(|f| f.position);
        let near = |a: &Vec3, b: &Vec3| near(a, b, STUDS);
        self.value(
            Aspect::Positions,
            at,
            what[0],
            &wanted.position,
            place.as_ref(),
            near,
        );
        let turn = found.map(|f| f.rotation);
        self.value(
            Aspect::Positions,
            at,
            what[1],
            &wanted.rotation,
            turn.as_ref(),
            |a, b| a.iter().zip(b).all(|(a, b)| self::near(a, b, TURN)),
        );
    }

    fn part(
        &mut self,
        plan: &ImportPlan,
        at: &Place<'_>,
        part: &Part,
        seen: &Instance,
        look: Option<&Instance>,
    ) {
        let shape = &plan.shapes[part.shape];
        self.place(at, ["position", "rotation"], &part.frame, seen.frame);
        let pivot = Frame {
            position: part.offset,
            ..Frame::IDENTITY
        };
        self.place(at, ["pivot", "pivot_rotation"], &pivot, seen.offset);
        self.value(
            Aspect::Sizes,
            at,
            "size",
            &part.size,
            seen.size.as_ref(),
            |a, b| near(a, b, STUDS),
        );
        if seen.empty == Some(true) {
            self.empty_parts += 1;
            self.expect(Aspect::Triangles);
            self.differs(
                Aspect::Triangles,
                at,
                "empty",
                json!(shape.triangles),
                Value::Null,
            );
        } else {
            let same = |a: &usize, b: &usize| a == b;
            let count = seen.triangles.as_ref();
            self.value(
                Aspect::Triangles,
                at,
                "triangles",
                &shape.triangles,
                count,
                same,
            );
        }
        let wanted = plan.options.collision.studio_name();
        // Studio can call box collision `Hull` (seen in the trial): the kind can't be told from it.
        let same = |a: &String, b: &String| a == b || (a == "Box" && b == "Hull");
        let kind = seen.collision.as_ref();
        self.value(
            Aspect::Collision,
            at,
            "collision",
            &wanted.to_string(),
            kind,
            same,
        );
        let same = |a: &bool, b: &bool| a == b;
        self.value(
            Aspect::Collision,
            at,
            "collides",
            &true,
            seen.collides.as_ref(),
            same,
        );
        self.value(
            Aspect::Collision,
            at,
            "anchored",
            &true,
            seen.anchored.as_ref(),
            same,
        );
        let material = seen.material.as_ref();
        self.value(
            Aspect::Materials,
            at,
            "material",
            &"SmoothPlastic".to_string(),
            material,
            |a, b| a == b,
        );
        self.value(
            Aspect::Materials,
            at,
            "color",
            &part.color,
            seen.color.as_ref(),
            |a, b| a == b,
        );
        let clear = seen.transparency.as_ref();
        self.value(
            Aspect::Materials,
            at,
            "transparency",
            &part.transparency,
            clear,
            |a, b| (a - b).abs() < 1e-4,
        );
        let double = seen.double_sided.as_ref();
        self.value(
            Aspect::Materials,
            at,
            "double_sided",
            &part.double_sided,
            double,
            same,
        );
        let (own, worn) = if plan.wears_maps(part) {
            (Maps::default(), part.maps)
        } else {
            (part.maps, Maps::default())
        };
        self.maps(plan, at, &own, &seen.maps);
        self.maps(
            plan,
            at,
            &worn,
            look.map_or(&Value::Null, |look| &look.maps),
        );
    }

    fn maps(&mut self, plan: &ImportPlan, at: &Place<'_>, wanted: &Maps, found: &Value) {
        for (map, picture) in wanted.named() {
            let found = found.get(map).unwrap_or(&Value::Null);
            if picture.is_none() && found.is_null() {
                continue;
            }
            self.expect(Aspect::Materials);
            let picture = picture.map(|p| &plan.pictures[p]);
            let same = picture.is_some_and(|picture| {
                found[0] == json!(picture.width)
                    && found[1] == json!(picture.height)
                    && found[2]
                        .as_str()
                        .and_then(bytes_of_hex)
                        .is_some_and(|found| alike(&picture.sample(), &found))
            });
            if !same {
                let what = format!("{map}_picture");
                let size = picture.map(|p| [p.width, p.height]);
                let seen = match found {
                    Value::Null => Value::Null,
                    Value::Bool(_) => json!("there, but it couldn't be read"),
                    found => json!({ "size": [found[0], found[1]], "other_pixels": true }),
                };
                self.differs(Aspect::Materials, at, &what, json!({ "size": size }), seen);
            }
        }
    }

    /// `named` says whether something else about this part differs already.
    fn solid(&mut self, at: &Place<'_>, solid: Option<bool>, named: bool) {
        self.expect(Aspect::Collision);
        match solid {
            Some(true) => {}
            Some(false) => {
                let nothing = json!("a ray went through it");
                self.differs(
                    Aspect::Collision,
                    at,
                    "solid",
                    json!("a ray hits it"),
                    nothing,
                );
            }
            None => {
                self.unread(Aspect::Collision);
                if !named {
                    self.differences.push(Difference {
                        object: at.name.to_string(),
                        index: at.index,
                        what: "solid".into(),
                        expected: json!("a ray hits it"),
                        found: json!("not tested"),
                    });
                }
            }
        }
    }
}

fn near(a: &Vec3, b: &Vec3, most: f64) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= most)
}

fn alike(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= SHADE)
}

fn bytes_of_hex(text: &str) -> Option<Vec<u8>> {
    let (digits, _) = text.as_bytes().as_chunks::<2>();
    digits
        .iter()
        .map(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Studio answered without this part's ray: that is never a match, and never "0 differences".
    #[test]
    fn a_part_that_wasnt_tested_is_named() {
        let at = Place {
            name: "Lid",
            index: 3,
        };
        for named in [false, true] {
            let mut c = Comparison::default();
            c.tally.insert(Aspect::Collision, Tally::default());
            c.solid(&at, None, named);
            let said: Vec<_> = (c.differences.iter())
                .map(|d| (d.object.as_str(), d.index, d.what.as_str()))
                .collect();
            let once = [("Lid", 3, "solid")];
            assert_eq!(said, &once[usize::from(named)..]);
        }
    }
}
