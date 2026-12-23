//! What Blender is given of a file. Every field that may be in a copy is in [`KEPT`] or
//! [`CONSTRAINTS`]; all else in a kept struct is set to zero. Of numbers that choose between things
//! only the ones that Blender knows are let through, because it looks some of them up unchecked.
//!
//! Every pointer that stays leads to a block of the type its field is declared to have, with at least
//! as many elements as the struct says, so that Blender can't take one thing for another. What
//! doesn't fit isn't repaired: the file is refused.
//!
//! No formula of a driver is ever in a copy, not even one that Blender could work out by itself. So
//! Blender has no text that it could take for Python, whatever is wrong with a file or missed here.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;

use super::dna::{Dna, Field, Kind, View, address, up_to_end};
use super::paths::{Leads, leads};
use super::shapes::shape;
use super::{Blend, BlendError, Block, Item, Result};

/// How a field is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keep {
    /// A pointer to another data-block, if that is kept too.
    Item,
    /// A pointer to one struct of the declared type.
    One,
    /// A pointer to as many elements of the declared type as the named field says.
    Many(&'static str),
    /// A pointer to as many pointers as the named field says, each to one data-block or struct.
    Table(&'static str),
    /// A list of structs of this type.
    List(&'static str),
    /// A pointer to a data-block that is stored inside this one.
    Inside,
    /// Structs in the struct itself.
    Within,
    /// A pointer to a struct that something else here leads to as well.
    Near,
    /// A pointer to a text.
    Text,
    /// A text in the struct itself: a name, never a path.
    Name,
    /// The same for the name of a data-block or of an action's slot, with its two letters.
    ItemName,
    /// How a driver works its value out, but never by a formula.
    Driver,
    /// Any number, or several.
    Number,
    /// A number that chooses between things, from the first to the last.
    From(i64, i64),
    /// These bits of a number.
    Flags(i64),
    /// This number, whatever was there.
    Always(i64),
}

use Keep::{
    Always, Driver, Flags, From, Inside, Item as ToItem, ItemName, List, Many, Name, Near, Number,
    One, Table, Text, Within,
};

/// How much room Blender itself has for a text, with its end mark. A file can say that it has more. Then
/// Blender cuts the text off, and what it reads isn't what was checked here.
fn room(keep: Keep, opens_in: (u32, u32)) -> usize {
    match keep {
        ItemName if opens_in >= (5, 0) => 258,
        ItemName => 66,
        _ => 64,
    }
}

/// The same for a library's path.
const PATH_ROOM: usize = 1024;

/// What is kept of one struct, by field.
type Kept = &'static [(&'static str, Keep)];

/// Every field that is kept, by struct. The names are those in files since Blender 2.8, some of
/// which differ from those in Blender's code. Where two are the same thing, it was renamed.
const KEPT: &[(&str, Kept)] = &[
    (
        "FileGlobal",
        &[
            ("curscene", ToItem),
            // By these Blender knows how to bring an older file up to date.
            ("subvstr", Number),
            ("subversion", Number),
            ("minversion", Number),
            ("minsubversion", Number),
        ],
    ),
    (
        "ID",
        // Its one flag says that it is stored inside another. What is packed into the file gets two
        // more fields ([`Copy::pack`]).
        &[
            ("name", ItemName),
            ("lib", ToItem),
            ("flag", Flags(1 << 10)),
        ],
    ),
    ("Library", &[("archive_parent_library", ToItem)]),
    (
        "Scene",
        &[
            ("master_collection", Inside),
            ("view_layers", List("ViewLayer")),
            // Blender refuses a file without them, but nothing in them is needed.
            ("toolsettings", One),
            ("r", Within),
            ("unit", Within),
        ],
    ),
    (
        "RenderData",
        // The frame, and how Blender counts them.
        &[
            ("cfra", Number),
            ("subframe", Number),
            ("images", Number),
            ("framapto", Number),
            ("framelen", Number),
        ],
    ),
    (
        "UnitSettings",
        &[
            ("system", From(0, 2)),
            ("scale_length", Number),
            ("length_unit", From(-1, 6)),
        ],
    ),
    // Blender works out again what is in it, from the scene's collections. So nothing says which
    // objects are hidden: those have a place too, and Blender wouldn't work it out for them.
    ("ViewLayer", &[("name", Name)]),
    (
        "Collection",
        &[
            ("owner_id", ToItem),
            ("gobject", List("CollectionObject")),
            ("children", List("CollectionChild")),
        ],
    ),
    ("CollectionObject", &[("ob", ToItem)]),
    ("CollectionChild", &[("collection", ToItem)]),
    (
        "Object",
        // Not its mode: a mesh in Edit Mode reads as one with parts missing.
        &[
            ("type", Number),
            ("adt", One),
            ("parent", ToItem),
            ("partype", From(0, 7)),
            ("par1", From(0, i32::MAX as i64)),
            ("par2", From(0, i32::MAX as i64)),
            ("par3", From(0, i32::MAX as i64)),
            ("parsubstr", Name),
            ("parentinv", Number),
            ("parent_bone_head_tail_factor", Number),
            ("data", ToItem),
            ("totcol", Number),
            ("mat", Table("totcol")),
            ("matbits", Many("totcol")),
            ("constraints", List("bConstraint")),
            ("pose", One),
            ("dup_group", ToItem),
            // That it shows the collection above.
            ("transflag", Flags(1 << 8)),
            ("loc", Number),
            ("dloc", Number),
            ("size", Number),
            ("dsize", Number),
            ("dscale", Number),
            ("rot", Number),
            ("drot", Number),
            ("quat", Number),
            ("dquat", Number),
            ("rotAxis", Number),
            ("drotAxis", Number),
            ("rotAngle", Number),
            ("drotAngle", Number),
            ("rotmode", ROTATION),
        ],
    ),
    ("Material", &[]),
    // What the numbers count is looked at with the mesh.
    (
        "Mesh",
        &[
            ("mat", Table("totcol")),
            ("totcol", Number),
            ("totvert", Number),
            ("totedge", Number),
            ("totface", Number),
            ("totpoly", Number),
            ("totloop", Number),
        ],
    ),
    // What moves an object.
    (
        "AnimData",
        &[
            ("action", ToItem),
            ("slot_handle", Number),
            ("slot_name", ItemName),
            ("drivers", List("FCurve")),
        ],
    ),
    (
        "bAction",
        &[
            ("curves", List("FCurve")),
            ("layer_array", Table("layer_array_num")),
            ("layer_array_num", Number),
            ("slot_array", Table("slot_array_num")),
            ("slot_array_num", Number),
            (
                "strip_keyframe_data_array",
                Table("strip_keyframe_data_array_num"),
            ),
            ("strip_keyframe_data_array_num", Number),
            ("last_slot_handle", Number),
            // That it is switched off.
            ("flag", Flags(1 << 9)),
            ("idroot", Number),
        ],
    ),
    (
        "ActionSlot",
        &[("name", ItemName), ("idtype", Number), ("handle", Number)],
    ),
    (
        "ActionLayer",
        &[
            ("name", Name),
            ("influence", Number),
            ("layer_mix_mode", From(0, 4)),
            ("strip_array", Table("strip_array_num")),
            ("strip_array_num", Number),
        ],
    ),
    (
        "ActionStrip",
        &[
            ("strip_type", From(0, 0)),
            ("data_index", Number),
            ("frame_start", Number),
            ("frame_end", Number),
            ("frame_offset", Number),
        ],
    ),
    (
        "ActionStripKeyframeData",
        &[
            ("channelbag_array", Table("channelbag_array_num")),
            ("channelbag_array_num", Number),
        ],
    ),
    (
        "ActionChannelBag",
        &[
            ("slot_handle", Number),
            ("fcurve_array", Table("fcurve_array_num")),
            ("fcurve_array_num", Number),
        ],
    ),
    (
        "FCurve",
        &[
            ("driver", One),
            ("modifiers", List("FModifier")),
            ("bezt", Many("totvert")),
            ("fpt", Many("totvert")),
            ("totvert", Number),
            ("rna_path", Text),
            ("array_index", Number),
            ("extend", From(0, 1)),
            // That it is off, or that its values are whole or go in steps. One that doesn't lead to
            // a number that places something is off here.
            ("flag", Flags(0b1_1000_0101_0000)),
        ],
    ),
    (
        "BezTriple",
        &[
            ("vec", Number),
            ("ipo", From(0, 12)),
            ("easing", From(0, 3)),
            ("back", Number),
            ("amplitude", Number),
            ("period", Number),
        ],
    ),
    ("FPoint", &[("vec", Number)]),
    (
        "FModifier",
        &[
            ("name", Name),
            ("curve", Near),
            ("type", Number),
            // That it is off, or only for some frames, or only partly there.
            ("flag", Flags(0b11_1001)),
            ("influence", Number),
            ("sfra", Number),
            ("efra", Number),
            ("blendin", Number),
            ("blendout", Number),
        ],
    ),
    (
        "FMod_Cycles",
        &[
            ("before_mode", From(0, 3)),
            ("after_mode", From(0, 3)),
            ("before_cycles", Number),
            ("after_cycles", Number),
        ],
    ),
    (
        "FMod_Noise",
        &[
            ("size", Number),
            ("strength", Number),
            ("phase", Number),
            ("offset", Number),
            ("depth", From(0, i16::MAX as i64)),
            ("modification", From(0, 3)),
            ("roughness", Number),
            ("lacunarity", Number),
            ("legacy_noise", From(0, 1)),
        ],
    ),
    ("FMod_Limits", &[("flag", Number), ("rect", Within)]),
    (
        "rctf",
        &[
            ("xmin", Number),
            ("xmax", Number),
            ("ymin", Number),
            ("ymax", Number),
        ],
    ),
    (
        "FMod_Stepped",
        &[
            ("step_size", Number),
            ("offset", Number),
            ("start_frame", Number),
            ("end_frame", Number),
            ("flag", Number),
        ],
    ),
    (
        "ChannelDriver",
        &[("type", Driver), ("variables", List("DriverVar"))],
    ),
    (
        "DriverVar",
        &[
            ("name", Name),
            ("type", From(0, 4)),
            ("num_targets", From(0, 8)),
            ("targets", Within),
        ],
    ),
    (
        "DriverTarget",
        &[
            ("id", ToItem),
            ("rna_path", Text),
            ("pchan_name", Name),
            ("transChan", From(0, 10)),
            ("rotation_mode", MEASURED_ROTATION),
            ("context_property", From(0, 1)),
            // What it leads to, and in which space.
            ("flag", Flags(0b1111)),
            ("options", Flags(1)),
            ("fallback_value", Number),
        ],
    ),
    (
        "bConstraint",
        &[
            ("name", Name),
            ("type", Number),
            // That it is off, in one of two ways.
            ("flag", Flags(1 << 9 | 1 << 2)),
            ("ownspace", From(0, 6)),
            ("tarspace", From(0, 6)),
            ("space_object", ToItem),
            ("space_subtarget", Name),
            ("enforce", Number),
            ("headtail", Number),
        ],
    ),
    (
        "bConstraintTarget",
        &[("tar", ToItem), ("subtarget", Name), ("weight", Number)],
    ),
    // The bones that something can be attached to. What bends a bone isn't kept.
    (
        "bArmature",
        &[
            ("bonebase", List("Bone")),
            // That it is in its rest position.
            ("flag", Flags(1)),
        ],
    ),
    (
        "Bone",
        &[
            ("name", Name),
            ("parent", Near),
            ("childbase", List("Bone")),
            ("roll", Number),
            ("head", Number),
            ("tail", Number),
            ("bone_mat", Number),
            ("arm_head", Number),
            ("arm_tail", Number),
            ("arm_mat", Number),
            ("arm_roll", Number),
            ("length", Number),
            // How far round it something is moved by it, if a constraint goes by that.
            ("dist", Number),
            ("weight", Number),
            ("rad_head", Number),
            ("rad_tail", Number),
            ("flag", Number),
            ("inherit_scale_mode", From(0, 5)),
        ],
    ),
    (
        "bPose",
        // Its flag has Blender match these with the bones, and link them up, before it uses them.
        &[("chanbase", List("bPoseChannel")), ("flag", Always(1))],
    ),
    (
        "bPoseChannel",
        &[
            ("name", Name),
            ("constraints", List("bConstraint")),
            ("constflag", Number),
            ("ikflag", Number),
            ("loc", Number),
            ("size", Number),
            ("eul", Number),
            ("quat", Number),
            ("rotAxis", Number),
            ("rotAngle", Number),
            ("rotmode", ROTATION),
            ("limitmin", Number),
            ("limitmax", Number),
            ("stiffness", Number),
            ("ikstretch", Number),
            ("ikrotweight", Number),
            ("iklinweight", Number),
        ],
    ),
];

/// The orders to turn round three axes in, a quaternion (0) and an axis with an angle (-1).
const ROTATION: Keep = From(-1, 6);
/// The same without the last, and automatic (0).
const ORDER: Keep = From(0, 6);
/// How a rotation is measured: as above, or as a quaternion in four ways.
const MEASURED_ROTATION: Keep = From(0, 10);
/// One of three axes, or of six directions.
const AXIS: Keep = From(0, 2);
const DIRECTION: Keep = From(0, 5);

/// The constraints that are kept, by the number Blender gives them, with the struct of each and the
/// numbers in it. The rest need something that isn't in the copy: a modified shape, a curve, a film
/// or a file.
const CONSTRAINTS: &[(i64, &str, Kept)] = &[
    (
        1,
        "bChildOfConstraint",
        &[("flag", Number), ("invmat", Number)],
    ),
    (
        2,
        "bTrackToConstraint",
        &[
            ("reserved1", DIRECTION),
            ("reserved2", AXIS),
            ("flags", Number),
        ],
    ),
    (
        3,
        "bKinematicConstraint",
        &[
            ("iterations", From(0, 10_000)),
            ("flag", Number),
            ("rootbone", From(0, i16::MAX as i64)),
            ("type", From(0, 1)),
            ("mode", AXIS),
            ("dist", Number),
            ("poleangle", Number),
            ("weight", Number),
            ("orientweight", Number),
        ],
    ),
    (5, "bRotLimitConstraint", LIMITS),
    (6, "bLocLimitConstraint", LIMITS),
    (7, "bSizeLimitConstraint", LIMITS),
    (
        8,
        "bRotateLikeConstraint",
        &[("flag", Number), ("mix_mode", From(0, 4))],
    ),
    (9, "bLocateLikeConstraint", &[("flag", Number)]),
    (
        10,
        "bSizeLikeConstraint",
        &[("flag", Number), ("power", Number)],
    ),
    (
        12,
        "bActionConstraint",
        &[
            ("type", From(0, 22)),
            ("start", Number),
            ("end", Number),
            ("min", Number),
            ("max", Number),
            ("flag", Number),
            ("mix_mode", From(0, 6)),
            ("eval_time", Number),
            ("action_slot_handle", Number),
        ],
    ),
    (
        13,
        "bLockTrackConstraint",
        &[("trackflag", DIRECTION), ("lockflag", AXIS)],
    ),
    (
        14,
        "bDistLimitConstraint",
        &[
            ("dist", Number),
            ("soft", Number),
            ("flag", Number),
            ("mode", From(0, 2)),
        ],
    ),
    (
        15,
        "bStretchToConstraint",
        &[
            ("flag", Number),
            ("volmode", From(0, 3)),
            ("plane", AXIS),
            ("orglength", Number),
            ("bulge", Number),
            ("bulge_min", Number),
            ("bulge_max", Number),
            ("bulge_smooth", Number),
        ],
    ),
    (
        16,
        "bMinMaxConstraint",
        &[
            ("minmaxflag", DIRECTION),
            ("offset", Number),
            ("flag", Number),
        ],
    ),
    (
        19,
        "bTransformConstraint",
        &[
            ("from", AXIS),
            ("to", AXIS),
            ("map", AXIS),
            ("expo", From(0, 1)),
            ("from_rotation_mode", MEASURED_ROTATION),
            ("to_euler_order", ORDER),
            ("mix_mode_loc", From(0, 1)),
            ("mix_mode_rot", From(0, 3)),
            ("mix_mode_scale", From(0, 1)),
            ("from_min", Number),
            ("from_max", Number),
            ("to_min", Number),
            ("to_max", Number),
            ("from_min_rot", Number),
            ("from_max_rot", Number),
            ("to_min_rot", Number),
            ("to_max_rot", Number),
            ("from_min_scale", Number),
            ("from_max_scale", Number),
            ("to_min_scale", Number),
            ("to_max_scale", Number),
        ],
    ),
    (21, "bDampTrackConstraint", &[("trackflag", DIRECTION)]),
    (
        23,
        "bTransLikeConstraint",
        &[("mix_mode", From(0, 6)), ("flag", Number)],
    ),
    (
        24,
        "bSameVolumeConstraint",
        &[("flag", AXIS), ("mode", AXIS), ("volume", Number)],
    ),
    (
        25,
        "bPivotConstraint",
        &[
            ("offset", Number),
            ("rotAxis", From(-1, 5)),
            ("flag", Number),
        ],
    ),
    (30, "bArmatureConstraint", &[("flag", Number)]),
];

const LIMITS: Kept = &[
    ("xmin", Number),
    ("xmax", Number),
    ("ymin", Number),
    ("ymax", Number),
    ("zmin", Number),
    ("zmax", Number),
    ("flag", Number),
    ("flag2", Number),
];

/// What else is kept of a constraint's own struct, whichever it is.
const IN_CONSTRAINTS: Kept = &[
    ("tar", ToItem),
    ("poletar", ToItem),
    ("act", ToItem),
    ("subtarget", Name),
    ("polesubtarget", Name),
    ("action_slot_name", ItemName),
    ("euler_order", ORDER),
    ("targets", List("bConstraintTarget")),
];

/// The changes to an animation curve that are kept, as for constraints.
const CURVE_MODIFIERS: &[(i64, &str)] = &[
    (4, "FMod_Cycles"),
    (5, "FMod_Noise"),
    (8, "FMod_Limits"),
    (9, "FMod_Stepped"),
];

/// The kinds of data-block that are kept, and the struct of each.
const ITEMS: &[(&[u8; 2], &str)] = &[
    (b"SC", "Scene"),
    (b"GR", "Collection"),
    (b"OB", "Object"),
    (b"ME", "Mesh"),
    (b"MA", "Material"),
    (b"AR", "bArmature"),
    (b"AC", "bAction"),
    (b"LI", "Library"),
];

/// Blender's number for an object that has no data, and for the two kinds whose data is kept.
const EMPTY: i64 = 0;
pub(super) const MESH: i64 = 1;
pub(super) const ARMATURE: i64 = 25;

/// Blender's numbers for a driver with a formula and for one that takes the average of its variables
/// (`DRIVER_TYPE_PYTHON` and `DRIVER_TYPE_AVERAGE`).
pub(super) const SCRIPTED: i64 = 1;
const AVERAGE: i64 = 0;

const NO_SETTING: BlendError =
    BlendError::Damaged("one of its settings isn't one that Blender has");
const TWO_OWNERS: BlendError = BlendError::Damaged("one of its parts belongs to two things");
pub(super) const TWO_KINDS: BlendError =
    BlendError::Damaged("one of its parts is used as two kinds of thing");

pub(super) const MISSING: BlendError = BlendError::Damaged("one of its parts is missing");
pub(super) const NO_END: BlendError = BlendError::Damaged("a text in it has no end");
const TOO_LONG: BlendError =
    BlendError::Damaged("a text in it is longer than Blender has room for");
/// Python can't read one, so neither could the script that measures.
pub(super) const NOT_TEXT: BlendError = BlendError::Damaged(
    "a name in it isn't valid UTF-8. Older Blenders cut long names off inside a letter. Give what has \
     such a name a new one in Blender",
);

/// The structs of a mesh's own parts. They are copied as they are: [`super::mesh`] has looked at the
/// numbers in them that lead somewhere, and the rest are only positions and marks.
const IN_MESHES: &[&str] = &[
    "MVert", "MEdge", "MPoly", "MLoop", "MLoopUV", "MFace", "MTFace",
];

/// The structs a run of plain numbers may be stored as, besides as bytes of any kind, with their
/// sizes.
const NUMBERS: &[(&str, usize)] = &[
    ("vec2f", 8),
    ("vec3f", 12),
    ("vec2i", 8),
    ("MIntProperty", 4),
];

/// The struct a constraint's own data has, if constraints of this kind are kept.
pub(super) fn constraint(kind: i64) -> Option<&'static str> {
    let found = CONSTRAINTS.iter().find(|(number, ..)| *number == kind);
    found.map(|(_, name, _)| *name)
}

/// The same for a change to an animation curve.
pub(super) fn curve_modifier(kind: i64) -> Option<&'static str> {
    let found = CURVE_MODIFIERS.iter().find(|(number, _)| *number == kind);
    found.map(|(_, name)| *name)
}

/// Blender's mark on an animation curve that is off (`FCURVE_MUTED`). Its mark on one that led nowhere
/// (`FCURVE_DISABLED`) doesn't count: Blender takes it off when it opens a file, and tries again. Nor does
/// one on a group of curves: Blender only goes by that when it mixes actions from NLA tracks.
const OFF: i64 = 1 << 4;

/// Whether an animation curve is off.
pub(super) fn is_off(curve: &View<'_>) -> bool {
    curve.int("flag").unwrap_or(0) & OFF != 0
}

/// Whether an element of a list is of a kind that is kept.
fn is_known(dna: &Dna, structure: usize, bytes: &[u8]) -> bool {
    let kind = || dna.view(structure, bytes).and_then(|view| view.int("type"));
    match dna.structs[structure].name.as_str() {
        "bConstraint" => kind().and_then(constraint).is_some(),
        "FModifier" => kind().and_then(curve_modifier).is_some(),
        _ => true,
    }
}

pub(super) fn is_kept(code: [u8; 2]) -> bool {
    ITEMS.iter().any(|(kept, _)| **kept == code)
}

/// What each field of each struct is kept as.
struct Rules(Vec<Vec<Option<Keep>>>);

impl Rules {
    fn of(dna: &Dna) -> Self {
        let rules = dna.structs.iter().map(|structure| {
            let kept = KEPT.iter().find(|(name, _)| *name == structure.name);
            let kept = kept.map(|(_, kept)| [*kept, &[]]);
            let constraint = CONSTRAINTS.iter();
            let mut constraint = constraint.filter(|(_, name, _)| *name == structure.name);
            let constraint = constraint.next().map(|(.., kept)| [*kept, IN_CONSTRAINTS]);
            let kept = kept.or(constraint).unwrap_or_default();
            // What isn't listed there is never kept.
            debug_assert!(kept[0].iter().all(|(field, _)| {
                shape(&structure.name).is_some_and(|written| written.knows(field, "", "").is_some())
            }));
            let of = |name: &str| {
                let mut all = kept.iter().copied().flatten();
                all.find(|(field, _)| *field == name)
            };
            let fields = structure.fields.iter();
            let keep = |field: &Field| of(&field.name).filter(|_| field.is_known);
            fields.map(|f| keep(f).map(|(_, keep)| *keep)).collect()
        });
        Self(rules.collect())
    }
}

/// What a block has to be, because of the pointer that leads to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Want {
    /// This many structs of a kind.
    Structs(usize, u64),
    /// At least this many bytes of plain numbers.
    Numbers(u64),
    /// A text with its end mark.
    Text,
    /// This many pointers to one struct of a kind each, or to a data-block (`None`).
    Pointers(Option<usize>, u64),
}

pub(super) fn write(blend: &Blend, into: &mut impl Write, libraries: &[String]) -> Result<()> {
    let rules = Rules::of(&blend.dna);
    into.write_all(&blend.header)?;
    for block in blend.blocks.iter().filter(|b| b.code == *b"GLOB") {
        let mut bytes = blend.load_of(block)?;
        if blend.dna.find("FileGlobal") != Some(block.structure) || block.count != 1 {
            return Err(BlendError::Damaged("its first part is damaged"));
        }
        let mut copy = Copy::of(blend, &rules, None)?;
        copy.clean(block.structure, &mut bytes, 0)?;
        put(blend, into, block, &bytes)?;
    }
    let mut paths = libraries.iter();
    let mut packed = HashSet::new();
    for item in &blend.items {
        if !is_kept(item.code) {
            continue;
        }
        let block = &blend.blocks[item.block];
        let expected = ITEMS.iter().find(|(code, _)| **code == item.code);
        let expected = expected.map(|(_, name)| if item.linked { "ID" } else { *name });
        let name = &blend.dna.structs[block.structure].name;
        if expected != Some(name.as_str()) {
            return Err(BlendError::Damaged("one of its parts has two kinds"));
        }
        if block.count != 1 {
            return Err(BlendError::Damaged("one of its parts is there twice"));
        }
        let mut bytes = blend.load_of(block)?;
        let mut copy = Copy::of(blend, &rules, Some(item))?;
        if item.code == *b"OB" && !item.linked {
            copy.check_object(block, &mut bytes)?;
        }
        let mesh = if item.code == *b"ME" && !item.linked {
            Some(super::mesh::Kept::of(&mut copy, block, &bytes)?)
        } else {
            None
        };
        copy.clean(block.structure, &mut bytes, 0)?;
        if !item.linked {
            copy.pack(item, block, &mut bytes, &mut packed)?;
        }
        if let Some(mesh) = mesh {
            mesh.put_in(blend, block, &mut bytes)?;
        }
        if item.is_library() {
            let path = paths.next().map_or("", String::as_str);
            set_library(&blend.dna, block, &mut bytes, path)?;
        }
        put(blend, into, block, &bytes)?;
        copy.finish(into)?;
    }
    let description = blend.blocks.iter().find(|b| b.code == *b"DNA1");
    let description = description.expect("checked when it was opened");
    put(blend, into, description, &blend.dna.write())?;
    let end = Block {
        code: *b"ENDB",
        structure: 0,
        address: 0,
        offset: 0,
        bytes: 0,
        count: 0,
    };
    blend.write_block(into, &end, 0, 0)?;
    Ok(())
}

fn put(blend: &Blend, into: &mut impl Write, block: &Block, bytes: &[u8]) -> Result<()> {
    blend.write_block(into, block, bytes.len() as u64, block.count)?;
    into.write_all(bytes)?;
    Ok(())
}

/// Sets a library's path, and the one of its flags that is needed: that what was linked from it is in
/// this file.
fn set_library(dna: &Dna, block: &Block, bytes: &mut [u8], path: &str) -> Result<()> {
    let structure = &dna.structs[block.structure];
    let is_inside = dna
        .view(block.structure, bytes)
        .is_some_and(|library| library.pointer("archive_parent_library") != 0);
    let mut has_path = false;
    for field in &structure.fields {
        let there = &mut bytes[field.offset..field.offset + field.size];
        let room = there.len().min(PATH_ROOM);
        if field.name == "name" && field.of == "char" && path.len() < room {
            there.fill(0);
            there[..path.len()].copy_from_slice(path.as_bytes());
            has_path = true;
        } else if field.name == "flag" {
            there.fill(0);
            there[0] = u8::from(is_inside);
        }
    }
    if has_path {
        Ok(())
    } else {
        Err(BlendError::Unsupported(
            "it links to another file in a way that isn't known here",
        ))
    }
}

/// The copy of one data-block, with what belongs to it.
pub(super) struct Copy<'b> {
    pub blend: &'b Blend,
    rules: &'b Rules,
    /// Its blocks, by address.
    pub mine: HashMap<u64, usize>,
    /// The blocks that something kept leads to.
    found: HashMap<usize, Want>,
    left: VecDeque<usize>,
    /// Pointers that count only if something else leads there too: to which block, of which type.
    near: Vec<(usize, usize)>,
    /// Blocks that a table leads to, one by one. If they were in a list too, that is gone.
    alone: HashSet<usize>,
    /// Blocks that are ready as they are here, with how many structs each holds.
    made: Vec<(usize, Vec<u8>, u64)>,
    /// Where the block that is being cleaned was.
    here: u64,
    /// How many sets of curves an action has. Its strips say by number which is theirs.
    curve_sets: i64,
}

impl<'b> Copy<'b> {
    fn of(blend: &'b Blend, rules: &'b Rules, item: Option<&Item>) -> Result<Self> {
        Ok(Self {
            blend,
            rules,
            mine: match item {
                Some(item) => blend.belongings(item)?,
                None => HashMap::new(),
            },
            found: HashMap::new(),
            left: VecDeque::new(),
            near: Vec::new(),
            alone: HashSet::new(),
            made: Vec::new(),
            here: 0,
            curve_sets: 0,
        })
    }

    /// Writes every block that was found, and all that those lead to.
    fn finish(mut self, into: &mut impl Write) -> Result<()> {
        for (at, bytes, count) in std::mem::take(&mut self.made) {
            let block = self.blend.blocks[at];
            self.blend
                .write_block(into, &block, bytes.len() as u64, count)?;
            into.write_all(&bytes)?;
        }
        while let Some(at) = self.left.pop_front() {
            let block = self.blend.blocks[at];
            self.here = block.address;
            match self.found[&at] {
                Want::Numbers(_) => {
                    self.blend
                        .write_block(into, &block, block.bytes, block.count)?;
                    self.blend.copy(block.offset, block.bytes, into)?;
                }
                Want::Text => {
                    let mut bytes = self.blend.load(at)?;
                    let length = up_to_end(&bytes).len();
                    if length == bytes.len() {
                        return Err(NO_END);
                    }
                    if std::str::from_utf8(&bytes[..length]).is_err() {
                        return Err(NOT_TEXT);
                    }
                    // Older Blenders left whatever was in memory after it.
                    bytes[length..].fill(0);
                    put(self.blend, into, &block, &bytes)?;
                }
                Want::Structs(structure, _)
                    if IN_MESHES.contains(&self.blend.dna.structs[structure].name.as_str()) =>
                {
                    let bytes = self.blend.dna.structs[structure].size as u64 * block.count;
                    self.blend.write_block(into, &block, bytes, block.count)?;
                    self.blend.copy(block.offset, bytes, into)?;
                }
                Want::Structs(structure, _) => {
                    let mut bytes = self.blend.load(at)?;
                    let size = self.blend.dna.structs[structure].size;
                    bytes.truncate(size * block.count as usize);
                    for one in bytes.chunks_exact_mut(size) {
                        if self.alone.contains(&at) {
                            self.blend.dna.structs[structure].unlink(one);
                        }
                        self.clean(structure, one, 0)?;
                    }
                    put(self.blend, into, &block, &bytes)?;
                }
                Want::Pointers(to, count) => {
                    let mut bytes = self.blend.load(at)?;
                    bytes.truncate(8 * count as usize);
                    for one in bytes.as_chunks_mut::<8>().0 {
                        let stays = match to {
                            None => self.item(address(one), "ID")?,
                            Some(structure) => {
                                self.alone.extend(self.mine.get(&address(one)));
                                if !self.follow(address(one), Want::Structs(structure, 1))? {
                                    return Err(MISSING);
                                }
                                true
                            }
                        };
                        if !stays {
                            one.fill(0);
                        }
                    }
                    put(self.blend, into, &block, &bytes)?;
                }
            }
        }
        for (at, structure) in self.near {
            match self.found.get(&at) {
                Some(Want::Structs(of, _)) if *of == structure => {}
                Some(_) => return Err(TWO_KINDS),
                None => return Err(MISSING),
            }
        }
        Ok(())
    }

    /// Since Blender 5.0, what is linked can be packed into the file, thing by thing. Such a thing is
    /// marked, and Blender takes two of them for one if they have the same digest. So that it never
    /// takes one kind of thing for another, the digest here starts with the kind.
    fn pack(
        &self,
        item: &Item,
        block: &Block,
        bytes: &mut [u8],
        packed: &mut HashSet<Vec<u8>>,
    ) -> Result<()> {
        let dna = &self.blend.dna;
        let Some(library) = item.library.map(|at| &self.blend.items[at]) else {
            return Ok(());
        };
        let library = self.blend.load(library.block)?;
        let original = self.blend.load_of(block)?;
        let structure = dna.find("Library").ok_or(TWO_KINDS)?;
        let is_inside = dna
            .view(structure, &library)
            .is_some_and(|library| library.pointer("archive_parent_library") != 0);
        // Its library is where only what isn't in the file is.
        if !is_inside
            || !item
                .library
                .is_some_and(|at| self.blend.items[at].is_library())
        {
            return Err(BlendError::Damaged("one of its parts is in two files"));
        }
        let id = dna.structs[block.structure].fields.first();
        let id = id.filter(|field| field.of == "ID").ok_or(TWO_KINDS)?;
        let Kind::Struct(id) = id.kind else {
            return Err(TWO_KINDS);
        };
        let id = &dna.structs[id];
        let (Some(flag), Some(digest)) = (id.find("flag"), id.find("deep_hash")) else {
            return Err(TWO_KINDS);
        };
        if flag.size != 2 || digest.size != 16 {
            return Err(TWO_KINDS);
        }
        let digest = digest.offset..digest.offset + digest.size;
        let mut own = original[digest.clone()].to_vec();
        own[..2].copy_from_slice(&item.code);
        if !packed.insert(own.clone()) {
            return Err(BlendError::Damaged("one of its parts is there twice"));
        }
        bytes[digest].copy_from_slice(&own);
        bytes[flag.offset + 1] |= 0x80;
        Ok(())
    }

    /// Notes that something kept leads to the block with these structs in it, which is to be written
    /// as `bytes`.
    pub(super) fn make(&mut self, at: usize, structure: usize, bytes: Vec<u8>) -> Result<()> {
        let size = self.blend.dna.structs[structure].size.max(1);
        let count = (bytes.len() / size) as u64;
        if self
            .found
            .insert(at, Want::Structs(structure, count))
            .is_some()
        {
            return Err(TWO_KINDS);
        }
        self.made.push((at, bytes, count));
        Ok(())
    }

    /// Notes that something kept leads to `to`. Gives `false` if nothing is there.
    pub(super) fn follow(&mut self, to: u64, want: Want) -> Result<bool> {
        let Some(&at) = self.mine.get(&to).filter(|_| to != 0) else {
            return Ok(false);
        };
        let block = &self.blend.blocks[at];
        let fits = match want {
            Want::Structs(structure, count) => {
                let size = self.blend.dna.structs[structure].size as u64;
                block.structure == structure
                    && size > 0
                    && block.count >= count.max(1)
                    && size
                        .checked_mul(block.count)
                        .is_some_and(|all| all <= block.bytes)
            }
            Want::Numbers(bytes) => self.is_plain(block) && block.bytes >= bytes,
            Want::Text => self.is_plain(block) && block.bytes > 0,
            Want::Pointers(_, count) => {
                self.is_plain(block) && count.checked_mul(8).is_some_and(|all| all <= block.bytes)
            }
        };
        if !fits {
            return Err(BlendError::Damaged("a part of it isn't what it should be"));
        }
        match self.found.insert(at, want) {
            None => self.left.push_back(at),
            // Meshes may share an array of numbers. Nothing else belongs to two.
            Some(Want::Numbers(_)) if matches!(want, Want::Numbers(_)) => {}
            Some(before) if before == want => return Err(TWO_OWNERS),
            Some(_) => return Err(TWO_KINDS),
        }
        Ok(true)
    }

    /// Whether a block holds plain numbers or a text. The first struct stands for bytes of any kind.
    fn is_plain(&self, block: &Block) -> bool {
        block.structure == 0
            || self
                .blend
                .dna
                .structs
                .get(block.structure)
                .is_some_and(|found| {
                    let known = NUMBERS.iter().find(|(name, _)| *name == found.name);
                    known.is_some_and(|(_, size)| {
                        *size == found.size
                            && block.count.checked_mul(*size as u64) == Some(block.bytes)
                    })
                })
    }

    /// Keeps the data only of an object whose data is kept. Without it Blender makes the object an
    /// empty one, so it is told that it is.
    fn check_object(&self, block: &Block, bytes: &mut [u8]) -> Result<()> {
        let view = self.blend.view(block, bytes)?;
        let kind = view.int("type").unwrap_or(EMPTY);
        let data = self.blend.by_address.get(&view.pointer("data"));
        let code = data.map(|&at| self.blend.items[at].code);
        let has_data = match (kind, code) {
            (MESH, Some(code)) if code == *b"ME" => true,
            (ARMATURE, Some(code)) if code == *b"AR" => true,
            (MESH | ARMATURE, Some(_)) => return Err(TWO_KINDS),
            _ => false,
        };
        for field in &self.blend.dna.structs[block.structure].fields {
            let gone = match field.name.as_str() {
                "type" | "data" => !has_data,
                "pose" => !has_data || kind != ARMATURE,
                _ => false,
            };
            if gone {
                bytes[field.offset..field.offset + field.size].fill(0);
            }
        }
        Ok(())
    }

    /// Whether a pointer to a data-block of the declared type can stay.
    fn item(&self, to: u64, declared: &str) -> Result<bool> {
        let Some(&at) = self.blend.by_address.get(&to).filter(|_| to != 0) else {
            return Ok(false);
        };
        let code = self.blend.items[at].code;
        let wanted = ITEMS.iter().find(|(_, name)| *name == declared);
        // Some fields can lead to any kind. What Blender takes an object's data for goes by its type,
        // which `check_object` looks at.
        if !["ID", "void"].contains(&declared) && wanted.is_none_or(|(wanted, _)| **wanted != code)
        {
            return Err(TWO_KINDS);
        }
        Ok(is_kept(code))
    }

    /// The same for a pointer that may lead nowhere only by being 0. Blender takes some parts to be
    /// there without looking.
    fn reach(&mut self, to: u64, want: Want) -> Result<bool> {
        let there = self.follow(to, want)?;
        if there || to == 0 {
            Ok(there)
        } else {
            Err(MISSING)
        }
    }

    /// Takes everything out of one struct that isn't kept.
    fn clean(&mut self, structure: usize, bytes: &mut [u8], depth: usize) -> Result<()> {
        let blend = self.blend;
        let dna = &blend.dna;
        let this = &dna.structs[structure];
        let rules = self.rules;
        self.check(structure, bytes)?;
        // Its field has no rule, so it is taken out below.
        let data = dna.view(structure, bytes).map_or(0, |v| v.pointer("data"));
        let mut by_formula = false;
        if this.name == "ChannelDriver"
            && let Some(driver) = dna.view(structure, bytes)
        {
            by_formula = blend.is_formula(&self.mine, &driver)?;
        }
        let is_item = depth == 0 && dna.is_item(structure);
        let stays_on = match dna.view(structure, bytes) {
            Some(curve) if this.name == "FCurve" => {
                let path = blend.path(&self.mine, &curve)?;
                matches!(leads(&path), Leads::ToPlace(_)) && !is_off(&curve)
            }
            _ => true,
        };
        for (field, keep) in this.fields.iter().zip(&rules.0[structure]) {
            let range = field.offset..field.offset + field.size;
            let declared = || dna.find(&field.of).ok_or(TWO_KINDS);
            let count = |bytes: &[u8], name: &str| {
                let count = dna.view(structure, bytes).and_then(|view| view.int(name));
                let count = count.and_then(|count| u64::try_from(count).ok());
                count.ok_or(BlendError::Damaged("one of its parts has a wrong length"))
            };
            let is_link = field.is_known && (field.name == "next" || field.name == "prev");
            let stays = match (field.kind, keep) {
                // An action with layers has some of their curves here too, for older Blenders.
                (_, Some(List("FCurve"))) if count(bytes, "layer_array_num").unwrap_or(0) > 0 => {
                    false
                }
                // Without them the value is 0.
                (_, Some(List("DriverVar"))) if by_formula => false,
                (Kind::Struct(inner), Some(List(of))) if dna.structs[inner].name == "ListBase" => {
                    let first = address(&bytes[range.clone()]);
                    let of = dna.find(of).ok_or(TWO_KINDS)?;
                    let list = blend.list(&self.mine, first, of)?;
                    let known = list.iter().all(|(_, one)| is_known(dna, of, one));
                    // Blender takes a driver to be there, and a bone's parent to be the one it is in.
                    for (_, one) in &list {
                        let to = |name| dna.view(of, one).map_or(0, |one| one.pointer(name));
                        let fits = match field.name.as_str() {
                            "drivers" => self.mine.contains_key(&to("driver")),
                            "bonebase" => to("parent") == 0,
                            "childbase" => to("parent") == self.here,
                            _ => true,
                        };
                        if !fits {
                            return Err(MISSING);
                        }
                    }
                    // All of a list or nothing: without one of them the others mean something else.
                    if known && let Some((last, _)) = list.last() {
                        self.reach(first, Want::Structs(of, 1))?;
                        let last = blend.blocks[*last].address;
                        let list = &mut bytes[range.clone()];
                        list[8..16].copy_from_slice(&last.to_le_bytes());
                        true
                    } else {
                        false
                    }
                }
                (Kind::Struct(inner), keep) if field.of == "ID" || *keep == Some(Within) => {
                    let size = dna.structs[inner].size;
                    for one in bytes[range.clone()].chunks_exact_mut(size) {
                        self.clean(inner, one, depth + 1)?;
                    }
                    true
                }
                (Kind::Number(1), Some(keep @ (Name | ItemName))) if field.of == "char" => {
                    let end = up_to_end(&bytes[range.clone()]).len();
                    if end == range.len() {
                        return Err(NO_END);
                    }
                    if end >= room(*keep, blend.opens_in) {
                        return Err(TOO_LONG);
                    }
                    // What was there before is still behind it.
                    bytes[range.start + end..range.end].fill(0);
                    let text = &bytes[range.start..range.start + end];
                    if std::str::from_utf8(text).is_err() {
                        return Err(NOT_TEXT);
                    }
                    true
                }
                (Kind::Number(size), Some(Driver)) if field.count == 1 => {
                    let one = &mut bytes[range.clone()];
                    let kind = field.whole(one).filter(|kind| (0..=4).contains(kind));
                    let kind = kind.ok_or(NO_SETTING)?;
                    // A formula that only names the one variable is the average of all.
                    let kind = if kind == SCRIPTED { AVERAGE } else { kind };
                    one.copy_from_slice(&kind.to_le_bytes()[..size]);
                    true
                }
                (Kind::Number(_) | Kind::Struct(_), None) => false,
                (Kind::Number(_), Some(Number)) if !field.is_text() => true,
                (Kind::Number(size), Some(From(first, last))) if !field.is_float() => {
                    let mut all = bytes[range.clone()].chunks_exact(size);
                    if !all.all(|one| {
                        field
                            .whole(one)
                            .is_some_and(|n| (*first..=*last).contains(&n))
                    }) {
                        return Err(NO_SETTING);
                    }
                    true
                }
                (Kind::Number(size), Some(Always(number))) if field.count == 1 => {
                    bytes[range.clone()].copy_from_slice(&number.to_le_bytes()[..size]);
                    true
                }
                (Kind::Number(size), Some(Flags(kept))) if !field.is_float() => {
                    for one in bytes[range.clone()].chunks_exact_mut(size) {
                        for (byte, kept) in one.iter_mut().zip(kept.to_le_bytes()) {
                            *byte &= kept;
                        }
                    }
                    true
                }
                (Kind::Pointer(1), None) if is_link && !is_item && field.of == this.name => {
                    let to = address(&bytes[range.clone()]);
                    if field.name == "next" {
                        self.reach(to, Want::Structs(structure, 1))?
                    } else {
                        self.near(to, structure)
                    }
                }
                (Kind::Pointer(_), None) => false,
                (Kind::Pointer(stars), Some(keep)) if field.count == 1 => {
                    let to = address(&bytes[range.clone()]);
                    match (stars, keep) {
                        // The scene's own collection is stored inside the scene.
                        (1, ToItem) if self.mine.contains_key(&to) => self.near(to, declared()?),
                        (1, ToItem) => self.item(to, &field.of)?,
                        (1, One | Inside) => self.reach(to, Want::Structs(declared()?, 1))?,
                        (1, Near) => self.near(to, declared()?),
                        (1, Text) if field.of == "char" => self.reach(to, Want::Text)?,
                        (1, Many(of)) => {
                            let count = count(bytes, of)?;
                            let there = match dna.find(&field.of) {
                                Some(found) => self.reach(to, Want::Structs(found, count))?,
                                // Only `matbits` and it is of bytes.
                                None => self.reach(to, Want::Numbers(count))?,
                            };
                            there && count > 0
                        }
                        (2, Table(of)) => {
                            let count = count(bytes, of)?;
                            let to_what = declared()?;
                            let to_what = (!dna.is_item(to_what)).then_some(to_what);
                            let there = self.reach(to, Want::Pointers(to_what, count))?;
                            if !there && count > 0 {
                                return Err(MISSING);
                            }
                            there
                        }
                        _ => return Err(TWO_KINDS),
                    }
                }
                _ => return Err(TWO_KINDS),
            };
            if !stays {
                bytes[range].fill(0);
            }
        }
        if this.name == "FCurve" && !stays_on {
            let flag = this.find("flag").ok_or(TWO_KINDS)?;
            bytes[flag.offset] |= OFF as u8;
        }
        self.follow_data(structure, bytes, data)
    }

    /// Notes a pointer that stays, but doesn't bring what it leads to with it.
    fn near(&mut self, to: u64, structure: usize) -> bool {
        let found = self.mine.get(&to).copied();
        self.near.extend(found.map(|at| (at, structure)));
        found.is_some()
    }

    /// Checks numbers that Blender uses to find its way.
    fn check(&mut self, structure: usize, bytes: &[u8]) -> Result<()> {
        let Some(view) = self.blend.dna.view(structure, bytes) else {
            return Err(BlendError::Damaged("one of its parts is cut short"));
        };
        // One that is stored inside another says of what kind it is too.
        let name = view.structure.name.as_str();
        if let Some((code, _)) = ITEMS.iter().find(|(_, item)| *item == name)
            && !view.id()?.text("name").starts_with(*code)
        {
            return Err(TWO_KINDS);
        }
        let is_there = |to: u64| self.mine.contains_key(&to);
        match view.structure.name.as_str() {
            // Older ones have none of these.
            "Scene" if view.inner("view_layers").is_some() => {
                let parts = [
                    view.pointer("master_collection"),
                    view.first("view_layers"),
                    view.pointer("toolsettings"),
                ];
                if !parts.into_iter().all(is_there) {
                    return Err(MISSING);
                }
            }
            _ => {}
        }
        let fits = match view.structure.name.as_str() {
            "bAction" => {
                self.curve_sets = view.int("strip_keyframe_data_array_num").unwrap_or(0);
                true
            }
            "ActionStrip" => {
                let set = view.int("data_index").unwrap_or(-1);
                (0..self.curve_sets).contains(&set)
            }
            "FCurve" => {
                view.int("totvert") == Some(0)
                    || is_there(view.pointer("bezt"))
                    || is_there(view.pointer("fpt"))
            }
            _ => true,
        };
        if fits {
            Ok(())
        } else {
            Err(BlendError::Damaged("its animation is damaged"))
        }
    }

    /// Keeps the struct that a constraint, or a change to a curve, has for its kind. Its field says
    /// only that it is something.
    fn follow_data(&mut self, structure: usize, bytes: &mut [u8], data: u64) -> Result<()> {
        let dna = &self.blend.dna;
        let this = &dna.structs[structure];
        let of = match this.name.as_str() {
            "bConstraint" => constraint,
            "FModifier" => curve_modifier,
            _ => return Ok(()),
        };
        let original = dna.view(structure, bytes).and_then(|v| v.int("type"));
        let of = original.and_then(of).and_then(|name| dna.find(name));
        let field = this.find("data");
        let (Some(of), Some(field)) = (of, field) else {
            return Err(TWO_KINDS);
        };
        if !self.reach(data, Want::Structs(of, 1))? {
            return Err(MISSING);
        }
        bytes[field.offset..field.offset + 8].copy_from_slice(&data.to_le_bytes());
        Ok(())
    }
}
