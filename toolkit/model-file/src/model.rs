//! What a model file holds, as plain data.

use std::sync::Arc;

use serde::Serialize;

use crate::error::ReadError;

/// A 4 by 4 matrix, row by row: a point is a column, and the last column holds the position.
pub type Matrix = [[f64; 4]; 4];

/// A model file that was read. Lists refer to each other by position, because names can repeat.
///
/// Serializing leaves out the bulk (vertices, triangles and image bytes) and keeps the counts.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelFile {
    /// The SHA-256 of the bytes that were read.
    pub sha256: String,
    /// How many bytes that was.
    pub bytes: u64,
    /// The program that wrote the file, as the file claims. Cut after 200 characters.
    pub made_with: Option<String>,
    /// The objects of the scene the file shows. A parent always comes before its children.
    pub objects: Vec<Object>,
    /// Every mesh in the file, whether or not an object uses it.
    pub meshes: Vec<Mesh>,
    /// Every material in the file.
    pub materials: Vec<Material>,
    /// Every image that could be read.
    pub images: Vec<Image>,
    /// What isn't in the lists above, or is but won't fit in Studio.
    pub left_out: Vec<LeftOut>,
}

/// One object. With no mesh it is an empty that only holds others.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Object {
    /// Its name in the file, or `Unnamed object 3` (counted from 0) when it has none.
    pub name: String,
    /// Its number in the file, which is what [`LeftOut::index`] gives.
    pub index: usize,
    /// Its parent, in [`ModelFile::objects`].
    pub parent: Option<usize>,
    /// Its mesh, in [`ModelFile::meshes`]. None for a mesh on bones, which its object doesn't
    /// place; that is listed in [`ModelFile::left_out`].
    pub mesh: Option<usize>,
    /// Whether it has a mesh on bones.
    pub on_bones: bool,
    /// Where it sits relative to its parent.
    pub local: Matrix,
    /// Where it sits in the scene.
    pub world: Matrix,
    /// Its origin in the scene: the last column of [`Object::world`].
    pub position: [f64; 3],
    /// How long its mesh is along the object's own three axes, scale included. Not meaningful when
    /// [`Object::sheared`]; use [`Object::bounds`] then.
    pub size: Option<[f64; 3]>,
    /// The box around its mesh, in the scene's axes.
    pub bounds: Option<Bounds>,
    /// It, or something it is in, is scaled to nothing in at least one direction.
    pub flat: bool,
    /// Its scale turns it inside out, so its triangles have to be wound the other way when that
    /// scale is worked into the mesh. Never set on a flat object, which has no inside.
    pub mirrored: bool,
    /// Its axes aren't at right angles, so no position, rotation and size describe it: the slant
    /// has to be worked into the mesh.
    pub sheared: bool,
}

/// The lowest and highest corner of a box.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Bounds {
    /// Lowest x, y and z.
    pub min: [f64; 3],
    /// Highest x, y and z.
    pub max: [f64; 3],
}

/// One mesh, in the axes of the object that uses it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Mesh {
    /// Its name in the file, or `Unnamed mesh 3`.
    pub name: String,
    /// Vertices in all its pieces. A file repeats a vertex where a normal, UV or material changes,
    /// so this is usually more than the modelling program shows.
    pub vertices: usize,
    /// Triangles in all its pieces.
    pub triangles: usize,
    /// The box around it. None when it has no triangles.
    pub bounds: Option<Bounds>,
    /// Its surface, one piece per part of the file that has its own material.
    pub pieces: Vec<Piece>,
}

/// The part of a mesh that has one material. The lists of vertex data are equally long.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Piece {
    /// Its material, in [`ModelFile::materials`].
    pub material: Option<usize>,
    /// Only vertices that a triangle uses.
    #[serde(skip)]
    pub positions: Vec<[f32; 3]>,
    /// One direction per vertex. Without them, glTF asks for flat shading.
    #[serde(skip)]
    pub normals: Option<Vec<[f32; 3]>>,
    /// One texture position per vertex, with (0, 0) at the image's top left.
    #[serde(skip)]
    pub uvs: Option<Vec<[f32; 2]>>,
    /// One color per vertex (linear red, green, blue, alpha), to multiply the material's by.
    #[serde(skip)]
    pub colors: Option<Vec<[f32; 4]>>,
    /// Three positions in the lists above, counter-clockwise seen from the front.
    #[serde(skip)]
    pub triangles: Vec<[u32; 3]>,
}

/// How a surface looks. A number and an image for the same thing are multiplied.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Material {
    /// Its name in the file, or `Unnamed material 3`.
    pub name: String,
    /// Linear red, green, blue and alpha, from 0 to 1.
    pub color: [f64; 4],
    /// 0 to 1.
    pub metallic: f64,
    /// 0 to 1.
    pub roughness: f64,
    /// Color map (sRGB), in [`ModelFile::images`].
    pub color_image: Option<usize>,
    /// Roughness in the green channel and metalness in the blue one, in [`ModelFile::images`].
    pub metallic_roughness_image: Option<usize>,
    /// Normal map (green points up), in [`ModelFile::images`].
    pub normal_image: Option<usize>,
    /// Whether its images keep hard pixel edges when shown large, instead of being smoothed.
    pub pixelated: bool,
    /// What the alpha does.
    pub alpha: Alpha,
    /// Whether the back of each triangle shows too.
    pub double_sided: bool,
}

/// What a material's alpha does.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Alpha {
    /// Nothing.
    Ignored,
    /// Shows the surface fully at this alpha or above, and not at all below it.
    Cutoff(f64),
    /// Blends with what is behind.
    Blended,
}

/// An image, still in its own file format. Its header and structure were checked, its pixels not,
/// so a picture that reads here can still fail to decode ([`Image::pixels`]).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Image {
    /// Its number in the file, which is what [`LeftOut::index`] gives.
    pub index: usize,
    /// Its name in the file, or `Unnamed image 3`.
    pub name: String,
    /// The format its bytes are in, whatever the file claims.
    pub format: ImageFormat,
    /// In pixels.
    pub width: u32,
    /// In pixels.
    pub height: u32,
    /// The PNG or JPEG file.
    #[serde(skip)]
    pub data: Arc<[u8]>,
}

/// The image formats glTF allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormat {
    /// PNG.
    Png,
    /// JPEG.
    Jpeg,
}

/// Something that doesn't reach Studio as the file has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LeftOut {
    /// What kind of thing it is, or belongs to.
    pub kind: ItemKind,
    /// Its number among the file's things of that kind, from 0, because names can repeat. For a
    /// mesh or material that is also its place in the answer's list; an object or image that is in
    /// the answer has it as its `index`.
    pub index: usize,
    /// Its name, as [`Object::name`] and the like give it. Empty for the file itself.
    pub name: String,
    /// Whether it is missing from the answer.
    pub why: Why,
    /// What is left out, in a sentence. Names from the file are quoted and escaped in it.
    pub detail: String,
}

/// The kinds of things [`LeftOut`] names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum ItemKind {
    Object,
    Mesh,
    Material,
    Image,
    Animation,
    Scene,
    File,
}

/// Why something is in [`ModelFile::left_out`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// It isn't in the answer.
    NotCarried,
    /// It is in the answer as the file has it, but is over one of Studio's limits.
    WontFit,
}

/// The thing an entry of the list is about.
#[derive(Clone, Copy)]
pub(crate) struct Item<'a> {
    pub kind: ItemKind,
    pub index: usize,
    pub name: &'a str,
}

/// The list while it is being made. Every entry repeats a name, and one extension can be listed for
/// thousands of materials, so a small file could otherwise make it endless.
#[derive(Default)]
pub(crate) struct LeftOutList {
    items: Vec<LeftOut>,
    bytes: usize,
}

impl LeftOutList {
    /// The most memory the entries may take, roughly. Room for a few entries on every object of the
    /// largest file this reader takes, with names of an ordinary length.
    const MAX_BYTES: usize = 32 * 1024 * 1024;

    pub(crate) fn not_carried(
        &mut self,
        item: Item<'_>,
        detail: impl Into<String>,
    ) -> Result<(), ReadError> {
        self.add(item, Why::NotCarried, detail.into())
    }

    pub(crate) fn wont_fit(
        &mut self,
        item: Item<'_>,
        detail: impl Into<String>,
    ) -> Result<(), ReadError> {
        self.add(item, Why::WontFit, detail.into())
    }

    /// Adds an entry, or refuses the file once the list is full. The refusal has to end the reading
    /// at once: going on is what would let a small file take minutes.
    fn add(&mut self, item: Item<'_>, why: Why, detail: String) -> Result<(), ReadError> {
        self.bytes += size_of::<LeftOut>() + item.name.len() + detail.len();
        if self.bytes > Self::MAX_BYTES {
            return Err(ReadError::TooMuch(
                "the list of what can't be carried over or won't fit in Studio gets too long; use \
                 fewer objects, extensions and custom properties, or shorter names"
                    .into(),
            ));
        }
        self.items.push(LeftOut {
            kind: item.kind,
            index: item.index,
            name: item.name.to_owned(),
            why,
            detail,
        });
        Ok(())
    }

    pub(crate) fn finish(self) -> Vec<LeftOut> {
        self.items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many entries like this one fit before the list refuses.
    fn room_for(name: &str, detail: &str) -> usize {
        let item = Item {
            kind: ItemKind::Object,
            index: 0,
            name,
        };
        let mut list = LeftOutList::default();
        (0..)
            .find(|_| list.not_carried(item, detail).is_err())
            .unwrap()
    }

    #[test]
    fn the_entry_its_name_and_its_detail_all_count_toward_the_limit() {
        let megabyte = "a".repeat(1024 * 1024);
        assert_eq!(room_for(&megabyte, ""), 31);
        assert_eq!(room_for("", &megabyte), 31);
        assert_eq!(
            room_for("", ""),
            LeftOutList::MAX_BYTES / size_of::<LeftOut>()
        );
    }
}
