//! The file's outer shape: the `.glb` container, and the JSON that describes the model.

use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;

use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::error::{ReadError, broken, quoted};
use crate::model::{Item, ItemKind, LeftOutList};

const MAGIC: &[u8] = b"glTF";
const JSON_CHUNK: u32 = 0x4E4F_534A;
const BIN_CHUNK: u32 = 0x004E_4942;
/// A few bytes of JSON can become a few hundred in memory, so the description has its own limits.
const MAX_JSON_BYTES: usize = 16 * 1024 * 1024;
const MAX_LIST: usize = 65_536;
/// Every entry in the list of what's left out repeats a name, so names can't be endless either.
const MAX_NAME_BYTES: usize = 4096;

/// Extensions a file may insist on that change only things this reader lists as left out. Any
/// other one may change the geometry itself, so the file is refused.
fn is_only_listed(extension: &str) -> bool {
    extension.starts_with("KHR_materials_")
        || matches!(
            extension,
            "KHR_lights_punctual"
                | "KHR_texture_transform"
                | "KHR_texture_basisu"
                | "EXT_texture_webp"
        )
}

pub(crate) type Extensions = BTreeMap<String, IgnoredAny>;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Gltf {
    pub asset: Asset,
    #[serde(default)]
    pub extensions_required: Capped<String>,
    pub scene: Option<usize>,
    #[serde(default)]
    pub scenes: Capped<Scene>,
    #[serde(default)]
    pub nodes: Capped<Node>,
    #[serde(default)]
    pub meshes: Capped<Mesh>,
    #[serde(default)]
    pub materials: Capped<Material>,
    #[serde(default)]
    pub textures: Capped<Texture>,
    #[serde(default)]
    pub images: Capped<Image>,
    #[serde(default)]
    pub samplers: Capped<Sampler>,
    #[serde(default)]
    pub animations: Capped<Named>,
    #[serde(default)]
    pub accessors: Capped<Accessor>,
    #[serde(default)]
    pub buffer_views: Capped<BufferView>,
    #[serde(default)]
    pub buffers: Capped<Buffer>,
    #[serde(default)]
    pub extensions: Extensions,
    pub extras: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Asset {
    pub version: String,
    pub min_version: Option<String>,
    pub generator: Option<String>,
    pub extras: Option<IgnoredAny>,
}

#[derive(Deserialize)]
pub(crate) struct Scene {
    pub name: Option<String>,
    #[serde(default)]
    pub extensions: Extensions,
    pub extras: Option<IgnoredAny>,
    #[serde(default)]
    pub nodes: Vec<usize>,
}

#[derive(Deserialize)]
pub(crate) struct Named {
    pub name: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct Node {
    pub name: Option<String>,
    #[serde(default)]
    pub children: Vec<usize>,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
    pub camera: Option<usize>,
    pub matrix: Option<[f64; 16]>,
    pub translation: Option<[f64; 3]>,
    pub rotation: Option<[f64; 4]>,
    pub scale: Option<[f64; 3]>,
    #[serde(default)]
    pub extensions: Extensions,
    pub extras: Option<IgnoredAny>,
}

#[derive(Deserialize)]
pub(crate) struct Mesh {
    pub name: Option<String>,
    pub primitives: Vec<Primitive>,
    #[serde(default)]
    pub extensions: Extensions,
    #[serde(default)]
    pub extras: MeshExtras,
}

#[derive(Deserialize)]
pub(crate) struct Primitive {
    pub attributes: BTreeMap<String, usize>,
    pub indices: Option<usize>,
    pub material: Option<usize>,
    pub mode: Option<u32>,
    #[serde(default)]
    pub targets: Vec<IgnoredAny>,
    #[serde(default)]
    pub extensions: Extensions,
    pub extras: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Material {
    pub name: Option<String>,
    #[serde(default)]
    pub pbr_metallic_roughness: Pbr,
    pub normal_texture: Option<TextureUse>,
    pub occlusion_texture: Option<TextureUse>,
    pub emissive_texture: Option<TextureUse>,
    pub emissive_factor: Option<[f64; 3]>,
    pub alpha_mode: Option<String>,
    pub alpha_cutoff: Option<f64>,
    #[serde(default)]
    pub double_sided: bool,
    #[serde(default)]
    pub extensions: Extensions,
    pub extras: Option<IgnoredAny>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Pbr {
    pub base_color_factor: Option<[f64; 4]>,
    pub metallic_factor: Option<f64>,
    pub roughness_factor: Option<f64>,
    pub base_color_texture: Option<TextureUse>,
    pub metallic_roughness_texture: Option<TextureUse>,
    #[serde(default)]
    pub extensions: Extensions,
    pub extras: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TextureUse {
    pub index: usize,
    #[serde(default)]
    pub tex_coord: i64, // Blender writes -1 for a mesh with no UV map.
    pub scale: Option<f64>,
    #[serde(default)]
    pub extensions: Extensions,
}

#[derive(Deserialize)]
pub(crate) struct Texture {
    pub source: Option<usize>,
    pub sampler: Option<usize>,
    #[serde(default)]
    pub extensions: Extensions,
    pub extras: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Sampler {
    pub wrap_s: Option<u32>,
    pub wrap_t: Option<u32>,
    pub mag_filter: Option<u32>,
    #[serde(default)]
    pub extensions: Extensions,
    pub extras: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Image {
    pub name: Option<String>,
    pub uri: Option<String>,
    pub buffer_view: Option<usize>,
    #[serde(default)]
    pub extensions: Extensions,
    pub extras: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Accessor {
    pub buffer_view: Option<usize>,
    #[serde(default)]
    pub byte_offset: u64,
    pub component_type: u32,
    pub count: u64,
    #[serde(rename = "type")]
    pub shape: String,
    #[serde(default)]
    pub normalized: bool,
    pub sparse: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BufferView {
    pub buffer: usize,
    #[serde(default)]
    pub byte_offset: u64,
    pub byte_length: u64,
    pub byte_stride: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Buffer {
    pub byte_length: u64,
    pub uri: Option<IgnoredAny>,
}

/// Whether a mesh has custom properties, apart from the names of its shape keys: Blender stores
/// those the same way.
#[derive(Default)]
pub(crate) struct MeshExtras {
    pub custom: bool,
}

impl<'de> Deserialize<'de> for MeshExtras {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Keys;

        impl<'de> Visitor<'de> for Keys {
            type Value = MeshExtras;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("custom properties")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<MeshExtras, A::Error> {
                let mut custom = false;
                while let Some((key, IgnoredAny)) = map.next_entry::<String, IgnoredAny>()? {
                    custom |= key != "targetNames";
                }
                Ok(MeshExtras { custom })
            }

            // The format allows any JSON here, though it recommends an object.
            fn visit_seq<A: SeqAccess<'de>>(self, items: A) -> Result<MeshExtras, A::Error> {
                IgnoredAny.visit_seq(items)?;
                Ok(MeshExtras { custom: true })
            }

            fn visit_unit<E>(self) -> Result<MeshExtras, E> {
                Ok(MeshExtras { custom: false })
            }

            fn visit_bool<E>(self, _: bool) -> Result<MeshExtras, E> {
                Ok(MeshExtras { custom: true })
            }

            fn visit_i64<E>(self, _: i64) -> Result<MeshExtras, E> {
                Ok(MeshExtras { custom: true })
            }

            fn visit_u64<E>(self, _: u64) -> Result<MeshExtras, E> {
                Ok(MeshExtras { custom: true })
            }

            fn visit_f64<E>(self, _: f64) -> Result<MeshExtras, E> {
                Ok(MeshExtras { custom: true })
            }

            fn visit_str<E>(self, _: &str) -> Result<MeshExtras, E> {
                Ok(MeshExtras { custom: true })
            }
        }

        from.deserialize_any(Keys)
    }
}

/// A list that refuses to grow past [`MAX_LIST`], so a small file can't fill the memory.
pub(crate) struct Capped<T>(Vec<T>);

impl<T> Default for Capped<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> std::ops::Deref for Capped<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.0
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Capped<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Items<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for Items<T> {
            type Value = Vec<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "a list of at most {MAX_LIST} items")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Vec<T>, A::Error> {
                let mut list = Vec::new();
                while let Some(item) = items.next_element()? {
                    if list.len() == MAX_LIST {
                        return Err(serde::de::Error::invalid_length(MAX_LIST + 1, &self));
                    }
                    list.push(item);
                }
                Ok(list)
            }
        }

        from.deserialize_seq(Items(PhantomData)).map(Capped)
    }
}

/// Whether a `.glb` names anything outside it: a `uri` anywhere in its description, which is how the
/// format writes every link. [`crate::read_bytes`] follows none and lists only those it comes across,
/// not one beside a picture's own data or inside an extension. Also true if nobody can tell.
pub fn has_link(bytes: &[u8]) -> bool {
    let json = bytes.get(12..).and_then(|rest| chunk(rest).ok());
    let links = json.and_then(|(_, json, _)| serde_json::from_slice::<Links>(json).ok());
    links.is_none_or(|links| links.0)
}

/// Whether there is a `uri` anywhere in a JSON value.
struct Links(bool);

impl<'de> Deserialize<'de> for Links {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Any;

        impl<'de> Visitor<'de> for Any {
            type Value = Links;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any value")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Links, A::Error> {
                let mut found = false;
                while let Some(key) = map.next_key::<String>()? {
                    found |= key == "uri";
                    found |= map.next_value::<Links>()?.0;
                }
                Ok(Links(found))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Links, A::Error> {
                let mut found = false;
                while let Some(item) = items.next_element::<Links>()? {
                    found |= item.0;
                }
                Ok(Links(found))
            }

            fn visit_bool<E>(self, _: bool) -> Result<Links, E> {
                Ok(Links(false))
            }

            fn visit_i64<E>(self, _: i64) -> Result<Links, E> {
                Ok(Links(false))
            }

            fn visit_u64<E>(self, _: u64) -> Result<Links, E> {
                Ok(Links(false))
            }

            fn visit_f64<E>(self, _: f64) -> Result<Links, E> {
                Ok(Links(false))
            }

            fn visit_str<E>(self, _: &str) -> Result<Links, E> {
                Ok(Links(false))
            }

            fn visit_unit<E>(self) -> Result<Links, E> {
                Ok(Links(false))
            }
        }

        from.deserialize_any(Any)
    }
}

/// Splits the container and reads the description. Returns it with the file's binary part.
pub(crate) fn open(bytes: &[u8]) -> Result<(Gltf, &[u8]), ReadError> {
    let not_glb = |why: &str| Err(ReadError::NotGlb(why.into()));
    if !bytes.starts_with(MAGIC) {
        return not_glb("it doesn't start like one");
    }
    if word(bytes, 4) != Some(2) {
        return not_glb("it is a different version of the format");
    }
    if word(bytes, 8).map(u64::from) != Some(bytes.len() as u64) {
        return broken("its length isn't the one it gives, so it may be cut off");
    }

    let (kind, json, rest) = chunk(&bytes[12..])?;
    if kind != JSON_CHUNK {
        return broken("it doesn't begin with a description of the model");
    }
    if json.len() > MAX_JSON_BYTES {
        return Err(ReadError::TooMuch(format!(
            "its description is over {} MB",
            MAX_JSON_BYTES / (1024 * 1024)
        )));
    }
    let mut data: &[u8] = &[];
    let mut rest = rest;
    let mut first = true;
    // Chunks after the first two are extensions, which readers have to skip.
    while !rest.is_empty() {
        let (kind, body, after) = chunk(rest)?;
        if first && kind == BIN_CHUNK {
            data = body;
        }
        first = false;
        rest = after;
    }

    let file: Gltf = serde_json::from_slice(json).map_err(|e| {
        // The parser's message can repeat text from the file.
        ReadError::Broken(format!(
            "its description can't be understood ({})",
            quoted(&e.to_string())
        ))
    })?;
    check_version(&file.asset)?;
    if let Some(name) = file.extensions_required.iter().find(|e| !is_only_listed(e)) {
        return Err(ReadError::Unsupported(format!(
            "it needs the extension {}; export it again without that (mesh compression, for example)",
            quoted(name)
        )));
    }
    check_names(&file)?;
    let data = check_buffers(&file, data)?;
    Ok((file, data))
}

fn check_names(file: &Gltf) -> Result<(), ReadError> {
    let names = (file.nodes.iter().map(|n| &n.name))
        .chain(file.meshes.iter().map(|m| &m.name))
        .chain(file.materials.iter().map(|m| &m.name))
        .chain(file.images.iter().map(|i| &i.name))
        .chain(file.animations.iter().map(|a| &a.name))
        .chain(file.scenes.iter().map(|s| &s.name));
    match names.flatten().find(|name| name.len() > MAX_NAME_BYTES) {
        Some(name) => Err(ReadError::TooMuch(format!(
            "the name {} is over {MAX_NAME_BYTES} bytes long",
            quoted(name)
        ))),
        None => Ok(()),
    }
}

fn check_version(asset: &Asset) -> Result<(), ReadError> {
    let newer = asset.min_version.as_ref().is_some_and(|v| v != "2.0");
    if newer || !asset.version.starts_with("2.") {
        return Err(ReadError::NotGlb(
            "it is a different version of the format".into(),
        ));
    }
    Ok(())
}

/// A `.glb` has one buffer of its own. Data anywhere else is a link, which is never followed.
fn check_buffers<'a>(file: &Gltf, data: &'a [u8]) -> Result<&'a [u8], ReadError> {
    if file.buffers.iter().any(|b| b.uri.is_some()) || file.buffers.len() > 1 {
        return Err(ReadError::Unsupported(
            "part of its data is outside it, and links are never followed; export it as one .glb"
                .into(),
        ));
    }
    let Some(buffer) = file.buffers.first() else {
        return Ok(&[]);
    };
    match usize::try_from(buffer.byte_length)
        .ok()
        .and_then(|length| data.get(..length))
    {
        Some(data) => Ok(data),
        None => broken("it says it holds more data than it does"),
    }
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(four.try_into().ok()?))
}

/// The chunk at the start of `bytes`: its kind, what it holds, and what comes after it.
fn chunk(bytes: &[u8]) -> Result<(u32, &[u8], &[u8]), ReadError> {
    let parts = || {
        let length = usize::try_from(word(bytes, 0)?).ok()?;
        let kind = word(bytes, 4)?;
        let end = length.checked_add(8)?;
        Some((kind, bytes.get(8..end)?, bytes.get(end..)?))
    };
    parts().map_or_else(|| broken("one of its sections runs past its end"), Ok)
}

/// A thing's name in the file, or a made-up one that says it has none.
pub(crate) fn name_of(name: Option<&String>, kind: &str, index: usize) -> String {
    match name {
        Some(name) if !name.is_empty() => name.clone(),
        _ => format!("Unnamed {kind} {index}"),
    }
}

/// Lists extensions and custom properties, which this reader knows only by name.
pub(crate) fn list_extras(
    item: Item<'_>,
    extensions: &Extensions,
    custom_properties: bool,
    left_out: &mut LeftOutList,
) -> Result<(), ReadError> {
    for extension in extensions.keys() {
        let what = match extension.as_str() {
            "KHR_lights_punctual" => "its light".to_owned(),
            other => format!("what the extension {} adds", quoted(other)),
        };
        left_out.not_carried(item, what)?;
    }
    if custom_properties {
        left_out.not_carried(item, "its custom properties")?;
    }
    Ok(())
}

/// Lists what belongs to the file or to the scenes themselves.
pub(crate) fn list_file_extras(file: &Gltf, left_out: &mut LeftOutList) -> Result<(), ReadError> {
    let mut extensions = file.extensions.clone();
    // The lights themselves. Each is listed with the object that holds it.
    extensions.remove("KHR_lights_punctual");
    let custom = file.extras.is_some() || file.asset.extras.is_some();
    let item = Item {
        kind: ItemKind::File,
        index: 0,
        name: "",
    };
    list_extras(item, &extensions, custom, left_out)?;
    for (index, scene) in file.scenes.iter().enumerate() {
        let name = name_of(scene.name.as_ref(), "scene", index);
        let item = Item {
            kind: ItemKind::Scene,
            index,
            name: &name,
        };
        list_extras(item, &scene.extensions, scene.extras.is_some(), left_out)?;
    }
    Ok(())
}
