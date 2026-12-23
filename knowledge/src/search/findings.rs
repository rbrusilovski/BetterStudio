//! What BetterStudio measured in real Studio, and where sources are known to disagree (checks 7
//! and 9). Both are in `findings.json`, in our own words: the repository is public, so nothing
//! copied from a source and nothing of the engine data (row 3b) may be in there.

use serde::Deserialize;

use super::OurFinding;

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
    /// The page's id in the snapshot.
    pub page: String,
    pub heading: String,
    /// The fingerprint of the text under that heading when somebody compared it.
    pub sha256: String,
    pub says: String,
    pub applies_to: String,
}

impl Finding {
    pub fn shown(&self) -> OurFinding {
        OurFinding {
            says: self.says.clone(),
            as_of: format!(
                "Tested on Studio {}, {}, {}",
                self.studio_build, self.system, self.date
            ),
            applies_to: self.applies_to.clone(),
            evidence: format!("{REPOSITORY}{}", self.evidence),
        }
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

    pub(super) fn get(&self, id: &str) -> &Finding {
        let found = self.findings.iter().find(|finding| finding.id == id);
        found.expect("`parse` checked that it is there")
    }
}
