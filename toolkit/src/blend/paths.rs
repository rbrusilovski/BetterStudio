//! Where Blender's paths from an object lead, such as `pose.bones["Hand"].location`. An animation
//! curve or a driver sets what its path leads to.

/// What a path from an object leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Leads {
    /// A number that helps to place the object, or with `true` its bones.
    ToPlace(bool),
    /// Something else that can place them, such as a choice between ways to turn. Blender would set
    /// it to a value that it doesn't have.
    ToSetting(bool),
    /// What doesn't place anything, such as a colour.
    Elsewhere,
}

use Leads::{Elsewhere, ToPlace, ToSetting};

/// The numbers of an object, and of a bone, that place it.
const NUMBERS: &[&[u8]] = &[
    b"delta_location",
    b"delta_rotation_euler",
    b"delta_rotation_quaternion",
    b"delta_scale",
    b"location",
    b"rotation_axis_angle",
    b"rotation_euler",
    b"rotation_quaternion",
    b"scale",
];

/// The ones that only a bone has.
const BONE_NUMBERS: &[&[u8]] = &[
    b"ik_linear_weight",
    b"ik_max_x",
    b"ik_max_y",
    b"ik_max_z",
    b"ik_min_x",
    b"ik_min_y",
    b"ik_min_z",
    b"ik_rotation_weight",
    b"ik_stiffness_x",
    b"ik_stiffness_y",
    b"ik_stiffness_z",
    b"ik_stretch",
    b"lock_ik_x",
    b"lock_ik_y",
    b"lock_ik_z",
    b"use_ik_limit_x",
    b"use_ik_limit_y",
    b"use_ik_limit_z",
    b"use_ik_linear_control",
    b"use_ik_rotation_control",
];

/// The numbers and switches of the constraints that are kept. Some have an axis at the end, or in
/// the middle, which is left out here.
const CONSTRAINT_NUMBERS: &[&[u8]] = &[
    b"bulge",
    b"bulge_max",
    b"bulge_min",
    b"bulge_smooth",
    b"distance",
    b"enabled",
    b"eval_time",
    b"frame_end",
    b"frame_start",
    b"from_max",
    b"from_max_rot",
    b"from_max_scale",
    b"from_min",
    b"from_min_rot",
    b"from_min_scale",
    b"head_tail",
    b"influence",
    b"invert",
    b"iterations",
    b"lock_location",
    b"lock_rotation",
    b"max",
    b"min",
    b"mute",
    b"offset",
    b"orient_weight",
    b"pole_angle",
    b"power",
    b"remove_target_shear",
    b"rest_length",
    b"to_max",
    b"to_max_rot",
    b"to_max_scale",
    b"to_min",
    b"to_min_rot",
    b"to_min_scale",
    b"use",
    b"use_add",
    b"use_bone_envelopes",
    b"use_bone_object_action",
    b"use_bulge_max",
    b"use_bulge_min",
    b"use_current_location",
    b"use_deform_preserve_volume",
    b"use_eval_time",
    b"use_legacy_behavior",
    b"use_limit",
    b"use_location",
    b"use_make_uniform",
    b"use_max",
    b"use_min",
    b"use_motion_extrapolate",
    b"use_offset",
    b"use_relative_location",
    b"use_rotation",
    b"use_scale",
    b"use_stretch",
    b"use_tail",
    b"use_target",
    b"use_transform_limit",
    b"weight",
];

/// How the other paths start that can lead to what places an object.
const SETTINGS: &[&[u8]] = &[
    b"rotation_mode",
    b"parent",
    b"matrix_",
    b"data.",
    b"pose.",
    b"bone.",
    b"track_axis",
    b"up_axis",
];

/// Where a path from an object leads.
pub(super) fn leads(path: &[u8]) -> Leads {
    let (is_bone, rest) = match path.strip_prefix(b"pose.bones") {
        Some(rest) => match after_key(rest) {
            Some(rest) => (true, rest),
            None => return ToSetting(true),
        },
        None => (false, path),
    };
    // What people add themselves is in brackets at once. A bone's own numbers come after a dot.
    let rest = match rest.strip_prefix(b".") {
        Some(rest) if is_bone => rest,
        _ if rest.starts_with(b"[") => return Elsewhere,
        _ if is_bone => return ToSetting(true),
        _ => rest,
    };
    if let Some(rest) = rest.strip_prefix(b"constraints") {
        let number = after_key(rest).and_then(|rest| rest.strip_prefix(b"."));
        let number = number.map(|number| match number.strip_prefix(b"targets") {
            Some(rest) => after_key(rest)
                .and_then(|rest| rest.strip_prefix(b"."))
                .unwrap_or(number),
            None => number,
        });
        return if number.is_some_and(is_constraint_number) {
            ToPlace(is_bone)
        } else {
            ToSetting(is_bone)
        };
    }
    if NUMBERS.contains(&rest) || is_bone && BONE_NUMBERS.contains(&rest) {
        ToPlace(is_bone)
    } else if SETTINGS.iter().any(|start| rest.starts_with(start)) {
        ToSetting(is_bone || rest.starts_with(b"pose.") || rest.starts_with(b"data."))
    } else {
        Elsewhere
    }
}

fn is_constraint_number(name: &[u8]) -> bool {
    let is_axis = |part: &&[u8]| matches!(*part, b"x" | b"y" | b"z");
    let parts = || name.split(|b| *b == b'_');
    if parts().filter(is_axis).count() > 1 {
        return false;
    }
    let without: Vec<&[u8]> = parts().filter(|part| !is_axis(part)).collect();
    CONSTRAINT_NUMBERS.contains(&&*without.join(&b'_'))
}

/// What comes after a name or a number in brackets.
fn after_key(path: &[u8]) -> Option<&[u8]> {
    let inside = path.strip_prefix(b"[")?;
    let Some(name) = inside.strip_prefix(b"\"") else {
        let end = inside.iter().position(|b| !b.is_ascii_digit())?;
        return inside[end..].strip_prefix(b"]");
    };
    let mut escaped = false;
    let end = name.iter().position(|b| {
        let is_end = *b == b'"' && !escaped;
        escaped = *b == b'\\' && !escaped;
        is_end
    })?;
    name[end + 1..].strip_prefix(b"]")
}

/// Whether what a path from an object leads to can be read in a clean copy: its place, or that of
/// one of its bones.
pub(super) fn is_place(path: &[u8]) -> bool {
    let rest = match path.strip_prefix(b"pose.bones") {
        Some(rest) => after_key(rest).and_then(|rest| rest.strip_prefix(b".")),
        None => Some(path),
    };
    let places: [&[u8]; 5] = [b"location", b"rotation_", b"scale", b"delta_", b"matrix"];
    rest.is_some_and(|rest| places.iter().any(|start| rest.starts_with(start)))
}

/// Whether a path from an armature leads to something that can change where its bones are, not to how
/// it is shown.
pub(super) fn changes_armature(path: &[u8]) -> bool {
    const SHOWS: &[&[u8]] = &[b"hide", b"color", b"show_", b"select", b"[", b"collections"];
    match path.strip_prefix(b"bones") {
        Some(rest) => {
            let rest = after_key(rest).unwrap_or_default();
            let rest = rest.strip_prefix(b".").unwrap_or(rest);
            !SHOWS.iter().any(|start| rest.starts_with(start))
        }
        None => path.starts_with(b"pose_position"),
    }
}

/// Whether a path from a scene leads to its frame, the only thing in it that a copy has.
pub(super) fn is_frame(path: &[u8]) -> bool {
    path.starts_with(b"frame_current") || path.starts_with(b"frame_float")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_moves_bones_changes_an_armature() {
        for path in [
            "pose_position",
            r#"bones["A"].inherit_scale"#,
            "bones[0].bbone_x",
            "bones[\"A",
        ] {
            assert!(changes_armature(path.as_bytes()), "{path}");
        }
        for path in [
            "show_names",
            "display_type",
            r#"["bones"]"#,
            r#"bones["A"].hide"#,
            r#"bones["A"]["own"]"#,
            r#"collections["A"].is_visible"#,
        ] {
            assert!(!changes_armature(path.as_bytes()), "{path}");
        }
    }

    #[test]
    fn a_path_leads_where_it_says() {
        for (path, to) in [
            ("location", ToPlace(false)),
            ("delta_rotation_euler", ToPlace(false)),
            ("rotation_mode", ToSetting(false)),
            ("parent_type", ToSetting(false)),
            ("parent.data.pose_position", ToSetting(false)),
            ("data.pose_position", ToSetting(true)),
            ("pose.ik_solver", ToSetting(true)),
            ("color", Elsewhere),
            ("hide_viewport", Elsewhere),
            (r#"["location"]"#, Elsewhere),
            (r#"modifiers["A"].strength"#, Elsewhere),
            (r#"pose.bones["A"].location"#, ToPlace(true)),
            (r#"pose.bones["\"].x[\\"].ik_stretch"#, ToPlace(true)),
            ("ik_stretch", Elsewhere),
            (r#"pose.bones["A"].rotation_mode"#, ToSetting(true)),
            (r#"pose.bones["A"]["location"]"#, Elsewhere),
            (r#"pose.bones["A"].bbone_rollin"#, Elsewhere),
            (r#"pose.bones["A"]location"#, ToSetting(true)),
            (r#"pose.bones["A"#, ToSetting(true)),
            (r#"constraints["A"].influence"#, ToPlace(false)),
            ("constraints[0].use_x", ToPlace(false)),
            (r#"constraints["A"].use_min_x"#, ToPlace(false)),
            (r#"constraints["A"].from_max_x_rot"#, ToPlace(false)),
            (r#"constraints["A"].targets[1].weight"#, ToPlace(false)),
            (r#"constraints["A"].targets[1].target"#, ToSetting(false)),
            (r#"constraints["A"].track_axis"#, ToSetting(false)),
            (r#"constraints["A"].owner_space"#, ToSetting(false)),
            (r#"constraints["A"].map_to_x_from"#, ToSetting(false)),
            (r#"constraints["A"].target.rotation_mode"#, ToSetting(false)),
            (r#"pose.bones["A"].constraints["B"].max_z"#, ToPlace(true)),
            (
                r#"pose.bones["A"].constraints["B"].mix_mode"#,
                ToSetting(true),
            ),
        ] {
            assert_eq!(leads(path.as_bytes()), to, "{path}");
        }
    }
}
