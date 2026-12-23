//! A `.blend` file's description of itself: the names, types and places of every field of every
//! struct in it. So it can be read whatever Blender wrote it.
//!
//! Blender reads the same description, and then brings each field into the shape it has now. A file must
//! not be checked as one thing and read as another. So nothing here guesses what Blender would make of
//! an odd field: every field that is read has to be written just as some Blender writes it
//! ([`super::shapes`]), and what a copy says of itself is put together here from what was read
//! ([`Dna::write`]), not copied.

use std::collections::{HashMap, HashSet};

use super::shapes::{can_be_first, shape};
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
pub(super) const LATER_NUMBER: (&str, usize) = ("int8_t", 1);

/// What structs and one field that Blender renamed were called. It takes them for the ones with the new
/// names, so a file with both would have two.
const RENAMED: [&str; 3] = ["Group", "GroupObject", "SceneLayer"];
const RENAMED_FIELD: (&str, &str) = ("Scene", "render_layers");

/// How deep structs may be inside structs.
const MOST_DEEP: usize = 24;

#[derive(Debug)]
pub(super) struct Dna {
    pub structs: Vec<Struct>,
    by_name: HashMap<String, usize>,
    /// As the file has them: the names of fields, and the types with their sizes.
    names: Vec<String>,
    types: Vec<(String, usize)>,
    /// The type of each struct, and those and the names of its fields, by their places above.
    places: Vec<(usize, Vec<(usize, usize)>)>,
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
    /// It is one that something here goes by, and is written just as Blender writes it.
    pub is_known: bool,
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
const ODD: BlendError = BlendError::Unsupported(
    "it describes what is in it in a way that no released Blender from 2.80 to 5.3 does. Open it in \
     Blender and save it again. If a newer Blender saved it, BetterStudio can't read it yet",
);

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
        // Blender finds its way by these too, whether a struct uses them or not.
        for name in &names {
            parse(name)?;
        }
        // Since Blender 5.1 some say where in its code they are from: `bke::MeshRuntime`.
        if !types.iter().all(|name| name.split("::").all(is_name)) {
            return Err(WRONG);
        }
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
            raw.push((kind, found));
        }
        let mut structs = Vec::new();
        for (n, (kind, found)) in raw.iter().enumerate() {
            let (name, size) = (types[*kind].clone(), sizes[*kind]);
            let written = shape(&name);
            let mut fields = Vec::new();
            let mut seen = HashSet::new();
            let mut offset = 0usize;
            for &(kind, named) in found {
                let of = types.get(kind).ok_or(WRONG)?;
                let full = names.get(named).ok_or(WRONG)?;
                let (named, pointers, count) = parse(full)?;
                let (kind, each) = match (pointers, by_name.get(of)) {
                    (Some(deep), _) => (Kind::Pointer(deep), 8),
                    (None, Some(&inner)) => (Kind::Struct(inner), sizes[kind]),
                    (None, None) if is_number(kind) => (Kind::Number(sizes[kind]), sizes[kind]),
                    (None, None) => return Err(WRONG),
                };
                let bytes = each.checked_mul(count).ok_or(WRONG)?;
                if bytes == 0
                    || !seen.insert(named.to_string())
                    || (name.as_str(), named) == RENAMED_FIELD
                {
                    return Err(WRONG);
                }
                // Many structs start with the part they share with others of their sort.
                let shared = fields.is_empty()
                    && [("ID", "id"), ("ModifierData", "modifier")].contains(&(of, full));
                let is_known = match written {
                    Some(written) => written.knows(named, of, full),
                    None => shared.then_some(true),
                };
                if is_known == Some(false) {
                    return Err(ODD);
                }
                fields.push(Field {
                    name: named.to_string(),
                    kind,
                    of: of.clone(),
                    count,
                    offset,
                    size: bytes,
                    is_known: is_known.is_some(),
                });
                offset = offset.checked_add(bytes).ok_or(WRONG)?;
            }
            if offset != size {
                return Err(WRONG);
            }
            if written
                .is_some_and(|written| !written.always().iter().all(|one| seen.contains(*one)))
            {
                return Err(ODD);
            }
            // The first stands for bytes of any kind. In Blender 5 it has no fields.
            if n == 0 && !(can_be_first(&name) && fields.iter().all(|field| field.is_known)) {
                return Err(ODD);
            }
            structs.push(Struct {
                name,
                size,
                fields,
                is_plain: false,
            });
        }
        let mut dna = Self {
            structs,
            by_name,
            names,
            types: types.into_iter().zip(sizes).collect(),
            places: raw,
        };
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

    /// The description as a file has it, of just what was read.
    pub(super) fn write(&self) -> Vec<u8> {
        let mut all = b"SDNA".to_vec();
        let part = |all: &mut Vec<u8>, mark: &[u8]| {
            all.resize(all.len().next_multiple_of(4), 0);
            all.extend(mark);
        };
        // None of these can be too big for its place, because it came from one.
        let long = |all: &mut Vec<u8>, count: usize| all.extend((count as u32).to_le_bytes());
        let short = |all: &mut Vec<u8>, number: usize| all.extend((number as u16).to_le_bytes());
        let types = self.types.iter().map(|(name, _)| name);
        let lists: [(&[u8], Vec<&String>); 2] = [
            (b"NAME", self.names.iter().collect()),
            (b"TYPE", types.collect()),
        ];
        for (mark, names) in lists {
            part(&mut all, mark);
            long(&mut all, names.len());
            for name in names {
                all.extend(name.as_bytes());
                all.push(0);
            }
        }
        part(&mut all, b"TLEN");
        for (_, size) in &self.types {
            short(&mut all, *size);
        }
        part(&mut all, b"STRC");
        long(&mut all, self.places.len());
        for (kind, fields) in &self.places {
            short(&mut all, *kind);
            short(&mut all, fields.len());
            for (of, name) in fields {
                short(&mut all, *of);
                short(&mut all, *name);
            }
        }
        all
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
                    first.of == "ID" && matches!(first.kind, Kind::Struct(_)) && first.is_known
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
    /// A field that something here goes by.
    pub(super) fn find(&self, name: &str) -> Option<&Field> {
        let field = self.fields.iter().find(|field| field.name == name)?;
        // Its name is missing in the list there, or something is taken for a struct that it isn't.
        debug_assert!(field.is_known, "{}.{name} isn't in `shapes`", self.name);
        Some(field).filter(|field| field.is_known)
    }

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

fn is_name(name: &str) -> bool {
    let mut letters = name.bytes();
    !name.is_empty() && letters.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Takes apart a name such as `*next`, `mat[4][4]` or `(*free)()`: the name itself, how many
/// pointers deep if it is one, and how many of them. Blender reads one letter by letter, and finds a
/// length in what isn't a name at all.
fn parse(full: &str) -> Result<(&str, Option<usize>, usize)> {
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
/// because older and newer files have others. Every other one is as some Blender writes it.
#[derive(Debug, Clone, Copy)]
pub(super) struct View<'a> {
    dna: &'a Dna,
    pub structure: &'a Struct,
    pub bytes: &'a [u8],
}

impl<'a> View<'a> {
    fn field(&self, name: &str) -> Option<(&'a Field, &'a [u8])> {
        let field = self.structure.find(name)?;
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
