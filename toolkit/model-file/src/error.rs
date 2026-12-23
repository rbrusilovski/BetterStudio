//! Why a file was refused.

use std::fmt;

use crate::{MAX_FILE_BYTES, MAX_MESH_TRIANGLES, MAX_MESH_VERTICES};

/// Why a model file was refused. Nothing of the file is returned with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// The file couldn't be opened or read.
    Unreadable(String),
    /// The file changed while it was being read.
    Changed,
    /// The file is over [`MAX_FILE_BYTES`].
    FileTooBig,
    /// The file isn't binary glTF 2.0.
    NotGlb(String),
    /// The file contradicts itself or the format.
    Broken(String),
    /// Reading the file correctly needs something this reader doesn't do.
    Unsupported(String),
    /// Meshes over Studio's limit: every one in the file.
    MeshTooBig(Vec<OversizedMesh>),
    /// All the meshes together, or all the objects, are more than this reader takes on.
    TooMuch(String),
}

/// A mesh over [`MAX_MESH_VERTICES`] or [`MAX_MESH_TRIANGLES`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OversizedMesh {
    /// The mesh's name.
    pub name: String,
    /// The objects that use it.
    pub objects: Vec<String>,
    /// Its vertices, as the file counts them.
    pub vertices: usize,
    /// Its triangles.
    pub triangles: usize,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(why) => write!(f, "The file can't be read: {why}."),
            Self::Changed => f.write_str("The file changed while it was being read. Try again."),
            Self::FileTooBig => write!(
                f,
                "The file is over {} MB, the most this reader opens.",
                MAX_FILE_BYTES / (1024 * 1024)
            ),
            Self::NotGlb(why) => write!(f, "This isn't a .glb file (glTF 2.0): {why}."),
            Self::Broken(why) => write!(f, "The file is broken: {why}."),
            Self::Unsupported(why) => write!(f, "The file can't be read correctly: {why}."),
            Self::MeshTooBig(meshes) => {
                write!(
                    f,
                    "Studio takes at most {MAX_MESH_VERTICES} vertices and {MAX_MESH_TRIANGLES} triangles in one mesh. Over that:"
                )?;
                let shown = meshes.len().min(MAX_SHOWN);
                for (i, mesh) in meshes.iter().take(shown).enumerate() {
                    let end = if i + 1 == shown { "" } else { ";" };
                    write!(
                        f,
                        " mesh {} ({} vertices, {} triangles",
                        quoted(&mesh.name),
                        mesh.vertices,
                        mesh.triangles
                    )?;
                    if !mesh.objects.is_empty() {
                        let names = mesh.objects.iter().take(MAX_SHOWN);
                        let names: Vec<_> = names.map(|n| quoted(n)).collect();
                        write!(f, ", used by {}", names.join(", "))?;
                        and_more(f, mesh.objects.len())?;
                    }
                    write!(f, "){end}")?;
                }
                and_more(f, meshes.len())?;
                f.write_str(".")
            }
            Self::TooMuch(why) => write!(f, "The file holds too much: {why}."),
        }
    }
}

/// The most names one list in a message gives.
const MAX_SHOWN: usize = 10;

fn and_more(f: &mut fmt::Formatter<'_>, all: usize) -> fmt::Result {
    match all.checked_sub(MAX_SHOWN) {
        None | Some(0) => Ok(()),
        Some(more) => write!(f, " and {more} more"),
    }
}

impl std::error::Error for ReadError {}

/// A name from the file as a message may show it: in quotes, on one line, with control characters
/// and marks that reverse text escaped, and cut when long.
pub(crate) fn quoted(name: &str) -> String {
    const SHOWN: usize = 100;
    let cut: String = name.chars().take(SHOWN).collect();
    let more = if name.chars().nth(SHOWN).is_some() {
        "..."
    } else {
        ""
    };
    format!("{cut:?}{more}")
}

pub(crate) fn unsupported<T>(why: impl Into<String>) -> Result<T, ReadError> {
    Err(ReadError::Unsupported(why.into()))
}

pub(crate) fn broken<T>(why: impl Into<String>) -> Result<T, ReadError> {
    Err(ReadError::Broken(why.into()))
}
