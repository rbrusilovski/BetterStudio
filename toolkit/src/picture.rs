//! Opens a picture and says whether it shows anything (spec §24: a failed capture can't become a
//! passing visual check). Knows nothing of where the picture came from.

use std::io::Cursor;

use image::{DynamicImage, GenericImageView, ImageDecoder, ImageFormat, ImageReader, Limits};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// The widest and highest a picture may be, in pixels.
const MOST_SIDE: u32 = 16_384;
/// The most pixels a picture may have: more than an 8K screen shows. With [`MOST_MEMORY`] it bounds
/// what a small file that unpacks into a huge picture can cost.
const MOST_PIXELS: u64 = 40_000_000;
/// The most memory one opened picture may take, at 4 bytes a pixel. Opening it can take a few times
/// that for a while, which only the number of pixels bounds.
const MOST_MEMORY: u64 = 4 * MOST_PIXELS;

/// How far a pixel's red, green and blue may be from the picture's usual ones and still count as the
/// same colour: a JPEG of one flat colour comes back within this.
const SAME: u8 = 8;
/// A picture is blank when fewer than one pixel in this many has another colour. In a picture of
/// 1000 by 700 pixels that is a spot of 26 by 26.
const SHOWS: u64 = 1000;
/// A picture is also blank when more than one in this many of its pixels, so more than half, are
/// exactly one colour. An empty view is, also when a notice is drawn on it, and light and shade keep
/// a lit scene from it. But a true picture can be like that too: a loading screen, a plain menu, a
/// dark room. Nothing in the picture tells those apart, so they are blank as well.
const MOSTLY: u64 = 2;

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
    /// It opens, but is one flat colour, or most of it is exactly one.
    Blank,
}

/// Opens `bytes` and looks at the pixels that `judged` picks, given where one is (from the top left)
/// and the picture's size: leave out what may be drawn over a view that shows nothing. Whether most of
/// it is exactly one colour is judged on the whole picture.
///
/// A picture cut short or with a part missing is unreadable, even where a lenient viewer would show
/// the rest of it. Damage that still unpacks into a picture of the right size can't be told from a
/// real one.
pub fn check(
    bytes: &[u8],
    judged: impl Fn((u32, u32), (u32, u32)) -> bool,
) -> Result<Picture, Unusable> {
    let (format, picture) = match image::guess_format(bytes) {
        Ok(ImageFormat::Jpeg) => ("jpeg", open_jpeg(bytes)),
        Ok(ImageFormat::Png) => ("png", open_png(bytes)),
        _ => return Err(Unusable::Unreadable("isn't a JPEG or PNG file".into())),
    };
    let picture = picture.map_err(Unusable::Unreadable)?;
    let (width, height) = picture.dimensions();
    if is_blank(&picture, judged) {
        return Err(Unusable::Blank);
    }
    Ok(Picture {
        format,
        width,
        height,
    })
}

fn check_size(width: u32, height: u32) -> Result<(), String> {
    let pixels = u64::from(width) * u64::from(height);
    if width > MOST_SIDE || height > MOST_SIDE || pixels > MOST_PIXELS {
        return Err(format!("is too big to open: {width} by {height} pixels"));
    }
    Ok(())
}

fn open_png(bytes: &[u8]) -> Result<DynamicImage, String> {
    let failed = |err: image::ImageError| format!("can't be opened: {err}");
    let mut limits = Limits::default();
    limits.max_alloc = Some(MOST_MEMORY);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(failed)?;
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    DynamicImage::from_decoder(decoder).map_err(failed)
}

/// `image` opens a JPEG leniently and fills in what is missing, so this asks its decoder to be
/// strict.
fn open_jpeg(bytes: &[u8]) -> Result<DynamicImage, String> {
    if !jpeg_ends(bytes) {
        return Err("is cut short".into());
    }
    match jpeg_kind(bytes) {
        Some(0xC0 | 0xC1) => {}
        Some(0xC2 | 0xC6 | 0xCA | 0xCE) => {
            return Err("is a progressive JPEG, in which a missing part can't be seen".into());
        }
        _ => return Err("has no JPEG frame that can be read".into()),
    }
    let options = DecoderOptions::default()
        .set_strict_mode(true)
        .set_max_width(MOST_SIDE as usize)
        .set_max_height(MOST_SIDE as usize)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let failed = |err| format!("can't be opened: {err:?}");
    decoder.decode_headers().map_err(failed)?;
    let (width, height) = decoder.dimensions().ok_or("says no size")?;
    let (width, height) = (width as u32, height as u32);
    check_size(width, height)?;
    let pixels = decoder.decode().map_err(failed)?;
    let picture = image::RgbImage::from_raw(width, height, pixels);
    Ok(picture.ok_or("isn't whole")?.into())
}

/// Whether the end marker of a JPEG is there. Some writers put a few bytes after it.
fn jpeg_ends(bytes: &[u8]) -> bool {
    let tail = &bytes[bytes.len().saturating_sub(64)..];
    tail.windows(2).any(|two| two == [0xFF, 0xD9])
}

/// The marker of a JPEG's frame header, which says how it is stored: 0xC0 or 0xC1 is the ordinary way.
/// A progressive one is built up in several passes, and when one of those is missing the rest still
/// opens as a vaguer picture, also strictly. None if anything but whole segments comes before it.
fn jpeg_kind(bytes: &[u8]) -> Option<u8> {
    let mut rest = bytes.get(2..)?;
    loop {
        let [0xFF, marker, after @ ..] = rest else {
            return None;
        };
        match marker {
            // A marker may have more than one 0xFF before it.
            0xFF => rest = &rest[1..],
            // Among the frame headers' numbers, these are tables.
            0xC4 | 0xC8 | 0xCC => rest = after_segment(after)?,
            0xC0..=0xCF => return Some(*marker),
            _ => rest = after_segment(after)?,
        }
    }
}

/// What comes after a segment, which starts with its own length.
fn after_segment(segment: &[u8]) -> Option<&[u8]> {
    let length = u16::from_be_bytes([*segment.first()?, *segment.get(1)?]);
    segment.get(usize::from(length)..)
}

fn is_blank(picture: &DynamicImage, judged: impl Fn((u32, u32), (u32, u32)) -> bool) -> bool {
    let size = picture.dimensions();
    let shows_little = {
        let pixels = || pixels(picture).filter(|(at, _)| judged(*at, size));
        let (usual, total) = usual(pixels());
        let other = pixels()
            .filter(|(_, pixel)| (0..3).any(|c| pixel[c].abs_diff(usual[c]) > SAME))
            .count() as u64;
        other * SHOWS < total.max(1)
    };
    // All of the picture counts here: what is drawn over the view is never exactly the flat colour.
    let is_mostly_one_colour = || {
        let (usual, total) = usual(pixels(picture));
        let flat = pixels(picture)
            .filter(|(_, pixel)| pixel[..3] == usual)
            .count() as u64;
        flat * MOSTLY > total
    };
    shows_little || is_mostly_one_colour()
}

/// Where each pixel is and its colour, read in place: a copy would double the memory. Nobody sees the
/// colour of a pixel that is fully see-through.
fn pixels(picture: &DynamicImage) -> impl Iterator<Item = ((u32, u32), [u8; 4])> + '_ {
    picture.pixels().map(|(x, y, pixel)| match pixel.0 {
        [_, _, _, 0] => ((x, y), [0; 4]),
        seen => ((x, y), seen),
    })
}

/// The middle red, green and blue, and how many pixels there are. Where more than half of them are
/// one colour, this is it.
fn usual(pixels: impl Iterator<Item = ((u32, u32), [u8; 4])>) -> ([u8; 3], u64) {
    let mut counts = [[0u64; 256]; 3];
    for (_, pixel) in pixels {
        for (channel, counts) in counts.iter_mut().enumerate() {
            counts[usize::from(pixel[channel])] += 1;
        }
    }
    let total: u64 = counts[0].iter().sum();
    let usual = counts.map(|counts| {
        let mut seen = 0;
        let middle = counts.iter().position(|count| {
            seen += count;
            seen * 2 >= total
        });
        middle.unwrap_or(0) as u8
    });
    (usual, total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn check(bytes: &[u8]) -> Result<Picture, Unusable> {
        super::check(bytes, |_, _| true)
    }

    /// A `width` by `height` grey picture, a little shaded as what a 3D view draws is, with a white
    /// square of `spot` pixels a side.
    fn made(width: u32, height: u32, spot: u32, format: ImageFormat) -> Vec<u8> {
        let picture = RgbaImage::from_fn(width, height, |x, y| {
            let shade = 88 + (x / 8 + y / 8) % 3 * 2;
            let light = if x < spot && y < spot {
                255
            } else {
                shade as u8
            };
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
    fn what_isnt_judged_doesnt_make_a_picture_show_something() {
        for (format, _) in BOTH {
            let spot = made(400, 400, 40, format);
            let without_the_spot =
                super::check(&spot, |(x, y), (width, _)| x >= width / 2 || y >= 60);
            assert_eq!(without_the_spot, Err(Unusable::Blank));
            assert!(super::check(&spot, |(x, _), _| x < 200).is_ok());
            assert_eq!(super::check(&spot, |_, _| false), Err(Unusable::Blank));
        }
    }

    /// However much is drawn over it, as long as more than half of the flat colour is left. That is a
    /// hidden view with a notice, but also a true picture of a plain menu or a loading screen: a known
    /// cost.
    #[test]
    fn mostly_one_exact_colour_is_blank_whatever_is_drawn_on_it() {
        let drawn_on = |rows: u32| {
            RgbaImage::from_fn(200, 200, |x, y| match y < rows {
                true => Rgba([x as u8, 255 - y as u8, 40, 255]),
                false => Rgba([25, 26, 31, 255]),
            })
        };
        for (format, _) in BOTH {
            for rows in [0, 8, 40, 88] {
                let picture = written(drawn_on(rows).into(), format);
                assert_eq!(check(&picture), Err(Unusable::Blank), "{rows}");
            }
            assert!(check(&written(drawn_on(112).into(), format)).is_ok());
        }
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
        // A part in the middle gone, and half of it with the end marker put back.
        let whole = made(200, 100, 60, ImageFormat::Jpeg);
        let cut = |to: usize| whole[..whole.len() * to / 10].to_vec();
        let gap = [cut(8), whole[whole.len() * 9 / 10..].to_vec()].concat();
        let half = [cut(8), vec![0xFF, 0xD9]].concat();
        for bytes in [gap, half] {
            let found = check(&bytes);
            assert!(matches!(found, Err(Unusable::Unreadable(_))), "{found:?}");
        }
        for bytes in [&b""[..], b"hello", b"GIF89a\x01\x00\x01\x00"] {
            assert!(matches!(check(bytes), Err(Unusable::Unreadable(_))));
        }
    }

    #[test]
    fn a_progressive_jpeg_is_refused() {
        // Only the frame header's marker tells: nothing after it is read.
        let mut bytes = made(200, 100, 20, ImageFormat::Jpeg);
        let frame = bytes.windows(2).position(|two| two == [0xFF, 0xC0]);
        let frame = frame.unwrap();
        bytes[frame + 1] = 0xC2;
        let Err(Unusable::Unreadable(why)) = check(&bytes) else {
            panic!("it was opened");
        };
        assert!(why.contains("progressive"), "{why}");
        // Nor can a stray byte before the header hide it.
        bytes.insert(frame, 0);
        let Err(Unusable::Unreadable(why)) = check(&bytes) else {
            panic!("it was opened");
        };
        assert!(why.contains("no JPEG frame"), "{why}");
    }

    /// A small file can say it unpacks into gigabytes.
    #[test]
    fn a_picture_too_big_to_open_is_refused_before_it_is_opened() {
        for (format, _) in BOTH {
            let huge = made(MOST_SIDE + 1, 1, 0, format);
            let Err(Unusable::Unreadable(why)) = check(&huge) else {
                panic!("it was opened");
            };
            assert!(why.contains("too big") || why.contains("16384"), "{why}");
        }
        assert!(check_size(7680, 4320).is_ok(), "an 8K screen");
        assert!(check_size(7000, 6000).is_err());
    }
}
