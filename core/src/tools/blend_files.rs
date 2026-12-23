//! Hands a `.blend` file, and those it links to, to Blender as clean copies in a private folder
//! ([`betterstudio_toolkit::blend`] says why). Every path in a file is checked here before anything
//! looks at where it leads.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Component, Path, PathBuf};

use betterstudio_protocol::text::one_line;
use betterstudio_protocol::{ErrorCode, OperationError};
use betterstudio_toolkit::blend::{
    Blend, BlendError, Facts, ImageFacts, ItemRef, MaterialFacts, NEWEST_KNOWN, ObjectFacts, Part,
    Side, TreeFacts,
};
use serde_json::json;

use super::blender::Found;
use super::reuse::{self, Seen, Source};
use super::{ToolRun, failure};

/// The most libraries one file may bring with it.
const MOST_LIBRARIES: usize = 1000;
/// The most bytes all the copies together may take on the disk.
const MOST_COPIED: u64 = 4 * 1024 * 1024 * 1024;

/// What something in one of the files is known by: the number of the copy it is in, and its name.
/// What was packed into a file thing by thing counts as a copy of its own.
pub(super) type Key = (usize, Vec<u8>);

/// The files that were handed over. The first is the one that was asked about.
#[derive(Debug, Default)]
pub(super) struct Handed {
    pub files: Vec<HandedFile>,
    /// Where each thing is: in which file, and at which place in its [`Facts`].
    objects: HashMap<Key, (usize, usize)>,
    materials: HashMap<Key, (usize, usize)>,
    groups: HashMap<Key, (usize, usize)>,
    images: HashMap<Key, (usize, usize)>,
}

#[derive(Debug)]
pub(super) struct HandedFile {
    /// Where it is, whole.
    path: String,
    /// Its path as the file that links to it has it. Empty for the first.
    pub filepath: String,
    /// What was read there.
    seen: Seen,
    /// Nothing looked for it: all that is used of it is in the file that links to it.
    pub is_inside: bool,
    facts: Facts,
    /// The numbers of its libraries.
    libraries: Vec<usize>,
}

/// How a file is spoken of.
enum Who<'a> {
    Asked,
    Linked(&'a str),
}

impl Handed {
    /// Makes the copies in `folder`, named after their numbers. `path` is the whole path of the file
    /// that was asked about, as [`ProjectRoots::spelled`] gives it, and was checked.
    ///
    /// [`ProjectRoots::spelled`]: crate::paths::ProjectRoots::spelled
    pub(super) fn over(
        run: &ToolRun<'_>,
        folder: &Path,
        path: &str,
        blender: &Found,
    ) -> Result<Self, OperationError> {
        let mut handed = Self::default();
        let mut source = folder.join("0.source");
        let seen = reuse::copy(run, Path::new(path), &source)?;
        if !matches!(seen, Seen::File { .. }) {
            return Err(changed("the file"));
        }
        handed
            .files
            .push(HandedFile::new(path.into(), String::new(), seen));
        // The files still to be read, with where their bytes are.
        let mut left = vec![0];
        let mut copied = 0;
        while let Some(n) = left.pop() {
            if n > 0 {
                source = folder.join(format!("{n}.source"));
            }
            let who = match n {
                0 => Who::Asked,
                _ => Who::Linked(&handed.files[n].filepath),
            };
            let refuse = |err| who.error(run, err, blender);
            let plain = folder.join(format!("{n}.plain"));
            let (major, minor, _) = blender.version.number;
            let clock = || run.check_time().is_ok();
            let blend = Blend::open(&source, &plain, (major, minor), &clock).map_err(&refuse)?;
            let facts = blend.facts().map_err(&refuse)?;
            let from = PathBuf::from(&handed.files[n].path);
            let from = from.parent().unwrap_or(Path::new(""));
            let mut numbers = Vec::new();
            let mut new = Vec::new();
            for library in blend.libraries().map_err(&refuse)? {
                let at = absolute(&library.filepath, from);
                let known = |file: &HandedFile| !file.is_inside && file.path == at;
                let known = handed.files.iter().chain(&new).position(known);
                if let Some(known) = known.filter(|_| !library.is_inside) {
                    numbers.push(known);
                    continue;
                }
                let number = handed.files.len() + new.len();
                if number > MOST_LIBRARIES {
                    return Err(refuse(BlendError::Unsupported(
                        "it links to too many files",
                    )));
                }
                let filepath = library.filepath.replace('\\', "/");
                let into = folder.join(format!("{number}.source"));
                let seen = if library.is_inside {
                    Seen::Missing
                } else if library.is_packed() {
                    blend.unpack_library(&library, &into).map_err(&refuse)?;
                    left.push(number);
                    Seen::Missing
                } else {
                    let seen = look_at_library(run, &at, &filepath, &into)?;
                    if matches!(seen, Seen::File { .. }) {
                        left.push(number);
                    }
                    seen
                };
                let mut file = HandedFile::new(at, filepath, seen);
                file.is_inside = library.is_inside || library.is_packed();
                new.push(file);
                numbers.push(number);
            }
            let copies: Vec<String> = numbers.iter().map(|n| copy_path(folder, *n)).collect();
            blend
                .write_clean(Path::new(&copy_path(folder, n)), &copies)
                .map_err(&refuse)?;
            copied += fs::metadata(copy_path(folder, n)).map_or(0, |copy| copy.len());
            if copied > MOST_COPIED {
                return Err(refuse(BlendError::TooLarge));
            }
            drop(blend);
            // They can be large, and nothing needs them any more.
            for done in [&source, &plain] {
                let _ = fs::remove_file(done);
            }
            handed.files[n].facts = facts;
            handed.files[n].libraries = numbers;
            handed.files.append(&mut new);
        }
        handed.find_all();
        Ok(handed)
    }

    fn find_all(&mut self) {
        for (n, file) in self.files.iter().enumerate() {
            let key = |item: &ItemRef| (file.number(n, item), item.name.clone());
            for (at, object) in file.facts.objects.iter().enumerate() {
                self.objects.insert(key(&object.item), (n, at));
            }
            for (at, material) in file.facts.materials.iter().enumerate() {
                self.materials.insert(key(&material.item), (n, at));
            }
            for (at, (group, _)) in file.facts.groups.iter().enumerate() {
                self.groups.insert(key(group), (n, at));
            }
            for (at, image) in file.facts.images.iter().enumerate() {
                self.images.insert(key(&image.item), (n, at));
            }
        }
    }

    /// The whole path of the copy Blender is to open.
    pub(super) fn copy(folder: &Path) -> String {
        copy_path(folder, 0)
    }

    /// What the file that was asked about holds.
    pub(super) fn facts(&self) -> &Facts {
        &self.files[0].facts
    }

    /// Whether any of the files carries scripts.
    pub(super) fn has_scripts(&self) -> bool {
        self.files.iter().any(|file| file.facts.has_scripts)
    }

    /// The newest Blender that saved one of the files, if this knows less about it than Blender does.
    pub(super) fn newer_than_known(&self) -> Option<(u32, u32)> {
        let versions = self.files.iter().map(|file| file.facts.saved_by);
        versions.max().filter(|version| *version > NEWEST_KNOWN)
    }

    /// The files that aren't there, as the files that link to them have them.
    pub(super) fn missing(&self) -> impl Iterator<Item = &str> {
        let missing = |file: &&HandedFile| file.seen == Seen::Missing && !file.is_inside;
        self.files
            .iter()
            .filter(missing)
            .map(|file| file.filepath.as_str())
    }

    /// The files it links to, directly or not, as the files that link to them have them.
    pub(super) fn libraries(&self) -> Vec<String> {
        let files = self.files.iter().skip(1).filter(|file| !file.is_inside);
        let mut found: Vec<String> = files.map(|file| file.filepath.clone()).collect();
        found.sort();
        found
    }

    /// The library that something file number `n` refers to is in, if it isn't in that file.
    pub(super) fn linked_from(&self, n: usize, item: &ItemRef) -> Option<&str> {
        let number = self.files[n].number(n, item);
        (number != n).then(|| self.files[number].filepath.as_str())
    }

    pub(super) fn object(&self, key: &Key) -> Option<&ObjectFacts> {
        let (file, at) = self.objects.get(key)?;
        Some(&self.files[*file].facts.objects[*at])
    }

    pub(super) fn material(&self, key: &Key) -> Option<&MaterialFacts> {
        let (file, at) = self.materials.get(key)?;
        Some(&self.files[*file].facts.materials[*at])
    }

    /// The images a material uses, in node groups too, and whether it uses a texture that is worked
    /// out. Each image comes with the folder its path counts from.
    pub(super) fn used_by(&self, material: &Key) -> (Vec<(Key, &ImageFacts, &Path)>, bool) {
        let mut images = Vec::new();
        let mut is_procedural = false;
        let mut seen: Vec<Key> = Vec::new();
        let mut left: Vec<(usize, &TreeFacts)> = Vec::new();
        if let Some((file, at)) = self.materials.get(material) {
            left.push((*file, &self.files[*file].facts.materials[*at].tree));
        }
        while let Some((file, tree)) = left.pop() {
            is_procedural |= tree.is_procedural;
            let key = |item: &ItemRef| (self.files[file].number(file, item), item.name.clone());
            for image in &tree.images {
                let key = key(image);
                if images.iter().any(|(known, _, _)| *known == key) {
                    continue;
                }
                if let Some((file, at)) = self.images.get(&key) {
                    let from = Path::new(&self.files[*file].path).parent();
                    let found = &self.files[*file].facts.images[*at];
                    images.push((key, found, from.unwrap_or(Path::new(""))));
                }
            }
            for group in &tree.groups {
                let key = key(group);
                if let Some((file, at)) = self.groups.get(&key)
                    && !seen.contains(&key)
                {
                    left.push((*file, &self.files[*file].facts.groups[*at].1));
                    seen.push(key);
                }
            }
        }
        (images, is_procedural)
    }

    /// Why objects may be somewhere else in Blender than in its copy, for those that may.
    pub(super) fn doubts(&self) -> HashMap<Key, String> {
        const GONE: &str = "it comes from a file that isn't there";
        type Node = (Side, Key);
        let node = |n: usize, part: &Part| -> Node {
            let file = self.files[n].number(n, &part.item);
            (part.side, (file, part.item.name.clone()))
        };
        // Everything is gone through in the order of the files, so that the same file always gives
        // the same words. Each doubt comes with the name of what it began with.
        let mut why: HashMap<Node, (Key, &str)> = HashMap::new();
        let mut left = VecDeque::new();
        let mut begin = |node: Node, reason| {
            if !why.contains_key(&node) {
                why.insert(node.clone(), (node.1.clone(), reason));
                left.push_back(node);
            }
        };
        for (n, file) in self.files.iter().enumerate() {
            for (part, reason) in &file.facts.doubts {
                begin(node(n, part), *reason);
            }
        }
        let mut leaning: HashMap<Node, Vec<(Node, Option<&str>)>> = HashMap::new();
        for (n, file) in self.files.iter().enumerate() {
            for lean in &file.facts.leans {
                let on = node(n, &lean.on);
                let is_object = matches!(lean.on.side, Side::Place | Side::Bones);
                if is_object && !self.objects.contains_key(&on.1) {
                    begin(on.clone(), GONE);
                }
                let what = (node(n, &lean.what), lean.why);
                leaning.entry(on).or_default().push(what);
            }
        }
        while let Some(on) = left.pop_front() {
            let (first, reason) = why[&on].clone();
            for (node, own) in leaning.remove(&on).unwrap_or_default() {
                if !why.contains_key(&node) {
                    let found = match own {
                        Some(own) => (node.1.clone(), own),
                        None => (first.clone(), reason),
                    };
                    why.insert(node.clone(), found);
                    left.push_back(node);
                }
            }
        }
        let places = why
            .into_iter()
            .filter(|((side, _), _)| *side == Side::Place);
        let words = places.map(|((_, key), (first, reason))| {
            let words = if first == key {
                reason.to_string()
            } else {
                let first = one_line(&String::from_utf8_lossy(&first.1));
                format!("it follows {first:?}, and of that one: {reason}")
            };
            (key, words)
        });
        words.collect()
    }

    /// The files the answer comes from, after they were looked at once more: if one isn't what it was
    /// when it was copied, there is no answer.
    pub(super) fn sources(&self, run: &ToolRun<'_>) -> Result<Vec<Source>, OperationError> {
        let mut sources = Vec::new();
        for (n, file) in self.files.iter().enumerate() {
            if file.is_inside {
                continue;
            }
            if reuse::look(run, &file.path)? != file.seen {
                return Err(changed(if n == 0 {
                    "the file"
                } else {
                    "a file it links to"
                }));
            }
            sources.push(Source {
                path: file.path.clone(),
                seen: file.seen.clone(),
            });
        }
        Ok(sources)
    }
}

impl HandedFile {
    fn new(path: String, filepath: String, seen: Seen) -> Self {
        Self {
            path,
            filepath,
            seen,
            is_inside: false,
            facts: Facts::default(),
            libraries: Vec::new(),
        }
    }

    /// The number of the copy that holds something this file, number `n`, refers to.
    fn number(&self, n: usize, item: &ItemRef) -> usize {
        let library = item.library.and_then(|at| self.libraries.get(at));
        library.copied().unwrap_or(n)
    }
}

fn copy_path(folder: &Path, number: usize) -> String {
    let path = folder.join(format!("{number}.blend"));
    path.to_string_lossy().into_owned()
}

/// Where a path stored in a `.blend` file leads. `//` is the folder that file is in.
pub(super) fn absolute(stored: &str, folder: &Path) -> String {
    let joined = match stored.strip_prefix("//") {
        Some(rest) if cfg!(windows) => folder.join(rest.replace('/', r"\")),
        Some(rest) => folder.join(rest.replace('\\', "/")),
        None => folder.join(stored),
    };
    // By its words alone, as Blender does: nothing has checked yet that it may be looked at.
    let mut path = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                path.pop();
            }
            part => path.push(part),
        }
    }
    path.to_string_lossy().into_owned()
}

/// Copies a library into `into`, if it is a file that may be read.
fn look_at_library(
    run: &ToolRun<'_>,
    path: &str,
    filepath: &str,
    into: &Path,
) -> Result<Seen, OperationError> {
    let refuse = |code, reason: &str, why: &str| {
        Err(failure(
            code,
            format!("`file` links to {:?}, {why}", one_line(filepath)),
            json!({ "field": "file", "reason": reason }),
        ))
    };
    match reuse::look_and_copy(run, path, into)? {
        Seen::Outside => refuse(
            ErrorCode::PathOutsideProject,
            "linked_file_outside",
            "which is outside the project or this session's scope. It wasn't opened",
        ),
        Seen::TooBig => refuse(
            ErrorCode::InvalidRequest,
            "too_large",
            "which is over the tool's file size limit",
        ),
        Seen::Unreadable => refuse(
            ErrorCode::InvalidRequest,
            "linked_file_unreadable",
            "which is there but can't be read. Check who may read it",
        ),
        seen => Ok(seen),
    }
}

impl Who<'_> {
    fn error(&self, run: &ToolRun<'_>, err: BlendError, blender: &Found) -> OperationError {
        // Its folder goes on what is wrong with the file, not on what is wrong here.
        if let Err(late) = run.check_time() {
            return late;
        }
        let version = &blender.version.name;
        let (who, linked) = match self {
            Who::Asked => ("`file`".to_string(), false),
            Who::Linked(path) => (
                format!("{:?}, which `file` links to,", one_line(path)),
                true,
            ),
        };
        let (code, reason, words) = match err {
            BlendError::NotABlend => (
                ErrorCode::InvalidRequest,
                "not_a_blend",
                format!(
                    "{who} isn't a .blend file. If the project uses Git LFS, it may not have been \
                     fetched yet"
                ),
            ),
            BlendError::Newer(saved_by) => {
                return failure(
                    ErrorCode::CapabilityUnavailable,
                    format!(
                        "{who} was saved by Blender {saved_by}, and the one here is {version}, which \
                         can't read all of it. Nothing is wrong with the file. Ask the person to \
                         install Blender {saved_by} or later"
                    ),
                    json!({
                        "reason": "blender_too_old_for_file",
                        "saved_by": saved_by,
                        "blender": version,
                    }),
                );
            }
            BlendError::Unsupported(what) => (
                ErrorCode::InvalidRequest,
                "unsupported_file",
                format!("{who} can't be inspected: {what}"),
            ),
            BlendError::Damaged(what) => (
                ErrorCode::InvalidRequest,
                "cant_open",
                format!("{who} can't be opened, so it is probably damaged: {what}"),
            ),
            BlendError::TooLarge => (
                ErrorCode::InvalidRequest,
                "too_large",
                format!("{who} is too large once it is unpacked, or the files it links to are"),
            ),
            BlendError::TimeIsUp | BlendError::Io(_) => {
                return failure(
                    ErrorCode::Internal,
                    format!("a private copy of {who} couldn't be made: {err}"),
                    json!({ "reason": "no_private_copy" }),
                );
            }
        };
        let mut details = json!({ "field": "file", "reason": reason });
        if linked && let Who::Linked(path) = self {
            details["linked_file"] = json!(one_line(path));
        }
        failure(code, words, details)
    }
}

pub(super) fn changed(what: &str) -> OperationError {
    OperationError {
        retriable: true,
        ..failure(
            ErrorCode::Internal,
            format!(
                "{what} changed while it was read, so there is no answer for either version; run it \
                 again"
            ),
            json!({ "reason": "file_changed" }),
        )
    }
}
