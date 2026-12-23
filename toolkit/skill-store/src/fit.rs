//! Whether the skills of a project fit together. This is looked at when one is installed or
//! removed, and again at every use, because Git can merge two good lock files into a bad one.

use std::collections::{BTreeMap, BTreeSet};

use betterstudio_protocol::OperationError;
use betterstudio_skill_package::{NeededSkill, Package, PartKind, SkillId, SkillVersion, tokens};

use crate::computer::{Computer, Offer};
use crate::problem::{missing, refused};

/// The most tokens of instructions in one use (0019 rule 9).
pub const INSTRUCTION_TOKENS: usize = 4000;
/// The most that BetterStudio adds around a page (the format page).
const AROUND_A_PAGE: usize = 250;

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

/// The skill, every skill it requires, and every one those require.
pub(crate) fn needed<'a>(id: &'a SkillId, set: &'a Set) -> BTreeSet<&'a SkillId> {
    let mut all = BTreeSet::from([id]);
    let mut left = vec![id];
    while let Some(id) = left.pop() {
        let Some(Ok(package)) = set.get(id).map(|member| &member.package) else {
            continue;
        };
        for need in package.manifest().skills.iter().filter(|n| !n.optional) {
            if all.insert(&need.id) {
                left.push(&need.id);
            }
        }
    }
    all
}

/// The skills that need each other in a circle, among those `id` needs, optional ones included. Up
/// to ten of them.
pub(crate) fn circle<'a>(id: &'a SkillId, set: &'a Set) -> Vec<&'a SkillId> {
    let needs = |id: &SkillId| -> Vec<&'a SkillId> {
        let package = set.get(id).and_then(|member| member.package.as_ref().ok());
        let skills = package
            .map(|p| &p.manifest().skills[..])
            .unwrap_or_default();
        skills.iter().map(|need| &need.id).collect()
    };
    let mut edges: BTreeMap<&SkillId, Vec<&SkillId>> = BTreeMap::new();
    let mut left = vec![id];
    while let Some(id) = left.pop() {
        if !edges.contains_key(id) {
            let needs = needs(id);
            left.extend(&needs);
            edges.insert(id, needs);
        }
    }
    // What needs nothing in a circle, or isn't needed by anything in one, isn't part of one. What
    // is left when nothing more goes is circles and what lies between two of them.
    loop {
        let before = edges.len();
        let ids: BTreeSet<_> = edges.keys().copied().collect();
        edges.retain(|_, needs| {
            needs.retain(|id| ids.contains(id));
            !needs.is_empty()
        });
        let needed: BTreeSet<_> = edges.values().flatten().copied().collect();
        edges.retain(|id, _| needed.contains(id));
        if edges.len() == before {
            return edges.into_keys().take(10).collect();
        }
    }
}

/// `` `a`, `b` ``
pub(crate) fn names(ids: impl IntoIterator<Item = impl std::fmt::Display>) -> String {
    let ids: Vec<_> = ids.into_iter().map(|id| format!("`{id}`")).collect();
    ids.join(", ")
}

/// Why `id` can't be used with the other skills of the project. Nothing about this computer.
pub(crate) fn apart(id: &SkillId, set: &Set) -> Vec<OperationError> {
    let mut stops = Vec::new();
    let round = circle(id, set);
    if !round.is_empty() {
        stops.push(refused(
            "circle",
            format!(
                "these skills need each other in a circle, so none of them can be used: {}. Remove \
                 one, or use a version that doesn't need the others",
                names(round)
            ),
        ));
    }
    for by in needed(id, set) {
        // Whose fault it is, when it isn't the skill's own.
        let whose = |text: String| match by == id {
            true => text,
            false => format!("`{by}`, which it needs: {text}"),
        };
        let member = match set.get(by) {
            Some(member) => member,
            // Said below, by the one that needs it.
            None => continue,
        };
        let package = match &member.package {
            Ok(package) => package,
            Err(why) if by != id => {
                stops.push(OperationError {
                    message: format!("it needs `{by}`, which can't be used: {}", why.message),
                    ..why.clone()
                });
                continue;
            }
            Err(_) => continue,
        };
        for need in package.manifest().skills.iter().filter(|n| !n.optional) {
            if let Some(problem) = misfit(need, set) {
                stops.push(OperationError {
                    message: whose(format!("it needs {}", problem.message)),
                    ..problem
                });
            }
        }
        for (other, member) in set {
            let names_it = |package: &Package, id| package.manifest().conflicts.contains(id);
            let other_says = member.package.as_ref().is_ok_and(|p| names_it(p, by));
            if other != by && (names_it(package, other) || other_says) {
                let text = format!(
                    "`{by}` and `{other}` conflict, so they can't be in the same project: remove \
                     one of them"
                );
                stops.push(refused("conflict", whose(text)));
            }
        }
    }
    stops
}

/// What is wrong with the skill that another one needs, apart from whether it can be used here. The
/// message goes on from "needs" or "does without".
fn misfit(need: &NeededSkill, set: &Set) -> Option<OperationError> {
    let (id, range) = (&need.id, range(need));
    match set.get(id) {
        None => Some(missing(
            "skill_missing",
            format!(
                "it needs the skill `{id}`, {range}, which isn't in this project: install that first"
            ),
        )),
        Some(member) if !in_range(need, member.version) => Some(refused(
            "skill_version",
            format!(
                "the skill `{id}`, {range}, and this project has {}",
                member.version
            ),
        )),
        Some(_) => None,
    }
}

/// What a skill finds here: the project's other skills and this computer.
pub(crate) fn offer(id: &SkillId, set: &Set, computer: &Computer) -> Offer {
    let mut all = Offer {
        stops: apart(id, set),
        ..Offer::default()
    };
    for by in needed(id, set) {
        let Some(Ok(package)) = set.get(by).map(|member| &member.package) else {
            continue;
        };
        let own = computer.offer(package);
        if by == id {
            all.tools = own.tools;
            all.stops.extend(own.stops);
            all.gaps.extend(own.gaps);
        } else {
            all.stops
                .extend(own.stops.into_iter().map(|stop| OperationError {
                    message: format!("`{by}`, which it needs: {}", stop.message),
                    ..stop
                }));
            let gaps = own.gaps.into_iter();
            all.gaps
                .extend(gaps.map(|gap| format!("`{by}`, which it needs, {gap}")));
        }
        for need in package.manifest().skills.iter().filter(|n| n.optional) {
            // An optional skill that itself can't be used is one to do without.
            let why = misfit(need, set)
                .map(|problem| problem.message)
                .or_else(|| {
                    let stops = stops(&need.id, set, computer);
                    let first = stops.into_iter().next()?;
                    Some(format!(
                        "the skill `{}`, which can't be used: {}",
                        need.id, first.message
                    ))
                });
            if let Some(why) = why {
                all.gaps
                    .push(format!("does without something optional, {why}"));
            }
        }
    }
    // A conflict may be named by either side, and one side can't be read.
    let unread: Vec<_> = (set.iter())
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

/// Why a skill can't be used here at all.
fn stops(id: &SkillId, set: &Set, computer: &Computer) -> Vec<OperationError> {
    let mut stops = Vec::new();
    if let Some(Err(why)) = set.get(id).map(|member| &member.package) {
        stops.push(why.clone());
    }
    stops.extend(apart(id, set));
    for by in needed(id, set) {
        if let Some(Ok(package)) = set.get(by).map(|member| &member.package) {
            stops.extend(computer.offer(package).stops);
        }
    }
    stops
}

/// Why `id`, which is new to `set`, can't be installed beside the others. `coming` is the set with
/// the newest released version of each skill that is still missing: it shows a circle that would
/// otherwise only be found after sending someone around it.
pub(crate) fn newcomer(id: &SkillId, set: &Set, coming: &Set) -> Result<(), OperationError> {
    let round = circle(id, coming);
    if !round.is_empty() {
        return Err(refused(
            "circle",
            format!(
                "it can't be installed, because these skills need each other in a circle: {}",
                names(round)
            ),
        ));
    }
    let problems = apart(id, set).into_iter();
    if let Some(problem) = problems.reduce(|first, next| OperationError {
        message: format!("{}\n{}", first.message, next.message),
        ..first
    }) {
        return Err(problem);
    }
    for (other, member) in set.iter().filter(|(other, _)| *other != id) {
        let package = match &member.package {
            Ok(package) => package,
            Err(why) => {
                return Err(OperationError {
                    message: format!(
                        "nothing can be added while `{other}` can't be read here, because the two \
                         may conflict. Remove `{other}`, or put it right: {}",
                        why.message
                    ),
                    ..why.clone()
                });
            }
        };
        let needs = package.manifest().skills.iter();
        for need in needs.filter(|need| need.id == *id && !need.optional) {
            if !in_range(need, set[id].version) {
                return Err(refused(
                    "skill_version",
                    format!(
                        "`{other}` needs `{id}`, {}, and this is {}",
                        range(need),
                        set[id].version
                    ),
                ));
            }
        }
    }
    for (user, _) in set
        .iter()
        .filter(|(user, _)| needed(user, set).contains(id))
    {
        let tokens = instruction_tokens(user, set);
        if tokens > INSTRUCTION_TOKENS {
            return Err(refused(
                "too_long_together",
                format!(
                    "`{user}` and the skills it needs have about {tokens} tokens of instructions, \
                     and one use may have {INSTRUCTION_TOKENS}: shorten their pages"
                ),
            ));
        }
    }
    Ok(())
}

/// What an agent has to read for one use at least: each entry page and the largest workflow, with
/// what is added around each. One skill by itself always fits.
fn instruction_tokens(id: &SkillId, set: &Set) -> usize {
    let mut entries = 0;
    let mut workflow = 0;
    for id in needed(id, set) {
        let Some(Ok(package)) = set.get(id).map(|member| &member.package) else {
            continue;
        };
        for part in &package.manifest().parts {
            let tokens =
                AROUND_A_PAGE + tokens::count(package.text(&part.path).unwrap_or_default());
            match part.kind {
                PartKind::Entry => entries += tokens,
                PartKind::Workflow => workflow = workflow.max(tokens),
                _ => {}
            }
        }
    }
    entries + workflow
}

/// The skills that require `id` or would like it, and those that can't be read to tell.
pub(crate) struct Users<'a> {
    pub require: Vec<&'a SkillId>,
    pub optional: Vec<&'a SkillId>,
    pub unread: Vec<&'a SkillId>,
}

pub(crate) fn users<'a>(id: &SkillId, set: &'a Set) -> Users<'a> {
    let mut users = Users {
        require: Vec::new(),
        optional: Vec::new(),
        unread: Vec::new(),
    };
    for (other, member) in set.iter().filter(|(other, _)| *other != id) {
        let Ok(package) = &member.package else {
            users.unread.push(other);
            continue;
        };
        match package.manifest().skills.iter().find(|n| n.id == *id) {
            Some(need) if need.optional => users.optional.push(other),
            Some(_) => users.require.push(other),
            None => {}
        }
    }
    users
}
