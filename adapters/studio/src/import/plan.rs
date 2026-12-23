//! What `asset.import` will build: a model file turned into Studio's parts, meshes and pictures,
//! before anything is sent.
//!
//! Units and directions stay as the file has them. A part in Studio has a position, a rotation and
//! a size but no scale or slant, so those are worked into its mesh, and each mesh is centered on
//! its part. The part's pivot stays at the object's own origin.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use betterstudio_model_file::{
    Alpha, Image, ItemKind, MAX_IMAGE_SIDE, MAX_NAME_LENGTH, MAX_PART_SIDE, MIN_PART_SIDE,
    Material, Mesh, ModelFile, Piece, Why,
};
use betterstudio_protocol::OperationError;

use super::{ImportOptions, LeftOutItem, Show};
use crate::errors;

/// The most instances one import makes. Our own limit: every one of them is read back.
const MAX_INSTANCES: usize = 1000;
/// The most mesh and picture data one import sends. Our own limit: more wouldn't fit in the time.
const MAX_DATA_BYTES: usize = 48 * 1024 * 1024;
/// How far from the place's origin a model can be and still hold 0.001 studs (decision 0018 rule 7).
const MAX_DISTANCE: f64 = 32_000.0;
/// The most objects a refusal names.
const MAX_NAMED: usize = 10;

pub(crate) type Vec3 = [f64; 3];
/// Three rows of a rotation or of any other linear map.
type Mat3 = [Vec3; 3];

/// A position and a rotation, in the order of Studio's `CFrame:GetComponents()`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Frame {
    pub(crate) position: Vec3,
    pub(crate) rotation: Mat3,
}

impl Frame {
    pub(crate) const IDENTITY: Frame = Frame {
        position: [0.0; 3],
        rotation: IDENTITY,
    };

    pub(crate) fn components(&self) -> [f64; 12] {
        let (p, r) = (self.position, self.rotation);
        [
            p[0], p[1], p[2], r[0][0], r[0][1], r[0][2], r[1][0], r[1][1], r[1][2], r[2][0],
            r[2][1], r[2][2],
        ]
    }

    pub(crate) fn from_components(c: &[f64; 12]) -> Frame {
        Frame {
            position: [c[0], c[1], c[2]],
            rotation: [[c[3], c[4], c[5]], [c[6], c[7], c[8]], [c[9], c[10], c[11]]],
        }
    }

    pub(crate) fn point(&self, p: Vec3) -> Vec3 {
        add(self.position, mul(&self.rotation, p))
    }
}

/// An import, ready to be sent.
#[derive(Debug)]
pub struct ImportPlan {
    /// The model's name in Workspace.
    pub(crate) name: String,
    pub(crate) options: ImportOptions,
    pub(crate) sha256: String,
    /// The instances to make, the model itself first. A parent always comes before its children.
    pub(crate) nodes: Vec<Node>,
    pub(crate) shapes: Vec<Shape>,
    pub(crate) pictures: Vec<Picture>,
    pub(crate) objects: usize,
    /// How many parts are thinner than Studio allows and become 0.001 studs there.
    pub(crate) thin_parts: usize,
    /// What of the file doesn't reach Studio as it is.
    pub(crate) left_out: Vec<LeftOutItem>,
}

/// One instance to make: a `Model`, or a `MeshPart` when it has a `part`.
#[derive(Debug)]
pub(crate) struct Node {
    pub(crate) name: String,
    pub(crate) parent: Option<usize>,
    pub(crate) pivot: Frame,
    pub(crate) part: Option<Part>,
}

#[derive(Debug)]
pub(crate) struct Part {
    /// In [`ImportPlan::shapes`].
    pub(crate) shape: usize,
    pub(crate) frame: Frame,
    /// The object's origin, seen from the part's middle: where its pivot goes.
    pub(crate) offset: Vec3,
    /// As Studio will have it: never under 0.001.
    pub(crate) size: Vec3,
    pub(crate) color: [u8; 3],
    pub(crate) transparency: f64,
    pub(crate) double_sided: bool,
    pub(crate) maps: Maps,
    /// Where a ray starts outside the part and how far it goes, to hit it.
    pub(crate) ray: (Vec3, Vec3),
}

/// A part's pictures, each in [`ImportPlan::pictures`]. All but the first are only there when the
/// import shows every map.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Maps {
    pub(crate) color: Option<usize>,
    pub(crate) normal: Option<usize>,
    pub(crate) roughness: Option<usize>,
    pub(crate) metalness: Option<usize>,
}

impl Maps {
    /// Each with its name in the templates and in an answer.
    pub(crate) fn named(&self) -> [(&'static str, Option<usize>); 4] {
        [
            ("color", self.color),
            ("normal", self.normal),
            ("roughness", self.roughness),
            ("metalness", self.metalness),
        ]
    }
}

/// One mesh as it is sent. Parts that need the same one share it.
#[derive(Debug)]
pub(crate) struct Shape {
    /// The file's name for the mesh, quoted.
    pub(crate) name: String,
    pub(crate) triangles: usize,
    /// How many vertices and triangles, whether it has UVs (each a `u32`), positions, normals, UVs
    /// (`f32`) and triangles (`u16`, from 0), all little-endian.
    pub(crate) data: Vec<u8>,
    center: Vec3,
    size: Vec3,
    /// A point on its largest triangle, from [`Shape::center`], and that triangle's direction.
    face: (Vec3, Vec3),
}

/// One picture as it is sent: red, green, blue and alpha, a byte each, from the top left.
#[derive(Debug)]
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

impl Picture {
    /// The pixels `import_read.luau` reads back: 8 by 8, spread over the picture.
    pub(crate) fn sample(&self) -> Vec<u8> {
        let spread = |i: u32, side: u32| (2 * i + 1) * side / 16;
        let places = (0..8).flat_map(|row| (0..8).map(move |column| (row, column)));
        places
            .flat_map(|(row, column)| {
                let (x, y) = (spread(column, self.width), spread(row, self.height));
                let at = (y * self.width + x) as usize * 4;
                self.rgba[at..at + 4].iter().copied()
            })
            .collect()
    }
}

impl ImportPlan {
    /// Plans the build of `file`, or refuses it by name: nothing is ever made smaller, simpler or
    /// closer to fit. `name` is what the model will be called.
    ///
    /// `go_on` is asked before every step that takes time, and its error ends the planning: a file
    /// can hold as many pictures and meshes as it likes.
    pub fn new(
        file: &ModelFile,
        name: String,
        options: ImportOptions,
        go_on: &mut dyn FnMut() -> Result<(), OperationError>,
    ) -> Result<Self, OperationError> {
        let mut planner = Planner {
            file,
            shapes: Vec::new(),
            shape_keys: HashMap::new(),
            pictures: Vec::new(),
            picture_keys: HashMap::new(),
            decoded: HashMap::new(),
            data_bytes: 0,
            notes: Vec::new(),
            noted: HashSet::new(),
            all_maps: options.show == Show::AllMaps,
            go_on,
        };
        let nodes = planner.nodes(&name)?;
        // What the reader finds over a limit is only what the file asks for. An object that is, is
        // refused, built as it is in several parts, or noted here as what was made of it. A picture
        // that is, isn't built.
        let of_reader = (file.left_out.iter())
            .filter(|item| item.why == Why::NotCarried || item.kind != ItemKind::Object);
        let left_out = of_reader.map(|item| LeftOutItem {
            kind: kind_name(item.kind).into(),
            index: item.index,
            name: short_name(&item.name),
            detail: match item.why {
                Why::NotCarried => item.detail.clone(),
                Why::WontFit => format!("{}, so it isn't built", item.detail),
            },
            changed: false,
        });
        let mut left_out: Vec<LeftOutItem> = left_out.collect();
        left_out.append(&mut planner.notes);
        let parts = || nodes.iter().filter_map(|n| n.part.as_ref());
        let thin = |part: &&Part| {
            let real = planner.shapes[part.shape].size;
            real.iter().any(|side| *side < MIN_PART_SIDE)
        };
        Ok(Self {
            thin_parts: parts().filter(thin).count(),
            name,
            options,
            sha256: file.sha256.clone(),
            objects: file.objects.len(),
            nodes,
            shapes: planner.shapes,
            pictures: planner.pictures,
            left_out,
        })
    }

    /// The name the model will have in Workspace.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn parts(&self) -> impl Iterator<Item = &Part> {
        self.nodes.iter().filter_map(|node| node.part.as_ref())
    }

    /// Whether a part's pictures are on a `SurfaceAppearance` of its own, not on the part.
    pub(crate) fn wears_maps(&self, part: &Part) -> bool {
        self.options.show == Show::AllMaps && part.maps != Maps::default()
    }

    /// The triangles of every part together.
    pub(crate) fn triangles(&self) -> usize {
        self.parts().map(|p| self.shapes[p.shape].triangles).sum()
    }
}

/// As much of a name as an instance can have.
fn short_name(name: &str) -> String {
    name.chars().take(MAX_NAME_LENGTH).collect()
}

fn kind_name(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Object => "object",
        ItemKind::Mesh => "mesh",
        ItemKind::Material => "material",
        ItemKind::Image => "image",
        ItemKind::Animation => "animation",
        ItemKind::Scene => "scene",
        ItemKind::File => "file",
    }
}

/// What makes two parts' meshes the same one: the file's mesh, its material and the
/// scale worked into it.
type ShapeKey = (usize, Option<usize>, [i64; 9]);

/// What a picture is made from: an image, and what is done to it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Use {
    /// Its colors, times a linear factor (as bits, so that it can be a key).
    Color([u64; 3]),
    AsIs,
    /// One channel as gray, times a factor.
    Channel(usize, u64),
}

/// A picture's pixels.
#[derive(Clone)]
struct Decoded {
    rgba: Rc<[u8]>,
    /// The alpha of the one that is the most see-through.
    least_alpha: u8,
}

struct Planner<'a> {
    file: &'a ModelFile,
    shapes: Vec<Shape>,
    /// `None` for one that has no triangle with an area.
    shape_keys: HashMap<ShapeKey, Option<usize>>,
    pictures: Vec<Picture>,
    picture_keys: HashMap<(Option<usize>, Use), Option<usize>>,
    /// The pixels of every picture decoded so far, by where its bytes are, and `None` for one that
    /// can't be: a file can use the same picture in thousands of places.
    decoded: HashMap<(*const u8, usize), Option<Decoded>>,
    data_bytes: usize,
    notes: Vec<LeftOutItem>,
    /// What was noted already, so that a material used twice is listed once.
    noted: HashSet<(&'static str, usize, String)>,
    all_maps: bool,
    go_on: &'a mut dyn FnMut() -> Result<(), OperationError>,
}

impl Planner<'_> {
    fn nodes(&mut self, name: &str) -> Result<Vec<Node>, OperationError> {
        let mut nodes = vec![Node {
            name: name.to_string(),
            parent: None,
            pivot: Frame::IDENTITY,
            part: None,
        }];
        let mut places = Vec::with_capacity(self.file.objects.len());
        let mut wont_fit = Vec::new();
        for object in &self.file.objects {
            (self.go_on)()?;
            let parent = object.parent.map_or(0, |p| places[p]);
            places.push(nodes.len());
            let world = &object.world;
            let linear: Mat3 = [0, 1, 2].map(|r| [world[r][0], world[r][1], world[r][2]]);
            let (rotation, scale) = if object.sheared || object.flat {
                (IDENTITY, linear)
            } else {
                split(&linear)
            };
            let pivot = Frame {
                position: object.position,
                rotation,
            };
            let short = self.shown_name("object", object.index, &object.name);
            if object.position.iter().any(|x| x.abs() > MAX_DISTANCE) {
                wont_fit.push(format!(
                    "{short:?} is over {MAX_DISTANCE} studs from the place's origin, where Studio can't hold 0.001 studs"
                ));
            }
            let groups = object.mesh.map(|m| by_material(&self.file.meshes[m]));
            if let (Some(mesh), Some(groups)) = (object.mesh, &groups) {
                let collapsed = collapsed(&self.file.meshes[mesh]);
                if groups.is_empty() {
                    self.note("object", object.index, &object.name, NO_TRIANGLES);
                } else if collapsed > 0 {
                    let detail = format!(
                        "{collapsed} triangles that use a vertex twice, so they are lines or points"
                    );
                    self.note("mesh", mesh, &self.file.meshes[mesh].name, &detail);
                }
            }
            let groups = groups.unwrap_or_default();
            let several = groups.len() > 1;
            let instances = nodes.len() + 1 + if several { groups.len() } else { 0 };
            if instances > MAX_INSTANCES {
                return Err(errors::model_wont_fit(format!(
                    "The file needs more than {MAX_INSTANCES} instances, the most one import makes. Import it in several files."
                )));
            }
            let mut parts = Vec::new();
            let mut thin = false;
            for (material, pieces) in groups {
                let mesh = object.mesh.expect("it has pieces");
                (self.go_on)()?;
                let Some(shape) = self.shape(mesh, material, &pieces, &scale)? else {
                    let detail = match material {
                        Some(m) if several => format!(
                            "its triangles of the material {:?} have no area, so that part isn't built",
                            short_name(&self.file.materials[m].name)
                        ),
                        None if several => {
                            "its triangles with no material have no area, so that part isn't built"
                                .into()
                        }
                        _ => NO_TRIANGLES.into(),
                    };
                    self.note("object", object.index, &object.name, &detail);
                    continue;
                };
                let part = self.part(mesh, shape, material, &pieces, pivot)?;
                let shape = &self.shapes[shape];
                thin |= shape.size.iter().any(|side| *side < MIN_PART_SIDE);
                if let Some(side) = shape.size.iter().find(|side| **side > MAX_PART_SIDE) {
                    wont_fit.push(format!("{short:?} is {side:.3} studs long"));
                } else if part.frame.position.iter().any(|x| x.abs() > MAX_DISTANCE) {
                    wont_fit.push(format!(
                        "{short:?} is over {MAX_DISTANCE} studs from the place's origin"
                    ));
                }
                parts.push((material, part));
            }
            if thin {
                let detail = if parts.len() > 1 {
                    format!("some of its parts are {TOO_THIN}")
                } else {
                    format!("it is {TOO_THIN}")
                };
                self.note_changed("object", object.index, &object.name, &detail);
            }
            let own = if several {
                None
            } else {
                parts.pop().map(|p| p.1)
            };
            nodes.push(Node {
                name: short,
                parent: Some(parent),
                pivot,
                part: own,
            });
            let object_node = nodes.len() - 1;
            for (material, part) in parts {
                let name = material.map_or("No material".into(), |m| {
                    self.shown_name("material", m, &self.file.materials[m].name)
                });
                nodes.push(Node {
                    name,
                    parent: Some(object_node),
                    pivot,
                    part: Some(part),
                });
            }
        }
        if !wont_fit.is_empty() {
            let more = wont_fit.len().saturating_sub(MAX_NAMED);
            wont_fit.truncate(MAX_NAMED);
            let more = if more > 0 {
                format!("; and {more} more")
            } else {
                String::new()
            };
            return Err(errors::model_wont_fit(format!(
                "Some objects don't fit in Studio, where a part's side is at most {MAX_PART_SIDE} studs: {}{more}. Nothing is shrunk or moved to fit.",
                wont_fit.join("; ")
            )));
        }
        Ok(nodes)
    }

    /// The place in [`Self::shapes`] of `pieces` with `scale` worked in. `None` if none of its
    /// triangles has an area then, such as when it is scaled to nothing.
    fn shape(
        &mut self,
        mesh_index: usize,
        material: Option<usize>,
        pieces: &[&Piece],
        scale: &Mat3,
    ) -> Result<Option<usize>, OperationError> {
        let mesh = &self.file.meshes[mesh_index];
        // Objects that share a mesh and a scale have it a little different after rounding. Steps
        // that move no vertex by over 0.0001 studs make them the same again.
        let bounds = mesh.bounds.expect("it has triangles");
        let reach = (bounds.min.iter().chain(&bounds.max)).fold(1e-3_f64, |m, x| m.max(x.abs()));
        let step = 3e-5 / reach;
        let mut key = [0; 9];
        for (i, k) in key.iter_mut().enumerate() {
            *k = (scale[i / 3][i % 3] / step).round() as i64;
        }
        let key = (mesh_index, material, key);
        if let Some(found) = self.shape_keys.get(&key) {
            return Ok(*found);
        }
        let place = match shape(mesh, pieces, scale) {
            None => None,
            Some(shape) => {
                self.count(shape.data.len())?;
                self.shapes.push(shape);
                Some(self.shapes.len() - 1)
            }
        };
        self.shape_keys.insert(key, place);
        Ok(place)
    }

    fn count(&mut self, bytes: usize) -> Result<(), OperationError> {
        self.data_bytes += bytes;
        if self.data_bytes > MAX_DATA_BYTES {
            return Err(errors::model_wont_fit(format!(
                "The file's meshes and pictures are over {} MB once unpacked, the most one import sends. Import it in several files, or with smaller pictures.",
                MAX_DATA_BYTES / 1024 / 1024
            )));
        }
        Ok(())
    }

    fn part(
        &mut self,
        mesh: usize,
        shape: usize,
        material: Option<usize>,
        pieces: &[&Piece],
        pivot: Frame,
    ) -> Result<Part, OperationError> {
        let mesh_name = &self.file.meshes[mesh].name;
        let has_uvs = pieces.iter().all(|piece| piece.uvs.is_some());
        if pieces.iter().any(|piece| piece.colors.is_some()) {
            match material {
                Some(m) => {
                    let name = &self.file.materials[m].name;
                    self.note("material", m, name, VERTEX_COLORS);
                }
                None => self.note("mesh", mesh, mesh_name, BARE_VERTEX_COLORS),
            }
        }
        // The reader names a piece without a UV map. The others lose their pictures with it.
        if let Some(m) = material
            && !has_uvs
            && pieces.iter().any(|piece| piece.uvs.is_some())
            && has_image(&self.file.materials[m])
        {
            let detail = format!(
                "the images of its material {:?} where it has a UV map too: they are one part with the rest of that material, which has none",
                short_name(&self.file.materials[m].name)
            );
            self.note("mesh", mesh, mesh_name, &detail);
        }
        let look = match material {
            Some(m) => self.look(m, has_uvs)?,
            None => Look::default(),
        };
        let shape_index = shape;
        let shape = &self.shapes[shape];
        let frame = Frame {
            position: pivot.point(shape.center),
            rotation: pivot.rotation,
        };
        let (at, out) = shape.face;
        let far = length(shape.size) + 1.0;
        let from = frame.point(add(at, times(out, far)));
        let ray = (from, mul(&frame.rotation, times(out, -2.0 * far)));
        Ok(Part {
            shape: shape_index,
            frame,
            offset: times(shape.center, -1.0),
            size: shape.size.map(|side| side.max(MIN_PART_SIDE)),
            color: look.color,
            transparency: look.transparency,
            double_sided: look.double_sided,
            maps: look.maps,
            ray,
        })
    }

    /// How a material looks on a part.
    fn look(&mut self, index: usize, has_uvs: bool) -> Result<Look, OperationError> {
        let material: &Material = &self.file.materials[index];
        let name = &material.name;
        let factor = [material.color[0], material.color[1], material.color[2]];
        let mut maps = Maps::default();
        let image = |place: Option<usize>| place.filter(|_| has_uvs);
        if let Some(place) = image(material.color_image) {
            maps.color = self.picture(Some(place), Use::Color(factor.map(f64::to_bits)))?;
            if maps.color.is_none() {
                self.note("material", index, name, NO_COLOR_PICTURE);
            } else if self.see_through(place, material) {
                self.note("material", index, name, PICTURE_ALPHA);
            }
        }
        if self.all_maps {
            if let Some(place) = image(material.normal_image) {
                maps.normal = self.picture(Some(place), Use::AsIs)?;
            }
            if let Some(place) = image(material.metallic_roughness_image) {
                let rough = Use::Channel(1, material.roughness.to_bits());
                let metal = Use::Channel(2, material.metallic.to_bits());
                maps.roughness = self.picture(Some(place), rough)?;
                maps.metalness = self.picture(Some(place), metal)?;
            }
            let others = [maps.normal, maps.roughness, maps.metalness];
            if maps.color.is_none() && others.iter().any(Option::is_some) {
                // Studio shows a surface without a color map in a color of its own.
                maps.color = self.picture(None, Use::Color(factor.map(f64::to_bits)))?;
            }
        } else {
            let others = material.normal_image.or(material.metallic_roughness_image);
            if image(others).is_some() {
                self.note("material", index, name, OTHER_MAPS);
            }
        }
        if material.pixelated && maps != Maps::default() {
            self.note("material", index, name, PIXELATED);
        }
        Ok(Look {
            color: factor.map(srgb),
            transparency: match material.alpha {
                Alpha::Blended => 1.0 - material.color[3].clamp(0.0, 1.0),
                // One alpha for the whole surface: it is all there or not at all.
                Alpha::Cutoff(at) if material.color[3] < at => 1.0,
                Alpha::Cutoff(_) | Alpha::Ignored => 0.0,
            },
            double_sided: material.double_sided,
            maps,
        })
    }

    /// The place in [`Self::pictures`] of an image, made ready for `how`. With no image, one plain
    /// color. `None` for an image that can't be shown, which is noted once.
    fn picture(&mut self, place: Option<usize>, how: Use) -> Result<Option<usize>, OperationError> {
        if let Some(found) = self.picture_keys.get(&(place, how)) {
            return Ok(*found);
        }
        let made = match place {
            None => Some((4, 4, vec![255; 4 * 4 * 4])),
            Some(place) => {
                let image = &self.file.images[place];
                (self.pixels(image)?).map(|p| (image.width, image.height, p.rgba.to_vec()))
            }
        };
        let place_made = match made {
            None => None,
            Some((width, height, mut rgba)) => {
                self.count(rgba.len())?;
                paint(&mut rgba, how);
                self.pictures.push(Picture {
                    width,
                    height,
                    rgba,
                });
                Some(self.pictures.len() - 1)
            }
        };
        self.picture_keys.insert((place, how), place_made);
        Ok(place_made)
    }

    /// Whether some of a picture that was decoded shows less on `material` than the rest of it.
    fn see_through(&self, place: usize, material: &Material) -> bool {
        let known = self.decoded.get(&place_of(&self.file.images[place]));
        let Some(Some(picture)) = known else {
            return false;
        };
        let least = f64::from(picture.least_alpha) / 255.0;
        match material.alpha {
            Alpha::Ignored => false,
            Alpha::Blended => picture.least_alpha < 255,
            // With the material's own alpha under it, none of the surface shows, in Studio too.
            Alpha::Cutoff(at) => material.color[3] >= at && least * material.color[3] < at,
        }
    }

    fn pixels(&mut self, image: &Image) -> Result<Option<Decoded>, OperationError> {
        if image.width.max(image.height) > MAX_IMAGE_SIDE {
            // The reader's own list has it.
            return Ok(None);
        }
        let key = place_of(image);
        let pixels = match self.decoded.get(&key) {
            Some(known) => known.clone(),
            None => {
                (self.go_on)()?;
                let pixels = image.pixels().ok().map(|rgba| Decoded {
                    least_alpha: (rgba.as_chunks::<4>().0.iter())
                        .map(|p| p[3])
                        .min()
                        .unwrap_or(255),
                    rgba: Rc::from(rgba),
                });
                self.decoded.insert(key, pixels.clone());
                pixels
            }
        };
        if pixels.is_none() {
            self.note("image", image.index, &image.name, BROKEN_PICTURE);
        }
        Ok(pixels)
    }

    /// What an instance is called, which is noted if it isn't all of `name`.
    fn shown_name(&mut self, kind: &'static str, index: usize, name: &str) -> String {
        let length = name.chars().count();
        if length > MAX_NAME_LENGTH {
            let detail = format!(
                "its name has {length} characters, and Studio takes at most {MAX_NAME_LENGTH}, so it is cut short"
            );
            self.note_changed(kind, index, name, &detail);
        }
        short_name(name)
    }

    /// Notes something that isn't built.
    fn note(&mut self, kind: &'static str, index: usize, name: &str, detail: &str) {
        self.list(kind, index, name, detail, false);
    }

    /// Notes something that is built, but not quite as the file has it.
    fn note_changed(&mut self, kind: &'static str, index: usize, name: &str, detail: &str) {
        self.list(kind, index, name, detail, true);
    }

    fn list(&mut self, kind: &'static str, index: usize, name: &str, detail: &str, changed: bool) {
        if self.noted.insert((kind, index, detail.to_string())) {
            self.notes.push(LeftOutItem {
                kind: kind.into(),
                index,
                name: short_name(name),
                detail: detail.into(),
                changed,
            });
        }
    }
}

fn has_image(material: &Material) -> bool {
    let images = (material.color_image)
        .or(material.normal_image)
        .or(material.metallic_roughness_image);
    images.is_some()
}

/// Where an image's bytes are, for [`Planner::decoded`].
fn place_of(image: &Image) -> (*const u8, usize) {
    (image.data.as_ptr(), image.data.len())
}

const TOO_THIN: &str =
    "thinner than 0.001 studs, the least a part's side can be, so the import makes it 0.001 studs";
const NO_TRIANGLES: &str =
    "its mesh has no triangle with an area, so it is built as an empty model";
const NO_COLOR_PICTURE: &str =
    "its color picture, which can't be shown in Studio; its plain color is used";
const PICTURE_ALPHA: &str = "the see-through parts of its color picture, which show as solid";
const OTHER_MAPS: &str = "its normal, roughness or metalness pictures, because Studio hides the color in a playtest if they are there (show: all_maps builds those that fit in Studio)";
const VERTEX_COLORS: &str = "the colors on its meshes' vertices";
const BARE_VERTEX_COLORS: &str = "the colors on its vertices where it has no material";
const PIXELATED: &str = "the hard pixel edges of its pictures, which Studio smooths";
const BROKEN_PICTURE: &str = "its picture is damaged and can't be decoded";

struct Look {
    color: [u8; 3],
    transparency: f64,
    double_sided: bool,
    maps: Maps,
}

/// glTF's default material: white, solid and seen from the front.
impl Default for Look {
    fn default() -> Self {
        Self {
            color: [255; 3],
            transparency: 0.0,
            double_sided: false,
            maps: Maps::default(),
        }
    }
}

/// Changes an image's pixels into what a map holds. Alpha is always solid: in a part's color
/// picture Studio shows the part's own color through it, not what is behind.
fn paint(rgba: &mut [u8], how: Use) {
    let table = |f: &dyn Fn(f64) -> u8| -> Vec<u8> {
        (0..=255).map(|byte| f(f64::from(byte) / 255.0)).collect()
    };
    let tables: Option<[Vec<u8>; 3]> = match how {
        Use::Color(factor) => Some(factor.map(|bits| {
            let factor = f64::from_bits(bits);
            table(&|c| srgb(linear(c) * factor))
        })),
        Use::AsIs => None,
        Use::Channel(_, factor) => {
            let factor = f64::from_bits(factor);
            let one = table(&|c| (c * factor * 255.0).round().clamp(0.0, 255.0) as u8);
            Some([one.clone(), one.clone(), one])
        }
    };
    for pixel in rgba.as_chunks_mut::<4>().0 {
        if let Use::Channel(channel, _) = how {
            let value = pixel[channel];
            pixel[..3].fill(value);
        }
        if let Some(tables) = &tables {
            for (byte, table) in pixel.iter_mut().zip(tables) {
                *byte = table[usize::from(*byte)];
            }
        }
        pixel[3] = 255;
    }
}

/// A linear color channel as a byte of sRGB, which is how Studio keeps colors.
fn srgb(linear: f64) -> u8 {
    let c = linear.clamp(0.0, 1.0);
    let c = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round() as u8
}

fn linear(srgb: f64) -> f64 {
    if srgb <= 0.04045 {
        srgb / 12.92
    } else {
        ((srgb + 0.055) / 1.055).powf(2.4)
    }
}

/// Whether a triangle has three corners. Strips are full of ones that don't.
fn is_whole([a, b, c]: &[u32; 3]) -> bool {
    a != b && b != c && a != c
}

fn collapsed(mesh: &Mesh) -> usize {
    let triangles = mesh.pieces.iter().flat_map(|p| &p.triangles);
    triangles.filter(|t| !is_whole(t)).count()
}

/// A mesh's pieces that have whole triangles, together by material: a part has one.
fn by_material(mesh: &Mesh) -> Vec<(Option<usize>, Vec<&Piece>)> {
    let mut groups: BTreeMap<Option<usize>, Vec<&Piece>> = BTreeMap::new();
    for piece in mesh
        .pieces
        .iter()
        .filter(|p| p.triangles.iter().any(is_whole))
    {
        groups.entry(piece.material).or_default().push(piece);
    }
    groups.into_iter().collect()
}

/// `pieces` as one mesh with `scale` worked in, centered. `None` if no triangle has an area then.
fn shape(mesh: &Mesh, pieces: &[&Piece], scale: &Mat3) -> Option<Shape> {
    let inside_out = determinant(scale) < 0.0;
    // Directions go through the matrix of cofactors, which exists for a flat scale too.
    let turn = cofactors(scale);
    let has_uvs = pieces.iter().all(|piece| piece.uvs.is_some());
    let mut points: Vec<Vec3> = Vec::new();
    let mut normals: Vec<Vec3> = Vec::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    let mut triangles: Vec<[usize; 3]> = Vec::new();
    for piece in pieces {
        let placed: Vec<Vec3> = piece
            .positions
            .iter()
            .map(|p| mul(scale, p.map(f64::from)))
            .collect();
        let corners = piece.triangles.iter().filter(|t| is_whole(t)).map(|t| {
            let [a, b, c] = t.map(|i| i as usize);
            if inside_out { [a, c, b] } else { [a, b, c] }
        });
        let base = points.len();
        let uv = |i: usize| piece.uvs.as_ref().map_or([0.0; 2], |uvs| uvs[i]);
        match &piece.normals {
            Some(given) => {
                for (i, normal) in given.iter().enumerate() {
                    let turned = mul(&turn, normal.map(f64::from));
                    let turned = if inside_out {
                        times(turned, -1.0)
                    } else {
                        turned
                    };
                    normals.push(unit(turned).unwrap_or([0.0; 3]));
                    uvs.push(uv(i));
                }
                points.extend(&placed);
                for t in corners {
                    // A vertex whose direction is lost takes its triangle's.
                    for i in t {
                        if normals[base + i] == [0.0; 3] {
                            normals[base + i] = facing(t.map(|i| placed[i]));
                        }
                    }
                    triangles.push(t.map(|i| base + i));
                }
            }
            None => {
                // Flat shading: every triangle has its own three vertices.
                for t in corners {
                    let normal = facing(t.map(|i| placed[i]));
                    let at = points.len();
                    for i in t {
                        points.push(placed[i]);
                        normals.push(normal);
                        uvs.push(uv(i));
                    }
                    triangles.push([at, at + 1, at + 2]);
                }
            }
        }
    }
    let (min, max) = bounds(&points);
    let center = [0, 1, 2].map(|i| (min[i] + max[i]) / 2.0);
    let points: Vec<[f32; 3]> = points
        .iter()
        .map(|p| [0, 1, 2].map(|i| (p[i] - center[i]) as f32))
        .collect();
    let sent: Vec<Vec3> = points.iter().map(|p| p.map(f64::from)).collect();
    let (min, max) = bounds(&sent);
    let face = triangles
        .iter()
        .map(|t| t.map(|i| sent[i]))
        .map(|t| (length(cross(sub(t[1], t[0]), sub(t[2], t[0]))), t))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .filter(|(area, _)| *area > NO_LENGTH)
        .map(|(_, t)| {
            let middle = times(add(add(t[0], t[1]), t[2]), 1.0 / 3.0);
            (middle, facing(t))
        })?;
    let mut data = Vec::with_capacity(12 + points.len() * 32 + triangles.len() * 6);
    for count in [points.len(), triangles.len(), usize::from(has_uvs)] {
        data.extend((count as u32).to_le_bytes());
    }
    let mut floats = |list: &mut dyn Iterator<Item = f32>| {
        for number in list {
            data.extend(number.to_le_bytes());
        }
    };
    floats(&mut points.iter().flatten().copied());
    floats(&mut normals.iter().flatten().map(|n| *n as f32));
    if has_uvs {
        floats(&mut uvs.iter().flatten().copied());
    }
    for corner in triangles.iter().flatten() {
        // The reader takes no mesh over 60,000 vertices, nor one over 20,000 triangles.
        let corner = u16::try_from(*corner).expect("a vertex number under 65,536");
        data.extend(corner.to_le_bytes());
    }
    Some(Shape {
        name: format!("{:?}", short_name(&mesh.name)),
        triangles: triangles.len(),
        data,
        center,
        size: sub(max, min),
        face,
    })
}

fn bounds(points: &[Vec3]) -> (Vec3, Vec3) {
    let mut found = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in points {
        for (i, x) in p.iter().enumerate() {
            found.0[i] = found.0[i].min(*x);
            found.1[i] = found.1[i].max(*x);
        }
    }
    found
}

/// The way a triangle faces, or up if it has no area.
fn facing(t: [Vec3; 3]) -> Vec3 {
    unit(cross(sub(t[1], t[0]), sub(t[2], t[0]))).unwrap_or([0.0, 1.0, 0.0])
}

const IDENTITY: Mat3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// `m` as a rotation and what is left to do before it: `m = rotation * rest`. Its columns are at
/// right angles or nearly so, and none is nothing.
fn split(m: &Mat3) -> (Mat3, Mat3) {
    let column = |i: usize| [m[0][i], m[1][i], m[2][i]];
    let x = unit(column(0)).unwrap_or([1.0, 0.0, 0.0]);
    let y = column(1);
    let y = unit(sub(y, times(x, dot(x, y)))).unwrap_or([0.0, 1.0, 0.0]);
    // From the other two, so it is a rotation even when `m` mirrors: the rest then does.
    let z = cross(x, y);
    let rotation = [0, 1, 2].map(|i| [x[i], y[i], z[i]]);
    let rest = [x, y, z].map(|axis| [0, 1, 2].map(|i| dot(axis, column(i))));
    (rotation, rest)
}

fn cofactors(m: &Mat3) -> Mat3 {
    [cross(m[1], m[2]), cross(m[2], m[0]), cross(m[0], m[1])]
}

fn determinant(m: &Mat3) -> f64 {
    dot(m[0], cross(m[1], m[2]))
}

fn mul(m: &Mat3, v: Vec3) -> Vec3 {
    m.map(|row| dot(row, v))
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn times(a: Vec3, by: f64) -> Vec3 {
    a.map(|x| x * by)
}

pub(crate) fn length(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}

/// A length, or an area, so small that no direction can be told from it.
const NO_LENGTH: f64 = 1e-30;

fn unit(a: Vec3) -> Option<Vec3> {
    let length = length(a);
    (length > NO_LENGTH && length.is_finite()).then(|| times(a, 1.0 / length))
}
