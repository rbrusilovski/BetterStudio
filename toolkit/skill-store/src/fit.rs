//! Whether the skills of a project fit together. This is looked at when one is installed or
//! removed, and again at every use, because Git can merge two good lock files into a bad one.
//!
//! **Only a need that fits counts as a link between two skills:** the needed one is in the project,
//! in a version the other can use. A need that doesn't fit is a fault of the skill that has it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use betterstudio_protocol::{OperationDescriptor, OperationError};
use betterstudio_skill_package::{
    NeededSkill, OVERRIDES_FOLDER, Overrides, Package, PartKind, SkillId, SkillVersion, tokens,
    without_how_to_find,
};
use serde_json::json;

use crate::computer::{Computer, Offer};
use crate::plan::{Aim, Planner, Step, in_order};
use crate::problem::{missing, of, refused, with};
use crate::shelf::Shelf;

/// The most tokens of instructions in one use (0019 rule 9).
pub const INSTRUCTION_TOKENS: usize = 4000;
/// The most that BetterStudio adds around a page (the format page).
pub(crate) const AROUND_A_PAGE: usize = 250;
/// The most problems given of the skills that a skill needs, and the most names in a message. Its
/// own problems are all given.
pub(crate) const MOST: usize = 10;

/// One skill of the project, as far as it can be read here.
#[derive(Debug, Clone)]
pub(crate) struct Member {
    pub version: SkillVersion,
    /// Whether it is from a folder, and not one that BetterStudio comes with.
    pub own: bool,
    /// Or why it can't be used, already in words.
    pub package: Result<Package, OperationError>,
    /// The project's own changes to it, if there are any, or why they can't be read.
    pub changes: Result<Option<Overrides>, OperationError>,
}

/// A project's own changes to skills, or why they can't be read.
pub(crate) type OwnChanges = BTreeMap<SkillId, Result<Option<Overrides>, OperationError>>;

/// The skills of a project.
pub(crate) type Set = BTreeMap<SkillId, Member>;

/// One skill, as far as the others are concerned. Without a package if it can't be read here.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Here<'a> {
    pub version: SkillVersion,
    pub package: Option<&'a Package>,
    /// Whether it is from a folder, and not one that BetterStudio comes with.
    pub own: bool,
    pub changes: Changes<'a>,
}

/// The project's own changes to a skill.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Changes<'a> {
    None,
    These(&'a Overrides),
    /// They can't be read, so no version of the skill can be used.
    Unread,
}

impl<'a> Changes<'a> {
    pub fn of(changes: &'a Result<Option<Overrides>, OperationError>) -> Self {
        match changes {
            Ok(None) => Self::None,
            Ok(Some(changes)) => Self::These(changes),
            Err(_) => Self::Unread,
        }
    }

    /// Whether they can be used with this version of the skill.
    pub fn fit(self, package: &Package) -> bool {
        match self {
            Self::None => true,
            Self::These(changes) => changes.check(package).is_ok(),
            Self::Unread => false,
        }
    }
}

/// Why the project's own changes to `package` stop it, if they do.
pub(crate) fn misfit_changes(
    package: &Package,
    changes: &Result<Option<Overrides>, OperationError>,
) -> Option<OperationError> {
    let changes = match changes {
        Ok(None) => return None,
        Ok(Some(changes)) => changes,
        Err(why) => return Some(why.clone()),
    };
    let why = changes.check(package).err()?;
    let m = package.manifest();
    let what = format!(
        "the project's own changes don't fit `{}` {}",
        m.id, m.version
    );
    let mut error = of(&what, &why);
    error.message += &format!(
        ".\nNone of them was left out or changed. If a text is still right for that part, add the \
         part's checksum to its `fits`. Otherwise write another `[[replace]]` for it, or take the \
         one there is out of {OVERRIDES_FOLDER}/{}.toml",
        m.id
    );
    Some(with(error, json!({ "reason": "project_changes" })))
}

/// The skills of a project, or of what it could become.
pub(crate) type View<'a> = BTreeMap<&'a SkillId, Here<'a>>;

pub(crate) fn view(set: &Set) -> View<'_> {
    let here = |(id, member)| (id, member_here(member));
    set.iter().map(here).collect()
}

fn member_here(member: &Member) -> Here<'_> {
    Here {
        version: member.version,
        package: member.package.as_ref().ok(),
        own: member.own,
        changes: Changes::of(&member.changes),
    }
}

pub(crate) fn in_range(need: &NeededSkill, version: SkillVersion) -> bool {
    need.from <= version && version < need.below
}

fn range(need: &NeededSkill) -> String {
    format!(
        "version {} or later, but earlier than {}",
        need.from, need.below
    )
}

/// `` `a`, `b` `` and, if there are many, how many more.
pub(crate) fn names(ids: impl IntoIterator<Item = impl std::fmt::Display>) -> String {
    let mut ids: Vec<_> = ids.into_iter().map(|id| format!("`{id}`")).collect();
    let more = ids.len().saturating_sub(MOST);
    ids.truncate(MOST);
    match more {
        0 => ids.join(", "),
        _ => format!("{} and {more} more", ids.join(", ")),
    }
}

/// The skills that `package` needs.
pub(crate) fn needs(package: &Package) -> &[NeededSkill] {
    &package.manifest().skills
}

/// The skills that `id` needs, if it can be read.
pub(crate) fn needs_of<'a>(id: &SkillId, view: &View<'a>) -> &'a [NeededSkill] {
    let package = view.get(id).and_then(|here| here.package);
    package.map(needs).unwrap_or_default()
}

pub(crate) fn fits(need: &NeededSkill, view: &View<'_>) -> bool {
    view.get(&need.id)
        .is_some_and(|here| in_range(need, here.version))
}

/// The skills that `id` needs and that fit, the optional ones only if asked.
pub(crate) fn links<'v, 'a>(
    id: &SkillId,
    view: &'v View<'a>,
    optional: bool,
) -> impl Iterator<Item = &'a SkillId> + use<'v, 'a> {
    (needs_of(id, view).iter())
        .filter(move |need| optional || !need.optional)
        .filter(|need| fits(need, view))
        .map(|need| &need.id)
}

/// The skill, every skill it requires and has here, and every one those require.
pub(crate) fn needed<'a>(id: &'a SkillId, view: &View<'a>) -> BTreeSet<&'a SkillId> {
    let mut all = BTreeSet::from([id]);
    let mut left = vec![id];
    while let Some(id) = left.pop() {
        for need in links(id, view, false) {
            if all.insert(need) {
                left.push(need);
            }
        }
    }
    all
}

/// The skills that need each other in circles.
#[derive(Debug, Default)]
pub(crate) struct Circles<'a> {
    all: Vec<BTreeSet<&'a SkillId>>,
    /// Which one a skill is in.
    of: BTreeMap<&'a SkillId, usize>,
}

impl<'a> Circles<'a> {
    /// Kosaraju's way to find them, with lists in place of calls, so that a long chain can't use up
    /// the stack.
    pub(crate) fn among(view: &View<'a>, optional: bool) -> Self {
        let mut done = Vec::new();
        let mut seen = BTreeSet::new();
        let mut back: BTreeMap<&SkillId, Vec<&SkillId>> = BTreeMap::new();
        for &start in view.keys() {
            if !seen.insert(start) {
                continue;
            }
            let mut path = vec![(start, links(start, view, optional))];
            while let Some((id, needs)) = path.last_mut() {
                let id = *id;
                match needs.next() {
                    Some(need) => {
                        back.entry(need).or_default().push(id);
                        if seen.insert(need) {
                            path.push((need, links(need, view, optional)));
                        }
                    }
                    None => {
                        done.push(id);
                        path.pop();
                    }
                }
            }
        }
        let mut circles = Self::default();
        let mut placed = BTreeSet::new();
        for start in done.into_iter().rev() {
            if !placed.insert(start) {
                continue;
            }
            let mut circle = BTreeSet::from([start]);
            let mut left = vec![start];
            while let Some(id) = left.pop() {
                for &user in back.get(id).into_iter().flatten() {
                    if placed.insert(user) {
                        circle.insert(user);
                        left.push(user);
                    }
                }
            }
            if circle.len() > 1 {
                circles
                    .of
                    .extend(circle.iter().map(|id| (*id, circles.all.len())));
                circles.all.push(circle);
            }
        }
        circles
    }

    pub(crate) fn with(&self, id: &SkillId) -> Option<&BTreeSet<&'a SkillId>> {
        self.of.get(id).map(|at| &self.all[*at])
    }
}

/// What to say about a circle. `inner` are those that skills require each other in.
fn way_out(circle: &BTreeSet<&SkillId>, view: &View<'_>, inner: &Circles<'_>) -> OperationError {
    // Only what nothing else requires can go.
    let used_by: Vec<_> = (circle.iter())
        .map(|id| (id, users(id, view, inner).require))
        .collect();
    let first = used_by.iter().filter(|(_, users)| users.is_empty());
    let first = names(first.map(|(id, _)| id));
    let way_out = if first.is_empty() {
        // Those that need one of these come before it.
        let outside: BTreeSet<_> = used_by.iter().flat_map(|(_, users)| users).collect();
        let outside: Vec<_> = outside.into_iter().copied().collect();
        let outside = in_order(&outside, |id| users(id, view, inner).require);
        let outside = outside.into_iter().filter(|id| !circle.contains(id));
        format!(
            "Others need them, so remove these first, in this order: {}. Then remove one of the \
             circle",
            names(outside)
        )
    } else {
        format!("Remove one of them. This can go now: {first}")
    };
    refused(
        "circle",
        format!(
            "these skills need each other in a circle, so none of them can be used: {}. {way_out}",
            names(circle)
        ),
    )
}

/// A project's skills with everything that is wrong between them and with this computer.
pub(crate) struct Fit<'a> {
    set: &'a Set,
    /// The project's own changes to skills that aren't in it.
    waiting: &'a OwnChanges,
    view: View<'a>,
    shelf: &'a Shelf,
    circles: Circles<'a>,
    /// What to say about each of them.
    ways_out: Vec<OperationError>,
    /// What each skill finds, apart from the skills it needs.
    own: BTreeMap<&'a SkillId, Offer>,
    /// The skills that are said how to get what they require.
    planned: BTreeSet<&'a SkillId>,
    operations: &'a [OperationDescriptor],
    /// The first reason why a skill can't be used, once it was asked for.
    blocked: RefCell<BTreeMap<&'a SkillId, Option<String>>>,
}

impl<'a> Fit<'a> {
    /// `new` is the skill of `set` that isn't in the project yet, if there is one.
    pub fn new(
        set: &'a Set,
        waiting: &'a OwnChanges,
        shelf: &'a Shelf,
        computer: &'a Computer,
        new: Option<&SkillId>,
    ) -> Self {
        let view = view(set);
        let circles = Circles::among(&view, true);
        let inner = Circles::among(&view, false);
        let ways_out = circles
            .all
            .iter()
            .map(|c| way_out(c, &view, &inner))
            .collect();
        // Either side of a conflict may name it.
        let mut conflicts: BTreeMap<&SkillId, BTreeSet<&SkillId>> = BTreeMap::new();
        for (&id, here) in &view {
            let named = here.package.map(|p| &p.manifest().conflicts[..]);
            for other in named.unwrap_or_default() {
                if let Some((other, _)) = set.get_key_value(other) {
                    conflicts.entry(id).or_default().insert(other);
                    conflicts.entry(other).or_default().insert(id);
                }
            }
        }
        let closed = set.iter().find_map(|(id, member)| {
            let why = member.package.as_ref().err()?;
            (new != Some(id)).then(|| unread(id, why))
        });
        let mut planner = Planner::new(&view, waiting, shelf, &computer.operations, new, closed);
        let mut own = BTreeMap::new();
        let mut planned = BTreeSet::new();
        for (&id, here) in &view {
            let Some(package) = here.package else {
                continue;
            };
            let unmet = needs(package).iter().filter(|need| !fits(need, &view));
            let (likes, requires): (Vec<_>, Vec<_>) = unmet.partition(|need| need.optional);
            let mut stops: Vec<_> = requires
                .iter()
                .map(|need| misfit(need, &view, new))
                .collect();
            let (advice, all) = advise(&requires, (id, new == Some(id)), new, shelf, &mut planner);
            if all {
                planned.insert(id);
            }
            for (stop, advice) in stops.iter_mut().zip(advice) {
                stop.message = format!("it needs {}{advice}", stop.message);
            }
            for other in conflicts.get(id).into_iter().flatten() {
                stops.push(refused(
                    "conflict",
                    format!(
                        "`{id}` and `{other}` conflict, so they can't be in the same project{}",
                        // Which one goes is for whoever has both.
                        match new.is_some_and(|new| [id, other].contains(&new)) {
                            true => "",
                            false => ": remove one of them",
                        }
                    ),
                ));
            }
            stops.extend(misfit_changes(package, &set[id].changes));
            let mut offer = computer.offer(package);
            stops.append(&mut offer.stops);
            offer.stops = stops;
            for need in likes {
                // It comes after the skill itself, which does without.
                let (advice, _) = advise(&[need], (id, false), new, shelf, &mut planner);
                (offer.gaps).push(format!(
                    "does without something optional, {}{}",
                    misfit(need, &view, new).message,
                    advice.concat()
                ));
            }
            own.insert(id, offer);
        }
        Self {
            set,
            waiting,
            view,
            shelf,
            circles,
            ways_out,
            own,
            planned,
            operations: &computer.operations,
            blocked: RefCell::default(),
        }
    }

    /// What a skill finds here: the project's other skills and this computer.
    pub fn offer(&self, id: &SkillId) -> Offer {
        let mut all = Offer::default();
        let Some((id, _)) = self.set.get_key_value(id) else {
            return all;
        };
        let needed = needed(id, &self.view);
        all.stops.extend(self.circle(&needed));
        let mut others = Offer::default();
        for &by in &needed {
            let member = &self.set[by];
            let Some(own) = self.own.get(by) else {
                if let (Err(why), true) = (&member.package, by != id) {
                    others.stops.push(OperationError {
                        message: format!(
                            "it needs `{by}`, which can't be used: {}",
                            brief(by, &why.message)
                        ),
                        ..why.clone()
                    });
                }
                continue;
            };
            let gaps = needs_of(by, &self.view).iter();
            let gaps = gaps.filter(|need| need.optional && fits(need, &self.view));
            let gaps = gaps.filter_map(|need| {
                // An optional skill that itself can't be used is one to do without.
                let why = self.blocked(&need.id)?;
                Some(format!(
                    "does without something optional, the skill `{}`, which can't be used: {why}",
                    need.id
                ))
            });
            let gaps = own.gaps.iter().cloned().chain(gaps);
            if by == id {
                all.tools = own.tools.clone();
                all.stops.extend(own.stops.iter().cloned());
                all.gaps.extend(gaps);
                continue;
            }
            // Whose it is, when it isn't the skill's own.
            let stops = own.stops.iter().map(|stop| OperationError {
                message: format!("`{by}`, which it needs: {}", stop.message),
                ..stop.clone()
            });
            others.stops.extend(stops);
            others
                .gaps
                .extend(gaps.map(|gap| format!("needs `{by}`, which {gap}")));
        }
        let more = others.stops.len().saturating_sub(MOST);
        all.stops.extend(others.stops.into_iter().take(MOST));
        if more > 0 {
            let text = format!("the skills it needs have {more} more problems");
            all.stops.push(refused("more", text));
        }
        let more = others.gaps.len().saturating_sub(MOST);
        all.gaps.extend(others.gaps.into_iter().take(MOST));
        if more > 0 {
            (all.gaps).push(format!("needs skills that do without {more} more things"));
        }
        // A conflict may be named by either side, and one side can't be read.
        let unread: Vec<_> = (self.set.iter())
            .filter(|(other, member)| *other != id && member.package.is_err())
            .map(|(other, _)| other)
            .collect();
        if !unread.is_empty() {
            all.gaps.push(format!(
                "may conflict with these, which can't be read here to tell: {}",
                names(unread)
            ));
        }
        all
    }

    /// The first reason why a skill of the project can't be used here at all.
    fn blocked(&self, id: &'a SkillId) -> Option<String> {
        if let Some(known) = self.blocked.borrow().get(id) {
            return known.clone();
        }
        let first = || {
            if let Err(why) = &self.set[id].package {
                return Some(brief(id, &why.message));
            }
            let needed = needed(id, &self.view);
            if let Some(circle) = self.circle(&needed) {
                return Some(circle.message);
            }
            let others = needed.into_iter().filter(|by| *by != id);
            [id].into_iter().chain(others).find_map(|by| {
                let why = match &self.set[by].package {
                    Err(why) => brief(by, &why.message),
                    Ok(_) => self.own.get(by)?.stops.first()?.message.clone(),
                };
                Some(match by == id {
                    true => why,
                    false => format!("`{by}`, which it needs: {why}"),
                })
            })
        };
        let first = first();
        self.blocked.borrow_mut().insert(id, first.clone());
        first
    }

    /// The first circle that one of these skills is in, and the way out.
    fn circle(&self, needed: &BTreeSet<&SkillId>) -> Option<OperationError> {
        let at = needed.iter().find_map(|id| self.circles.of.get(id))?;
        self.ways_out.get(*at).cloned()
    }

    /// Why `id`, which is new to the project, can't be installed beside the others.
    pub fn newcomer(&self, id: &SkillId) -> Result<(), OperationError> {
        let Some((id, _)) = self.view.get_key_value(id) else {
            return Ok(());
        };
        let Some(refusal) = refusal(id, &self.view, self.shelf, false) else {
            return Ok(());
        };
        let refusal = match refusal {
            // Said before anyone is sent around it.
            Refusal::Need(..) if self.all_read_but(id) && !self.planned.contains(id) => {
                circle_ahead(id, &self.view, self.shelf).map_or(refusal, Refusal::Circle)
            }
            _ => refusal,
        };
        let text = refusal.text(id, &self.view);
        Err(match refusal {
            Refusal::Need(..) | Refusal::Conflict(..) => self.between(id),
            Refusal::Circle(_) => refused("circle", text),
            Refusal::Unread(other) => match &self.set[other].package {
                Err(why) => OperationError {
                    message: unread(other, why),
                    ..why.clone()
                },
                Ok(_) => refused("unread", text),
            },
            Refusal::Unfit(other, need) => {
                let instead = self.instead(id, other, need);
                refused("skill_version", format!("{text}{instead}"))
            }
            Refusal::TooLong(..) => refused("too_long_together", text),
        })
    }

    /// Why `id`, which is new to the project, is in a version that a skill here can't use, if it is.
    pub fn wrong_version(&self, id: &SkillId) -> Option<OperationError> {
        let (id, here) = self.view.get_key_value(id)?;
        let (other, need) = unfit(id, &self.view).next()?;
        let text = unfit_for(other, need, here.version);
        let instead = self.instead(id, other, need);
        Some(refused("skill_version", format!("{text}{instead}")))
    }

    /// What to install in the place of `id` so that `other` can use it, as the end of a refusal.
    fn instead(&self, id: &SkillId, other: &SkillId, need: &NeededSkill) -> String {
        let mut others = self.view.clone();
        others.remove(id);
        // It counts as one that isn't there, so its changes wait too.
        let mut waiting = self.waiting.clone();
        waiting.insert(id.clone(), self.set[id].changes.clone());
        let mut planner = Planner::new(&others, &waiting, self.shelf, self.operations, None, None);
        match planner.plan(other, false, &[need]) {
            Ok(plan) => match &plan[..] {
                [package] => format!(". Install this one instead: {}", command(package)),
                _ => format!(
                    ". Install these instead, in this order: {}",
                    commands(&plan)
                ),
            },
            Err(_) => String::new(),
        }
    }

    fn all_read_but(&self, id: &SkillId) -> bool {
        let mut others = self.set.iter().filter(|(other, _)| *other != id);
        others.all(|(_, member)| member.package.is_ok())
    }

    /// Everything between `id`, those it needs and the others that stops it. Its own problems are
    /// all given, or the one with the reason might be left out.
    fn between(&self, id: &SkillId) -> OperationError {
        // What this computer lacks is no reason: the lock file is for all of the project's.
        let of = |by: &SkillId| {
            let stops = self.own.get(by).map(|own| &own.stops[..]);
            let stops = stops.unwrap_or_default().iter();
            stops.filter(|stop| BETWEEN.contains(&reason(stop)))
        };
        let mut problems: Vec<OperationError> = of(id).cloned().collect();
        let most = problems.len() + MOST;
        for by in needed(id, &self.view).into_iter().filter(|by| *by != id) {
            problems.extend(of(by).map(|stop| OperationError {
                message: format!("`{by}`, which it needs: {}", stop.message),
                ..stop.clone()
            }));
        }
        let more = problems.len().saturating_sub(most);
        problems.truncate(most);
        let more = match more {
            0 => String::new(),
            _ => format!("\nand {more} more"),
        };
        let all: Vec<_> = problems.iter().map(|p| p.message.as_str()).collect();
        let message = all.join("\n") + &more;
        let first = problems.into_iter().next();
        // There is one, or it wouldn't have been refused.
        let first = first.unwrap_or_else(|| refused("skill_missing", ""));
        OperationError { message, ..first }
    }

    /// The skills that require another version of `id` than the one here, each as a sentence.
    pub fn users_it_fails(&self, id: &SkillId) -> Vec<String> {
        let version = self.view.get(id).map(|here| here.version);
        let users = unfit(id, &self.view).zip(version.into_iter().cycle());
        let users = users.map(|((other, need), version)| unfit_for(other, need, version));
        users.collect()
    }

    /// Whether `id` makes a skill and those it needs too long to read together.
    pub fn too_long(&self, id: &SkillId) -> Option<OperationError> {
        let (user, tokens) = too_long(id, &self.view)?;
        let text = too_long_text(user, tokens);
        Some(refused("too_long_together", text))
    }
}

/// A skill that `id` makes too long to read together with those it needs, and their tokens.
pub(crate) fn too_long<'a>(id: &SkillId, view: &View<'a>) -> Option<(&'a SkillId, usize)> {
    let mut lengths = BTreeMap::new();
    // Only those that need it, however far off, can become longer.
    let mut users = BTreeSet::new();
    let mut left: Vec<_> = view
        .get_key_value(id)
        .map(|(id, _)| *id)
        .into_iter()
        .collect();
    let mut back: BTreeMap<&SkillId, Vec<&SkillId>> = BTreeMap::new();
    for &user in view.keys() {
        for need in links(user, view, false) {
            back.entry(need).or_default().push(user);
        }
    }
    while let Some(id) = left.pop() {
        if users.insert(id) {
            left.extend(back.get(id).into_iter().flatten());
        }
    }
    for user in users {
        let (mut entries, mut workflow) = (0, 0);
        for by in needed(user, view) {
            let (entry, longest) = *(lengths.entry(by)).or_insert_with(|| length(by, view));
            entries += entry;
            workflow = workflow.max(longest);
        }
        let tokens = entries + workflow;
        if tokens > INSTRUCTION_TOKENS {
            return Some((user, tokens));
        }
    }
    None
}

/// The skills that require another version of `id` than the one here.
pub(crate) fn unfit<'v, 'a>(
    id: &'v SkillId,
    view: &'v View<'a>,
) -> impl Iterator<Item = (&'a SkillId, &'a NeededSkill)> + use<'v, 'a> {
    let others = view.keys().filter(move |other| **other != id);
    others.filter_map(move |other| {
        let mut needs = needs_of(other, view).iter();
        let need = needs.find(|need| need.id == *id && !need.optional)?;
        (!fits(need, view)).then_some((*other, need))
    })
}

fn unfit_for(other: &SkillId, need: &NeededSkill, version: SkillVersion) -> String {
    format!(
        "`{other}` needs `{}`, {}, and this is {version}",
        need.id,
        range(need)
    )
}

/// What is wrong with a skill, for a message that may be shown on one line. The command that finds a
/// file from its number needs a line of its own, which it has where the skill is looked at.
pub(crate) fn brief(id: &SkillId, message: &str) -> String {
    match without_how_to_find(message) {
        None => message.into(),
        Some(rest) => {
            format!("{rest}\n`betterstudio skills inspect {id}` says how to find such a file")
        }
    }
}

/// The reasons that are between skills, and so the same on every computer.
const BETWEEN: [&str; 3] = ["skill_missing", "skill_version", "conflict"];

fn reason(err: &OperationError) -> &str {
    let reason = err.details.as_ref().and_then(|d| d["reason"].as_str());
    reason.unwrap_or_default()
}

fn command(package: &Package) -> String {
    let m = package.manifest();
    let note = match Shelf::is_candidate(package) {
        true => " (a candidate, which isn't through its checks yet)",
        false => "",
    };
    let (id, version) = (&m.id, m.version);
    format!("`betterstudio skills install {id} --version {version}`{note}")
}

pub(crate) const NONE_FITS: &str =
    "No version in this BetterStudio is one of those: update BetterStudio";
pub(crate) const ASK: &str = "BetterStudio doesn't come with it: ask the person for the folder of a \
                              version that fits, and to install it from there, in a terminal";
const OWN: &str = "That one is the project's own, from a folder. BetterStudio's skill of the same \
                   name is another one, and no update will change one into the other";
const UPDATE: &str = "No way was found to update it as things are";

/// What to do about each of these needs that a skill has and the project doesn't meet, as the end of
/// the sentence about it, and whether all that BetterStudio can bring has a plan. `by` is that skill,
/// and whether it is installed after all this. **Nothing that has to be removed first is advised:**
/// see `plan.rs`.
fn advise<'a>(
    needs: &[&'a NeededSkill],
    by: (&'a SkillId, bool),
    new: Option<&SkillId>,
    shelf: &'a Shelf,
    planner: &mut Planner<'a>,
) -> (Vec<String>, bool) {
    // Whether something is in the way that no install can change.
    let mut stuck = false;
    let mut to_plan = Vec::new();
    let mut to_update = Vec::new();
    let mut advice = Vec::new();
    for need in needs {
        let ours = shelf.of(&need.id).next().is_some();
        let there = planner.has(&need.id);
        advice.push(if there.is_some() && new == Some(&need.id) {
            // Another version of the new one would do. Its refusal says which.
            stuck = true;
            String::new()
        } else if ours && there.is_some_and(|there| there.own) {
            stuck = true;
            format!(". {OWN}")
        } else if ours && fitting(&need.id, &[need], shelf).is_empty() {
            stuck = true;
            format!(". {NONE_FITS}")
        } else if ours && there.is_some() {
            to_update.push(advice.len());
            String::new()
        } else if !ours {
            format!(": {ASK}")
        } else {
            to_plan.push((advice.len(), *need));
            String::new()
        });
    }
    let aim = Aim {
        skill: Some(by.0),
        needs: needs.to_vec(),
        last: by.1,
        ..Aim::default()
    };
    if !to_update.is_empty() {
        return match planner.way(&aim) {
            Ok(steps) => {
                advice[to_update[0]] = format!(". {}", first_do(&steps));
                (advice, true)
            }
            Err(why) => {
                for at in to_update {
                    advice[at] = format!(". {UPDATE}: {why}");
                }
                (advice, false)
            }
        };
    }
    if stuck || to_plan.is_empty() {
        return (advice, false);
    }
    // One plan for all of them, because what fits one need may not fit the next.
    let all: Vec<_> = to_plan.iter().map(|(_, need)| *need).collect();
    let why = match planner.plan(by.0, by.1, &all) {
        Ok(steps) => {
            advice[to_plan[0].0] = what_to_do(&steps);
            return (advice, true);
        }
        Err(why) => why,
    };
    // One that is missing may need another version of one that is there.
    if let Ok(steps) = planner.way(&aim) {
        advice[to_plan[0].0] = format!(". {}", first_do(&steps));
        return (advice, true);
    }
    // Each reason once, at the need that it is about.
    let mut found = BTreeSet::new();
    for &(at, need) in to_plan.iter().filter(|_| to_plan.len() > 1) {
        if let Err(why) = planner.plan(by.0, by.1, &[need]) {
            advice[at] = match found.contains(&why) {
                true => format!(". {NOT_NOW} either"),
                false => format!(". {NOT_NOW}: {why}"),
            };
            found.insert(why);
        }
    }
    if let (true, Some((at, _))) = (found.is_empty(), to_plan.last()) {
        let what = if to_plan.len() > 1 { NOT_ALL } else { NOT_NOW };
        advice[*at] = format!(". {what}: {why}");
    }
    (advice, false)
}

const NOT_NOW: &str = "No way was found to install it as things are";
const NOT_ALL: &str = "No way was found to install all that is missing as things are";

/// Why the command wouldn't install a skill beside the others.
pub(crate) enum Refusal<'a> {
    /// A skill lacks this. It is the new one, or one that it needs.
    Need(&'a SkillId, &'a NeededSkill),
    Conflict(&'a SkillId, &'a SkillId),
    Circle(BTreeSet<&'a SkillId>),
    /// Another skill can't be read, so nobody can tell whether the two conflict.
    Unread(&'a SkillId),
    /// Another skill needs a different version of the new one.
    Unfit(&'a SkillId, &'a NeededSkill),
    /// This one and what it needs, with their tokens.
    TooLong(&'a SkillId, usize),
}

impl Refusal<'_> {
    /// For programs.
    pub fn reason(&self, view: &View<'_>) -> &'static str {
        match self {
            Self::Need(_, need) if !view.contains_key(&need.id) => "skill_missing",
            Self::Need(..) | Self::Unfit(..) => "skill_version",
            Self::Conflict(..) => "conflict",
            Self::Circle(_) => "circle",
            Self::Unread(_) => "unread",
            Self::TooLong(..) => "too_long_together",
        }
    }

    /// Without advice. `new` is the skill that would be installed.
    pub fn text(&self, new: &SkillId, view: &View<'_>) -> String {
        let version = |id: &SkillId| view.get(id).map(|here| here.version);
        match self {
            Self::Need(by, need) => match version(&need.id) {
                None => format!("{}, which isn't in this project", what(by, need)),
                Some(version) => format!("{}, and not {version}", what(by, need)),
            },
            Self::Conflict(one, other) => conflict_text(one, other),
            Self::Circle(circle) => circle_text(circle.iter().copied()),
            Self::Unread(other) => unread_text(other),
            Self::Unfit(other, need) => match version(new) {
                None => what(other, need),
                Some(version) => unfit_for(other, need, version),
            },
            Self::TooLong(user, tokens) => too_long_text(user, *tokens),
        }
    }
}

/// **The one check of an install among the project's skills,** for the command and for every step
/// that is advised. `id` is the new skill, and in `view` already. `but_needs` is to leave out what it
/// lacks itself.
pub(crate) fn refusal<'a>(
    id: &'a SkillId,
    view: &View<'a>,
    shelf: &'a Shelf,
    but_needs: bool,
) -> Option<Refusal<'a>> {
    let needed = needed(id, view);
    for by in [id]
        .into_iter()
        .chain(needed.into_iter().filter(|by| *by != id))
    {
        let mut needs = needs_of(by, view).iter().filter(|need| !need.optional);
        let lacks = needs.find(|need| !fits(need, view));
        if let Some(need) = lacks.filter(|_| !(but_needs && by == id)) {
            return Some(match need.id == *id {
                // The project may have none, and another version of the new one would do.
                true => Refusal::Unfit(by, need),
                false => Refusal::Need(by, need),
            });
        }
        let package = view.get(by).and_then(|here| here.package);
        if let Some(other) = package.and_then(|package| conflict(package, view)) {
            return Some(Refusal::Conflict(by, other));
        }
    }
    if let Some(circle) = circle_ahead(id, view, shelf) {
        return Some(Refusal::Circle(circle));
    }
    let mut others = view.iter().filter(|(other, _)| **other != id);
    if let Some((other, _)) = others.find(|(_, here)| here.package.is_none()) {
        return Some(Refusal::Unread(other));
    }
    refusal_of_users(id, view)
}

/// The last part of [`refusal`]: what is wrong for the skills that need `id`.
pub(crate) fn refusal_of_users<'a>(id: &SkillId, view: &View<'a>) -> Option<Refusal<'a>> {
    if let Some((other, need)) = unfit(id, view).next() {
        return Some(Refusal::Unfit(other, need));
    }
    too_long(id, view).map(|(user, tokens)| Refusal::TooLong(user, tokens))
}

/// `` `a` needs the skill `b`, version … ``
pub(crate) fn what(by: &SkillId, need: &NeededSkill) -> String {
    format!("`{by}` needs the skill `{}`, {}", need.id, range(need))
}

fn conflict_text(one: &SkillId, other: &SkillId) -> String {
    format!("`{one}` and `{other}` conflict, so they can't be in the same project")
}

fn circle_text<'a>(circle: impl IntoIterator<Item = &'a SkillId>) -> String {
    format!(
        "these skills need each other in a circle, in the newest versions that fit: {}",
        names(circle)
    )
}

fn too_long_text(user: &SkillId, tokens: usize) -> String {
    format!(
        "`{user}` and the skills it needs have about {tokens} tokens of instructions, and one use \
         may have {INSTRUCTION_TOKENS}: shorten their pages"
    )
}

fn unread_text(id: &SkillId) -> String {
    format!(
        "nothing can be added or updated while `{id}` can't be read here, because the two may conflict"
    )
}

pub(crate) fn unread(id: &SkillId, why: &OperationError) -> String {
    format!(
        "{}. Put it right first: {}\nOr a person may decide that the project does without `{id}`, and \
         take it out: `betterstudio skills remove {id}`. That is their choice, never an agent's",
        unread_text(id),
        brief(id, &why.message)
    )
}

/// A need of a skill that the project doesn't meet. The message goes on from "needs".
fn misfit(need: &NeededSkill, view: &View<'_>, new: Option<&SkillId>) -> OperationError {
    let text = format!("the skill `{}`, {}", need.id, range(need));
    match view.get(&need.id) {
        None => missing(
            "skill_missing",
            format!("{text}, which isn't in this project"),
        ),
        Some(here) => {
            let whose = match new == Some(&need.id) {
                true => "this is",
                false => "this project has",
            };
            refused(
                "skill_version",
                format!("{text}, and {whose} {}", here.version),
            )
        }
    }
}

/// Goes on from what is missing.
fn what_to_do(plan: &[&Package]) -> String {
    match plan {
        [package] => format!(": install that first: {}", command(package)),
        _ => format!(". Install these first, in this order: {}", commands(plan)),
    }
}

/// What to do before something else, as a sentence without its end.
pub(crate) fn first_do(steps: &[Step<'_>]) -> String {
    match steps {
        [one] => format!("Do this first: {}", step(one)),
        _ => format!("Do these first, in this order: {}", in_words(steps)),
    }
}

pub(crate) fn in_words(steps: &[Step<'_>]) -> String {
    let all: Vec<_> = steps.iter().map(step).collect();
    all.join(", ")
}

fn step(step: &Step<'_>) -> String {
    let packages = match step {
        Step::Install(package) => return command(package),
        Step::Update(packages) => packages,
    };
    let which = packages.iter().map(|package| {
        let m = package.manifest();
        format!(" {}@{}", m.id, m.version)
    });
    let which: String = which.collect();
    let candidates = packages.iter().filter(|p| Shelf::is_candidate(p));
    let candidates: Vec<_> = candidates.map(|p| &p.manifest().id).collect();
    let note = match candidates[..] {
        [] => String::new(),
        _ => format!(
            " (candidates, which aren't through their checks yet: {})",
            names(candidates)
        ),
    };
    format!("`betterstudio skills update{which}`{note}")
}

fn commands(plan: &[&Package]) -> String {
    let all: Vec<_> = plan.iter().map(|package| command(package)).collect();
    all.join(", ")
}

/// A circle that `id` is in or needs, or that would only be found after sending someone around it:
/// once what is still missing is there too.
pub(crate) fn circle_ahead<'a>(
    id: &'a SkillId,
    view: &View<'a>,
    shelf: &'a Shelf,
) -> Option<BTreeSet<&'a SkillId>> {
    let coming = coming(id, view, shelf);
    let circles = Circles::among(&coming, true);
    let mut needed = needed(id, &coming).into_iter();
    needed.find_map(|id| circles.with(id).cloned())
}

/// `view` with what is still missing for `id`, each in the newest version that every skill
/// requiring it can use, without a conflict or a circle if there is one.
fn coming<'a>(id: &'a SkillId, view: &View<'a>, shelf: &'a Shelf) -> View<'a> {
    let mut coming = view.clone();
    let mut seen = BTreeSet::new();
    let mut left = vec![id];
    while let Some(id) = left.pop() {
        if !seen.insert(id) {
            continue;
        }
        for need in needs_of(id, &coming) {
            if !coming.contains_key(&need.id) {
                let ids = coming.keys();
                let required = ids.flat_map(|id| needs_of(id, &coming));
                let required: Vec<_> = required
                    .filter(|other| other.id == need.id && !other.optional)
                    .chain([need])
                    .collect();
                let fits = fitting(&need.id, &required, shelf);
                let good = |package: &&&Package| {
                    conflict(package, &coming).is_none() && !closes_a_circle(package, &coming)
                };
                let Some(next) = fits.iter().find(good).or(fits.first()) else {
                    continue;
                };
                coming.insert(&next.manifest().id, here(next));
            }
            left.push(&need.id);
        }
    }
    coming
}

/// A package that BetterStudio comes with, without changes of the project's.
pub(crate) fn here(package: &Package) -> Here<'_> {
    Here {
        version: package.manifest().version,
        package: Some(package),
        own: false,
        changes: Changes::None,
    }
}

/// The released versions of a skill that all these needs can use, the best first: the newest, and
/// those that aren't through their checks last.
pub(crate) fn fitting<'a>(
    id: &SkillId,
    required: &[&NeededSkill],
    shelf: &'a Shelf,
) -> Vec<&'a Package> {
    let mut fits: Vec<_> = (shelf.of(id))
        .filter(|p| (required.iter()).all(|need| in_range(need, p.manifest().version)))
        .collect();
    fits.sort_by_key(|p| std::cmp::Reverse((!Shelf::is_candidate(p), p.manifest().version)));
    fits
}

/// A skill here that `package` conflicts with. Either may name the other.
pub(crate) fn conflict<'a>(package: &Package, view: &View<'a>) -> Option<&'a SkillId> {
    let m = package.manifest();
    let mut named = m.conflicts.iter();
    let named = named.find_map(|id| view.get_key_value(id));
    let names_it = |here: &Here<'_>| {
        (here.package).is_some_and(|other| other.manifest().conflicts.contains(&m.id))
    };
    let other = named.or_else(|| view.iter().find(|(_, here)| names_it(here)));
    other.map(|(id, _)| *id)
}

/// Why `package` can't be in the project beside these, whatever else comes.
pub(crate) fn at_odds(package: &Package, view: &View<'_>) -> Option<String> {
    let m = package.manifest();
    let why = match conflict(package, view) {
        Some(other) => conflict_text(&m.id, other),
        None if closes_a_circle(package, view) => {
            let mut view = view.clone();
            view.insert(&m.id, here(package));
            let circles = Circles::among(&view, true);
            circle_text(circles.with(&m.id)?.iter().copied())
        }
        None => return None,
    };
    let version = m.version;
    Some(format!("`{}` {version} can't be installed: {why}", m.id))
}

/// Whether `package`, once in the project, would be in a circle.
pub(crate) fn closes_a_circle(package: &Package, view: &View<'_>) -> bool {
    let m = package.manifest();
    let mut seen = BTreeSet::new();
    let mut left: Vec<&SkillId> = (needs(package).iter())
        .filter(|need| fits(need, view))
        .map(|need| &need.id)
        .collect();
    while let Some(id) = left.pop() {
        if !seen.insert(id) {
            continue;
        }
        let back = |need: &NeededSkill| need.id == m.id && in_range(need, m.version);
        if needs_of(id, view).iter().any(back) {
            return true;
        }
        left.extend(links(id, view, true).filter(|id| **id != m.id));
    }
    false
}

/// The tokens of a skill's entry page with the project's notes, and of its largest workflow, each with
/// what is added around it. That is what an agent has to read for one use at least. One skill by
/// itself always fits.
fn length(id: &SkillId, view: &View<'_>) -> (usize, usize) {
    let (mut entry, mut workflow) = (0, 0);
    let Some(here) = view.get(id) else {
        return (entry, workflow);
    };
    let changes = match here.changes {
        Changes::These(changes) => Some(changes),
        Changes::None | Changes::Unread => None,
    };
    if let Some(package) = here.package {
        for part in &package.manifest().parts {
            let tokens = || {
                let own = changes.and_then(|changes| changes.text(package, &part.path));
                let text = own.or_else(|| package.text(&part.path));
                AROUND_A_PAGE + tokens::count(text.unwrap_or_default())
            };
            match part.kind {
                PartKind::Entry => entry += tokens(),
                PartKind::Workflow => workflow = workflow.max(tokens()),
                _ => {}
            }
        }
        let notes = changes.and_then(Overrides::notes);
        entry += notes.map_or(0, tokens::count);
    }
    (entry, workflow)
}

/// The skills that use `id`, and those that can't be read to tell.
pub(crate) struct Users<'a> {
    /// They require it and have it. One in a circle with `id` doesn't count: neither can be used
    /// until one of them goes.
    pub require: Vec<&'a SkillId>,
    /// They stop without it, but can't be used now either.
    pub in_circle: Vec<&'a SkillId>,
    pub optional: Vec<&'a SkillId>,
    pub unread: Vec<&'a SkillId>,
}

/// `circles` are those that skills require each other in: an optional need never keeps a skill from
/// being removed, so it can't be what keeps a circle together either.
pub(crate) fn users<'a>(id: &SkillId, view: &View<'a>, circles: &Circles<'_>) -> Users<'a> {
    let mut users = Users {
        require: Vec::new(),
        in_circle: Vec::new(),
        optional: Vec::new(),
        unread: Vec::new(),
    };
    for (&other, here) in view.iter().filter(|(other, _)| **other != id) {
        let Some(package) = here.package else {
            users.unread.push(other);
            continue;
        };
        let need = needs(package).iter().find(|need| need.id == *id);
        match need.filter(|need| fits(need, view)) {
            Some(need) if need.optional => users.optional.push(other),
            Some(_) if circles.with(id).is_some_and(|c| c.contains(other)) => {
                users.in_circle.push(other);
            }
            Some(_) => users.require.push(other),
            None => {}
        }
    }
    users
}

/// The skills that use `id`.
pub(crate) fn users_of<'a>(id: &SkillId, set: &'a Set) -> Users<'a> {
    let view = view(set);
    users(id, &view, &Circles::among(&view, false))
}

/// These skills and all that need them once `id` is gone, in an order in which each can be removed.
pub(crate) fn to_remove<'a>(id: &SkillId, these: &[&'a SkillId], set: &'a Set) -> Vec<&'a SkillId> {
    let mut view = view(set);
    view.remove(id);
    let circles = Circles::among(&view, false);
    in_order(these, |id| users(id, &view, &circles).require)
}
