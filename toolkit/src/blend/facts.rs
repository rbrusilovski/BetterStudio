//! What a tool wants to know about the parts of a file that Blender isn't given: its materials and
//! pictures, the modifiers of its objects, and why Blender might show an object somewhere else than
//! the clean copy does.

use std::collections::{HashMap, HashSet};

use super::dna::{View, up_to_end};
use super::paths::{self, Leads};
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
    /// What may be another way in Blender than in the copy, and why. What only leans on it isn't here.
    pub doubts: Vec<(Part, &'static str)>,
    pub leans: Vec<Lean>,
}

/// A side of something that can decide where an object is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Part {
    pub side: Side,
    pub item: ItemRef,
}

/// The sides, each of one kind of thing. What decides is the first two of an object. The others are
/// there because the thing can be in another file, where only that file says how it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// Where an object is.
    Place,
    /// Where an object's bones are.
    Bones,
    /// An object's points, if it is of a kind that a constraint can follow by them.
    Points,
    /// An object's points, if they are elsewhere in the end than its mesh has them, or not kept.
    Shape,
    /// The same for a mesh that has other shapes.
    MeshShape,
    /// An object as a path that carries others along.
    Path,
    /// The same for a curve.
    CurvePath,
    /// An object's bones, if one can bend.
    Bend,
    /// The same for an armature.
    ArmatureBend,
    /// An armature's own settings.
    Armature,
    /// How an action moves an object.
    Moves,
    /// How it moves an object's bones.
    MovesBones,
}

/// That a doubt about `on` is one about `what`.
#[derive(Debug, Clone)]
pub struct Lean {
    pub what: Part,
    pub on: Part,
    /// Why, in its own words. `None` if it only follows it, and what is wrong with that is why.
    pub why: Option<&'static str>,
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
    /// Whether the path is that of one picture in a row, of which any may be shown.
    pub is_sequence: bool,
    /// The files its views are in, if each has one of its own, as Blender found them last.
    pub views: Vec<String>,
}

/// The nodes that show a picture, and the other one that isn't a pattern although it is called a
/// texture.
const PICTURES: [&str; 2] = ["ShaderNodeTexImage", "ShaderNodeTexEnvironment"];
const COORDINATES: &str = "ShaderNodeTexCoord";

/// Blender's numbers for the kinds of object that matter here, besides those that are kept.
const CURVE: i64 = 2;
const SURFACE: i64 = 3;
const LATTICE: i64 = 22;
/// How an object can hang on another: `PARSKEL`, `PARVERT1` and `PARVERT3`, and `PARBONE`.
const BY_SHAPE: i64 = 4;
const ON_POINTS: [i64; 2] = [5, 6];
const ON_BONE: i64 = 7;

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
                b"OB" => {
                    let object = self.object(item, &refer, &mut facts)?;
                    facts.objects.push(object);
                }
                b"ME" => {
                    let bytes = self.load(item.block)?;
                    if self.view(&self.blocks[item.block], &bytes)?.pointer("key") != 0 {
                        facts.doubt(Side::MeshShape, refer(item), RESHAPED);
                    }
                }
                b"CU" => {
                    let bytes = self.load(item.block)?;
                    let curve = self.view(&self.blocks[item.block], &bytes)?;
                    let is_path = curve.int("flag").unwrap_or(0) & IS_PATH != 0;
                    if is_path || curve.pointer("adt") != 0 {
                        facts.doubt(Side::CurvePath, refer(item), CARRIED);
                    }
                }
                b"AR" => self.armature(item, refer(item), &mut facts)?,
                b"AC" => self.action(item, &refer(item), &mut facts)?,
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
            let view = self.view(&self.blocks[at], &bytes)?;
            // Each kind of modifier has a struct of its own, which starts with what they share.
            next = view.inner("modifier").unwrap_or(view).pointer("next");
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
        // Since Blender 5 they are always on.
        if self.saved_by < (5, 0) && material.int("use_nodes") == Some(0) {
            let one = |name| {
                let number = material.floats(name).first().copied();
                number.filter(|number| number.is_finite())
            };
            if let [Some(red), Some(green), Some(blue)] = ["r", "g", "b"].map(one) {
                found.base_color = Some(vec![red, green, blue, 1.0]);
            }
            found.metallic = one("metallic");
            found.roughness = one("roughness");
            return Ok(found);
        }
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
        let mut views = Vec::new();
        let is_apart = image.int("flag").unwrap_or(0) & HAS_VIEWS != 0
            && image.int("views_format") == Some(EACH_ITS_OWN);
        if is_apart {
            for (_, structure, bytes) in self.all(&self.belongings(item)?, image.first("views"))? {
                let view = self.see(structure, &bytes)?;
                views.push(String::from_utf8_lossy(view.text("filepath")).into_owned());
            }
        }
        views.retain(|path| !path.is_empty());
        Ok(ImageFacts {
            item: named,
            filepath: String::from_utf8_lossy(image.text("name")).into_owned(),
            is_packed: image.pointer("packedfile") != 0 || image.first("packedfiles") != 0,
            has_file: source != GENERATED && source != VIEWER,
            tiles,
            is_sequence: source == SEQUENCE,
            views,
        })
    }

    fn object(
        &self,
        item: &Item,
        refer: &dyn Fn(&Item) -> ItemRef,
        facts: &mut Facts,
    ) -> Result<ObjectFacts> {
        let bytes = self.load(item.block)?;
        let object = self.view(&self.blocks[item.block], &bytes)?;
        let mine = self.belongings(item)?;
        let mut modifiers = Vec::new();
        for (_, structure, bytes) in self.all(&mine, object.first("modifiers"))? {
            let modifier = self.see(structure, &bytes)?;
            let modifier = modifier.inner("modifier").unwrap_or(modifier);
            modifiers.extend(modifier.int("type"));
        }
        let kind = object.int("type").unwrap_or(0);
        let mut place = Place {
            blend: self,
            mine: &mine,
            of: refer(item),
            refer,
            facts,
        };
        place.shape(&object, kind, modifiers.is_empty());
        place.parent(&object);
        place.moves(&object)?;
        Ok(ObjectFacts {
            item: refer(item),
            kind,
            modifiers,
            is_override: object.id()?.pointer("override_library") != 0,
        })
    }

    fn armature(&self, item: &Item, named: ItemRef, facts: &mut Facts) -> Result<()> {
        let bytes = self.load(item.block)?;
        let armature = self.view(&self.blocks[item.block], &bytes)?;
        if armature.pointer("adt") != 0 {
            facts.doubt(Side::Armature, named.clone(), SET_BY_ANIMATION);
        }
        let bone = self.dna.find("Bone");
        for block in &self.blocks[item.block + 1..item.end] {
            if Some(block.structure) == bone {
                let bytes = self.load_of(block)?;
                if self.view(block, &bytes)?.int("segments").unwrap_or(1) > 1 {
                    facts.doubt(Side::ArmatureBend, named, BENDS);
                    break;
                }
            }
        }
        Ok(())
    }

    fn action(&self, item: &Item, named: &ItemRef, facts: &mut Facts) -> Result<()> {
        let mine = self.belongings(item)?;
        let curve = self.dna.find("FCurve");
        for block in &self.blocks[item.block + 1..item.end] {
            if Some(block.structure) != curve {
                continue;
            }
            let bytes = self.load_of(block)?;
            let curve = self.view(block, &bytes)?;
            if let Some((is_bone, why)) = self.curve(&mine, &curve)? {
                let side = if is_bone {
                    Side::MovesBones
                } else {
                    Side::Moves
                };
                facts.doubt(side, named.clone(), why);
            }
        }
        Ok(())
    }

    /// Why an animation curve does something else in the copy than in Blender, if it does, and
    /// whether that is to bones.
    fn curve(&self, mine: &Belongings, curve: &View<'_>) -> Result<Option<(bool, &'static str)>> {
        if clean::is_off(curve) {
            return Ok(None);
        }
        let is_bone = match paths::leads(&self.path(mine, curve)?) {
            Leads::Elsewhere => return Ok(None),
            Leads::ToSetting(is_bone) => return Ok(Some((is_bone, SET_BY_ANIMATION))),
            Leads::ToPlace(is_bone) => is_bone,
        };
        // It is off in the copy too. But a constraint that plays the action goes by it in Blender.
        if clean::is_group_off(self, mine, curve)? {
            return Ok(Some((is_bone, CURVES)));
        }
        let modifiers = self.all(mine, curve.first("modifiers"))?;
        if let [(_, structure, bytes)] = &modifiers[..]
            && self.is_as_driven(mine, curve, &self.see(*structure, bytes)?)?
        {
            return Ok(None);
        }
        for (_, structure, bytes) in modifiers {
            let kind = self.see(structure, &bytes)?.int("type").unwrap_or(-1);
            if clean::curve_modifier(kind).is_none() {
                return Ok(Some((is_bone, CURVES)));
            }
        }
        Ok(None)
    }

    /// Whether the change to a driver's curve is the one that older Blenders gave each new driver:
    /// a formula that gives back what the driver says.
    fn is_as_driven(
        &self,
        mine: &Belongings,
        curve: &View<'_>,
        modifier: &View<'_>,
    ) -> Result<bool> {
        if curve.pointer("driver") == 0
            || curve.int("totvert") != Some(0)
            || modifier.int("type") != Some(GENERATOR)
        {
            return Ok(false);
        }
        let Some(&at) = mine.get(&modifier.pointer("data")) else {
            return Ok(false);
        };
        let bytes = self.load(at)?;
        let formula = self.view(&self.blocks[at], &bytes)?;
        let is_line = ["mode", "flag", "poly_order", "arraysize"].map(|name| formula.int(name))
            == [Some(0), Some(0), Some(1), Some(2)];
        let Some(&numbers) = mine.get(&formula.pointer("coefficients")) else {
            return Ok(false);
        };
        let numbers = self.load(numbers)?;
        let same = [0_f32.to_le_bytes(), 1_f32.to_le_bytes()].concat();
        Ok(is_line && numbers.starts_with(&same))
    }

    /// The path from its owner that something has, without its end mark.
    pub(super) fn path(&self, mine: &Belongings, of: &View<'_>) -> Result<Vec<u8>> {
        let Some(&at) = mine.get(&of.pointer("rna_path")) else {
            return Ok(Vec::new());
        };
        let mut path = self.load(at)?;
        path.truncate(up_to_end(&path).len());
        Ok(path)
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

/// Blender's numbers for a driver's variables that read something by its path: from what they name,
/// or from the scene that is shown (`DVAR_TYPE_SINGLE_PROP` and `DVAR_TYPE_CONTEXT_PROP`).
const FROM_PATH: i64 = 0;
const FROM_CONTEXT: i64 = 4;
/// Blender's mark on a constraint that follows a bone along its bend (`CONSTRAINT_BBONE_SHAPE`).
const ALONG_BEND: i64 = 1 << 10;
/// Blender's number for a driver with an expression (`DRIVER_TYPE_PYTHON`).
const SCRIPTED: i64 = 1;
/// Blender's number for a change to a curve that is a formula (`FMODIFIER_TYPE_GENERATOR`).
const GENERATOR: i64 = 1;
/// Blender's mark on an NLA track that is switched off (`NLATRACK_MUTED`).
const MUTED: i64 = 4;
/// Blender's mark on a text that is to run when its file is opened (`TXT_ISSCRIPT`).
const RUNS_ON_OPENING: i64 = 16;

/// Blender's mark on an NLA track that plays alone (`NLATRACK_SOLO`), and those on an object's
/// animation when one does, and while a strip is being changed (`ADT_NLA_SOLO_TRACK` and
/// `ADT_NLA_EDIT_ON`).
const SOLO: i64 = 8;
const HAS_SOLO: i64 = 1;
const IN_A_STRIP: i64 = 4;

const BENDS: &str = "one of its constraints follows a bone that can bend";
const CURVES: &str = "its animation is changed in a way that isn't read";
const SET_BY_ANIMATION: &str = "its animation changes a setting that isn't read";
const RESHAPED: &str = "it hangs on a point of an object whose final shape isn't read";
const CARRIED: &str = "it hangs on a curve, which can carry it along";
const ON_ITS_POINTS: &str = "one of its constraints follows some points of an object";

/// Blender's numbers for where a picture comes from.
const SEQUENCE: i64 = 2;
const GENERATED: i64 = 4;
const VIEWER: i64 = 5;
const TILED: i64 = 6;
/// Blender's mark on a picture with more than one view, such as one for each eye (`IMA_USE_VIEWS`),
/// and its number for views that are each in a file of their own (`R_IMF_VIEWS_INDIVIDUAL`).
const HAS_VIEWS: i64 = 1 << 14;
const EACH_ITS_OWN: i64 = 0;
/// Blender's mark on a curve that carries along what hangs on it (`CU_PATH`).
const IS_PATH: i64 = 1 << 3;

impl Facts {
    fn doubt(&mut self, side: Side, item: ItemRef, why: &'static str) {
        self.doubts.push((Part { side, item }, why));
    }
}

/// Finds what decides an object's place.
struct Place<'a> {
    blend: &'a Blend<'a>,
    mine: &'a Belongings,
    of: ItemRef,
    refer: &'a dyn Fn(&Item) -> ItemRef,
    facts: &'a mut Facts,
}

impl Place<'_> {
    fn doubt(&mut self, side: Side, why: &'static str) {
        self.facts.doubt(side, self.of.clone(), why);
    }

    /// Notes that one of its sides leans on that side of what is at the address.
    fn lean(&mut self, what: Side, side: Side, on: u64, why: Option<&'static str>) {
        let Some(on) = self.blend.at(on) else {
            return;
        };
        let kind = match side {
            Side::MeshShape => b"ME",
            Side::CurvePath => b"CU",
            Side::ArmatureBend | Side::Armature => b"AR",
            Side::Moves | Side::MovesBones => b"AC",
            _ => b"OB",
        };
        if on.code != *kind {
            return;
        }
        let part = |side, item| Part { side, item };
        self.facts.leans.push(Lean {
            what: part(what, self.of.clone()),
            on: part(side, (self.refer)(on)),
            why,
        });
    }

    /// What its points and its bones depend on.
    fn shape(&mut self, object: &View<'_>, kind: i64, is_plain: bool) {
        let data = object.pointer("data");
        match kind {
            clean::MESH => {
                self.doubt(Side::Points, ON_ITS_POINTS);
                let by_shape = object.int("partype").unwrap_or(0) & 0xf == BY_SHAPE;
                if !is_plain || by_shape {
                    self.doubt(Side::Shape, RESHAPED);
                }
                self.lean(Side::Shape, Side::MeshShape, data, Some(RESHAPED));
            }
            clean::ARMATURE => {
                self.lean(Side::Bend, Side::ArmatureBend, data, Some(BENDS));
                self.lean(Side::Bones, Side::Armature, data, Some(SET_BY_ANIMATION));
                self.facts.leans.push(Lean {
                    what: Part {
                        side: Side::Bones,
                        item: self.of.clone(),
                    },
                    on: Part {
                        side: Side::Place,
                        item: self.of.clone(),
                    },
                    why: None,
                });
            }
            LATTICE => {
                self.doubt(Side::Points, ON_ITS_POINTS);
                self.doubt(Side::Shape, RESHAPED);
            }
            CURVE | SURFACE => {
                self.doubt(Side::Shape, RESHAPED);
                self.lean(Side::Path, Side::CurvePath, data, Some(CARRIED));
            }
            _ => {}
        }
    }

    /// What its parent has to do with its place.
    fn parent(&mut self, object: &View<'_>) {
        let parent = object.pointer("parent");
        let how = object.int("partype").unwrap_or(0) & 0xf;
        self.lean(Side::Place, Side::Path, parent, Some(CARRIED));
        if ON_POINTS.contains(&how) {
            self.lean(Side::Place, Side::Shape, parent, Some(RESHAPED));
        }
        let on = if how == ON_BONE {
            Side::Bones
        } else {
            Side::Place
        };
        self.lean(Side::Place, on, parent, None);
    }

    /// What else moves it.
    fn moves(&mut self, object: &View<'_>) -> Result<()> {
        let blend = self.blend;
        if let Some(&at) = self.mine.get(&object.pointer("rigidbody_object")) {
            let bytes = blend.load(at)?;
            if blend.view(&blend.blocks[at], &bytes)?.int("type") == Some(0) {
                self.doubt(Side::Place, "a physics simulation moves it");
            }
        }
        self.constraints(Side::Place, object.first("constraints"))?;
        if let Some(&at) = self.mine.get(&object.pointer("pose")) {
            let bytes = blend.load(at)?;
            let pose = blend.view(&blend.blocks[at], &bytes)?;
            if pose.int("iksolver").unwrap_or(0) != 0 {
                self.doubt(Side::Bones, "its bones are placed by the iTaSC solver");
            }
            for (_, structure, bytes) in blend.all(self.mine, pose.first("chanbase"))? {
                let bone = blend.see(structure, &bytes)?;
                self.constraints(Side::Bones, bone.first("constraints"))?;
            }
        }
        if let Some(&at) = self.mine.get(&object.pointer("adt")) {
            let bytes = blend.load(at)?;
            self.animation(&blend.view(&blend.blocks[at], &bytes)?)?;
        }
        Ok(())
    }

    fn animation(&mut self, animation: &View<'_>) -> Result<()> {
        let blend = self.blend;
        let marks = animation.int("flag").unwrap_or(0);
        for (_, structure, bytes) in blend.all(self.mine, animation.first("nla_tracks"))? {
            // Actions that are only put aside are in muted ones.
            let track = blend.see(structure, &bytes)?.int("flag").unwrap_or(0);
            if track & MUTED == 0 || track & SOLO != 0 || marks & (HAS_SOLO | IN_A_STRIP) != 0 {
                for side in [Side::Place, Side::Bones] {
                    self.doubt(side, "its animation is mixed from NLA tracks");
                }
            }
        }
        let action = animation.pointer("action");
        self.lean(Side::Place, Side::Moves, action, Some(CURVES));
        self.lean(Side::Bones, Side::MovesBones, action, Some(CURVES));
        for (_, structure, bytes) in blend.all(self.mine, animation.first("drivers"))? {
            let curve = blend.see(structure, &bytes)?;
            if let Some((is_bone, why)) = blend.curve(self.mine, &curve)? {
                self.doubt(if is_bone { Side::Bones } else { Side::Place }, why);
            }
            if let Leads::ToPlace(is_bone) = paths::leads(&blend.path(self.mine, &curve)?)
                && !clean::is_off(&curve)
                && !clean::is_group_off(blend, self.mine, &curve)?
            {
                self.driver(if is_bone { Side::Bones } else { Side::Place }, &curve)?;
            }
        }
        Ok(())
    }

    /// What the constraints of the object or of one of its bones have to do with where that is.
    fn constraints(&mut self, what: Side, first: u64) -> Result<()> {
        let blend = self.blend;
        for (_, structure, bytes) in blend.all(self.mine, first)? {
            let constraint = blend.see(structure, &bytes)?;
            if clean::constraint(constraint.int("type").unwrap_or(-1)).is_none() {
                self.doubt(
                    what,
                    "one of its constraints depends on something that isn't read",
                );
            }
            let along = constraint.int("flag").unwrap_or(0) & ALONG_BEND != 0;
            self.target(
                what,
                &constraint,
                ["space_object", "space_subtarget"],
                false,
            );
            let Some(&at) = self.mine.get(&constraint.pointer("data")) else {
                continue;
            };
            let bytes = blend.load(at)?;
            let own = blend.view(&blend.blocks[at], &bytes)?;
            self.target(what, &own, ["tar", "subtarget"], along);
            self.target(what, &own, ["poletar", "polesubtarget"], along);
            let action = own.pointer("act");
            for side in [Side::Moves, Side::MovesBones] {
                self.lean(what, side, action, Some(CURVES));
            }
            // An armature constraint takes them all, and follows them along their bend.
            for (_, structure, bytes) in blend.all(self.mine, own.first("targets"))? {
                let target = blend.see(structure, &bytes)?;
                self.target(what, &target, ["tar", "subtarget"], true);
            }
        }
        Ok(())
    }

    fn target(&mut self, what: Side, view: &View<'_>, [on, part]: [&str; 2], along: bool) {
        let on = view.pointer(on);
        let is_whole = view.text(part).is_empty();
        self.lean(
            what,
            if is_whole { Side::Place } else { Side::Bones },
            on,
            None,
        );
        if !is_whole {
            // It names bones, or a group of points.
            self.lean(what, Side::Place, on, None);
            self.lean(what, Side::Points, on, Some(ON_ITS_POINTS));
            if along {
                self.lean(what, Side::Bend, on, Some(BENDS));
            }
        }
    }

    /// What a driver works its value out from.
    fn driver(&mut self, what: Side, curve: &View<'_>) -> Result<()> {
        let blend = self.blend;
        let Some(&at) = self.mine.get(&curve.pointer("driver")) else {
            return Ok(());
        };
        let bytes = blend.load(at)?;
        let driver = blend.view(&blend.blocks[at], &bytes)?;
        if is_script(&driver) {
            self.doubt(what, "a script moves it, which isn't run");
        }
        for (_, structure, bytes) in blend.all(self.mine, driver.first("variables"))? {
            let variable = blend.see(structure, &bytes)?;
            let used = usize::try_from(variable.int("num_targets").unwrap_or(0)).unwrap_or(0);
            for target in variable.inners("targets").into_iter().take(used) {
                let on = target.pointer("id");
                let path = blend.path(self.mine, &target)?;
                let is_bone = !target.text("pchan_name").is_empty() || path.starts_with(b"pose");
                self.lean(
                    what,
                    if is_bone { Side::Bones } else { Side::Place },
                    on,
                    None,
                );
                let is_kept = match (variable.int("type"), blend.at(on)) {
                    (Some(FROM_CONTEXT), _) => paths::is_frame(&path),
                    (_, None) => on == 0,
                    (Some(FROM_PATH), Some(on)) if on.code == *b"SC" => paths::is_frame(&path),
                    (Some(FROM_PATH), Some(on)) => on.code == *b"OB" && paths::is_place(&path),
                    (_, Some(on)) => on.code == *b"OB",
                };
                if !is_kept {
                    self.doubt(what, "a driver moves it by something that isn't read");
                }
            }
        }
        Ok(())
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
