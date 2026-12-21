//! Evidence records: the proof behind a change (decision 0012 rules 2 and 3, spec §24).
//!
//! A record says what was tested (each item with the revision it was tested at), what was
//! checked and how it came out. The dispatcher writes records; nothing else does, so an agent
//! can't submit its own result. A record's [`EvidenceResult`] is its worst check, and a record
//! with no checks is `not_run`, so nothing unchecked ever counts as a pass.
//!
//! The record never holds script text, absolute paths or the OS user name: a file is named by
//! its project-relative path and its content by its revision.
//!
//! Records travel in results, so a reader ignores fields it doesn't know (decision 0005 rule 7):
//! an older client can read a newer daemon's record. Only the operation and resource references
//! inside refuse them, as everywhere.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::envelope::{Change, Operation, ResourceRef};
use crate::ids::{EvidenceId, Revision};

/// The `format_version` of a record this build writes and reads (decision 0012 rule 2).
pub const EVIDENCE_FORMAT_VERSION: u32 = 1;

/// How a record's evidence was gathered (decision 0012 rule 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    /// `readback`: BetterStudio read the destination back.
    Readback,
    /// `test`: a test ran.
    Test,
}

/// The spec's five result words (decision 0012 rule 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceResult {
    /// `pass`: checked, and as expected.
    Pass,
    /// `fail`: checked, and not as expected.
    Fail,
    /// `not_run`: not checked.
    NotRun,
    /// `blocked`: couldn't be checked, because something it needs was unavailable.
    Blocked,
    /// `inconclusive`: checked, or cut off, without a clear answer.
    Inconclusive,
}

impl EvidenceResult {
    /// How bad the word is: higher is worse (`fail`, `blocked`, `inconclusive`, `not_run`,
    /// `pass`, from worst to best, decision 0012 rule 3).
    fn badness(self) -> u8 {
        match self {
            EvidenceResult::Fail => 4,
            EvidenceResult::Blocked => 3,
            EvidenceResult::Inconclusive => 2,
            EvidenceResult::NotRun => 1,
            EvidenceResult::Pass => 0,
        }
    }

    /// The worst of `results`. No results at all is `not_run`: nothing checked is never a pass.
    pub fn worst(results: impl IntoIterator<Item = Self>) -> Self {
        results
            .into_iter()
            .max_by_key(|result| result.badness())
            .unwrap_or(EvidenceResult::NotRun)
    }
}

/// One check a record holds (decision 0012 rule 2). An `expected` or `measured` value whose
/// compact JSON is longer than 1 KiB is stored as its digest, `{"sha256": <hex>, "bytes": <n>}`,
/// by the rule 1.11 uses for long values (decision 0011 rule 12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EvidenceCheck {
    /// The check's name, such as `studio_text`.
    pub name: String,
    /// How the check came out.
    pub result: EvidenceResult,
    /// What was expected, when it can be shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<Value>,
    /// What was measured, when it can be shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<Value>,
    /// A note for people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// One thing a record tested, with the revision it was tested at (decision 0012 rule 2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Tested {
    /// The resource tested.
    pub resource: ResourceRef,
    /// Its revision when it was tested, when it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<Revision>,
    /// The Studio window it was tested in, when it is a Studio resource.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studio_id: Option<String>,
    /// Its path: a file's, relative to the project folder with `/`, never absolute; or a Studio
    /// instance's dot path, such as `ServerScriptService.Door`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// Where a record was made (decision 0012 rule 2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EvidenceEnvironment {
    /// The daemon run that made the record.
    pub daemon_run: String,
    /// BetterStudio's version.
    pub betterstudio_version: String,
    /// The operating system, such as `windows` or `macos`.
    pub os: String,
}

/// One evidence record (decision 0012 rule 2). Append-only: a record is never edited, only
/// marked stale (see [`StaleMark`]) in the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EvidenceRecord {
    /// [`EVIDENCE_FORMAT_VERSION`].
    pub format_version: u32,
    /// `ev-` plus a v4 UUID as 32 lowercase hex digits.
    pub id: EvidenceId,
    /// When it was recorded: RFC 3339, UTC.
    pub recorded_at: String,
    /// How the evidence was gathered.
    pub kind: EvidenceKind,
    /// The worst of the checks (decision 0012 rule 3).
    pub result: EvidenceResult,
    /// The operation that made the change.
    pub operation: Operation,
    /// The change the record is about, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<Change>,
    /// What was tested, at least one entry.
    pub tested: Vec<Tested>,
    /// Each check.
    pub checks: Vec<EvidenceCheck>,
    /// Where it was made.
    pub environment: EvidenceEnvironment,
}

impl EvidenceRecord {
    /// Refuses a record that names nothing it tested (`nothing_tested`), and one whose `result`
    /// isn't the worst of its checks (`result_not_worst_check`). When both apply,
    /// `nothing_tested` is reported (decision 0012 rule 2).
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.tested.is_empty() {
            return Err("nothing_tested");
        }
        let worst = EvidenceResult::worst(self.checks.iter().map(|check| check.result));
        if self.result != worst {
            return Err("result_not_worst_check");
        }
        Ok(())
    }
}

/// Why a record stopped counting (decision 0012 rule 9). A closed list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StaleReason {
    /// `changed_by_operation`: a BetterStudio operation changed what the record tested.
    ChangedByOperation,
    /// `may_have_changed`: an operation with an unknown outcome touched what it tested.
    MayHaveChanged,
    /// `changed_outside`: a look at the resource found it different from the record.
    ChangedOutside,
    /// `gone`: what it tested no longer exists.
    Gone,
}

/// The mark that makes a record stale, for good (decision 0012 rule 9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StaleMark {
    /// Why it went stale.
    pub reason: StaleReason,
    /// When: RFC 3339, UTC.
    pub at: String,
    /// The operation that did it, when one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<Operation>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record() -> EvidenceRecord {
        serde_json::from_value(json!({
            "format_version": 1,
            "id": "ev-0123456789abcdef0123456789abcdef",
            "recorded_at": "2026-12-20T09:30:00.250Z",
            "kind": "readback",
            "result": "pass",
            "operation": { "name": "sync.write_script", "version": 1 },
            "tested": [
                { "resource": { "kind": "file", "id": "src/a.luau" }, "revision": "r1", "path": "src/a.luau" }
            ],
            "checks": [
                { "name": "studio_text", "result": "pass" }
            ],
            "environment": { "daemon_run": "run-1", "betterstudio_version": "0.1.0", "os": "windows" }
        }))
        .unwrap()
    }

    #[test]
    fn the_worst_check_decides() {
        use EvidenceResult::*;
        assert_eq!(EvidenceResult::worst([Pass, NotRun]), NotRun);
        assert_eq!(EvidenceResult::worst([NotRun, Inconclusive]), Inconclusive);
        assert_eq!(EvidenceResult::worst([Inconclusive, Blocked]), Blocked);
        assert_eq!(EvidenceResult::worst([Blocked, Fail, Pass]), Fail);
        assert_eq!(EvidenceResult::worst([]), NotRun);
    }

    #[test]
    fn a_valid_record_validates() {
        assert_eq!(record().validate(), Ok(()));
    }

    #[test]
    fn a_record_cant_claim_more_than_its_checks() {
        let mut bad = record();
        bad.checks[0].result = EvidenceResult::Fail;
        assert_eq!(bad.result, EvidenceResult::Pass);
        assert_eq!(bad.validate(), Err("result_not_worst_check"));
    }

    #[test]
    fn a_record_with_no_checks_is_not_run() {
        let mut empty = record();
        empty.checks.clear();
        assert_eq!(empty.validate(), Err("result_not_worst_check"));
        empty.result = EvidenceResult::NotRun;
        assert_eq!(empty.validate(), Ok(()));
    }

    #[test]
    fn a_record_names_what_it_tested() {
        let mut bad = record();
        bad.tested.clear();
        assert_eq!(bad.validate(), Err("nothing_tested"));
        // Both apply: nothing_tested is reported first.
        bad.checks[0].result = EvidenceResult::Fail;
        assert_eq!(bad.validate(), Err("nothing_tested"));
    }

    #[test]
    fn optional_fields_are_left_out_and_unknown_ones_ignored() {
        let value = serde_json::to_value(record()).unwrap();
        assert!(value.get("change").is_none());
        assert!(value["checks"][0].get("expected").is_none());
        assert!(value["tested"][0].get("studio_id").is_none());
        // Decision 0005 rule 7: a reader ignores a field a newer daemon added, at every level.
        let mut extra = value;
        for place in ["", "/checks/0", "/tested/0", "/environment"] {
            extra.pointer_mut(place).unwrap()["surprise"] = json!({ "a": [1, null] });
        }
        assert_eq!(
            serde_json::from_value::<EvidenceRecord>(extra).unwrap(),
            record()
        );
        let mark = json!({ "reason": "gone", "at": "2026-12-20T09:30:00.250Z", "surprise": 1 });
        assert_eq!(
            serde_json::from_value::<StaleMark>(mark).unwrap().reason,
            StaleReason::Gone
        );
    }

    #[test]
    fn stale_marks_use_snake_case() {
        let mark = StaleMark {
            reason: StaleReason::ChangedOutside,
            at: "2026-12-20T09:30:00.250Z".to_string(),
            operation: None,
        };
        let value = serde_json::to_value(&mark).unwrap();
        assert_eq!(
            value,
            json!({ "reason": "changed_outside", "at": "2026-12-20T09:30:00.250Z" })
        );
        assert_eq!(serde_json::from_value::<StaleMark>(value).unwrap(), mark);
        assert_eq!(EVIDENCE_FORMAT_VERSION, 1);
        assert_eq!(
            serde_json::to_value(EvidenceKind::Test).unwrap(),
            json!("test")
        );
    }
}
