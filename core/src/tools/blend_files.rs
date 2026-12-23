//! Hands a `.blend` file, and those it links to, to Blender as clean copies in a private folder
//! ([`betterstudio_toolkit::blend`] says why). This is the [reader](super::reader)'s side. Every path
//! in a file is checked by the daemon before anything looks at where it leads.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use betterstudio_protocol::text::one_line;
use betterstudio_protocol::{ErrorCode, OperationError};
use betterstudio_toolkit::blend::{
    Blend, BlendError, Facts, ImageFacts, ItemRef, MaterialFacts, NEWEST_KNOWN, ObjectFacts, Part,
    Side, TreeFacts,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::failure;
use super::reader::no_private_copy;

/// The most libraries one file may bring with it.
const MOST_LIBRARIES: usize = 1000;
/// The most bytes all the copies together may take on the disk: those the daemon makes, and those
/// that are made here.
pub(super) const MOST_COPIED: u64 = 4 * 1024 * 1024 * 1024;

/// What something in one of the files is known by: the number of the copy it is in, and its name.
/// What was packed into a file thing by thing counts as a copy of its own.
pub(super) type Key = (usize, Vec<u8>);

/// What is to be handed over.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Hand {
    /// The files the daemon looked at. The first is the one that was asked about.
    pub given: Vec<Given>,
    /// The folder for the clean copies.
    pub into: PathBuf,
    /// The Blender that is to open them: its major and minor version, and its whole name.
    pub blender: (u32, u32),
    pub blender_name: String,
    /// The bytes of the copies the daemon made, and the most that all copies may take.
    pub copied: u64,
    pub most_copied: u64,
}

/// A file the daemon looked at.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Given {
    /// Where it is, whole.
    pub path: String,
    /// Whether it is there. Then a copy is in the reader's folder, named after its place in the list.
    pub is_there: bool,
}

/// The name of the copy of a [`Given`] file.
pub(super) fn given_name(at: usize) -> String {
    format!("{at}.given")
}

/// What is missing before everything can be handed over.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Missing {
    pub files: Vec<Wanted>,
    /// The bytes of the copies the reader made so far.
    pub copied: u64,
}

/// A file that has to be looked at first.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Wanted {
    pub path: String,
    /// Its path as the file that links to it has it.
    pub filepath: String,
    /// That file, as the one that links to it has it, unless it is the one that was asked about.
    pub by: Option<String>,
}

/// The files that were handed over. The first is the one that was asked about.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Handed {
    pub files: Vec<HandedFile>,
    /// Why objects may be somewhere else in Blender than in its copy, for those that may.
    doubts: Vec<(Key, String)>,
    /// Where each thing is: in which file, and at which place in its [`Facts`].
    #[serde(skip)]
    objects: HashMap<Key, (usize, usize)>,
    #[serde(skip)]
    materials: HashMap<Key, (usize, usize)>,
    #[serde(skip)]
    groups: HashMap<Key, (usize, usize)>,
    #[serde(skip)]
    images: HashMap<Key, (usize, usize)>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct HandedFile {
    /// Where it is, whole.
    path: String,
    /// Its path as the file that links to it has it. Empty for the first.
    pub filepath: String,
    is_there: bool,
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

/// How far the readers of one run have come. A file can link to others, which only the daemon can look
/// at, and those to others again. Each is worked through once, however many times a reader starts.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    handed: Handed,
    /// Which number each library has, by where it is ([`place`]). A packed one counts as being where it
    /// was packed from, as in Blender.
    known: HashMap<String, usize>,
    /// The packed ones that nothing was found to need yet, with where their bytes are.
    waiting: HashMap<usize, PathBuf>,
    /// How many of the [`Hand::given`] files it has.
    given: usize,
    /// The bytes of the copies made here.
    copied: u64,
}

impl Handed {
    /// Makes the copies, named after their numbers. `folder` is the reader's own. If the daemon has to
    /// look at more files first, gives those, and goes on from here when it is asked again.
    pub(super) fn over(
        folder: &Path,
        hand: &Hand,
    ) -> Result<Result<Self, Missing>, OperationError> {
        let not_kept = |err: io::Error| no_private_copy(&err.to_string());
        let Some(asked) = hand.given.first() else {
            return Err(no_private_copy("it was given no file"));
        };
        let mut progress = match fs::read(folder.join(PROGRESS)) {
            Ok(kept) => serde_json::from_slice(&kept).map_err(|err| not_kept(err.into()))?,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                let mut new = Progress::default();
                new.known.insert(place(&asked.path), 0);
                let first = HandedFile::new(asked.path.clone(), String::new(), true);
                new.handed.files.push(first);
                new
            }
            Err(err) => return Err(not_kept(err)),
        };
        // The files still to be read, with where their bytes are.
        let mut left = Vec::new();
        for (at, given) in hand.given.iter().enumerate().skip(progress.given) {
            let Some(&number) = progress.known.get(&place(&given.path)) else {
                return Err(no_private_copy("it was given a file it didn't ask for"));
            };
            progress.handed.files[number].is_there = given.is_there;
            if given.is_there {
                left.push((number, folder.join(given_name(at))));
            }
        }
        progress.given = hand.given.len();
        let mut wanted = Vec::new();
        while let Some((n, source)) = left.pop() {
            let (mut new, facts) = progress.hand_over(folder, hand, n, &source, &mut left)?;
            fs::File::create(folder.join(facts_name(n)))
                .and_then(|file| Ok(serde_json::to_writer(io::BufWriter::new(file), &facts)?))
                .map_err(not_kept)?;
            wanted.append(&mut new);
        }
        if !wanted.is_empty() {
            fs::write(folder.join(PROGRESS), json!(progress).to_string()).map_err(not_kept)?;
            return Ok(Err(Missing {
                files: wanted,
                copied: progress.copied,
            }));
        }
        let mut handed = progress.handed;
        for (n, file) in handed.files.iter_mut().enumerate() {
            match fs::read(folder.join(facts_name(n))) {
                Ok(facts) => {
                    let facts = serde_json::from_slice(&facts);
                    file.facts = facts.map_err(|err| not_kept(err.into()))?;
                }
                // Nothing was read of a file that isn't there.
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(not_kept(err)),
            }
        }
        handed.doubts = handed.find_doubts();
        for file in &mut handed.files {
            (file.facts.doubts, file.facts.leans) = Default::default();
        }
        handed.find_all();
        Ok(Ok(handed))
    }

    /// Keeps what is known of the files in the reader's folder, for a later one.
    pub(super) fn keep(&self, folder: &Path) -> io::Result<()> {
        let file = fs::File::create(folder.join(KEPT))?;
        serde_json::to_writer(io::BufWriter::new(file), self)?;
        Ok(())
    }

    pub(super) fn kept(folder: &Path) -> io::Result<Self> {
        let mut handed: Self = serde_json::from_slice(&fs::read(folder.join(KEPT))?)?;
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

    /// Why objects may be somewhere else in Blender than in its copy, for those that may.
    pub(super) fn doubts(&self) -> HashMap<&Key, &str> {
        let doubts = self.doubts.iter();
        doubts.map(|(key, why)| (key, &**why)).collect()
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
        let missing = |file: &&HandedFile| !file.is_there && !file.is_inside;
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
        let mut known: HashSet<Key> = HashSet::new();
        let mut seen: HashSet<Key> = HashSet::new();
        let mut left: Vec<(usize, &TreeFacts)> = Vec::new();
        if let Some((file, at)) = self.materials.get(material) {
            left.push((*file, &self.files[*file].facts.materials[*at].tree));
        }
        while let Some((file, tree)) = left.pop() {
            is_procedural |= tree.is_procedural;
            let key = |item: &ItemRef| (self.files[file].number(file, item), item.name.clone());
            for image in &tree.images {
                let key = key(image);
                if !known.contains(&key)
                    && let Some((file, at)) = self.images.get(&key)
                {
                    known.insert(key.clone());
                    let from = Path::new(&self.files[*file].path).parent();
                    let found = &self.files[*file].facts.images[*at];
                    images.push((key, found, from.unwrap_or(Path::new(""))));
                }
            }
            for group in &tree.groups {
                let key = key(group);
                if let Some((file, at)) = self.groups.get(&key)
                    && seen.insert(key.clone())
                {
                    left.push((*file, &self.files[*file].facts.groups[*at].1));
                }
            }
        }
        (images, is_procedural)
    }

    fn find_doubts(&self) -> Vec<(Key, String)> {
        const GONE: &str = "it comes from a file that isn't there";
        type Node = (Side, Key);
        let node = |n: usize, part: &Part| -> Node {
            let file = self.files[n].number(n, &part.item);
            (part.side, (file, part.item.name.clone()))
        };
        let objects: HashSet<Key> = (self.files.iter().enumerate())
            .flat_map(|(n, file)| {
                let objects = file.facts.objects.iter();
                objects.map(move |object| (file.number(n, &object.item), object.item.name.clone()))
            })
            .collect();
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
                begin(node(n, part), reason);
            }
        }
        let mut leaning: HashMap<Node, Vec<(Node, Option<&str>)>> = HashMap::new();
        for (n, file) in self.files.iter().enumerate() {
            for lean in &file.facts.leans {
                let on = node(n, &lean.on);
                let is_object = matches!(lean.on.side, Side::Place | Side::Bones);
                if is_object && !objects.contains(&on.1) {
                    begin(on.clone(), GONE);
                }
                let what = (node(n, &lean.what), lean.why.as_deref());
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
}

impl HandedFile {
    fn new(path: String, filepath: String, is_there: bool) -> Self {
        Self {
            path,
            filepath,
            is_there,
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

impl Progress {
    /// Makes the copy of file number `n`, whose bytes are in `source`, and gives what is in it. The
    /// files it links to get their numbers. Of those, the packed ones are added to `left`, and the ones
    /// that nobody has looked at are given.
    fn hand_over(
        &mut self,
        folder: &Path,
        hand: &Hand,
        n: usize,
        source: &Path,
        left: &mut Vec<(usize, PathBuf)>,
    ) -> Result<(Vec<Wanted>, Facts), OperationError> {
        let filepath = self.handed.files[n].filepath.clone();
        let who = match n {
            0 => Who::Asked,
            _ => Who::Linked(&filepath),
        };
        let refuse = |err| who.error(err, &hand.blender_name);
        let plain = folder.join("plain");
        let blend = Blend::open(source, &plain, hand.blender).map_err(&refuse)?;
        let from = PathBuf::from(&self.handed.files[n].path);
        let from = from.parent().unwrap_or(Path::new(""));
        let mut wanted = Vec::new();
        let mut numbers = Vec::new();
        for library in blend.libraries().map_err(&refuse)? {
            let at = absolute(&library.filepath, from);
            // Blender notes all libraries of the file it opens, with what is packed in it. Whatever
            // links to one of those, at any depth, gets that. It never looks at what a library itself
            // has packed.
            let is_packed = library.is_packed() && n == 0;
            let is_inside = library.is_inside || is_packed;
            let known = self.known.get(&place(&at)).copied();
            // A file can have an older one packed that was in the place where it is itself now.
            let known = known.filter(|known| !is_inside || is_packed && *known != 0);
            if let Some(known) = known {
                left.extend(self.waiting.remove(&known).map(|packed| (known, packed)));
                numbers.push(known);
                continue;
            }
            let number = self.handed.files.len();
            if number > MOST_LIBRARIES {
                return Err(refuse(BlendError::Unsupported(
                    "it links to too many files",
                )));
            }
            let filepath = library.filepath.replace('\\', "/");
            if is_packed || !is_inside {
                self.known.entry(place(&at)).or_insert(number);
            }
            if is_packed {
                let into = folder.join(format!("{number}.packed"));
                blend.unpack_library(&library, &into).map_err(&refuse)?;
                self.copied += size(&into);
                // Only another library may need it.
                if library.is_inside {
                    self.waiting.insert(number, into);
                } else {
                    left.push((number, into));
                }
            } else if !is_inside {
                wanted.push(Wanted {
                    path: at.clone(),
                    filepath: filepath.clone(),
                    by: (n != 0).then(|| self.handed.files[n].filepath.clone()),
                });
            }
            let mut file = HandedFile::new(at, filepath, false);
            file.is_inside = is_inside;
            self.handed.files.push(file);
            numbers.push(number);
        }
        let copies: Vec<String> = numbers.iter().map(|n| copy_path(&hand.into, *n)).collect();
        let copy = PathBuf::from(copy_path(&hand.into, n));
        // This looks at what is kept more closely, so a file made to do harm ends here.
        blend.write_clean(&copy, &copies).map_err(&refuse)?;
        self.copied += size(&copy);
        let facts = blend.facts().map_err(&refuse)?;
        if self.copied + hand.copied > hand.most_copied {
            return Err(too_much_copied(hand.most_copied));
        }
        self.handed.files[n].libraries = numbers;
        // It can be large, and nothing needs it any more.
        drop(blend);
        gone(&plain)?;
        Ok((wanted, facts))
    }
}

/// The refusal of a file whose copies would take more than `most` bytes.
pub(super) fn too_much_copied(most: u64) -> OperationError {
    failure(
        ErrorCode::InvalidRequest,
        format!(
            "`file` and the files it links to are too large together: the copies that Blender would need \
             take more than {} GB unpacked. Inspect some of the linked files by themselves, and leave \
             them out of this one",
            most >> 30
        ),
        json!({ "field": "file", "reason": "too_large" }),
    )
}

/// The file in the reader's folder that holds its [`Progress`].
const PROGRESS: &str = "progress.json";

/// The name of the file there with what is in file number `n`.
fn facts_name(n: usize) -> String {
    format!("{n}.facts")
}

/// The file in the reader's folder that [`Handed::keep`] writes.
const KEPT: &str = "known.json";

fn gone(path: &Path) -> Result<(), OperationError> {
    match fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(no_private_copy(&format!(
            "an old private copy couldn't be removed: {err}"
        ))),
        _ => Ok(()),
    }
}

fn size(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |copy| copy.len())
}

fn copy_path(folder: &Path, number: usize) -> String {
    let path = folder.join(format!("{number}.blend"));
    path.to_string_lossy().into_owned()
}

/// What a library is known by. Blender compares paths letter by letter, on Windows in either case.
fn place(path: &str) -> String {
    if cfg!(windows) {
        path.to_ascii_lowercase()
    } else {
        path.to_string()
    }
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

impl Who<'_> {
    fn error(&self, err: BlendError, version: &str) -> OperationError {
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
            BlendError::TooLarge(what) => (
                ErrorCode::InvalidRequest,
                "too_large",
                format!("{who} is too large to inspect: {what}"),
            ),
            BlendError::Io(_) => {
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
