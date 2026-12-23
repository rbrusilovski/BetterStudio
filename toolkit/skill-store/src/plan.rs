//! How to get the skills that a skill needs into a project, step by step. What is said must work, so
//! a plan is tried out to its end, with the same rules as the commands, before it is given.

use std::collections::{BTreeMap, BTreeSet};

use betterstudio_skill_package::{NeededSkill, Package, SkillId, SkillVersion};

use crate::fit::{self, Circles, Here, View, fits, needs_of};
use crate::shelf::Shelf;

/// One thing to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step<'a> {
    Remove(&'a SkillId),
    Install(&'a SkillId, SkillVersion),
    /// Only a person has this one, and only they can bring it back.
    Folder(&'a SkillId, SkillVersion),
}

/// In order.
pub(crate) type Plan<'a> = [Step<'a>];

/// About how many needs all plans for one project may look at. A real project takes a tiny part of
/// this. One that would take more isn't kept waiting: it gets no plan.
const MOST_WORK: usize = 2_000_000;

pub(crate) struct Planner<'a> {
    project: View<'a>,
    shelf: &'a Shelf,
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
    /// What is installed, or replaced.
    put: BTreeMap<&'a SkillId, &'a Package>,
}

impl<'a> Planner<'a> {
    /// `project` holds the skills that plans are for, also one that isn't installed yet.
    pub fn new(project: &View<'a>, shelf: &'a Shelf) -> Self {
        let needs = project.keys().map(|id| 1 + needs_of(id, project).len());
        Self {
            size: needs.sum(),
            project: project.clone(),
            shelf,
            left: MOST_WORK,
        }
    }

    /// How to meet these needs of `id` and keep all that the project has. The newest versions that
    /// work are taken. `None` if there is no way, or finding it takes too long.
    pub fn plan(
        &mut self,
        id: &'a SkillId,
        new: bool,
        needs: &[&'a NeededSkill],
    ) -> Option<Vec<Step<'a>>> {
        if !self.look() {
            return None;
        }
        let mut draft = Draft {
            view: self.project.clone(),
            put: BTreeMap::new(),
        };
        let left = needs.iter().rev().copied().collect();
        self.meet(Goal { id, new }, left, &mut draft)
    }

    /// Whether there is work left for another look at everything.
    fn look(&mut self) -> bool {
        let enough = self.left >= self.size;
        self.left = self.left.saturating_sub(self.size);
        enough
    }

    /// Meets the needs in `left`, the last one first, and those of every skill this brings.
    fn meet(
        &mut self,
        goal: Goal<'a>,
        mut left: Vec<&'a NeededSkill>,
        draft: &mut Draft<'a>,
    ) -> Option<Vec<Step<'a>>> {
        let need = loop {
            match left.pop() {
                None => return self.steps(goal, draft),
                Some(need) if !fits(need, &draft.view) => break need,
                Some(_) => {}
            }
        };
        if draft.put.contains_key(&need.id) || need.id == *goal.id || !self.look() {
            return None;
        }
        let all = draft.view.keys().flat_map(|id| needs_of(id, &draft.view));
        let required: Vec<_> = all
            .filter(|other| other.id == need.id && !other.optional)
            .chain([need])
            .collect();
        for package in fit::fitting(&need.id, &required, self.shelf) {
            if !self.look() {
                return None;
            }
            let id = &package.manifest().id;
            let before = draft.view.remove(id);
            if !fit::conflicts(package, &draft.view) && !fit::closes_a_circle(package, &draft.view)
            {
                draft.view.insert(id, fit::here(package));
                draft.put.insert(id, package);
                let mut left = left.clone();
                let more = fit::needs(package).iter().rev();
                left.extend(more.filter(|need| !need.optional));
                let steps = self.meet(goal, left, draft);
                if steps.is_some() {
                    return steps;
                }
                draft.put.remove(id);
                draft.view.remove(id);
            }
            if let Some(before) = before {
                draft.view.insert(id, before);
            }
        }
        None
    }

    /// The way from the project to the draft, if the commands would let someone go it.
    fn steps(&mut self, goal: Goal<'a>, draft: &Draft<'a>) -> Option<Vec<Step<'a>>> {
        let mut now = self.project.clone();
        if goal.new {
            now.remove(goal.id);
        }
        // What is replaced goes, and first what requires it.
        let mut back: BTreeMap<&SkillId, Vec<&SkillId>> = BTreeMap::new();
        for &user in now.keys() {
            for need in fit::links(user, &now, false) {
                back.entry(need).or_default().push(user);
            }
        }
        let replaced: Vec<_> = (draft.put.keys().copied())
            .filter(|id| now.contains_key(id))
            .collect();
        let goes = in_order(&replaced, |id| back.get(id).cloned().unwrap_or_default());
        let mut steps = Vec::new();
        for &id in &goes {
            if !self.look() {
                return None;
            }
            let users = fit::users(id, &now, &Circles::among(&now, false));
            if !users.require.is_empty() {
                return None;
            }
            now.remove(id);
            steps.push(Step::Remove(id));
        }
        // Then everything new comes, and what went comes back, each after what it requires.
        let comes: BTreeSet<_> = draft.put.keys().chain(&goes).copied().collect();
        let needs = |id: &SkillId| {
            let needs = fit::links(id, &draft.view, false);
            needs.filter(|id| comes.contains(id)).collect::<Vec<_>>()
        };
        let comes: Vec<_> = comes.iter().copied().collect();
        for id in in_order(&comes, needs) {
            let here = *draft.view.get(id)?;
            self.join(id, here, &mut now, None)?;
            let ours = self.shelf.version(id, here.version);
            let same = |ours: &Package| {
                here.package
                    .is_some_and(|package| package.checksum() == ours.checksum())
            };
            steps.push(match ours.is_some_and(same) {
                true => Step::Install(id, here.version),
                false => Step::Folder(id, here.version),
            });
        }
        if goal.new {
            self.join(goal.id, *draft.view.get(goal.id)?, &mut now, Some(goal.id))?;
        }
        Some(steps)
    }

    /// Adds a skill to `now` if installing it there would work. `goal` may still lack a skill that
    /// BetterStudio doesn't come with, because no plan can bring that.
    fn join(
        &mut self,
        id: &'a SkillId,
        here: Here<'a>,
        now: &mut View<'a>,
        goal: Option<&SkillId>,
    ) -> Option<()> {
        if !self.look() || !self.look() || fit::conflicts(here.package?, now) {
            return None;
        }
        now.insert(id, here);
        for by in fit::needed(id, now) {
            let mut needs = needs_of(by, now).iter().filter(|need| !need.optional);
            let fine = |need: &NeededSkill| {
                fits(need, now) || goal == Some(by) && self.shelf.of(&need.id).next().is_none()
            };
            if !needs.all(fine) {
                return None;
            }
            // It is there already, and may be at odds with another one.
            let package = now.get(by)?.package?;
            if by != id && fit::conflicts(package, now) {
                return None;
            }
        }
        let good = fit::unfit(id, now).next().is_none()
            && fit::circle_ahead(id, now, self.shelf).is_none()
            && fit::too_long(id, now).is_none();
        good.then_some(())
    }
}

/// These and all that `before` gives for them, each after what `before` gives for it. In a circle,
/// one of them comes too early.
fn in_order<'a>(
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
