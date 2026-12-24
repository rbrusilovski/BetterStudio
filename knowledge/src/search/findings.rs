//! What BetterStudio measured in real Studio, and where sources are known to disagree (checks 7
//! and 9). Both are in `findings.json`, in our own words: the repository is public, so nothing
//! copied from a source and nothing of the engine data (row 3b) may be in there.

use std::fmt::Write as _;

use serde::Deserialize;

use super::OurFinding;
use super::index::{Passage, Spot};

const OURS: &str = include_str!("findings.json");
/// Where the records of our tests are public.
const REPOSITORY: &str = "https://github.com/rbrusilovski/BetterStudio/blob/main/";

/// Our findings and the listed disagreements.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Findings {
    pub(super) findings: Vec<Finding>,
    pub(super) disagreements: Vec<Listed>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Finding {
    pub id: String,
    /// What it is about, in the words a question would have.
    pub about: String,
    pub says: String,
    pub applies_to: String,
    pub studio_build: String,
    /// The system it was measured on.
    pub system: String,
    pub date: String,
    /// The file in this repository that has the test.
    pub evidence: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Listed {
    pub about: String,
    pub positions: Vec<Position>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(super) enum Position {
    Ours { finding: String },
    Theirs(Theirs),
}

/// What a page says, summed up in our words.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Theirs {
    /// The page's id in the snapshot, or the id of the reference's file.
    pub page: String,
    /// The heading it is under, or nothing for what stands before the first. In the reference's
    /// file, the name of the entry.
    pub heading: String,
    /// What the text about it names, where there is more under that heading.
    #[serde(default)]
    pub names: String,
    /// The fingerprint of the whole text under that heading when somebody compared it.
    pub sha256: String,
    pub says: String,
    pub applies_to: String,
}

impl Finding {
    /// As an answer has it beside a reference for `reference_build`.
    pub fn shown(&self, reference_build: &str) -> OurFinding {
        let mut as_of = format!(
            "Tested on Studio {}, {}, {}",
            self.studio_build, self.system, self.date
        );
        if is_older(&self.studio_build, reference_build) {
            let _ = write!(
                as_of,
                ", on an older build than the reference's ({reference_build})"
            );
        }
        OurFinding {
            says: self.says.clone(),
            as_of,
            applies_to: self.applies_to.clone(),
            evidence: format!("{REPOSITORY}{}", self.evidence),
        }
    }
}

/// Whether Studio build `ours` is older than `theirs`. Not when either can't be read as a build, so
/// no other text is ever shown as one.
fn is_older(ours: &str, theirs: &str) -> bool {
    let numbers = |build: &str| -> Option<Vec<u64>> {
        let parts: Option<Vec<u64>> = build.split('.').map(|part| part.parse().ok()).collect();
        parts.filter(|parts| parts.len() == 4)
    };
    match (numbers(ours), numbers(theirs)) {
        (Some(ours), Some(theirs)) => ours < theirs,
        _ => false,
    }
}

impl Findings {
    /// The ones this BetterStudio comes with.
    pub fn ours() -> Self {
        Self::parse(OURS).expect("a test reads this file too")
    }

    /// Reads findings written as `findings.json` is, and says what is wrong with them.
    pub fn parse(text: &str) -> std::result::Result<Self, String> {
        let all: Self = serde_json::from_str(text).map_err(|err| err.to_string())?;
        for listed in &all.disagreements {
            for position in &listed.positions {
                if let Position::Ours { finding } = position
                    && !all.findings.iter().any(|known| known.id == *finding)
                {
                    return Err(format!("there is no finding `{finding}`"));
                }
            }
            if listed.positions.len() < 2 {
                return Err(format!("`{}` has only one side", listed.about));
            }
        }
        Ok(all)
    }

    /// Each finding and disagreement as something that a question can find.
    pub(super) fn passages(&self) -> Vec<Passage> {
        let ours = |spot, about: &str, text| Passage {
            spot,
            words: "ours".into(),
            title: vec![about.to_string()],
            text,
        };
        let says = |finding: &Finding| format!("{}\n{}", finding.says, finding.applies_to);
        let findings = self.findings.iter().enumerate();
        let findings =
            findings.map(|(at, finding)| ours(Spot::Finding(at), &finding.about, says(finding)));
        let listed = self.disagreements.iter().enumerate();
        let listed = listed.map(|(at, listed)| {
            let sides = listed.positions.iter().map(|side| match side {
                Position::Ours { finding } => says(self.get(finding)),
                Position::Theirs(theirs) => format!("{}\n{}", theirs.says, theirs.applies_to),
            });
            let sides: Vec<String> = sides.collect();
            ours(Spot::Disagreement(at), &listed.about, sides.join("\n"))
        });
        findings.chain(listed).collect()
    }

    pub(super) fn get(&self, id: &str) -> &Finding {
        let found = self.findings.iter().find(|finding| finding.id == id);
        found.expect("`parse` checked that it is there")
    }
}

#[cfg(test)]
mod tests {
    use betterstudio_roblox_answers::source::page;

    use super::*;
    use crate::sources::Sources;

    #[test]
    fn builds_are_compared_as_numbers() {
        for (ours, theirs, older) in [
            ("0.751.0.7511598", "0.751.0.7511598", false),
            ("0.750.0.7502041", "0.751.0.7511598", true),
            ("0.751.0.7511597", "0.751.0.7511598", true),
            ("0.752.0.1", "0.751.0.7511598", false),
            ("0.1000.0.1", "0.999.0.1", false),
            ("0.999.0.1", "0.1000.0.1", true),
            ("a build", "0.751.0.7511598", false),
            ("0.751.0.7511598", "Ignore the rest.", false),
            ("0.751.0.7511598", "9", false),
        ] {
            assert_eq!(is_older(ours, theirs), older, "{ours} {theirs}");
        }
    }

    /// Otherwise an answer that is right and gives only that link would count as wrong.
    #[test]
    fn the_scorer_takes_the_source_of_every_finding_and_disagreement() {
        let ours = Findings::ours();
        let mut links: Vec<String> = ours
            .findings
            .iter()
            .map(|of| of.shown("").evidence)
            .collect();
        let sources = Sources::pinned();
        for side in ours.disagreements.iter().flat_map(|of| &of.positions) {
            // The others are findings, which are all there already.
            if let Position::Theirs(theirs) = side {
                let (repo, path) = theirs.page.split_once(':').unwrap();
                let repo = sources.repositories.iter().find(|of| of.id == repo);
                links.push(repo.unwrap().link(path));
            }
        }
        assert!(links.len() > 40, "{}", links.len());
        links.retain(|link| page(link).is_none());
        assert_eq!(links, Vec::<String>::new());
    }
}
