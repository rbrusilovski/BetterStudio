//! `mesh.inspect`: what is in a `.blend` file, and what is wrong with its meshes (roadmap 2A, spec
//! §19.1).
//!
//! Blender reads the file, with the script in `toolkit/src/blender/mesh_inspect.py`. Everything the
//! answer says about files on disk is worked out here, where a path is checked before it is touched.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use betterstudio_protocol::text::one_line;
use betterstudio_protocol::{DurationClass, ErrorCode, OperationError};
use betterstudio_toolkit::blender::{self, MESH_INSPECT};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::answer::MOST_SAVED;
use super::blender::{BLENDER, Blenders, Found};
use super::reuse::{self, Kept, Seen, Source};
use super::{Tool, ToolInfo, ToolRun, bad_value, failure};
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
    /// How many metres one Blender unit is.
    pub scale_length: f64,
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

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct Object {
    name: String,
    /// Blender's type, such as `MESH`, `EMPTY` or `ARMATURE`.
    #[serde(rename = "type")]
    kind: String,
    /// The .blend file it is linked from, as stored in the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    library: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct Mesh {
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
    /// The material in each slot, or null for an empty one.
    material_slots: Vec<Option<String>>,
    /// How many faces use each material. Faces without one aren't counted.
    faces_per_material: BTreeMap<String, u64>,
    uv_layers: Vec<UvLayer>,
    /// The types of its modifiers, such as `MIRROR`. They aren't applied in anything given here.
    modifiers: Vec<String>,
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

/// A material. A value is null when something is linked to it, or when the material has no Principled
/// BSDF.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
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
    #[serde(default)]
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
    /// Its file is there but too big or not readable.
    NotChecked,
}

/// Something wrong with an object. A number in `faces` or `edges` is Blender's own index, from 0, and
/// only the first 10 are given.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Fault {
    /// Faces with no area.
    ZeroAreaFaces {
        object: String,
        /// How many there are.
        count: u64,
        faces: Vec<u64>,
    },
    /// Edges that belong to more than two faces.
    EdgesWithManyFaces {
        object: String,
        /// How many there are.
        count: u64,
        edges: Vec<CrowdedEdge>,
    },
    /// A mesh with faces but no UV map.
    MissingUvs { object: String },
    /// A material of the object uses an image whose file isn't there.
    MissingImage {
        object: String,
        material: String,
        image: String,
        /// As stored in the .blend file.
        filepath: String,
    },
    /// The object has a negative scale, so it is mirrored. What it holds as a parent is mirrored too,
    /// but isn't listed: see `mirrored`.
    NegativeScale {
        object: String,
        scale: Option<Vec<f64>>,
    },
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
    version: String,
    #[serde(default)]
    said: String,
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct Scene {
    scene: String,
    units: SceneUnits,
    objects: Vec<Described>,
    materials: Vec<MaterialPlaces>,
    images: Vec<ImageFile>,
    libraries: Vec<Library>,
    reads_other_files: bool,
    warnings: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct SceneUnits {
    system: String,
    scale_length: f64,
    length_unit: String,
}

#[derive(Debug, Deserialize)]
struct Described {
    object: Object,
    mesh: Option<Mesh>,
    faults: Vec<Fault>,
    /// Indexes in [`Scene::materials`]. Names aren't enough: a linked one can have the same.
    material_places: Vec<usize>,
    not_inspected: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MaterialPlaces {
    #[serde(flatten)]
    material: Material,
    /// Indexes in [`Scene::images`].
    image_places: Vec<usize>,
}

#[derive(Debug, Deserialize)]
struct ImageFile {
    name: String,
    filepath: String,
    packed: bool,
    has_file: bool,
    /// Where its files should be: several for one with tiles.
    paths: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Library {
    filepath: String,
    path: String,
    /// Of what Blender read. `None` if the file wasn't there.
    sha256: Option<String>,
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
        let program = [display_path(&blender.program), blender.version.name.clone()];
        let key = reuse::key(run, &input, &program.each_ref().map(String::as_str))?;
        let (report, warnings) = match self.kept.get(run, &key)? {
            Some(kept) => kept,
            None => {
                let (kept, sources) = inspect(run, &input, &blender)?;
                if let Some(sources) = sources {
                    self.kept.keep(key, sources, &kept);
                }
                kept
            }
        };
        for warning in &warnings {
            run.warn(warning);
        }
        Ok(report)
    }
}

/// Inspects the file, and gives the answer with the files it came from, or without them if it may
/// not be given again.
fn inspect(
    run: &ToolRun<'_>,
    input: &MeshInput,
    blender: &Found,
) -> Result<(Answer, Option<Vec<Source>>), OperationError> {
    let file = &run.files()[0].path;
    let path = display_path(file.path());
    let before = Stamp::of(run, file.path())?;
    let Seen::File { bytes, sha256 } = before.seen.clone() else {
        return Err(changed("the file"));
    };

    let request = json!({
        "file": path,
        "scene": input.scene,
        "objects": input.objects,
        "uv_coordinates": input.uv_coordinates,
    });
    let script = blender::script(MESH_INSPECT, &request).map_err(|err| {
        broke(
            "no_temporary_folder",
            &format!("its private folder couldn't be made: {err}"),
        )
    })?;
    let ran = run.program(script.command(&blender.program));
    let said = script.result(MOST_SAVED as u64);
    // Blender read the file somewhere between these two looks. If they don't show the same, what it
    // read may be neither, whatever came of it.
    if !matches!(&ran, Err(err) if err.code == ErrorCode::Timeout)
        && Stamp::of(run, file.path())? != before
    {
        return Err(changed("the file"));
    }
    ran?;
    let scene = match said {
        Ok(Said::Found(scene)) => *scene,
        Ok(Said::Refused(refused)) => return Err(refused.error(&path, blender)),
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

    let mut sources = vec![Source {
        path,
        seen: before.seen,
    }];
    for library in &scene.libraries {
        sources.push(check_library(run, library)?);
    }
    let mut images = Vec::new();
    for image in &scene.images {
        let mut seen = Vec::new();
        if !image.packed && image.has_file {
            for path in &image.paths {
                seen.push(look_once(run, path, &mut sources)?);
            }
        }
        images.push(Image {
            name: image.name.clone(),
            filepath: image.filepath.clone(),
            status: image.status(&seen),
        });
    }

    let mut warnings = scene.warnings;
    let partly = scene.objects.iter().filter(|o| o.not_inspected.is_some());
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

    let mut faults = Vec::new();
    let mut objects = Vec::new();
    for object in scene.objects {
        faults.extend(object.faults);
        for place in object.material_places {
            let material = &scene.materials[place];
            for image in material.image_places.iter().map(|&place| &images[place]) {
                if image.status == ImageStatus::Missing {
                    faults.push(Fault::MissingImage {
                        object: object.object.name.clone(),
                        material: material.material.name.clone(),
                        image: image.name.clone(),
                        filepath: image.filepath.clone(),
                    });
                }
            }
        }
        objects.push(ObjectReport {
            object: object.object,
            mesh: object.mesh,
            not_inspected: object.not_inspected,
        });
    }
    let mut materials: Vec<Material> = scene
        .materials
        .into_iter()
        .map(|mut found| {
            let names = found.image_places.iter();
            found.material.images = names.map(|&place| images[place].name.clone()).collect();
            found.material.images.sort();
            found.material
        })
        .collect();
    materials.sort_by(|a, b| a.name.cmp(&b.name));
    images.sort_by(|a, b| a.name.cmp(&b.name));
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
        libraries: scene.libraries.into_iter().map(|l| l.filepath).collect(),
    };
    // Indented, as it would be saved, which can be several times as long.
    let mut size = Size(0);
    if serde_json::to_writer_pretty(&mut size, &report).is_ok() && size.0 > MOST_SAVED {
        return Err(too_much(input));
    }
    Ok((
        (report, warnings),
        (!scene.reads_other_files).then_some(sources),
    ))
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

/// What a file was at one moment. The time catches one that was changed and changed back.
#[derive(Debug, PartialEq, Eq)]
struct Stamp {
    seen: Seen,
    modified: Option<std::time::SystemTime>,
}

impl Stamp {
    fn of(run: &ToolRun<'_>, path: &Path) -> Result<Self, OperationError> {
        Ok(Self {
            modified: fs::metadata(path).and_then(|found| found.modified()).ok(),
            seen: reuse::read(run, path)?,
        })
    }
}

fn look_once(
    run: &ToolRun<'_>,
    path: &str,
    sources: &mut Vec<Source>,
) -> Result<Seen, OperationError> {
    if let Some(known) = sources.iter().find(|source| source.path == path) {
        return Ok(known.seen.clone());
    }
    let seen = reuse::look(run, path)?;
    sources.push(Source {
        path: path.to_string(),
        seen: seen.clone(),
    });
    Ok(seen)
}

/// Blender follows a file's links by itself, so what they lead to is checked afterwards, and nothing
/// from a file outside the project gets into an answer.
fn check_library(run: &ToolRun<'_>, library: &Library) -> Result<Source, OperationError> {
    let seen = reuse::look(run, &library.path)?;
    let refuse = |code, reason: &str, why: &str| {
        Err(failure(
            code,
            format!("`file` links to {:?}, {why}", one_line(&library.filepath)),
            json!({ "field": "file", "reason": reason }),
        ))
    };
    match &seen {
        Seen::Outside => {
            return refuse(
                ErrorCode::PathOutsideProject,
                "linked_file_outside",
                "which is outside the project or this session's scope",
            );
        }
        Seen::TooBig => {
            return refuse(
                ErrorCode::InvalidRequest,
                "too_large",
                "which is over the tool's file size limit",
            );
        }
        Seen::File { sha256, .. } if Some(sha256) == library.sha256.as_ref() => {}
        Seen::Missing if library.sha256.is_none() => {}
        _ => return Err(changed("a file it links to")),
    }
    Ok(Source {
        path: library.path.clone(),
        seen,
    })
}

impl ImageFile {
    fn status(&self, seen: &[Seen]) -> ImageStatus {
        let any = |wanted: fn(&Seen) -> bool| seen.iter().any(wanted);
        if self.packed {
            ImageStatus::Packed
        } else if !self.has_file {
            ImageStatus::Generated
        } else if seen.is_empty() || any(|seen| *seen == Seen::Missing) {
            ImageStatus::Missing
        } else if any(|seen| *seen == Seen::Outside) {
            ImageStatus::OutsideProject
        } else if any(|seen| !matches!(seen, Seen::File { .. })) {
            ImageStatus::NotChecked
        } else {
            ImageStatus::Found
        }
    }
}

impl Refused {
    fn error(&self, path: &str, blender: &Found) -> OperationError {
        let version = &blender.version.name;
        match self.reason.as_str() {
            "not_a_blend" => bad_file("not_a_blend", "isn't a .blend file"),
            "newer_file" => failure(
                ErrorCode::CapabilityUnavailable,
                format!(
                    "`file` was saved by Blender {}, and the one here is {version}, which can't read \
                     all of it. Nothing is wrong with the file. Ask the person to install Blender {} \
                     or later",
                    self.version, self.version
                ),
                json!({
                    "reason": "blender_too_old_for_file",
                    "saved_by": self.version,
                    "blender": version,
                }),
            ),
            "cant_open" => {
                // Blender quotes the whole path, which the agent didn't give.
                let said = one_line(self.said.trim()).replace(path, "the file");
                let said: String = said.chars().take(300).collect();
                bad_file(
                    "cant_open",
                    &format!(
                        "can't be opened, so it is probably damaged. Blender {version} says: {said}"
                    ),
                )
            }
            "file_changed" => changed("a file it links to"),
            "no_such_scene" => bad_value("scene", "names a scene that isn't in the file"),
            "no_such_object" => {
                let name: String = one_line(&self.name).chars().take(100).collect();
                bad_value(
                    "objects",
                    &format!("names {name:?}, which isn't in the scene"),
                )
            }
            other => broke("no_result", &format!("the script said {other:?}")),
        }
    }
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

fn changed(what: &str) -> OperationError {
    OperationError {
        retriable: true,
        ..failure(
            ErrorCode::Internal,
            format!(
                "{what} changed while Blender read it, so there is no answer for either version; run it again"
            ),
            json!({ "reason": "file_changed" }),
        )
    }
}
