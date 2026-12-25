//! Search by meaning (roadmap 2H): the model it needs, what that model made of each passage, and
//! where both are kept. How a search uses them is in [`crate::search`].
//!
//! - [`fetch_model`] downloads the model. Only a person's command calls it.
//! - [`prepare`] has the model read every passage of the snapshot in use, once. That takes minutes.
//! - [`standing`] says whether a search can use both.
//!
//! They are kept in a folder beside the snapshot's, not in it: an older BetterStudio refuses a
//! knowledge folder with a file that it doesn't know. What was prepared belongs to exactly one copy
//! of the sources, one model and one list of our own findings. With any other it isn't used, and the
//! search goes by words alone. It holds only numbers, and those are made from other people's text:
//! never commit or share them.

use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind as Kind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use betterstudio_protocol::digest::{sha256_hex, sha256_hex_of};
use betterstudio_text_meaning::{TextMeaning, Vector, WIDTH};

use crate::download::Download;
use crate::error::{Error, ErrorKind, Result};
use crate::lookup::names::Names;
use crate::place::{Place, replace};
use crate::search::{Findings, texts};
use crate::store::{Snapshot, Standing as Copy};

/// What a person runs to get it.
pub const FETCH_MODEL: &str = "betterstudio knowledge fetch-model";

const MODEL: &str = "model_quantized.onnx";
const TOKENIZER: &str = "tokenizer.json";
/// What the model made of each passage.
const NUMBERS: &str = "prepared";
const LOCK: &str = "prepare.lock";
/// A file that isn't complete yet. What a command that was cut off left of it is written over.
const NEW: &str = "unfinished";
/// Written first in a new or empty folder. Without it, a folder isn't BetterStudio's to change.
const OURS: &str = "BetterStudio search by meaning.txt";
const OURS_TEXT: &str = "BetterStudio keeps the model for its search by meaning in this folder, and \
     what that model made of its copy of outside sources.\nDelete the folder to search by words \
     alone again. Never commit or share what is in it.\n";
/// The first word of [`NUMBERS`]. Another number after it means another way to make them.
const FORMAT: &str = "betterstudio-meaning-1";
/// More threads than this would need more memory than the search may take. Each has about 30 MB.
const MOST_THREADS: usize = 4;

/// One file of the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFile {
    /// Where it is downloaded from.
    pub url: String,
    /// Its SHA-256.
    pub sha256: String,
}

/// The model at one exact version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    /// Its weights.
    pub weights: ModelFile,
    /// The list of the tokens it knows.
    pub tokenizer: ModelFile,
}

impl Default for Model {
    /// The one that this BetterStudio uses.
    fn default() -> Self {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(model) = crate::testing::model() {
            return model;
        }
        Self::pinned()
    }
}

impl Model {
    /// all-MiniLM-L6-v2 in 8 bits, Apache-2.0, 24 MB together. The trial of 2H chose it
    /// (`docs/survey/2H-search-by-meaning/`), and how alike two texts must be was measured with it.
    /// With another model that has to be done again.
    pub fn pinned() -> Self {
        let at = "https://huggingface.co/Xenova/all-MiniLM-L6-v2/resolve/\
                  751bff37182d3f1213fa05d7196b954e230abad9";
        Self {
            weights: ModelFile {
                url: format!("{at}/onnx/{MODEL}"),
                sha256: "afdb6f1a0e45b715d0bb9b11772f032c399babd23bfc31fed1c170afc848bdb1".into(),
            },
            tokenizer: ModelFile {
                url: format!("{at}/{TOKENIZER}"),
                sha256: "da0e79933b9ed51798a3ae27893d3c5fa4a201126cef75586296df9b4d2c62a0".into(),
            },
        }
    }

    fn files(&self) -> [(&'static str, &ModelFile); 2] {
        [(MODEL, &self.weights), (TOKENIZER, &self.tokenizer)]
    }
}

/// Whether a search can go by meaning too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// It can.
    Ready,
    /// There is no model on this computer.
    NoModel,
    /// A file of the model isn't as it was downloaded.
    ModelDamaged,
    /// The model hasn't read this copy of the sources yet, or not for this BetterStudio.
    NotPrepared,
    /// It has, but what it made of them isn't as it was saved.
    PreparedDamaged,
}

/// The folder beside `place`'s.
pub fn folder(place: &Place) -> PathBuf {
    let mut name = place.root().file_name().unwrap_or_default().to_os_string();
    name.push("-meaning");
    place.root().with_file_name(name)
}

/// The turn to change the folder. Held until dropped, also by a crash.
struct Change {
    folder: PathBuf,
    lock: File,
}

impl Drop for Change {
    /// As for the snapshot's folder: closing the file isn't enough.
    fn drop(&mut self) {
        let _ = self.lock.unlock();
    }
}

impl Change {
    fn begin(place: &Place) -> Result<Self> {
        let folder = folder(place);
        // It must not be in a project either, whatever a link in its place leads to.
        let folder = Place::at(folder)?.root().to_path_buf();
        let failed = |err: io::Error| Error::io("make the folder for the search by meaning", &err);
        let is_ours = folder.join(OURS).is_file();
        let holds_something = match fs::read_dir(&folder) {
            Ok(mut entries) => entries.next().is_some(),
            Err(err) if err.kind() == Kind::NotFound => false,
            Err(err) => return Err(failed(err)),
        };
        if holds_something && !is_ours {
            return Err(Error::new(
                ErrorKind::Place,
                format!(
                    "{} holds something BetterStudio didn't put there, so nothing in it was \
                     changed. Move it away and try again",
                    folder.display()
                ),
            ));
        }
        let mut make = fs::DirBuilder::new();
        make.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(&folder).map_err(failed)?;
        fs::write(folder.join(OURS), OURS_TEXT).map_err(failed)?;
        // If a repository is ever made around this folder, Git still leaves it alone.
        fs::write(folder.join(".gitignore"), "*\n").map_err(failed)?;
        let mut open = File::options();
        let open = open.create(true).truncate(false).write(true);
        let lock = open.open(folder.join(LOCK)).map_err(failed)?;
        match lock.try_lock() {
            Ok(()) => Ok(Self { folder, lock }),
            Err(TryLockError::WouldBlock) => Err(Error::new(
                ErrorKind::Busy,
                "another BetterStudio is already preparing the search by meaning. Wait until it is \
                 done",
            )),
            Err(TryLockError::Error(err)) => Err(failed(err)),
        }
    }

    /// Puts the finished file `new` in the place of `name`.
    fn put(&self, name: &str) -> Result<()> {
        replace(&self.folder.join(NEW), &self.folder.join(name))
            .map_err(|err| Error::io(format!("save {name} for the search by meaning"), &err))
    }

    /// Deletes the unfinished file, if there is one.
    fn clean(&self) {
        let _ = fs::remove_file(self.folder.join(NEW));
    }
}

/// Whether the file has this SHA-256. False when there is none.
fn is_whole(path: &Path, sha256: &str) -> Result<bool> {
    match File::open(path).and_then(sha256_hex_of) {
        Ok((found, _)) => Ok(found == sha256),
        Err(err) if err.kind() == Kind::NotFound => Ok(false),
        Err(err) => Err(Error::io("read the model", &err)),
    }
}

/// Downloads the files of `model` that aren't there yet, or are damaged. Each is only kept when its
/// SHA-256 is the expected one. Returns whether anything was downloaded.
///
/// Only a person's command calls this. Nothing an agent can reach through BetterStudio may: the
/// core refuses everything that uses the internet (decision 0006 rule 8).
pub fn fetch_model(
    place: &Place,
    model: &Model,
    download: &dyn Download,
    progress: &mut dyn FnMut(&str),
) -> Result<bool> {
    let change = Change::begin(place)?;
    let mut fetched = false;
    for (name, file) in model.files() {
        if is_whole(&change.folder.join(name), &file.sha256)? {
            continue;
        }
        progress(&format!("fetching the model's {name}"));
        let new = change.folder.join(NEW);
        let done = download.get(&file.url, &new).and_then(|()| {
            if is_whole(&new, &file.sha256)? {
                return change.put(name);
            }
            Err(Error::new(
                ErrorKind::Download,
                format!(
                    "stopped: what {} sent isn't the file that BetterStudio expects, so it wasn't \
                     kept. The search goes by words alone, as before",
                    file.url
                ),
            ))
        });
        if done.is_err() {
            change.clean();
        }
        done?;
        fetched = true;
    }
    Ok(fetched)
}

/// Whether the model's files are there. They can still be damaged.
pub fn has_model(place: &Place) -> bool {
    let folder = folder(place);
    folder.join(MODEL).is_file() && folder.join(TOKENIZER).is_file()
}

/// Has the model read every passage of the snapshot in use, for searches with `findings`. Returns
/// false when it already had. What there was before stays until the new one is complete, and one that
/// is cut off leaves nothing.
pub fn prepare(
    place: &Place,
    model: &Model,
    findings: &Findings,
    progress: &mut (dyn FnMut(&str) + Send),
) -> Result<bool> {
    let change = Change::begin(place)?;
    let snapshot = place.open_checked()?;
    if snapshot.manifest().standing() == Copy::Wrong {
        return Err(Error::new(
            ErrorKind::Damaged,
            "this computer's knowledge snapshot isn't what its commits give, so there is nothing to \
             prepare. Run `betterstudio knowledge fetch` first",
        ));
    }
    let texts = texts(&snapshot, &Names::read(&snapshot)?, findings)?;
    let key = key(&snapshot.manifest().content_id, model, &texts);
    drop(snapshot);
    if read_numbers(&change.folder, &key, texts.len()).is_ok() {
        return Ok(false);
    }
    let reader = read_model(&change.folder, model).map_err(|_| {
        Error::new(
            ErrorKind::Damaged,
            format!(
                "the model for the search by meaning is missing or damaged. Run `{FETCH_MODEL}` in \
                 a terminal"
            ),
        )
    })?;
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let all = texts.len();
    let told = std::sync::Mutex::new((0, progress));
    let tell = |done: usize| {
        let Ok(mut told) = told.lock() else { return };
        let tenths = done * 10 / all.max(1);
        if tenths > told.0 && tenths < 10 {
            told.0 = tenths;
            (told.1)(&format!("read {tenths}0% of {all} passages"));
        }
    };
    let numbers = reader.of_all(&texts, threads.min(MOST_THREADS), &tell);
    let numbers: Vec<u8> = numbers
        .iter()
        .flatten()
        .flat_map(|number| number.to_le_bytes())
        .collect();
    let first = format!("{FORMAT} {key} {}\n", sha256_hex(&numbers));
    let saved = File::create(change.folder.join(NEW)).and_then(|mut file| {
        file.write_all(first.as_bytes())?;
        file.write_all(&numbers)?;
        file.sync_all()
    });
    let done = saved
        .map_err(|err| Error::io("save what the model made of the passages", &err))
        .and_then(|()| change.put(NUMBERS));
    if done.is_err() {
        change.clean();
    }
    done.map(|()| true)
}

/// Whether a search of `snapshot` with `findings` can go by meaning too. Reads all of the files.
pub fn standing(
    place: &Place,
    model: &Model,
    snapshot: &Snapshot,
    findings: &Findings,
) -> Result<Standing> {
    let folder = folder(place);
    if !has_model(place) {
        return Ok(Standing::NoModel);
    }
    for (name, file) in model.files() {
        if !is_whole(&folder.join(name), &file.sha256)? {
            return Ok(Standing::ModelDamaged);
        }
    }
    let texts = texts(snapshot, &Names::read(snapshot)?, findings)?;
    let key = key(&snapshot.manifest().content_id, model, &texts);
    Ok(match read_numbers(&folder, &key, texts.len()) {
        Ok(_) => Standing::Ready,
        Err(Unusable::Other) => Standing::NotPrepared,
        Err(Unusable::Damaged) => Standing::PreparedDamaged,
    })
}

/// What a search needs of it, in memory.
#[derive(Debug)]
pub(crate) struct Prepared {
    pub model: TextMeaning,
    /// One for each passage.
    pub numbers: Vec<Vector>,
}

impl Prepared {
    /// Reads the model and what it made of `texts`, the passages of the snapshot with `content_id`.
    /// Nothing when any of it isn't there, is damaged or belongs to something else.
    pub fn load(
        place: &Place,
        model: &Model,
        content_id: &str,
        texts: impl ExactSizeIterator<Item = String>,
    ) -> Option<Self> {
        if !has_model(place) {
            return None;
        }
        let folder = folder(place);
        std::thread::scope(|scope| {
            let read = scope.spawn(|| read_model(&folder, model).ok());
            let count = texts.len();
            let key = key_of(content_id, model, texts);
            let numbers = read_numbers(&folder, &key, count).ok();
            Some(Self {
                model: read.join().ok()??,
                numbers: numbers?,
            })
        })
    }
}

/// The files that [`Prepared::load`] reads as they are now, to notice a change: size and when each
/// was last written.
pub(crate) type Seen = [Option<(u64, SystemTime)>; 3];

pub(crate) fn seen(place: &Place) -> Seen {
    let folder = folder(place);
    [MODEL, TOKENIZER, NUMBERS].map(|name| {
        let is = fs::metadata(folder.join(name)).ok()?;
        Some((is.len(), is.modified().ok()?))
    })
}

/// Reads the model, if both its files are as they were downloaded.
fn read_model(folder: &Path, model: &Model) -> std::result::Result<TextMeaning, ()> {
    let read = |(name, file): (&str, &ModelFile)| {
        let bytes = fs::read(folder.join(name)).map_err(|_| ())?;
        let whole = sha256_hex(&bytes) == file.sha256;
        whole.then_some(bytes).ok_or(())
    };
    let [weights, tokenizer] = model.files();
    TextMeaning::read(&read(weights)?, &read(tokenizer)?).map_err(|_| ())
}

/// Says which copy, model and passages numbers were made for.
fn key(content_id: &str, model: &Model, texts: &[String]) -> String {
    key_of(content_id, model, texts.iter())
}

fn key_of(
    content_id: &str,
    model: &Model,
    texts: impl Iterator<Item = impl AsRef<[u8]>>,
) -> String {
    let mut of = format!(
        "{content_id}\n{}\n{}\n",
        model.weights.sha256, model.tokenizer.sha256
    );
    for text in texts {
        of.push_str(&sha256_hex(text.as_ref()));
    }
    sha256_hex(of.as_bytes())
}

/// Why numbers can't be used.
enum Unusable {
    /// There are none, or they are for something else.
    Other,
    Damaged,
}

/// The numbers of each of `count` passages, if they were made for `key`.
fn read_numbers(
    folder: &Path,
    key: &str,
    count: usize,
) -> std::result::Result<Vec<Vector>, Unusable> {
    let mut file = File::open(folder.join(NUMBERS)).map_err(|_| Unusable::Other)?;
    let mut first = vec![0; format!("{FORMAT} {key} {key}\n").len()];
    file.read_exact(&mut first).map_err(|_| Unusable::Damaged)?;
    let first = String::from_utf8(first).map_err(|_| Unusable::Damaged)?;
    let parts: Vec<&str> = first.trim_end().split(' ').collect();
    let [format, found, sha256] = parts[..] else {
        return Err(Unusable::Damaged);
    };
    if format != FORMAT || found != key {
        return Err(Unusable::Other);
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|_| Unusable::Damaged)?;
    let whole = bytes.len() == count * size_of::<Vector>() && sha256_hex(&bytes) == sha256;
    let numbers = bytes.as_chunks::<4>().0.as_chunks::<WIDTH>().0;
    let numbers = numbers.iter().map(|of| of.map(f32::from_le_bytes));
    whole.then(|| numbers.collect()).ok_or(Unusable::Damaged)
}
