//! Numbers in the file's binary part, with every size and offset checked before use.

use crate::error::{ReadError, broken, unsupported};
use crate::gltf::Gltf;

/// The bytes a buffer view covers.
pub(crate) fn view<'a>(
    file: &Gltf,
    data: &'a [u8],
    index: usize,
    what: &str,
) -> Result<&'a [u8], ReadError> {
    let bytes = file.buffer_views.get(index).and_then(|view| {
        if view.buffer != 0 || file.buffers.is_empty() {
            return None;
        }
        let start = usize::try_from(view.byte_offset).ok()?;
        let end = start.checked_add(usize::try_from(view.byte_length).ok()?)?;
        data.get(start..end)
    });
    bytes.map_or_else(
        || broken(format!("{what} points outside the file's data")),
        Ok,
    )
}

/// A list of equally shaped groups of numbers. Everything it can reach was checked to exist.
pub(crate) struct Numbers<'a> {
    bytes: &'a [u8],
    stride: usize,
    kind: u32,
    normalized: bool,
    pub width: usize,
    pub count: usize,
}

const U8: u32 = 5121;
const U16: u32 = 5123;
const U32: u32 = 5125;
const F32: u32 = 5126;

impl<'a> Numbers<'a> {
    pub(crate) fn open(
        file: &Gltf,
        data: &'a [u8],
        index: usize,
        what: &str,
    ) -> Result<Self, ReadError> {
        let Some(accessor) = file.accessors.get(index) else {
            return broken(format!("{what} points at data the file doesn't have"));
        };
        if accessor.sparse.is_some() {
            return Err(ReadError::Unsupported(format!(
                "{what} is stored as a list of changes (a sparse accessor)"
            )));
        }
        let Some(view_index) = accessor.buffer_view else {
            return unsupported(format!("{what} is left out, to be read as zeros"));
        };
        let bytes = view(file, data, view_index, what)?;
        let size = match accessor.component_type {
            U8 => 1,
            U16 => 2,
            U32 | F32 => 4,
            _ => return broken(format!("{what} is in a number format it can't be in")),
        };
        let width = match accessor.shape.as_str() {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            _ => return broken(format!("{what} is in a shape it can't be in")),
        };
        let item = size * width;
        let checked = || {
            let stride = match file.buffer_views[view_index].byte_stride {
                Some(stride) => usize::try_from(stride).ok()?,
                None => item,
            };
            let count = usize::try_from(accessor.count).ok()?;
            let start = usize::try_from(accessor.byte_offset).ok()?;
            let bytes = bytes.get(start..)?;
            let needed = count
                .checked_sub(1)?
                .checked_mul(stride)?
                .checked_add(item)?;
            (stride >= item && needed <= bytes.len()).then_some((bytes, stride, count))
        };
        let Some((bytes, stride, count)) = checked() else {
            return broken(format!(
                "{what} doesn't fit in the data the file has for it"
            ));
        };
        Ok(Self {
            bytes,
            stride,
            kind: accessor.component_type,
            normalized: accessor.normalized,
            width,
            count,
        })
    }

    /// Whether these can be vertex numbers.
    pub(crate) fn are_indices(&self) -> bool {
        self.width == 1 && matches!(self.kind, U8 | U16 | U32)
    }

    /// Whether these are plain decimal numbers, `width` at a time.
    pub(crate) fn are_floats(&self, width: usize) -> bool {
        self.width == width && self.kind == F32
    }

    /// Whether these are decimal numbers, or whole ones that stand for 0 to 1.
    pub(crate) fn are_fractions(&self) -> bool {
        self.kind == F32 || (self.normalized && matches!(self.kind, U8 | U16))
    }

    /// The whole number at `item`, which must be under [`Self::count`].
    pub(crate) fn index(&self, item: usize) -> u32 {
        let at = &self.bytes[item * self.stride..];
        match self.kind {
            U8 => u32::from(at[0]),
            U16 => u32::from(u16::from_le_bytes([at[0], at[1]])),
            _ => u32::from_le_bytes([at[0], at[1], at[2], at[3]]),
        }
    }

    /// The decimal number at place `part` of `item`, which must be under [`Self::count`].
    pub(crate) fn float(&self, item: usize, part: usize) -> f32 {
        let at = &self.bytes[item * self.stride..];
        match self.kind {
            U8 => f32::from(at[part]) / 255.0,
            U16 => f32::from(u16::from_le_bytes([at[part * 2], at[part * 2 + 1]])) / 65535.0,
            _ => {
                let at = &at[part * 4..];
                f32::from_le_bytes([at[0], at[1], at[2], at[3]])
            }
        }
    }
}
