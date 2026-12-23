//! How Blender writes the fields that something here goes by, exactly as they are in the descriptions in
//! its files. A file in which one of them has any other name, type, length or number of stars is refused.
//! So nobody has to know what Blender would make of it: what is read here is only what some Blender
//! wrote like that itself, and every Blender reads that alike.
//!
//! The list was made from the descriptions inside the last release of each Blender from 2.80 to 5.3.

use std::collections::HashMap;
use std::sync::OnceLock;

/// `(struct, fields, fields that not every Blender has)`. Where one is there twice, Blender changed it.
const SHAPES: &[(&str, &str, &str)] = &[
    (
        "ActionChannelBag",
        "int fcurve_array_num; FCurve **fcurve_array",
        "int slot_handle",
    ),
    (
        "ActionLayer",
        "char name[64]; float influence; int8_t layer_mix_mode; ActionStrip **strip_array; int \
         strip_array_num",
        "",
    ),
    (
        "ActionSlot",
        "char name[258]; short idtype; int handle; char name[66]; int idtype",
        "",
    ),
    (
        "ActionStrip",
        "int8_t strip_type; float frame_start, frame_end, frame_offset",
        "int data_index",
    ),
    (
        "ActionStripKeyframeData",
        "ActionChannelBag **channelbag_array; int channelbag_array_num",
        "",
    ),
    (
        "AnimData",
        "bAction *action; ListBase nla_tracks, drivers; int flag",
        "int slot_handle; char slot_name[258], slot_name[66]",
    ),
    (
        "Attribute",
        "char *name; short data_type; int8_t domain, storage_type; void *data",
        "",
    ),
    (
        "AttributeArray",
        "void *data; int64_t size",
        "int8_t is_single",
    ),
    ("AttributeSingle", "void *data", ""),
    (
        "AttributeStorage",
        "Attribute *dna_attributes; int dna_attributes_num",
        "",
    ),
    (
        "bAction",
        "ID id; ListBase curves; int flag, idroot",
        "ActionLayer **layer_array; int layer_array_num; ActionSlot **slot_array; int \
         slot_array_num, last_slot_handle; ActionStripKeyframeData **strip_keyframe_data_array; \
         int strip_keyframe_data_array_num",
    ),
    (
        "bActionConstraint",
        "Object *tar; short type; int start, end; float min, max; int flag; bAction *act; char \
         subtarget[64]",
        "char mix_mode; float eval_time; int action_slot_handle; char action_slot_name[258], \
         action_slot_name[66]",
    ),
    (
        "bArmature",
        "ID id; AnimData *adt; ListBase bonebase; int flag",
        "",
    ),
    ("bArmatureConstraint", "int flag; ListBase targets", ""),
    (
        "bChildOfConstraint",
        "Object *tar; int flag; float invmat[4][4]; char subtarget[64]",
        "",
    ),
    (
        "bConstraint",
        "bConstraint *next, *prev; void *data; short type, flag; char ownspace, tarspace, \
         name[64]; float enforce, headtail",
        "Object *space_object; char space_subtarget[64]",
    ),
    (
        "bConstraintTarget",
        "bConstraintTarget *next, *prev; Object *tar; char subtarget[64]; float weight",
        "",
    ),
    (
        "bDampTrackConstraint",
        "Object *tar; int trackflag; char subtarget[64]",
        "",
    ),
    (
        "bDistLimitConstraint",
        "Object *tar; char subtarget[64]; float dist, soft; short flag, mode",
        "",
    ),
    (
        "BezTriple",
        "float vec[3][3]; char ipo, easing; float back, amplitude, period",
        "",
    ),
    (
        "bKinematicConstraint",
        "Object *tar; short iterations, flag, rootbone; char subtarget[64]; Object *poletar; char \
         polesubtarget[64]; float poleangle, weight, orientweight; short type, mode; float dist",
        "",
    ),
    (
        "bLocateLikeConstraint",
        "Object *tar; int flag; char subtarget[64]",
        "",
    ),
    (
        "bLockTrackConstraint",
        "Object *tar; int trackflag, lockflag; char subtarget[64]",
        "",
    ),
    (
        "bLocLimitConstraint",
        "float xmin, xmax, ymin, ymax, zmin, zmax; short flag, flag2",
        "",
    ),
    (
        "bMinMaxConstraint",
        "Object *tar; int minmaxflag; float offset; int flag; char subtarget[64]",
        "",
    ),
    (
        "bNode",
        "bNode *next, *prev; ListBase inputs; char idname[64]; ID *id",
        "",
    ),
    (
        "bNodeLink",
        "bNodeLink *next, *prev; bNodeSocket *tosock",
        "",
    ),
    (
        "bNodeSocket",
        "bNodeSocket *next, *prev; char name[64]; void *default_value",
        "",
    ),
    ("bNodeSocketValueFloat", "float value", ""),
    ("bNodeSocketValueRGBA", "float value[4]", ""),
    ("bNodeTree", "ID id; ListBase nodes, links", ""),
    (
        "Bone",
        "Bone *next, *prev, *parent; ListBase childbase; char name[64]; float roll, head[3], \
         tail[3], bone_mat[3][3]; int flag; float arm_head[3], arm_tail[3], arm_mat[4][4], \
         arm_roll, dist, weight, length, rad_head, rad_tail; short segments",
        "char inherit_scale_mode",
    ),
    (
        "bPivotConstraint",
        "Object *tar; char subtarget[64]; float offset[3]; short rotAxis, flag",
        "",
    ),
    ("bPose", "ListBase chanbase; short flag; int iksolver", ""),
    (
        "bPoseChannel",
        "bPoseChannel *next, *prev; ListBase constraints; char name[64]; short ikflag; char \
         constflag; float loc[3], size[3], eul[3], quat[4], rotAxis[3], rotAngle; short rotmode; \
         float limitmin[3], limitmax[3], stiffness[3], ikstretch, ikrotweight, iklinweight",
        "",
    ),
    (
        "bRotateLikeConstraint",
        "Object *tar; int flag; char subtarget[64]",
        "char euler_order, mix_mode",
    ),
    (
        "bRotLimitConstraint",
        "float xmin, xmax, ymin, ymax, zmin, zmax; short flag, flag2",
        "char euler_order",
    ),
    (
        "bSameVolumeConstraint",
        "char flag; float volume; int flag",
        "char mode",
    ),
    (
        "bSizeLikeConstraint",
        "Object *tar; int flag; char subtarget[64]",
        "float power",
    ),
    (
        "bSizeLimitConstraint",
        "float xmin, xmax, ymin, ymax, zmin, zmax; short flag, flag2",
        "",
    ),
    (
        "bStretchToConstraint",
        "Object *tar; int flag, volmode, plane; float orglength, bulge, bulge_min, bulge_max, \
         bulge_smooth; char subtarget[64]",
        "",
    ),
    (
        "bTrackToConstraint",
        "Object *tar; int reserved1, reserved2, flags; char subtarget[64]",
        "",
    ),
    (
        "bTransformConstraint",
        "Object *tar; char subtarget[64]; short from, to; char map[3], expo; float from_min[3], \
         from_max[3], to_min[3], to_max[3], from_min_rot[3], from_max_rot[3], to_min_rot[3], \
         to_max_rot[3], from_min_scale[3], from_max_scale[3], to_min_scale[3], to_max_scale[3]",
        "char from_rotation_mode, to_euler_order, mix_mode_loc, mix_mode_rot, mix_mode_scale",
    ),
    (
        "bTransLikeConstraint",
        "Object *tar; char subtarget[64]",
        "int flag; char mix_mode",
    ),
    (
        "ChannelDriver",
        "ListBase variables; char expression[256]; int type",
        "",
    ),
    (
        "Collection",
        "ID id; ListBase gobject, children",
        "ID *owner_id",
    ),
    (
        "CollectionChild",
        "CollectionChild *next, *prev; Collection *collection",
        "",
    ),
    (
        "CollectionObject",
        "CollectionObject *next, *prev; Object *ob",
        "",
    ),
    ("Curve", "ID id; AnimData *adt; int flag", ""),
    (
        "CustomData",
        "CustomDataLayer *layers; int totlayer, maxlayer, totsize",
        "",
    ),
    (
        "CustomDataLayer",
        "int type; char name[68]; void *data; char name[64]",
        "",
    ),
    ("DrawDataList", "DrawData *first, *last", ""),
    (
        "DriverTarget",
        "ID *id; char *rna_path, pchan_name[64]; short transChan, flag",
        "char rotation_mode; short options; int context_property; float fallback_value",
    ),
    (
        "DriverVar",
        "DriverVar *next, *prev; char name[64]; DriverTarget targets[8]; char num_targets, type",
        "",
    ),
    (
        "FCurve",
        "FCurve *next, *prev; ChannelDriver *driver; ListBase modifiers; BezTriple *bezt; FPoint \
         *fpt; int totvert; short flag, extend; int array_index; char *rna_path",
        "",
    ),
    (
        "FileGlobal",
        "char subvstr[4]; short subversion, minversion, minsubversion; Scene *curscene",
        "",
    ),
    (
        "FMod_Cycles",
        "short before_mode, after_mode, before_cycles, after_cycles",
        "",
    ),
    (
        "FMod_Generator",
        "float *coefficients; int arraysize, poly_order, mode, flag",
        "",
    ),
    ("FMod_Limits", "rctf rect; int flag", ""),
    (
        "FMod_Noise",
        "float size, strength, phase, offset; short depth, modification",
        "float roughness, lacunarity; char legacy_noise",
    ),
    (
        "FMod_Stepped",
        "float step_size, offset, start_frame, end_frame; int flag",
        "",
    ),
    (
        "FModifier",
        "FModifier *next, *prev; FCurve *curve; void *data; char name[64]; short type, flag; float \
         influence, sfra, efra, blendin, blendout",
        "",
    ),
    ("FPoint", "float vec[2]", ""),
    (
        "ID",
        "void *next, *prev; Library *lib; char name[258]; short flag; char name[66]",
        "IDHash deep_hash; IDOverrideLibrary *override_library",
    ),
    ("IDHash", "char data[16]", ""),
    (
        "Image",
        "ID id; char name[1024]; int flag; short source; PackedFile *packedfile; ListBase \
         packedfiles; char views_format; ListBase views",
        "ListBase tiles",
    ),
    ("ImageTile", "ImageTile *next, *prev; int tile_number", ""),
    (
        "ImageView",
        "ImageView *next, *prev; char filepath[1024]",
        "",
    ),
    (
        "Library",
        "ID id; char name[1024]; PackedFile *packedfile",
        "ushort flag; Library *archive_parent_library",
    ),
    ("Link", "Link *next, *prev", ""),
    ("ListBase", "void *first, *last", ""),
    (
        "Material",
        "ID id; float r, g, b, roughness, metallic; char use_nodes; bNodeTree *nodetree",
        "",
    ),
    ("MEdge", "int v1, v2", ""),
    (
        "Mesh",
        "ID id; Key *key; Material **mat; int totvert, totedge, totpoly, totloop; CustomData \
         vdata, edata, pdata, ldata; short totcol; CustomData fdata; int totface",
        "int *poly_offset_indices; AttributeStorage attribute_storage",
    ),
    ("MFace", "int v1, v2, v3, v4", ""),
    ("MIntProperty", "int i", ""),
    ("MLoop", "int v, e", ""),
    ("MLoopUV", "float uv[2]", ""),
    ("ModifierData", "ModifierData *next, *prev; int type", ""),
    ("MPoly", "int loopstart, totloop", ""),
    ("MTFace", "float uv[4][2]", ""),
    ("MVert", "float co[3]", ""),
    ("NlaTrack", "NlaTrack *next, *prev; int flag", ""),
    (
        "Object",
        "ID id; AnimData *adt; short type, partype; int par1, par2, par3; char parsubstr[64]; \
         Object *parent; bPose *pose; ID *data; ListBase modifiers; Material **mat; char *matbits; \
         int totcol; float loc[3], dloc[3], size[3], dsize[3], dscale[3], rot[3], drot[3], \
         quat[4], dquat[4], rotAxis[3], drotAxis[3], rotAngle, drotAngle, parentinv[4][4]; short \
         transflag, rotmode; ListBase constraints; Collection *dup_group; RigidBodyOb \
         *rigidbody_object; void *data",
        "float parent_bone_head_tail_factor",
    ),
    ("PackedFile", "int size; void *data", ""),
    ("rctf", "float xmin, xmax, ymin, ymax", ""),
    (
        "RenderData",
        "int cfra; float subframe; int images, framapto; float framelen",
        "",
    ),
    ("RigidBodyOb", "short type", ""),
    (
        "Scene",
        "ID id; ToolSettings *toolsettings; RenderData r; UnitSettings unit; ListBase view_layers; \
         Collection *master_collection",
        "",
    ),
    ("Text", "ID id; int flags", ""),
    (
        "UnitSettings",
        "float scale_length; char system, length_unit",
        "",
    ),
    ("vec2f", "float x, y", ""),
    ("vec2i", "int x, y", ""),
    ("vec3f", "float x, y, z", ""),
    ("ViewLayer", "ViewLayer *next, *prev; char name[64]", ""),
];

/// What can be first in a file's list of structs. Blender takes bytes of any kind for one of those, and
/// leaves them as they are.
const FIRST: [&str; 3] = ["raw_data", "DrawDataList", "Link"];

/// How one struct's fields are written.
#[derive(Debug, Default)]
pub(super) struct Shape {
    /// By a field's bare name: its type and its name in full, in each way Blender has had it.
    fields: HashMap<&'static str, Vec<(&'static str, &'static str)>>,
    always: Vec<&'static str>,
}

impl Shape {
    /// Whether a field is written as Blender does it. `None` if nothing goes by a field of that name.
    pub(super) fn knows(&self, bare: &str, of: &str, full: &str) -> Option<bool> {
        let ways = self.fields.get(bare)?;
        Some(ways.contains(&(of, full)))
    }

    /// The fields that every Blender has.
    pub(super) fn always(&self) -> &[&'static str] {
        &self.always
    }
}

/// How a struct's fields are written, if something here goes by any.
pub(super) fn shape(of: &str) -> Option<&'static Shape> {
    static SHAPES_BY_NAME: OnceLock<HashMap<&str, Shape>> = OnceLock::new();
    let all = SHAPES_BY_NAME.get_or_init(|| {
        let all = SHAPES.iter().map(|(name, always, others)| {
            let mut shape = Shape::default();
            for (of, full) in fields(always) {
                shape.always.push(bare(full));
                shape.fields.entry(bare(full)).or_default().push((of, full));
            }
            for (of, full) in fields(others) {
                shape.fields.entry(bare(full)).or_default().push((of, full));
            }
            (*name, shape)
        });
        all.collect()
    });
    all.get(of)
}

pub(super) fn can_be_first(of: &str) -> bool {
    FIRST.contains(&of)
}

/// The type and the full name of each field in a line of the list.
fn fields(line: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    line.split("; ")
        .filter_map(|part| part.split_once(' '))
        .flat_map(|(of, names)| names.split(", ").map(move |name| (of, name)))
}

fn bare(full: &'static str) -> &'static str {
    let name = full.trim_start_matches('*');
    name.split('[').next().unwrap_or(name)
}

/// Every struct in the list, with its fields as the newest Blender writes them.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn newest() -> impl Iterator<Item = (&'static str, Vec<(&'static str, &'static str)>)> {
    SHAPES.iter().map(|(name, always, others)| {
        let mut found: Vec<(&str, &str)> = Vec::new();
        for (of, full) in fields(always).chain(fields(others)) {
            if !found.iter().any(|(_, known)| bare(known) == bare(full)) {
                found.push((of, full));
            }
        }
        (*name, found)
    })
}
