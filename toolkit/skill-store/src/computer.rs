//! What this computer and this BetterStudio offer, compared with what a skill needs.

use std::collections::{BTreeMap, BTreeSet};

use betterstudio_protocol::{
    OperationDescriptor, OperationError, OperationName, OperationVersion, SideEffects,
};
use betterstudio_skill_package::{Package, SkillTool, why_no_skill_runs};

use crate::problem::{missing, refused};

/// What this computer and this BetterStudio offer.
#[derive(Debug, Clone, Default)]
pub struct Computer {
    /// Every operation this BetterStudio has.
    pub operations: Vec<OperationDescriptor>,
    /// Tool versions whose author says that they still fit a skill made for an earlier one, with the
    /// earliest such version (0019 rule 3).
    pub fits_since: BTreeMap<(OperationName, OperationVersion), OperationVersion>,
    /// Each need this BetterStudio knows, by its name: none when it is here, and otherwise what to
    /// do.
    pub needs: BTreeMap<String, Option<String>>,
}

/// The version of a tool that a skill would run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolChoice {
    /// The version.
    pub version: OperationVersion,
    /// Whether the skill was tested with it. If not, the tool's author says that it still fits.
    pub tested: bool,
    /// Whether it changes something, so that only `skills.run_change` runs it.
    pub changes: bool,
}

/// What a skill finds on this computer.
#[derive(Debug, Default)]
pub struct Offer {
    /// Why it can't be used here.
    pub stops: Vec<OperationError>,
    /// What it does without.
    pub gaps: Vec<String>,
    /// The version of each of its tools that is there.
    pub tools: BTreeMap<String, ToolChoice>,
}

impl Computer {
    fn need(&self, name: &str) -> Result<(), String> {
        match self.needs.get(name) {
            Some(None) => Ok(()),
            Some(Some(what_to_do)) => Err(what_to_do.clone()),
            None => Err("this BetterStudio doesn't know it: update BetterStudio".into()),
        }
    }

    pub(crate) fn offer(&self, package: &Package) -> Offer {
        let m = package.manifest();
        let mut offer = Offer::default();
        for need in &m.requires {
            if let Err(what_to_do) = self.need(need) {
                offer.stops.push(missing(
                    "need_missing",
                    format!("it needs `{need}`, which isn't available: {what_to_do}"),
                ));
            }
        }
        for need in &m.optional {
            if let Err(what_to_do) = self.need(need) {
                (offer.gaps).push(format!(
                    "does without `{need}`, which is optional: {what_to_do}"
                ));
            }
        }
        for tool in &m.tools {
            match self.tool(tool, package) {
                Ok(choice) => {
                    offer.tools.insert(tool.name.to_string(), choice);
                }
                Err(problem) if tool.optional => (offer.gaps).push(format!(
                    "does without an optional tool: {}",
                    problem.message
                )),
                Err(problem) => offer.stops.push(problem),
            }
        }
        offer
    }

    /// The version of the tool to run: the latest one it was tested with, or else a later one that
    /// still fits. What the tool needs and changes is compared here again, because a skill may
    /// have been installed before this BetterStudio had that version.
    pub(crate) fn tool(
        &self,
        tool: &SkillTool,
        package: &Package,
    ) -> Result<ToolChoice, OperationError> {
        let name = tool.name.as_str();
        let here = || (self.operations.iter()).filter(|d| d.name.as_str() == name);
        let newest = |d: &&OperationDescriptor| d.version;
        let tested = here()
            .filter(|d| tool.versions.contains(&d.version))
            .max_by_key(newest);
        let fits = |d: &&OperationDescriptor| {
            let since = self.fits_since.get(&(d.name.clone(), d.version));
            since.is_some_and(|since| {
                (tool.versions.iter()).any(|v| (*since..d.version).contains(v))
            })
        };
        let chosen = tested.or_else(|| here().filter(fits).max_by_key(newest));
        let list = |versions: &mut dyn Iterator<Item = OperationVersion>| {
            let versions: Vec<_> = versions.map(|v| v.get().to_string()).collect();
            versions.join(", ")
        };
        let Some(chosen) = chosen else {
            if here().next().is_none() {
                return Err(missing(
                    "tool_missing",
                    format!(
                        "it runs the tool `{name}`, which this BetterStudio doesn't have: update \
                         BetterStudio"
                    ),
                ));
            }
            return Err(missing(
                "tool_version",
                format!(
                    "it was tested with `{name}` version {}, and this BetterStudio has version {}: \
                     use a version of the skill, or of BetterStudio, that fits",
                    list(&mut tool.versions.iter().copied()),
                    list(&mut here().map(|d| d.version)),
                ),
            ));
        };
        let Some(facts) = chosen.tool.as_ref().filter(|_| chosen.is_a_tool()) else {
            return Err(refused(
                "not_a_tool",
                format!("it runs `{name}`, which isn't a toolkit tool, so no skill may run it"),
            ));
        };
        if let Some(why) = why_no_skill_runs(chosen) {
            return Err(refused(
                "never_for_a_skill",
                format!(
                    "it runs the tool `{name}`, which {why}, so no skill can run it: use a version \
                     of the skill that only names it in `mentions`"
                ),
            ));
        }
        let m = package.manifest();
        let declared: BTreeSet<&str> = (m.requires.iter())
            .chain(m.optional.iter().filter(|_| tool.optional))
            .map(String::as_str)
            .collect();
        let more = (facts.needs.iter())
            .find(|need| !declared.contains(need.name.as_str()))
            .or_else(|| (facts.changes.iter()).find(|change| !m.changes.contains(&change.name)));
        if let Some(more) = more {
            return Err(refused(
                "undeclared",
                format!(
                    "it runs `{name}` without declaring `{}`, which that tool needs or changes: use \
                     a version of the skill that does",
                    more.name
                ),
            ));
        }
        // A required tool's needs are in `requires`, so they were looked at already.
        for need in facts.needs.iter().filter(|_| tool.optional) {
            self.need(&need.name).map_err(|what_to_do| {
                missing(
                    "need_missing",
                    format!("`{name}` needs `{}`: {what_to_do}", need.name),
                )
            })?;
        }
        Ok(ToolChoice {
            version: chosen.version,
            tested: tested.is_some(),
            changes: chosen.side_effects != SideEffects::ReadOnly,
        })
    }
}
