//! Updating skills and rolling them back: another version takes the place of the one the project
//! has. Any number of them change in one step, because two versions that need each other can't
//! follow one after the other.
//!
//! An update keeps the version before in the lock file, and a rollback puts that one back. Neither
//! ever deletes a copy, so what the lock file names stays, and so does what someone is using.
//!
//! The project's own changes to a skill are only read. A version they don't fit is refused before
//! anything changes.

use std::collections::{BTreeMap, BTreeSet};

use betterstudio_protocol::OperationError;
use betterstudio_skill_package::{
    LOCK_FILE, LockFile, Locked, OVERRIDES_FOLDER, Origin, Package, Pin, SkillId, SkillVersion,
};

use crate::copies::{Bad, Copies};
use crate::fit::{self, Fit, Member, Refusal, Set, View, names, view};
use crate::plan::{Aim, Planner};
use crate::problem::{of, refused};
use crate::store::{
    Done, EARLIER_FROM_FOLDER, Store, Unusable, What, not_in_project, other_checksum,
};

/// One skill whose version changes.
struct Move {
    id: SkillId,
    /// The version it gets, and where the lock file then has it.
    package: Package,
    pin: Pin,
    /// What the lock file said.
    was: Locked,
}

impl Move {
    /// Whether the lock file named the version already, so it isn't new to the project.
    fn is_known(&self) -> bool {
        self.was.previous.as_ref() == Some(&self.pin)
    }
}

/// What changes the versions.
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    /// To versions that BetterStudio comes with.
    Update,
    /// To a package from a folder, by a person who said yes.
    FromFolder,
    RollBack,
}

impl How {
    /// Starts the refusal of a move.
    fn refused(self, one: &Move) -> String {
        let (id, version) = (&one.id, one.pin.version);
        match self {
            Self::Update | Self::FromFolder => format!("`{id}` can't be updated to {version}"),
            Self::RollBack => format!("`{id}` can't be rolled back to {version}"),
        }
    }
}

impl Store<'_> {
    /// Changes skills that come with BetterStudio to other versions, all in one step: each to the
    /// version given, or to the newest one that is through its checks if that is newer.
    pub fn update(
        &self,
        wanted: &[(SkillId, Option<SkillVersion>)],
        dry_run: bool,
    ) -> Result<Vec<Done>, OperationError> {
        each_once(wanted.iter().map(|(id, _)| id))?;
        let _turn = self.turn(dry_run)?;
        let (before, lock) = self.lock()?;
        let mut moves = Vec::new();
        let mut stay = Vec::new();
        for (id, version) in wanted {
            let was = lock.skills.get(id).ok_or_else(|| not_in_project(id))?;
            if was.current.from == Origin::Folder {
                return Err(self.not_ours(id, &was.current));
            }
            let package = self.released(id, *version)?;
            let pin = Pin {
                version: package.manifest().version,
                sha256: package.checksum(),
                from: Origin::Betterstudio,
            };
            let named = [Some(&was.current), was.previous.as_ref()];
            if (named.into_iter().flatten())
                .any(|old| old.version == pin.version && old.sha256 != pin.sha256)
            {
                return Err(other_checksum(id, &pin));
            }
            // Without a version named, it never goes back to an older one: this BetterStudio may
            // be older than the one that made the lock file.
            if pin.version == was.current.version
                || (version.is_none() && pin.version < was.current.version)
            {
                stay.push((id.clone(), pin.version));
                continue;
            }
            moves.push(Move {
                id: id.clone(),
                package: package.clone(),
                pin,
                was: was.clone(),
            });
        }
        self.change_versions(moves, stay, How::Update, before, &lock, dry_run)
    }

    /// Changes the project's own skill to another version from a folder. **Only for a person who was
    /// shown what the package may do and said yes:** their yes is saved first. `shown` is the version
    /// they were told it takes the place of. Without it, checks everything and changes nothing, which
    /// is what to do before asking.
    pub fn update_approved(
        &self,
        package: Package,
        shown: Option<&Pin>,
    ) -> Result<Done, OperationError> {
        let dry_run = shown.is_none();
        let _turn = self.turn(dry_run)?;
        let (before, lock) = self.lock()?;
        let m = package.manifest();
        let (id, version) = (m.id.clone(), m.version);
        let Some(was) = lock.skills.get(&id) else {
            return Err(refused(
                "not_installed",
                format!(
                    "this project has no skill `{id}`, so there is nothing to update. This installs \
                     it: `betterstudio skills install --folder <folder>`"
                ),
            ));
        };
        if shown.is_some_and(|shown| *shown != was.current) {
            return Err(refused(
                "changed_meanwhile",
                format!(
                    "this project has `{id}` {} now, which isn't the one that this was to take the \
                     place of, so nothing was changed. Something else changed {LOCK_FILE}. Run the \
                     command again to see what it would do now",
                    was.current.version
                ),
            ));
        }
        let pin = Pin {
            version,
            sha256: package.checksum(),
            from: Origin::Folder,
        };
        let named = [Some(&was.current), was.previous.as_ref()];
        if (named.into_iter().flatten())
            .any(|old| old.version == pin.version && old.sha256 != pin.sha256)
        {
            return Err(other_checksum(&id, &pin));
        }
        if version == was.current.version {
            return Err(refused(
                "already_installed",
                format!(
                    "this project has `{id}` {version} already. If its files are missing or were \
                     changed, this puts them back: `betterstudio skills install --folder <folder>`"
                ),
            ));
        }
        if was.current.from != Origin::Folder {
            self.same_version(&id, &was.current, Some(version), Origin::Folder)?;
        }
        let one = Move {
            id,
            pin,
            was: was.clone(),
            package,
        };
        let how = How::FromFolder;
        let done = self.change_versions(vec![one], Vec::new(), how, before, &lock, dry_run)?;
        Ok(done.into_iter().next().expect("one for each move"))
    }

    /// Puts back the versions from before the last update of these skills, all in one step, and
    /// forgets the later ones.
    pub fn roll_back(&self, ids: &[SkillId], dry_run: bool) -> Result<Vec<Done>, OperationError> {
        each_once(ids.iter())?;
        let _turn = self.turn(dry_run)?;
        let (before, lock) = self.lock()?;
        let moves = ids.iter().map(|id| {
            let was = lock.skills.get(id).ok_or_else(|| not_in_project(id))?;
            self.back(id, was)
        });
        let moves = moves.collect::<Result<_, _>>()?;
        self.change_versions(moves, Vec::new(), How::RollBack, before, &lock, dry_run)
    }

    /// The way back for one skill, if there is one on this computer.
    fn back(&self, id: &SkillId, was: &Locked) -> Result<Move, OperationError> {
        let version = was.current.version;
        let Some(pin) = &was.previous else {
            return Err(refused(
                "no_earlier_version",
                format!(
                    "`{id}` {version} can't be rolled back: {LOCK_FILE} has no earlier version of \
                     it, because it wasn't updated since it was installed or last rolled back"
                ),
            ));
        };
        let package = self.earlier(id, pin).map_err(|why| OperationError {
            message: format!(
                "`{id}` can't be rolled back to {}, so it stays at {version}: {}",
                pin.version, why.message
            ),
            ..why
        })?;
        Ok(Move {
            id: id.clone(),
            package,
            pin: pin.clone(),
            was: was.clone(),
        })
    }

    /// The package from before an update, if it can be used here.
    fn earlier(&self, id: &SkillId, pin: &Pin) -> Result<Package, OperationError> {
        // A changed copy of one that BetterStudio has is put aside later, and kept.
        if let Some(package) = self.shelf.exact(id, pin) {
            return Ok(package.clone());
        }
        let trusted = self.trusted(id, pin, EARLIER_FROM_FOLDER);
        trusted.map_err(|Unusable(_, why)| OperationError {
            message: fit::brief(id, &why.message),
            ..why
        })
    }

    /// Why `skills update` leaves a skill from a folder alone.
    fn not_ours(&self, id: &SkillId, pin: &Pin) -> OperationError {
        let version = pin.version;
        let another = match self.shelf.of(id).next() {
            Some(_) => {
                " BetterStudio's skill of the same name is another one, and no update will change \
                 one into the other."
            }
            None => "",
        };
        refused(
            "own_skill",
            format!(
                "`{id}` {version} is the project's own, from a folder.{another} A person who has the \
                 folder of another version updates it, in a terminal: {EARLIER_FROM_FOLDER}"
            ),
        )
    }

    /// The change itself. The caller has the turn, unless it is a dry run. `stay` are the skills
    /// that nothing is done with, each with the version that was found for it.
    fn change_versions(
        &self,
        moves: Vec<Move>,
        stay: Vec<(SkillId, SkillVersion)>,
        how: How,
        before: Option<Vec<u8>>,
        lock: &LockFile,
        dry_run: bool,
    ) -> Result<Vec<Done>, OperationError> {
        let mut next = lock.clone();
        for one in &moves {
            next.skills.remove(&one.id);
        }
        let (mut set, _) = self.read(&next);
        for one in &moves {
            set.insert(one.id.clone(), self.member(one));
            let locked = Locked {
                current: one.pin.clone(),
                previous: (how != How::RollBack).then(|| one.was.current.clone()),
            };
            next.skills.insert(one.id.clone(), locked);
        }

        let mut notes: BTreeMap<&SkillId, Vec<String>> = BTreeMap::new();
        let mut flaws: BTreeMap<&SkillId, Vec<String>> = BTreeMap::new();
        let mut can_go_back = BTreeSet::new();
        // The project as a rollback of all of them would make it.
        let mut back = set.clone();
        for one in moves.iter().filter(|_| how != How::RollBack) {
            if let Ok(package) = self.earlier(&one.id, &one.was.current) {
                let member = Member {
                    version: one.was.current.version,
                    package: Ok(package),
                    ..back[&one.id].clone()
                };
                back.insert(one.id.clone(), member);
            }
        }
        for one in &moves {
            let refuse = |why: OperationError| OperationError {
                message: format!("{}: {}", how.refused(one), why.message),
                ..why
            };
            if let Some(why) = fit::misfit_changes(&one.package, &set[&one.id].changes) {
                return Err(refuse(why));
            }
            let notes = notes.entry(&one.id).or_default();
            let flaws = flaws.entry(&one.id).or_default();
            if how != How::RollBack {
                let operations = &self.computer.operations;
                let found = if one.is_known() {
                    let (found, more) = one.package.flaws(operations);
                    if how == How::FromFolder {
                        flaws.extend(found.iter().map(|flaw| format!("In the package, {flaw}")));
                    }
                    more
                } else {
                    let checked = one.package.check(operations);
                    checked.map_err(|err| refuse(of("the skill package was refused", &err)))?
                };
                notes.extend(found.iter().map(|note| format!("In the package, {note}.")));
            }
            if how == How::FromFolder && self.shelf.of(&one.id).next().is_some() {
                flaws.push(format!(
                    "BetterStudio comes with a skill `{}` too, and this isn't that one",
                    one.id
                ));
            }
            notes.extend(self.about_the_one_before(one));
            if how != How::RollBack {
                match self.no_way_back(one, &back) {
                    None => _ = can_go_back.insert(&one.id),
                    Some(why) => notes.push(format!(
                        "Rolling back to {} would be refused as things are here: {why}.",
                        one.was.current.version
                    )),
                }
            }
            if let Ok(Some(_)) = &set[&one.id].changes {
                notes.push(format!(
                    "The project's own changes in {OVERRIDES_FOLDER}/{}.toml fit this version, and \
                     stay as they are.",
                    one.id
                ));
            }
        }
        self.fit_together(&moves, &set, how, lock)?;
        self.note_who_does_without(&moves, &set, lock, &mut notes);

        let waiting = self.waiting_changes(&set);
        let offers = Fit::new(&set, &waiting, self.shelf, self.computer, None);
        if how == How::FromFolder {
            // Before the person is asked, not after.
            self.approvals.as_ref().map_err(Clone::clone)?.check()?;
        }
        let mut after = before.clone();
        if !moves.is_empty() {
            for one in moves.iter().filter(|_| !dry_run) {
                if how == How::FromFolder {
                    let approvals = self.approvals.as_ref().map_err(Clone::clone)?;
                    approvals.add(&one.package)?;
                }
                let put = self.copies.write(&one.id, &one.pin, &one.package)?;
                if let Some(aside) = &put.aside {
                    notes.entry(&one.id).or_default().push(format!(
                        "The files of {} had been changed. The changed ones are kept in {aside}.",
                        one.pin.version
                    ));
                }
            }
            after = Some(self.write_lock(before.as_deref(), &next, dry_run)?);
        }

        let done = |id: &SkillId, what, was, flaws, notes| {
            let offer = offers.offer(id);
            // One that can't be read has nothing to offer, and why is all there is to say.
            let unread = set[id].package.as_ref().err().cloned();
            Done {
                id: id.clone(),
                pin: next.skills[id].current.clone(),
                what,
                was,
                can_go_back: can_go_back.contains(id),
                before: before.clone(),
                after: after.clone(),
                flaws,
                stops: unread.into_iter().chain(offer.stops).collect(),
                gaps: offer.gaps,
                tools: offer.tools,
                notes,
            }
        };
        let what = match how {
            How::Update | How::FromFolder => What::Updated,
            How::RollBack => What::RolledBack,
        };
        let moved = moves.iter().map(|one| {
            let flaws = flaws.remove(&one.id).unwrap_or_default();
            let notes = notes.remove(&one.id).unwrap_or_default();
            done(&one.id, what, Some(one.was.current.clone()), flaws, notes)
        });
        let mut all: Vec<_> = moved.collect();
        all.extend(stay.iter().map(|(id, newest)| {
            let now = lock.skills[id].current.version;
            let note = match *newest == now {
                true => format!("The project has {now} already."),
                false => format!(
                    "The newest one here that is through its checks is {newest}, and the project has \
                     {now}, so it stays. To go back to an older one, name it."
                ),
            };
            done(id, What::Nothing, None, Vec::new(), vec![note])
        }));
        Ok(all)
    }

    fn member(&self, one: &Move) -> Member {
        Member {
            version: one.pin.version,
            own: one.pin.from == Origin::Folder && self.shelf.exact(&one.id, &one.pin).is_none(),
            package: Ok(one.package.clone()),
            changes: self.own_changes(&one.id),
        }
    }

    /// What becomes of the version that a move takes the place of.
    fn about_the_one_before(&self, one: &Move) -> Option<String> {
        let (id, was) = (&one.id, &one.was.current);
        let changed = matches!(self.copies.read(id, was, None), Err(Bad::Changed(_)));
        changed.then(|| {
            format!(
                "The files of {} had been changed. They stay in {}, and nothing reads them there now.",
                was.version,
                Copies::name(id, was)
            )
        })
    }

    /// Why an update couldn't be rolled back here as things are. `back` is the project after that.
    fn no_way_back(&self, one: &Move, back: &Set) -> Option<String> {
        let package = match self.earlier(&one.id, &one.was.current) {
            Ok(package) => package,
            Err(why) => return Some(why.message),
        };
        if let Some(why) = fit::misfit_changes(&package, &back[&one.id].changes) {
            return Some(why.message);
        }
        let view = view(back);
        let refusal = self.refusal(&one.id, &view, How::RollBack)?;
        Some(refusal.text(&one.id, &view))
    }

    /// Why a move of `id` doesn't fit the others.
    fn refusal<'v>(&'v self, id: &'v SkillId, view: &View<'v>, how: How) -> Option<Refusal<'v>> {
        match fit::refusal(id, view, self.shelf, false) {
            // The project had this version beside them before. If one does conflict, both stop and
            // say so.
            Some(Refusal::Unread(_)) if how == How::RollBack => fit::refusal_of_users(id, view),
            refusal => refusal,
        }
    }

    /// Refuses versions that don't go with each other or with the project's other skills, and says
    /// which do, if that was found.
    fn fit_together(
        &self,
        moves: &[Move],
        set: &Set,
        how: How,
        lock: &LockFile,
    ) -> Result<(), OperationError> {
        let view = view(set);
        for one in moves {
            let Some(refusal) = self.refusal(&one.id, &view, how) else {
                continue;
            };
            if let Refusal::Unread(other) = refusal
                && let Err(why) = &set[other].package
            {
                return Err(OperationError {
                    message: format!("{}: {}", how.refused(one), fit::unread(other, why)),
                    ..why.clone()
                });
            }
            let why = refusal.text(&one.id, &view);
            let advice = match how {
                How::RollBack => self.together(moves, lock),
                How::Update | How::FromFolder => self.way(moves, how, lock, &why),
            };
            let what = how.refused(one);
            return Err(refused(
                refusal.reason(&view),
                format!("{what}: {why}{advice}"),
            ));
        }
        Ok(())
    }

    /// How to get to versions that go with these, as the end of a refusal.
    fn way(&self, moves: &[Move], how: How, lock: &LockFile, refusal: &str) -> String {
        let (now, _) = self.read(lock);
        let mut project = view(&now);
        let mut aim = Aim::default();
        match (how, moves) {
            (How::FromFolder, [one]) => {
                aim.skill = Some(&one.id);
                aim.last = true;
                aim.before = project.get(&one.id).copied();
                let mut here = fit::here(&one.package);
                here.own = true;
                here.changes = aim.before.map_or(here.changes, |before| before.changes);
                project.insert(&one.id, here);
            }
            _ => aim.update = moves.iter().map(|one| &one.package).collect(),
        }
        let waiting = self.waiting_changes(&now);
        let operations = &self.computer.operations;
        let mut planner = Planner::new(&project, &waiting, self.shelf, operations, None, None);
        match planner.way(&aim) {
            Ok(steps) if how == How::FromFolder => format!(". {}", fit::first_do(&steps)),
            Ok(steps) => match steps.len() {
                1 => format!(". Update them in one step: {}", fit::in_words(&steps)),
                _ => format!(". These work, in this order: {}", fit::in_words(&steps)),
            },
            Err(why) if why == refusal => String::new(),
            Err(why) => format!(". No way was found to change the others so that it fits: {why}"),
        }
    }

    /// Which skills can be rolled back with these so that all go together, as the end of a refusal.
    fn together(&self, moves: &[Move], lock: &LockFile) -> String {
        let (mut set, _) = self.read(lock);
        let mut ids: BTreeSet<SkillId> = BTreeSet::new();
        for one in moves {
            set.insert(one.id.clone(), self.member(one));
            ids.insert(one.id.clone());
        }
        loop {
            let other = {
                let view = view(&set);
                let refusal = |id| fit::refusal(id, &view, self.shelf, false);
                match ids.iter().find_map(refusal) {
                    None => break,
                    Some(Refusal::Need(_, need)) => need.id.clone(),
                    Some(Refusal::Unfit(other, _)) => other.clone(),
                    Some(_) => return String::new(),
                }
            };
            if ids.contains(&other) {
                return String::new();
            }
            let was = lock.skills.get(&other);
            let back = was.and_then(|was| self.back(&other, was).ok());
            let back = back.map(|back| self.member(&back)).filter(|member| {
                let package = member.package.as_ref();
                package.is_ok_and(|p| fit::misfit_changes(p, &member.changes).is_none())
            });
            let Some(member) = back else {
                return format!(
                    ". Rolling back `{other}` too wouldn't help, because there is no earlier version \
                     of it that fits"
                );
            };
            set.insert(other.clone(), member);
            ids.insert(other);
        }
        let ids: Vec<_> = ids.iter().map(SkillId::as_str).collect();
        let command = format!("`betterstudio skills rollback {}`", ids.join(" "));
        format!(". Roll them back together: {command}")
    }

    /// Notes at each move the skills that could do with the version before, and now do without.
    fn note_who_does_without<'m>(
        &self,
        moves: &'m [Move],
        set: &Set,
        lock: &LockFile,
        notes: &mut BTreeMap<&'m SkillId, Vec<String>>,
    ) {
        let view = view(set);
        for one in moves {
            let was = lock.skills[&one.id].current.version;
            let lost = view.keys().filter(|other| {
                let mut needs = fit::needs_of(other, &view).iter();
                needs.any(|need| {
                    need.id == one.id
                        && need.optional
                        && fit::in_range(need, was)
                        && !fit::in_range(need, one.pin.version)
                })
            });
            let lost = names(lost);
            if !lost.is_empty() {
                notes.entry(&one.id).or_default().push(format!(
                    "These skills now do without `{}`, because they can't use this version: {lost}.",
                    one.id
                ));
            }
        }
    }
}

/// Refuses an empty list, and one with a skill twice.
fn each_once<'a>(ids: impl Iterator<Item = &'a SkillId>) -> Result<(), OperationError> {
    let mut seen = BTreeSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(refused("twice", format!("`{id}` is named twice")));
        }
    }
    match seen.is_empty() {
        true => Err(refused("no_skill", "name at least one skill")),
        false => Ok(()),
    }
}
