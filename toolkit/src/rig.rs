//! Says what the joints of a rig connect and what is wrong with them (roadmap 2A, `rig.inspect`).
//!
//! It works on a plain list of the instances that matter ([`Instance`]), so it needs no Studio. The
//! adapter's `inspect_rig.luau` makes that list.
//!
//! A fault is only something that is wrong whatever the rig is for: a joint that can't move anything,
//! parts that fall off, or a part an animation can't tell from another. What is only unusual isn't
//! one. Names are the place's own, so data: they are in fields, never in a message.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One instance of the list. `parent` and the others that point to an instance count from 1, as Luau
/// does.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Instance {
    /// Its name; for one outside the rig, its whole path.
    pub name: String,
    /// Its class.
    pub class: String,
    /// The instance it is in, which comes earlier in the list. Left out for the first one, the rig
    /// itself, and for those outside the rig.
    #[serde(default)]
    pub parent: Option<usize>,
    /// What it is to a rig; left out for one that is only there because another points to it.
    #[serde(default)]
    pub kind: Option<Kind>,
    /// Whether it is outside the rig.
    #[serde(default)]
    pub outside: bool,
    /// A part: whether it is anchored.
    #[serde(default)]
    pub anchored: bool,
    /// A joint or link: whether it is on.
    #[serde(default)]
    pub enabled: bool,
    /// A link: whether it keeps its parts from moving against each other, as a weld does.
    #[serde(default)]
    pub rigid: bool,
    /// A joint or link: its first part (`Part0`, or the one `Attachment0` is in).
    #[serde(default)]
    pub part1: Option<usize>,
    /// Its second part (`Part1`, or the one `Attachment1` is in).
    #[serde(default)]
    pub part2: Option<usize>,
    /// Its `Attachment0`.
    #[serde(default)]
    pub attachment1: Option<usize>,
    /// Its `Attachment1`.
    #[serde(default)]
    pub attachment2: Option<usize>,
    /// A `Humanoid`: `R6` or `R15`.
    #[serde(default)]
    pub rig_type: Option<String>,
}

/// What an instance is to a rig.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A `BasePart`.
    Part,
    /// A `Bone`.
    Bone,
    /// A `Motor6D` or an `AnimationConstraint`.
    Joint,
    /// Anything else that holds two parts together.
    Link,
    /// A `Humanoid` or an `AnimationController`.
    Controller,
    /// An `Animator`.
    Animator,
}

/// What a rig is made of and what is wrong with it. Paths start below the inspected instance, whose
/// own path is `.`; one outside it is given whole, with `outside`.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Rig {
    /// Whether it is a rig: one thing with at least one joint. What isn't one has no joints or faults
    /// listed, and `not_a_rig` says why.
    pub is_rig: bool,
    /// Why it isn't one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_a_rig: Option<NotARig>,
    /// How many joints of each type it has.
    pub counts: Counts,
    /// What plays animations on it. None means that only a script can move it.
    pub animated_by: Vec<Controller>,
    /// Where its joints start: what joints move others from, and no joint moves. A
    /// sound rig has one.
    pub roots: Vec<End>,
    /// Every joint, in the place's own order.
    pub joints: Vec<Joint>,
    /// The standard R6 or R15 body parts it lacks, if it has at least half of them. Not a fault: a
    /// character can be made without some.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing_body_parts: Vec<String>,
    /// What is wrong with it; empty when nothing was found.
    pub faults: Vec<Fault>,
}

/// Why an instance isn't a rig.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct NotARig {
    /// `no_joints`: it holds no `Motor6D`, `Bone` or `AnimationConstraint`. `holds_rigs`: it isn't
    /// one rig, but something that holds them, such as a folder.
    pub reason: String,
    /// The same in words.
    pub message: String,
    /// `holds_rigs`: what in it has joints, at most 50. Inspect one of these.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rigs_inside: Vec<End>,
}

/// How many joints of each type there are.
#[derive(Debug, Clone, Default, PartialEq, Serialize, JsonSchema)]
pub struct Counts {
    /// `Motor6D`s.
    pub motor6d: usize,
    /// `Bone`s.
    pub bone: usize,
    /// `AnimationConstraint`s.
    pub animation_constraint: usize,
}

/// A `Humanoid` or an `AnimationController`.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Controller {
    /// Its path.
    pub path: String,
    /// `Humanoid` or `AnimationController`.
    pub class_name: String,
    /// A `Humanoid`'s body: `R6` or `R15`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rig_type: Option<String>,
    /// Whether it holds an `Animator`.
    pub has_animator: bool,
}

/// One joint.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Joint {
    /// Its name.
    pub name: String,
    /// Its path. Several can share one.
    pub path: String,
    /// Its type.
    #[serde(rename = "type")]
    pub kind: JointType,
    /// What it moves `child` against: a `Motor6D`'s `Part0`, the part an `AnimationConstraint`'s
    /// `Attachment0` is in, or what a `Bone` is in. Left out when it names none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<End>,
    /// What it moves: a `Motor6D`'s `Part1`, the part an `AnimationConstraint`'s `Attachment1` is in,
    /// or the `Bone` itself. Left out when it names none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub child: Option<End>,
    /// Whether it is on. A `Bone` can't be turned off.
    pub enabled: bool,
}

/// The type of a joint: its Roblox class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub enum JointType {
    /// `Motor6D`.
    Motor6D,
    /// `Bone`.
    Bone,
    /// `AnimationConstraint`.
    AnimationConstraint,
}

/// An instance a joint or fault is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct End {
    /// Its path.
    pub path: String,
    /// Its class.
    pub class_name: String,
    /// Which one it is, from 1 in the place's own order, when several of those listed share the path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nth: Option<usize>,
    /// The attachment an `AnimationConstraint` holds it by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachment: Option<String>,
    /// `true` when it isn't inside the inspected instance; `path` is then its whole path.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub outside: bool,
}

/// Something wrong with a rig.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Fault {
    /// Which fault.
    pub kind: FaultKind,
    /// The same in words.
    pub message: String,
    /// The joints it is about, by their places in `joints`, from 0.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub joints: Vec<usize>,
    /// The parts or bones it is about, or the weld.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub at: Vec<End>,
}

/// The faults a rig can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    /// A joint names no part, or an attachment that is in no part, on one side or both.
    MissingPart,
    /// A joint connects a part to itself.
    JoinedToItself,
    /// A joint connects a part outside the inspected instance.
    PartOutside,
    /// A joint is turned off.
    Disabled,
    /// Several joints connect the same two parts.
    DuplicateJoint,
    /// A part is moved by more than one joint.
    TwoParents,
    /// Joints go round in a circle, so none of them is first.
    Loop,
    /// A weld ties parts together that joints should move against each other.
    WeldedTogether,
    /// A joint's two parts are both anchored.
    BothAnchored,
    /// Several moved parts, or several bones of one part, have the same name.
    SameName,
    /// A character's joint connects body parts that don't belong together.
    WrongParts,
    /// A character's `HumanoidRootPart` is moved by a joint.
    RootHasParent,
    /// Nothing joins a part, or a group of parts, to the rest, and it isn't anchored.
    NotConnected,
    /// A bone is in neither a part nor another bone.
    BoneMisplaced,
}

impl FaultKind {
    fn message(self) -> &'static str {
        match self {
            Self::MissingPart => {
                "This joint doesn't name two parts, so it connects nothing. A side that is left out \
                 in `joints` is the empty one."
            }
            Self::JoinedToItself => "This joint connects a part to itself, so it moves nothing.",
            Self::PartOutside => {
                "This joint connects a part that isn't inside the inspected instance."
            }
            Self::Disabled => "This joint is turned off, so it connects and moves nothing.",
            Self::DuplicateJoint => {
                "These joints connect the same two parts, so only one of them can move them."
            }
            Self::TwoParents => {
                "This part is moved by more than one joint. One may have its two sides swapped, or \
                 name the wrong part."
            }
            Self::Loop => "These joints go round in a circle, so no part is the first.",
            Self::WeldedTogether => {
                "This weld ties together parts that these joints should move against each other, so \
                 the weld and the joints work against each other."
            }
            Self::BothAnchored => {
                "Both parts of this joint are anchored, so it can't move either of them."
            }
            Self::SameName => {
                "These have the same name. An animation finds what to move by name, so it can't \
                 tell them apart."
            }
            Self::WrongParts => {
                "This joint connects body parts that don't belong together, or not the ones its \
                 name says, or the wrong way round."
            }
            Self::RootHasParent => {
                "A joint moves the HumanoidRootPart, which should be where a character's joints \
                 start. Its two sides may be swapped."
            }
            Self::NotConnected => {
                "Nothing joins this part, and the parts joined to it, to the rest of the rig, and \
                 none of them is anchored, so they fall off."
            }
            Self::BoneMisplaced => {
                "This bone is in neither a part nor another bone, so it is cut off from the \
                 skeleton."
            }
        }
    }
}

/// `(joint, parent, child)` for a standard R15 body.
const R15: [(&str, &str, &str); 15] = [
    ("Root", "HumanoidRootPart", "LowerTorso"),
    ("Waist", "LowerTorso", "UpperTorso"),
    ("Neck", "UpperTorso", "Head"),
    ("LeftShoulder", "UpperTorso", "LeftUpperArm"),
    ("LeftElbow", "LeftUpperArm", "LeftLowerArm"),
    ("LeftWrist", "LeftLowerArm", "LeftHand"),
    ("RightShoulder", "UpperTorso", "RightUpperArm"),
    ("RightElbow", "RightUpperArm", "RightLowerArm"),
    ("RightWrist", "RightLowerArm", "RightHand"),
    ("LeftHip", "LowerTorso", "LeftUpperLeg"),
    ("LeftKnee", "LeftUpperLeg", "LeftLowerLeg"),
    ("LeftAnkle", "LeftLowerLeg", "LeftFoot"),
    ("RightHip", "LowerTorso", "RightUpperLeg"),
    ("RightKnee", "RightUpperLeg", "RightLowerLeg"),
    ("RightAnkle", "RightLowerLeg", "RightFoot"),
];

/// The same for R6.
const R6: [(&str, &str, &str); 6] = [
    ("RootJoint", "HumanoidRootPart", "Torso"),
    ("Neck", "Torso", "Head"),
    ("Left Shoulder", "Torso", "Left Arm"),
    ("Right Shoulder", "Torso", "Right Arm"),
    ("Left Hip", "Torso", "Left Leg"),
    ("Right Hip", "Torso", "Right Leg"),
];

const ROOT_PART: &str = "HumanoidRootPart";

/// The most rigs a [`NotARig`] names.
const MOST_INSIDE: usize = 50;

/// The most bytes all paths together may take. A character's take about 10 KB.
const MOST_PATH_BYTES: usize = 8 * 1024 * 1024;

/// Why [`describe`] gives no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoAnswer {
    /// The list isn't one that can be followed.
    Garbled,
    /// Its instances are nested so deep, or their names are so long, that naming them takes too much.
    TooDeep,
}

/// Which group each instance is in, as links join them.
struct Groups(Vec<usize>);

impl Groups {
    fn new(count: usize) -> Self {
        Self((0..count).collect())
    }

    fn of(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    /// Joins the groups of two instances; the earlier instance names the new one.
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.of(a), self.of(b));
        self.0[a.max(b)] = a.min(b);
    }
}

/// A joint by its places in the list.
struct Edge {
    joint: usize,
    parent: Option<usize>,
    child: Option<usize>,
    is_bone: bool,
}

impl Edge {
    /// Both sides, if it has two that differ.
    fn sides(&self) -> Option<(usize, usize)> {
        let sides = self.parent.zip(self.child);
        sides.filter(|(parent, child)| parent != child)
    }
}

struct Reader<'a> {
    list: &'a [Instance],
    paths: Vec<String>,
    /// Which of those with its path an instance is, where there are several.
    nth: Vec<Option<usize>>,
}

impl Reader<'_> {
    fn end(&self, i: usize) -> End {
        End {
            path: self.paths[i].clone(),
            class_name: self.list[i].class.clone(),
            nth: self.nth[i],
            attachment: None,
            outside: self.list[i].outside,
        }
    }

    /// The instances above `i` inside the rig, nearest first, without the rig itself.
    fn above(&self, i: usize) -> impl Iterator<Item = usize> {
        let up = |i: usize| self.list[i].parent.map(|p| p - 1).filter(|p| *p != 0);
        std::iter::successors(up(i), move |i| up(*i))
    }

    /// Whether a part belongs to something a character wears or holds. Studio joins that to the
    /// character by itself, once it is in play.
    fn is_worn(&self, i: usize) -> bool {
        let worn = ["Accessory", "Hat", "Accoutrement", "Tool"];
        self.above(i)
            .any(|a| worn.contains(&self.list[a].class.as_str()))
    }

    fn of_kind(&self, kind: Kind) -> impl Iterator<Item = usize> {
        let list = self.list.iter().enumerate();
        list.filter(move |(_, instance)| instance.kind == Some(kind))
            .map(|(i, _)| i)
    }
}

/// Whether every number that points into `list` can be followed.
fn holds_together(list: &[Instance]) -> bool {
    let there = |i: &Option<usize>| i.is_none_or(|i| (1..=list.len()).contains(&i));
    !list.is_empty()
        && list.iter().enumerate().all(|(i, one)| {
            let has_parent = i > 0 && !one.outside;
            one.parent.is_some() == has_parent
                && one.parent.is_none_or(|p| (1..=i).contains(&p))
                && [one.part1, one.part2, one.attachment1, one.attachment2]
                    .iter()
                    .all(there)
        })
}

/// Describes the rig that `list` is: the inspected instance first. `container` says that it is a
/// folder, a service or the like, and `primary` which one is the model's `PrimaryPart`.
pub fn describe(
    list: &[Instance],
    container: bool,
    primary: Option<usize>,
) -> Result<Rig, NoAnswer> {
    if !holds_together(list) || primary.is_some_and(|p| !(1..=list.len()).contains(&p)) {
        return Err(NoAnswer::Garbled);
    }
    let mut paths: Vec<String> = Vec::with_capacity(list.len());
    let mut bytes = 0;
    for (i, one) in list.iter().enumerate() {
        // Checked before each is made: deep nesting makes them long, one longer than the other.
        bytes += one.name.len() + one.parent.map_or(0, |p| paths[p - 1].len());
        if bytes > MOST_PATH_BYTES {
            return Err(NoAnswer::TooDeep);
        }
        paths.push(match one.parent {
            Some(1) => one.name.clone(),
            Some(parent) => format!("{}.{}", paths[parent - 1], one.name),
            None if i == 0 => ".".into(),
            None => one.name.clone(),
        });
    }
    let mut sharing: HashMap<(&str, bool), Vec<usize>> = HashMap::new();
    for (i, path) in paths.iter().enumerate() {
        let same = sharing.entry((path, list[i].outside)).or_default();
        same.push(i);
    }
    let mut nth = vec![None; list.len()];
    for same in sharing.values().filter(|same| same.len() > 1) {
        for (n, i) in same.iter().enumerate() {
            nth[*i] = Some(n + 1);
        }
    }
    let reader = Reader {
        list,
        nth,
        paths: paths.clone(),
    };

    let back = |i: Option<usize>| i.map(|i| i - 1);
    let edges: Vec<Edge> = (0..list.len())
        .filter_map(|i| {
            let one = &list[i];
            let (parent, child) = match one.kind? {
                Kind::Joint => (back(one.part1), back(one.part2)),
                Kind::Bone if !one.outside => (back(one.parent), Some(i)),
                _ => return None,
            };
            Some(Edge {
                joint: i,
                parent,
                child,
                is_bone: one.kind == Some(Kind::Bone),
            })
        })
        .collect();

    let count = |class: &str| {
        let joints = edges.iter().filter(|e| list[e.joint].class == class);
        joints.count()
    };
    let animated_by: Vec<Controller> = reader
        .of_kind(Kind::Controller)
        .map(|i| Controller {
            path: paths[i].clone(),
            class_name: list[i].class.clone(),
            rig_type: list[i].rig_type.clone(),
            has_animator: reader
                .of_kind(Kind::Animator)
                .any(|a| list[a].parent == Some(i + 1)),
        })
        .collect();
    let mut rig = Rig {
        is_rig: true,
        not_a_rig: not_a_rig(&reader, &edges, container),
        counts: Counts {
            motor6d: count("Motor6D"),
            bone: count("Bone"),
            animation_constraint: count("AnimationConstraint"),
        },
        animated_by,
        roots: Vec::new(),
        joints: Vec::new(),
        missing_body_parts: Vec::new(),
        faults: Vec::new(),
    };
    if rig.not_a_rig.is_some() {
        rig.is_rig = false;
        return Ok(rig);
    }

    rig.joints = edges.iter().map(|e| joint(&reader, e)).collect();
    let moved: BTreeSet<usize> = edges.iter().filter_map(|e| e.child).collect();
    let movers: BTreeSet<usize> = edges.iter().filter_map(|e| e.parent).collect();
    rig.roots = movers.difference(&moved).map(|i| reader.end(*i)).collect();
    let body = body(&reader);
    if let Some(body) = body {
        let has = |name: &str| {
            reader
                .of_kind(Kind::Part)
                .any(|i| !list[i].outside && list[i].name == name)
        };
        let names = std::iter::once(ROOT_PART).chain(body.iter().map(|(_, _, part)| *part));
        let missing: Vec<String> = names.filter(|n| !has(n)).map(str::to_string).collect();
        if missing.len() * 2 <= body.len() + 1 {
            rig.missing_body_parts = missing;
        }
    }
    let primary = primary.map(|p| p - 1);
    rig.faults = Checks {
        reader: &reader,
        edges: &edges,
        faults: Vec::new(),
    }
    .run(body, primary);
    Ok(rig)
}

fn joint(reader: &Reader<'_>, edge: &Edge) -> Joint {
    let one = &reader.list[edge.joint];
    let end = |i: Option<usize>, attachment: Option<usize>| {
        // A side with an attachment that is in no part still says which attachment it is.
        let attachment = attachment.map(|a| a - 1);
        let mut end = reader.end(i.or(attachment)?);
        end.attachment = attachment.map(|a| reader.paths[a].clone());
        Some(end)
    };
    Joint {
        name: one.name.clone(),
        path: reader.paths[edge.joint].clone(),
        kind: match one.class.as_str() {
            "Motor6D" => JointType::Motor6D,
            "Bone" => JointType::Bone,
            _ => JointType::AnimationConstraint,
        },
        parent: end(edge.parent, one.attachment1),
        child: end(edge.child, one.attachment2),
        enabled: edge.is_bone || one.enabled,
    }
}

/// Why the list isn't one rig, if it isn't.
fn not_a_rig(reader: &Reader<'_>, edges: &[Edge], container: bool) -> Option<NotARig> {
    if edges.is_empty() {
        return Some(NotARig {
            reason: "no_joints".into(),
            message: "This isn't a rig: it has no Motor6D, Bone or AnimationConstraint inside."
                .into(),
            rigs_inside: Vec::new(),
        });
    }
    // A model that holds several characters is no rig either. One of its own controllers would make it
    // one, with others mounted on it.
    let owners: BTreeSet<_> = reader
        .of_kind(Kind::Controller)
        .map(|i| reader.list[i].parent)
        .collect();
    if !container && (owners.contains(&Some(1)) || owners.len() < 2) {
        return None;
    }
    let mut inside = BTreeSet::new();
    for edge in edges {
        let mut above = reader.above(edge.joint);
        let model = above.find(|a| reader.list[*a].class == "Model");
        // One outside any model is named by the thing in the container that holds it.
        let top = || reader.above(edge.joint).last().unwrap_or(edge.joint);
        inside.insert(model.unwrap_or_else(top));
    }
    Some(NotARig {
        reason: "holds_rigs".into(),
        message: "This isn't one rig but something that holds rigs. Inspect one of `rigs_inside`."
            .into(),
        rigs_inside: inside
            .into_iter()
            .take(MOST_INSIDE)
            .map(|i| reader.end(i))
            .collect(),
    })
}

type Body = &'static [(&'static str, &'static str, &'static str)];

/// The body the rig's own `Humanoid` says it has.
fn body(reader: &Reader<'_>) -> Option<Body> {
    let mut controllers = reader.of_kind(Kind::Controller);
    let own = controllers
        .find(|i| reader.list[*i].parent == Some(1) && reader.list[*i].rig_type.is_some())?;
    match reader.list[own].rig_type.as_deref() {
        Some("R15") => Some(&R15),
        Some("R6") => Some(&R6),
        _ => None,
    }
}

/// The joints on the shortest way from `a` to `b`.
fn joints_between(
    next: &BTreeMap<usize, Vec<(usize, Option<usize>)>>,
    a: usize,
    b: usize,
) -> Vec<usize> {
    let mut from = BTreeMap::from([(a, None)]);
    let mut line = std::collections::VecDeque::from([a]);
    while let Some(at) = line.pop_front().filter(|at| *at != b) {
        for (to, by) in next.get(&at).into_iter().flatten() {
            from.entry(*to).or_insert_with(|| {
                line.push_back(*to);
                Some((at, *by))
            });
        }
    }
    let mut joints = BTreeSet::new();
    let mut at = b;
    while let Some(Some((before, by))) = from.get(&at) {
        joints.extend(*by);
        at = *before;
    }
    joints.into_iter().collect()
}

/// `joints` without those that can be taken away one after another because nothing leads to them.
/// `way` gives where a joint leads from and to.
fn without_starts(
    joints: &[(usize, usize, usize)],
    way: impl Fn((usize, usize, usize)) -> (usize, usize),
) -> Vec<(usize, usize, usize)> {
    let mut coming: BTreeMap<usize, usize> = BTreeMap::new();
    let mut going: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for joint in joints {
        let (from, to) = way(*joint);
        *coming.entry(to).or_default() += 1;
        going.entry(from).or_default().push(to);
    }
    let is_start = |i: &usize| !coming.contains_key(i);
    let mut starts: Vec<usize> = going.keys().copied().filter(is_start).collect();
    let mut gone = BTreeSet::new();
    while let Some(start) = starts.pop() {
        gone.insert(start);
        for to in going.get(&start).into_iter().flatten() {
            let left = coming.get_mut(to).expect("it was counted");
            *left -= 1;
            if *left == 0 {
                starts.push(*to);
            }
        }
    }
    let stays = |joint: &(usize, usize, usize)| !gone.contains(&way(*joint).0);
    joints.iter().copied().filter(stays).collect()
}

struct Checks<'a> {
    reader: &'a Reader<'a>,
    edges: &'a [Edge],
    faults: Vec<Fault>,
}

impl Checks<'_> {
    fn fault(&mut self, kind: FaultKind, joints: Vec<usize>, at: &[usize]) {
        self.faults.push(Fault {
            kind,
            message: kind.message().into(),
            joints,
            at: at.iter().map(|i| self.reader.end(*i)).collect(),
        });
    }

    fn run(mut self, body: Option<Body>, primary: Option<usize>) -> Vec<Fault> {
        self.each_joint();
        // Those that really pull on two parts.
        let list = self.reader.list;
        let working: Vec<(usize, usize, usize)> = self
            .edges
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.is_bone && list[e.joint].enabled)
            .filter_map(|(n, e)| e.sides().map(|(parent, child)| (n, parent, child)))
            .collect();
        let working = self.duplicates(&working);
        self.tree(&working);
        self.welds(&working);
        self.names(&working);
        if let Some(body) = body {
            self.body(&working, body);
        }
        self.loose(primary, body.is_some());
        self.faults
    }

    fn each_joint(&mut self) {
        let list = self.reader.list;
        for (n, edge) in self.edges.iter().enumerate() {
            if edge.is_bone {
                let holder = &list[edge.parent.unwrap_or(0)];
                let fits = matches!(holder.kind, Some(Kind::Part | Kind::Bone))
                    || holder.class == "Attachment";
                if !fits {
                    let bone = [edge.joint];
                    self.fault(FaultKind::BoneMisplaced, vec![n], &bone);
                }
                continue;
            }
            let ends = [edge.parent, edge.child];
            if ends.iter().any(Option::is_none) {
                self.fault(FaultKind::MissingPart, vec![n], &[]);
            } else if edge.sides().is_none() {
                self.fault(FaultKind::JoinedToItself, vec![n], &[]);
            }
            let outside: Vec<usize> = ends.into_iter().flatten().collect();
            let outside: Vec<usize> = outside.into_iter().filter(|i| list[*i].outside).collect();
            if !outside.is_empty() {
                self.fault(FaultKind::PartOutside, vec![n], &outside);
            }
            if !list[edge.joint].enabled {
                self.fault(FaultKind::Disabled, vec![n], &[]);
            } else if let Some((a, b)) = edge.sides()
                && list[a].anchored
                && list[b].anchored
            {
                self.fault(FaultKind::BothAnchored, vec![n], &[]);
            }
        }
    }

    /// Names joints between the same two parts, and gives back the first of each.
    fn duplicates(&mut self, working: &[(usize, usize, usize)]) -> Vec<(usize, usize, usize)> {
        let mut pairs: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
        for (n, a, b) in working {
            let pair = pairs.entry((*a.min(b), *a.max(b))).or_default();
            pair.push(*n);
        }
        for same in pairs.values().filter(|same| same.len() > 1) {
            self.fault(FaultKind::DuplicateJoint, same.clone(), &[]);
        }
        let first: BTreeSet<usize> = pairs.values().map(|same| same[0]).collect();
        let kept = working.iter().filter(|(n, ..)| first.contains(n));
        kept.copied().collect()
    }

    fn tree(&mut self, working: &[(usize, usize, usize)]) {
        let mut movers: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (n, _, child) in working {
            movers.entry(*child).or_default().push(*n);
        }
        for (part, by) in movers.iter().filter(|(_, by)| by.len() > 1) {
            self.fault(FaultKind::TwoParents, by.clone(), &[*part]);
        }
        // What is left once every chain is taken away, first from its start and then from its end,
        // goes round.
        let ahead = without_starts(working, |(_, parent, child)| (parent, child));
        let left = without_starts(&ahead, |(_, parent, child)| (child, parent));
        if !left.is_empty() {
            let joints = left.iter().map(|(n, ..)| *n).collect();
            self.fault(FaultKind::Loop, joints, &[]);
        }
    }

    /// Names each weld that ties together parts which joints should move against each other. Welds
    /// that only repeat others do no harm, and one between two anchored parts does nothing.
    fn welds(&mut self, working: &[(usize, usize, usize)]) {
        let list = self.reader.list;
        let (mut welded, mut held) = (Groups::new(list.len()), Groups::new(list.len()));
        for (_, a, b) in working {
            held.join(*a, *b);
        }
        // What each part is held to so far, and by which joint, if it is one.
        let mut next: BTreeMap<usize, Vec<(usize, Option<usize>)>> = BTreeMap::new();
        let mut hold = |a: usize, b: usize, by: Option<usize>| {
            next.entry(a).or_default().push((b, by));
            next.entry(b).or_default().push((a, by));
        };
        for (n, a, b) in working {
            hold(*a, *b, Some(*n));
        }
        let mut against = Vec::new();
        for i in self.reader.of_kind(Kind::Link) {
            let link = &list[i];
            let (true, true, Some(a), Some(b)) = (link.rigid, link.enabled, link.part1, link.part2)
            else {
                continue;
            };
            let (a, b) = (a - 1, b - 1);
            if (list[a].anchored && list[b].anchored) || welded.of(a) == welded.of(b) {
                continue;
            }
            welded.join(a, b);
            if held.of(a) == held.of(b) {
                against.push((i, a, b));
            } else {
                held.join(a, b);
                hold(a, b, None);
            }
        }
        for (weld, a, b) in against {
            self.fault(
                FaultKind::WeldedTogether,
                joints_between(&next, a, b),
                &[weld],
            );
        }
    }

    fn names(&mut self, working: &[(usize, usize, usize)]) {
        let list = self.reader.list;
        // A bone's name only has to be its own among the bones of the same part.
        let mut named: BTreeMap<(Option<usize>, &str), BTreeSet<usize>> = BTreeMap::new();
        for (_, _, child) in working {
            let name = list[*child].name.as_str();
            named.entry((None, name)).or_default().insert(*child);
        }
        for bone in self.edges.iter().filter(|e| e.is_bone).map(|e| e.joint) {
            let is_part = |a: &usize| list[*a].kind == Some(Kind::Part);
            let part = self.reader.above(bone).find(is_part).unwrap_or(0);
            let name = list[bone].name.as_str();
            named.entry((Some(part), name)).or_default().insert(bone);
        }
        for same in named.into_values().filter(|same| same.len() > 1) {
            let same: Vec<usize> = same.into_iter().collect();
            let joints = self.edges.iter().enumerate();
            let joints = joints.filter(|(_, e)| e.child.is_some_and(|c| same.contains(&c)));
            let joints = joints.map(|(n, _)| n).collect();
            self.fault(FaultKind::SameName, joints, &same);
        }
    }

    fn body(&mut self, working: &[(usize, usize, usize)], body: Body) {
        let list = self.reader.list;
        let is_body = |name: &str| name == ROOT_PART || body.iter().any(|(_, _, p)| *p == name);
        for (n, parent, child) in working {
            let (from, to) = (list[*parent].name.as_str(), list[*child].name.as_str());
            if to == ROOT_PART {
                self.fault(FaultKind::RootHasParent, vec![*n], &[*child]);
                continue;
            }
            if !is_body(from) || !is_body(to) {
                continue;
            }
            let name = list[self.edges[*n].joint].name.as_str();
            let fits = body.contains(&(name, from, to))
                || (body.iter().all(|(joint, ..)| *joint != name)
                    && body.iter().any(|(_, a, b)| (*a, *b) == (from, to)));
            if !fits {
                self.fault(FaultKind::WrongParts, vec![*n], &[*parent, *child]);
            }
        }
    }

    /// Groups of parts that nothing joins to the rest. A joint that is off still counts as joining:
    /// that it is off is a fault of its own.
    fn loose(&mut self, primary: Option<usize>, is_character: bool) {
        let list = self.reader.list;
        let mut groups = Groups::new(list.len());
        for one in list {
            let holds =
                one.kind == Some(Kind::Joint) || (one.kind == Some(Kind::Link) && one.enabled);
            if let (true, Some(a), Some(b)) = (holds, one.part1, one.part2) {
                groups.join(a - 1, b - 1);
            }
        }
        // By the first part of each group: its parts inside the rig, and how many joints it has.
        let mut found: BTreeMap<usize, (Vec<usize>, usize)> = BTreeMap::new();
        let mut held = BTreeSet::new();
        for i in self.reader.of_kind(Kind::Part) {
            let group = groups.of(i);
            // What is held from outside doesn't fall.
            if list[i].anchored || list[i].outside {
                held.insert(group);
            }
            if !list[i].outside && !self.reader.is_worn(i) {
                found.entry(group).or_default().0.push(i);
            }
        }
        for part in self.edges.iter().filter_map(|e| e.parent) {
            if let Some(group) = found.get_mut(&groups.of(part)) {
                group.1 += 1;
            }
        }
        let is_root = |i: &usize| is_character && list[*i].name == ROOT_PART;
        let main = found.iter().max_by_key(|(first, (parts, joints))| {
            (
                parts.iter().any(is_root),
                primary.is_some_and(|p| parts.contains(&p)),
                *joints,
                parts.len(),
                std::cmp::Reverse(**first),
            )
        });
        let Some(main) = main.map(|(group, _)| *group) else {
            return;
        };
        for (group, (parts, _)) in &found {
            if *group == main || held.contains(group) {
                continue;
            }
            // The one its own joints start from, if any.
            let child = |i: &usize| self.edges.iter().any(|e| !e.is_bone && e.child == Some(*i));
            let first = parts.iter().find(|i| !child(i)).unwrap_or(&parts[0]);
            self.fault(FaultKind::NotConnected, Vec::new(), &[*first]);
        }
    }
}

#[cfg(test)]
mod tests;
