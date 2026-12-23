//! The parts of a mesh that are kept: its points, edges, faces and UV maps, and which material each
//! face has. Each has to be as long as the mesh says, and lead only to points and edges that are
//! there.
//!
//! Blender has stored them in three ways, and all three are read: as structs (until 3.6), as layers
//! of numbers (until 4.5), and as named attributes (since 5.0).

use super::clean::{Copy, NO_END, NOT_TEXT, TWO_KINDS, Want};
use super::dna::View;
use super::{Blend, BlendError, Block, Result};

/// The five kinds of thing a mesh has many of, with the field that counts them and the one with
/// their layers. The last is for faces as they were before Blender 2.63.
const DOMAINS: [(&str, &str); 5] = [
    ("totvert", "vdata"),
    ("totedge", "edata"),
    ("totpoly", "pdata"),
    ("totloop", "ldata"),
    ("totface", "fdata"),
];
const POINT: usize = 0;
const EDGE: usize = 1;
const FACE: usize = 2;
const CORNER: usize = 3;
const OLD_FACE: usize = 4;

/// No face has fewer.
const FEWEST_CORNERS: i64 = 3;

/// What a layer holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holds {
    Points,
    /// Pairs of points.
    Edges,
    /// Where each face's corners start, and how many it has.
    Faces,
    CornerPoints,
    CornerEdges,
    /// Both of the last two.
    Corners,
    OldFaces,
    Material,
    Uv,
}

/// The parts found, to be put back once the mesh is clean.
pub(super) struct Kept {
    offsets: u64,
    /// For each domain, the layers' address and number.
    layers: [(u64, u32); 5],
    attributes: (u64, u32),
}

const LENGTH: BlendError = BlendError::Damaged("a mesh in it is shorter than it says");

struct Reader<'m, 'b> {
    copy: &'m mut Copy<'b>,
    /// How many there are, by domain.
    counts: [u64; 5],
    found: Vec<Holds>,
}

impl Kept {
    pub(super) fn of(copy: &mut Copy<'_>, block: &Block, bytes: &[u8]) -> Result<Self> {
        let blend = copy.blend;
        let mesh = blend.view(block, bytes)?;
        let mut counts = [0; 5];
        for (count, (field, _)) in counts.iter_mut().zip(DOMAINS) {
            *count = u64::try_from(mesh.int(field).unwrap_or(0)).map_err(|_| LENGTH)?;
        }
        let mut reader = Reader {
            copy,
            counts,
            found: Vec::new(),
        };
        let offsets = reader.offsets(mesh.pointer("poly_offset_indices"))?;
        let mut layers = [(0, 0); 5];
        for (domain, (_, field)) in DOMAINS.iter().enumerate() {
            if let Some(data) = mesh.inner(field) {
                layers[domain] = reader.layers(domain, data)?;
            }
        }
        let attributes = match mesh.inner("attribute_storage") {
            Some(storage) => reader.attributes(storage)?,
            None => (0, 0),
        };

        // Blender takes these to be there.
        let has = |holds: &[Holds]| holds.iter().all(|one| reader.found.contains(one));
        let whole = (counts[POINT] == 0 || has(&[Holds::Points]))
            && (counts[EDGE] == 0 || has(&[Holds::Edges]))
            && (counts[FACE] == 0 || has(&[Holds::Faces]))
            && (counts[CORNER] == 0
                || has(&[Holds::Corners])
                || has(&[Holds::CornerPoints, Holds::CornerEdges]))
            && (counts[OLD_FACE] == 0 || counts[FACE] != 0 || has(&[Holds::OldFaces]));
        if !whole {
            return Err(BlendError::Damaged("a mesh in it lacks a part"));
        }
        Ok(Self {
            offsets,
            layers,
            attributes,
        })
    }

    /// Puts the parts back in the mesh, from which everything was taken out.
    pub(super) fn put_in(&self, blend: &Blend, block: &Block, bytes: &mut [u8]) -> Result<()> {
        let dna = &blend.dna;
        let mesh = &dna.structs[block.structure];
        // What wasn't found needn't have a place.
        let mut set = |outer: Option<&str>, field: &str, to: &[u8]| {
            let mut place = (Some(mesh), 0);
            if let Some(outer) = outer.and_then(|outer| mesh.find(outer)) {
                place = (dna.find(&outer.of).map(|of| &dna.structs[of]), outer.offset);
            } else if outer.is_some() {
                place = (None, 0);
            }
            let (of, start) = place;
            match of.and_then(|of| of.find(field)) {
                Some(field) if field.size == to.len() => {
                    let start = start + field.offset;
                    bytes[start..start + field.size].copy_from_slice(to);
                    Ok(())
                }
                None if to.iter().all(|&byte| byte == 0) => Ok(()),
                _ => Err(TWO_KINDS),
            }
        };
        set(None, "poly_offset_indices", &self.offsets.to_le_bytes())?;
        for ((_, outer), (address, count)) in DOMAINS.iter().zip(self.layers) {
            set(Some(outer), "layers", &address.to_le_bytes())?;
            for field in ["totlayer", "maxlayer"] {
                set(Some(outer), field, &count.to_le_bytes())?;
            }
        }
        let (address, count) = self.attributes;
        let outer = Some("attribute_storage");
        set(outer, "dna_attributes", &address.to_le_bytes())?;
        set(outer, "dna_attributes_num", &count.to_le_bytes())
    }
}

impl Reader<'_, '_> {
    /// Where each face's corners start: one more number than there are faces.
    fn offsets(&mut self, to: u64) -> Result<u64> {
        let faces = self.counts[FACE];
        if faces == 0 || !self.copy.follow(to, Want::Numbers((faces + 1) * 4))? {
            return Ok(0);
        }
        let mut before = 0;
        let mut fits = true;
        self.numbers(to, 4, faces + 1, |n, number| {
            let number = number(0);
            fits &= if n == 0 {
                number == 0
            } else {
                number - before >= FEWEST_CORNERS
            };
            before = number;
        })?;
        if !fits || before != self.counts[CORNER] as i64 {
            return Err(LENGTH);
        }
        self.found.push(Holds::Faces);
        Ok(to)
    }

    fn layers(&mut self, domain: usize, data: View<'_>) -> Result<(u64, u32)> {
        let blend = self.copy.blend;
        let count = usize::try_from(data.int("totlayer").unwrap_or(0)).map_err(|_| LENGTH)?;
        let to = data.pointer("layers");
        if count == 0 || to == 0 {
            return Ok((0, 0));
        }
        let (at, structure, bytes) = self.structs(to, "CustomDataLayer", count)?;
        let size = blend.dna.structs[structure].size;
        let mut kept = Vec::new();
        for one in bytes.chunks_exact(size).take(count) {
            let layer = blend.dna.view(structure, one).ok_or(LENGTH)?;
            let name = layer.text("name");
            let Some(place) = layer.structure.find("name").filter(|f| name.len() < f.size) else {
                return Err(NO_END);
            };
            if std::str::from_utf8(name).is_err() {
                return Err(NOT_TEXT);
            }
            let behind = place.offset + name.len()..place.offset + place.size;
            let kind = layer.int("type").unwrap_or(-1);
            let (holds, of, each) = match (domain, kind, name) {
                (POINT, 0, _) => (Holds::Points, Some("MVert"), 0),
                (EDGE, 3, _) => (Holds::Edges, Some("MEdge"), 0),
                (FACE, 25, _) => (Holds::Faces, Some("MPoly"), 0),
                (CORNER, 26, _) => (Holds::Corners, Some("MLoop"), 0),
                (CORNER, 16, _) => (Holds::Uv, Some("MLoopUV"), 0),
                (OLD_FACE, 4, _) => (Holds::OldFaces, Some("MFace"), 0),
                (OLD_FACE, 5, _) => (Holds::Uv, Some("MTFace"), 0),
                (POINT, 48, b"position") => (Holds::Points, None, 12),
                (EDGE, 46, b".edge_verts") => (Holds::Edges, None, 8),
                (CORNER, 11, b".corner_vert") => (Holds::CornerPoints, None, 4),
                (CORNER, 11, b".corner_edge") => (Holds::CornerEdges, None, 4),
                (FACE, 11, b"material_index") => (Holds::Material, None, 4),
                (CORNER, 49, _) => (Holds::Uv, None, 8),
                _ => continue,
            };
            let many = self.counts[domain];
            let data = layer.pointer("data");
            let there = match of {
                Some(of) => {
                    let of = blend.dna.find(of).ok_or(TWO_KINDS)?;
                    // Structs with a pointer in them aren't among these, whatever the file says.
                    if !blend.dna.structs[of].is_plain {
                        return Err(TWO_KINDS);
                    }
                    self.copy.follow(data, Want::Structs(of, many))?
                }
                None => self.copy.follow(data, Want::Numbers(many * each))?,
            };
            if !there {
                if many == 0 {
                    continue;
                }
                return Err(LENGTH);
            }
            self.check(holds, data, of, many)?;
            // Only these: the others say which layer Blender would show, by a number of its own.
            let mut clean = only(&layer, &["type", "name", "data"]);
            clean[behind].fill(0);
            kept.extend(clean);
        }
        if kept.is_empty() {
            return Ok((0, 0));
        }
        let count = (kept.len() / size) as u32;
        self.copy.make(at, structure, kept)?;
        Ok((to, count))
    }

    fn attributes(&mut self, storage: View<'_>) -> Result<(u64, u32)> {
        let blend = self.copy.blend;
        let count = storage.int("dna_attributes_num").unwrap_or(0);
        let count = usize::try_from(count).map_err(|_| LENGTH)?;
        let to = storage.pointer("dna_attributes");
        if count == 0 || to == 0 {
            return Ok((0, 0));
        }
        let (at, structure, bytes) = self.structs(to, "Attribute", count)?;
        let size = blend.dna.structs[structure].size;
        let mut kept = Vec::new();
        for one in bytes.chunks_exact(size).take(count) {
            let attribute = blend.dna.view(structure, one).ok_or(LENGTH)?;
            let domain = attribute.int("domain").unwrap_or(-1);
            let kind = attribute.int("data_type").unwrap_or(-1);
            let Some(&name) = self.copy.mine.get(&attribute.pointer("name")) else {
                return Err(LENGTH);
            };
            let named = blend.load(name)?;
            let named = super::dna::up_to_end(&named);
            let (holds, domain, each) = match (domain, kind, named) {
                (0, 7, b"position") => (Holds::Points, POINT, 12),
                (1, 4, b".edge_verts") => (Holds::Edges, EDGE, 8),
                (3, 3, b".corner_vert") => (Holds::CornerPoints, CORNER, 4),
                (3, 3, b".corner_edge") => (Holds::CornerEdges, CORNER, 4),
                (2, 3, b"material_index") => (Holds::Material, FACE, 4),
                (3, 6, _) => (Holds::Uv, CORNER, 8),
                _ => continue,
            };
            let many = self.counts[domain];
            let of = match attribute.int("storage_type") {
                Some(0) => "AttributeArray",
                Some(1) => "AttributeSingle",
                _ => return Err(TWO_KINDS),
            };
            let (data_at, of, bytes) = self.structs(attribute.pointer("data"), of, 1)?;
            let data = blend.dna.view(of, &bytes).ok_or(LENGTH)?;
            // One value for all of them. Only a UV map and the materials can have that. Blender can't
            // read an array that says it is one, and never writes any.
            let is_single = data.structure.name == "AttributeSingle";
            if is_single && !matches!(holds, Holds::Uv | Holds::Material) {
                return Err(TWO_KINDS);
            }
            if !is_single
                && (data.int("size") != i64::try_from(many).ok()
                    || data.int("is_single").is_some_and(|single| single != 0))
            {
                return Err(LENGTH);
            }
            let there = if is_single { 1 } else { many };
            let numbers = data.pointer("data");
            let clean = only(&data, &["data", "size"]);
            if self.copy.follow(numbers, Want::Numbers(there * each))? {
                self.check(holds, numbers, None, there)?;
            } else if many > 0 {
                return Err(LENGTH);
            }
            self.copy.make(data_at, of, clean)?;
            self.copy.follow(attribute.pointer("name"), Want::Text)?;
            let fields = ["name", "data_type", "domain", "storage_type", "data"];
            kept.extend(only(&attribute, &fields));
        }
        if kept.is_empty() {
            return Ok((0, 0));
        }
        let count = (kept.len() / size) as u32;
        self.copy.make(at, structure, kept)?;
        Ok((to, count))
    }

    /// Loads a block that has to hold at least `count` structs of the type `of`.
    fn structs(&self, to: u64, of: &str, count: usize) -> Result<(usize, usize, Vec<u8>)> {
        let blend = self.copy.blend;
        let (Some(&at), Some(of)) = (self.copy.mine.get(&to), blend.dna.find(of)) else {
            return Err(LENGTH);
        };
        let block = &blend.blocks[at];
        if block.structure != of {
            return Err(TWO_KINDS);
        }
        let bytes = blend.load(at)?;
        let size = blend.dna.structs[of].size;
        let fits = size
            .checked_mul(count)
            .is_some_and(|all| all <= bytes.len());
        if !fits || size == 0 || block.count < count as u64 {
            return Err(LENGTH);
        }
        Ok((at, of, bytes))
    }

    /// Checks that a layer leads only to what is there, and notes that it was found.
    fn check(&mut self, holds: Holds, to: u64, of: Option<&str>, many: u64) -> Result<()> {
        self.found.push(holds);
        let blend = self.copy.blend;
        let [points, edges, _, corners, _] = self.counts.map(|count| count as i64);
        let (fields, most): (&[&str], _) = match holds {
            Holds::Points | Holds::Uv | Holds::Material => return Ok(()),
            Holds::Edges => (&["v1", "v2"], [points, points, 0, 0]),
            Holds::Faces => (&["loopstart", "totloop"], [0; 4]),
            Holds::CornerPoints => (&["v"], [points, 0, 0, 0]),
            Holds::CornerEdges => (&["e"], [edges, 0, 0, 0]),
            Holds::Corners => (&["v", "e"], [points, edges, 0, 0]),
            Holds::OldFaces => (&["v1", "v2", "v3", "v4"], [points; 4]),
        };
        // Where each number is in the struct, or side by side.
        let mut places = [0, 4, 8, 12];
        let mut each = 4 * fields.len();
        if let Some(of) = of.and_then(|of| blend.dna.find(of)) {
            let of = &blend.dna.structs[of];
            each = of.size;
            for (place, name) in places.iter_mut().zip(fields) {
                *place = of.find(name).ok_or(TWO_KINDS)?.offset;
            }
        }
        let mut fits = true;
        self.numbers(to, each, many, |_, number| {
            if holds == Holds::Faces {
                let (start, length) = (number(places[0]), number(places[1]));
                fits &= start >= 0 && length >= FEWEST_CORNERS && start + length <= corners;
            } else {
                for (n, _) in fields.iter().enumerate() {
                    fits &= (0..most[n]).contains(&number(places[n]));
                }
            }
        })?;
        if fits {
            Ok(())
        } else {
            Err(BlendError::Damaged(
                "a mesh in it leads to points that aren't there",
            ))
        }
    }

    /// Reads a block of many equal parts, and gives each part's place and a way to read the whole
    /// numbers in it.
    fn numbers(
        &self,
        to: u64,
        each: usize,
        many: u64,
        mut look: impl FnMut(u64, &dyn Fn(usize) -> i64),
    ) -> Result<()> {
        let blend = self.copy.blend;
        let block = blend.blocks[*self.copy.mine.get(&to).ok_or(LENGTH)?];
        let mut n = 0;
        while n < many {
            let part = (many - n).min(1024 * 1024 / each as u64 + 1);
            let part_block = Block {
                offset: block.offset + n * each as u64,
                bytes: part * each as u64,
                ..block
            };
            let bytes = blend.load_of(&part_block)?;
            for one in bytes.chunks_exact(each) {
                look(n, &|at| {
                    let four = one[at..at + 4].try_into().expect("4 bytes");
                    i64::from(i32::from_le_bytes(four))
                });
                n += 1;
            }
        }
        Ok(())
    }
}

/// A struct with only these of its fields, and zeros for the rest.
fn only(one: &View<'_>, fields: &[&str]) -> Vec<u8> {
    let mut clean = vec![0; one.structure.size];
    for field in fields.iter().filter_map(|name| one.structure.find(name)) {
        let range = field.offset..field.offset + field.size;
        clean[range.clone()].copy_from_slice(&one.bytes[range]);
    }
    clean
}
