//! Files made by hand ([`super::made`]) and the ones in `fixtures/blender`, whole, damaged and made
//! to do harm. None is given to a Blender here.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;

use super::made::{Made, To};
use super::*;
use dna::Kind;

const NEWEST: (u32, u32) = (5, 2);

struct Folder(tempfile::TempDir);

impl Folder {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    /// Reads a file with this in it.
    fn open(&self, file: &[u8]) -> Result<Blend> {
        std::fs::write(self.path("file"), file).unwrap();
        let _ = std::fs::remove_file(self.path("plain"));
        Blend::open(&self.path("file"), &self.path("plain"), NEWEST)
    }

    /// The clean copy of a file with this in it.
    fn clean(&self, file: &[u8]) -> Result<Vec<u8>> {
        let blend = self.open(file)?;
        let _ = std::fs::remove_file(self.path("clean"));
        let libraries: Vec<String> = blend
            .libraries()?
            .iter()
            .map(|_| "/its/copy".into())
            .collect();
        blend.write_clean(&self.path("clean"), &libraries)?;
        blend.facts()?;
        Ok(std::fs::read(self.path("clean")).unwrap())
    }
}

fn fixtures() -> Vec<Vec<u8>> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/blender/");
    let names = ["lopsided_axes", "nested_parents", "multi_material_prop"];
    let folder_of = Folder::new();
    let read = |name| {
        let file = std::fs::read(format!("{folder}{name}.blend")).unwrap();
        // Unpacked, so that it can be changed.
        let mut blend = folder_of.open(&file).unwrap();
        let mut plain = Vec::new();
        blend.plain.rewind().unwrap();
        blend.plain.read_to_end(&mut plain).unwrap();
        plain
    };
    names.map(read).into()
}

fn contains(bytes: &[u8], what: &str) -> bool {
    let what = what.as_bytes();
    bytes.windows(what.len()).any(|part| part == what)
}

/// The struct and field of each text, with where it is and how long it can be.
type Texts = Vec<(String, u64, usize)>;
/// The struct and field of each pointer, with where it leads.
type Pointers = Vec<(String, u64)>;

/// Every text in a file, and every pointer.
fn texts_and_pointers(blend: &Blend) -> (Texts, Pointers) {
    fn look(
        dna: &Dna,
        structure: usize,
        at: u64,
        bytes: &[u8],
        texts: &mut Vec<(String, u64, usize)>,
        pointers: &mut Vec<(String, u64)>,
    ) {
        for field in &dna.structs[structure].fields {
            let name = format!("{}.{}", dna.structs[structure].name, field.name);
            let there = &bytes[field.offset..field.offset + field.size];
            match field.kind {
                Kind::Struct(inner) => {
                    let size = dna.structs[inner].size;
                    for (n, one) in there.chunks_exact(size).enumerate() {
                        let at = at + (field.offset + n * size) as u64;
                        look(dna, inner, at, one, texts, pointers);
                    }
                }
                Kind::Pointer(_) => pointers.extend(
                    there
                        .as_chunks::<8>()
                        .0
                        .iter()
                        .map(|one| (name.clone(), dna::address(one))),
                ),
                Kind::Number(_) if field.is_text() => {
                    texts.push((name, at + field.offset as u64, field.size));
                }
                Kind::Number(_) => {}
            }
        }
    }
    let mut texts = Vec::new();
    let mut pointers = Vec::new();
    for block in blend.blocks.iter().filter(|block| block.code != *b"DNA1") {
        let size = blend.dna.structs[block.structure].size;
        if size == 0 || block.bytes < size as u64 * block.count {
            continue;
        }
        let bytes = blend.load_of(block).unwrap();
        for (n, one) in bytes
            .chunks_exact(size)
            .take(block.count as usize)
            .enumerate()
        {
            let at = block.offset + (n * size) as u64;
            look(
                &blend.dna,
                block.structure,
                at,
                one,
                &mut texts,
                &mut pointers,
            );
        }
    }
    (texts, pointers)
}

/// The rule of the whole module, checked without looking at how it is done: a text is planted
/// everywhere a text can be, and it may only come out where a name belongs.
#[test]
fn only_names_get_into_a_copy_and_every_pointer_leads_somewhere() {
    const PLANTED: &[u8] = b"//PLANTED/here\0";
    let folder = Folder::new();
    for mut file in fixtures() {
        let blend = folder.open(&file).unwrap();
        let (texts, _) = texts_and_pointers(&blend);
        assert!(texts.len() > 100, "{}", texts.len());
        for (field, at, _) in &texts {
            // Blender's own type is in this one.
            if field != "ID.name" {
                file[*at as usize..][..PLANTED.len()].copy_from_slice(PLANTED);
            }
        }
        drop(blend);

        let clean = folder.clean(&file).unwrap();
        let copy = folder.open(&clean).unwrap();
        let (texts, pointers) = texts_and_pointers(&copy);
        let came_out: BTreeSet<&str> = texts
            .iter()
            .filter(|(_, at, _)| clean[*at as usize..].starts_with(PLANTED))
            .map(|(field, ..)| field.as_str())
            .collect();
        let names = ["Object.parsubstr", "ViewLayer.name"];
        assert_eq!(came_out, BTreeSet::from(names));
        // And nowhere else, such as in what is left of a list.
        let everywhere = clean.windows(PLANTED.len()).filter(|part| *part == PLANTED);
        let in_texts = texts
            .iter()
            .filter(|(_, at, _)| clean[*at as usize..].starts_with(PLANTED));
        assert_eq!(everywhere.count(), in_texts.count());

        let there: HashSet<u64> = copy.blocks.iter().map(|block| block.address).collect();
        for (field, to) in pointers {
            assert!(to == 0 || there.contains(&to), "{field} leads nowhere");
        }
        let kinds: BTreeSet<&str> = copy
            .blocks
            .iter()
            .map(|block| copy.dna.structs[block.structure].name.as_str())
            .collect();
        for gone in [
            "bNode",
            "bNodeTree",
            "Image",
            "PackedFile",
            "wmWindowManager",
            "bScreen",
        ] {
            assert!(!kinds.contains(gone), "{gone}");
        }
    }
}

/// Why each object that might be somewhere else is, by its name. This is for one file: what puts
/// several together is in `core`.
fn doubted(facts: &Facts) -> BTreeMap<String, Why> {
    let mut found = facts.doubts.clone();
    let mut at = 0;
    while let Some((on, why)) = found.get(at).cloned() {
        for lean in facts.leans.iter().filter(|lean| lean.on == on) {
            if !found.iter().any(|(part, _)| *part == lean.what) {
                found.push((lean.what.clone(), lean.why.clone().unwrap_or(why.clone())));
            }
        }
        at += 1;
    }
    let places = found.into_iter().filter(|(p, _)| p.side == Side::Place);
    places
        .map(|(part, why)| (String::from_utf8(part.item.name).unwrap(), why))
        .collect()
}

/// The names of the objects in a file that might be somewhere else.
fn uncertain(folder: &Folder, made: &Made) -> Vec<String> {
    let facts = folder.open(&made.file()).unwrap().facts().unwrap();
    doubted(&facts).into_keys().collect()
}

/// An object with everything on it that makes Blender read, write or delete.
fn harmful() -> Made {
    let mut made = Made::new();
    made.set(made.scene(), "pic", To::Text("/PLANTED/render"));
    let text = made.item("Text", "TXPLANTED.py");
    made.set(text, "flags", To::Number(16));
    made.bytes(b"open('/PLANTED/text', 'w')\0");
    let fluid = made.item("Object", "OBFluid");
    let modifier = made.part("DATA", "FluidModifierData", 1);
    let domain = made.part("DATA", "FluidDomainSettings", 1);
    made.set(domain, "cache_directory", To::Text("/PLANTED/fluid"));
    made.set(modifier, "domain", To::Part(domain));
    made.list(fluid, "modifiers", &[modifier]);
    let cached = made.item("Object", "OBCached");
    let constraint = made.part("DATA", "bConstraint", 1);
    made.set(constraint, "type", To::Number(28));
    let cache = made.part("DATA", "bTransformCacheConstraint", 1);
    made.set(cache, "object_path", To::Text("/PLANTED/cache"));
    made.set(constraint, "data", To::Part(cache));
    made.list(cached, "constraints", &[constraint]);
    let driven = made.item("Object", "OBDriven");
    drive(&mut made, driven, "open('/PLANTED/driver', 'w')");
    let properties = made.part("DATA", "IDProperty", 1);
    made.set(properties, "name", To::Text("/PLANTED/property"));
    made.set(driven, "id.properties", To::Part(properties));
    made.picture_material("Shown", &["/PLANTED/picture.png"]);
    made
}

/// Has the object copy the place of another.
fn locate(made: &mut Made, object: u64, target: u64) -> u64 {
    let constraint = made.part("DATA", "bConstraint", 1);
    made.set(constraint, "type", To::Number(9));
    let locate = made.part("DATA", "bLocateLikeConstraint", 1);
    made.set(locate, "tar", To::Part(target));
    made.set(constraint, "data", To::Part(locate));
    made.list(object, "constraints", &[constraint]);
    constraint
}

/// Adds an object that hangs on another, as the number says.
fn hang(made: &mut Made, name: &str, on: u64, how: i64) -> u64 {
    let object = made.item("Object", name);
    made.set(object, "parent", To::Part(on));
    made.set(object, "partype", To::Number(how));
    object
}

/// Has a formula move the object. Gives the driver's curve and the driver.
fn drive(made: &mut Made, object: u64, expression: &str) -> (u64, u64) {
    let data = made.part("DATA", "AnimData", 1);
    made.set(object, "adt", To::Part(data));
    let curve = made.part("DATA", "FCurve", 1);
    let path = made.bytes(b"location\0");
    made.set(curve, "rna_path", To::Part(path));
    let driver = made.part("DATA", "ChannelDriver", 1);
    made.set(driver, "type", To::Number(1));
    made.set(driver, "expression", To::Text(expression));
    made.set(curve, "driver", To::Part(driver));
    made.list(data, "drivers", &[curve]);
    (curve, driver)
}

/// The same with one that takes the average of its variables, so without a formula.
fn measure(made: &mut Made, object: u64) -> (u64, u64) {
    let (curve, driver) = drive(made, object, "");
    made.set(driver, "type", To::Number(0));
    (curve, driver)
}

#[test]
fn nothing_that_does_harm_is_in_a_copy() {
    let folder = Folder::new();
    let file = harmful().file();
    let clean = folder.clean(&file).unwrap();
    assert!(contains(&file, "PLANTED") && !contains(&clean, "PLANTED"));
    let copy = folder.open(&clean).unwrap();
    let has = |of: &str| {
        let of = copy.dna.find(of);
        copy.blocks.iter().any(|block| Some(block.structure) == of)
    };
    for gone in [
        "Text",
        "FluidModifierData",
        "FluidDomainSettings",
        "bConstraint",
        "bTransformCacheConstraint",
        "IDProperty",
        "Image",
        "bNode",
    ] {
        assert!(!has(gone), "{gone}");
    }
    assert!(has("Object") && has("Scene") && has("Material"));

    // It is said of each what that means for its place.
    let facts = folder.open(&file).unwrap().facts().unwrap();
    assert!(facts.has_scripts);
    let doubted = doubted(&facts);
    assert!(!doubted.contains_key("Fluid"), "a modifier doesn't move it");
    assert!(doubted["Cached"].contains("isn't read"));
    assert!(doubted["Driven"].contains("formula"));
}

#[test]
fn what_only_places_an_object_stays() {
    let mut made = Made::new();
    let target = made.item("Object", "OBTarget");
    let follower = made.item("Object", "OBFollower");
    locate(&mut made, follower, target);
    let driven = made.item("Object", "OBDriven");
    let (_, driver) = measure(&mut made, driven);
    let variable = made.part("DATA", "DriverVar", 1);
    made.set(variable, "num_targets", To::Number(1));
    made.set(variable, "type", To::Number(3));
    made.set(variable, "targets.id", To::Part(target));
    made.list(driver, "variables", &[variable]);
    let folder = Folder::new();
    let clean = folder.clean(&made.file()).unwrap();
    let copy = folder.open(&clean).unwrap();
    let (_, pointers) = texts_and_pointers(&copy);
    for follows in ["bLocateLikeConstraint.tar", "DriverTarget.id"] {
        assert!(pointers.contains(&(follows.into(), target)), "{follows}");
    }

    let facts = copy.facts().unwrap();
    assert!(doubted(&facts).is_empty(), "{:?}", facts.doubts);
    let mut leans = facts.leans.iter();
    assert!(leans.any(|lean| lean.what.item.name == b"Follower" && lean.on.item.name == b"Target"));
    assert!(!facts.has_scripts);
}

#[test]
fn a_turn_kept_beside_the_others_stays() {
    let mut made = Made::new();
    let object = made.item("Object", "OBTurned");
    let turn = [0.5f32, -0.5, 0.25, 0.625];
    made.set(object, "dquat", To::Decimals(&turn));
    let folder = Folder::new();
    let clean = folder.clean(&made.file()).unwrap();
    let turn = turn.map(f32::to_le_bytes).concat();
    assert!(clean.windows(16).any(|part| part == turn));
}

/// Blender looks some numbers up without a check, so what isn't needed doesn't get in.
#[test]
fn only_what_measuring_needs_is_in_a_copy() {
    let folder = Folder::new();
    for mut file in fixtures() {
        let blend = folder.open(&file).unwrap();
        let blocks = |blend: &Blend, of: &str| -> Vec<std::ops::Range<usize>> {
            let of = blend.dna.find(of);
            let blocks = blend.blocks.iter().filter(|b| Some(b.structure) == of);
            let range = |b: &Block| b.offset as usize..(b.offset + b.bytes) as usize;
            blocks.map(range).collect()
        };
        let settings = blocks(&blend, "ToolSettings");
        let size = settings[0].len();
        drop(blend);
        file[settings[0].clone()].fill(0x7f);
        std::fs::write(folder.path("changed"), &file).unwrap();
        for (of, field) in [
            ("Object", "mode"),
            ("Object", "transflag"),
            ("Object", "dt"),
            ("Mesh", "act_face"),
            ("Base", "flag"),
        ] {
            made::change(&folder.path("changed"), of, field, 0x7f);
        }
        let file = std::fs::read(folder.path("changed")).unwrap();
        let clean = folder.clean(&file).unwrap();
        let copy = folder.open(&clean).unwrap();
        let settings = blocks(&copy, "ToolSettings");
        assert_eq!(settings[0].len(), size);
        assert!(clean[settings[0].clone()].iter().all(|byte| *byte == 0));
        for (of, fields) in [
            ("Object", &["mode", "transflag", "dt"][..]),
            ("Mesh", &["act_face"]),
            ("Base", &["flag"]),
        ] {
            for at in blocks(&copy, of) {
                let of = copy.dna.find(of).unwrap();
                let view = copy.dna.view(of, &clean[at]).unwrap();
                for field in fields {
                    // Not by its name: nothing here goes by it.
                    let mut all = view.structure.fields.iter();
                    let field = all.find(|one| one.name == *field).unwrap();
                    let there = &view.bytes[field.offset..field.offset + field.size];
                    assert!(there.iter().all(|byte| *byte == 0), "{}", field.name);
                }
            }
        }
    }
}

#[test]
fn what_is_behind_a_texts_end_stays_behind() {
    let mut made = Made::new();
    let object = made.item("Object", "OBObject\0PLANTED");
    made.set(object, "parsubstr", To::Text("Bone\0PLANTED"));
    let (curve, _) = drive(&mut made, object, "PLANTED");
    // Blender 3.6 and older write some bytes more than there are, whatever they are.
    let path = made.bytes(b"location\0PLANTED");
    made.set(curve, "rna_path", To::Part(path));
    let clean = Folder::new().clean(&made.file()).unwrap();
    assert!(!contains(&clean, "PLANTED"));
    for kept in ["OBObject\0", "Bone\0", "location\0"] {
        assert!(contains(&clean, kept), "{kept}");
    }
}

#[test]
fn a_place_that_comes_from_what_isnt_kept_is_doubted() {
    const PATH: i64 = 0;
    const CONTEXT: i64 = 4;
    let folder = Folder::new();
    let driven_by = |kind: i64, on: Option<&str>, path: &str| {
        let mut made = Made::new();
        let on = on.map_or(0, |on| match on {
            "Scene" => made.scene(),
            of => made.item(
                of,
                &format!("{}Other", if of == "Mesh" { "ME" } else { "OB" }),
            ),
        });
        let object = made.item("Object", "OBDriven");
        let (_, driver) = drive(&mut made, object, "a");
        let variable = made.part("DATA", "DriverVar", 1);
        made.set(variable, "name", To::Text("a"));
        made.set(variable, "type", To::Number(kind));
        made.set(variable, "num_targets", To::Number(1));
        let path = made.bytes(&[path.as_bytes(), b"\0"].concat());
        made.set(variable, "targets.id", To::Part(on));
        made.set(variable, "targets.rna_path", To::Part(path));
        made.list(driver, "variables", &[variable]);
        !uncertain(&folder, &made).is_empty()
    };
    for (kind, on, path) in [
        (PATH, Some("Object"), "location.x"),
        (PATH, Some("Object"), "matrix_world[0][3]"),
        (PATH, Some("Object"), "pose.bones[\"a\"].scale[1]"),
        (PATH, Some("Scene"), "frame_current"),
        (CONTEXT, None, "frame_current"),
        (3, Some("Object"), ""),
    ] {
        assert!(!driven_by(kind, on, path), "{kind} {path}");
    }
    for (kind, on, path) in [
        (PATH, Some("Object"), "[\"property\"]"),
        (PATH, Some("Object"), "pose.bones[\"a\"][\"property\"]"),
        (PATH, Some("Object"), "modifiers[\"a\"].strength"),
        (PATH, Some("Object"), "pass_index"),
        (PATH, Some("Mesh"), "vertices[0].co[1]"),
        (PATH, Some("Scene"), "render.fps"),
        (CONTEXT, None, "render.fps"),
        (CONTEXT, None, "[\"property\"]"),
    ] {
        assert!(driven_by(kind, on, path), "{path}");
    }

    // A constraint that takes it along with a bone that bends, or might.
    let on_a_bone = |segments: i64, flag: i64| {
        let mut made = Made::new();
        let bones = made.item("bArmature", "ARBones");
        let bone = made.part("DATA", "Bone", 1);
        made.set(bone, "segments", To::Number(segments));
        made.list(bones, "bonebase", &[bone]);
        let rig = made.item("Object", "OBRig");
        made.set(rig, "type", To::Number(25));
        made.set(rig, "data", To::Part(bones));
        let object = made.item("Object", "OBCarried");
        let constraint = made.part("DATA", "bConstraint", 1);
        made.set(constraint, "type", To::Number(30));
        made.set(constraint, "flag", To::Number(flag));
        let armature = made.part("DATA", "bArmatureConstraint", 1);
        let target = made.part("DATA", "bConstraintTarget", 1);
        made.set(target, "tar", To::Part(rig));
        made.set(target, "subtarget", To::Text("Bone"));
        made.list(armature, "targets", &[target]);
        made.set(constraint, "data", To::Part(armature));
        made.list(object, "constraints", &[constraint]);
        !uncertain(&folder, &made).is_empty()
    };
    // An armature constraint always follows the bend, whether it is marked to or not.
    let found = [(1, 0), (1, 1024), (4, 0), (4, 1024)].map(|(n, flag)| on_a_bone(n, flag));
    assert_eq!(found, [false, false, true, true]);
}

#[test]
fn what_hangs_on_a_final_shape_is_doubted() {
    let folder = Folder::new();
    let on = |kind: i64, how: i64, change: &dyn Fn(&mut Made, u64)| {
        let mut made = Made::new();
        let data = match kind {
            1 => made.triangle("Data"),
            2 => made.item("Curve", "CUData"),
            _ => 0,
        };
        let object = made.item("Object", "OBOn");
        made.set(object, "type", To::Number(kind));
        made.set(object, "data", To::Part(data));
        change(&mut made, object);
        hang(&mut made, "OBHeld", object, how);
        uncertain(&folder, &made).contains(&"Held".to_string())
    };
    let [mesh, curve, surface, lattice]: [i64; 4] = [1, 2, 3, 22];
    let [object, point, three_points] = [0, 5, 6];
    let nothing = |_: &mut Made, _| {};
    let modified = |made: &mut Made, object| {
        let modifier = made.part("DATA", "MirrorModifierData", 1);
        made.list(object, "modifiers", &[modifier]);
    };
    // Blender counts one that an armature or a lattice deforms as its parent as modified too.
    let deformed = |made: &mut Made, object| {
        let by = made.item("Object", "OBDeforms");
        made.set(object, "parent", To::Part(by));
        made.set(object, "partype", To::Number(4));
    };
    for how in [point, three_points] {
        assert!(!on(mesh, how, &nothing));
        assert!(on(mesh, how, &modified) && on(mesh, how, &deformed));
        assert!(on(surface, how, &nothing) && on(lattice, how, &nothing));
    }
    assert!(!on(mesh, object, &modified) && !on(mesh, object, &deformed));
    assert!(!on(surface, object, &nothing) && !on(lattice, object, &nothing));
    // A path takes what hangs on it along.
    let path = |made: &mut Made, object: u64| {
        let curve = made.item("Curve", "CUPath");
        made.set(curve, "flag", To::Number(8));
        made.set(object, "data", To::Part(curve));
    };
    assert!(!on(curve, object, &nothing) && on(curve, object, &path));
}

#[test]
fn what_a_group_of_points_places_is_doubted() {
    let folder = Folder::new();
    for (kind, group, expected) in [(1, "", false), (1, "Group", true), (22, "Group", true)] {
        let mut made = Made::new();
        let target = made.item("Object", "OBTarget");
        made.set(target, "type", To::Number(kind));
        let object = made.item("Object", "OBFollower");
        locate(&mut made, object, target);
        made.set_all("bLocateLikeConstraint", "subtarget", To::Text(group));
        let found = uncertain(&folder, &made).contains(&"Follower".to_string());
        assert_eq!(found, expected, "{kind} {group:?}");
    }
}

/// Adds an action with one curve on this path, and gives the action and the curve.
fn action(made: &mut Made, path: &str) -> (u64, u64) {
    let action = made.item("bAction", "ACMoves");
    let curve = made.part("DATA", "FCurve", 1);
    let path = made.bytes(&[path.as_bytes(), b"\0"].concat());
    made.set(curve, "rna_path", To::Part(path));
    let key = made.part("DATA", "BezTriple", 1);
    made.set(curve, "bezt", To::Part(key));
    made.set(curve, "totvert", To::Number(1));
    made.list(action, "curves", &[curve]);
    (action, curve)
}

#[test]
fn an_animation_that_isnt_kept_whole_is_doubted() {
    let folder = Folder::new();
    // By itself, and through a constraint that plays it.
    let moved = |path: &str, change: &dyn Fn(&mut Made, u64, u64)| {
        let mut made = Made::new();
        let (action, curve) = action(&mut made, path);
        change(&mut made, action, curve);
        let object = made.item("Object", "OBMoved");
        let data = made.part("DATA", "AnimData", 1);
        made.set(data, "action", To::Part(action));
        made.set(object, "adt", To::Part(data));
        let object = made.item("Object", "OBPlays");
        let constraint = made.part("DATA", "bConstraint", 1);
        made.set(constraint, "type", To::Number(12));
        let plays = made.part("DATA", "bActionConstraint", 1);
        made.set(plays, "act", To::Part(action));
        made.set(constraint, "data", To::Part(plays));
        made.list(object, "constraints", &[constraint]);
        let clean = folder.clean(&made.file()).unwrap();
        let copy = folder.open(&clean).unwrap();
        let flags = copy.dna.structs[copy.dna.find("FCurve").unwrap()]
            .fields
            .iter();
        let flag = flags.into_iter().find(|f| f.name == "flag").unwrap().offset;
        let mut curves = copy.blocks.iter();
        let curve = curves.find(|b| Some(b.structure) == copy.dna.find("FCurve"));
        let is_off = curve.is_some_and(|b| copy.load_of(b).unwrap()[flag] & 16 != 0);
        (uncertain(&folder, &made), is_off)
    };
    let nothing = |_: &mut Made, _, _| {};
    let both = || vec!["Moved".to_string(), "Plays".to_string()];
    assert_eq!(moved("location", &nothing), (vec![], false));
    let change = |of: &'static str, kind: i64| {
        move |made: &mut Made, _, curve| {
            let modifier = made.part("DATA", "FModifier", 1);
            made.set(modifier, "type", To::Number(kind));
            let data = made.part("DATA", of, 1);
            made.set(modifier, "data", To::Part(data));
            made.list(curve, "modifiers", &[modifier]);
        }
    };
    assert_eq!(moved("location", &change("FMod_Generator", 1)).0, both());
    // Of these there are only a few that the animation may set, so what sets one is off in the copy.
    assert_eq!(moved("rotation_mode", &nothing), (both(), true));
    assert_eq!(moved("color", &nothing), (vec![], true));
    let off = |made: &mut Made, _, curve| made.set(curve, "flag", To::Number(16));
    assert_eq!(moved("location", &off), (vec![], true));
    let group_off = |made: &mut Made, action, curve| {
        let group = made.part("DATA", "bActionGroup", 1);
        made.set(group, "flag", To::Number(16));
        made.list(action, "groups", &[group]);
        made.set(curve, "grp", To::Part(group));
    };
    // Blender goes by the group only when it mixes actions from NLA tracks, which is always doubted.
    assert_eq!(moved("location", &group_off), (vec![], false));
    // Blender takes this mark off when it opens the file.
    let led_nowhere = |made: &mut Made, _, curve| made.set(curve, "flag", To::Number(1024));
    assert_eq!(moved("location", &led_nowhere), (vec![], false));
}

/// Blenders before 5 gave each new driver such a formula.
#[test]
fn a_formula_that_changes_nothing_isnt_doubted() {
    let folder = Folder::new();
    let with = |numbers: [f32; 2], flag: i64| {
        let mut made = Made::new();
        let object = made.item("Object", "OBDriven");
        let (curve, _) = measure(&mut made, object);
        let modifier = made.part("DATA", "FModifier", 1);
        made.set(modifier, "type", To::Number(1));
        let formula = made.part("DATA", "FMod_Generator", 1);
        let numbers = made.bytes(&numbers.map(f32::to_le_bytes).concat());
        made.set(formula, "coefficients", To::Part(numbers));
        made.set(formula, "arraysize", To::Number(2));
        made.set(formula, "poly_order", To::Number(1));
        made.set(formula, "flag", To::Number(flag));
        made.set(modifier, "data", To::Part(formula));
        made.list(curve, "modifiers", &[modifier]);
        !uncertain(&folder, &made).is_empty()
    };
    assert!(!with([0.0, 1.0], 0));
    assert!(with([0.5, 1.0], 0) && with([0.0, 2.0], 0) && with([0.0, 1.0], 1));
}

#[test]
fn what_nla_tracks_move_is_doubted_unless_they_are_off() {
    const MUTED: i64 = 4;
    const SOLO: i64 = 8;
    const HAS_SOLO: i64 = 1;
    const IN_A_STRIP: i64 = 4;
    let folder = Folder::new();
    for (track, all, expected) in [
        (0, 0, true),
        (MUTED, 0, false),
        (MUTED | SOLO, HAS_SOLO, true),
        (MUTED, IN_A_STRIP, true),
    ] {
        let mut made = Made::new();
        let object = made.item("Object", "OBMixed");
        let data = made.part("DATA", "AnimData", 1);
        made.set(data, "flag", To::Number(all));
        let one = made.part("DATA", "NlaTrack", 1);
        made.set(one, "flag", To::Number(track));
        made.list(data, "nla_tracks", &[one]);
        made.set(object, "adt", To::Part(data));
        let found = !uncertain(&folder, &made).is_empty();
        assert_eq!(found, expected, "{track} {all}");
    }
}

/// A rig whose bones are uncertain says nothing of what only follows the rig itself.
#[test]
fn bones_are_doubted_apart_from_their_rig() {
    let folder = Folder::new();
    let mut made = Made::new();
    let bones = made.item("bArmature", "ARBones");
    let rig = made.item("Object", "OBRig");
    made.set(rig, "type", To::Number(25));
    made.set(rig, "data", To::Part(bones));
    let pose = made.part("DATA", "bPose", 1);
    made.set(pose, "iksolver", To::Number(1));
    made.set(rig, "pose", To::Part(pose));
    for (name, how) in [("OBOnRig", 0), ("OBDeformed", 4), ("OBOnBone", 7)] {
        hang(&mut made, name, rig, how);
    }
    for (name, part) in [("OBByRig", ""), ("OBByBone", "Bone")] {
        let object = made.item("Object", name);
        locate(&mut made, object, rig);
        made.set_last("bLocateLikeConstraint", "subtarget", To::Text(part));
    }
    assert_eq!(uncertain(&folder, &made), ["ByBone", "OnBone"]);
}

/// A constraint has more than one way to follow something.
#[test]
fn what_a_constraint_measures_from_is_followed() {
    let folder = Folder::new();
    for (kind, field) in [(9, "space_object"), (3, "poletar")] {
        for is_formula in [true, false] {
            let mut made = Made::new();
            let moved = made.item("Object", "OBMoved");
            if is_formula {
                drive(&mut made, moved, "1");
            } else {
                measure(&mut made, moved);
            }
            let still = made.item("Object", "OBStill");
            let object = made.item("Object", "OBMeasured");
            let constraint = made.part("DATA", "bConstraint", 1);
            made.set(constraint, "type", To::Number(kind));
            let own = if kind == 3 {
                "bKinematicConstraint"
            } else {
                "bLocateLikeConstraint"
            };
            let own = made.part("DATA", own, 1);
            made.set(own, "tar", To::Part(still));
            made.set(constraint, "data", To::Part(own));
            let holds_it = if kind == 3 { own } else { constraint };
            made.set(holds_it, field, To::Part(moved));
            made.list(object, "constraints", &[constraint]);
            let expected: &[&str] = if is_formula {
                &["Measured", "Moved"]
            } else {
                &[]
            };
            assert_eq!(uncertain(&folder, &made), expected, "{field} {is_formula}");
        }
    }
}

#[test]
fn an_armatures_own_animation_is_doubted_if_it_moves_bones() {
    let folder = Folder::new();
    for (path, expected) in [
        ("pose_position", true),
        ("bones[\"Bone\"].inherit_scale", true),
        ("show_names", false),
        ("location", false),
    ] {
        for driven in [false, true] {
            let mut made = Made::new();
            let (action, _) = action(&mut made, path);
            let bones = made.item("bArmature", "ARBones");
            if driven {
                let (curve, _) = measure(&mut made, bones);
                let path = made.bytes(&[path.as_bytes(), b"\0"].concat());
                made.set(curve, "rna_path", To::Part(path));
            } else {
                let data = made.part("DATA", "AnimData", 1);
                made.set(data, "action", To::Part(action));
                made.set(bones, "adt", To::Part(data));
            }
            let rig = made.item("Object", "OBRig");
            made.set(rig, "type", To::Number(25));
            made.set(rig, "data", To::Part(bones));
            hang(&mut made, "OBOnRig", rig, 0);
            hang(&mut made, "OBOnBone", rig, 7);
            let found = uncertain(&folder, &made);
            let names: &[&str] = if expected { &["OnBone"] } else { &[] };
            assert_eq!(found, names, "{path} {driven}");
        }
    }
}

/// Blender works some formulas out itself, and gives any other to Python, even with scripts off. It isn't
/// guessed which: it gets none.
#[test]
fn no_formula_is_in_a_copy() {
    let folder = Folder::new();
    // With the names of the driver's variables, and whether something else than the formula says the same.
    for (formula, variables, is_same) in [
        ("sesame", &["sesame"][..], true),
        (" sesame ", &["sesame"], true),
        ("sesame", &["sesame", "other"], false),
        ("sesame", &["other"], false),
        ("sesame", &[], false),
        ("frame", &["frame"], false),
        ("sesame()", &["sesame()"], false),
        ("", &[""], false),
        ("sesame * 2", &["sesame"], false),
        ("max(frame, 3)", &["sesame"], false),
        ("len((1,2,3))*2", &["sesame"], false),
    ] {
        let mut made = Made::new();
        let object = made.item("Object", "OBDriven");
        let (_, driver) = drive(&mut made, object, formula);
        let variables: Vec<u64> = variables
            .iter()
            .map(|name| {
                let variable = made.part("DATA", "DriverVar", 1);
                made.set(variable, "name", To::Text(name));
                variable
            })
            .collect();
        made.list(driver, "variables", &variables);
        let clean = folder.clean(&made.file()).unwrap();
        let copy = folder.open(&clean).unwrap();
        let block = |of| {
            copy.blocks
                .iter()
                .find(|b| Some(b.structure) == copy.dna.find(of))
        };
        let driver = block("ChannelDriver").expect("it stays");
        let bytes = copy.load_of(driver).unwrap();
        // Blender doesn't look for a formula in a driver of this kind, and there is none.
        assert_eq!(copy.view(driver, &bytes).unwrap().int("type"), Some(0));
        let fields = &copy.dna.structs[driver.structure].fields;
        let text = fields
            .iter()
            .find(|field| field.name == "expression")
            .unwrap();
        assert!(
            bytes[text.offset..][..text.size].iter().all(|b| *b == 0),
            "{formula}"
        );
        assert_eq!(block("DriverVar").is_some(), is_same, "{formula}");
        assert_eq!(uncertain(&folder, &made).is_empty(), is_same, "{formula}");
        let facts = folder.open(&made.file()).unwrap().facts().unwrap();
        assert_eq!(facts.has_scripts, !is_same, "{formula}");
    }
}

/// Blender cuts off a text that is longer than its own room for it, so another one than was checked
/// would get to it.
#[test]
fn a_text_that_blender_would_cut_off_is_refused() {
    let folder = Folder::new();
    // Before Blender 5 the names of data-blocks were shorter, too.
    let mut made = Made::new();
    made.header = b"BLENDER17-01v0405".to_vec();
    made.item("Object", &format!("OB{}", "a".repeat(64)));
    std::fs::write(folder.path("long"), made.file()).unwrap();
    for (opens_in, is_refused) in [((5, 2), false), ((4, 5), true)] {
        let blend = Blend::open(&folder.path("long"), &folder.path("plain"), opens_in).unwrap();
        let copy = blend.write_clean(&folder.path("copy"), &[]);
        assert_eq!(copy.is_err(), is_refused, "{opens_in:?}");
        std::fs::remove_file(folder.path("copy")).unwrap();
    }
}

/// Blender reads a file's description of itself in its own way. One that it could take for something
/// else than is taken for it here is refused.
#[test]
fn a_description_that_can_be_read_in_two_ways_is_refused() {
    let folder = Folder::new();
    let damaged = |file: &[u8]| matches!(folder.open(file), Err(BlendError::Damaged(_)));
    for (from, to) in [
        // It counts in 16 bits, so it would find what comes after these somewhere else.
        ("ChannelDriver: ", "ChannelDriver: char far[40000], "),
        ("ChannelDriver: ", "ChannelDriver: char far[4294967297], "),
        ("ChannelDriver: ", "ChannelDriver: char far[+4], "),
        ("ChannelDriver: ", "ChannelDriver: char fa:r[4], "),
        ("ChannelDriver: ", "ChannelDriver: void (*far[4])(), "),
        ("void *first, void *last", "void *last, void *first"),
        ("RigidBodyOb: ", "Group: int own\nRigidBodyOb: "),
    ] {
        assert!(damaged(&Made::described(from, to).file()), "{to}");
    }
    // Which type a number has goes by the type's place in the list.
    let file = Made::new().file();
    assert!(!damaged(&file));
    for (from, to) in [
        (&b"char\0uchar\0short\0"[..], &b"short\0uchar\0char\0"[..]),
        (b"TLEN\x01\0\x01\0\x02\0", b"TLEN\x01\0\x01\0\x01\0"),
    ] {
        let at = file.windows(from.len()).position(|found| found == from);
        let at = at.expect("it is in there");
        let mut other = file.clone();
        other[at..at + to.len()].copy_from_slice(to);
        assert!(damaged(&other), "{to:?}");
    }
}

/// What of a description is wrong, if a file with these structs in it is.
fn wrong_with(structs: &str) -> Option<BlendError> {
    Dna::read(&Made::of(structs).description()).err()
}

/// A field that something here goes by is read only if it is written as Blender writes it. So it doesn't
/// matter what Blender would make of one that isn't.
#[test]
fn every_field_that_is_read_is_written_as_blender_writes_it() {
    let structs = made::structs();
    let lines: BTreeMap<&str, &str> = structs
        .lines()
        .map(|line| (line.split(':').next().unwrap(), line))
        .collect();
    // Each with only the structs in it, because the rest takes long.
    let with = |name: &str, line: &str| {
        let mut all = BTreeMap::from([("ListBase", lines["ListBase"]), (name, line)]);
        let mut left = vec![line];
        while let Some(line) = left.pop() {
            for field in line.split_once(':').unwrap().1.split(',') {
                let of = field.trim().split(' ').next().unwrap();
                if let Some((of, line)) = lines.get_key_value(of)
                    && !all.contains_key(of)
                {
                    all.insert(of, line);
                    left.push(line);
                }
            }
        }
        let rest = all.values().map(|line| format!("{line}\n"));
        format!("raw_data:\n{}", rest.collect::<String>())
    };
    assert!(wrong_with(&structs).is_none());
    let mut tried = 0;
    for (name, fields) in shapes::newest() {
        let line = lines[name];
        assert!(wrong_with(&with(name, line)).is_none(), "{name}");
        for (of, full) in fields {
            let bare = full.trim_start_matches('*').split('[').next().unwrap();
            let stars = &full[..full.len() - full.trim_start_matches('*').len()];
            let lengths = full.split_once(bare).unwrap().1;
            for (as_a, as_one) in [
                (of, format!("*{full}")),
                (of, format!("**{full}")),
                (of, format!("(*{bare})()")),
                (of, format!("{full}[1]")),
                (of, format!("{full}[2]")),
                (of, format!("{stars}{bare}[1]")),
                (of, format!("{stars}{bare}[3]")),
                (of, format!("{stars}{bare}[1]{lengths}")),
                (of, format!("{stars}{bare}[300]")),
                (of, format!("{bare}{lengths}")),
                ("void", format!("*{bare}{lengths}")),
                ("void", format!("**{bare}{lengths}")),
                ("DriverVar", format!("*{bare}{lengths}")),
                ("rctf", format!("{bare}{lengths}")),
                ("ListBase", format!("{bare}{lengths}")),
                ("vec2i", format!("{stars}{bare}{lengths}")),
                ("char", format!("{stars}{bare}{lengths}")),
                ("uchar", format!("{stars}{bare}{lengths}")),
                ("short", format!("{stars}{bare}{lengths}")),
                ("int", format!("{stars}{bare}{lengths}")),
                ("float", format!("{stars}{bare}{lengths}")),
                ("double", format!("{stars}{bare}{lengths}")),
                ("int64_t", format!("{stars}{bare}{lengths}")),
            ] {
                // Some are how another Blender writes it.
                if shapes::shape(name).unwrap().knows(bare, as_a, &as_one) == Some(true) {
                    continue;
                }
                let ends = |text: &str| format!("{text}, ");
                let other = ends(line).replacen(
                    &ends(&format!(" {of} {full}")),
                    &ends(&format!(" {as_a} {as_one}")),
                    1,
                );
                let other = with(name, other.trim_end_matches(", "));
                // A struct can't be in itself, or be one that isn't described: there is no such file.
                let is_leaf = ["ListBase", "rctf", "vec2i"].contains(&as_a) && as_a != name
                    || dna::NUMBERS.iter().any(|number| number.0 == as_a);
                let is_inside = !as_one.starts_with(['*', '(']);
                if is_inside && !is_leaf && (full.starts_with('*') || as_a != of) {
                    continue;
                }
                assert!(wrong_with(&other).is_some(), "{name}: {as_a} {as_one}");
                tried += 1;
            }
        }
    }
    assert!(tried > 5000, "{tried}");
}
#[test]
fn a_description_that_isnt_a_blenders_is_refused() {
    let structs = made::structs();
    for (from, to) in [
        // Every Blender has these.
        (
            "bLocateLikeConstraint: Object *tar, ",
            "bLocateLikeConstraint: ",
        ),
        ("void *data, int64_t size", "int64_t size"),
        // The first stands for bytes of any kind.
        ("raw_data:", "Another:"),
        (
            "raw_data:",
            "Link: Link *next, Link *prev, char expression[256]",
        ),
        // It isn't used, but is there.
        ("raw_data:", "raw_data:\nOther: int far[]"),
        ("raw_data:", "raw_data:\nOther: int far[2"),
        ("raw_data:", "raw_data:\nOther: int *(far)"),
        // Blender would take the scene for one that has layers.
        ("ListBase view_layers", "ListBase render_layers"),
    ] {
        assert!(structs.contains(from), "{from}");
        // What isn't a length is left out by what makes the file, so the file says it in the end.
        let (plain, odd) = match to.split_once("Other: int ") {
            Some((_, odd)) => (to.replace(odd, "far"), odd),
            None => (to.to_string(), ""),
        };
        let others = structs.lines().filter(|line| !line.starts_with("Link:"));
        let others = others.map(|line| format!("{line}\n")).collect::<String>();
        let mut bytes = Made::of(&others.replacen(from, &plain, 1)).description();
        if !odd.is_empty() {
            assert!(Dna::read(&bytes).is_ok());
            let at = bytes
                .windows(5)
                .position(|part| part == b"\0far\0")
                .unwrap()
                + 1;
            bytes.splice(at..at + 3, odd.bytes());
            // The next part starts at a multiple of 4.
            let types = bytes.windows(4).position(|part| part == b"TYPE").unwrap();
            let end = bytes[..types].iter().rposition(|byte| *byte != 0).unwrap() + 2;
            bytes.splice(end..types, vec![0; end.next_multiple_of(4) - end]);
            let later = bytes.windows(4).position(|part| part == b"TLEN").unwrap();
            let end = bytes[..later].iter().rposition(|byte| *byte != 0).unwrap() + 2;
            bytes.splice(end..later, vec![0; end.next_multiple_of(4) - end]);
        }
        assert!(Dna::read(&bytes).is_err(), "{to}");
    }
}

/// A copy's description is put together from what was read here, so Blender can't read another one.
#[test]
fn a_copy_describes_what_was_read() {
    let folder = Folder::new();
    let described = |blend: &Blend| {
        let block = blend.blocks.iter().find(|b| b.code == *b"DNA1").unwrap();
        blend.load_of(block).unwrap()
    };
    let files = fixtures().into_iter().chain([Made::new().file()]);
    for mut file in files {
        let blend = folder.open(&file).unwrap();
        // It is what Blender wrote, but not what comes after it.
        let original = described(&blend);
        let block = blend.blocks.iter().find(|b| b.code == *b"DNA1").unwrap();
        let end = (block.offset + block.bytes) as usize;
        file.splice(end..end, *b"PLANTED!");
        let size = end - block.bytes as usize - 16;
        file[size..size + 8].copy_from_slice(&(block.bytes + 8).to_le_bytes());
        drop(blend);
        let clean = folder.clean(&file).unwrap();
        assert!(!contains(&clean, "PLANTED"));
        assert_eq!(described(&folder.open(&clean).unwrap()), original);
    }
}

/// How far a file gets: `None` if a copy could be made.
fn refusal(folder: &Folder, made: &Made) -> Option<BlendError> {
    folder.clean(&made.file()).err()
}

#[test]
fn a_file_whose_parts_dont_fit_is_refused() {
    type Change<'a> = &'a dyn Fn(&mut Made, u64, u64);
    let folder = Folder::new();
    let with = |change: Change<'_>| {
        let mut made = Made::new();
        let mesh = made.triangle("Mesh");
        let object = made.item("Object", "OBObject");
        made.set(object, "type", To::Number(1));
        made.set(object, "data", To::Part(mesh));
        change(&mut made, object, mesh);
        refusal(&folder, &made)
    };
    assert!(with(&|_, _, _| {}).is_none(), "the whole one");
    let offsets = |made: &mut Made, mesh, numbers: &[i32]| {
        let bytes: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
        // It has to belong to the mesh, so that is added again, last.
        let at = made.bytes(&bytes);
        made.set(mesh, "poly_offset_indices", To::Part(at));
    };
    let uv_map = |made: &mut Made, name: &[u8]| {
        let mesh = made.triangle("Other");
        let layer = made.part("DATA", "CustomDataLayer", 1);
        made.set(layer, "type", To::Number(49));
        made.set(layer, "name", To::Bytes(name));
        let places = made.bytes(&[0; 24]);
        made.set(layer, "data", To::Part(places));
        made.set(mesh, "ldata.layers", To::Part(layer));
        made.set(mesh, "ldata.totlayer", To::Number(1));
    };
    assert!(
        with(&|made, _, _| uv_map(made, b"UVMap")).is_none(),
        "a UV map"
    );
    let cases: [(&str, Change<'_>); 28] = [
        ("a UV map whose name isn't UTF-8", &|made, _, _| {
            uv_map(made, b"UV\xc3");
        }),
        ("a UV map whose name has no end", &|made, _, _| {
            uv_map(made, &[b'U'; 68]);
        }),
        ("a kind of formula that there isn't", &|made, _, _| {
            let object = made.item("Object", "OBDriven");
            let (_, driver) = drive(made, object, "1");
            made.set(driver, "type", To::Number(5));
        }),
        (
            "a scene whose own collection is something else",
            &|made, _, _| {
                let scene = made.item("Scene", "SCOther");
                let own = made.part("DATA", "Collection", 1);
                made.set(own, "id.name", To::Text("G\x01Scene Collection"));
                made.set(scene, "master_collection", To::Part(own));
            },
        ),
        ("a list that leads nowhere", &|made, _, _| {
            let object = made.item("Object", "OBList");
            let constraint = locate(made, object, object);
            made.set(constraint, "next", To::Part(1));
        }),
        ("a driven curve without its driver", &|made, _, _| {
            let object = made.item("Object", "OBDriven");
            let (curve, _) = measure(made, object);
            made.set(curve, "driver", To::Part(0));
        }),
        ("bones that are each other's parent", &|made, _, _| {
            let bones = made.item("bArmature", "ARBones");
            let [upper, lower] = [1, 2].map(|_| made.part("DATA", "Bone", 1));
            made.list(bones, "bonebase", &[upper]);
            made.list(upper, "childbase", &[lower]);
            made.set(lower, "parent", To::Part(upper));
            made.set(upper, "parent", To::Part(lower));
        }),
        ("a change to a curve that isn't kept", &|made, _, _| {
            let object = made.item("Object", "OBDriven");
            let (curve, _) = measure(made, object);
            let other = made.part("DATA", "FCurve", 1);
            let modifier = made.part("DATA", "FModifier", 1);
            made.set(modifier, "type", To::Number(4));
            let cycles = made.part("DATA", "FMod_Cycles", 1);
            made.set(modifier, "data", To::Part(cycles));
            made.set(modifier, "curve", To::Part(other));
            made.list(curve, "modifiers", &[modifier]);
        }),
        ("a bone in one that isn't its parent", &|made, _, _| {
            let bones = made.item("bArmature", "ARBones");
            let [upper, lower] = [1, 2].map(|_| made.part("DATA", "Bone", 1));
            made.list(bones, "bonebase", &[upper]);
            made.list(upper, "childbase", &[lower]);
        }),
        (
            "a way to hang on a parent that there isn't",
            &|made, object, _| {
                made.set(object, "partype", To::Number(8));
            },
        ),
        (
            "a space that there isn't, in a constraint",
            &|made, _, _| {
                let object = made.item("Object", "OBSpace");
                let constraint = locate(made, object, object);
                made.set(constraint, "tarspace", To::Number(-1));
            },
        ),
        ("one place for all of a mesh's points", &|made, _, _| {
            made.triangle("Other");
            made.set_all("AttributeArray", "is_single", To::Number(1));
        }),
        ("a name that isn't UTF-8", &|made, object, _| {
            made.set(object, "parsubstr", To::Bytes(b"B\xffne"));
        }),
        ("a name without an end", &|made, object, _| {
            made.set(object, "parsubstr", To::Bytes(&[b'B'; 64]));
        }),
        ("a path without an end", &|made, _, _| {
            let object = made.item("Object", "OBPath");
            let (curve, _) = measure(made, object);
            let path = made.bytes(b"location");
            made.set(curve, "rna_path", To::Part(path));
        }),
        ("more points than are there", &|made, _, mesh| {
            made.set(mesh, "totvert", To::Number(4));
        }),
        ("a number of points below zero", &|made, _, mesh| {
            made.set(mesh, "totvert", To::Number(-1));
        }),
        ("fewer points than its edges lead to", &|made, _, mesh| {
            made.set(mesh, "totvert", To::Number(2));
        }),
        ("a mesh without its faces", &|made, _, mesh| {
            made.set(mesh, "poly_offset_indices", To::Part(0));
        }),
        ("faces that lead past the corners", &|made, _, _| {
            let mesh = made.triangle("Other");
            offsets(made, mesh, &[0, 4]);
        }),
        ("a face with too few corners", &|made, _, _| {
            let mesh = made.triangle("Other");
            made.set(mesh, "totpoly", To::Number(2));
            offsets(made, mesh, &[0, 2, 3]);
        }),
        ("data of another kind", &|made, object, _| {
            made.set(object, "type", To::Number(25));
        }),
        ("a parent that isn't an object", &|made, object, mesh| {
            made.set(object, "parent", To::Part(mesh));
        }),
        ("fewer materials than it says", &|made, object, _| {
            made.set(object, "totcol", To::Number(2));
        }),
        ("a list that never ends", &|made, _, _| {
            let object = made.item("Object", "OBLoop");
            let one = made.part("DATA", "bConstraint", 1);
            made.list(object, "constraints", &[one]);
            made.set(one, "next", To::Part(one));
        }),
        ("a list of something else", &|made, _, _| {
            let object = made.item("Object", "OBList");
            let one = made.part("DATA", "FCurve", 1);
            made.list(object, "constraints", &[one]);
        }),
        ("one struct for two uses", &|made, _, _| {
            let object = made.item("Object", "OBTwice");
            let curves = [1, 2].map(|_| made.part("DATA", "FCurve", 1));
            let driver = made.part("DATA", "ChannelDriver", 1);
            for curve in curves {
                made.set(curve, "driver", To::Part(driver));
            }
            let data = made.part("DATA", "AnimData", 1);
            made.list(data, "drivers", &curves);
            made.set(object, "adt", To::Part(data));
        }),
        ("something of two kinds", &|made, object, _| {
            made.set(object, "id.name", To::Text("CAObject"));
        }),
    ];
    for (what, change) in cases {
        let found = with(change);
        assert!(
            matches!(found, Some(BlendError::Damaged(_))),
            "{what}: {found:?}"
        );
    }
}

/// Any way to break a file ends in a copy or in an error, and a copy can be read again.
#[test]
fn a_file_cut_short_or_with_wrong_bytes_never_breaks_the_reader() {
    let folder = Folder::new();
    // Always the same ones: `xorshift`.
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut random = move |most: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % most as u64) as usize
    };
    let mut linked = harmful();
    linked.triangle("Mesh");
    linked.library("//other.blend");
    linked.linked("OBLinked");
    let mut files = fixtures();
    files.truncate(1);
    files.push(linked.file());
    for file in files {
        let whole = folder.clean(&file).unwrap();
        assert!(folder.clean(&whole).is_ok(), "a copy of the copy");
        for _ in 0..150 {
            let cut = folder.clean(&file[..random(file.len())]);
            let refused = matches!(cut, Err(BlendError::Damaged(_) | BlendError::NotABlend));
            assert!(refused, "{:?}", cut.err());
        }
        let mut copies = 0;
        for _ in 0..400 {
            let mut wrong = file.clone();
            for _ in 0..1 + random(8) {
                let at = random(wrong.len());
                wrong[at] = [0, 0xff, 0x7f, random(256) as u8][random(4)];
            }
            match folder.clean(&wrong) {
                Ok(copy) => {
                    copies += 1;
                    assert!(
                        folder.clean(&copy).is_ok(),
                        "{:?}",
                        folder.clean(&copy).err()
                    );
                }
                Err(BlendError::Io(err)) => panic!("{err}"),
                Err(_) => {}
            }
        }
        assert!(
            copies > 20,
            "{copies}: it has to try more than the first part"
        );
    }
}

#[test]
fn a_first_line_says_which_blender_can_read_it() {
    let folder = Folder::new();
    let good = Made::new().file();
    let with = |start: &[u8]| {
        let file = [start, &good[17..]].concat();
        folder.open(&file).err()
    };
    assert!(with(b"BLENDER17-01v0502").is_none());
    // It is read, although what comes after this line isn't as it was then.
    let oldest = with(b"BLENDER-v280");
    assert!(matches!(oldest, Some(BlendError::Damaged(_))), "{oldest:?}");
    for start in [
        &b"BLENDER17-01v0503"[..],
        b"BLENDER17-02v0600",
        b"BLENDER-v503",
    ] {
        assert!(matches!(with(start), Some(BlendError::Newer(_))));
    }
    let Some(BlendError::Newer(version)) = with(b"BLENDER17-01v0710") else {
        panic!("it is newer");
    };
    assert_eq!(version, "7.10");
    for (start, advice) in [
        (b"BLENDER-V280", "big-endian"),
        (b"BLENDER_v280", "32-bit"),
        (b"BLENDER-v279", "before 2.80"),
    ] {
        let found = with(start);
        let Some(BlendError::Unsupported(what)) = found else {
            panic!("{found:?}");
        };
        assert!(
            what.contains(advice) && what.contains("save it again"),
            "{what}"
        );
    }
    // The second is what Git LFS leaves in a file's place.
    for other in [
        "",
        "version https://git-lfs.github.com/spec/v1\n",
        "BLENDER? No.",
        "PK",
    ] {
        let found = folder.open(other.as_bytes()).err();
        assert!(matches!(found, Some(BlendError::NotABlend)), "{found:?}");
    }
}

#[test]
fn packed_files_are_read_and_broken_ones_refused() {
    let folder = Folder::new();
    let file = Made::new().file();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(&file).unwrap();
    let gzip = gzip.finish().unwrap();
    // In two frames and one to skip, as Blender does it.
    let level = ruzstd::encoding::CompressionLevel::Fastest;
    let (first, second) = file.split_at(file.len() / 2);
    let frame = |part| ruzstd::encoding::compress_to_vec(part, level);
    let skipped = [0x5e, 0x2a, 0x4d, 0x18, 3, 0, 0, 0, 1, 2, 3];
    let zstd = [&frame(first)[..], &frame(second), &skipped].concat();
    let clean = folder.clean(&file).unwrap();
    for (name, packed) in [("gzip", gzip), ("zstd", zstd)] {
        assert_eq!(folder.clean(&packed).unwrap(), clean, "{name}");
        let cut = folder.clean(&packed[..packed.len() / 2]).err();
        assert!(
            matches!(cut, Some(BlendError::Damaged(_))),
            "{name}: {cut:?}"
        );
    }
    // Something after the end changes nothing, as in Blender.
    let zstd = [&frame(&file)[..], &skipped, b"x"].concat();
    assert_eq!(folder.clean(&zstd).unwrap(), clean);
    let start = folder.open(&[0x28, 0xb5, 0x2f, 0xfd, 1]).err();
    assert!(matches!(start, Some(BlendError::NotABlend)), "{start:?}");
}

#[test]
fn libraries_are_named_and_only_the_given_paths_are_in_a_copy() {
    let mut made = Made::new();
    made.library("//PLANTED/first.blend");
    made.linked("OBFirst");
    let second = made.library("//PLANTED/second.blend");
    let packed = made.part("DATA", "PackedFile", 1);
    let bytes = made.bytes(b"what is packed, and more");
    made.set(packed, "size", To::Number(14));
    made.set(packed, "data", To::Part(bytes));
    made.set(second, "packedfile", To::Part(packed));
    made.linked("OBSecond");
    let folder = Folder::new();
    let blend = folder.open(&made.file()).unwrap();
    let libraries = blend.libraries().unwrap();
    let paths: Vec<&str> = libraries.iter().map(|l| l.filepath.as_str()).collect();
    assert_eq!(paths, ["//PLANTED/first.blend", "//PLANTED/second.blend"]);
    assert_eq!([false, true], [0, 1].map(|n| libraries[n].is_packed()));
    blend
        .unpack_library(&libraries[1], &folder.path("unpacked"))
        .unwrap();
    let unpacked = std::fs::read(folder.path("unpacked")).unwrap();
    assert_eq!(unpacked, b"what is packed");

    let into = ["/copies/1.blend".to_string(), "/copies/2.blend".to_string()];
    blend.write_clean(&folder.path("copy"), &into).unwrap();
    let copy = std::fs::read(folder.path("copy")).unwrap();
    assert!(!contains(&copy, "PLANTED") && !contains(&copy, "what is packed"));
    let copy = folder.open(&copy).unwrap().libraries().unwrap();
    let paths: Vec<&str> = copy.iter().map(|l| l.filepath.as_str()).collect();
    assert_eq!(paths, into);

    // A packed file that says it is longer than it is.
    made.set(packed, "size", To::Number(1000));
    assert!(matches!(
        refusal(&folder, &made),
        Some(BlendError::Damaged(_))
    ));
}

/// Shade Auto Smooth packs what it needs from a file that ships with Blender this way, and so does
/// the asset browser.
#[test]
fn what_is_packed_thing_by_thing_is_in_a_copy_as_such() {
    let folder = Folder::new();
    let digest = [7u8; 16];
    // A mesh and the object that has it, of a library that is in the file, with the same digest.
    let with = |parent: bool, change: &dyn Fn(&mut Made, u64)| {
        let mut made = Made::new();
        let library = made.library("/PLANTED/essentials.blend");
        let inside = made.library("/PLANTED/essentials.blend");
        if parent {
            made.set(inside, "archive_parent_library", To::Part(library));
            made.set(inside, "flag", To::Number(1));
        }
        let mesh = made.triangle("Packed");
        let object = made.item("Object", "OBPacked");
        made.set(object, "type", To::Number(1));
        made.set(object, "data", To::Part(mesh));
        for packed in [mesh, object] {
            made.set(packed, "id.lib", To::Part(inside));
            made.set(packed, "id.flag", To::Number(0x8000));
            made.set(packed, "id.deep_hash", To::Bytes(&digest));
        }
        change(&mut made, inside);
        made
    };
    let made = with(true, &|_, _| {});
    let blend = folder.open(&made.file()).unwrap();
    // Nothing of either is anywhere else, so neither file is looked for.
    assert!(blend.libraries().unwrap().iter().all(|l| l.is_inside));
    let object = &blend.facts().unwrap().objects[0].item;
    assert_eq!(
        (object.library, &object.name[..]),
        (Some(1), &b"Packed"[..])
    );

    let clean = folder.clean(&made.file()).unwrap();
    assert!(!contains(&clean, "PLANTED"));
    let copy = folder.open(&clean).unwrap();
    let mut digests = BTreeSet::new();
    for item in copy.items.iter().filter(|item| !item.is_library()) {
        let bytes = copy.load(item.block).unwrap();
        let view = copy.view(&copy.blocks[item.block], &bytes).unwrap();
        if item.library.is_some() {
            assert_eq!(view.id().unwrap().int("flag"), Some(-0x8000));
            let digest = view.id().unwrap().inner("deep_hash").unwrap();
            digests.insert(digest.text("data").to_vec());
        }
    }
    // Blender would take two with the same one for one thing.
    let own = |code: &[u8; 2]| [&code[..], &digest[2..]].concat();
    assert_eq!(digests, BTreeSet::from([own(b"ME"), own(b"OB")]));

    let twice = with(true, &|made, inside| {
        let other = made.item("Object", "OBOther");
        made.set(other, "id.lib", To::Part(inside));
        made.set(other, "id.deep_hash", To::Bytes(&digest));
    });
    for (what, made) in [("twice", twice), ("elsewhere", with(false, &|_, _| {}))] {
        let found = refusal(&folder, &made);
        assert!(
            matches!(found, Some(BlendError::Damaged(_))),
            "{what}: {found:?}"
        );
    }
}

#[test]
fn all_modifiers_of_an_object_are_named_in_their_order() {
    let mut made = Made::new();
    let object = made.item("Object", "OBModified");
    // Of one kind the struct is only what all have, and of the others it is inside theirs.
    let modifiers = [
        ("MirrorModifierData", "modifier.type", 5),
        ("ModifierData", "type", 1),
        ("FluidModifierData", "modifier.type", 57),
    ]
    .map(|(of, field, kind)| {
        let one = made.part("DATA", of, 1);
        made.set(one, field, To::Number(kind));
        one
    });
    made.list(object, "modifiers", &modifiers);
    let folder = Folder::new();
    let facts = folder.open(&made.file()).unwrap().facts().unwrap();
    assert_eq!(facts.objects[0].modifiers, [5, 1, 57]);
}

#[test]
fn a_material_with_its_nodes_off_is_described_without_them() {
    let folder = Folder::new();
    for (header, use_nodes, nodes, color) in [
        (b"BLENDER17-01v0405", 1, 1, None),
        (b"BLENDER17-01v0405", 0, 0, Some(vec![0.0, 1.0, 0.0, 1.0])),
        // Since Blender 5 they can't be off, whatever the file says.
        (b"BLENDER17-01v0502", 0, 1, None),
    ] {
        let mut made = Made::new();
        made.header = header.to_vec();
        let material = made.picture_material("Shown", &["//a.png"]);
        made.set(material, "use_nodes", To::Number(use_nodes));
        made.set(material, "g", To::Decimals(&[1.0]));
        made.set(material, "roughness", To::Decimals(&[f32::NAN]));
        let facts = folder.open(&made.file()).unwrap().facts().unwrap();
        let found = &facts.materials[0];
        assert_eq!(found.nodes.len(), nodes);
        assert_eq!(found.tree.images.len(), nodes);
        assert_eq!((&found.base_color, found.roughness), (&color, None));
    }
}

#[test]
fn a_picture_in_two_files_says_which() {
    let mut made = Made::new();
    made.picture_material("Shown", &["//a.png"]);
    made.set_all("Image", "flag", To::Number(1 << 14));
    let folder = Folder::new();
    for (format, expected) in [(0, &["//a_L.png", "//a_R.png"][..]), (1, &[])] {
        let image = made.item("Image", "IMTwo");
        made.set(image, "flag", To::Number(1 << 14));
        made.set(image, "views_format", To::Number(format));
        let views = ["//a_L.png", "//a_R.png"].map(|path| {
            let view = made.part("DATA", "ImageView", 1);
            made.set(view, "filepath", To::Text(path));
            view
        });
        made.list(image, "views", &views);
        let facts = folder.open(&made.file()).unwrap().facts().unwrap();
        assert_eq!(facts.images.last().unwrap().views, expected);
    }
}

/// Blenders from before 2.83 didn't say which struct a value on a node is.
#[test]
fn an_older_materials_values_are_read() {
    let mut made = Made::new();
    let material = made.item("Material", "MAOld");
    made.set(material, "use_nodes", To::Number(1));
    let tree = made.part("DATA", "bNodeTree", 1);
    made.set(material, "nodetree", To::Part(tree));
    let node = made.part("DATA", "bNode", 1);
    made.set(node, "idname", To::Text("ShaderNodeBsdfPrincipled"));
    made.list(tree, "nodes", &[node]);
    let color = [1f32, 0.5, 0.25, 1.0].map(f32::to_le_bytes).concat();
    let half = [&0.5f32.to_le_bytes()[..], &[0; 12]].concat();
    let sockets = [("Base Color", color), ("Metallic", half)].map(|(name, value)| {
        let socket = made.part("DATA", "bNodeSocket", 1);
        made.set(socket, "name", To::Text(name));
        let value = made.bytes(&value);
        made.set(socket, "default_value", To::Part(value));
        socket
    });
    made.list(node, "inputs", &sockets);
    let facts = Folder::new().open(&made.file()).unwrap().facts().unwrap();
    let material = &facts.materials[0];
    assert_eq!(material.base_color, Some(vec![1.0, 0.5, 0.25, 1.0]));
    assert_eq!((material.metallic, material.roughness), (Some(0.5), None));
}

#[test]
fn what_a_material_uses_is_read_from_its_nodes() {
    let mut made = Made::new();
    made.picture_material("Shown", &["//a.png", "//b.png"]);
    let folder = Folder::new();
    let facts = folder.open(&made.file()).unwrap().facts().unwrap();
    assert_eq!(facts.scenes, 1);
    assert_eq!(facts.active_scene.unwrap().name, b"Scene");
    let material = &facts.materials[0];
    assert_eq!(material.nodes, ["ShaderNodeTexImage"; 2]);
    let images: Vec<&[u8]> = material.tree.images.iter().map(|i| &i.name[..]).collect();
    assert_eq!(images, [b"//a.png", b"//b.png"]);
    assert!(!material.tree.is_procedural);
    assert_eq!(facts.images[1].filepath, "//b.png");
    assert!(facts.images[1].has_file && !facts.images[1].is_packed);
}
