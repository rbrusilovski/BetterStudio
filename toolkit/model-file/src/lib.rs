//! Reads a `.glb` model file (binary glTF 2.0) into plain data: its objects, parents, positions,
//! sizes, meshes, materials and images (roadmap 2E). It never touches Studio or the network.
//!
//! - **Units and directions stay as the file has them:** right-handed, Y up, one file unit for one
//!   stud. Nothing is simplified, split or shrunk.
//! - **Nothing is lost quietly.** What this reader or Studio can't take is in
//!   [`ModelFile::left_out`], by name. A mesh over Studio's limit refuses the whole file.
//! - **The file isn't trusted** (spec §13.6). Every size and reference in it is checked, links in
//!   it are never followed, and its names are data: a message quotes them with odd characters
//!   escaped, but [`Object::name`] and the like are exactly what the file says.
//!
//! The caller decides which paths may be read.

#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

mod buffer;
mod error;
mod geometry;
mod gltf;
mod image;
mod materials;
mod model;
mod scene;

use std::fs::File;
use std::io::Read;
use std::path::Path;

use betterstudio_protocol::digest::sha256_hex;
use model::LeftOutList;

pub use error::{OversizedMesh, ReadError};
pub use gltf::has_link;
pub use model::{
    Alpha, Bounds, Image, ImageFormat, ItemKind, LeftOut, Material, Matrix, Mesh, ModelFile,
    Object, Piece, Why,
};

/// The most vertices Studio's `EditableMesh` holds.
pub const MAX_MESH_VERTICES: usize = 60_000;
/// The most triangles Studio's `EditableMesh` holds.
pub const MAX_MESH_TRIANGLES: usize = 20_000;
/// The widest and tallest image Studio's `EditableImage` holds, in pixels.
pub const MAX_IMAGE_SIDE: u32 = 1024;
/// The longest side a part can have in Studio, in studs.
pub const MAX_PART_SIDE: f64 = 2048.0;
/// The shortest side a part can have in Studio, in studs.
pub const MIN_PART_SIDE: f64 = 0.001;
/// The longest name Studio gives an instance, in characters.
pub const MAX_NAME_LENGTH: usize = 100;
/// The largest file this reader opens, in bytes. Our own limit, not Studio's.
pub const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;

/// Reads the model file at `path`. The file is read once, and the answer and its checksum are both
/// about those bytes. A file that changes meanwhile is refused.
pub fn read_file(path: &Path) -> Result<ModelFile, ReadError> {
    let unreadable = |e: std::io::Error| ReadError::Unreadable(e.to_string());
    // Asked before opening, because opening a named pipe can wait forever.
    if !std::fs::metadata(path).map_err(unreadable)?.is_file() {
        return Err(ReadError::Unreadable("it isn't a file".into()));
    }
    let mut file = File::open(path).map_err(unreadable)?;
    let before = file.metadata().map_err(unreadable)?;
    if before.len() > MAX_FILE_BYTES {
        return Err(ReadError::FileTooBig);
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    let after = file.metadata().map_err(unreadable)?;
    if before.len() != after.len()
        || before.len() != bytes.len() as u64
        || before.modified().ok() != after.modified().ok()
    {
        return Err(ReadError::Changed);
    }
    read_bytes(&bytes)
}

/// Reads a model file already in memory.
pub fn read_bytes(bytes: &[u8]) -> Result<ModelFile, ReadError> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(ReadError::FileTooBig);
    }
    let (file, data) = gltf::open(bytes)?;
    let mut left_out = LeftOutList::default();
    // The size check comes first, before any geometry is read or anything is listed.
    geometry::check_sizes(&file, data)?;
    gltf::list_file_extras(&file, &mut left_out)?;
    let (images, image_places) = image::read_all(&file, data, &mut left_out)?;
    let materials = materials::read_all(&file, &image_places, &mut left_out)?;
    let meshes = geometry::read_all(&file, data, &mut left_out)?;
    let objects = scene::read(&file, &meshes, &mut left_out)?;
    Ok(ModelFile {
        sha256: sha256_hex(bytes),
        bytes: bytes.len() as u64,
        made_with: (file.asset.generator).map(|g| g.chars().take(200).collect()),
        objects,
        meshes,
        materials,
        images,
        left_out: left_out.finish(),
    })
}
