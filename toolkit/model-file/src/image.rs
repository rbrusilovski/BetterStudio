//! Images: found, recognised and measured, but not decoded.

use crate::MAX_IMAGE_SIDE;
use crate::buffer::view;
use crate::error::{ReadError, quoted};
use crate::gltf::{Gltf, name_of};
use crate::model::{Image, ImageFormat, ItemKind, LeftOut};

/// The images that could be read and, for each image of the file, its place among them.
pub(crate) type Images = (Vec<Image>, Vec<Option<usize>>);

pub(crate) fn read_all(
    file: &Gltf,
    data: &[u8],
    left_out: &mut Vec<LeftOut>,
) -> Result<Images, ReadError> {
    let mut images = Vec::new();
    let mut places = Vec::new();
    let mut total = 0_usize;
    for (index, image) in file.images.iter().enumerate() {
        let name = name_of(image.name.as_ref(), "image", index);
        let mut lost = |why: &str| {
            left_out.push(LeftOut::not_carried(ItemKind::Image, &name, why));
            places.push(None);
        };
        let Some(view_index) = image.buffer_view else {
            lost(match &image.uri {
                Some(uri) if uri.starts_with("data:") => {
                    "it is stored as text, which this reader doesn't take"
                }
                Some(_) => "it is a link to somewhere else, and links are never followed",
                None => "it is missing from the file",
            });
            continue;
        };
        let bytes = view(file, data, view_index, &format!("image {}", quoted(&name)))?;
        // Images can share the same bytes, so the size of the file alone doesn't limit this.
        total = total.saturating_add(bytes.len());
        if total > data.len() {
            return Err(ReadError::TooMuch(
                "its images are bigger together than the file".into(),
            ));
        }
        let Some((format, width, height)) = png(bytes)
            .map(|(w, h)| (ImageFormat::Png, w, h))
            .or_else(|| jpeg(bytes).map(|(w, h)| (ImageFormat::Jpeg, w, h)))
        else {
            lost("it is cut off, or not a PNG or JPEG");
            continue;
        };
        if width.max(height) > MAX_IMAGE_SIDE {
            left_out.push(LeftOut::wont_fit(
                ItemKind::Image,
                &name,
                format!(
                    "it is {width} by {height} pixels, and Studio takes at most {MAX_IMAGE_SIDE} by {MAX_IMAGE_SIDE}"
                ),
            ));
        }
        places.push(Some(images.len()));
        images.push(Image {
            name,
            format,
            width,
            height,
            data: bytes.to_vec(),
        });
    }
    Ok((images, places))
}

/// A PNG's width and height, if every chunk up to its last one is there.
fn png(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut rest = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let word = |b: &[u8]| Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?));
    let mut size = None;
    loop {
        let length = usize::try_from(word(rest)?).ok()?;
        let kind = rest.get(4..8)?;
        let body = rest.get(8..length.checked_add(8)?)?;
        if size.is_none() {
            if kind != b"IHDR" || length != 13 {
                return None;
            }
            size = Some((word(body)?, word(&body[4..])?));
        }
        rest = rest.get(length.checked_add(12)?..)?;
        if kind == b"IEND" {
            return size.filter(|(w, h)| *w > 0 && *h > 0);
        }
    }
}

/// A JPEG's width and height, if its frame header and end are there.
fn jpeg(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut rest = bytes.strip_prefix(b"\xff\xd8")?;
    if !bytes.windows(2).any(|pair| pair == b"\xff\xd9") {
        return None;
    }
    loop {
        rest = rest.strip_prefix(b"\xff")?;
        let marker = *rest.first()?;
        if marker == 0xff {
            continue; // Padding between segments.
        }
        let length = usize::from(u16::from_be_bytes([*rest.get(1)?, *rest.get(2)?]));
        let body = rest.get(3..length.checked_add(1)?)?;
        match marker {
            // The frame headers. The three numbers left out in between mean other things.
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => {
                let side = |at: usize| {
                    let pair = [*body.get(at)?, *body.get(at + 1)?];
                    Some(u32::from(u16::from_be_bytes(pair))).filter(|n| *n > 0)
                };
                return Some((side(3)?, side(1)?));
            }
            // The picture itself, or its end, before any frame header.
            0xd9 | 0xda => return None,
            _ => rest = rest.get(length + 1..)?,
        }
    }
}
