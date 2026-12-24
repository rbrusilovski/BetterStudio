//! A project's skills: looking at them, using them and changing which ones there are.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use betterstudio_protocol::{ErrorCode, OperationError};
use betterstudio_skill_package::{
    Finding, LOCK_FILE, LockFile, Locked, MOST_LOCK_BYTES, OVERRIDES_FOLDER, Origin, Overrides,
    Package, Pin, Reason, SkillId, SkillVersion, read_at_most,
};
use serde_json::{Value, json};

use crate::approvals::Approvals;
use crate::computer::{Computer, Offer, ToolChoice};
use crate::copies::{Bad, Copies, Put};
use crate::files::{self, Finish};
use crate::fit::{self, Fit, Member, OwnChanges, Set, names};
use crate::problem::{failed, missing, of, problem, refused, with};
use crate::shelf::Shelf;

/// The `details.reason` of the one error after which the lock file may have changed, as
/// [`Store::replace_file`] makes it.
pub const UNCONFIRMED: &str = "lock_unconfirmed";

/// The skills of one project, on this computer.
#[derive(Debug)]
pub struct Store<'a> {
    pub(crate) project: PathBuf,
    pub(crate) copies: Copies,
    pub(crate) shelf: &'a Shelf,
    pub(crate) approvals: Result<Approvals, OperationError>,
    pub(crate) computer: &'a Computer,
}

/// How an installed skill is, on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// It can be used.
    Ready,
    /// It is as it was installed, but lacks something, or doesn't fit with another skill.
    Stopped,
    /// Its files aren't on this computer.
    NotHere,
    /// No person approved it on this computer.
    NeedsApproval,
    /// Its files aren't what was installed.
    Changed,
    /// The computer couldn't read it.
    Unreadable,
}

impl State {
    /// The word for programs.
    pub fn word(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Stopped => "stopped",
            Self::NotHere => "not_here",
            Self::NeedsApproval => "needs_approval",
            Self::Changed => "changed",
            Self::Unreadable => "unreadable",
        }
    }
}

/// One skill of a project.
#[derive(Debug, Clone)]
pub struct Skill {
    /// What the lock file says.
    pub pin: Pin,
    /// How it is.
    pub state: State,
    /// Why it can't be used, each with what to do. Empty when it is ready.
    pub stops: Vec<OperationError>,
    /// What it does without, each as the end of a sentence about it.
    pub gaps: Vec<String>,
    /// The version of each of its tools that it would run.
    pub tools: BTreeMap<String, ToolChoice>,
    /// The package, if it is trusted. Without it, nothing the package says may be shown.
    pub package: Option<Package>,
    /// The project's own changes to it, if it has any that can be read. When they don't fit this
    /// version, `stops` says so.
    pub changes: Option<Overrides>,
}

/// A skill to use, with every skill it requires.
#[derive(Debug)]
pub struct Opened {
    /// The exact version of each, from the lock file.
    pub pins: BTreeMap<SkillId, Pin>,
    /// The packages, as they were checked. Send these bytes, and don't read the files again.
    pub packages: BTreeMap<SkillId, Package>,
    /// The project's own changes to each of them that has some. Each fits the package here.
    pub changes: BTreeMap<SkillId, Overrides>,
    /// What the skill does without, to be told to the agent.
    pub gaps: Vec<String>,
    /// The version of each of the skill's own tools to run.
    pub tools: BTreeMap<String, ToolChoice>,
}

/// What a change to the project's skills did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// The skill is new to the project.
    Installed,
    /// The project had this version already, and its files are on this computer again.
    PutBack,
    /// The project had this version, and its files were good.
    Nothing,
    /// The skill is no longer in the project.
    Removed,
    /// Another version took the place of the one before, which a rollback puts back.
    Updated,
    /// The version from before the last update is back, and the later one is forgotten.
    RolledBack,
}

/// A change to the project's skills, or in a dry run what it would be.
#[derive(Debug, Clone)]
pub struct Done {
    /// The skill.
    pub id: SkillId,
    /// Its exact version.
    pub pin: Pin,
    /// What was done.
    pub what: What,
    /// The version that this one took the place of, in an update or a rollback.
    pub was: Option<Pin>,
    /// Whether this was an update that a rollback on this computer would undo, as things are now.
    pub can_go_back: bool,
    /// The lock file before.
    pub before: Option<Vec<u8>>,
    /// And after, as it was read back. The same bytes when the lock file didn't change.
    pub after: Option<Vec<u8>>,
    /// What a version that is new to a project would be refused for. The lock file named this one
    /// already, so it isn't.
    pub flaws: Vec<String>,
    /// Why the skill can't be used on this computer, each with what to do. Empty when it can, or
    /// was removed.
    pub stops: Vec<OperationError>,
    /// What it does without, each as the end of a sentence about it.
    pub gaps: Vec<String>,
    /// The version of each of its tools that it would run.
    pub tools: BTreeMap<String, ToolChoice>,
    /// What else the person or agent should know. Each is a sentence of ours.
    pub notes: Vec<String>,
}

impl Done {
    /// What is wrong, each as a sentence of ours, the most important first.
    pub fn problems(&self) -> Vec<String> {
        let flaws = self.flaws.iter().map(|flaw| format!("{flaw}."));
        let stops = (self.stops.iter())
            .map(|stop| format!("It can't be used on this computer yet: {}.", stop.message));
        flaws.chain(stops).collect()
    }

    /// What else there is to know, each as a sentence of ours.
    pub fn noted(&self) -> Vec<String> {
        let gaps = self.gaps.iter().map(|gap| format!("It {gap}."));
        gaps.chain(self.notes.iter().cloned()).collect()
    }

    /// Everything there is to know, the most important first.
    pub fn sentences(&self) -> Vec<String> {
        let mut all = self.problems();
        all.extend(self.noted());
        all
    }
}

/// Where a package to install is from.
enum Source {
    Shelf,
    Person,
}

/// Why a skill can't be read, and in which state that leaves it.
pub(crate) struct Unusable(pub State, pub OperationError);

/// Why this computer can't give a package.
pub(crate) enum Lack {
    /// BetterStudio doesn't come with it, and no person approved it here.
    Untrusted,
    /// It is trusted, and isn't here.
    Gone,
    /// It isn't what was installed. The error names the files.
    Changed(OperationError),
    /// The computer couldn't read it, or whether it is approved.
    Unreadable(OperationError),
}

/// The longest file name that is repeated in a message.
const MOST_NAME: usize = 60;

/// What a person runs to bring a package back: the version the project uses, or the one from before
/// its last update.
pub(crate) const FROM_FOLDER: &str = "`betterstudio skills install --folder <folder>`";
pub(crate) const EARLIER_FROM_FOLDER: &str = "`betterstudio skills update --folder <folder>`";

impl<'a> Store<'a> {
    /// The skills of the project in `project`, its main folder.
    pub fn new(
        project: &Path,
        shelf: &'a Shelf,
        approvals: Result<Approvals, OperationError>,
        computer: &'a Computer,
    ) -> Self {
        Self {
            project: project.to_owned(),
            copies: Copies::of(project),
            shelf,
            approvals,
            computer,
        }
    }

    /// Looks at every skill of the project. Changes nothing.
    pub fn look(&self) -> Result<BTreeMap<SkillId, Skill>, OperationError> {
        let (_, lock) = self.lock()?;
        let (set, states) = self.read(&lock);
        let waiting = self.waiting_changes(&set);
        let fit = Fit::new(&set, &waiting, self.shelf, self.computer, None);
        let look = |(id, locked): (&SkillId, &Locked)| {
            let mut skill = Skill {
                pin: locked.current.clone(),
                state: states[id],
                stops: Vec::new(),
                gaps: Vec::new(),
                tools: BTreeMap::new(),
                package: None,
                changes: set[id].changes.clone().ok().flatten(),
            };
            match &set[id].package {
                Err(why) => skill.stops.push(why.clone()),
                Ok(package) => {
                    let offer = fit.offer(id);
                    if !offer.stops.is_empty() {
                        skill.state = State::Stopped;
                    }
                    skill.stops = offer.stops;
                    skill.gaps = offer.gaps;
                    skill.tools = offer.tools;
                    skill.package = Some(package.clone());
                }
            }
            (id.clone(), skill)
        };
        Ok(lock.skills.iter().map(look).collect())
    }

    /// The only way to use a skill: everything about it is checked again, each time. Puts back a
    /// copy that is gone when BetterStudio has the package.
    pub fn open(&self, id: &SkillId) -> Result<Opened, OperationError> {
        let mut skills = self.look()?;
        let skill = skills.remove(id).ok_or_else(|| not_in_project(id))?;
        let mut stops = skill.stops.into_iter();
        if let Some(stop) = stops.next() {
            let more = stops.map(|stop| format!("\n{}", stop.message));
            let message = format!(
                "the skill `{id}` {} can't be used: {}{}",
                skill.pin.version,
                stop.message,
                more.collect::<String>()
            );
            return Err(OperationError { message, ..stop });
        }
        let mut opened = Opened {
            pins: BTreeMap::new(),
            packages: BTreeMap::new(),
            changes: BTreeMap::new(),
            gaps: skill.gaps,
            tools: skill.tools,
        };
        let mut left = vec![(id.clone(), skill.pin, skill.package, skill.changes)];
        while let Some((id, pin, Some(package), changes)) = left.pop() {
            for need in package.manifest().skills.iter().filter(|n| !n.optional) {
                let needed = skills.remove(&need.id);
                left.extend(needed.map(|s| (need.id.clone(), s.pin, s.package, s.changes)));
            }
            if self.copies.is_gone(&id, &pin) {
                let turn = self.copies.turn();
                let put = turn.and_then(|_turn| self.copies.write(&id, &pin, &package));
                if let Err(err) = put {
                    // The package is good without it.
                    (opened.gaps).push(format!("its copy couldn't be put back: {}", err.message));
                }
            }
            opened
                .changes
                .extend(changes.map(|changes| (id.clone(), changes)));
            opened.pins.insert(id.clone(), pin);
            opened.packages.insert(id, package);
        }
        Ok(opened)
    }

    /// Installs a skill that comes with BetterStudio, for a person or an agent: `version`, or the
    /// newest one that is through its checks. If the project has the skill, only the files of its
    /// own version are put back: another version is an update.
    pub fn install(
        &self,
        id: &SkillId,
        version: Option<SkillVersion>,
        dry_run: bool,
    ) -> Result<Done, OperationError> {
        let _turn = self.turn(dry_run)?;
        let (bytes, lock) = self.lock()?;
        let package = match lock.skills.get(id) {
            Some(locked) => {
                self.same_version(id, &locked.current, version, Origin::Betterstudio)?;
                match self.shelf.exact(id, &locked.current) {
                    Some(package) => package.clone(),
                    // Only a person can bring it back, unless it is here and good.
                    None => self.trusted(id, &locked.current, FROM_FOLDER).map_err(
                        |Unusable(_, why)| OperationError {
                            message: fit::brief(id, &why.message),
                            ..why
                        },
                    )?,
                }
            }
            None => self.released(id, version)?.clone(),
        };
        self.change(package, &Source::Shelf, bytes, lock, dry_run)
    }

    /// Installs a package from a folder. **Only for a person who was shown what the package may do
    /// and said yes:** their yes is saved first. With `dry_run`, checks everything and changes
    /// nothing, which is what to do before asking.
    pub fn install_approved(
        &self,
        package: Package,
        dry_run: bool,
    ) -> Result<Done, OperationError> {
        let _turn = self.turn(dry_run)?;
        let (bytes, lock) = self.lock()?;
        self.change(package, &Source::Person, bytes, lock, dry_run)
    }

    /// Takes a skill out of the project. Its copy stays, because someone may be using it.
    pub fn remove(&self, id: &SkillId, dry_run: bool) -> Result<Done, OperationError> {
        let _turn = self.turn(dry_run)?;
        let (before, mut lock) = self.lock()?;
        let pin = match lock.skills.get(id) {
            Some(locked) => locked.current.clone(),
            None => return Err(not_in_project(id)),
        };
        let (set, _) = self.read(&lock);
        let users = fit::users_of(id, &set);
        if !users.require.is_empty() {
            return Err(refused(
                "needed",
                format!(
                    "`{id}` can't be removed, because these skills need it: {}. Remove those first",
                    names(users.require)
                ),
            ));
        }
        let mut notes = Vec::new();
        if self.shelf.exact(id, &pin).is_none() {
            notes.push(self.way_back(id, &pin));
        }
        if !users.in_circle.is_empty() {
            let order = names(fit::to_remove(id, &users.in_circle, &set));
            let users = names(users.in_circle);
            notes.push(format!(
                "These skills needed `{id}` in a circle, and still can't be used without a version \
                 of it: {users}. Install one that doesn't need them back, or remove these too, in \
                 this order: {order}."
            ));
        }
        if !users.optional.is_empty() {
            let users = names(users.optional);
            notes.push(format!("These skills now do without `{id}`: {users}."));
        }
        // Also when it can't be read, so not whether it is good.
        if !matches!(self.own_changes(id), Ok(None)) {
            notes.push(format!(
                "The project's own changes to it stay in {OVERRIDES_FOLDER}/{id}.toml, and apply again \
                 if it is installed again."
            ));
        }
        if !users.unread.is_empty() {
            notes.push(format!(
                "These skills can't be read here, so they may need `{id}`: {}. If one does, it \
                 stops and says so.",
                names(users.unread)
            ));
        }
        lock.skills.remove(id);
        let after = self.write_lock(before.as_deref(), &lock, dry_run)?;
        Ok(Done {
            id: id.clone(),
            pin,
            what: What::Removed,
            was: None,
            can_go_back: false,
            before,
            after: Some(after),
            flaws: Vec::new(),
            stops: Vec::new(),
            gaps: Vec::new(),
            tools: BTreeMap::new(),
            notes,
        })
    }

    /// What it takes to have a skill again that this BetterStudio can't bring back.
    fn way_back(&self, id: &SkillId, pin: &Pin) -> String {
        let which = format!("`{id}` {}", pin.version);
        match pin.from {
            Origin::Betterstudio => format!(
                "This BetterStudio doesn't have {which}, so it can't install it again. The earlier \
                 {LOCK_FILE}, from Git, still names it."
            ),
            Origin::Folder if self.shelf.of(id).next().is_some() => format!(
                "{which} was the project's own, from a folder. BetterStudio comes with a skill of \
                 that name too, so it can't be installed again: only the earlier {LOCK_FILE}, from \
                 Git, brings it back."
            ),
            Origin::Folder => format!(
                "{which} was the project's own, from a folder. No agent can bring it back: that \
                 takes a person who has the folder, or the earlier {LOCK_FILE}, from Git."
            ),
        }
    }

    /// The released version that installing `id` would pick.
    pub fn released(
        &self,
        id: &SkillId,
        version: Option<SkillVersion>,
    ) -> Result<&'a Package, OperationError> {
        let versions: Vec<_> = (self.shelf.of(id))
            .map(|p| p.manifest().version.to_string())
            .collect();
        if versions.is_empty() {
            return Err(missing(
                "not_released",
                format!(
                    "BetterStudio doesn't come with a skill `{id}`. `betterstudio skills list` \
                     shows the ones it has. A person can install one from a folder, in a terminal: \
                     `betterstudio skills install --folder <folder>`"
                ),
            ));
        }
        let found = match version {
            Some(version) => self.shelf.version(id, version),
            None => self.shelf.newest(id),
        };
        found.ok_or_else(|| {
            let what = match version {
                Some(version) => format!("BetterStudio doesn't have version {version} of `{id}`"),
                None => format!("no version of `{id}` is through its checks yet"),
            };
            let versions = versions.join(", ");
            missing(
                "version_not_released",
                format!("{what}. It has {versions}: name the version to install"),
            )
        })
    }

    /// What a package that isn't in the project would find on this computer by itself.
    pub fn offer(&self, package: &Package) -> Offer {
        self.computer.offer(package)
    }

    /// The change itself. The caller has the turn, unless it is a dry run.
    fn change(
        &self,
        package: Package,
        source: &Source,
        before: Option<Vec<u8>>,
        mut lock: LockFile,
        dry_run: bool,
    ) -> Result<Done, OperationError> {
        let m = package.manifest();
        let id = m.id.clone();
        let mut pin = Pin {
            version: m.version,
            sha256: package.checksum(),
            from: match source {
                Source::Shelf => Origin::Betterstudio,
                Source::Person => Origin::Folder,
            },
        };
        let known = lock.skills.get(&id).cloned();
        let by_person = matches!(source, Source::Person);
        // Not only of the shelf's: a yes may be asked for a package that came with Git.
        let taken = by_person && self.shelf.of(&id).next().is_some();
        let (mut flaws, mut notes) = (Vec::new(), Vec::new());
        let noted = |note: &Finding| format!("In the package, {note}.");
        if let Some(locked) = &known {
            for old in [Some(&locked.current), locked.previous.as_ref()] {
                let same = old.filter(|old| old.version == pin.version);
                if same.is_some_and(|old| old.sha256 != pin.sha256) {
                    return Err(other_checksum(&id, &pin));
                }
            }
            self.same_version(&id, &locked.current, Some(pin.version), pin.from)?;
            pin.from = locked.current.from;
            if by_person {
                let (found, more) = package.flaws(&self.computer.operations);
                flaws.extend(found.iter().map(|flaw| format!("In the package, {flaw}")));
                notes.extend(more.iter().map(noted));
            }
            if taken && self.shelf.exact(&id, &pin).is_none() {
                flaws.push(format!(
                    "BetterStudio comes with a skill `{id}` too, and this isn't that one"
                ));
            }
        } else {
            if taken {
                return Err(refused(
                    "id_taken",
                    format!(
                        "BetterStudio comes with a skill `{id}`, so no other package may use that \
                         ID: give this one another"
                    ),
                ));
            }
            let checked = package.check(&self.computer.operations);
            let checked = checked.map_err(|err| of("the skill package was refused", &err))?;
            notes.extend(checked.iter().map(noted));
            let locked = Locked {
                current: pin.clone(),
                previous: None,
            };
            lock.skills.insert(id.clone(), locked);
        }
        let mut others = lock.clone();
        others.skills.remove(&id);
        let (mut set, _) = self.read(&others);
        let member = Member {
            version: pin.version,
            own: pin.from == Origin::Folder,
            package: Ok(package.clone()),
            changes: self.own_changes(&id),
        };
        let misfit = fit::misfit_changes(&package, &member.changes);
        set.insert(id.clone(), member);
        let new = known.is_none().then_some(&id);
        let waiting = self.waiting_changes(&set);
        let fit = Fit::new(&set, &waiting, self.shelf, self.computer, new);
        if known.is_none() {
            // The project may have changes to it from before it was removed. A skill that can't use
            // this version comes first, or whoever makes them fit it does so for nothing.
            let refusal = match misfit {
                Some(why) => Err(fit.wrong_version(&id).unwrap_or(why)),
                None => fit.newcomer(&id),
            };
            refusal.map_err(|err| OperationError {
                message: format!("`{id}` {} can't be installed: {}", pin.version, err.message),
                ..err
            })?;
        } else if by_person {
            flaws.extend(fit.users_it_fails(&id));
            flaws.extend(fit.too_long(&id).map(|err| err.message));
        }
        let offer = fit.offer(&id);
        if by_person {
            // Before the person is asked, not after.
            self.approvals.as_ref().map_err(Clone::clone)?.check()?;
        }
        let mut put = Put::default();
        if !dry_run {
            if by_person {
                let approvals = self.approvals.as_ref().map_err(Clone::clone)?;
                approvals.add(&package)?;
            }
            put = self.copies.write(&id, &pin, &package)?;
        }
        if let Some(aside) = &put.aside {
            notes.push(format!(
                "Its files had been changed. The changed ones are kept in {aside}."
            ));
        }
        let after = match known {
            None => Some(self.write_lock(before.as_deref(), &lock, dry_run)?),
            Some(_) => before.clone(),
        };
        let good = || self.copies.read(&id, &pin, None).is_ok();
        let what = match known {
            None => What::Installed,
            Some(_) if put.written || (dry_run && !good()) => What::PutBack,
            Some(_) => What::Nothing,
        };
        Ok(Done {
            id,
            pin,
            what,
            was: None,
            can_go_back: false,
            before,
            after,
            flaws,
            stops: offer.stops,
            gaps: offer.gaps,
            tools: offer.tools,
            notes,
        })
    }

    /// Refuses another version than the one the project has.
    pub(crate) fn same_version(
        &self,
        id: &SkillId,
        locked: &Pin,
        wanted: Option<SkillVersion>,
        from: Origin,
    ) -> Result<(), OperationError> {
        match wanted {
            // It isn't said of a version that nobody has.
            Some(wanted)
                if wanted != locked.version
                    && from != locked.from
                    && (from == Origin::Folder || self.shelf.version(id, wanted).is_some()) =>
            {
                let (this, other) = match from {
                    Origin::Betterstudio => ("its own, from a folder", "BetterStudio's"),
                    Origin::Folder => ("BetterStudio's", "the one in this folder"),
                };
                Err(refused(
                    "already_installed",
                    format!(
                        "this project has `{id}` {}, which is {this}. {wanted} is {other}: another \
                         skill of the same name, and no update will change one into the other",
                        locked.version
                    ),
                ))
            }
            Some(wanted) if wanted != locked.version => {
                let command = match from {
                    // Which says so if BetterStudio doesn't have it.
                    Origin::Betterstudio => {
                        self.released(id, Some(wanted))?;
                        format!("`betterstudio skills update {id}@{wanted}`")
                    }
                    Origin::Folder => EARLIER_FROM_FOLDER.into(),
                };
                Err(refused(
                    "already_installed",
                    format!(
                        "this project has `{id}` {}, and changing that to {wanted} is an update: \
                         {command}",
                        locked.version
                    ),
                ))
            }
            _ => Ok(()),
        }
    }

    /// A dry run changes nothing, so it needs no turn.
    pub(crate) fn turn(&self, dry_run: bool) -> Result<Option<files::Turn>, OperationError> {
        (!dry_run).then(|| self.copies.turn()).transpose()
    }

    /// The lock file and its bytes, or an empty one if the project has none.
    pub(crate) fn lock(&self) -> Result<(Option<Vec<u8>>, LockFile), OperationError> {
        let Some(bytes) = self.lock_bytes()? else {
            return Ok((None, LockFile::default()));
        };
        let lock = LockFile::parse(&bytes).map_err(|err| {
            let mut error = of("no skill of this project can be used or changed", &err);
            if err.reason == Reason::Broken {
                error.message +=
                    ".\nPut that right, or take the file from an earlier commit in Git";
            }
            error
        })?;
        Ok((Some(bytes), lock))
    }

    /// The lock file's bytes, if it is there, or `Some(None)` if they are too many.
    fn read_lock(&self) -> io::Result<Option<Option<Vec<u8>>>> {
        let path = self.project.join(LOCK_FILE);
        match files::is_there(&path)? {
            true => read_at_most(&path, MOST_LOCK_BYTES).map(Some),
            false => Ok(None),
        }
    }

    fn lock_bytes(&self) -> Result<Option<Vec<u8>>, OperationError> {
        match self.read_lock() {
            Ok(Some(None)) => Err(refused(
                "broken",
                format!("{LOCK_FILE} is over {MOST_LOCK_BYTES} bytes, the most it may have"),
            )),
            Ok(bytes) => Ok(bytes.flatten()),
            Err(err) => Err(failed(&format!("{LOCK_FILE} couldn't be read"), &err)),
        }
    }

    /// Replaces the lock file in one step and gives its bytes as they are read back. If someone else
    /// changed it since `before` was read, nothing is done.
    pub(crate) fn write_lock(
        &self,
        before: Option<&[u8]>,
        lock: &LockFile,
        dry_run: bool,
    ) -> Result<Vec<u8>, OperationError> {
        let text = lock.to_text().into_bytes();
        if text.len() > MOST_LOCK_BYTES {
            return Err(refused(
                "too_many_skills",
                format!("{LOCK_FILE} would be over {MOST_LOCK_BYTES} bytes: remove a skill first"),
            ));
        }
        if dry_run {
            return Ok(text);
        }
        self.replace_file(LOCK_FILE, "lock", before, &text)?;
        Ok(text)
    }

    /// Replaces a file in the project's main folder in one step, or makes it, and reads it back. If
    /// someone else changed it since `before` was read, nothing is done. `which` starts the reasons
    /// of its errors.
    pub(crate) fn replace_file(
        &self,
        name: &str,
        which: &str,
        before: Option<&[u8]>,
        text: &[u8],
    ) -> Result<(), OperationError> {
        let path = self.project.join(name);
        // The slow part comes before the last look.
        let new = files::Unfinished::new(self.copies.new_name());
        let what = format!("{name} couldn't be written, so nothing changed");
        files::write_new(new.path(), text)
            .and_then(|()| files::copy_mode(&path, new.path()))
            .map_err(|err| failed(&what, &err))?;
        let finish = new
            .finish_if(&path, before, text)
            .map_err(|err| failed(&what, &err))?;
        let unconfirmed = format!("{which}_unconfirmed");
        match finish {
            Finish::Done => {}
            Finish::Changed => {
                return Err(OperationError {
                    retriable: true,
                    ..problem(
                        ErrorCode::Internal,
                        &format!("{which}_changed"),
                        format!(
                            "{name} was changed by something else in the meantime, so it was left \
                             as it is. Try again"
                        ),
                    )
                });
            }
            Finish::Unknown(theirs) => {
                return Err(problem(
                    ErrorCode::Internal,
                    &unconfirmed,
                    format!(
                        "{name} was changed by something else at the same moment, so what it says \
                         now isn't known. Compare it with what the other program wrote and we \
                         couldn't leave there, which is kept in {}",
                        theirs
                            .strip_prefix(&self.project)
                            .unwrap_or(&theirs)
                            .display()
                    ),
                ));
            }
        }
        match read_at_most(&path, text.len()) {
            Ok(Some(after)) if after == text => Ok(()),
            _ => Err(problem(
                ErrorCode::Internal,
                &unconfirmed,
                format!(
                    "{name} was written, but something else changed it right after, so what it \
                     says now isn't known. Look at it before you change it again"
                ),
            )),
        }
    }

    /// Reads every skill the lock file names.
    pub(crate) fn read(&self, lock: &LockFile) -> (Set, BTreeMap<SkillId, State>) {
        let mut set = Set::new();
        let mut states = BTreeMap::new();
        for (id, locked) in &lock.skills {
            let version = locked.current.version;
            let (package, state) = match self.trusted(id, &locked.current, FROM_FOLDER) {
                Ok(package) => (Ok(package), State::Ready),
                Err(Unusable(state, why)) => (Err(why), state),
            };
            let own = locked.current.from == Origin::Folder
                && self.shelf.exact(id, &locked.current).is_none();
            let member = Member {
                version,
                own,
                package,
                changes: self.own_changes(id),
            };
            set.insert(id.clone(), member);
            states.insert(id.clone(), state);
        }
        (set, states)
    }

    /// The project's own changes to a skill, for any version of it. Nothing here ever writes them.
    pub(crate) fn own_changes(&self, id: &SkillId) -> Result<Option<Overrides>, OperationError> {
        Overrides::read(&self.project, id).map_err(|err| {
            let what = format!("the project's own changes to `{id}` can't be used");
            with(of(&what, &err), json!({ "reason": "project_changes" }))
        })
    }

    /// The project's own changes to skills that BetterStudio comes with and that aren't in `set`. They
    /// apply once such a skill is installed.
    pub(crate) fn waiting_changes(&self, set: &Set) -> OwnChanges {
        let ids = self.shelf.ids().into_iter();
        let ids = ids.filter(|id| !set.contains_key(id));
        let changes = ids.map(|id| (id.clone(), self.own_changes(id)));
        changes
            .filter(|(_, changes)| !matches!(changes, Ok(None)))
            .collect()
    }

    /// A sentence about the files beside the project's own changes that nothing uses, if there are
    /// any: a wrong name would otherwise go unnoticed. `skills` are the project's.
    pub fn unused_changes(&self, skills: &BTreeMap<SkillId, Skill>) -> Option<String> {
        let folder = self.project.join(OVERRIDES_FOLDER);
        // A link isn't followed. Every skill says that its changes can't be read then.
        if !folder.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            return None;
        }
        let files = folder.read_dir().ok()?.flatten();
        let files: BTreeSet<_> = files.map(|file| file.file_name()).collect();
        let (mut unused, mut misnamed) = (Vec::new(), Vec::new());
        for file in &files {
            let name = file.to_string_lossy();
            let is_for = |id: &&SkillId| name.eq_ignore_ascii_case(&format!("{id}.toml"));
            match skills.keys().find(is_for).map(|id| format!("{id}.toml")) {
                Some(right) if *right == *name => {}
                // Many disks ignore capitals, so it is used all the same.
                Some(right)
                    if !files.contains(OsStr::new(&right)) && folder.join(&right).exists() =>
                {
                    misnamed.push(right);
                }
                _ if name.starts_with('.') => {}
                _ => unused.push(name),
            }
        }
        let mut said = Vec::new();
        if !misnamed.is_empty() {
            said.push(format!(
                "These files in {OVERRIDES_FOLDER} are used here, but have capitals in their names, \
                 so other computers may not find them. Rename them to these: {}.",
                names(misnamed)
            ));
        }
        if !unused.is_empty() {
            // A name with any other sign could say anything, so it is only counted.
            let is_plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
            let (plain, others): (Vec<_>, Vec<_>) = (unused.into_iter())
                .partition(|name| name.len() <= MOST_NAME && name.chars().all(is_plain));
            let others = match others.len() {
                0 => None,
                many => Some(format!("{many} with other signs in their names")),
            };
            let plain = (!plain.is_empty()).then(|| names(plain));
            let which: Vec<_> = plain.into_iter().chain(others).collect();
            said.push(format!(
                "These files in {OVERRIDES_FOLDER} belong to no skill of this project: {}. The \
                 project's own changes to a skill only count in `<its ID>.toml`, named exactly so, \
                 in small letters.",
                which.join(", and ")
            ));
        }
        (!said.is_empty()).then(|| said.join(" "))
    }

    /// The package that `pin` names, if this computer has it, exactly, and it is trusted here. No
    /// file of an untrusted one is opened.
    pub(crate) fn find(&self, id: &SkillId, pin: &Pin) -> Result<Package, Lack> {
        let shipped = self.shelf.exact(id, pin);
        if shipped.is_none() {
            let approvals = self.approvals.as_ref().map_err(Clone::clone);
            let approved = approvals.and_then(|approvals| approvals.has(&pin.sha256));
            if !approved.map_err(Lack::Unreadable)? {
                return Err(Lack::Untrusted);
            }
        }
        match self.copies.read(id, pin, shipped) {
            Ok(package) => Ok(package),
            Err(Bad::Gone) => shipped.cloned().ok_or(Lack::Gone),
            Err(Bad::Changed(err)) => Err(Lack::Changed(err)),
            Err(Bad::Unreadable(err)) => Err(Lack::Unreadable(err)),
        }
    }

    /// The same for a skill of the project, with what to do if it can't be used. `command` is what a
    /// person runs to bring it back.
    pub(crate) fn trusted(
        &self,
        id: &SkillId,
        pin: &Pin,
        command: &str,
    ) -> Result<Package, Unusable> {
        let which = format!("`{id}` {} with the checksum {}", pin.version, pin.sha256);
        let folder = format!("in a terminal: {command}");
        self.find(id, pin).map_err(|lack| {
            let (state, error) = match lack {
                Lack::Untrusted if pin.from == Origin::Betterstudio => {
                    let text = format!(
                        "this BetterStudio doesn't have {which}: update BetterStudio. If the newest \
                         one doesn't have it either, {LOCK_FILE} is wrong"
                    );
                    (State::NotHere, missing("not_here", text))
                }
                Lack::Untrusted => {
                    let text = format!(
                        "{which} is from a folder, and no person has approved it on this computer. \
                         Ask the person for its folder and to install it from there, {folder}"
                    );
                    let error = problem(ErrorCode::ApprovalRequired, "needs_approval", text);
                    (State::NeedsApproval, error)
                }
                Lack::Gone => {
                    let text = format!(
                        "{which} isn't on this computer: ask the person for its folder, and they \
                         can install it {folder}"
                    );
                    (State::NotHere, missing("not_here", text))
                }
                Lack::Changed(err) => {
                    let again = match self.shelf.exact(id, pin) {
                        Some(_) => format!("`betterstudio skills install {id}` puts it back"),
                        None => format!("a person can put it back, {folder}"),
                    };
                    let message = format!("{}\nNothing was repaired: {again}", err.message);
                    (State::Changed, OperationError { message, ..err })
                }
                Lack::Unreadable(err) => (State::Unreadable, err),
            };
            Unusable(state, with(error, about_pin(id, pin)))
        })
    }
}

/// Which package an error is about, for programs.
pub(crate) fn about_pin(id: &SkillId, pin: &Pin) -> Value {
    json!({ "id": id.as_str(), "version": pin.version.to_string(), "sha256": pin.sha256 })
}

pub(crate) fn not_in_project(id: &SkillId) -> OperationError {
    refused(
        "not_installed",
        format!(
            "this project has no skill `{id}`. `betterstudio skills list` shows the ones it has"
        ),
    )
}

pub(crate) fn other_checksum(id: &SkillId, pin: &Pin) -> OperationError {
    refused(
        "other_checksum",
        format!(
            "this project has `{id}` {} with another checksum, so this isn't the same package. A \
             changed package needs a new version",
            pin.version
        ),
    )
}
