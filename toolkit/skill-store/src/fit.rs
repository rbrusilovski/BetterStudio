//! Whether the skills of a project fit together. This is looked at when one is installed or
//! removed, and again at every use, because Git can merge two good lock files into a bad one.
//!
//! **Only a need that fits counts as a link between two skills:** the needed one is in the project,
//! in a version the other can use. A need that doesn't fit is a fault of the skill that has it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use betterstudio_protocol::OperationError;
use betterstudio_skill_package::{
    NeededSkill, Package, PartKind, SkillId, SkillVersion, tokens, without_how_to_find,
};

use crate::computer::{Computer, Offer};
use crate::plan::{Plan, Planner, Step};
use crate::problem::{missing, refused};
use crate::shelf::Shelf;

/// The most tokens of instructions in one use (0019 rule 9).
pub const INSTRUCTION_TOKENS: usize = 4000;
/// The most that BetterStudio adds around a page (the format page).
const AROUND_A_PAGE: usize = 250;
/// The most problems given of the skills that a skill needs, and the most names in a message. Its
/// own problems are all given.
const MOST: usize = 10;

/// One skill of the project, as far as it can be read here.
#[derive(Debug, Clone)]
pub(crate) struct Member {
    pub version: SkillVersion,
    /// Or why it can't be used, already in words.
    pub package: Result<Package, OperationError>,
}

/// The skills of a project.
pub(crate) type Set = BTreeMap<SkillId, Member>;

/// One skill, as far as the others are concerned. Without a package if it can't be read here.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Here<'a> {
    pub version: SkillVersion,
    pub package: Option<&'a Package>,
}

/// The skills of a project, or of what it could become.
pub(crate) type View<'a> = BTreeMap<&'a SkillId, Here<'a>>;

pub(crate) fn view(set: &Set) -> View<'_> {
    let here = |member: &'_ Member| Here {
        version: member.version,
        package: None,
    };
    let mut view: View<'_> = set.iter().map(|(id, member)| (id, here(member))).collect();
    for (id, member) in set {
        if let (Some(here), Ok(package)) = (view.get_mut(id), &member.package) {
            here.package = Some(package);
        }
    }
    view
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
    let users: Vec<_> = (circle.iter())
        .map(|id| (id, users(id, view, inner).require))
        .collect();
    let first = users.iter().filter(|(_, users)| users.is_empty());
    let first = names(first.map(|(id, _)| id));
    let way_out = if first.is_empty() {
        let outside: BTreeSet<_> = users.iter().flat_map(|(_, users)| users).collect();
        let outside = outside.into_iter().filter(|id| !circle.contains(*id));
        format!(
            "Others need them, so remove these first: {}. Then remove one of the circle",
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
    view: View<'a>,
    shelf: &'a Shelf,
    circles: Circles<'a>,
    /// What to say about each of them.
    ways_out: Vec<OperationError>,
    /// What each skill finds, apart from the skills it needs.
    own: BTreeMap<&'a SkillId, Offer>,
    /// The skills that are said how to get what they require.
    planned: BTreeSet<&'a SkillId>,
    /// The first reason why a skill can't be used, once it was asked for.
    blocked: RefCell<BTreeMap<&'a SkillId, Option<String>>>,
}

impl<'a> Fit<'a> {
    /// `new` is the skill of `set` that isn't in the project yet, if there is one.
    pub fn new(set: &'a Set, shelf: &'a Shelf, computer: &Computer, new: Option<&SkillId>) -> Self {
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
        let mut planner = Planner::new(&view, shelf);
        let mut own = BTreeMap::new();
        let mut planned = BTreeSet::new();
        for (&id, here) in &view {
            let Some(package) = here.package else {
                continue;
            };
            let unmet = needs(package).iter().filter(|need| !fits(need, &view));
            let (likes, requires): (Vec<_>, Vec<_>) = unmet.partition(|need| need.optional);
            let mut stops: Vec<_> = requires.iter().map(|need| misfit(need, &view)).collect();
            // One plan for all of them, because what fits one need may not fit the next.
            let ours: Vec<_> = (requires.iter().copied())
                .filter(|need| shelf.of(&need.id).next().is_some())
                .collect();
            let plan = match ours.is_empty() {
                true => None,
                false => planner.plan(id, new == Some(id), &ours),
            };
            let mut plan =
                plan.map(|plan| (planned.insert(id), what_to_do(&plan, new == Some(id))));
            for (stop, need) in stops.iter_mut().zip(&requires) {
                let advice = match shelf.of(&need.id).next() {
                    None => format!(": {ASK}"),
                    Some(_) if planned.contains(id) => {
                        plan.take().map(|(_, text)| text).unwrap_or_default()
                    }
                    Some(_) => format!(": {NONE_FITS}"),
                };
                stop.message = format!("it needs {}{advice}", stop.message);
            }
            for other in conflicts.get(id).into_iter().flatten() {
                stops.push(refused(
                    "conflict",
                    format!(
                        "`{id}` and `{other}` conflict, so they can't be in the same project: \
                         remove one of them"
                    ),
                ));
            }
            let mut offer = computer.offer(package);
            stops.append(&mut offer.stops);
            offer.stops = stops;
            for need in likes {
                let advice = match shelf.of(&need.id).next() {
                    None => format!(": {ASK}"),
                    // It comes after the skill itself, which does without.
                    Some(_) => match planner.plan(id, false, &[need]) {
                        Some(plan) => what_to_do(&plan, false),
                        None => format!(": {NONE_FITS}"),
                    },
                };
                (offer.gaps).push(format!(
                    "does without something optional, {}{advice}",
                    misfit(need, &view).message
                ));
            }
            own.insert(id, offer);
        }
        Self {
            set,
            view,
            shelf,
            circles,
            ways_out,
            own,
            planned,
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
        let Some((id, here)) = self.view.get_key_value(id) else {
            return Ok(());
        };
        // A plan was tried out to its end, and led around every circle.
        if !self.planned.contains(id)
            && let Some(circle) = circle_ahead(id, &self.view, self.shelf)
        {
            return Err(refused(
                "circle",
                format!(
                    "these skills need each other in a circle, in the newest versions that fit: {}",
                    names(circle)
                ),
            ));
        }
        // What this computer lacks is no reason: the lock file is for all of the project's.
        let of = |by: &SkillId| {
            let stops = self.own.get(by).map(|own| &own.stops[..]);
            let stops = stops.unwrap_or_default().iter();
            stops.filter(|stop| BETWEEN.contains(&reason(stop)))
        };
        let mut problems: Vec<OperationError> = of(id).cloned().collect();
        for by in needed(id, &self.view).into_iter().filter(|by| by != id) {
            problems.extend(of(by).map(|stop| OperationError {
                message: format!("`{by}`, which it needs: {}", stop.message),
                ..stop.clone()
            }));
        }
        let more = problems.len().saturating_sub(MOST);
        problems.truncate(MOST);
        if let Some(problem) = problems.into_iter().reduce(|first, next| OperationError {
            message: format!("{}\n{}", first.message, next.message),
            ..first
        }) {
            let more = match more {
                0 => String::new(),
                _ => format!("\nand {more} more"),
            };
            return Err(OperationError {
                message: problem.message + &more,
                ..problem
            });
        }
        for (other, member) in self.set.iter().filter(|(other, _)| other != id) {
            if let Err(why) = &member.package {
                return Err(OperationError {
                    message: format!(
                        "nothing can be added while `{other}` can't be read here, because the two \
                         may conflict. Remove `{other}`, or put it right: {}",
                        brief(other, &why.message)
                    ),
                    ..why.clone()
                });
            }
        }
        if let Some((other, need)) = unfit(id, &self.view).next() {
            let mut others = self.view.clone();
            others.remove(id);
            let plan = Planner::new(&others, self.shelf).plan(other, false, &[need]);
            let instead = match plan.as_deref() {
                Some([Step::Install(id, version)]) => {
                    format!(". Install this one instead: {}", command(id, *version))
                }
                Some(plan) => what_to_do(plan, false),
                None => String::new(),
            };
            return Err(refused(
                "skill_version",
                format!("{}{instead}", unfit_for(other, need, here.version)),
            ));
        }
        match self.too_long(id) {
            Some(problem) => Err(problem),
            None => Ok(()),
        }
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
        Some(refused(
            "too_long_together",
            format!(
                "`{user}` and the skills it needs have about {tokens} tokens of instructions, and \
                 one use may have {INSTRUCTION_TOKENS}: shorten their pages"
            ),
        ))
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

fn command(id: &SkillId, version: SkillVersion) -> String {
    format!("`betterstudio skills install {id} --version {version}`")
}

const NONE_FITS: &str = "no version in this BetterStudio fits it and the project's other skills: \
                         update BetterStudio, or use other versions of the skills that need it";
const ASK: &str = "BetterStudio doesn't come with it: ask the person for the folder of a version \
                   that fits, and to install it from there, in a terminal";

/// A need of a skill that the project doesn't meet. The message goes on from "needs".
fn misfit(need: &NeededSkill, view: &View<'_>) -> OperationError {
    let text = format!("the skill `{}`, {}", need.id, range(need));
    match view.get(&need.id) {
        None => missing(
            "skill_missing",
            format!("{text}, which isn't in this project"),
        ),
        Some(here) => refused(
            "skill_version",
            format!("{text}, and this project has {}", here.version),
        ),
    }
}

/// Goes on from what is wrong. `again` is whether the skill it is about is still to be installed.
fn what_to_do(plan: &Plan<'_>, again: bool) -> String {
    let steps = plan.iter().map(|step| match step {
        Step::Remove(id) => format!("`betterstudio skills remove {id}`"),
        Step::Install(id, version) => command(id, *version),
        Step::Folder(id, version) => {
            format!("a person installs `{id}` {version} from its folder again, in a terminal")
        }
    });
    let steps: Vec<_> = steps.collect();
    match &steps[..] {
        [step] if again => format!(": install that first: {step}"),
        [step] => format!(": install that: {step}"),
        _ if again => format!(". Do this first, in this order: {}", steps.join(", ")),
        _ => format!(". Do this, in this order: {}", steps.join(", ")),
    }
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
                    !conflicts(package, &coming) && !closes_a_circle(package, &coming)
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

pub(crate) fn here(package: &Package) -> Here<'_> {
    Here {
        version: package.manifest().version,
        package: Some(package),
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

/// Whether `package` and a skill here conflict. Either may name the other.
pub(crate) fn conflicts(package: &Package, view: &View<'_>) -> bool {
    let m = package.manifest();
    let named = m.conflicts.iter().any(|id| view.contains_key(id));
    named
        || (view.values().filter_map(|here| here.package))
            .any(|other| other.manifest().conflicts.contains(&m.id))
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

/// The tokens of a skill's entry page and of its largest workflow, each with what is added around
/// it. That is what an agent has to read for one use at least. One skill by itself always fits.
fn length(id: &SkillId, view: &View<'_>) -> (usize, usize) {
    let (mut entry, mut workflow) = (0, 0);
    if let Some(package) = view.get(id).and_then(|here| here.package) {
        for part in &package.manifest().parts {
            let tokens = || {
                let text = package.text(&part.path).unwrap_or_default();
                AROUND_A_PAGE + tokens::count(text)
            };
            match part.kind {
                PartKind::Entry => entry += tokens(),
                PartKind::Workflow => workflow = workflow.max(tokens()),
                _ => {}
            }
        }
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
