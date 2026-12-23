//! Opens a picture and says whether it shows anything (spec §24: a failed capture can't become a
//! passing visual check). Knows nothing of where the picture came from.

use std::io::Cursor;

use image::{DynamicImage, ImageFormat, ImageReader, Limits};

/// The widest and highest a picture may be, in pixels.
const MOST_PIXELS: u32 = 16_384;
/// The most memory opening one may take.
const MOST_MEMORY: u64 = 512 * 1024 * 1024;

/// How far a pixel's red, green and blue may be from the picture's usual ones and still count as the
/// same colour: a JPEG of one flat colour comes back within this.
const SAME: u8 = 8;
/// A picture is blank when fewer than one pixel in this many has another colour. In a picture of
/// 1000 by 700 pixels that is a spot of 26 by 26.
const SHOWS: usize = 1000;

/// A picture that opens and shows something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Picture {
    /// `jpeg` or `png`.
    pub format: &'static str,
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
}

/// Why a picture is no use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unusable {
    /// It doesn't open, or isn't whole. Completes the sentence "the picture …".
    Unreadable(String),
    /// It opens, but is one flat colour.
    Blank,
}

/// Opens `bytes` and looks at every pixel. A picture cut short is unreadable, even where a lenient
/// viewer would show its first part.
pub fn check(bytes: &[u8]) -> Result<Picture, Unusable> {
    let unreadable = |why: String| Unusable::Unreadable(why);
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|err| unreadable(format!("can't be read: {err}")))?;
    let format = match reader.format() {
        // The decoder fills in what is missing at the end, so look for the end itself.
        Some(ImageFormat::Jpeg) if !jpeg_ends(bytes) => {
            return Err(unreadable("is cut short".into()));
        }
        Some(ImageFormat::Jpeg) => "jpeg",
        Some(ImageFormat::Png) => "png",
        _ => return Err(unreadable("isn't a JPEG or PNG file".into())),
    };
    let mut limits = Limits::default();
    limits.max_image_width = Some(MOST_PIXELS);
    limits.max_image_height = Some(MOST_PIXELS);
    limits.max_alloc = Some(MOST_MEMORY);
    reader.limits(limits);
    let picture = reader
        .decode()
        .map_err(|err| unreadable(format!("can't be opened: {err}")))?;
    let (width, height) = (picture.width(), picture.height());
    if is_blank(picture) {
        return Err(Unusable::Blank);
    }
    Ok(Picture {
        format,
        width,
        height,
    })
}

/// Whether the end marker of a JPEG is there. Some writers put a few bytes after it.
fn jpeg_ends(bytes: &[u8]) -> bool {
    let tail = &bytes[bytes.len().saturating_sub(64)..];
    tail.windows(2).any(|two| two == [0xFF, 0xD9])
}

fn is_blank(picture: DynamicImage) -> bool {
    let mut pixels = picture.into_rgba8();
    // Nobody sees the colour of a pixel that is fully see-through.
    for pixel in pixels.pixels_mut().filter(|p| p.0[3] == 0) {
        pixel.0 = [0; 4];
    }
    let total = pixels.pixels().len();
    let usual = [0, 1, 2].map(|channel| {
        let mut counts = [0usize; 256];
        for pixel in pixels.pixels() {
            counts[usize::from(pixel.0[channel])] += 1;
        }
        let mut seen = 0;
        let middle = counts.iter().position(|count| {
            seen += count;
            seen * 2 >= total
        });
        middle.unwrap_or(0) as u8
    });
    let other = pixels
        .pixels()
        .filter(|p| (0..3).any(|c| p.0[c].abs_diff(usual[c]) > SAME))
        .count();
    other * SHOWS < total.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    /// A `width` by `height` grey picture with a white square of `spot` pixels a side.
    fn made(width: u32, height: u32, spot: u32, format: ImageFormat) -> Vec<u8> {
        let picture = RgbaImage::from_fn(width, height, |x, y| {
            let light = if x < spot && y < spot { 255 } else { 90 };
            Rgba([light, light, light, 255])
        });
        written(picture.into(), format)
    }

    fn written(picture: DynamicImage, format: ImageFormat) -> Vec<u8> {
        let picture = match format {
            ImageFormat::Jpeg => picture.into_rgb8().into(),
            _ => picture,
        };
        let mut bytes = Cursor::new(Vec::new());
        picture.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    const BOTH: [(ImageFormat, &str); 2] = [(ImageFormat::Jpeg, "jpeg"), (ImageFormat::Png, "png")];

    #[test]
    fn a_picture_that_shows_something_gives_its_format_and_size() {
        for (format, name) in BOTH {
            let expected = Picture {
                format: name,
                width: 200,
                height: 100,
            };
            assert_eq!(check(&made(200, 100, 20, format)), Ok(expected));
        }
    }

    #[test]
    fn one_flat_colour_is_blank_and_a_small_thing_in_view_is_not() {
        for (format, _) in BOTH {
            assert_eq!(check(&made(400, 400, 0, format)), Err(Unusable::Blank));
            // 1 pixel in 1000 is 160: a square of 12 is under it, one of 16 over it.
            assert_eq!(check(&made(400, 400, 10, format)), Err(Unusable::Blank));
            assert!(check(&made(400, 400, 16, format)).is_ok());
        }
        let hidden = RgbaImage::from_fn(50, 50, |x, y| Rgba([x as u8 * 5, y as u8 * 5, 0, 0]));
        let hidden = written(hidden.into(), ImageFormat::Png);
        assert_eq!(check(&hidden), Err(Unusable::Blank));
    }

    #[test]
    fn a_picture_that_isnt_whole_or_isnt_one_is_unreadable() {
        for (format, _) in BOTH {
            let whole = made(200, 100, 20, format);
            for bytes in [
                &whole[..whole.len() / 2],
                &whole[..whole.len() - 20],
                &whole[..20],
            ] {
                let found = check(bytes);
                assert!(matches!(found, Err(Unusable::Unreadable(_))), "{found:?}");
            }
        }
        for bytes in [&b""[..], b"hello", b"GIF89a\x01\x00\x01\x00"] {
            assert!(matches!(check(bytes), Err(Unusable::Unreadable(_))));
        }
    }
}
