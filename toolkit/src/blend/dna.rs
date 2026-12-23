//! A `.blend` file's description of itself: the names, types and places of every field of every
//! struct in it. So it can be read whatever Blender wrote it.
//!
//! Blender reads the same description, and then brings each field into the shape it has now. So this
//! takes only what Blender can't take for something else: a file could be checked as one thing and
//! read as another.

use std::collections::{HashMap, HashSet};

use super::{BlendError, Result};

/// Far more names, types and structs than any Blender has.
const MOST: usize = 200_000;
/// Blender counts in 16 bits with a sign: types, names, fields, and the bytes in a struct.
const MOST_SHORT: usize = i16::MAX as usize;

/// The types of plain numbers, with their sizes. Blender goes by their places in a file's list, not by
/// their names, and by sizes of its own.
pub(super) const NUMBERS: [(&str, usize); 12] = [
    ("char", 1),
    ("uchar", 1),
    ("short", 2),
    ("ushort", 2),
    ("int", 4),
    ("long", 4),
    ("ulong", 4),
    ("float", 4),
    ("double", 8),
    ("int64_t", 8),
    ("uint64_t", 8),
    ("void", 0),
];
/// One more, which files have since Blender 2.9.
const LATER_NUMBER: (&str, usize) = ("int8_t", 1);

/// What structs that Blender renamed were called. It takes them for the ones with the new names, so a
/// file with both would have two.
const RENAMED: [&str; 2] = ["Group", "GroupObject"];

/// How deep structs may be inside structs.
const MOST_DEEP: usize = 24;

#[derive(Debug)]
pub(super) struct Dna {
    pub structs: Vec<Struct>,
    by_name: HashMap<String, usize>,
}

#[derive(Debug)]
pub(super) struct Struct {
    pub name: String,
    pub size: usize,
    pub fields: Vec<Field>,
    /// Neither it nor any struct inside it has a pointer or a text.
    pub is_plain: bool,
}

#[derive(Debug)]
pub(super) struct Field {
    pub name: String,
    pub kind: Kind,
    /// The type's name: of what it points to, for a pointer.
    pub of: String,
    /// How many of them.
    pub count: usize,
    pub offset: usize,
    /// Of all of them.
    pub size: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// A number of this many bytes, or a text.
    Number(usize),
    /// Another struct.
    Struct(usize),
    /// To how many pointers deep. 0 is a function.
    Pointer(usize),
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

const WRONG: BlendError = BlendError::Damaged("its description of itself is damaged");

impl<'a> Cursor<'a> {
    fn take(&mut self, many: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(many).ok_or(WRONG)?;
        let found = self.bytes.get(self.at..end).ok_or(WRONG)?;
        self.at = end;
        Ok(found)
    }

    fn mark(&mut self, wanted: &[u8]) -> Result<()> {
        // Each part starts at a multiple of 4.
        self.at = self.at.next_multiple_of(4);
        if self.take(4)? == wanted {
            Ok(())
        } else {
            Err(WRONG)
        }
    }

    fn count(&mut self) -> Result<usize> {
        let found = u32::from_le_bytes(self.take(4)?.try_into().expect("4 bytes")) as usize;
        if found > MOST { Err(WRONG) } else { Ok(found) }
    }

    fn short(&mut self) -> Result<usize> {
        let two = self.take(2)?.try_into().expect("2 bytes");
        let found = usize::from(u16::from_le_bytes(two));
        if found > MOST_SHORT {
            Err(WRONG)
        } else {
            Ok(found)
        }
    }

    fn names(&mut self) -> Result<Vec<String>> {
        let count = self.count()?;
        let mut found = Vec::new();
        for _ in 0..count {
            let rest = self.bytes.get(self.at..).ok_or(WRONG)?;
            let length = rest.iter().position(|&b| b == 0).ok_or(WRONG)?;
            let name = std::str::from_utf8(&rest[..length]).map_err(|_| WRONG)?;
            found.push(name.to_string());
            self.at += length + 1;
        }
        Ok(found)
    }
}

impl Dna {
    pub(super) fn read(bytes: &[u8]) -> Result<Self> {
        let mut from = Cursor { bytes, at: 0 };
        from.mark(b"SDNA")?;
        from.mark(b"NAME")?;
        let names = from.names()?;
        from.mark(b"TYPE")?;
        let types = from.names()?;
        from.mark(b"TLEN")?;
        let sizes: Vec<usize> = types
            .iter()
            .map(|_| from.short())
            .collect::<Result<Vec<_>>>()?;
        let is_type = |at: usize, (name, size): (&str, usize)| {
            types.get(at).is_some_and(|found| found == name) && sizes[at] == size
        };
        let known = NUMBERS
            .iter()
            .enumerate()
            .all(|(at, one)| is_type(at, *one));
        let mut different = HashSet::new();
        if !known
            || !types.iter().all(|name| different.insert(name.as_str()))
            || RENAMED.iter().any(|name| different.contains(name))
        {
            return Err(WRONG);
        }
        let is_number =
            |at: usize| at < NUMBERS.len() || at == NUMBERS.len() && is_type(at, LATER_NUMBER);
        from.mark(b"STRC")?;
        let count = from.count()?;
        let mut raw = Vec::new();
        let mut by_name = HashMap::new();
        for n in 0..count {
            let kind = from.short()?;
            let name = types.get(kind).ok_or(WRONG)?;
            let fields = from.short()?;
            let mut found = Vec::new();
            for _ in 0..fields {
                found.push((from.short()?, from.short()?));
            }
            // Which of two would Blender take?
            if by_name.insert(name.clone(), n).is_some() {
                return Err(WRONG);
            }
            raw.push((name.clone(), sizes[kind], found));
        }
        let mut structs = Vec::new();
        for (name, size, found) in raw {
            let mut fields = Vec::new();
            let mut seen = HashSet::new();
            let mut offset = 0usize;
            for (kind, named) in found {
                let of = types.get(kind).ok_or(WRONG)?;
                let (named, pointers, count) = parse(names.get(named).ok_or(WRONG)?)?;
                let (kind, each) = match (pointers, by_name.get(of)) {
                    (Some(deep), _) => (Kind::Pointer(deep), 8),
                    (None, Some(&inner)) => (Kind::Struct(inner), sizes[kind]),
                    (None, None) if is_number(kind) => (Kind::Number(sizes[kind]), sizes[kind]),
                    (None, None) => return Err(WRONG),
                };
                let bytes = each.checked_mul(count).ok_or(WRONG)?;
                if bytes == 0 || !seen.insert(named.to_string()) {
                    return Err(WRONG);
                }
                fields.push(Field {
                    name: named.to_string(),
                    kind,
                    of: of.clone(),
                    count,
                    offset,
                    size: bytes,
                });
                offset = offset.checked_add(bytes).ok_or(WRONG)?;
            }
            // Blender 5's first struct stands for bytes of any kind, and has no fields.
            if offset != size {
                return Err(WRONG);
            }
            structs.push(Struct {
                name,
                size,
                fields,
                is_plain: false,
            });
        }
        let mut dna = Self { structs, by_name };
        // Blender takes its two halves by their places, and so does what cleans a list.
        let list = dna.find("ListBase").map(|at| &dna.structs[at].fields);
        let list = list
            .into_iter()
            .flatten()
            .map(|half| (half.name.as_str(), half.kind, half.count));
        let halves = ["first", "last"].map(|name| (name, Kind::Pointer(1), 1));
        if !list.eq(halves) {
            return Err(WRONG);
        }
        let plain: Vec<bool> = (0..dna.structs.len())
            .map(|n| dna.is_plain(n, 0))
            .collect::<Result<_>>()?;
        for (found, plain) in dna.structs.iter_mut().zip(plain) {
            found.is_plain = plain;
        }
        Ok(dna)
    }

    fn is_plain(&self, structure: usize, depth: usize) -> Result<bool> {
        if depth > MOST_DEEP {
            return Err(WRONG);
        }
        let mut plain = true;
        for field in &self.structs[structure].fields {
            plain &= match field.kind {
                Kind::Pointer(_) => false,
                Kind::Number(_) => !field.is_text(),
                Kind::Struct(inner) => self.is_plain(inner, depth + 1)?,
            };
        }
        Ok(plain)
    }

    pub(super) fn find(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }

    /// Whether a struct is a data-block: it starts with an `ID`, or is one.
    pub(super) fn is_item(&self, structure: usize) -> bool {
        self.structs.get(structure).is_some_and(|found| {
            found.name == "ID"
                || found.fields.first().is_some_and(|first| {
                    first.of == "ID" && matches!(first.kind, Kind::Struct(_)) && first.count == 1
                })
        })
    }

    pub(super) fn view<'a>(&'a self, structure: usize, bytes: &'a [u8]) -> Option<View<'a>> {
        let found = self.structs.get(structure)?;
        Some(View {
            dna: self,
            structure: found,
            bytes: bytes.get(..found.size)?,
        })
    }
}

impl Struct {
    /// Takes one of these out of the list it is in.
    pub(super) fn unlink(&self, bytes: &mut [u8]) {
        for field in &self.fields {
            if ["next", "prev"].contains(&field.name.as_str()) {
                bytes[field.offset..field.offset + field.size].fill(0);
            }
        }
    }
}

impl Field {
    /// Whether it is long enough for a text. Shorter ones are flags and padding.
    pub(super) fn is_text(&self) -> bool {
        self.kind == Kind::Number(1) && self.count > 16
    }

    pub(super) fn is_float(&self) -> bool {
        self.of == "float" || self.of == "double"
    }

    /// One number of its type, without what is behind its point.
    pub(super) fn whole(&self, bytes: &[u8]) -> Option<i64> {
        match (self.of.as_str(), bytes) {
            ("float", _) => return Some(f32::from_le_bytes(bytes.try_into().ok()?) as i64),
            ("double", _) => return Some(f64::from_le_bytes(bytes.try_into().ok()?) as i64),
            _ => {}
        }
        let unsigned = self.of.starts_with('u');
        Some(match *bytes {
            [a] if unsigned => i64::from(a),
            [a] => i64::from(a as i8),
            [a, b] if unsigned => i64::from(u16::from_le_bytes([a, b])),
            [a, b] => i64::from(i16::from_le_bytes([a, b])),
            [a, b, c, d] => i64::from(i32::from_le_bytes([a, b, c, d])),
            _ => i64::from_le_bytes(bytes.try_into().ok()?),
        })
    }
}

/// Takes apart a name such as `*next`, `mat[4][4]` or `(*free)()`: the name itself, how many
/// pointers deep if it is one, and how many of them. Blender reads one letter by letter, and finds a
/// length in what isn't a name at all.
fn parse(full: &str) -> Result<(&str, Option<usize>, usize)> {
    let is_name = |name: &str| {
        let mut letters = name.bytes();
        !name.is_empty() && letters.all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    if let Some(function) = full.strip_prefix("(*") {
        let name = function.strip_suffix(")()").ok_or(WRONG)?;
        return if is_name(name) {
            Ok((name, Some(0), 1))
        } else {
            Err(WRONG)
        };
    }
    let name = full.trim_start_matches('*');
    let stars = full.len() - name.len();
    let mut parts = name.split('[');
    let name = parts.next().unwrap_or_default();
    if !is_name(name) {
        return Err(WRONG);
    }
    let mut count = 1usize;
    for part in parts {
        let part = part.strip_suffix(']').ok_or(WRONG)?;
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(WRONG);
        }
        let part: usize = part.parse().map_err(|_| WRONG)?;
        count = count.checked_mul(part).ok_or(WRONG)?;
    }
    Ok((name, (stars > 0).then_some(stars), count))
}

/// One struct in the file, read by its fields' names. A field it doesn't have reads as nothing,
/// because older and newer files have others. Where a file has several numbers or pointers in place of
/// one, or one of another type, Blender takes the first and makes it fit, and so does this.
#[derive(Debug, Clone, Copy)]
pub(super) struct View<'a> {
    dna: &'a Dna,
    pub structure: &'a Struct,
    pub bytes: &'a [u8],
}

impl<'a> View<'a> {
    fn field(&self, name: &str) -> Option<(&'a Field, &'a [u8])> {
        let field = self.structure.fields.iter().find(|f| f.name == name)?;
        Some((field, &self.bytes[field.offset..field.offset + field.size]))
    }

    /// The struct in a field.
    pub(super) fn inner(&self, name: &str) -> Option<View<'a>> {
        match self.field(name)? {
            (field, bytes) if let Kind::Struct(inner) = field.kind => self.dna.view(inner, bytes),
            _ => None,
        }
    }

    /// All the structs in a field that has several.
    pub(super) fn inners(&self, name: &str) -> Vec<View<'a>> {
        match self.field(name) {
            Some((field, bytes)) if let Kind::Struct(inner) = field.kind => bytes
                .chunks_exact(field.size / field.count)
                .filter_map(|one| self.dna.view(inner, one))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The part that every data-block starts with.
    pub(super) fn id(&self) -> Result<View<'a>> {
        if self.structure.name == "ID" {
            return Ok(*self);
        }
        self.inner("id")
            .ok_or(BlendError::Damaged("one of its parts has no name"))
    }

    /// A whole number.
    pub(super) fn int(&self, name: &str) -> Option<i64> {
        match self.field(name)? {
            (field, bytes) if let Kind::Number(size) = field.kind => field.whole(&bytes[..size]),
            _ => None,
        }
    }

    pub(super) fn floats(&self, name: &str) -> Vec<f32> {
        match self.field(name) {
            Some((field, bytes)) if field.kind == Kind::Number(4) && field.of == "float" => bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|four| f32::from_le_bytes(*four))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// A text stored in the struct itself, up to its end mark.
    pub(super) fn text(&self, name: &str) -> &'a [u8] {
        match self.field(name) {
            Some((field, bytes)) if field.kind == Kind::Number(1) => up_to_end(bytes),
            _ => &[],
        }
    }

    /// Where a pointer leads. 0 is nowhere.
    pub(super) fn pointer(&self, name: &str) -> u64 {
        match self.field(name) {
            Some((field, bytes)) if matches!(field.kind, Kind::Pointer(_)) => address(bytes),
            _ => 0,
        }
    }

    /// Where the first of a list is. 0 if it is empty.
    pub(super) fn first(&self, name: &str) -> u64 {
        self.inner(name).map_or(0, |list| list.pointer("first"))
    }
}

pub(super) fn up_to_end(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().position(|&b| b == 0);
    &bytes[..end.unwrap_or(bytes.len())]
}

pub(super) fn address(bytes: &[u8]) -> u64 {
    bytes
        .first_chunk::<8>()
        .map_or(0, |eight| u64::from_le_bytes(*eight))
}
