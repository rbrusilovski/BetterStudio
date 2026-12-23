//! Test-only: small `.blend` files put together by hand, for what no Blender would save and for
//! tests on computers without one. They have a few of Blender's structs, with only the fields that
//! something here reads, in Blender 5's layout.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

use super::Blend;
use super::dna::NUMBERS;

/// `struct: type name, type name, …`, in the names files have.
const STRUCTS: &str = "
raw_data:
ListBase: void *first, void *last
ID: void *next, void *prev, Library *lib, char name[258], short flag, char deep_hash[16], IDProperty *properties, void *override_library
IDProperty: IDProperty *next, IDProperty *prev, char name[64]
Library: ID id, char name[1024], short flag, PackedFile *packedfile, Library *archive_parent_library
PackedFile: int size, void *data
FileGlobal: Scene *curscene, char filename[1024]
Scene: ID id, Collection *master_collection, char pic[1024], int cfra
Collection: ID id, ID *owner_id, ListBase gobject, ListBase children, short flag
CollectionObject: CollectionObject *next, CollectionObject *prev, Object *ob
CollectionChild: CollectionChild *next, CollectionChild *prev, Collection *collection
Object: ID id, AnimData *adt, short type, short partype, Object *parent, char parsubstr[64], void *data, Material **mat, char *matbits, int totcol, ListBase modifiers, ListBase constraints, RigidBodyOb *rigidbody_object, bPose *pose, float loc[3], float dquat[4], int mode
RigidBodyOb: short type, short shape
ModifierData: ModifierData *next, ModifierData *prev, int type, char name[64]
MirrorModifierData: ModifierData modifier, short flag
FluidModifierData: ModifierData modifier, FluidDomainSettings *domain
FluidDomainSettings: char cache_directory[1024], int flags
Mesh: ID id, Material **mat, int totcol, int totvert, int totedge, int totpoly, int totloop, int totselect, int *poly_offset_indices, AttributeStorage attribute_storage
AttributeStorage: Attribute *dna_attributes, int dna_attributes_num
Attribute: char *name, short data_type, char domain, char storage_type, void *data
AttributeArray: void *data, void *sharing_info, int64_t size, char is_single
Material: ID id, bNodeTree *nodetree, char use_nodes, float r, float g, float b, float metallic, float roughness
bNodeTree: ID id, ListBase nodes, ListBase links
bNode: bNode *next, bNode *prev, char idname[64], ID *id, ListBase inputs
bNodeLink: bNodeLink *next, bNodeLink *prev, bNodeSocket *tosock
bNodeSocket: bNodeSocket *next, bNodeSocket *prev, char name[64], void *default_value
bNodeSocketValueFloat: int subtype, float value, float min, float max
bNodeSocketValueRGBA: float value[4]
Image: ID id, char name[1024], int flag, short source, char views_format, PackedFile *packedfile, ListBase packedfiles, ListBase tiles, ListBase views
ImageView: ImageView *next, ImageView *prev, char filepath[1024]
ImageTile: ImageTile *next, ImageTile *prev, int tile_number
Text: ID id, int flags, char *name
AnimData: bAction *action, ListBase drivers, ListBase nla_tracks, int flag
NlaTrack: NlaTrack *next, NlaTrack *prev, int flag
bAction: ID id, ListBase curves, ListBase groups
bActionGroup: bActionGroup *next, bActionGroup *prev, int flag
FCurve: FCurve *next, FCurve *prev, bActionGroup *grp, short flag, ChannelDriver *driver, ListBase modifiers, BezTriple *bezt, int totvert, char *rna_path
BezTriple: float vec[9]
FModifier: FModifier *next, FModifier *prev, FCurve *curve, void *data, char name[64], short type
FMod_Cycles: short before_mode, short after_mode
FMod_Generator: float *coefficients, int arraysize, int poly_order, int mode, int flag
ChannelDriver: ListBase variables, char expression[256], int type
DriverVar: DriverVar *next, DriverVar *prev, char name[64], DriverTarget targets[8], char num_targets, char type
DriverTarget: ID *id, char *rna_path, char pchan_name[64]
bConstraint: bConstraint *next, bConstraint *prev, void *data, short type, short flag, char tarspace, char name[64], Object *space_object, char space_subtarget[64]
bActionConstraint: Object *tar, bAction *act, char subtarget[64]
bPose: ListBase chanbase, short flag, int iksolver
bPoseChannel: bPoseChannel *next, bPoseChannel *prev, char name[64], ListBase constraints
Curve: ID id, int flag
bArmature: ID id, AnimData *adt, ListBase bonebase
Bone: Bone *next, Bone *prev, Bone *parent, char name[64], ListBase childbase, short segments
bLocateLikeConstraint: Object *tar, int flag, char subtarget[64]
bKinematicConstraint: Object *tar, Object *poletar, char subtarget[64], char polesubtarget[64], int flag
bArmatureConstraint: ListBase targets, int flag
bConstraintTarget: bConstraintTarget *next, bConstraintTarget *prev, Object *tar, char subtarget[64]
bTransformCacheConstraint: void *cache_file, char object_path[1024]
";

/// What a field is set to.
#[derive(Debug, Clone)]
pub enum To<'a> {
    Number(i64),
    Decimals(&'a [f32]),
    Text(&'a str),
    /// A text that needn't be UTF-8.
    Bytes(&'a [u8]),
    /// Where another part is, as the functions here give it.
    Part(u64),
}

struct Field {
    of: &'static str,
    /// As it is written in a file: with its stars and lengths.
    full: &'static str,
    offset: usize,
    size: usize,
}

struct Struct {
    name: &'static str,
    fields: Vec<Field>,
    size: usize,
}

struct Part {
    code: [u8; 4],
    structure: usize,
    address: u64,
    count: u64,
    bytes: Vec<u8>,
}

/// A `.blend` file in the making. It starts with one empty scene, called "Scene".
pub struct Made {
    structs: Vec<Struct>,
    parts: Vec<Part>,
    /// The header, which says that Blender 5.2 saved it.
    pub header: Vec<u8>,
    global: u64,
    scene: u64,
}

impl Default for Made {
    fn default() -> Self {
        Self::new()
    }
}

impl Made {
    pub fn new() -> Self {
        Self::described("", "")
    }

    pub fn without_scene() -> Self {
        Self::of(STRUCTS)
    }

    /// As [`Made::new`], but where the file describes its structs, it says `to` in place of `from`.
    pub fn described(from: &str, to: &str) -> Self {
        assert!(STRUCTS.contains(from), "nothing says {from}");
        let mut made = Self::of(STRUCTS.replace(from, to).leak());
        made.scene = made.item("Scene", "SCScene");
        made.set(made.global, "curscene", To::Part(made.scene));
        made
    }

    fn of(described: &'static str) -> Self {
        let mut structs: Vec<Struct> = Vec::new();
        let mut sizes: HashMap<&str, usize> = NUMBERS.into_iter().collect();
        for line in described.lines().filter(|line| !line.is_empty()) {
            let (name, fields) = line.split_once(':').expect("a name");
            // Structs inside others come first, except where one is only named.
            structs.push(Struct {
                name,
                fields: fields
                    .split(',')
                    .filter_map(|field| field.trim().split_once(' '))
                    .map(|(of, full)| Field {
                        of,
                        full,
                        offset: 0,
                        size: 0,
                    })
                    .collect(),
                size: 0,
            });
        }
        while sizes.len() < NUMBERS.len() + structs.len() {
            for structure in &mut structs {
                let mut offset = 0;
                let mut is_known = true;
                for field in &mut structure.fields {
                    let each = match field.full.starts_with(['*', '(']) {
                        true => Some(8),
                        false => sizes.get(field.of).copied(),
                    };
                    let many: usize = match field.full.split_once('[') {
                        Some((_, many)) => many
                            .split(']')
                            .next()
                            .unwrap_or(many)
                            .parse()
                            .expect("a number"),
                        None => 1,
                    };
                    is_known &= each.is_some();
                    field.offset = offset;
                    field.size = each.unwrap_or(0) * many;
                    offset += field.size;
                }
                if is_known {
                    structure.size = offset;
                    sizes.insert(structure.name, offset);
                }
            }
        }
        let mut made = Self {
            structs,
            parts: Vec::new(),
            header: b"BLENDER17-01v0502".to_vec(),
            global: 0,
            scene: 0,
        };
        made.global = made.part("GLOB", "FileGlobal", 1);
        made
    }

    /// The part that says what is true of the whole file.
    pub fn global(&self) -> u64 {
        self.global
    }

    /// The scene it starts with.
    pub fn scene(&self) -> u64 {
        self.scene
    }

    /// Adds `count` empty structs of a type, and gives where they are. `code` is `DATA` for one that
    /// belongs to the item added last.
    pub fn part(&mut self, code: &str, of: &str, count: u64) -> u64 {
        let structure = self.find(of);
        let bytes = vec![0; self.structs[structure].size * count as usize];
        self.push(code, structure, count, bytes)
    }

    /// Adds something with a name, such as an object. The name starts with the two letters of its
    /// kind, as in files: `OBCube`.
    pub fn item(&mut self, of: &str, name: &str) -> u64 {
        let at = self.part(&name[..2], of, 1);
        self.set(at, "id.name", To::Text(name));
        at
    }

    /// Adds something that is in the library added last.
    pub fn linked(&mut self, name: &str) -> u64 {
        let at = self.part("ID", "ID", 1);
        self.set(at, "name", To::Text(name));
        at
    }

    /// Adds bytes of any kind, which belong to the item added last.
    pub fn bytes(&mut self, bytes: &[u8]) -> u64 {
        self.push("DATA", 0, 1, bytes.to_vec())
    }

    fn push(&mut self, code: &str, structure: usize, count: u64, bytes: Vec<u8>) -> u64 {
        let mut letters = [0; 4];
        letters[..code.len()].copy_from_slice(code.as_bytes());
        let address = 0x7000_0000 + 0x10 * (self.parts.len() as u64 + 1);
        self.parts.push(Part {
            code: letters,
            structure,
            address,
            count,
            bytes,
        });
        address
    }

    /// Sets a field, such as `id.name`, of the first struct in the part at `at`.
    pub fn set(&mut self, at: u64, field: &str, to: To<'_>) {
        let part = self.parts.iter().position(|part| part.address == at);
        let part = part.expect("a part that was added");
        let mut structure = self.parts[part].structure;
        let mut offset = 0;
        let mut size = 0;
        for name in field.split('.') {
            let is_it =
                |field: &&Field| field.full.trim_start_matches('*').split('[').next() == Some(name);
            let of = &self.structs[structure];
            let found = of.fields.iter().find(is_it);
            let found = found.unwrap_or_else(|| panic!("{} has no {name}", of.name));
            offset += found.offset;
            size = found.size;
            let inner = self.structs.iter().position(|one| one.name == found.of);
            structure = inner.unwrap_or(structure);
        }
        let bytes = match to {
            To::Number(number) => number.to_le_bytes()[..size.min(8)].to_vec(),
            To::Decimals(numbers) => numbers.iter().flat_map(|n| n.to_le_bytes()).collect(),
            To::Text(text) => text.as_bytes().to_vec(),
            To::Bytes(bytes) => bytes.to_vec(),
            To::Part(address) => address.to_le_bytes().to_vec(),
        };
        let there = &mut self.parts[part].bytes[offset..offset + size];
        there[..bytes.len()].copy_from_slice(&bytes);
    }

    /// Sets a field in the part of a type that was added last.
    pub fn set_last(&mut self, of: &str, field: &str, to: To<'_>) {
        let of = self.find(of);
        let mut parts = self.parts.iter().rev();
        let last = parts.find(|part| part.structure == of);
        self.set(last.expect("one of them").address, field, to);
    }

    /// Sets a field in every part of a type.
    pub fn set_all(&mut self, of: &str, field: &str, to: To<'_>) {
        let of = self.find(of);
        let parts = self.parts.iter().filter(|part| part.structure == of);
        for at in parts.map(|part| part.address).collect::<Vec<_>>() {
            self.set(at, field, to.clone());
        }
    }

    /// Makes the parts a list, and sets the field to it.
    pub fn list(&mut self, at: u64, field: &str, parts: &[u64]) {
        for (n, &part) in parts.iter().enumerate() {
            let next = parts.get(n + 1).copied().unwrap_or(0);
            // `next` is the first field in every struct that can be in a list.
            let there = self.parts.iter_mut().find(|one| one.address == part);
            let there = there.expect("a part that was added");
            there.bytes[..8].copy_from_slice(&next.to_le_bytes());
        }
        let first = parts.first().copied().unwrap_or(0);
        self.set(at, &format!("{field}.first"), To::Part(first));
        let last = parts.last().copied().unwrap_or(0);
        self.set(at, &format!("{field}.last"), To::Part(last));
    }

    /// Adds a link to another file.
    pub fn library(&mut self, path: &str) -> u64 {
        let at = self.item(
            "Library",
            &format!("LI{}", path.rsplit('/').next().unwrap_or("")),
        );
        self.set(at, "name", To::Text(path));
        at
    }

    /// Adds a material that shows the pictures at these paths, each named after its path.
    pub fn picture_material(&mut self, name: &str, paths: &[&str]) -> u64 {
        let mut images = Vec::new();
        for path in paths {
            let image = self.item("Image", &format!("IM{path:.200}"));
            self.set(image, "name", To::Text(path));
            self.set(image, "source", To::Number(1));
            images.push(image);
        }
        self.material_with(name, &images)
    }

    /// Adds a material that shows these pictures.
    pub fn material_with(&mut self, name: &str, images: &[u64]) -> u64 {
        let material = self.item("Material", &format!("MA{name}"));
        let tree = self.part("DATA", "bNodeTree", 1);
        self.set(tree, "id.name", To::Text("NTShader Nodetree"));
        self.set(material, "nodetree", To::Part(tree));
        let mut nodes = Vec::new();
        for &image in images {
            let node = self.part("DATA", "bNode", 1);
            self.set(node, "idname", To::Text("ShaderNodeTexImage"));
            self.set(node, "id", To::Part(image));
            nodes.push(node);
        }
        self.list(tree, "nodes", &nodes);
        material
    }

    /// Adds a mesh of one triangle.
    pub fn triangle(&mut self, name: &str) -> u64 {
        let mesh = self.item("Mesh", &format!("ME{name}"));
        for (field, count) in [
            ("totvert", 3),
            ("totedge", 3),
            ("totpoly", 1),
            ("totloop", 3),
        ] {
            self.set(mesh, field, To::Number(count));
        }
        let whole =
            |numbers: &[i32]| -> Vec<u8> { numbers.iter().flat_map(|n| n.to_le_bytes()).collect() };
        let offsets = self.bytes(&whole(&[0, 3]));
        self.set(mesh, "poly_offset_indices", To::Part(offsets));
        let points = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let points: Vec<u8> = points.iter().flat_map(|n| n.to_le_bytes()).collect();
        // Blender's numbers for what a value is and for what there is one of.
        let attributes = [
            ("position", 7, 0, 3, points),
            (".edge_verts", 4, 1, 3, whole(&[0, 1, 1, 2, 2, 0])),
            (".corner_vert", 3, 3, 3, whole(&[0, 1, 2])),
            (".corner_edge", 3, 3, 3, whole(&[0, 1, 2])),
        ];
        let count = attributes.len();
        let all = self.part("DATA", "Attribute", count as u64);
        self.set(mesh, "attribute_storage.dna_attributes", To::Part(all));
        let number = To::Number(count as i64);
        self.set(mesh, "attribute_storage.dna_attributes_num", number);
        let size = self.structs[self.find("Attribute")].size;
        for (n, (name, kind, domain, many, bytes)) in attributes.into_iter().enumerate() {
            let name = self.bytes(&[name.as_bytes(), b"\0"].concat());
            let bytes = self.bytes(&bytes);
            let array = self.part("DATA", "AttributeArray", 1);
            self.set(array, "data", To::Part(bytes));
            self.set(array, "size", To::Number(many));
            // It is set in a struct of its own, and then put in its place among the others.
            let one = self.part("DATA", "Attribute", 1);
            self.set(one, "name", To::Part(name));
            self.set(one, "data_type", To::Number(kind));
            self.set(one, "domain", To::Number(domain));
            self.set(one, "data", To::Part(array));
            let one = self.parts.pop().expect("just added").bytes;
            let all = self.parts.iter_mut().find(|part| part.address == all);
            all.expect("added").bytes[n * size..(n + 1) * size].copy_from_slice(&one);
        }
        mesh
    }

    fn find(&self, of: &str) -> usize {
        let found = self.structs.iter().position(|one| one.name == of);
        found.unwrap_or_else(|| panic!("no struct {of}"))
    }

    /// The whole file.
    pub fn file(&self) -> Vec<u8> {
        let mut file = self.header.clone();
        let end = Part {
            code: *b"ENDB",
            structure: 0,
            address: 0,
            count: 0,
            bytes: Vec::new(),
        };
        let description = Part {
            code: *b"DNA1",
            structure: 0,
            address: 1,
            count: 1,
            bytes: self.description(),
        };
        for part in self.parts.iter().chain([&description, &end]) {
            file.extend(part.code);
            file.extend((part.structure as u32).to_le_bytes());
            file.extend(part.address.to_le_bytes());
            file.extend((part.bytes.len() as u64).to_le_bytes());
            file.extend(part.count.to_le_bytes());
            file.extend(&part.bytes);
        }
        file
    }

    fn description(&self) -> Vec<u8> {
        let mut names: Vec<&str> = Vec::new();
        let mut types: Vec<(&str, usize)> = NUMBERS.to_vec();
        types.extend(self.structs.iter().map(|one| (one.name, one.size)));
        let place = |list: &mut Vec<&'static str>, name: &'static str| {
            let known = list.iter().position(|one| *one == name);
            known.unwrap_or_else(|| {
                list.push(name);
                list.len() - 1
            }) as u16
        };
        let mut structs = Vec::new();
        for one in &self.structs {
            let kind = types.iter().position(|(name, _)| *name == one.name);
            structs.extend((kind.expect("listed") as u16).to_le_bytes());
            structs.extend((one.fields.len() as u16).to_le_bytes());
            for field in &one.fields {
                let of = types.iter().position(|(name, _)| *name == field.of);
                let of = of.unwrap_or_else(|| panic!("no type {}", field.of));
                structs.extend((of as u16).to_le_bytes());
                structs.extend(place(&mut names, field.full).to_le_bytes());
            }
        }
        let mut all = b"SDNA".to_vec();
        let part = |all: &mut Vec<u8>, mark: &[u8]| {
            all.resize(all.len().next_multiple_of(4), 0);
            all.extend(mark);
        };
        part(&mut all, b"NAME");
        all.extend((names.len() as u32).to_le_bytes());
        for name in names {
            all.extend(name.as_bytes());
            all.push(0);
        }
        part(&mut all, b"TYPE");
        all.extend((types.len() as u32).to_le_bytes());
        for (name, _) in &types {
            all.extend(name.as_bytes());
            all.push(0);
        }
        part(&mut all, b"TLEN");
        for (_, size) in &types {
            all.extend((*size as u16).to_le_bytes());
        }
        part(&mut all, b"STRC");
        all.extend((self.structs.len() as u32).to_le_bytes());
        all.extend(structs);
        all
    }
}

/// Changes a number in every struct of a type in the file at `path`, which must not be compressed:
/// for what Blender itself doesn't let a script set.
pub fn change(path: &Path, of: &str, field: &str, number: i64) {
    let newest = (u32::MAX, 0);
    let blend = Blend::open(path, Path::new(""), newest).expect("a plain file");
    let structure = blend.dna.find(of).expect("a known struct");
    let one = &blend.dna.structs[structure];
    let field = one.fields.iter().find(|one| one.name == field);
    let field = field.expect("a known field");
    let mut file = OpenOptions::new().write(true).open(path).expect("a file");
    let mut changed = 0;
    for block in blend.blocks.iter().filter(|b| b.structure == structure) {
        for n in 0..block.count {
            let at = block.offset + n * one.size as u64 + field.offset as u64;
            file.seek(SeekFrom::Start(at)).expect("in the file");
            file.write_all(&number.to_le_bytes()[..field.size])
                .expect("written");
            changed += 1;
        }
    }
    assert!(changed > 0, "it has no {of}");
}
