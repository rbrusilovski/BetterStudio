//! `mesh.inspect`: what is in a `.blend` file, and what is wrong with its meshes (roadmap 2A, spec
//! §19.1).
//!
//! Blender measures the meshes and works out where everything is, with the script in
//! `toolkit/src/blender/mesh_inspect.py`, in a clean copy of the file ([`super::blend_files`]). The
//! rest, such as materials and pictures, is read from the file itself, without Blender.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use betterstudio_protocol::text::one_line;
use betterstudio_protocol::{DurationClass, ErrorCode, OperationError};
use betterstudio_toolkit::blend::{ImageFacts, MaterialFacts};
use betterstudio_toolkit::blender::{self, MESH_INSPECT};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::answer::MOST_SAVED;
use super::blend_files::{Handed, Key, absolute};
use super::blender::{BLENDER, Blenders, Found};
use super::reuse::{self, Kept, Seen, Source};
use super::{Tool, ToolInfo, ToolRun, bad_value, ended_early, failure};
use crate::paths::display_path;

/// The tool. Its default uses the Blender the person at this computer decided on.
#[derive(Debug, Default)]
pub struct MeshInspect {
    blenders: Blenders,
    kept: Kept<Answer>,
}

#[cfg(feature = "test-support")]
impl MeshInspect {
    /// Test-only: the tool on a computer whose person's choice is in the file `choice`, and which
    /// has the Blenders `installed` gives.
    pub fn on(choice: std::path::PathBuf, installed: fn() -> Vec<std::path::PathBuf>) -> Self {
        Self {
            blenders: Blenders {
                choice: Some(choice),
                installed,
            },
            kept: Kept::default(),
        }
    }
}

/// An answer as it is kept: with what the run warned about.
type Answer = (MeshReport, Vec<String>);

/// What to inspect.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MeshInput {
    /// The .blend file, relative to the project folder.
    pub file: String,
    /// Which scene to inspect, by name. Default: the one the file opens with.
    #[serde(default)]
    pub scene: Option<String>,
    /// Only these objects, by name. Default: every object in the scene.
    #[serde(default)]
    pub objects: Option<Vec<String>>,
    /// Also give the UV coordinates of every face corner. That makes a long answer: name a few
    /// objects with it.
    #[serde(default)]
    pub uv_coordinates: bool,
}

/// What is in one scene of a .blend file. Positions and sizes are in Blender units (`units` says how
/// long one is), with X, Y and Z in Blender's axes: right-handed, Z up. Meshes are described as they
/// are stored, before modifiers, on the frame the file was saved at.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct MeshReport {
    /// The file this is about.
    pub file: InspectedFile,
    /// The Blender that read it: version and build.
    pub blender: String,
    /// The scene's name.
    pub scene: String,
    /// The unit of every length, and the axes.
    pub units: Units,
    /// What is wrong, by object. Empty if none of these faults was found.
    pub faults: Vec<Fault>,
    /// The objects, sorted by name.
    pub objects: Vec<ObjectReport>,
    /// The materials those objects use, sorted by name.
    pub materials: Vec<Material>,
    /// The images those materials use, sorted by name.
    pub images: Vec<Image>,
    /// The other .blend files it links to, as paths stored in the file. `//` is its own folder.
    pub libraries: Vec<String>,
}

/// The file an answer is about, exactly.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct InspectedFile {
    /// Relative to the project folder that holds it, with `/` separators.
    pub path: String,
    /// Its size.
    pub bytes: u64,
    /// The SHA-256 of its bytes.
    pub sha256: String,
}

/// The unit of every length, and the axes.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Units {
    /// How many metres one Blender unit is. Null if the file has no finite number there.
    pub scale_length: Option<f64>,
    /// The scene's unit system: `METRIC`, `IMPERIAL` or `NONE`. It only changes how Blender shows
    /// lengths.
    pub system: String,
    /// The unit Blender shows lengths in, such as `METERS`.
    pub length_unit: String,
    /// The axis that points up: always `Z`.
    pub up: &'static str,
    /// The way the axes turn: always `right`.
    pub handedness: &'static str,
}

/// The smallest and largest coordinates, as X, Y, Z (or U, V).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Bounds {
    pub min: Vec<f64>,
    pub max: Vec<f64>,
}

/// One object. A transform is null if it isn't made of finite numbers.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ObjectReport {
    #[serde(flatten)]
    object: Object,
    /// Only for an object of type `MESH`.
    #[serde(flatten)]
    mesh: Option<Mesh>,
    /// Why some of it couldn't be inspected. Left out when all of it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    not_inspected: Option<String>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
struct Object {
    name: String,
    /// Blender's type, such as `MESH`, `EMPTY` or `ARMATURE`.
    #[serde(rename = "type")]
    kind: String,
    /// The .blend file it is linked from, as stored in the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    library: Option<String>,
    #[serde(flatten)]
    transform: Transform,
}

/// Where an object is.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct Transform {
    parent: Option<String>,
    /// Relative to its parent.
    location: Option<Vec<f64>>,
    /// In degrees. It counts when `rotation_mode` names an order of axes, such as `XYZ`.
    rotation_euler_deg: Option<Vec<f64>>,
    rotation_mode: String,
    scale: Option<Vec<f64>>,
    /// 4 rows of 4.
    matrix_parent_inverse: Option<Vec<Vec<f64>>>,
    /// Where it is in the scene: 4 rows of 4, which multiply a column (x, y, z, 1).
    matrix_world: Option<Vec<Vec<f64>>>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
struct Mesh {
    #[serde(flatten)]
    facts: MeshFacts,
    /// The material in each slot, or null for an empty one.
    material_slots: Vec<Option<String>>,
    /// How many faces use each material. Faces without one aren't counted.
    faces_per_material: BTreeMap<String, u64>,
    /// The types of its modifiers, such as `MIRROR`. They aren't applied in anything given here.
    modifiers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct MeshFacts {
    /// The mesh's own name. Objects can share one.
    mesh: String,
    /// In the object's own axes. Null for a mesh with no vertices.
    bounds_local: Option<Bounds>,
    /// In the scene's axes: the box around its vertices, not around its local box.
    bounds_world: Option<Bounds>,
    vertices: u64,
    faces: u64,
    /// How many triangles the faces make.
    triangles: u64,
    /// Whether it is mirrored in the scene, by its own negative scale or a parent's.
    mirrored: bool,
    uv_layers: Vec<UvLayer>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct UvLayer {
    name: String,
    /// Null for a mesh with no faces.
    bounds: Option<Bounds>,
    /// The (U, V) of every face corner, face by face, if `uv_coordinates` was asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    uv: Option<Vec<Option<Vec<f64>>>>,
}

/// A material. A value is null when something is linked to it, when it isn't a finite number, or when
/// the material has no Principled BSDF.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Material {
    name: String,
    /// The types of its nodes, sorted.
    nodes: Vec<String>,
    /// Whether it uses a texture Blender calculates, which has to be baked to leave Blender.
    procedural: bool,
    /// Red, green, blue and alpha, linear, 0 to 1.
    base_color: Option<Vec<f64>>,
    metallic: Option<f64>,
    roughness: Option<f64>,
    /// The names of the images it uses, in node groups too.
    images: Vec<String>,
}

/// An image.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Image {
    name: String,
    /// Its path as stored in the file. `//` is the folder of the .blend file.
    filepath: String,
    status: ImageStatus,
}

/// Where an image's picture is. Only whether the file is there was checked, not whether it opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImageStatus {
    /// In its file, inside the project.
    Found,
    /// Nowhere: its file isn't there.
    Missing,
    /// Inside the .blend file.
    Packed,
    /// Made by Blender itself, so it has no file.
    Generated,
    /// Its path leads outside the project or the session's scope, so nobody looked.
    OutsideProject,
    /// Its file is there but too big or not readable. Or it is one of a row of pictures, and the one
    /// its path names isn't there, which Blender may never show.
    NotChecked,
}

/// Something wrong with an object.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Fault {
    /// The object's name.
    object: String,
    /// The .blend file the object is linked from, as stored in the file. One in the file itself can
    /// have the same name.
    #[serde(skip_serializing_if = "Option::is_none")]
    library: Option<String>,
    #[serde(flatten)]
    what: Wrong,
}

/// What is wrong. A number in `faces` or `edges` is Blender's own index, from 0, and only the first
/// 10 are given.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Wrong {
    /// Faces with no area.
    ZeroAreaFaces {
        /// How many there are.
        count: u64,
        faces: Vec<u64>,
    },
    /// Edges that belong to more than two faces.
    EdgesWithManyFaces {
        /// How many there are.
        count: u64,
        edges: Vec<CrowdedEdge>,
    },
    /// A mesh with faces but no UV map.
    MissingUvs,
    /// A material of the object uses an image whose file isn't there.
    MissingImage {
        material: String,
        image: String,
        /// As stored in the .blend file.
        filepath: String,
    },
    /// The object has a negative scale, so it is mirrored. What it holds as a parent is mirrored too,
    /// but isn't listed: see `mirrored`.
    NegativeScale { scale: Option<Vec<f64>> },
}

/// An edge that belongs to more than two faces.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CrowdedEdge {
    edge: u64,
    /// The two vertices it runs between.
    vertices: Vec<u64>,
    /// How many faces it belongs to.
    faces: u64,
}

/// What the script gives: one of the two.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Said {
    Found(Box<Scene>),
    Refused(Refused),
}

#[derive(Debug, Deserialize)]
struct Refused {
    reason: String,
    #[serde(default)]
    said: String,
    #[serde(default)]
    name: String,
    /// The number of the copy it is about.
    #[serde(default)]
    copy: usize,
}

#[derive(Debug, Deserialize)]
struct Scene {
    scene: String,
    other_scenes: Vec<String>,
    /// Objects of the file itself that no scene shows.
    in_no_scene: Vec<String>,
    units: SceneUnits,
    objects: Vec<Described>,
    /// Blender's names for the types, by the numbers files have for them.
    object_types: HashMap<i64, String>,
    modifier_types: HashMap<i64, String>,
}

#[derive(Debug, Deserialize)]
struct SceneUnits {
    system: String,
    scale_length: Option<f64>,
    length_unit: String,
}

#[derive(Debug, Deserialize)]
struct Described {
    item: Item,
    #[serde(rename = "type")]
    kind: String,
    transform: Transform,
    mesh: Option<DescribedMesh>,
    faults: Vec<Wrong>,
    not_inspected: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DescribedMesh {
    facts: MeshFacts,
    slots: Vec<Option<Item>>,
    /// How many faces use the material in each slot.
    faces_of_slots: Vec<u64>,
}

/// Which thing in which copy: its number, and the thing's name in hexadecimal, because a name can be
/// any bytes.
#[derive(Debug, Deserialize)]
struct Item(usize, String);

impl Item {
    fn key(&self) -> Key {
        let digits = self.1.as_bytes().as_chunks::<2>().0.iter();
        let byte = |two: &[u8; 2]| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok();
        (self.0, digits.filter_map(byte).collect())
    }
}

impl Tool for MeshInspect {
    type Input = MeshInput;
    type Output = MeshReport;

    fn info(&self) -> ToolInfo {
        ToolInfo {
            name: "mesh.inspect",
            version: 1,
            description: "Describes the meshes in a .blend file (size, position, faces, materials, \
                          UVs) and names what is wrong with them.",
            duration: DurationClass::Seconds,
            cost: "Starts Blender without a window for a few seconds. Free.",
            needs: &[BLENDER],
            changes: &[],
            time_seconds: 120,
            file_bytes: Some(200 * 1024 * 1024),
        }
    }

    fn check(&self, input: &MeshInput) -> Result<(), OperationError> {
        if input.objects.as_ref().is_some_and(Vec::is_empty) {
            return Err(bad_value(
                "objects",
                "is empty: name an object, or leave it out for all of them",
            ));
        }
        Ok(())
    }

    fn files<'i>(&self, input: &'i MeshInput) -> Vec<(&'static str, &'i str)> {
        vec![("file", &input.file)]
    }

    fn run(&self, run: &ToolRun<'_>, input: MeshInput) -> Result<MeshReport, OperationError> {
        let blender = self.blenders.find(run)?;
        // The same input can lead to another file: through a link that was changed, for one.
        let depends_on = [
            display_path(run.files()[0].path.path()),
            display_path(&blender.program),
            blender.version.name.clone(),
        ];
        let key = reuse::key(run, &input, &depends_on.each_ref().map(String::as_str))?;
        let (report, warnings) = match self.kept.get(run, &key)? {
            Some(kept) => kept,
            None => {
                let (kept, sources) = inspect(run, &input, &blender)?;
                self.kept.keep(key, sources, &kept);
                kept
            }
        };
        for warning in &warnings {
            run.warn(warning);
        }
        Ok(report)
    }
}

/// Inspects the file, and gives the answer with the files it came from.
fn inspect(
    run: &ToolRun<'_>,
    input: &MeshInput,
    blender: &Found,
) -> Result<(Answer, Vec<Source>), OperationError> {
    let file = &run.files()[0].path;
    let no_folder = |err| {
        broke(
            "no_private_copy",
            &format!("its private folder couldn't be made: {err}"),
        )
    };
    let script = blender::script(MESH_INSPECT).map_err(no_folder)?;
    let folder = script.folder();
    let path = run.ctx().project_session()?.project().roots().spelled(file);
    let handed = Handed::over(run, folder, &path, blender)?;
    let request = json!({
        "file": Handed::copy(folder),
        "scene": which_scene(input, &handed)?,
        "objects": input.objects,
        "uv_coordinates": input.uv_coordinates,
    });
    script.ask(&request).map_err(no_folder)?;
    let ran = run.program(script.command(&blender.program));
    let said = script.result(MOST_SAVED as u64);
    let ran = match ran {
        Err(err) if ended_early(&err) => return Err(err),
        ran => ran.map_err(|err| crashed(err, blender)),
    };
    // What was copied has to be what is there still, or the answer is about something that is gone.
    let mut sources = handed.sources(run)?;
    ran?;
    let scene = match said {
        Ok(Said::Found(scene)) => *scene,
        Ok(Said::Refused(refused)) => return Err(refused.error(folder, &handed, blender)),
        Err(err) if err.kind() == std::io::ErrorKind::FileTooLarge => {
            return Err(too_much(input));
        }
        Err(err) => {
            return Err(broke(
                "no_result",
                &format!("Blender ended without a usable result: {err}"),
            ));
        }
    };

    let Seen::File { bytes, sha256 } = sources[0].seen.clone() else {
        return Err(super::blend_files::changed("the file"));
    };
    let mut warnings = warnings(input, &handed, &scene);
    let mut parts = Parts::default();
    let doubts = handed.doubts();
    let mut faults = Vec::new();
    let mut objects = Vec::new();
    for described in &scene.objects {
        let key = described.item.key();
        let name = text(&key.1);
        let library = match key.0 {
            0 => None,
            copy => handed.files.get(copy).map(|file| file.filepath.clone()),
        };
        let facts = handed.object(&key);
        let slots = described.mesh.iter().flat_map(|mesh| &mesh.slots).flatten();
        let mut materials: Vec<Key> = slots.map(Item::key).collect();
        materials.sort();
        materials.dedup();
        let mut wrong = described.faults.clone();
        for material in materials {
            wrong.extend(parts.add(run, &handed, material, &mut sources)?);
        }
        faults.extend(wrong.into_iter().map(|what| Fault {
            object: name.clone(),
            library: library.clone(),
            what,
        }));
        // Blender has no data for the objects whose data isn't in the copy, and calls them empty.
        let kind = facts.and_then(|facts| scene.object_types.get(&facts.kind));
        let mut not_inspected: Vec<String> = described.not_inspected.iter().cloned().collect();
        if let Some(why) = doubts.get(&key) {
            not_inspected.push(format!("Its place may be another one in Blender: {why}."));
        }
        let modifiers = facts.map_or(&[][..], |facts| &facts.modifiers);
        let named = |kind: &i64| {
            let known = scene.modifier_types.get(kind).cloned();
            known.unwrap_or_else(|| format!("UNKNOWN_{kind}"))
        };
        objects.push(ObjectReport {
            object: Object {
                name,
                kind: kind.unwrap_or(&described.kind).clone(),
                library,
                transform: described.transform.clone(),
            },
            mesh: described.mesh.as_ref().map(|mesh| Mesh {
                facts: mesh.facts.clone(),
                material_slots: mesh.names(),
                faces_per_material: mesh.faces_per_material(),
                modifiers: modifiers.iter().map(named).collect(),
            }),
            not_inspected: (!not_inspected.is_empty()).then(|| not_inspected.join(" ")),
        });
    }
    let Parts {
        mut materials,
        mut images,
        ..
    } = parts;
    materials.sort_by(|a, b| a.name.cmp(&b.name));
    images.sort_by(|a, b| a.name.cmp(&b.name));
    count(&mut warnings, &objects, &images);
    let report = MeshReport {
        file: InspectedFile {
            path: file.relative_string(),
            bytes,
            sha256,
        },
        blender: blender.version.name.clone(),
        scene: scene.scene,
        units: Units {
            scale_length: scene.units.scale_length,
            system: scene.units.system,
            length_unit: scene.units.length_unit,
            up: "Z",
            handedness: "right",
        },
        faults,
        objects,
        materials,
        images,
        libraries: handed.libraries(),
    };
    // Indented, as it would be saved, which can be several times as long.
    let mut size = Size(0);
    if serde_json::to_writer_pretty(&mut size, &report).is_ok() && size.0 > MOST_SAVED {
        return Err(too_much(input));
    }
    Ok(((report, warnings), sources))
}

/// The scene to inspect, or `None` for the first one, if the file doesn't say which it opens with.
fn which_scene(input: &MeshInput, handed: &Handed) -> Result<Option<String>, OperationError> {
    let facts = handed.facts();
    if facts.scenes == 0 {
        return Err(bad_file(
            "no_scene",
            "has no scene of its own, so nothing in it has a place. It is probably meant to be linked \
             from another file: inspect that one",
        ));
    }
    if input.scene.is_some() {
        return Ok(input.scene.clone());
    }
    let Some(active) = &facts.active_scene else {
        return Ok(None);
    };
    match handed.linked_from(0, active) {
        Some(library) => Err(linked_scene(&text(&active.name), library)),
        None => Ok(Some(text(&active.name))),
    }
}

fn linked_scene(name: &str, library: &str) -> OperationError {
    bad_value(
        "scene",
        &format!(
            "can't be {:?}, which is linked from {:?}: inspect that file, or name a scene of this one",
            short(name),
            one_line(library),
        ),
    )
}

/// What the answer leaves out, and what may surprise its reader.
fn warnings(input: &MeshInput, handed: &Handed, scene: &Scene) -> Vec<String> {
    let mut warnings = Vec::new();
    let missing: Vec<&str> = handed.missing().collect();
    // Each has a warning of its own, as far as there is room.
    for library in missing.iter().take(8) {
        warnings.push(format!(
            "The file links to {:?}, which isn't there, so what comes from it is missing here",
            short(library)
        ));
    }
    if missing.len() > 8 {
        warnings.push(format!(
            "{} more linked files aren't there",
            missing.len() - 8
        ));
    }
    if handed.has_scripts() {
        warnings.push(
            "The file has scripts. They were not run, so anything a script places may be somewhere \
             else here"
                .into(),
        );
    }
    if let Some((major, minor)) = handed.newer_than_known() {
        warnings.push(format!(
            "The file was saved by Blender {major}.{minor}, which is newer than this version of \
             BetterStudio knows. If it has new ways to place an object, they are missed here"
        ));
    }
    if !scene.other_scenes.is_empty() && input.scene.is_none() {
        let names = list(&scene.other_scenes);
        warnings.push(format!(
            "The file has other scenes, which weren't inspected: {names}"
        ));
    }
    if !scene.in_no_scene.is_empty() {
        let names = list(&scene.in_no_scene);
        warnings.push(format!(
            "The file has objects that are in no scene, which weren't inspected: {names}"
        ));
    }
    let keys = scene.objects.iter().map(|object| object.item.key());
    let overrides = keys.filter(|key| handed.object(key).is_some_and(|facts| facts.is_override));
    match overrides.count() {
        0 => {}
        n => warnings.push(format!(
            "{n} object(s) are changed copies of linked ones (library overrides). They are described \
             as this file last saved them, even if the linked file has changed since"
        )),
    }
    warnings
}

/// Warns of what the objects and images themselves say, so that nobody has to look for it.
fn count(warnings: &mut Vec<String>, objects: &[ObjectReport], images: &[Image]) {
    let partly = objects.iter().filter(|o| o.not_inspected.is_some());
    match partly.count() {
        0 => {}
        n => warnings.push(format!(
            "{n} object(s) couldn't be inspected fully: `not_inspected` says why"
        )),
    }
    let outside = images
        .iter()
        .filter(|image| image.status == ImageStatus::OutsideProject);
    match outside.count() {
        0 => {}
        n => warnings.push(format!(
            "{n} image(s) lead outside the project, so nobody looked whether they are there"
        )),
    }
}

/// The first few names, and how many more there are.
fn list(names: &[String]) -> String {
    let first: Vec<String> = names
        .iter()
        .take(5)
        .map(|n| format!("{:?}", short(n)))
        .collect();
    let first = first.join(", ");
    match names.len().saturating_sub(5) {
        0 => first,
        more => format!("{first} and {more} more"),
    }
}

/// A name from a file, short enough for a message.
fn short(name: &str) -> String {
    one_line(name).chars().take(100).collect()
}

fn text(name: &[u8]) -> String {
    String::from_utf8_lossy(name).into_owned()
}

/// The materials and images that the objects use, each once.
#[derive(Default)]
struct Parts {
    materials: Vec<Material>,
    images: Vec<Image>,
    known_materials: HashMap<Key, Vec<Wrong>>,
    known_images: HashMap<Key, usize>,
}

impl Parts {
    /// Describes a material and its images, and gives those that are missing.
    fn add(
        &mut self,
        run: &ToolRun<'_>,
        handed: &Handed,
        material: Key,
        sources: &mut Vec<Source>,
    ) -> Result<Vec<Wrong>, OperationError> {
        if let Some(known) = self.known_materials.get(&material) {
            return Ok(known.clone());
        }
        let Some(facts) = handed.material(&material) else {
            return Ok(Vec::new());
        };
        let name = text(&material.1);
        let (used, procedural) = handed.used_by(&material);
        let mut missing = Vec::new();
        let mut images = Vec::new();
        for (key, image, folder) in used {
            let at = match self.known_images.get(&key) {
                Some(&at) => at,
                None => {
                    self.images.push(Image {
                        name: text(&key.1),
                        filepath: image.filepath.replace('\\', "/"),
                        status: status(run, image, folder, sources)?,
                    });
                    self.known_images.insert(key, self.images.len() - 1);
                    self.images.len() - 1
                }
            };
            let image = &self.images[at];
            if image.status == ImageStatus::Missing {
                missing.push(Wrong::MissingImage {
                    material: name.clone(),
                    image: image.name.clone(),
                    filepath: image.filepath.clone(),
                });
            }
            images.push(image.name.clone());
        }
        images.sort();
        self.materials
            .push(Material::of(facts, name, images, procedural));
        self.known_materials.insert(material, missing.clone());
        Ok(missing)
    }
}

impl Material {
    fn of(facts: &MaterialFacts, name: String, images: Vec<String>, procedural: bool) -> Self {
        Self {
            name,
            nodes: facts.nodes.clone(),
            procedural,
            base_color: facts
                .base_color
                .as_ref()
                .map(|color| color.iter().copied().map(decimal).collect()),
            metallic: facts.metallic.map(decimal),
            roughness: facts.roughness.map(decimal),
            images,
        }
    }
}

/// The shortest number that is the same 32-bit one, which is all Blender keeps.
fn decimal(number: f32) -> f64 {
    number.to_string().parse::<f64>().unwrap_or(0.0) + 0.0
}

impl DescribedMesh {
    fn names(&self) -> Vec<Option<String>> {
        let names = self.slots.iter().map(Option::as_ref);
        names
            .map(|slot| slot.map(|item| text(&item.key().1)))
            .collect()
    }

    fn faces_per_material(&self) -> BTreeMap<String, u64> {
        let mut found = BTreeMap::new();
        for (name, faces) in self.names().into_iter().zip(&self.faces_of_slots) {
            if let Some(name) = name
                && *faces > 0
            {
                *found.entry(name).or_default() += faces;
            }
        }
        found
    }
}

/// Counts what is written to it.
struct Size(usize);

impl std::io::Write for Size {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn too_much(input: &MeshInput) -> OperationError {
    let field = if input.uv_coordinates {
        "uv_coordinates"
    } else {
        "objects"
    };
    let problem =
        "asks for an answer over 64 MB: name fewer `objects`, or leave the UV coordinates out";
    bad_value(field, problem)
}

/// Where the picture of an image is. `folder` is that of the file the image is in.
fn status(
    run: &ToolRun<'_>,
    image: &ImageFacts,
    folder: &Path,
    sources: &mut Vec<Source>,
) -> Result<ImageStatus, OperationError> {
    if image.is_packed {
        return Ok(ImageStatus::Packed);
    }
    if !image.has_file {
        return Ok(ImageStatus::Generated);
    }
    let mut seen = Vec::new();
    for path in picture_paths(image) {
        seen.push(look_once(run, absolute(&path, folder), sources)?);
    }
    for path in &image.views {
        // It is a whole path from when the picture was last loaded, which may have moved since.
        let stored = path.replace('\\', "/");
        let name = stored.rsplit('/').next().unwrap_or(&stored);
        let beside = absolute(&image.filepath, folder);
        let beside = Path::new(&beside).with_file_name(name);
        let mut found = look_once(run, beside.to_string_lossy().into_owned(), sources)?;
        if !matches!(found, Seen::File { .. }) {
            found = look_once(run, absolute(path, folder), sources)?;
        }
        seen.push(found);
    }
    let any = |wanted: fn(&Seen) -> bool| seen.iter().any(wanted);
    let is_missing = seen.is_empty() || any(|seen| *seen == Seen::Missing);
    Ok(if is_missing && image.is_sequence {
        // Blender shows another one of the row, and which are there isn't looked at.
        ImageStatus::NotChecked
    } else if is_missing {
        ImageStatus::Missing
    } else if any(|seen| *seen == Seen::Outside) {
        ImageStatus::OutsideProject
    } else if any(|seen| !matches!(seen, Seen::File { .. })) {
        ImageStatus::NotChecked
    } else {
        ImageStatus::Found
    })
}

/// The files of an image: one, or one for each of its tiles.
fn picture_paths(image: &ImageFacts) -> Vec<String> {
    let path = &image.filepath;
    match &image.tiles {
        _ if path.is_empty() || !image.views.is_empty() => Vec::new(),
        None => vec![path.clone()],
        Some(tiles) => tiles
            .iter()
            .map(|number| {
                let from_first = number.saturating_sub(1001);
                let (u, v) = (from_first.rem_euclid(10) + 1, from_first.div_euclid(10) + 1);
                path.replace("<UDIM>", &number.to_string())
                    .replace("<UVTILE>", &format!("u{u}_v{v}"))
            })
            .collect(),
    }
}

fn look_once(
    run: &ToolRun<'_>,
    path: String,
    sources: &mut Vec<Source>,
) -> Result<Seen, OperationError> {
    if let Some(known) = sources.iter().find(|source| source.path == path) {
        return Ok(known.seen.clone());
    }
    let seen = reuse::look(run, &path)?;
    sources.push(Source {
        path,
        seen: seen.clone(),
    });
    Ok(seen)
}

impl Refused {
    fn error(&self, folder: &Path, handed: &Handed, blender: &Found) -> OperationError {
        let version = &blender.version.name;
        match self.reason.as_str() {
            "cant_open" => {
                // Blender quotes the whole path of the copy, which means nothing to anyone.
                let folder = folder.to_string_lossy();
                let said = one_line(self.said.trim()).replace(&*folder, "its copy");
                let said: String = said.chars().take(300).collect();
                bad_file(
                    "cant_open",
                    &format!("can't be opened. Blender {version} says: {said}"),
                )
            }
            "no_such_scene" => bad_value("scene", "names a scene that isn't in the file"),
            "linked_scene" => {
                let library = handed
                    .files
                    .get(self.copy)
                    .map_or("", |file| &file.filepath);
                linked_scene(&self.name, library)
            }
            "no_such_object" => bad_value(
                "objects",
                &format!("names {:?}, which isn't in the scene", short(&self.name)),
            ),
            other => broke("no_result", &format!("the script said {other:?}")),
        }
    }
}

/// Tells a Blender that broke down from one whose script failed: that one gives exit code 1.
fn crashed(err: OperationError, blender: &Found) -> OperationError {
    let details = err.details.as_ref();
    let failed = details.is_some_and(|details| details["reason"] == json!("program_failed"));
    if !failed || details.is_some_and(|details| details["exit_code"] == json!(1)) {
        return err;
    }
    let mut details = details.cloned().unwrap_or_default();
    details["reason"] = json!("blender_crashed");
    failure(
        ErrorCode::Internal,
        format!(
            "Blender {} crashed while it read `file`. Running it again won't help. Something in the \
             file is likely damaged, or this Blender has a mistake that the file sets off: ask the \
             person to open it in Blender and save it again",
            blender.version.name
        ),
        details,
    )
}

fn bad_file(reason: &str, what: &str) -> OperationError {
    failure(
        ErrorCode::InvalidRequest,
        format!("`file` {what}"),
        json!({ "field": "file", "reason": reason }),
    )
}

fn broke(reason: &str, what: &str) -> OperationError {
    failure(
        ErrorCode::Internal,
        format!("mesh.inspect broke: {what}"),
        json!({ "reason": reason }),
    )
}
