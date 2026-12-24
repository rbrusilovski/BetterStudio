//! How to get the skills that a skill needs into a project. **A plan only adds skills that BetterStudio
//! comes with.** Where a skill is there in the wrong version, a [`Planner::way`] also updates some, all
//! of them in one step. Neither ever removes one, because a step after that may be refused, and then
//! something is lost that not everyone can bring back. Each step goes through the check of the command
//! itself before it is given. Without a plan, the reason is what that check says.

use std::collections::{BTreeMap, BTreeSet};

use betterstudio_protocol::OperationDescriptor;
use betterstudio_skill_package::{NeededSkill, Package, SkillId, SkillVersion};

use crate::fit::{self, Changes, Here, NONE_FITS, OwnChanges, Refusal, View, fits, needs_of};
use crate::shelf::Shelf;

/// What to install, in order.
pub(crate) type Plan<'a> = Vec<&'a Package>;

/// About how many needs all plans for one project may look at. A real project takes a tiny part of
/// this. One that would take more isn't kept waiting: it gets no plan.
const MOST_WORK: usize = 2_000_000;
const TOO_MUCH_WORK: &str = "there are too many skills and versions to look for a way";

pub(crate) struct Planner<'a> {
    project: View<'a>,
    /// The project's own changes to skills that aren't in it.
    waiting: &'a OwnChanges,
    shelf: &'a Shelf,
    operations: &'a [OperationDescriptor],
    /// The skill of `project` that is only about to be installed.
    new: Option<&'a SkillId>,
    /// Why nothing at all can be added.
    closed: Option<String>,
    /// What the packages were refused for by themselves.
    checked: BTreeMap<(&'a SkillId, SkillVersion), Option<String>>,
    /// How many needs there are to look at.
    size: usize,
    left: usize,
}

/// The skill that a plan is for.
#[derive(Clone, Copy)]
struct Goal<'a> {
    id: &'a SkillId,
    /// Whether it isn't in the project yet: it is installed after the plan.
    new: bool,
}

/// One command of a way.
pub(crate) enum Step<'a> {
    Install(&'a Package),
    /// All in one step.
    Update(Vec<&'a Package>),
}

/// The most skills that a way changes. More would be no advice.
const MOST_CHANGED: usize = 10;

/// What a way is for.
#[derive(Default)]
pub(crate) struct Aim<'a> {
    /// These versions, all in one update.
    pub update: Vec<&'a Package>,
    /// Or this skill of the project.
    pub skill: Option<&'a SkillId>,
    /// What it needs and the project doesn't meet.
    pub needs: Vec<&'a NeededSkill>,
    /// Whether that skill comes last, in a command of its own.
    pub last: bool,
    /// What the project has of it until then, if it is there already.
    pub before: Option<Here<'a>>,
}

/// What the project could become.
struct Draft<'a> {
    view: View<'a>,
    put: BTreeMap<&'a SkillId, &'a Package>,
}

impl<'a> Planner<'a> {
    /// `project` holds the skills that plans are for, also `new`, which isn't installed yet. `closed`
    /// is why nothing can be added to it, if that is so.
    pub fn new(
        project: &View<'a>,
        waiting: &'a OwnChanges,
        shelf: &'a Shelf,
        operations: &'a [OperationDescriptor],
        new: Option<&SkillId>,
        closed: Option<String>,
    ) -> Self {
        let needs = project.keys().map(|id| 1 + needs_of(id, project).len());
        Self {
            size: needs.sum(),
            project: project.clone(),
            waiting,
            shelf,
            operations,
            new: new
                .and_then(|id| project.get_key_value(id))
                .map(|(id, _)| *id),
            closed,
            checked: BTreeMap::new(),
            left: MOST_WORK,
        }
    }

    /// What is there when the first command runs.
    fn now(&self) -> View<'a> {
        let mut now = self.project.clone();
        self.new.map(|id| now.remove(id));
        now
    }

    /// What the project has of a skill.
    pub fn has(&self, id: &SkillId) -> Option<Here<'a>> {
        self.project.get(id).copied()
    }

    /// How to meet these needs of `id`, none of which is in the project in any version. The newest
    /// versions that work are taken. If there is no way, why the first one that was tried isn't.
    pub fn plan(
        &mut self,
        id: &'a SkillId,
        new: bool,
        needs: &[&'a NeededSkill],
    ) -> Result<Plan<'a>, String> {
        if let Some(why) = &self.closed {
            return Err(why.clone());
        }
        self.look()?;
        let mut draft = Draft {
            view: self.project.clone(),
            put: BTreeMap::new(),
        };
        let left = needs.iter().rev().map(|need| (id, *need)).collect();
        // One plan may take half of the work that is left, so the next ones still get some.
        let rest = self.left / 2;
        self.left -= rest;
        let plan = self.meet(Goal { id, new }, left, &mut draft);
        self.left += rest;
        plan
    }

    /// Whether there is work left for another look at everything.
    fn look(&mut self) -> Result<(), String> {
        let enough = self.left >= self.size;
        self.left = self.left.saturating_sub(self.size);
        enough.then_some(()).ok_or_else(|| TOO_MUCH_WORK.into())
    }

    /// Meets the needs in `left`, the last one first, and those of every skill this brings. Each is
    /// with the skill that has it.
    fn meet(
        &mut self,
        goal: Goal<'a>,
        mut left: Vec<(&'a SkillId, &'a NeededSkill)>,
        draft: &mut Draft<'a>,
    ) -> Result<Plan<'a>, String> {
        let (by, need) = loop {
            match left.pop() {
                None => return self.steps(goal, draft),
                Some((by, need)) if !fits(need, &draft.view) => break (by, need),
                Some(_) => {}
            }
        };
        let what = fit::what(by, need);
        if let Some(here) = draft.view.get(&need.id) {
            return Err(format!("{what}, and not {}", here.version));
        }
        self.look()?;
        let mut required = vec![need];
        let mut others = Vec::new();
        for &id in draft.view.keys().filter(|id| **id != by) {
            let mut needs = needs_of(id, &draft.view).iter();
            if let Some(other) = needs.find(|other| other.id == need.id && !other.optional) {
                required.push(other);
                others.push(id);
            }
        }
        let mut first = None;
        for package in fit::fitting(&need.id, &required, self.shelf) {
            self.look()?;
            let id = &package.manifest().id;
            let odds = fit::at_odds(package, &draft.view).or_else(|| self.misfit(package));
            let tried = match odds {
                Some(why) => Err(why),
                None => {
                    draft.view.insert(id, self.here(package));
                    draft.put.insert(id, package);
                    let mut left = left.clone();
                    let more = fit::needs(package).iter().rev();
                    let more = more.filter(|need| !need.optional);
                    left.extend(more.map(|need| (id, need)));
                    let tried = self.meet(goal, left, draft);
                    draft.put.remove(id);
                    draft.view.remove(id);
                    tried
                }
            };
            match tried {
                Ok(plan) => return Ok(plan),
                Err(why) => first = first.or(Some(why)),
            }
        }
        Err(first.unwrap_or_else(|| {
            if self.shelf.of(&need.id).next().is_none() {
                format!("{what}: {}", fit::ASK)
            } else if fit::fitting(&need.id, &[need], self.shelf).is_empty() {
                format!("{what}. {NONE_FITS}")
            } else {
                let others = fit::names(others);
                format!(
                    "{what}, and no version is right for that and for what these need: {others}"
                )
            }
        }))
    }

    /// The draft's new skills in an order in which the command would install each.
    fn steps(&mut self, goal: Goal<'a>, draft: &Draft<'a>) -> Result<Plan<'a>, String> {
        let mut now = self.now();
        let ids: Vec<_> = draft.put.keys().copied().collect();
        let needs = |id: &SkillId| {
            let needs = fit::links(id, &draft.view, false);
            needs.filter(|id| draft.put.contains_key(id)).collect()
        };
        let mut plan = Vec::new();
        for id in in_order(&ids, needs) {
            let package = draft.put[id];
            let which = format!("`{id}` {}", package.manifest().version);
            let refused = |why| format!("{which} can't be installed: {why}");
            if let Some(why) = self.check(package) {
                return Err(refused(why));
            }
            now.insert(id, self.here(package));
            self.join(id, &now, false).map_err(refused)?;
            plan.push(package);
        }
        if goal.new {
            now.insert(goal.id, draft.view[goal.id]);
            // What it still lacks no plan can bring, and is said in any case.
            self.join(goal.id, &now, true)?;
        }
        Ok(plan)
    }

    /// Whether the command would install `id`, which is in `now` already, beside the others.
    fn join(&mut self, id: &'a SkillId, now: &View<'a>, but_needs: bool) -> Result<(), String> {
        self.look()?;
        self.look()?;
        match fit::refusal(id, now, self.shelf, but_needs) {
            Some(refusal) => Err(refusal.text(id, now)),
            None => Ok(()),
        }
    }

    /// How to get to versions that go together, where a skill of the project has to change. Of each
    /// skill that is in the way, the newest version is taken that goes with those already chosen.
    /// Nothing else is tried, so it may find no way although there is one.
    pub fn way(&mut self, aim: &Aim<'a>) -> Result<Vec<Step<'a>>, String> {
        if let Some(why) = &self.closed {
            return Err(why.clone());
        }
        let mut draft = Draft {
            view: self.project.clone(),
            put: BTreeMap::new(),
        };
        for package in &aim.update {
            self.put(package, &mut draft);
        }
        loop {
            self.look()?;
            let unmet = aim.needs.iter().find(|need| !fits(need, &draft.view));
            let settled: Vec<_> = draft.put.keys().copied().chain(aim.skill).collect();
            let refusal = match (aim.skill, unmet) {
                (Some(id), Some(need)) => Some((id, Refusal::Need(id, need))),
                _ => settled.iter().find_map(|id| {
                    let refusal = fit::refusal(id, &draft.view, self.shelf, false)?;
                    Some((*id, refusal))
                }),
            };
            let Some((of, refusal)) = refusal else {
                return self.in_steps(aim, &draft);
            };
            let why = refusal.text(of, &draft.view);
            let id = match refusal {
                Refusal::Need(_, need) => &need.id,
                Refusal::Unfit(other, _) => other,
                _ => return Err(why),
            };
            if settled.contains(&id) || draft.put.len() == MOST_CHANGED {
                return Err(why);
            }
            let package = self.other_version(id, &settled, aim, &draft, why)?;
            self.put(package, &mut draft);
        }
    }

    /// The package as it would be in the project, with the project's own changes to that skill.
    fn here(&self, package: &'a Package) -> Here<'a> {
        let id = &package.manifest().id;
        let changes = match self.project.get(id) {
            Some(now) => now.changes,
            None => self.waiting.get(id).map_or(Changes::None, Changes::of),
        };
        Here {
            changes,
            ..fit::here(package)
        }
    }

    /// Why the project's own changes keep this version out, if they do.
    fn misfit(&self, package: &'a Package) -> Option<String> {
        let m = package.manifest();
        let fits = self.here(package).changes.fit(package);
        (!fits).then(|| {
            format!(
                "the project's own changes don't fit `{}` {}",
                m.id, m.version
            )
        })
    }

    fn put(&self, package: &'a Package, draft: &mut Draft<'a>) {
        let id = &package.manifest().id;
        draft.view.insert(id, self.here(package));
        draft.put.insert(id, package);
    }

    /// The version of `id` to have beside the `settled` skills, or why there is none. `why` is what
    /// to say if BetterStudio has none in the range.
    fn other_version(
        &mut self,
        id: &'a SkillId,
        settled: &[&'a SkillId],
        aim: &Aim<'a>,
        draft: &Draft<'a>,
        why: String,
    ) -> Result<&'a Package, String> {
        let now = self.project.get(id).copied();
        if now.is_some_and(|now| now.own) {
            return Err(why);
        }
        let required = |of: &mut dyn Iterator<Item = &&'a SkillId>| -> Vec<&'a NeededSkill> {
            let needs = of.flat_map(|of| needs_of(of, &draft.view));
            let needs = needs.filter(|need| need.id == *id && !need.optional);
            let wanted = aim.needs.iter().filter(|need| need.id == *id);
            needs.chain(wanted.copied()).collect()
        };
        let must = fit::fitting(id, &required(&mut settled.iter()), self.shelf);
        // Better one that the others can use too, so that fewer have to change.
        let mut others = draft.view.keys().filter(|other| **other != id);
        let all = fit::fitting(id, &required(&mut others), self.shelf);
        let mut first = None;
        for package in all.into_iter().chain(must) {
            self.look()?;
            let version = package.manifest().version;
            if now.is_some_and(|now| now.version == version) {
                continue;
            }
            let lacks = fit::needs(package).iter().find(|need| {
                !need.optional && settled.contains(&&need.id) && !fits(need, &draft.view)
            });
            let problem = if let Some(need) = lacks {
                Some(fit::what(id, need))
            } else {
                fit::at_odds(package, &draft.view).or_else(|| self.check(package))
            };
            match problem {
                None => return Ok(package),
                Some(problem) => first = first.or(Some(problem)),
            }
        }
        Err(first.unwrap_or(why))
    }

    /// The draft's changes in an order in which each command would go through.
    fn in_steps(&mut self, aim: &Aim<'a>, draft: &Draft<'a>) -> Result<Vec<Step<'a>>, String> {
        let mut now = self.now();
        if let (Some(id), Some(here)) = (aim.skill, aim.before) {
            now.insert(id, here);
        }
        let packages = draft.put.values().copied();
        let (update, install): (Vec<_>, Vec<_>) =
            packages.partition(|package| now.contains_key(&package.manifest().id));
        let mut left: Vec<_> = install.into_iter().map(Step::Install).collect();
        if !update.is_empty() {
            left.push(Step::Update(update));
        }
        let mut steps = Vec::new();
        while !left.is_empty() {
            let mut first = None;
            let mut done = None;
            for (at, step) in left.iter().enumerate() {
                let packages = match step {
                    Step::Install(package) => std::slice::from_ref(package),
                    Step::Update(packages) => packages,
                };
                let ids: Vec<_> = packages.iter().map(|p| &p.manifest().id).collect();
                let mut next = now.clone();
                next.extend(ids.iter().map(|id| (*id, draft.view[id])));
                let tried = ids.iter().try_for_each(|id| self.join(id, &next, false));
                match tried {
                    Ok(()) => {
                        done = Some((at, next));
                        break;
                    }
                    Err(why) => first = first.or(Some(why)),
                }
            }
            let Some((at, next)) = done else {
                return Err(first.unwrap_or_default());
            };
            steps.push(left.remove(at));
            now = next;
        }
        if let (Some(id), true) = (aim.skill, aim.last) {
            now.insert(id, draft.view[id]);
            self.join(id, &now, false)?;
        }
        Ok(steps)
    }

    /// What the command would refuse this package for, whatever other skills the project has.
    fn check(&mut self, package: &'a Package) -> Option<String> {
        if let Some(why) = self.misfit(package) {
            return Some(why);
        }
        let m = package.manifest();
        let check = || {
            package
                .check(self.operations)
                .err()
                .map(|err| err.to_string())
        };
        let known = self.checked.entry((&m.id, m.version));
        known.or_insert_with(check).clone()
    }
}

/// These and all that `before` gives for them, each after what `before` gives for it. In a circle,
/// one of them comes too early.
pub(crate) fn in_order<'a>(
    ids: &[&'a SkillId],
    before: impl Fn(&SkillId) -> Vec<&'a SkillId>,
) -> Vec<&'a SkillId> {
    let mut done = Vec::new();
    let mut seen = BTreeSet::new();
    for &id in ids {
        if !seen.insert(id) {
            continue;
        }
        let mut path = vec![(id, before(id).into_iter())];
        while let Some((id, more)) = path.last_mut() {
            match more.next() {
                Some(next) if seen.insert(next) => path.push((next, before(next).into_iter())),
                Some(_) => {}
                None => {
                    done.push(*id);
                    path.pop();
                }
            }
        }
    }
    done
}

#[cfg(test)]
mod tests;
