//! Materials: color, roughness, metalness and normal map, and a list of the rest.

use crate::error::{ReadError, broken, quoted};
use crate::gltf::{self, Gltf, TextureUse, list_extras, name_of};
use crate::model::{Alpha, Item, ItemKind, LeftOutList, Material};

const REPEAT: u32 = 10497;
const NEAREST: u32 = 9728;

pub(crate) fn read_all(
    file: &Gltf,
    images: &[Option<usize>],
    left_out: &mut LeftOutList,
) -> Result<Vec<Material>, ReadError> {
    let materials = file.materials.iter().enumerate();
    materials
        .map(|(index, material)| read(file, images, index, material, left_out))
        .collect()
}

fn read(
    file: &Gltf,
    images: &[Option<usize>],
    index: usize,
    material: &gltf::Material,
    left_out: &mut LeftOutList,
) -> Result<Material, ReadError> {
    let name = name_of(material.name.as_ref(), "material", index);
    let label = format!("material {}", quoted(&name));
    let pbr = &material.pbr_metallic_roughness;
    let color = pbr.base_color_factor.unwrap_or([1.0; 4]);
    let metallic = pbr.metallic_factor.unwrap_or(1.0);
    let roughness = pbr.roughness_factor.unwrap_or(1.0);
    let in_range = |n: &f64| (0.0..=1.0).contains(n);
    if !color.iter().chain([&metallic, &roughness]).all(in_range) {
        return broken(format!("{label} has a number that isn't between 0 and 1"));
    }
    let alpha = match material.alpha_mode.as_deref() {
        None | Some("OPAQUE") => Alpha::Ignored,
        Some("MASK") => Alpha::Cutoff(material.alpha_cutoff.unwrap_or(0.5)),
        Some("BLEND") => Alpha::Blended,
        Some(other) => {
            let other = quoted(other);
            return broken(format!("{label} has an unknown alpha mode, {other}"));
        }
    };

    let item = Item {
        kind: ItemKind::Material,
        index,
        name: &name,
    };
    let mut lost = |detail: String| left_out.not_carried(item, detail);
    let mut image = |texture: Option<&TextureUse>, map: &str| {
        find_image(file, images, texture, map, &label, &mut lost)
    };
    let color_image = image(pbr.base_color_texture.as_ref(), "color map")?;
    let metallic_roughness_image = image(
        pbr.metallic_roughness_texture.as_ref(),
        "roughness and metalness map",
    )?;
    let normal_image = image(material.normal_texture.as_ref(), "normal map")?;
    if let Some(scale) = material.normal_texture.as_ref().and_then(|t| t.scale)
        && scale != 1.0
    {
        lost(format!("the strength of its normal map ({scale})"))?;
    }
    let maps = [
        (color_image, &pbr.base_color_texture),
        (metallic_roughness_image, &pbr.metallic_roughness_texture),
        (normal_image, &material.normal_texture),
    ];
    let mut hard_edges = (maps.iter())
        .filter(|(image, _)| image.is_some())
        .filter_map(|(_, map)| map.as_ref().map(|map| is_pixelated(file, map)));
    let pixelated = hard_edges.next().unwrap_or(false);
    if hard_edges.any(|other| other != pixelated) {
        lost("that some of its images are pixelated and others smooth".into())?;
    }
    if material.occlusion_texture.is_some() {
        lost("its ambient occlusion map".into())?;
    }
    let glows = material.emissive_factor.is_some_and(|f| f != [0.0; 3]);
    if glows || material.emissive_texture.is_some() {
        lost("its glow (emission)".into())?;
    }
    let mut extensions = material.extensions.clone();
    extensions.extend(pbr.extensions.clone());
    let custom = material.extras.is_some() || pbr.extras.is_some();
    list_extras(item, &extensions, custom, left_out)?;
    Ok(Material {
        name,
        color,
        metallic,
        roughness,
        color_image,
        metallic_roughness_image,
        normal_image,
        pixelated,
        alpha,
        double_sided: material.double_sided,
    })
}

fn is_pixelated(file: &Gltf, map: &TextureUse) -> bool {
    let sampler = file.textures.get(map.index).and_then(|t| t.sampler);
    let sampler = sampler.and_then(|s| file.samplers.get(s));
    sampler.is_some_and(|s| s.mag_filter == Some(NEAREST))
}

/// The image a map uses, if it can be carried over. Lists it as lost if not, along with anything
/// else about the map that can't be.
fn find_image(
    file: &Gltf,
    images: &[Option<usize>],
    map: Option<&TextureUse>,
    what: &str,
    label: &str,
    lost: &mut impl FnMut(String) -> Result<(), ReadError>,
) -> Result<Option<usize>, ReadError> {
    let Some(map) = map else {
        return Ok(None);
    };
    let Some(texture) = file.textures.get(map.index) else {
        return broken(format!("{label} uses a texture the file doesn't have"));
    };
    let wraps = match texture.sampler.map(|s| file.samplers.get(s)) {
        Some(None) => {
            return broken(format!("{label} uses a sampler the file doesn't have"));
        }
        Some(Some(sampler)) => [sampler.wrap_s, sampler.wrap_t],
        None => [None, None],
    };
    let image = match texture.source.map(|s| images.get(s)) {
        Some(None) => return broken(format!("{label} uses an image the file doesn't have")),
        Some(Some(image)) => *image,
        None => None,
    };
    for extension in texture.extensions.keys() {
        let extension = quoted(extension);
        lost(format!("what the extension {extension} adds to its {what}"))?;
    }
    if texture.extras.is_some() {
        lost(format!("the custom properties of its {what}"))?;
    }
    if let Some(sampler) = texture.sampler.and_then(|s| file.samplers.get(s)) {
        for extension in sampler.extensions.keys() {
            let extension = quoted(extension);
            lost(format!(
                "what the extension {extension} adds to how its {what} is shown"
            ))?;
        }
        if sampler.extras.is_some() {
            lost(format!("the custom properties of how its {what} is shown"))?;
        }
    }
    if image.is_none() {
        lost(format!("its {what}, because the image can't be read"))?;
        return Ok(None);
    }
    if map.tex_coord < 0 {
        lost(format!(
            "its {what}, because there is no UV map to place it"
        ))?;
        return Ok(None);
    }
    if map.tex_coord != 0 {
        // On the first UV map the image would land in the wrong place.
        lost(format!("its {what}, because it uses an extra UV map"))?;
        return Ok(None);
    }
    if wraps.iter().flatten().any(|wrap| *wrap != REPEAT) {
        lost(format!("how its {what} stops or mirrors at the edges"))?;
    }
    for extension in map.extensions.keys() {
        lost(match extension.as_str() {
            "KHR_texture_transform" => format!("how its {what} is moved, turned or scaled"),
            other => format!("what the extension {} adds to its {what}", quoted(other)),
        })?;
    }
    Ok(image)
}
