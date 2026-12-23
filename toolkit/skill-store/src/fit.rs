//! Whether the skills of a project fit together. This is looked at when one is installed or
//! removed, and again at every use, because Git can merge two good lock files into a bad one.
//!
//! **Only a need that fits counts as a link between two skills:** the needed one is in the project,
//! in a version the other can use. A need that doesn't fit is a fault of the skill that has it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use betterstudio_protocol::OperationError;
use betterstudio_skill_package::{NeededSkill, Package, PartKind, SkillId, SkillVersion, tokens};

use crate::computer::{Computer, Offer};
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

fn in_range(need: &NeededSkill, version: SkillVersion) -> bool {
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
fn needs(package: &Package) -> &[NeededSkill] {
    &package.manifest().skills
}

fn package<'a>(id: &SkillId, set: &'a Set) -> Option<&'a Package> {
    set.get(id)?.package.as_ref().ok()
}

/// The skills that `id` needs and that fit, the optional ones only if asked.
fn links<'a>(id: &SkillId, set: &'a Set, optional: bool) -> impl Iterator<Item = &'a SkillId> {
    let needs = package(id, set).map(needs).unwrap_or_default();
    needs
        .iter()
        .filter(move |need| optional || !need.optional)
        .filter(|need| {
            set.get(&need.id)
                .is_some_and(|member| in_range(need, member.version))
        })
        .map(|need| &need.id)
}

/// The skill, every skill it requires and has here, and every one those require.
fn needed<'a>(id: &'a SkillId, set: &'a Set) -> BTreeSet<&'a SkillId> {
    let mut all = BTreeSet::from([id]);
    let mut left = vec![id];
    while let Some(id) = left.pop() {
        for need in links(id, set, false) {
            if all.insert(need) {
                left.push(need);
            }
        }
    }
    all
}

/// The skills that need each other in circles.
#[derive(Debug, Default)]
struct Circles<'a> {
    all: Vec<BTreeSet<&'a SkillId>>,
    /// Which one a skill is in.
    of: BTreeMap<&'a SkillId, usize>,
}

impl<'a> Circles<'a> {
    /// Kosaraju's way to find them, with lists in place of calls, so that a long chain can't use up
    /// the stack.
    fn among(set: &'a Set, optional: bool) -> Self {
        let mut done = Vec::new();
        let mut seen = BTreeSet::new();
        let mut back: BTreeMap<&SkillId, Vec<&SkillId>> = BTreeMap::new();
        for start in set.keys() {
            if !seen.insert(start) {
                continue;
            }
            let mut path = vec![(start, links(start, set, optional))];
            while let Some((id, needs)) = path.last_mut() {
                let id = *id;
                match needs.next() {
                    Some(need) => {
                        back.entry(need).or_default().push(id);
                        if seen.insert(need) {
                            path.push((need, links(need, set, optional)));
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

    fn with(&self, id: &SkillId) -> Option<&BTreeSet<&'a SkillId>> {
        self.of.get(id).map(|at| &self.all[*at])
    }
}

/// What to say about a circle. `inner` are those that skills require each other in.
fn way_out(circle: &BTreeSet<&SkillId>, set: &Set, inner: &Circles<'_>) -> OperationError {
    // Only what nothing else requires can go.
    let users: Vec<_> = (circle.iter())
        .map(|id| (id, users(id, set, inner).require))
        .collect();
    let first = users.iter().filter(|(_, users)| users.is_empty());
    let first = names(first.map(|(id, _)| id));
    let way_out = if first.is_empty() {
        let outside: BTreeSet<_> = users.iter().flat_map(|(_, users)| users).collect();
        let outside = outside.into_iter().filter(|id| !circle.contains(*id));
        format!(
            "Other skills need them. Remove those first, and then one of these: {}",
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
    shelf: &'a Shelf,
    circles: Circles<'a>,
    /// What to say about each of them.
    ways_out: Vec<OperationError>,
    /// What each skill finds, apart from the skills it needs.
    own: BTreeMap<&'a SkillId, Offer>,
    /// The first reason why a skill can't be used, once it was asked for.
    blocked: RefCell<BTreeMap<&'a SkillId, Option<String>>>,
}

impl<'a> Fit<'a> {
    pub fn new(set: &'a Set, shelf: &'a Shelf, computer: &Computer) -> Self {
        let circles = Circles::among(set, true);
        let inner = Circles::among(set, false);
        let ways_out = circles
            .all
            .iter()
            .map(|c| way_out(c, set, &inner))
            .collect();
        // Either side of a conflict may name it.
        let mut conflicts: BTreeMap<&SkillId, BTreeSet<&SkillId>> = BTreeMap::new();
        for id in set.keys() {
            let named = package(id, set).map(|p| &p.manifest().conflicts[..]);
            for other in named.unwrap_or_default() {
                if let Some((other, _)) = set.get_key_value(other) {
                    conflicts.entry(id).or_default().insert(other);
                    conflicts.entry(other).or_default().insert(id);
                }
            }
        }
        // What to do about a need is the same for everyone who has it.
        let mut advice = BTreeMap::new();
        let mut own = BTreeMap::new();
        for id in set.keys() {
            let Some(package) = package(id, set) else {
                continue;
            };
            let mut stops = Vec::new();
            for need in needs(package).iter().filter(|need| !need.optional) {
                stops.extend(
                    misfit(need, set, shelf, &mut advice).map(|why| OperationError {
                        message: format!("it needs {}", why.message),
                        ..why
                    }),
                );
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
            for need in needs(package).iter().filter(|need| need.optional) {
                if let Some(why) = misfit(need, set, shelf, &mut advice) {
                    (offer.gaps).push(format!("does without something optional, {}", why.message));
                }
            }
            own.insert(id, offer);
        }
        Self {
            set,
            shelf,
            circles,
            ways_out,
            own,
            blocked: RefCell::default(),
        }
    }

    /// What a skill finds here: the project's other skills and this computer.
    pub fn offer(&self, id: &SkillId) -> Offer {
        let mut all = Offer::default();
        let Some((id, _)) = self.set.get_key_value(id) else {
            return all;
        };
        let needed = needed(id, self.set);
        all.stops.extend(self.circle(&needed));
        let mut others = Offer::default();
        for &by in &needed {
            let member = &self.set[by];
            let Some(own) = self.own.get(by) else {
                if let (Err(why), true) = (&member.package, by != id) {
                    others.stops.push(OperationError {
                        message: format!("it needs `{by}`, which can't be used: {}", why.message),
                        ..why.clone()
                    });
                }
                continue;
            };
            let optional = package(by, self.set).map(needs).unwrap_or_default();
            let gaps = optional.iter().filter(|need| need.optional);
            let gaps = gaps.filter(|need| in_range_here(need, self.set));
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
                .extend(gaps.map(|gap| format!("`{by}`, which it needs, {gap}")));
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
                return Some(why.message.clone());
            }
            let needed = needed(id, self.set);
            if let Some(circle) = self.circle(&needed) {
                return Some(circle.message);
            }
            let others = needed.into_iter().filter(|by| *by != id);
            [id].into_iter().chain(others).find_map(|by| {
                let why = match &self.set[by].package {
                    Err(why) => &why.message,
                    Ok(_) => &self.own.get(by)?.stops.first()?.message,
                };
                Some(match by == id {
                    true => why.clone(),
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
        let coming = coming(id, self.set, self.shelf);
        let circles = Circles::among(&coming, true);
        let circle = needed(id, &coming).into_iter();
        if let Some(circle) = circle.flat_map(|id| circles.with(id)).next() {
            return Err(refused(
                "circle",
                format!(
                    "it can't be installed, because these skills need each other in a circle, in \
                     the newest versions that fit: {}",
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
        for by in needed(id, self.set).into_iter().filter(|by| *by != id) {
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
        for (other, member) in self.set.iter().filter(|(other, _)| *other != id) {
            let package = match &member.package {
                Ok(package) => package,
                Err(why) => {
                    return Err(OperationError {
                        message: format!(
                            "nothing can be added while `{other}` can't be read here, because the \
                             two may conflict. Remove `{other}`, or put it right: {}",
                            why.message
                        ),
                        ..why.clone()
                    });
                }
            };
            let version = self.set[id].version;
            let mut needs = needs(package).iter();
            if let Some(need) =
                needs.find(|need| need.id == *id && !need.optional && !in_range(need, version))
            {
                let mut others = self.set.clone();
                others.remove(id);
                let instead = match choose(need, &others, self.shelf) {
                    Some(package) => format!(
                        ". Install this one instead: {}",
                        command(id, package.manifest().version)
                    ),
                    None => String::new(),
                };
                return Err(refused(
                    "skill_version",
                    format!(
                        "`{other}` needs `{id}`, {}, and this is {version}{instead}",
                        range(need)
                    ),
                ));
            }
        }
        match self.too_long(id) {
            Some(problem) => Err(problem),
            None => Ok(()),
        }
    }

    /// Whether `id` makes a skill and those it needs too long to read together.
    pub fn too_long(&self, id: &SkillId) -> Option<OperationError> {
        let mut lengths = BTreeMap::new();
        for user in self.set.keys() {
            let needed = needed(user, self.set);
            if !needed.contains(id) {
                continue;
            }
            let (mut entries, mut workflow) = (0, 0);
            for by in needed {
                let (entry, longest) = *(lengths.entry(by)).or_insert_with(|| length(by, self.set));
                entries += entry;
                workflow = workflow.max(longest);
            }
            let tokens = entries + workflow;
            if tokens > INSTRUCTION_TOKENS {
                return Some(refused(
                    "too_long_together",
                    format!(
                        "`{user}` and the skills it needs have about {tokens} tokens of \
                         instructions, and one use may have {INSTRUCTION_TOKENS}: shorten their \
                         pages"
                    ),
                ));
            }
        }
        None
    }
}

/// The reasons that are between skills, and so the same on every computer.
const BETWEEN: [&str; 3] = ["skill_missing", "skill_version", "conflict"];

fn reason(err: &OperationError) -> &str {
    let reason = err.details.as_ref().and_then(|d| d["reason"].as_str());
    reason.unwrap_or_default()
}

fn in_range_here(need: &NeededSkill, set: &Set) -> bool {
    set.get(&need.id)
        .is_some_and(|member| in_range(need, member.version))
}

fn command(id: &SkillId, version: SkillVersion) -> String {
    format!("`betterstudio skills install {id} --version {version}`")
}

/// Needs with the same range get the same advice.
type Advice<'a> = BTreeMap<(&'a SkillId, SkillVersion, SkillVersion), Option<OperationError>>;

/// What is wrong with the skill that another one needs, apart from whether it can be used here, and
/// what to do. The message goes on from "needs" or "does without".
fn misfit<'a>(
    need: &'a NeededSkill,
    set: &'a Set,
    shelf: &Shelf,
    known: &mut Advice<'a>,
) -> Option<OperationError> {
    let look = || {
        let (id, range) = (&need.id, range(need));
        let here = set.get(id).map(|member| member.version);
        if here.is_some_and(|version| in_range(need, version)) {
            return None;
        }
        let fits = choose(need, set, shelf).map(|p| command(id, p.manifest().version));
        // Without one of ours that fits.
        let ask = match shelf.of(id).next() {
            Some(_) => {
                "no version in this BetterStudio fits it and the project's other skills: update \
                 BetterStudio, or use other versions of the skills that need it"
            }
            None => {
                "BetterStudio doesn't come with it: ask the person for the folder of a version \
                 that fits, and to install it from there, in a terminal"
            }
        };
        Some(match here {
            None => {
                let what_to_do = match fits {
                    Some(command) => format!("install that first: {command}"),
                    None => ask.into(),
                };
                let text = format!("the skill `{id}`, {range}, which isn't in this project");
                missing("skill_missing", format!("{text}: {what_to_do}"))
            }
            Some(version) => {
                let what_to_do = match fits {
                    Some(command) => format!(
                        "remove that with `betterstudio skills remove {id}`, then install one that \
                         fits: {command}"
                    ),
                    None => ask.into(),
                };
                let text = format!("the skill `{id}`, {range}, and this project has {version}");
                refused("skill_version", format!("{text}: {what_to_do}"))
            }
        })
    };
    let key = (&need.id, need.from, need.below);
    known.entry(key).or_insert_with(look).clone()
}

/// The version to install for a need: the newest that every skill requiring it can use, and that
/// conflicts with none and closes no circle. Without one that is through its checks, a candidate.
fn choose<'a>(need: &NeededSkill, set: &Set, shelf: &'a Shelf) -> Option<&'a Package> {
    let fits = fitting(need, set, shelf);
    let good = |package: &&&Package| {
        let m = package.manifest();
        let conflict = m.conflicts.iter().any(|id| set.contains_key(id))
            || (set
                .values()
                .filter_map(|member| member.package.as_ref().ok()))
            .any(|other| other.manifest().conflicts.contains(&m.id));
        !conflict && !closes_a_circle(package, set)
    };
    fits.iter().find(good).copied()
}

/// The released versions of a need that every skill requiring it can use, the best first.
fn fitting<'a>(need: &NeededSkill, set: &Set, shelf: &'a Shelf) -> Vec<&'a Package> {
    let packages = set
        .values()
        .filter_map(|member| member.package.as_ref().ok());
    let all: Vec<_> = (packages.flat_map(needs))
        .filter(|other| other.id == need.id && !other.optional)
        .chain([need])
        .collect();
    let mut fits: Vec<_> = (shelf.of(&need.id))
        .filter(|p| all.iter().all(|need| in_range(need, p.manifest().version)))
        .collect();
    fits.sort_by_key(|p| std::cmp::Reverse((!Shelf::is_candidate(p), p.manifest().version)));
    fits
}

/// Whether `package`, once in the project, would be in a circle.
fn closes_a_circle(package: &Package, set: &Set) -> bool {
    let m = package.manifest();
    let mut seen = BTreeSet::new();
    let mut left: Vec<&SkillId> = (needs(package).iter())
        .filter(|need| in_range_here(need, set))
        .map(|need| &need.id)
        .collect();
    while let Some(id) = left.pop() {
        if !seen.insert(id) {
            continue;
        }
        let user = set.get(id).and_then(|member| member.package.as_ref().ok());
        let back = |need: &NeededSkill| need.id == m.id && in_range(need, m.version);
        if user.is_some_and(|user| needs(user).iter().any(back)) {
            return true;
        }
        left.extend(links(id, set, true).filter(|id| **id != m.id));
    }
    false
}

/// `set` with what still has to be installed for `id`, each in the version that the advice names. It
/// shows a circle that would otherwise only be found after sending someone around it.
fn coming(id: &SkillId, set: &Set, shelf: &Shelf) -> Set {
    let mut coming = set.clone();
    let mut seen = BTreeSet::new();
    let mut left = vec![id.clone()];
    while let Some(id) = left.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(package) = package(&id, &coming).cloned() else {
            continue;
        };
        for need in needs(&package) {
            if !coming.contains_key(&need.id) {
                let next = choose(need, &coming, shelf);
                let next = next.or_else(|| fitting(need, &coming, shelf).first().copied());
                let Some(next) = next else {
                    continue;
                };
                let member = Member {
                    version: next.manifest().version,
                    package: Ok(next.clone()),
                };
                coming.insert(need.id.clone(), member);
            }
            left.push(need.id.clone());
        }
    }
    coming
}

/// The tokens of a skill's entry page and of its largest workflow, each with what is added around
/// it. That is what an agent has to read for one use at least. One skill by itself always fits.
fn length(id: &SkillId, set: &Set) -> (usize, usize) {
    let (mut entry, mut workflow) = (0, 0);
    if let Some(package) = package(id, set) {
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
fn users<'a>(id: &SkillId, set: &'a Set, circles: &Circles<'_>) -> Users<'a> {
    let mut users = Users {
        require: Vec::new(),
        in_circle: Vec::new(),
        optional: Vec::new(),
        unread: Vec::new(),
    };
    for (other, member) in set.iter().filter(|(other, _)| *other != id) {
        let Ok(package) = &member.package else {
            users.unread.push(other);
            continue;
        };
        let need = needs(package).iter().find(|need| need.id == *id);
        match need.filter(|need| in_range_here(need, set)) {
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
    users(id, set, &Circles::among(set, false))
}
