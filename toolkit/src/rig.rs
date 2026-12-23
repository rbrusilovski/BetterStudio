//! Says what the joints of a rig connect and what is wrong with them (roadmap 2A, `rig.inspect`).
//!
//! It works on a plain list of the instances that matter ([`Instance`]), so it needs no Studio. The
//! adapter's `inspect_rig.luau` makes that list.
//!
//! A fault is only something that is wrong whatever the rig is for: a joint that can't move anything,
//! parts that fall off, or a part an animation can't tell from another. What is only unusual isn't
//! one. Names are the place's own, so data: they are in fields, never in a message.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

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
    /// Where its joints start: what joints move others from, and no joint moves. A sound rig can have
    /// more than one, such as a character with a turning piece welded on.
    pub roots: Vec<End>,
    /// Given when this may be several rigs and not one, such as cars grouped in a model or welded to
    /// their map: what to do then. Nothing in a place says for sure which it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub may_be_several: Option<String>,
    /// Every joint, in the place's own order.
    pub joints: Vec<Joint>,
    /// The standard R6 or R15 body parts a character lacks, if it has at least half of them. Not a
    /// fault: a character can be made without some.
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
    /// `holds_rigs`: the models in it that each hold parts joined to each other, at most 50. Inspect
    /// one of these. One can itself hold several that are fixed to each other, such as a map.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rigs_inside: Vec<End>,
    /// How many more there are than `rigs_inside` names. Inspect a smaller part to have them named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more_rigs: Option<usize>,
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
    /// A character has two body parts that belong together, and no joint between them.
    MissingJoint,
    /// A `Humanoid` says R6 and its body is R15, or the other way round.
    WrongRigType,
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
            Self::MissingJoint => {
                "No Motor6D or AnimationConstraint joins these two body parts, so an animation \
                 can't move the second one, whatever else holds it."
            }
            Self::WrongRigType => {
                "This Humanoid's RigType isn't its body's: it says R6 and the body parts are R15's, \
                 or the other way round."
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

const MAY_BE_SEVERAL: &str = "This may be several rigs grouped in one model, or fixed to something \
    they share, such as a map. If so, inspect the model of each by itself, and don't act on the faults \
    given here: separate rigs may share names, and nothing has to join them. If it is one rig, the \
    faults are real.";

/// The most rigs a [`NotARig`] names.
const MOST_INSIDE: usize = 50;

/// The most bytes the paths of all instances together may take. A character's take about 10 KB.
const MOST_PATH_BYTES: usize = 8 * 1024 * 1024;

/// About the most bytes a [`Rig`] may take, written as JSON. A joint names several paths, so this is
/// more than its instances' paths. A character takes about 10 KB, and 10,000 plain joints about 5 MB.
const MOST_ANSWER_BYTES: usize = 16 * 1024 * 1024;

/// What one instance, joint or fault takes in an answer besides its own text.
const FRAME_BYTES: usize = 100;

/// The answer would be too long: the instances are nested so deep, their names are so long, or the
/// faults name so many joints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooLong;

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

/// How many bytes `text` takes in JSON.
fn written(text: &str) -> usize {
    let byte = |b| match b {
        0..0x20 => 6,
        b'"' | b'\\' => 2,
        _ => 1,
    };
    text.bytes().map(byte).sum()
}

struct Reader<'a> {
    list: &'a [Instance],
    paths: Vec<String>,
    /// Which of those with its path an instance is, where there are several.
    nth: Vec<Option<usize>>,
    /// The first instance with each one's name. Comparing these takes no longer for a long name.
    name: Vec<usize>,
    /// The nearest thing above or at each instance that has a `Humanoid` or an `AnimationController`
    /// in it, or else the inspected instance: the character it belongs to. None outside.
    character: Vec<Option<usize>>,
    /// The nearest `Model` at or above each instance. None if that is the inspected one.
    model: Vec<Option<usize>>,
    /// How many instances each is below the inspected one.
    depth: Vec<usize>,
    /// What has a `Humanoid` or an `AnimationController` in it, but no part of a character: one in a
    /// head is still that character's.
    owners: BTreeSet<usize>,
    /// Whether each is in something a character wears or holds. Studio joins that to the character by
    /// itself, once it is in play.
    worn: Vec<bool>,
    /// The nearest part above each.
    part_above: Vec<Option<usize>>,
    /// How many bytes the answer may still take. None once it is too long: what is made after that is
    /// empty, and thrown away.
    left: Cell<Option<usize>>,
}

impl<'a> Reader<'a> {
    fn new(list: &'a [Instance]) -> Result<Self, TooLong> {
        let mut paths: Vec<String> = Vec::with_capacity(list.len());
        let mut bytes = 0;
        for (i, one) in list.iter().enumerate() {
            // Checked before each is made: deep nesting makes them long, one longer than the other.
            bytes += one.name.len() + one.parent.map_or(0, |p| paths[p - 1].len() + 1);
            if bytes > MOST_PATH_BYTES {
                return Err(TooLong);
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

        let mut names: HashMap<&str, usize> = HashMap::new();
        let first = list.iter().enumerate();
        let name = first.map(|(i, one)| *names.entry(&one.name).or_insert(i));
        let name = name.collect();

        let is_part = |i: usize| list[i].kind == Some(Kind::Part);
        let controllers = list.iter().filter(|one| one.kind == Some(Kind::Controller));
        let holders = controllers.filter_map(|c| c.parent).map(|p| p - 1);
        let holders: BTreeSet<usize> = holders.collect();
        let mut owners = BTreeSet::new();
        let (mut character, mut worn, mut part_above) = (vec![], vec![], vec![]);
        let (mut model, mut depth, mut owned) = (vec![], vec![0], vec![]);
        // Everything comes after what it is in.
        for (i, one) in list.iter().enumerate() {
            let up = one.parent.map(|p| p - 1);
            let above = up.and_then(|up| character[up]);
            let holds = holders.contains(&i) && !one.outside;
            // A controller in a part doesn't make that part a body.
            let is_character = i == 0 || (holds && !is_part(i));
            character.push(if is_character { Some(i) } else { above });
            let in_owned = up.is_some_and(|up| owned[up]);
            let is_owner = holds && !(in_owned && is_part(i));
            if is_owner {
                owners.insert(i);
            }
            owned.push(in_owned || is_owner);
            let is_model = i > 0 && one.class == "Model";
            model.push(if is_model {
                Some(i)
            } else {
                up.and_then(|up| model[up])
            });
            if i > 0 {
                depth.push(up.map_or(0, |up| depth[up] + 1));
            }
            // The inspected instance itself may be a tool: then its parts are the rig.
            let worn_class = |up: usize| {
                let class = list[up].class.as_str();
                up != 0 && ["Accessory", "Hat", "Accoutrement", "Tool"].contains(&class)
            };
            worn.push(up.is_some_and(|up| worn[up] || worn_class(up)));
            part_above.push(up.and_then(|up| {
                if is_part(up) {
                    Some(up)
                } else {
                    part_above[up]
                }
            }));
        }
        Ok(Self {
            list,
            nth,
            name,
            character,
            model,
            depth,
            owners,
            worn,
            part_above,
            left: Cell::new(Some(MOST_ANSWER_BYTES)),
            paths,
        })
    }

    /// Takes `bytes` from what the answer may still take, and says whether they were there.
    fn spend(&self, bytes: usize) -> bool {
        let left = self.left.get().and_then(|left| left.checked_sub(bytes));
        self.left.set(left);
        left.is_some()
    }

    /// `text` for the answer.
    fn text(&self, text: &str) -> String {
        // Its length first: writing it out is as long as it is.
        if self.left.get().is_some_and(|left| text.len() <= left) && self.spend(written(text)) {
            text.into()
        } else {
            self.left.set(None);
            String::new()
        }
    }

    fn end(&self, i: usize) -> End {
        self.spend(FRAME_BYTES);
        End {
            path: self.text(&self.paths[i]),
            class_name: self.text(&self.list[i].class),
            nth: self.nth[i],
            attachment: None,
            outside: self.list[i].outside,
        }
    }

    /// The character with a controller of its own that an instance belongs to.
    fn owner(&self, i: usize) -> Option<usize> {
        self.character[i].filter(|c| self.owners.contains(c))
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

/// A list that can be followed: every number in it leads somewhere.
#[derive(Debug, Clone, PartialEq)]
pub struct Listing {
    list: Vec<Instance>,
    container: bool,
    primary: Option<usize>,
}

impl Listing {
    /// `list`, the inspected instance first; None if it can't be followed. `container` says that it
    /// is a folder, a service or the like, and `primary` which one is the model's `PrimaryPart`.
    pub fn new(list: Vec<Instance>, container: bool, primary: Option<usize>) -> Option<Self> {
        let primary_there = primary.is_none_or(|p| (1..=list.len()).contains(&p));
        (primary_there && holds_together(&list)).then_some(Self {
            list,
            container,
            primary,
        })
    }

    /// Describes the rig it is. The time this takes grows little faster than the list and its answer;
    /// [`TooLong`] ends it before that answer grows past a fixed size.
    pub fn describe(&self) -> Result<Rig, TooLong> {
        let reader = Reader::new(&self.list)?;
        let rig = describe(&reader, self.container, self.primary);
        reader.left.get().map(|_| rig).ok_or(TooLong)
    }
}

fn describe(reader: &Reader<'_>, container: bool, primary: Option<usize>) -> Rig {
    let list = reader.list;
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
    let animators = reader.of_kind(Kind::Animator);
    let animated: HashSet<_> = animators.map(|a| list[a].parent).collect();
    let animated_by: Vec<Controller> = reader
        .of_kind(Kind::Controller)
        .map(|i| {
            reader.spend(FRAME_BYTES);
            Controller {
                path: reader.text(&reader.paths[i]),
                class_name: reader.text(&list[i].class),
                rig_type: list[i].rig_type.as_deref().map(|t| reader.text(t)),
                has_animator: animated.contains(&Some(i + 1)),
            }
        })
        .collect();
    let mut rig = Rig {
        is_rig: true,
        not_a_rig: not_a_rig(reader, &edges, container),
        counts: Counts {
            motor6d: count("Motor6D"),
            bone: count("Bone"),
            animation_constraint: count("AnimationConstraint"),
        },
        animated_by,
        roots: Vec::new(),
        may_be_several: None,
        joints: Vec::new(),
        missing_body_parts: Vec::new(),
        faults: Vec::new(),
    };
    if rig.not_a_rig.is_some() {
        rig.is_rig = false;
        return rig;
    }

    rig.joints = edges.iter().map(|e| joint(reader, e)).collect();
    let moved: BTreeSet<usize> = edges.iter().filter_map(|e| e.child).collect();
    let movers: BTreeSet<usize> = edges.iter().filter_map(|e| e.parent).collect();
    // Nothing after this can shorten it.
    if reader.left.get().is_none() {
        return rig;
    }
    let roots: Vec<usize> = movers.difference(&moved).copied().collect();
    rig.roots = roots.iter().map(|i| reader.end(*i)).collect();
    let characters = characters(reader);
    if let Some((character, body)) = characters.iter().find_map(|c| Some((c, c.body?))) {
        let names = std::iter::once(ROOT_PART).chain(body.iter().map(|(_, _, part)| *part));
        let missing = names.filter(|name| !character.parts.contains_key(name));
        rig.missing_body_parts = missing.map(str::to_string).collect();
    }
    let primary = primary.map(|p| p - 1);
    let mut apart = false;
    rig.faults = Checks {
        reader,
        edges: &edges,
        faults: Vec::new(),
        apart: &mut apart,
    }
    .run(&characters, primary);
    if apart || start_apart(reader, &roots, &characters) {
        reader.spend(MAY_BE_SEVERAL.len());
        rig.may_be_several = Some(MAY_BE_SEVERAL.into());
    }
    rig
}

/// Whether joints start at several places that aren't all of one character.
fn start_apart(reader: &Reader<'_>, roots: &[usize], characters: &[Character<'_>]) -> bool {
    let bodies = characters.iter().filter_map(|c| Some((c, c.body?)));
    let limbs = bodies.flat_map(|(c, body)| {
        let names = std::iter::once(ROOT_PART).chain(body.iter().map(|(_, _, part)| *part));
        names.filter_map(|name| Some((*c.parts.get(name)?, c.holder)))
    });
    let limbs: HashMap<usize, usize> = limbs.collect();
    let inside = roots.iter().filter(|i| !reader.list[**i].outside);
    let starts: BTreeSet<usize> = inside
        .map(|i| {
            let limb = limbs.get(i).copied();
            reader.owner(*i).or(limb).unwrap_or(*i)
        })
        .collect();
    starts.len() > 1
}

fn joint(reader: &Reader<'_>, edge: &Edge) -> Joint {
    let one = &reader.list[edge.joint];
    let end = |i: Option<usize>, attachment: Option<usize>| {
        // A side with an attachment that is in no part still says which attachment it is.
        let attachment = attachment.map(|a| a - 1);
        let mut end = reader.end(i.or(attachment)?);
        end.attachment = attachment.map(|a| reader.text(&reader.paths[a]));
        Some(end)
    };
    reader.spend(FRAME_BYTES);
    Joint {
        name: reader.text(&one.name),
        path: reader.text(&reader.paths[edge.joint]),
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
            more_rigs: None,
        });
    }
    // A model that holds several characters is no rig either. One of its own controllers would make it
    // one, with others mounted on it.
    let list = reader.list;
    let owners = &reader.owners;
    let mut owned = vec![0; list.len()];
    for i in (0..list.len()).rev() {
        owned[i] += usize::from(owners.contains(&i));
        if let Some(parent) = list[i].parent {
            owned[parent - 1] += owned[i];
        }
    }
    let holds_several = |i: usize| !owners.contains(&i) && owned[i] > 1;
    if !container && !holds_several(0) {
        return None;
    }
    let inside = rigs_inside(reader, edges, holds_several);
    let message = if inside.is_empty() {
        "This isn't one rig: it holds joints between things that are in no model together, so there \
         is no model to inspect."
    } else {
        "This isn't one rig but something that holds rigs. Inspect one of `rigs_inside`."
    };
    let more = inside.len().saturating_sub(MOST_INSIDE);
    let named = inside.into_iter().take(MOST_INSIDE);
    Some(NotARig {
        reason: "holds_rigs".into(),
        message: message.into(),
        rigs_inside: named.map(|i| reader.end(i)).collect(),
        more_rigs: (more > 0).then_some(more),
    })
}

/// The models in the inspected instance that are each one rig: the smallest that holds all parts that
/// joints and links hold together, or the character it is part of. So a car is named once, and not its
/// wheels, but a model that only groups cars isn't. What holds two of them together outside any model
/// that could be one rig, such as a truck's hitch in a folder, doesn't make them one.
fn rigs_inside(
    reader: &Reader<'_>,
    edges: &[Edge],
    holds_several: impl Fn(usize) -> bool,
) -> BTreeSet<usize> {
    let (list, model, depth) = (reader.list, &reader.model, &reader.depth);
    // The nearest thing with a controller at or above each instance, but not the inspected one.
    let mut owner = vec![None];
    for (i, one) in list.iter().enumerate().skip(1) {
        let is_owner = reader.owners.contains(&i);
        let up = one.parent.map_or(0, |p| p - 1);
        owner.push(if is_owner { Some(i) } else { owner[up] });
    }
    // The nearest instance that is at or above both. `jump` leads far up from each, always as far from
    // two at the same depth, so that finding it takes few steps however deep they are.
    let up = |i: usize| list[i].parent.map_or(0, |p| p - 1);
    let mut jump = vec![0; list.len()];
    for i in 1..list.len() {
        let (above, far) = (up(i), jump[up(i)]);
        let is_even = depth[above] - depth[far] == depth[far] - depth[jump[far]];
        jump[i] = if is_even { jump[far] } else { above };
    }
    let over_both = |mut a: usize, mut b: usize| {
        if depth[a] < depth[b] {
            std::mem::swap(&mut a, &mut b);
        }
        while depth[a] > depth[b] {
            a = if depth[jump[a]] >= depth[b] {
                jump[a]
            } else {
                up(a)
            };
        }
        while a != b {
            (a, b) = if jump[a] == jump[b] {
                (up(a), up(b))
            } else {
                (jump[a], jump[b])
            };
        }
        a
    };
    // The model that could be the one rig an instance is in.
    let home = |i: usize| model[i].filter(|m| !holds_several(*m));

    // What each joint holds that is inside; one that holds nothing is only where it is.
    let ends = |edge: &Edge| -> Vec<usize> {
        let first = match reader.part_above[edge.joint] {
            Some(part) if edge.is_bone => Some(part),
            _ => edge.parent,
        };
        let ends = [first, edge.child].into_iter().flatten();
        let ends: Vec<usize> = ends.filter(|i| !list[*i].outside).collect();
        if ends.is_empty() {
            list[edge.joint].parent.map(|p| p - 1).into_iter().collect()
        } else {
            ends
        }
    };
    let held: Vec<Vec<usize>> = edges.iter().map(ends).collect();
    let links = reader.of_kind(Kind::Link).filter(|i| list[*i].enabled);
    let links = links.filter_map(|i| Some(vec![list[i].part1? - 1, list[i].part2? - 1]));
    let links = links.filter(|ends| ends.iter().all(|i| !list[*i].outside));
    let links: Vec<Vec<usize>> = links.collect();

    // Each group of parts held together, and the nearest instance over all of it. Only what is in one
    // home joins a group. Two homes with a part in common are one in the other, so a group has a home
    // too.
    let mut groups = Groups::new(list.len());
    let mut over: Vec<usize> = (0..list.len()).collect();
    for ends in held.iter().chain(&links).filter(|ends| ends.len() == 2) {
        if home(over_both(ends[0], ends[1])).is_some() {
            let (a, b) = (groups.of(ends[0]), groups.of(ends[1]));
            let both = over_both(over[a], over[b]);
            groups.join(a, b);
            over[groups.of(a)] = both;
        }
    }
    let mut found = BTreeSet::new();
    for ends in &held {
        let Some(over_ends) = ends.iter().copied().reduce(over_both) else {
            continue;
        };
        if home(over_ends).is_some() {
            let rig = home(over[groups.of(ends[0])]);
            found.extend(rig.map(|rig| owner[rig].unwrap_or(rig)));
        } else if over_ends != 0 && ends.iter().all(|i| model[*i].is_none()) {
            found.insert(owner[over_ends].unwrap_or(over_ends));
        }
    }
    // One in another is part of it, or shows once that is inspected.
    let mut in_found = vec![false];
    for one in list.iter().skip(1) {
        let up = one.parent.map(|p| p - 1);
        in_found.push(up.is_some_and(|up| in_found[up] || found.contains(&up)));
    }
    found.retain(|i| !in_found[*i]);
    found
}

type Body = &'static [(&'static str, &'static str, &'static str)];

/// A character in the rig: what holds a `Humanoid` or an `AnimationController`, and its parts. The
/// inspected instance is one too, whatever it holds.
struct Character<'a> {
    holder: usize,
    humanoid: Option<usize>,
    parts: HashMap<&'a str, usize>,
    /// The body its parts make, if it has at least half of one. A creature with parts of its own, and
    /// a `Humanoid` that says R6 because every new one does, has none.
    body: Option<Body>,
    /// Whether the `Humanoid` says it is the other body.
    wrong_type: bool,
}

/// The characters in the rig, its own first.
fn characters<'a>(reader: &Reader<'a>) -> Vec<Character<'a>> {
    let list = reader.list;
    let mut humanoids: HashMap<usize, usize> = HashMap::new();
    let mut holders = BTreeSet::from([0]);
    for i in reader.of_kind(Kind::Controller) {
        if let Some(holder) = list[i].parent.map(|p| p - 1) {
            holders.insert(holder);
            if list[i].rig_type.is_some() {
                humanoids.entry(holder).or_insert(i);
            }
        }
    }
    // One pass over all parts, not one for each character. Of those with one name, the nearest to it is
    // its own: a pet it carries may have a head too.
    let mut parts: HashMap<usize, HashMap<&'a str, usize>> = HashMap::new();
    for i in reader.of_kind(Kind::Part).filter(|i| !reader.worn[*i]) {
        if let Some(holder) = reader.character[i] {
            let own = parts.entry(holder).or_default();
            let first = own.entry(list[i].name.as_str()).or_insert(i);
            if reader.depth[i] < reader.depth[*first] {
                *first = i;
            }
        }
    }
    let described = holders.into_iter().map(|holder| {
        let parts = parts.remove(&holder).unwrap_or_default();
        let is_body = |body: &Body| {
            let there = body.iter().filter(|(_, _, p)| parts.contains_key(p));
            let there = there.count() + usize::from(parts.contains_key(ROOT_PART));
            there * 2 > body.len()
        };
        let humanoid = humanoids.get(&holder).copied();
        let (said, other): (Body, Body) = match humanoid.map(|h| list[h].rig_type.as_deref()) {
            Some(Some("R15")) => (&R15, &R6),
            _ => (&R6, &R15),
        };
        let body = [said, other].into_iter().find(is_body);
        let wrong_type = humanoid.is_some() && !is_body(&said) && body.is_some();
        Character {
            holder,
            humanoid,
            parts,
            body,
            wrong_type,
        }
    });
    described.collect()
}

/// What holds each part, as a tree: the one it was reached from, and the joint between them, if it is
/// one and not a weld.
struct Tree {
    up: Vec<Option<(usize, Option<usize>)>>,
    depth: Vec<usize>,
}

impl Tree {
    fn new(next: &[Vec<(usize, Option<usize>)>]) -> Self {
        let mut up = vec![None; next.len()];
        let mut depth = vec![0; next.len()];
        let mut seen = vec![false; next.len()];
        for start in 0..next.len() {
            let mut line = VecDeque::from([start]);
            if std::mem::replace(&mut seen[start], true) {
                continue;
            }
            while let Some(at) = line.pop_front() {
                for (to, by) in &next[at] {
                    if !std::mem::replace(&mut seen[*to], true) {
                        up[*to] = Some((at, *by));
                        depth[*to] = depth[at] + 1;
                        line.push_back(*to);
                    }
                }
            }
        }
        Self { up, depth }
    }

    /// The joints on the way from `a` to `b`. Each step is spent, so that many long ways end too.
    fn joints_between(&self, reader: &Reader<'_>, mut a: usize, mut b: usize) -> Vec<usize> {
        let mut joints = BTreeSet::new();
        while a != b && reader.spend(8) {
            if self.depth[a] < self.depth[b] {
                std::mem::swap(&mut a, &mut b);
            }
            let Some((up, by)) = self.up[a] else {
                break;
            };
            joints.extend(by);
            a = up;
        }
        joints.into_iter().collect()
    }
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
    /// Whether a fault is one that separate rigs in one model would have too.
    apart: &'a mut bool,
}

impl Checks<'_> {
    fn fault(&mut self, kind: FaultKind, joints: Vec<usize>, at: &[usize]) {
        let bytes = FRAME_BYTES + kind.message().len() + 8 * joints.len();
        if !self.reader.spend(bytes) {
            return;
        }
        self.faults.push(Fault {
            kind,
            message: kind.message().into(),
            joints,
            at: at.iter().map(|i| self.reader.end(*i)).collect(),
        });
    }

    fn run(mut self, characters: &[Character<'_>], primary: Option<usize>) -> Vec<Fault> {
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
        self.bodies(&working, characters);
        let root = characters.first().and_then(|c| c.parts.get(ROOT_PART));
        self.loose(primary, root.copied());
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
        let mut next: Vec<Vec<(usize, Option<usize>)>> = vec![Vec::new(); list.len()];
        let mut hold = |a: usize, b: usize, by: Option<usize>| {
            next[a].push((b, by));
            next[b].push((a, by));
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
        let tree = Tree::new(&next);
        let direct = working.iter().map(|(n, a, b)| ((*a.min(b), *a.max(b)), *n));
        let direct: HashMap<(usize, usize), usize> = direct.collect();
        for (weld, a, b) in against {
            // A joint straight between the two is what the weld works against, whatever way round
            // there is.
            let joints = match direct.get(&(a.min(b), a.max(b))) {
                Some(joint) => vec![*joint],
                None => tree.joints_between(self.reader, a, b),
            };
            self.fault(FaultKind::WeldedTogether, joints, &[weld]);
        }
    }

    fn names(&mut self, working: &[(usize, usize, usize)]) {
        // A bone's name only has to be its own among the bones of the same part.
        let mut named: BTreeMap<(Option<usize>, usize), BTreeSet<usize>> = BTreeMap::new();
        for (_, _, child) in working {
            let name = self.reader.name[*child];
            named.entry((None, name)).or_default().insert(*child);
        }
        for bone in self.edges.iter().filter(|e| e.is_bone).map(|e| e.joint) {
            let part = self.reader.part_above[bone].unwrap_or(0);
            let name = self.reader.name[bone];
            named.entry((Some(part), name)).or_default().insert(bone);
        }
        let mut moving: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (n, edge) in self.edges.iter().enumerate() {
            if let Some(child) = edge.child {
                moving.entry(child).or_default().push(n);
            }
        }
        // The character with a controller that a part belongs to, or else its model.
        let whose = |i: &usize| {
            let owner = self.reader.owner(*i);
            (owner, self.reader.model[*i].filter(|_| owner.is_none()))
        };
        for same in named.into_values().filter(|same| same.len() > 1) {
            let owners: BTreeSet<_> = same.iter().map(whose).collect();
            *self.apart |= owners.len() > 1;
            let same: Vec<usize> = same.into_iter().collect();
            let joints = same.iter().filter_map(|child| moving.get(child));
            let mut joints: Vec<usize> = joints.flatten().copied().collect();
            joints.sort_unstable();
            self.fault(FaultKind::SameName, joints, &same);
        }
    }

    fn bodies(&mut self, working: &[(usize, usize, usize)], characters: &[Character<'_>]) {
        let list = self.reader.list;
        let of = |i: usize| self.reader.character[i];
        let by_holder: HashMap<usize, &Character<'_>> =
            characters.iter().map(|c| (c.holder, c)).collect();
        let mut wrong = Vec::new();
        for (n, parent, child) in working {
            // A joint between two characters, such as a rider's, is no part of either body.
            let Some(character) = of(*child).filter(|c| of(*parent) == Some(*c)) else {
                continue;
            };
            let Some(character) = by_holder.get(&character) else {
                continue;
            };
            let (from, to) = (list[*parent].name.as_str(), list[*child].name.as_str());
            if to == ROOT_PART && (character.humanoid.is_some() || character.body.is_some()) {
                wrong.push((FaultKind::RootHasParent, *n, vec![*child]));
                continue;
            }
            let Some(body) = character.body else {
                continue;
            };
            let Some(own) = body.iter().find(|(_, _, part)| *part == to) else {
                continue;
            };
            if from != ROOT_PART && body.iter().all(|(_, _, part)| *part != from) {
                continue;
            }
            let name = list[self.edges[*n].joint].name.as_str();
            let named = body.iter().find(|(joint, ..)| *joint == name);
            // Without the part it should be on, a part may be on another.
            let fits = from == own.1 || !character.parts.contains_key(own.1);
            if !fits || named.is_some_and(|named| named != own) {
                wrong.push((FaultKind::WrongParts, *n, vec![*parent, *child]));
            }
        }
        for (kind, n, at) in wrong {
            self.fault(kind, vec![n], &at);
        }
        self.missing_joints(characters);
        for character in characters.iter().filter(|c| c.wrong_type) {
            let humanoid = character.humanoid.as_slice();
            self.fault(FaultKind::WrongRigType, Vec::new(), humanoid);
        }
    }

    /// Names body parts that belong together and that no joint moves against each other, whatever else
    /// holds them. The joint may also be on the way through parts that aren't of the standard body, such
    /// as a neck piece. One that is there but turned off, or lacks a side, has a fault of its own.
    fn missing_joints(&mut self, characters: &[Character<'_>]) {
        let (list, reader) = (self.reader.list, self.reader);
        // For each part of a standard body, its character's own with that name. Another beside it, in
        // the same place, counts as it; one elsewhere, such as a pet's or a puppet's, doesn't.
        let mut standard: Vec<Option<usize>> = vec![None; list.len()];
        let by_holder: HashMap<usize, &Character<'_>> =
            characters.iter().map(|c| (c.holder, c)).collect();
        for i in reader.of_kind(Kind::Part).filter(|i| !reader.worn[*i]) {
            let character = reader.character[i].and_then(|c| by_holder.get(&c));
            let Some((character, body)) = character.and_then(|c| Some((c, c.body?))) else {
                continue;
            };
            let name = list[i].name.as_str();
            if name == ROOT_PART || body.iter().any(|(_, _, part)| *part == name) {
                let own = character.parts.get(name).copied();
                standard[i] = own.filter(|own| list[*own].parent == list[i].parent);
            }
        }

        // Each hold between two parts of one character, and whether it is a joint.
        let joints = self.edges.iter().filter(|e| !e.is_bone);
        let joints = joints.filter_map(|e| e.sides()).map(|(a, b)| (a, b, true));
        let welds = reader.of_kind(Kind::Link).map(|i| &list[i]);
        let welds = welds.filter(|link| link.rigid && link.enabled);
        let welds = welds.filter_map(|link| Some((link.part1? - 1, link.part2? - 1, false)));
        let holds: Vec<(usize, usize, bool)> = joints
            .chain(welds)
            .filter(|(a, b, _)| {
                reader.character[*a].is_some() && reader.character[*a] == reader.character[*b]
            })
            .collect();
        let mut direct = HashSet::new();
        // The other parts, grouped by all that holds them, and by welds alone.
        let (mut moving, mut stuck) = (Groups::new(list.len()), Groups::new(list.len()));
        for (a, b, is_joint) in &holds {
            match (standard[*a], standard[*b]) {
                (Some(a), Some(b)) if *is_joint => {
                    direct.insert((a.min(b), a.max(b)));
                }
                (None, None) => {
                    moving.join(*a, *b);
                    if !is_joint {
                        stuck.join(*a, *b);
                    }
                }
                _ => {}
            }
        }
        // The groups each standard part is held to.
        let mut to_moving: HashMap<usize, HashSet<usize>> = HashMap::new();
        let mut to_stuck: HashMap<usize, HashSet<usize>> = HashMap::new();
        for (a, b, is_joint) in &holds {
            let (part, other) = match (standard[*a], standard[*b]) {
                (Some(part), None) => (part, *b),
                (None, Some(part)) => (part, *a),
                _ => continue,
            };
            to_moving.entry(part).or_default().insert(moving.of(other));
            if !is_joint {
                to_stuck.entry(part).or_default().insert(stuck.of(other));
            }
        }
        let share = |held: &HashMap<usize, HashSet<usize>>, a: usize, b: usize| {
            let both = held.get(&a).zip(held.get(&b));
            both.is_some_and(|(a, b)| !a.is_disjoint(b))
        };

        // Joints that lack a side, or have the same one twice, by character and name: what they do hold.
        let mut broken: HashMap<(usize, &str), Vec<Vec<usize>>> = HashMap::new();
        for edge in self.edges {
            if let (Some(character), None, false) =
                (reader.character[edge.joint], edge.sides(), edge.is_bone)
            {
                let sides = [edge.parent, edge.child].into_iter().flatten();
                let sides = sides.map(|i| standard[i].unwrap_or(i)).collect();
                let name = list[edge.joint].name.as_str();
                broken.entry((character, name)).or_default().push(sides);
            }
        }

        let mut missing = Vec::new();
        for character in characters {
            for (joint, parent, child) in character.body.into_iter().flatten() {
                let parts = character.parts.get(parent).zip(character.parts.get(child));
                let Some((a, b)) = parts.map(|(a, b)| (*a, *b)) else {
                    continue;
                };
                let is_joined = direct.contains(&(a.min(b), a.max(b)))
                    || (share(&to_moving, a, b) && !share(&to_stuck, a, b));
                let mut named = broken
                    .get(&(character.holder, *joint))
                    .into_iter()
                    .flatten();
                if !is_joined && !named.any(|sides| sides.iter().all(|i| [a, b].contains(i))) {
                    missing.push([a, b]);
                }
            }
        }
        for at in missing {
            self.fault(FaultKind::MissingJoint, Vec::new(), &at);
        }
    }

    /// Groups of parts that nothing joins to the rest. A joint that is off still counts as joining:
    /// that it is off is a fault of its own.
    fn loose(&mut self, primary: Option<usize>, root: Option<usize>) {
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
            if !list[i].outside && !self.reader.worn[i] {
                found.entry(group).or_default().0.push(i);
            }
        }
        for part in self.edges.iter().filter_map(|e| e.parent) {
            if let Some(group) = found.get_mut(&groups.of(part)) {
                group.1 += 1;
            }
        }
        let main = found.iter().max_by_key(|(first, (parts, joints))| {
            (
                root.is_some_and(|r| parts.contains(&r)),
                primary.is_some_and(|p| parts.contains(&p)),
                *joints,
                parts.len(),
                std::cmp::Reverse(**first),
            )
        });
        let Some(main) = main.map(|(group, _)| *group) else {
            return;
        };
        let moved = self.edges.iter().filter(|e| !e.is_bone);
        let moved: HashSet<usize> = moved.filter_map(|e| e.child).collect();
        for (group, (parts, _)) in &found {
            if *group == main || held.contains(group) {
                continue;
            }
            // The one its own joints start from, if any.
            let first = parts.iter().find(|i| !moved.contains(i));
            let first = first.unwrap_or(&parts[0]);
            // A part of a character with a controller belongs to it, wherever it is.
            *self.apart |=
                self.reader.owner(*first).is_none() && self.reader.model[*first].is_some();
            self.fault(FaultKind::NotConnected, Vec::new(), &[*first]);
        }
    }
}

#[cfg(test)]
mod tests;
