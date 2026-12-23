//! How to get the skills that a skill needs into a project. **A plan only adds skills that BetterStudio
//! comes with.** It never removes or replaces one, because a step after that may be refused, and then
//! something is lost that not everyone can bring back. Each step goes through the check of the command
//! itself before the plan is given. Without a plan, the reason is what that check says.

use std::collections::{BTreeMap, BTreeSet};

use betterstudio_protocol::OperationDescriptor;
use betterstudio_skill_package::{NeededSkill, Package, SkillId, SkillVersion};

use crate::fit::{self, NONE_FITS, View, fits, needs_of};
use crate::shelf::Shelf;

/// What to install, in order.
pub(crate) type Plan<'a> = Vec<&'a Package>;

/// About how many needs all plans for one project may look at. A real project takes a tiny part of
/// this. One that would take more isn't kept waiting: it gets no plan.
const MOST_WORK: usize = 2_000_000;
const TOO_MUCH_WORK: &str = "there are too many skills and versions to look for a way";

pub(crate) struct Planner<'a> {
    project: View<'a>,
    shelf: &'a Shelf,
    operations: &'a [OperationDescriptor],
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

/// What the project could become.
struct Draft<'a> {
    view: View<'a>,
    put: BTreeMap<&'a SkillId, &'a Package>,
}

impl<'a> Planner<'a> {
    /// `project` holds the skills that plans are for, also one that isn't installed yet. `closed` is
    /// why nothing can be added to it, if that is so.
    pub fn new(
        project: &View<'a>,
        shelf: &'a Shelf,
        operations: &'a [OperationDescriptor],
        closed: Option<String>,
    ) -> Self {
        let needs = project.keys().map(|id| 1 + needs_of(id, project).len());
        Self {
            size: needs.sum(),
            project: project.clone(),
            shelf,
            operations,
            closed,
            checked: BTreeMap::new(),
            left: MOST_WORK,
        }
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
            let tried = match fit::at_odds(package, &draft.view) {
                Some(why) => Err(why),
                None => {
                    draft.view.insert(id, fit::here(package));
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
        let mut now = self.project.clone();
        if goal.new {
            now.remove(goal.id);
        }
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
            now.insert(id, fit::here(package));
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

    /// What the command would refuse this package for, whatever the project has.
    fn check(&mut self, package: &'a Package) -> Option<String> {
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
