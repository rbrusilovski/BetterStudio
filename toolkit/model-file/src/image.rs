//! Images: found, recognised and measured. Their pixels are decoded only when asked for
//! ([`Image::pixels`]).

use std::borrow::Cow;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::io::Cursor;
use std::sync::Arc;

use crate::MAX_IMAGE_SIDE;
use crate::buffer::view;
use crate::error::{ReadError, quoted};
use crate::gltf::{Gltf, list_extras, name_of};
use crate::model::{Image, ImageFormat, Item, ItemKind, LeftOutList};

/// The images that could be read and, for each image of the file, its place among them.
pub(crate) type Images = (Vec<Image>, Vec<Option<usize>>);

struct Picture {
    format: ImageFormat,
    width: u32,
    height: u32,
    data: Arc<[u8]>,
}

pub(crate) fn read_all(
    file: &Gltf,
    data: &[u8],
    left_out: &mut LeftOutList,
) -> Result<Images, ReadError> {
    let mut images = Vec::new();
    let mut places = Vec::new();
    // Images can share the same bytes, which are then checked and kept once. Bytes that only
    // overlap are kept separately, so the size of the file alone doesn't limit the total.
    let mut seen: HashMap<(*const u8, usize), Option<Picture>> = HashMap::new();
    let mut total = 0_usize;
    for (index, image) in file.images.iter().enumerate() {
        let name = name_of(image.name.as_ref(), "image", index);
        let item = Item {
            kind: ItemKind::Image,
            index,
            name: &name,
        };
        list_extras(item, &image.extensions, image.extras.is_some(), left_out)?;
        let Some(view_index) = image.buffer_view else {
            let why = match &image.uri {
                Some(uri) if uri.starts_with("data:") => {
                    "it is stored as text, which this reader doesn't take"
                }
                Some(_) => "it is a link to somewhere else, and links are never followed",
                None => "it is missing from the file",
            };
            left_out.not_carried(item, why)?;
            places.push(None);
            continue;
        };
        let bytes = view(file, data, view_index, &format!("image {}", quoted(&name)))?;
        let key = (bytes.as_ptr(), bytes.len());
        if let Entry::Vacant(new) = seen.entry(key) {
            total = total.saturating_add(bytes.len());
            if total > data.len() {
                return Err(ReadError::TooMuch(
                    "its images are bigger together than the file".into(),
                ));
            }
            new.insert(recognise(bytes));
        }
        let Some(picture) = &seen[&key] else {
            left_out.not_carried(item, "it is damaged or cut off, or not a PNG or JPEG")?;
            places.push(None);
            continue;
        };
        let (width, height) = (picture.width, picture.height);
        if width.max(height) > MAX_IMAGE_SIDE {
            left_out.wont_fit(
                item,
                format!(
                    "it is {width} by {height} pixels, and Studio takes at most {MAX_IMAGE_SIDE} by {MAX_IMAGE_SIDE}"
                ),
            )?;
        }
        places.push(Some(images.len()));
        images.push(Image {
            index,
            name,
            format: picture.format,
            width,
            height,
            data: Arc::clone(&picture.data),
        });
    }
    Ok((images, places))
}

impl Image {
    /// Its pixels, row by row from the top left: red, green, blue and alpha, one byte each, as the
    /// file has them (sRGB for a color map). `Err` says why it can't be decoded.
    ///
    /// The size was checked when the file was read, and a picture that claims another one here is
    /// refused before any room is made for it. What a PNG holds beside its picture, such as a color
    /// profile, isn't unpacked: a small file could make it as large as it likes.
    pub fn pixels(&self) -> Result<Vec<u8>, String> {
        let format = match self.format {
            ImageFormat::Png => image::ImageFormat::Png,
            ImageFormat::Jpeg => image::ImageFormat::Jpeg,
        };
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(self.width);
        limits.max_image_height = Some(self.height);
        // Enough for the largest picture Studio takes in the widest format, and to spare.
        limits.max_alloc = Some(64 * 1024 * 1024);
        let data = match self.format {
            ImageFormat::Png => Cow::Owned(only_the_picture(&self.data)),
            ImageFormat::Jpeg => Cow::Borrowed(&self.data[..]),
        };
        let mut reader = image::ImageReader::with_format(Cursor::new(&data[..]), format);
        reader.limits(limits);
        let picture = reader.decode().map_err(|err| err.to_string())?.into_rgba8();
        if picture.dimensions() != (self.width, self.height) {
            return Err("its size isn't the one its header gives".into());
        }
        Ok(picture.into_raw())
    }
}

fn recognise(bytes: &[u8]) -> Option<Picture> {
    let (format, (width, height)) = png(bytes)
        .map(|size| (ImageFormat::Png, size))
        .or_else(|| jpeg(bytes).map(|size| (ImageFormat::Jpeg, size)))?;
    Some(Picture {
        format,
        width,
        height,
        data: bytes.into(),
    })
}

/// A PNG's width and height, if it has picture data and every chunk is there, up to the last one
/// and with the right checksum.
fn png(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut rest = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let word = |b: &[u8]| Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?));
    let mut size = None;
    let mut has_picture = false;
    loop {
        let length = usize::try_from(word(rest)?).ok()?;
        let end = length.checked_add(8)?;
        let kind = rest.get(4..8)?;
        let body = rest.get(8..end)?;
        if word(&rest[end..])? != crc32(&rest[4..end]) {
            return None;
        }
        if size.is_none() {
            if kind != b"IHDR" || length != 13 {
                return None;
            }
            size = Some((word(body)?, word(&body[4..])?));
        }
        has_picture |= kind == b"IDAT" && length > 0;
        if kind == b"IEND" {
            return size.filter(|(w, h)| has_picture && *w > 0 && *h > 0);
        }
        rest = &rest[end + 4..];
    }
}

/// A PNG with only the chunks its pixels are made from: the critical ones, which PNG marks with a
/// capital first letter, and `tRNS`. From the first one that isn't whole, the rest is kept as it is.
fn only_the_picture(bytes: &[u8]) -> Vec<u8> {
    let (start, mut rest) = bytes.split_at(bytes.len().min(8));
    let mut kept = start.to_vec();
    while let Some(length) = rest.first_chunk::<4>() {
        let whole = usize::try_from(u32::from_be_bytes(*length))
            .ok()
            .and_then(|length| rest.split_at_checked(length.checked_add(12)?));
        let Some((chunk, after)) = whole else { break };
        if chunk[4].is_ascii_uppercase() || &chunk[4..8] == b"tRNS" {
            kept.extend(chunk);
        }
        rest = after;
    }
    kept.extend(rest);
    kept
}

/// The checksum PNG uses.
fn crc32(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < 256 {
            let mut n = i as u32;
            let mut bit = 0;
            while bit < 8 {
                n = (n >> 1) ^ (0xEDB8_8320 * (n & 1));
                bit += 1;
            }
            table[i] = n;
            i += 1;
        }
        table
    };
    !bytes.iter().fold(!0, |crc, byte| {
        (crc >> 8) ^ TABLE[usize::from(crc as u8 ^ byte)]
    })
}

/// A JPEG's width and height, if it runs from its frame header through picture data to its end.
fn jpeg(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut rest = bytes.strip_prefix(b"\xff\xd8")?;
    let mut size = None;
    let mut has_picture = false;
    loop {
        rest = rest.strip_prefix(b"\xff")?;
        let marker = *rest.first()?;
        if marker == 0xff {
            continue; // Padding between segments.
        }
        if marker == 0xd9 {
            return size.filter(|_| has_picture);
        }
        // A segment is skipped whole, so the end of a thumbnail inside one doesn't count.
        let length = usize::from(u16::from_be_bytes([*rest.get(1)?, *rest.get(2)?]));
        let body = rest.get(3..length.checked_add(1)?)?;
        rest = &rest[length + 1..];
        match marker {
            // The frame headers. The three numbers left out in between mean other things.
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => {
                let side = |at: usize| {
                    let pair = [*body.get(at)?, *body.get(at + 1)?];
                    Some(u32::from(u16::from_be_bytes(pair))).filter(|n| *n > 0)
                };
                size = Some((side(3)?, side(1)?));
            }
            // Picture data runs to the next marker. In it, FF 00 is a plain FF, and FF D0 to D7
            // only divide it.
            0xda => {
                size?;
                let next = (rest.windows(2))
                    .position(|p| p[0] == 0xff && !matches!(p[1], 0 | 0xd0..=0xd7 | 0xff))?;
                has_picture |= next > 0;
                rest = &rest[next..];
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let length = (body.len() as u32).to_be_bytes();
        let checked = [kind, body].concat();
        [&length[..], &checked, &crc32(&checked).to_be_bytes()].concat()
    }

    /// A color profile of a few hundred bytes can unpack to hundreds of megabytes.
    #[test]
    fn a_png_is_decoded_without_what_isnt_its_picture() {
        let start = b"\x89PNG\r\n\x1a\n".to_vec();
        let with = |kinds: &[&[u8; 4]]| {
            let chunks = kinds.iter().map(|kind| chunk(kind, b"body"));
            [start.clone(), chunks.flatten().collect()].concat()
        };
        let all = with(&[
            b"IHDR", b"iCCP", b"PLTE", b"tRNS", b"zTXt", b"IDAT", b"iTXt", b"IDAT", b"IEND",
        ]);
        let picture = with(&[b"IHDR", b"PLTE", b"tRNS", b"IDAT", b"IDAT", b"IEND"]);
        assert_eq!(only_the_picture(&all), picture);
        assert_eq!(only_the_picture(&picture), picture);
        // One that isn't whole is left to the decoder to refuse.
        for end in 0..all.len() {
            assert!(only_the_picture(&all[..end]).len() <= end);
        }
        let cut = [&picture[..], b"\xff\xff\xff\xffIDAT"].concat();
        assert_eq!(only_the_picture(&cut), cut);
    }
}
