//! Files made by hand ([`super::made`]) and the ones in `fixtures/blender`, whole, damaged and made
//! to do harm. None is given to a Blender here.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::PathBuf;

use super::made::{Made, To};
use super::*;
use dna::Kind;

const NEWEST: (u32, u32) = (5, 2);

fn always() -> bool {
    true
}

struct Folder(tempfile::TempDir);

impl Folder {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    /// Reads a file with this in it.
    fn open(&self, file: &[u8]) -> Result<Blend<'static>> {
        std::fs::write(self.path("file"), file).unwrap();
        let _ = std::fs::remove_file(self.path("plain"));
        Blend::open(&self.path("file"), &self.path("plain"), NEWEST, &always)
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
fn texts_and_pointers(blend: &Blend<'_>) -> (Texts, Pointers) {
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
    let doubt = |name: &[u8]| {
        let found = facts.objects.iter().find(|object| object.item.name == name);
        found.unwrap().doubt
    };
    assert_eq!(doubt(b"Fluid"), None, "a modifier doesn't move it");
    assert!(doubt(b"Cached").unwrap().contains("isn't read"));
    assert!(doubt(b"Driven").unwrap().contains("script"));
}

#[test]
fn what_only_places_an_object_stays() {
    let mut made = Made::new();
    let target = made.item("Object", "OBTarget");
    let follower = made.item("Object", "OBFollower");
    locate(&mut made, follower, target);
    let driven = made.item("Object", "OBDriven");
    drive(&mut made, driven, "sin(frame / 10.5) + 2");
    let folder = Folder::new();
    let clean = folder.clean(&made.file()).unwrap();
    assert!(contains(&clean, "sin(frame / 10.5) + 2"));
    let copy = folder.open(&clean).unwrap();
    let (_, pointers) = texts_and_pointers(&copy);
    assert!(pointers.contains(&("bLocateLikeConstraint.tar".into(), target)));

    let facts = copy.facts().unwrap();
    assert!(facts.objects.iter().all(|object| object.doubt.is_none()));
    let found = facts.objects.iter().find(|o| o.item.name == b"Follower");
    let on = &found.unwrap().follows;
    assert!(on.iter().any(|on| on.name == b"Target"), "{on:?}");
    assert!(!facts.has_scripts);
}

/// Blender looks some numbers up without a check, so what isn't needed doesn't get in.
#[test]
fn only_what_measuring_needs_is_in_a_copy() {
    let folder = Folder::new();
    for mut file in fixtures() {
        let blend = folder.open(&file).unwrap();
        let blocks = |blend: &Blend<'_>, of: &str| -> Vec<std::ops::Range<usize>> {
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
                    assert_eq!(view.int(field), Some(0), "{field}");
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
    let (curve, _) = drive(&mut made, object, "frame\0PLANTED");
    // Blender 3.6 and older write some bytes more than there are, whatever they are.
    let path = made.bytes(b"location\0PLANTED");
    made.set(curve, "rna_path", To::Part(path));
    let clean = Folder::new().clean(&made.file()).unwrap();
    assert!(!contains(&clean, "PLANTED"));
    for kept in ["OBObject\0", "Bone\0", "frame\0", "location\0"] {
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
        made.set(variable, "type", To::Number(kind));
        made.set(variable, "num_targets", To::Number(1));
        let path = made.bytes(&[path.as_bytes(), b"\0"].concat());
        made.set(variable, "targets.id", To::Part(on));
        made.set(variable, "targets.rna_path", To::Part(path));
        made.list(driver, "variables", &[variable]);
        let facts = folder.open(&made.file()).unwrap().facts().unwrap();
        let driven = facts.objects.iter().find(|o| o.item.name == b"Driven");
        driven.unwrap().doubt.is_some()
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
        let facts = folder.open(&made.file()).unwrap().facts().unwrap();
        let carried = facts.objects.iter().find(|o| o.item.name == b"Carried");
        carried.unwrap().doubt.is_some()
    };
    assert_eq!(
        [(1, 0), (1, 2048)].map(|(n, flag)| on_a_bone(n, flag)),
        [false; 2]
    );
    assert_eq!(
        [(4, 0), (1, 1024)].map(|(n, flag)| on_a_bone(n, flag)),
        [true; 2]
    );
}

#[test]
fn a_formula_is_told_apart_from_python() {
    for formula in [
        "",
        "var",
        "2 * a_1 + .5",
        "min(a, 3.) if b >= 2 else -c",
        "sin(frame)/1.5e3",
    ] {
        assert!(clean::is_formula(formula.as_bytes()), "{formula}");
    }
    for script in [
        "open('x', 'w')",
        "bpy.data",
        "a.b",
        "__import__(a)",
        "x[0]",
        "(lambda: 1)()",
        "a;b",
        "f\"{a}\"",
        "a:=1",
        "1.__class__",
        "é",
    ] {
        assert!(!clean::is_formula(script.as_bytes()), "{script}");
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
    let cases: [(&str, Change<'_>); 23] = [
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
            let (curve, _) = drive(made, object, "1");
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
            let (curve, _) = drive(made, object, "1");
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
    for (start, advice) in [(b"BLENDER-V249", "big-endian"), (b"BLENDER_v249", "32-bit")] {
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

#[test]
fn reading_stops_when_time_is_up() {
    let folder = Folder::new();
    std::fs::write(folder.path("file"), Made::new().file()).unwrap();
    let never = || false;
    let found = Blend::open(&folder.path("file"), &folder.path("plain"), NEWEST, &never);
    assert!(matches!(found.err(), Some(BlendError::TimeIsUp)));
}
