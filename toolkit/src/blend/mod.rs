//! Reads a `.blend` file without Blender, and makes a clean copy of it for Blender to open.
//!
//! A `.blend` file is close to a picture of Blender's memory, and Blender does what it says: only
//! opening one can make Blender delete, write and read whatever folder a simulation in it names, and
//! follow paths to other computers. So no tool hands Blender a file as it is. It hands it the copy
//! [`Blend::write_clean`] makes, which holds only what measuring needs. That is a list of what is
//! kept (in `clean.rs`), never of what is taken out: no path, simulation, cache, modifier, script,
//! picture or font is on it, and neither is anything a later Blender adds.
//!
//! What a tool wants to know about the rest, such as which pictures a material uses, is read here
//! ([`Blend::facts`]).
//!
//! The file may be made to do harm, so nothing in it is taken for granted: what doesn't fit is
//! [`BlendError::Damaged`]. The one thing the copy can't rule out is a mistake in Blender's own code
//! that a file with only these parts can still set off.

mod clean;
mod dna;
mod facts;
#[cfg(feature = "test-support")]
pub mod made;
mod mesh;
mod paths;
mod shapes;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

use dna::{Dna, View};
pub use facts::{
    Facts, ImageFacts, ItemRef, Lean, MaterialFacts, ObjectFacts, Part, Side, TreeFacts, Why,
};

/// The newest Blender whose files the list of what is kept was checked against. A later one may
/// place objects by something that isn't on it.
pub const NEWEST_KNOWN: (u32, u32) = (5, 3);

/// The oldest Blender whose files are read.
const OLDEST_READ: (u32, u32) = (2, 80);

/// The most a file may hold once it is unpacked.
const MOST_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const TOO_MUCH: BlendError = BlendError::TooLarge(
    "it is over 2 GB once it is unpacked. Move some of its objects to another file or, if one object is \
     most of it, give that one fewer faces",
);
/// The most blocks a file may have. Ten thousand objects take a few hundred thousand.
const MOST_BLOCKS: usize = 4_000_000;
/// The longest block that is read into memory whole.
const MOST_IN_MEMORY: u64 = 256 * 1024 * 1024;

/// Why a file can't be read.
#[derive(Debug)]
pub enum BlendError {
    /// It isn't a `.blend` file.
    NotABlend,
    /// It was saved by a Blender newer than the one that is to open it.
    Newer(String),
    /// It is a `.blend` file of a kind that isn't read here. Says which, and what to do.
    Unsupported(&'static str),
    /// It doesn't hold together. Says what is wrong.
    Damaged(&'static str),
    /// It is over one of the limits here. Says which.
    TooLarge(&'static str),
    /// It, or the copy, couldn't be read or written.
    Io(io::Error),
}

impl fmt::Display for BlendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotABlend => write!(f, "it isn't a .blend file"),
            Self::Newer(version) => write!(f, "it was saved by Blender {version}"),
            Self::Unsupported(what) | Self::Damaged(what) | Self::TooLarge(what) => {
                write!(f, "{what}")
            }
            Self::Io(err) => write!(f, "{err}"),
        }
    }
}

impl From<io::Error> for BlendError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

type Result<T> = std::result::Result<T, BlendError>;

/// A `.blend` file, checked as far as its blocks and its description of itself.
pub struct Blend {
    /// The unpacked file.
    plain: File,
    /// The bytes before the first block.
    header: Vec<u8>,
    /// Which of the two layouts of a block's header it has.
    wide: bool,
    saved_by: (u32, u32),
    /// The Blender that is to open the copy.
    opens_in: (u32, u32),
    dna: Dna,
    blocks: Vec<Block>,
    items: Vec<Item>,
    /// Where the item with an address is in `items`.
    by_address: HashMap<u64, usize>,
}

/// A run of bytes in the file: one or more structs.
#[derive(Debug, Clone, Copy)]
struct Block {
    code: [u8; 4],
    /// Which struct, in the file's own description.
    structure: usize,
    /// Where it was in memory. Other blocks refer to it by this.
    address: u64,
    offset: u64,
    bytes: u64,
    count: u64,
}

/// What Blender calls a data-block: an object, a mesh, a picture and so on.
#[derive(Debug, Clone)]
struct Item {
    block: usize,
    /// The blocks that belong to it: those after its own, up to here.
    end: usize,
    /// Two letters, such as `OB`.
    code: [u8; 2],
    name: Vec<u8>,
    /// Only named here: it is in the library.
    linked: bool,
    /// Where the library it comes from is in `items`.
    library: Option<usize>,
}

impl Blend {
    /// Reads the file at `path`, and unpacks it into the new file `plain` if it is compressed.
    /// `newest` is the version of the Blender that is to open the copy.
    pub fn open(path: &Path, plain: &Path, newest: (u32, u32)) -> Result<Self> {
        let mut file = BufReader::new(File::open(path)?);
        let start = file.fill_buf()?;
        let zstd = start.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]);
        let gzip = start.starts_with(&[0x1f, 0x8b]);
        let plain = if zstd || gzip {
            let mut into = File::create_new(plain)?;
            if zstd {
                unpack_zstd(&mut file, &mut into)?;
            } else {
                let mut unpacked = flate2::bufread::MultiGzDecoder::new(file);
                unpack(&mut unpacked, &mut into, 0)?;
            }
            drop(into);
            File::open(plain)?
        } else {
            file.into_inner()
        };
        Self::read(plain, newest)
    }

    fn read(plain: File, newest: (u32, u32)) -> Result<Self> {
        let total = plain.metadata()?.len();
        if total > MOST_BYTES {
            return Err(TOO_MUCH);
        }
        let mut reader = BufReader::new(&plain);
        reader.rewind()?;
        let mut start = Vec::new();
        reader.by_ref().take(17).read_to_end(&mut start)?;
        let (length, wide, saved_by) = read_header(&start, newest)?;
        let header = start[..length].to_vec();
        reader.seek(SeekFrom::Start(length as u64))?;
        let blocks = read_blocks(&mut reader, length as u64, total, wide)?;
        drop(reader);

        let mut descriptions = blocks.iter().filter(|block| block.code == *b"DNA1");
        let (Some(described), None) = (descriptions.next(), descriptions.next()) else {
            return Err(BlendError::Damaged("it doesn't describe what is in it"));
        };
        let dna = Dna::read(&load(&plain, described)?)?;
        let mut blend = Self {
            plain,
            header,
            wide,
            saved_by,
            opens_in: newest,
            dna,
            blocks,
            items: Vec::new(),
            by_address: HashMap::new(),
        };
        blend.find_items()?;
        Ok(blend)
    }

    fn find_items(&mut self) -> Result<()> {
        let mut items: Vec<Item> = Vec::new();
        let mut by_address = HashMap::new();
        let mut libraries = Vec::new();
        for (n, block) in self.blocks.iter().enumerate() {
            if block.code == *b"DATA" {
                if let Some(item) = items.last_mut()
                    && item.end == n
                {
                    item.end = n + 1;
                }
                continue;
            }
            if !self.dna.is_item(block.structure) || block.code[..2] == *b"DN" {
                continue;
            }
            let linked = block.code == *b"ID\0\0";
            if !linked && block.code[2..] != [0, 0] {
                return Err(BlendError::Damaged("one of its parts has no known kind"));
            }
            let bytes = load(&self.plain, block)?;
            let view = self.view(block, &bytes)?;
            let id = view.id()?;
            let full = id.text("name");
            let Some((code, name)) = full.split_at_checked(2) else {
                return Err(BlendError::Damaged("one of its parts has no name"));
            };
            let code = [code[0], code[1]];
            // Blender goes by the one in some places and by the other in others.
            let written = [block.code[0], block.code[1]];
            let counts = clean::is_kept(code) || clean::is_kept(written);
            if !linked && code != written && counts {
                return Err(BlendError::Damaged("one of its parts has two kinds"));
            }
            if by_address.insert(block.address, items.len()).is_some() {
                return Err(BlendError::Damaged("two of its parts are in one place"));
            }
            libraries.push(id.pointer("lib"));
            items.push(Item {
                block: n,
                end: n + 1,
                code,
                name: name.to_vec(),
                linked,
                library: None,
            });
        }
        // Blender takes what is only named to be in the library written before it.
        let mut before = None;
        for (n, library) in libraries.into_iter().enumerate() {
            if items[n].code == *b"LI" && !items[n].linked {
                before = Some(n);
            } else if items[n].linked {
                items[n].library = before;
                if before.is_none() {
                    return Err(BlendError::Damaged("something is linked from nowhere"));
                }
            } else if library != 0 {
                let found = by_address.get(&library).copied();
                items[n].library = found.filter(|&at| items[at].code == *b"LI");
            }
        }
        self.items = items;
        self.by_address = by_address;
        Ok(())
    }

    fn load(&self, block: usize) -> Result<Vec<u8>> {
        self.load_of(&self.blocks[block])
    }

    fn load_of(&self, block: &Block) -> Result<Vec<u8>> {
        load(&self.plain, block)
    }

    /// Reads only the first struct in a block, which can hold many or be far longer.
    fn load_one(&self, block: usize) -> Result<Vec<u8>> {
        let block = &self.blocks[block];
        let size = self.dna.structs.get(block.structure).map_or(0, |s| s.size);
        load(
            &self.plain,
            &Block {
                bytes: block.bytes.min(size as u64),
                ..*block
            },
        )
    }

    /// Looks at the first struct in a block.
    fn view<'a>(&'a self, block: &Block, bytes: &'a [u8]) -> Result<View<'a>> {
        self.dna
            .view(block.structure, bytes)
            .ok_or(BlendError::Damaged("one of its parts is cut short"))
    }

    /// The blocks that belong to an item, by address.
    fn belongings(&self, item: &Item) -> Result<HashMap<u64, usize>> {
        let mut found = HashMap::new();
        for (at, block) in self
            .blocks
            .iter()
            .enumerate()
            .take(item.end)
            .skip(item.block + 1)
        {
            if found.insert(block.address, at).is_some() {
                return Err(BlendError::Damaged("two of its parts are in one place"));
            }
        }
        Ok(found)
    }

    /// The structs of a kind in the list that starts at `first`, among the blocks `mine`.
    fn list(
        &self,
        mine: &HashMap<u64, usize>,
        first: u64,
        structure: usize,
    ) -> Result<Vec<(usize, Vec<u8>)>> {
        let mut found: Vec<(usize, Vec<u8>)> = Vec::new();
        let mut seen = HashSet::new();
        let mut next = first;
        while next != 0 {
            let Some(&at) = mine.get(&next) else {
                return Err(clean::MISSING);
            };
            if !seen.insert(at) {
                return Err(BlendError::Damaged("a list in it never ends"));
            }
            if self.blocks[at].structure != structure {
                return Err(clean::TWO_KINDS);
            }
            let bytes = self.load_one(at)?;
            next = self.view(&self.blocks[at], &bytes)?.pointer("next");
            found.push((at, bytes));
        }
        Ok(found)
    }

    /// The libraries it links to, in the order [`ItemRef::library`] counts them.
    pub fn libraries(&self) -> Result<Vec<Library>> {
        let mut found = Vec::new();
        let used: HashSet<usize> = self
            .items
            .iter()
            .filter(|item| item.linked)
            .filter_map(|item| item.library)
            .collect();
        for (at, item) in self.items.iter().enumerate() {
            if !item.is_library() {
                continue;
            }
            let bytes = self.load_as(item.block, "Library")?;
            let view = self.view(&self.blocks[item.block], &bytes)?;
            let packed = view.pointer("packedfile");
            // Since Blender 5.0, what is linked can be packed into this file, thing by thing.
            let inside = view.pointer("archive_parent_library") != 0;
            found.push(Library {
                filepath: String::from_utf8_lossy(view.text("name")).into_owned(),
                is_inside: inside || !used.contains(&at),
                packed: if packed == 0 || inside {
                    None
                } else {
                    Some(self.packed(item, packed)?)
                },
            });
        }
        Ok(found)
    }

    /// Where the bytes of a packed file are.
    fn packed(&self, item: &Item, address: u64) -> Result<(u64, u64)> {
        let wrong = BlendError::Damaged("a file packed in it is cut short");
        let mine = self.belongings(item)?;
        let Some(&at) = mine.get(&address) else {
            return Err(wrong);
        };
        let bytes = self.load_as(at, "PackedFile")?;
        let view = self.view(&self.blocks[at], &bytes)?;
        let size = view.int("size").and_then(|size| u64::try_from(size).ok());
        match (size, mine.get(&view.pointer("data"))) {
            (Some(size), Some(&data)) if size <= self.blocks[data].bytes => {
                Ok((self.blocks[data].offset, size))
            }
            _ => Err(wrong),
        }
    }

    /// Writes the file a library is packed as into the new file `into`.
    pub fn unpack_library(&self, library: &Library, into: &Path) -> Result<()> {
        let (offset, bytes) = library.packed.unwrap_or((0, 0));
        let mut into = File::create_new(into)?;
        self.copy(offset, bytes, &mut into)
    }

    fn copy(&self, offset: u64, bytes: u64, into: &mut impl Write) -> Result<()> {
        let mut from = &self.plain;
        from.seek(SeekFrom::Start(offset))?;
        let mut left = bytes;
        while left > 0 {
            let part = left.min(8 * 1024 * 1024);
            if io::copy(&mut from.take(part), into)? != part {
                return Err(BlendError::Damaged("it is cut short"));
            }
            left -= part;
        }
        Ok(())
    }

    /// Writes the clean copy into the new file `into`. `libraries` says where the clean copies of the
    /// libraries are, in the order of [`Blend::libraries`]: the only paths in it.
    pub fn write_clean(&self, into: &Path, libraries: &[String]) -> Result<()> {
        let mut into = BufWriter::new(File::create_new(into)?);
        clean::write(self, &mut into, libraries)?;
        into.flush()?;
        Ok(())
    }

    fn write_block(
        &self,
        into: &mut impl Write,
        block: &Block,
        bytes: u64,
        count: u64,
    ) -> io::Result<()> {
        into.write_all(&block.code)?;
        let structure = block.structure as u32;
        if self.wide {
            into.write_all(&structure.to_le_bytes())?;
            into.write_all(&block.address.to_le_bytes())?;
            into.write_all(&bytes.to_le_bytes())?;
            into.write_all(&count.to_le_bytes())
        } else {
            into.write_all(&(bytes as u32).to_le_bytes())?;
            into.write_all(&block.address.to_le_bytes())?;
            into.write_all(&structure.to_le_bytes())?;
            into.write_all(&(count as u32).to_le_bytes())
        }
    }
}

impl fmt::Debug for Blend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Blend")
            .field("blocks", &self.blocks.len())
            .finish_non_exhaustive()
    }
}

impl Item {
    fn is_library(&self) -> bool {
        self.code == *b"LI" && !self.linked
    }
}

/// Another `.blend` file that this one takes things from.
#[derive(Debug, Clone)]
pub struct Library {
    /// Its path as the file has it. `//` is the folder of the file it is in.
    pub filepath: String,
    /// All that this file uses of it is in it, or it uses nothing, so it isn't read for that.
    pub is_inside: bool,
    /// Where it is in this file, if it is packed: [`Blend::unpack_library`] takes it out.
    packed: Option<(u64, u64)>,
}

impl Library {
    /// Whether the whole library is packed into the file. Then it may be there only for another library
    /// that links to it.
    pub fn is_packed(&self) -> bool {
        self.packed.is_some()
    }
}

/// Gives the header's length, and whether its blocks have the wide header of Blender 5.
/// How long the header is, which layout the blocks have, and which Blender saved the file.
fn read_header(start: &[u8], newest: (u32, u32)) -> Result<(usize, bool, (u32, u32))> {
    let Some(rest) = start.strip_prefix(b"BLENDER") else {
        return Err(BlendError::NotABlend);
    };
    let digits = |from: usize, to: usize| -> Result<u32> {
        let found = rest.get(from..to).ok_or(BlendError::NotABlend)?;
        if !found.iter().all(u8::is_ascii_digit) {
            return Err(BlendError::NotABlend);
        }
        Ok(found.iter().fold(0, |n, d| n * 10 + u32::from(d - b'0')))
    };
    let newer = |version: (u32, u32)| {
        let (major, minor) = version;
        (version > newest).then(|| BlendError::Newer(format!("{major}.{minor}")))
    };
    match rest {
        // "BLENDER-v405"
        [size @ (b'-' | b'_'), order @ (b'v' | b'V'), ..] => {
            let version = (digits(2, 3)?, digits(3, 5)?);
            if let Some(err) = newer(version) {
                return Err(err);
            }
            // They keep a scene's objects, groups and materials in other ways.
            if version < OLDEST_READ {
                return Err(BlendError::Unsupported(
                    "it was saved by a Blender from before 2.80, which kept objects and materials \
                     in another way. Open it in a newer Blender and save it again",
                ));
            }
            if *order == b'V' {
                return Err(BlendError::Unsupported(
                    "it was saved on an old kind of computer (big-endian), which Blender 5 can't \
                     read. Open it in Blender 4.5 and save it again",
                ));
            }
            if *size == b'_' {
                return Err(BlendError::Unsupported(
                    "it was saved by a 32-bit Blender. Open it in Blender and save it again",
                ));
            }
            Ok((12, false, version))
        }
        // "BLENDER17-01v0502"
        [_, _, b'-', _, _, order @ (b'v' | b'V'), ..] => {
            let (length, format) = (digits(0, 2)?, digits(3, 5)?);
            let version = (digits(6, 8)?, digits(8, 10)?);
            if let Some(err) = newer(version) {
                return Err(err);
            }
            if (length, format, *order) != (17, 1, b'v') {
                return Err(BlendError::Damaged("its first bytes don't fit its version"));
            }
            Ok((17, true, version))
        }
        _ => Err(BlendError::NotABlend),
    }
}

fn read_blocks(
    reader: &mut BufReader<&File>,
    start: u64,
    total: u64,
    wide: bool,
) -> Result<Vec<Block>> {
    let cut_short = || BlendError::Damaged("it is cut short");
    let mut at = start;
    let mut blocks = Vec::new();
    loop {
        let mut header = [0; 32];
        let header = &mut header[..if wide { 32 } else { 24 }];
        if total - at < header.len() as u64 {
            return Err(cut_short());
        }
        reader.read_exact(header)?;
        at += header.len() as u64;
        let code = header[..4].try_into().expect("4 bytes");
        if code == *b"ENDB" {
            return Ok(blocks);
        }
        let short = |from: usize| {
            let four = header[from..from + 4].try_into().expect("4 bytes");
            u64::from(u32::from_le_bytes(four))
        };
        let long =
            |from: usize| u64::from_le_bytes(header[from..from + 8].try_into().expect("8 bytes"));
        let (structure, address, bytes, count) = if wide {
            (short(4), long(8), long(16), long(24))
        } else {
            (short(16), long(8), short(4), short(20))
        };
        if bytes > total - at {
            return Err(cut_short());
        }
        if blocks.len() == MOST_BLOCKS {
            return Err(BlendError::TooLarge(
                "it has more than 4,000,000 parts. Each point with a weight is one, and so is each \
                 curve of an animation. Move some of its objects to another file, or take what isn't \
                 needed out of the heaviest one",
            ));
        }
        blocks.push(Block {
            code,
            structure: structure as usize,
            address,
            offset: at,
            bytes,
            count,
        });
        at += bytes;
        reader.seek_relative(bytes as i64)?;
    }
}

fn load(mut plain: &File, block: &Block) -> Result<Vec<u8>> {
    if block.bytes > MOST_IN_MEMORY {
        return Err(BlendError::TooLarge(
            "one of its parts is over 256 MB, and isn't a list of plain numbers",
        ));
    }
    let mut bytes = vec![0; block.bytes as usize];
    plain.seek(SeekFrom::Start(block.offset))?;
    plain.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Copies what `from` unpacks to. `already` bytes were written before.
fn unpack(from: &mut impl Read, into: &mut File, already: u64) -> Result<u64> {
    let mut buffer = vec![0; 256 * 1024];
    let mut written = already;
    loop {
        let read = match from.read(&mut buffer) {
            Ok(0) => return Ok(written),
            Ok(read) => read,
            Err(_) => return Err(BlendError::Damaged("it can't be unpacked")),
        };
        written += read as u64;
        if written > MOST_BYTES {
            return Err(TOO_MUCH);
        }
        into.write_all(&buffer[..read])?;
    }
}

fn unpack_zstd(from: &mut BufReader<File>, into: &mut File) -> Result<()> {
    use ruzstd::decoding::errors::{FrameDecoderError, ReadFrameHeaderError};
    use ruzstd::decoding::{FrameDecoder, StreamingDecoder};

    let mut decoder = FrameDecoder::new();
    let mut written = 0;
    // Blender writes many frames, and then one to skip.
    while !from.fill_buf()?.is_empty() {
        let skip = match StreamingDecoder::new_with_decoder(&mut *from, &mut decoder) {
            Ok(mut frame) => {
                written = unpack(&mut frame, into, written)?;
                continue;
            }
            Err(FrameDecoderError::ReadFrameHeaderError(ReadFrameHeaderError::SkipFrame {
                length,
                ..
            })) => u64::from(length),
            Err(_) if written == 0 => return Err(BlendError::NotABlend),
            // Blender doesn't mind what comes after its last frame. If a frame is missing, so is the
            // end of the file in it.
            Err(_) => return Ok(()),
        };
        io::copy(&mut from.by_ref().take(skip), &mut io::sink())?;
    }
    Ok(())
}
