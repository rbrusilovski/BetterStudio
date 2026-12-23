//! What a tool wants to know about the parts of a file that Blender isn't given: its materials and
//! pictures, the modifiers of its objects, and why Blender might show an object somewhere else than
//! the clean copy does.

use std::collections::{HashMap, HashSet};

use super::dna::View;
use super::{Blend, BlendError, Item, Result, clean};

/// What is in a file besides what its clean copy holds.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// The version of the Blender that saved it.
    pub saved_by: (u32, u32),
    /// How many scenes it has itself.
    pub scenes: usize,
    /// The scene it opens with.
    pub active_scene: Option<ItemRef>,
    /// Whether it carries Python that Blender would run if it were allowed to. None of it is in the
    /// copy.
    pub has_scripts: bool,
    pub objects: Vec<ObjectFacts>,
    pub materials: Vec<MaterialFacts>,
    /// The node groups that materials can use.
    pub groups: Vec<(ItemRef, TreeFacts)>,
    pub images: Vec<ImageFacts>,
}

/// Something in a file, or in a library of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ItemRef {
    /// Which of [`Blend::libraries`] it comes from. `None` is the file itself.
    pub library: Option<usize>,
    /// Its name, as it is stored.
    pub name: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct ObjectFacts {
    pub item: ItemRef,
    /// Blender's numbers for its type and for those of its modifiers.
    pub kind: i64,
    pub modifiers: Vec<i64>,
    /// Whether it was changed here after it was linked. The changes are in the copy; a later change
    /// to the library isn't.
    pub is_override: bool,
    /// Why its place in the copy may not be its place in Blender.
    pub doubt: Option<&'static str>,
    /// The objects its place depends on. A doubt about one of them is one about it.
    pub follows: Vec<ItemRef>,
}

/// A material's own nodes.
#[derive(Debug, Clone)]
pub struct MaterialFacts {
    pub item: ItemRef,
    /// The type of each node, such as `ShaderNodeBsdfPrincipled`, not those in groups.
    pub nodes: Vec<String>,
    pub tree: TreeFacts,
    /// These are inputs of the first Principled BSDF: `None` if there isn't one or if something is
    /// linked to the input.
    pub base_color: Option<Vec<f32>>,
    pub metallic: Option<f32>,
    pub roughness: Option<f32>,
}

/// What the nodes in one tree use.
#[derive(Debug, Clone, Default)]
pub struct TreeFacts {
    pub images: Vec<ItemRef>,
    pub groups: Vec<ItemRef>,
    /// Whether it has a texture that is worked out, not a picture.
    pub is_procedural: bool,
}

#[derive(Debug, Clone)]
pub struct ImageFacts {
    pub item: ItemRef,
    /// Its path as the file has it.
    pub filepath: String,
    pub is_packed: bool,
    /// Whether it is meant to come from a file: not one that was made in Blender.
    pub has_file: bool,
    /// The numbers of its tiles, if it has any.
    pub tiles: Option<Vec<i64>>,
}

/// The nodes that show a picture, and the other one that isn't a pattern although it is called a
/// texture.
const PICTURES: [&str; 2] = ["ShaderNodeTexImage", "ShaderNodeTexEnvironment"];
const COORDINATES: &str = "ShaderNodeTexCoord";

const CURVE: i64 = 2;
/// How an object can hang on another: `PARVERT1` and `PARVERT3`.
const ON_POINTS: [i64; 2] = [5, 6];

type Belongings = HashMap<u64, usize>;

impl Blend<'_> {
    /// What is in the file besides what its clean copy holds.
    pub fn facts(&self) -> Result<Facts> {
        let mut facts = Facts {
            saved_by: self.saved_by,
            ..Facts::default()
        };
        let mut order = HashMap::new();
        for (n, item) in self
            .items
            .iter()
            .filter(|item| item.is_library())
            .enumerate()
        {
            order.insert(item.block, n);
        }
        let refer = |item: &Item| ItemRef {
            library: item
                .library
                .and_then(|at| order.get(&self.items[at].block).copied()),
            name: item.name.clone(),
        };
        for block in self.blocks.iter().filter(|block| block.code == *b"GLOB") {
            let bytes = self.load_of(block)?;
            let scene = self.at(self.view(block, &bytes)?.pointer("curscene"));
            facts.active_scene = scene.filter(|scene| scene.code == *b"SC").map(refer);
        }
        let driver = self.dna.find("ChannelDriver");
        for block in self.blocks.iter().filter(|b| Some(b.structure) == driver) {
            let bytes = self.load_of(block)?;
            let driver = self.view(block, &bytes)?;
            facts.has_scripts |= is_script(&driver);
        }
        for item in self.items.iter().filter(|item| !item.linked) {
            match &item.code {
                b"SC" => facts.scenes += usize::from(item.library.is_none()),
                b"OB" => facts.objects.push(self.object(item, &refer)?),
                b"MA" => facts.materials.push(self.material(item, &refer)?),
                b"IM" => facts.images.push(self.image(item, refer(item))?),
                b"NT" => {
                    let bytes = self.load(item.block)?;
                    let tree = self.view(&self.blocks[item.block], &bytes)?;
                    let nodes = self.nodes(&self.belongings(item)?, tree, &refer)?;
                    facts.groups.push((refer(item), nodes.uses));
                }
                b"TX" => {
                    let bytes = self.load(item.block)?;
                    let text = self.view(&self.blocks[item.block], &bytes)?;
                    facts.has_scripts |= text.int("flags").unwrap_or(0) & RUNS_ON_OPENING != 0;
                }
                _ => {}
            }
        }
        Ok(facts)
    }

    fn at(&self, address: u64) -> Option<&Item> {
        self.by_address.get(&address).map(|&at| &self.items[at])
    }

    /// The structs in the list that starts at `first`, whichever type they are of. A list that isn't
    /// whole is what is left of it.
    fn all(&self, mine: &Belongings, first: u64) -> Result<Vec<(u64, usize, Vec<u8>)>> {
        let mut found = Vec::new();
        let mut seen = HashSet::new();
        let mut next = first;
        while let Some(&at) = mine.get(&next) {
            if !seen.insert(at) {
                return Err(BlendError::Damaged("a list in it never ends"));
            }
            let bytes = self.load(at)?;
            let address = next;
            next = self.view(&self.blocks[at], &bytes)?.pointer("next");
            found.push((address, self.blocks[at].structure, bytes));
        }
        Ok(found)
    }

    fn material(&self, item: &Item, refer: &dyn Fn(&Item) -> ItemRef) -> Result<MaterialFacts> {
        let mut found = MaterialFacts {
            item: refer(item),
            nodes: Vec::new(),
            tree: TreeFacts::default(),
            base_color: None,
            metallic: None,
            roughness: None,
        };
        let bytes = self.load(item.block)?;
        let material = self.view(&self.blocks[item.block], &bytes)?;
        let mine = self.belongings(item)?;
        // It is stored inside the material.
        let Some(&at) = mine.get(&material.pointer("nodetree")) else {
            return Ok(found);
        };
        let bytes = self.load(at)?;
        let tree = self.view(&self.blocks[at], &bytes)?;
        let nodes = self.nodes(&mine, tree, refer)?;
        found.nodes = nodes.types;
        found.nodes.sort();
        found.tree = nodes.uses;
        let Some(principled) = nodes.principled else {
            return Ok(found);
        };
        let value = |name: &[u8], count: usize| -> Result<Option<Vec<f32>>> {
            for (address, structure, bytes) in self.all(&mine, principled)? {
                let socket = self.see(structure, &bytes)?;
                if socket.text("name") != name {
                    continue;
                }
                let value = mine.get(&socket.pointer("default_value"));
                let (Some(&at), false) = (value, nodes.linked.contains(&address)) else {
                    return Ok(None);
                };
                let bytes = self.load(at)?;
                let value = self.view(&self.blocks[at], &bytes)?.floats("value");
                let is_whole = value.len() == count && value.iter().all(|n| n.is_finite());
                return Ok(is_whole.then_some(value));
            }
            Ok(None)
        };
        found.base_color = value(b"Base Color", 4)?;
        found.metallic = value(b"Metallic", 1)?.map(|value| value[0]);
        found.roughness = value(b"Roughness", 1)?.map(|value| value[0]);
        Ok(found)
    }

    fn nodes(
        &self,
        mine: &Belongings,
        tree: View<'_>,
        refer: &dyn Fn(&Item) -> ItemRef,
    ) -> Result<Nodes> {
        let mut nodes = Nodes::default();
        for (_, structure, bytes) in self.all(mine, tree.first("nodes"))? {
            let node = self.see(structure, &bytes)?;
            let kind = String::from_utf8_lossy(node.text("idname")).into_owned();
            if let Some(used) = self.at(node.pointer("id")) {
                if used.code == *b"IM" && PICTURES.contains(&kind.as_str()) {
                    nodes.uses.images.push(refer(used));
                } else if used.code == *b"NT" {
                    nodes.uses.groups.push(refer(used));
                }
            }
            nodes.uses.is_procedural |= kind.starts_with("ShaderNodeTex")
                && kind != COORDINATES
                && !PICTURES.contains(&kind.as_str());
            if kind == "ShaderNodeBsdfPrincipled" && nodes.principled.is_none() {
                nodes.principled = Some(node.first("inputs"));
            }
            nodes.types.push(kind);
        }
        for (_, structure, bytes) in self.all(mine, tree.first("links"))? {
            nodes
                .linked
                .insert(self.see(structure, &bytes)?.pointer("tosock"));
        }
        Ok(nodes)
    }

    fn image(&self, item: &Item, named: ItemRef) -> Result<ImageFacts> {
        let bytes = self.load(item.block)?;
        let image = self.view(&self.blocks[item.block], &bytes)?;
        let source = image.int("source").unwrap_or(0);
        let tiles = if source == TILED {
            let mut numbers = Vec::new();
            for (_, structure, bytes) in self.all(&self.belongings(item)?, image.first("tiles"))? {
                numbers.extend(self.see(structure, &bytes)?.int("tile_number"));
            }
            Some(numbers)
        } else {
            None
        };
        Ok(ImageFacts {
            item: named,
            filepath: String::from_utf8_lossy(image.text("name")).into_owned(),
            is_packed: image.pointer("packedfile") != 0 || image.first("packedfiles") != 0,
            has_file: source != GENERATED && source != VIEWER,
            tiles,
        })
    }

    fn object(&self, item: &Item, refer: &dyn Fn(&Item) -> ItemRef) -> Result<ObjectFacts> {
        let bytes = self.load(item.block)?;
        let object = self.view(&self.blocks[item.block], &bytes)?;
        let mine = self.belongings(item)?;
        let mut modifiers = Vec::new();
        for (_, structure, bytes) in self.all(&mine, object.first("modifiers"))? {
            // Each kind has a struct of its own, which starts with what they share.
            let modifier = self.see(structure, &bytes)?;
            let modifier = modifier.inner("modifier").unwrap_or(modifier);
            modifiers.extend(modifier.int("type"));
        }
        let mut place = Place::default();
        self.parent(&object, &mut place)?;
        self.moves(item, &mine, &mut place)?;
        let mut follows: Vec<ItemRef> = Vec::new();
        for address in &place.follows {
            follows.extend(self.at(*address).filter(|on| on.code == *b"OB").map(refer));
        }
        Ok(ObjectFacts {
            item: refer(item),
            kind: object.int("type").unwrap_or(0),
            modifiers,
            is_override: object.id()?.pointer("override_library") != 0,
            doubt: place.doubt,
            follows,
        })
    }

    /// What an object's parent has to do with its place.
    fn parent(&self, object: &View<'_>, place: &mut Place) -> Result<()> {
        let address = object.pointer("parent");
        let Some(parent) = self.at(address) else {
            return Ok(());
        };
        place.follows.push(address);
        let on_points = ON_POINTS.contains(&(object.int("partype").unwrap_or(0) & 0xf));
        if parent.linked {
            if on_points {
                place.doubt("it hangs on a point of a linked object");
            }
            return Ok(());
        }
        let bytes = self.load(parent.block)?;
        let parent = self.view(&self.blocks[parent.block], &bytes)?;
        if parent.int("type") == Some(CURVE) {
            place.doubt("it hangs on a curve, which can carry it along");
        }
        let changes_shape = parent.first("modifiers") != 0
            || match self.at(parent.pointer("data")) {
                Some(mesh) if !mesh.linked => {
                    let bytes = self.load(mesh.block)?;
                    self.view(&self.blocks[mesh.block], &bytes)?.pointer("key") != 0
                }
                _ => true,
            };
        if on_points && changes_shape {
            place.doubt("it hangs on a point of an object whose shape is changed afterwards");
        }
        Ok(())
    }

    /// What else moves an object, by looking through everything that belongs to it.
    fn moves(&self, item: &Item, mine: &Belongings, place: &mut Place) -> Result<()> {
        for at in item.block + 1..item.end {
            let block = &self.blocks[at];
            let Some(structure) = self.dna.structs.get(block.structure) else {
                continue;
            };
            let name = structure.name.as_str();
            let is_constraint = name.starts_with('b') && name.ends_with("Constraint");
            let looks = [
                "AnimData",
                "bPose",
                "RigidBodyOb",
                "FCurve",
                "FModifier",
                "bConstraintTarget",
            ];
            if !is_constraint && !looks.contains(&name) {
                continue;
            }
            let bytes = self.load(at)?;
            let view = self.view(block, &bytes)?;
            let kind = view.int("type").unwrap_or(-1);
            match name {
                "RigidBodyOb" if kind == 0 => place.doubt("a physics simulation moves it"),
                "bPose" if view.int("iksolver").unwrap_or(0) != 0 => {
                    place.doubt("its bones are placed by the iTaSC solver");
                }
                "bConstraint" => {
                    if clean::constraint(kind).is_none() {
                        place.doubt("one of its constraints depends on something that isn't read");
                    }
                    if view.int("flag").unwrap_or(0) & ALONG_BEND != 0 {
                        place.doubt(BENDS);
                    }
                    place.follows.push(view.pointer("space_object"));
                }
                "FModifier" if clean::curve_modifier(kind).is_none() => {
                    place.doubt(CURVES);
                }
                "FCurve" => self.driver(mine, &view, place)?,
                "AnimData" => {
                    for (_, structure, bytes) in self.all(mine, view.first("nla_tracks"))? {
                        // Actions that are only put aside are in muted ones.
                        if self.see(structure, &bytes)?.int("flag").unwrap_or(0) & MUTED == 0 {
                            place.doubt("its animation is mixed from NLA tracks");
                        }
                    }
                    self.action(view.pointer("action"), place)?;
                }
                _ => {
                    for field in ["tar", "poletar"] {
                        let on = view.pointer(field);
                        place.follows.push(on);
                        if !view.text("subtarget").is_empty() && self.is_shape(on)? {
                            place.doubt("one of its constraints follows some points of an object");
                        }
                    }
                    if name == "bConstraintTarget" && self.bends(view.pointer("tar"))? {
                        place.doubt(BENDS);
                    }
                }
            }
        }
        Ok(())
    }

    fn action(&self, address: u64, place: &mut Place) -> Result<()> {
        let Some(action) = self.at(address).filter(|action| !action.linked) else {
            return Ok(());
        };
        let modifier = self.dna.find("FModifier");
        for block in &self.blocks[action.block + 1..action.end] {
            if Some(block.structure) == modifier {
                let bytes = self.load_of(block)?;
                let kind = self.view(block, &bytes)?.int("type").unwrap_or(-1);
                if clean::curve_modifier(kind).is_none() {
                    place.doubt(CURVES);
                }
            }
        }
        Ok(())
    }

    /// Whether an object is of a kind that has points: anything but an armature or an empty one.
    fn is_shape(&self, address: u64) -> Result<bool> {
        let Some(object) = self.at(address) else {
            return Ok(false);
        };
        if object.linked {
            return Ok(false);
        }
        let bytes = self.load(object.block)?;
        let kind = self.view(&self.blocks[object.block], &bytes)?.int("type");
        Ok(kind != Some(clean::ARMATURE) && kind != Some(0))
    }

    /// Whether an object is an armature with a bone that can bend.
    fn bends(&self, address: u64) -> Result<bool> {
        let Some(object) = self.at(address).filter(|object| !object.linked) else {
            return Ok(false);
        };
        let bytes = self.load(object.block)?;
        let data = self
            .view(&self.blocks[object.block], &bytes)?
            .pointer("data");
        let Some(data) = self.at(data).filter(|data| data.code == *b"AR") else {
            return Ok(false);
        };
        let bone = self.dna.find("Bone");
        for block in &self.blocks[data.block + 1..data.end] {
            if Some(block.structure) == bone {
                let bytes = self.load_of(block)?;
                if self.view(block, &bytes)?.int("segments").unwrap_or(1) > 1 {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// What a driver works its value out from.
    fn driver(&self, mine: &Belongings, curve: &View<'_>, place: &mut Place) -> Result<()> {
        let Some(&driver) = mine.get(&curve.pointer("driver")) else {
            return Ok(());
        };
        let path = match mine.get(&curve.pointer("rna_path")) {
            Some(&at) => self.load(at)?,
            None => Vec::new(),
        };
        // These don't move an object.
        let aside: [&[u8]; 5] = [b"modifiers[", b"hide_", b"[", b"color", b"material_slots["];
        if aside.iter().any(|start| path.starts_with(start)) {
            return Ok(());
        }
        let bytes = self.load(driver)?;
        let driver = self.view(&self.blocks[driver], &bytes)?;
        if is_script(&driver) {
            place.doubt("a script moves it, which isn't run");
        }
        for (_, structure, bytes) in self.all(mine, driver.first("variables"))? {
            let variable = self.see(structure, &bytes)?;
            let used = usize::try_from(variable.int("num_targets").unwrap_or(0)).unwrap_or(0);
            for target in variable.inners("targets").into_iter().take(used) {
                let on = target.pointer("id");
                place.follows.push(on);
                let path = match mine.get(&target.pointer("rna_path")) {
                    Some(&at) => self.load(at)?,
                    None => Vec::new(),
                };
                let is_kept = match (variable.int("type"), self.at(on)) {
                    (Some(FROM_CONTEXT), _) => is_frame(&path),
                    (_, None) => on == 0,
                    (Some(FROM_PATH), Some(on)) if on.code == *b"SC" => is_frame(&path),
                    (Some(FROM_PATH), Some(on)) => on.code == *b"OB" && is_place(&path),
                    (_, Some(on)) => on.code == *b"OB",
                };
                if !is_kept {
                    place.doubt("a driver moves it by something that isn't read");
                }
            }
        }
        Ok(())
    }

    fn see<'a>(&'a self, structure: usize, bytes: &'a [u8]) -> Result<View<'a>> {
        self.dna
            .view(structure, bytes)
            .ok_or(BlendError::Damaged("one of its parts is cut short"))
    }
}

/// Whether a driver's value comes from Python.
fn is_script(driver: &View<'_>) -> bool {
    driver.int("type") == Some(SCRIPTED) && !clean::is_formula(driver.text("expression"))
}

/// Whether a path from a scene leads to its frame, the only thing in it that a copy has.
fn is_frame(path: &[u8]) -> bool {
    path.starts_with(b"frame_current") || path.starts_with(b"frame_float")
}

/// Whether a path from an object leads to its place or to that of one of its bones.
fn is_place(path: &[u8]) -> bool {
    let path = match path.strip_prefix(b"pose.bones[") {
        Some(rest) => {
            let end = rest.windows(3).position(|three| three == b"\"].");
            end.map_or(&[][..], |end| &rest[end + 3..])
        }
        None => path,
    };
    let places: [&[u8]; 5] = [b"location", b"rotation_", b"scale", b"delta_", b"matrix"];
    places.iter().any(|start| path.starts_with(start))
}

/// Blender's numbers for a driver's variables that read something by its path: from what they name,
/// or from the scene that is shown (`DVAR_TYPE_SINGLE_PROP` and `DVAR_TYPE_CONTEXT_PROP`).
const FROM_PATH: i64 = 0;
const FROM_CONTEXT: i64 = 4;
/// Blender's mark on a constraint that follows a bone along its bend (`CONSTRAINT_BBONE_SHAPE`).
const ALONG_BEND: i64 = 1 << 10;
/// Blender's number for a driver with an expression (`DRIVER_TYPE_PYTHON`).
const SCRIPTED: i64 = 1;
/// Blender's mark on an NLA track that is switched off (`NLATRACK_MUTED`).
const MUTED: i64 = 4;
/// Blender's mark on a text that is to run when its file is opened (`TXT_ISSCRIPT`).
const RUNS_ON_OPENING: i64 = 16;

const BENDS: &str = "one of its constraints follows a bone that can bend";
const CURVES: &str = "its animation is changed in a way that isn't read";

/// Blender's numbers for where a picture comes from.
const GENERATED: i64 = 4;
const VIEWER: i64 = 5;
const TILED: i64 = 6;

/// What decides an object's place.
#[derive(Default)]
struct Place {
    doubt: Option<&'static str>,
    follows: Vec<u64>,
}

impl Place {
    /// The first one is enough.
    fn doubt(&mut self, why: &'static str) {
        self.doubt.get_or_insert(why);
    }
}

#[derive(Default)]
struct Nodes {
    types: Vec<String>,
    uses: TreeFacts,
    /// Where the inputs of the first Principled BSDF start.
    principled: Option<u64>,
    /// The inputs that something is linked to.
    linked: HashSet<u64>,
}
