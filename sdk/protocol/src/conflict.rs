//! The conflict report (decision 0010 rules 1–5): what every `stale_revision` error carries as its
//! whole `details`, in one shape for every operation.
//!
//! # Reading a conflict
//!
//! A conflict is still the error code `stale_revision` (0005: no new code, status or change
//! state). Its `message` is for people; its `details` is a [`ConflictReport`] for programs.
//! Read it back with [`ConflictReport::from_details`], then:
//!
//! 1. [`ConflictReport::reason`] says why the operation stopped (one of [`ConflictReason`]'s
//!    closed list), and `cause`, when present, the finer reason the path gave before 1.7.
//! 2. `expected_revision` is the revision the operation was checked from (the request's, or what
//!    stood in for it when it named none), `current_revision` what is there now (each when known).
//!    For a Studio instance, `properties` lists each property the write named with its `baseline`
//!    (the last read) and `live` (what Studio has now) values; for `revision_moved` with `cause`
//!    `properties_changed`, each written property that changed between the two revisions, with its
//!    value at each (decision 0011 rule 10), and `other_changed` names the properties that changed
//!    but weren't written. For a script, `script` names the file, the Studio script it maps to and
//!    Studio's text revision (`studio:sha256:<hex>`), never any text.
//! 3. [`ConflictReport::next`] is the read-only operation that settles it, with its input: run
//!    it, decide, and send the change again with the revisions that read returned
//!    (`expected_revision`, and for a script `expected_studio_revision`).
//!
//! The report never holds script text, Studio's raw reply text or anything read from a file: the
//! only place script text leaves the daemon is `sync.read_script`'s output.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::envelope::{ErrorCode, OperationError, ResourceRef};
use crate::ids::Revision;

/// Why an operation stopped with `stale_revision` (decision 0010 rule 3). A closed list: a new
/// reason needs a new decision record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConflictReason {
    /// `revision_moved`: the revision the operation was checked from (the report's
    /// `expected_revision`) is from this daemon run but isn't the instance's current revision, and
    /// the operation can't go ahead on the current one: for `studio.set_properties` v2 (decision
    /// 0011 rule 6), a property it sets changed since (`cause` `properties_changed`), the revision
    /// is no longer kept (`history_gone`), or the request asked for `conflict_scope` `instance`
    /// (`revision_mismatch`). Settled by `studio.read`.
    RevisionMoved,
    /// `no_baseline`: this daemon run has never read the instance (or its baseline was dropped),
    /// or the request names no revision and either nobody had read the instance when it arrived, or
    /// its session replaced one whose connection broke and hasn't read it (decision 0014 rules 7
    /// and 11). So nothing can be compared. Settled by `studio.read`.
    NoBaseline,
    /// `daemon_restarted`: the `expected_revision` names another daemon run; nothing from then
    /// is known. Settled by `studio.read`.
    DaemonRestarted,
    /// `in_doubt`: an earlier write to this instance has an unknown outcome and no read has
    /// settled it. Settled by `studio.read`.
    InDoubt,
    /// `values_changed`: live values of the written properties differ from the baseline.
    /// Settled by `studio.read`.
    ValuesChanged,
    /// `instance_replaced`: the instance at the path isn't the one that was read: gone,
    /// recreated, another class, or the path now names several. Settled by `studio.read`.
    InstanceReplaced,
    /// `studio_differs`: Studio's copy of a script differs from the file and isn't merely behind,
    /// or differs from the `expected_studio_revision` given. Settled by `sync.read_script`.
    StudioDiffers,
    /// `studio_has_script`: the file doesn't exist and Studio already holds a script at its path
    /// with other text. Settled by `sync.read_script`.
    StudioHasScript,
    /// `file_changed`: the file's revision isn't the request's `expected_revision` (or it exists
    /// and none was given, or doesn't and one was); or, with `cause` `while_waiting`, the file was
    /// written and then changed again before Studio got this text (decision 0014 rule 10). Settled
    /// by `sync.read_script`.
    FileChanged,
}

impl ConflictReason {
    /// Every reason, in the order decision 0010 rule 3 lists them.
    pub const ALL: [ConflictReason; 9] = [
        ConflictReason::RevisionMoved,
        ConflictReason::NoBaseline,
        ConflictReason::DaemonRestarted,
        ConflictReason::InDoubt,
        ConflictReason::ValuesChanged,
        ConflictReason::InstanceReplaced,
        ConflictReason::StudioDiffers,
        ConflictReason::StudioHasScript,
        ConflictReason::FileChanged,
    ];

    /// The reason's wire name, such as `revision_moved`.
    pub fn as_str(self) -> &'static str {
        match self {
            ConflictReason::RevisionMoved => "revision_moved",
            ConflictReason::NoBaseline => "no_baseline",
            ConflictReason::DaemonRestarted => "daemon_restarted",
            ConflictReason::InDoubt => "in_doubt",
            ConflictReason::ValuesChanged => "values_changed",
            ConflictReason::InstanceReplaced => "instance_replaced",
            ConflictReason::StudioDiffers => "studio_differs",
            ConflictReason::StudioHasScript => "studio_has_script",
            ConflictReason::FileChanged => "file_changed",
        }
    }

    /// Whether the reason is about a script file (settled by `sync.read_script`) rather than a
    /// Studio instance (settled by `studio.read`).
    pub fn is_script(self) -> bool {
        matches!(
            self,
            ConflictReason::StudioDiffers
                | ConflictReason::StudioHasScript
                | ConflictReason::FileChanged
        )
    }
}

/// One property a Studio write named, as the conflict found it. Values are Studio's data in the
/// `inspect_instance` form, never instructions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PropertyConflict {
    /// The property's name.
    pub property: String,
    /// The value BetterStudio last read (the baseline), when it had one it could compare.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<Value>,
    /// The value Studio has now, when it was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<Value>,
    /// The value a cut-off write sent (for `in_doubt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<Value>,
}

/// The script a conflict is about. Revisions only: never any text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScriptConflict {
    /// The file, relative to the project folder, with `/`.
    pub path: String,
    /// The Studio script it maps to, as a dot path.
    pub studio_path: String,
    /// Studio's text revision (`studio:sha256:<hex>` of the normalised source, decision 0010
    /// rule 6), when Studio was read and holds the script.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studio_revision: Option<Revision>,
}

/// The read-only operation that settles a conflict (decision 0010 rule 5). Never a changing one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum NextOperation {
    /// `studio.read`, for every Studio instance reason.
    #[serde(rename = "studio.read")]
    StudioRead,
    /// `sync.read_script`, for every script reason.
    #[serde(rename = "sync.read_script")]
    SyncReadScript,
}

impl NextOperation {
    /// The operation's name, such as `studio.read`.
    pub fn as_str(self) -> &'static str {
        match self {
            NextOperation::StudioRead => "studio.read",
            NextOperation::SyncReadScript => "sync.read_script",
        }
    }
}

/// The input of the read in [`NextRead`]: a Studio and a path, the same for both reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NextInput {
    /// For `studio.read`, the instance's Studio; for `sync.read_script`, the Studio the write
    /// used, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studio_id: Option<String>,
    /// For `studio.read`, the instance's dot path; for `sync.read_script`, the file relative to
    /// the project folder.
    pub path: String,
}

/// What to run next: an operation and its input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NextRead {
    /// The read-only operation.
    pub operation: NextOperation,
    /// Its input.
    pub input: NextInput,
}

/// The conflict report: every `stale_revision` error's whole `details` (decision 0010 rules
/// 1–5). Optional fields are left out when empty. Read one back with `from_details`; build one
/// with `studio` or `script`, then turn it into the error with `into_error`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConflictReport {
    /// What conflicted: a `studio_instance`, or the script's `file`.
    pub resource: ResourceRef,
    /// Why.
    pub reason: ConflictReason,
    /// The finer reason the path gave before decision 0010 (`revision_mismatch`,
    /// `instance_gone`, `class_changed`, `unique_id_changed`, `not_found`, `class_mismatch`,
    /// `ambiguous`), where the check ran (`inspect`, `template`, `while_waiting`), or, for
    /// `revision_moved` (decision 0011 rule 6), `properties_changed` (a property the write sets
    /// changed since `expected_revision`) or `history_gone` (`expected_revision` is no longer
    /// kept, so what changed can't be told).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    /// The Studio of a Studio instance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studio_id: Option<String>,
    /// The dot path a Studio write named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The revision the operation was checked from: the request's `expected_revision`, or the file
    /// revision the file check expected. For an edit that named none (decision 0014 rule 7), the
    /// one its session was last given for the instance, or, if it was given none, the one the
    /// instance had when the edit arrived. For `file_changed` with `cause` `while_waiting`, the
    /// revision the write itself left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_revision: Option<Revision>,
    /// The instance's or file's revision now, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_revision: Option<Revision>,
    /// For a Studio instance: only the properties the write named, with their baseline and live
    /// values.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<PropertyConflict>,
    /// For `revision_moved` when both revisions' values are known (decision 0011 rule 10): the
    /// names of properties that changed between `expected_revision` and `current_revision` but
    /// weren't written, sorted, at most 20 (the error's `message` says how many more). Names
    /// only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_changed: Vec<String>,
    /// For a script: the file, the Studio script and Studio's text revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<ScriptConflict>,
    /// The read-only operation that settles it.
    pub next: NextRead,
}

impl ConflictReport {
    /// A conflict on a Studio instance: `next` is `studio.read` of the same `studio_id` and
    /// `path` (every property, so it also settles an in-doubt write).
    ///
    /// # Panics
    ///
    /// If `reason` is a script reason ([`ConflictReason::is_script`]): a bug in the caller.
    pub fn studio(
        reason: ConflictReason,
        resource: ResourceRef,
        studio_id: &str,
        path: &str,
    ) -> Self {
        assert!(
            !reason.is_script(),
            "{} is a script reason",
            reason.as_str()
        );
        Self {
            resource,
            reason,
            cause: None,
            studio_id: Some(studio_id.to_string()),
            path: Some(path.to_string()),
            expected_revision: None,
            current_revision: None,
            properties: Vec::new(),
            other_changed: Vec::new(),
            script: None,
            next: NextRead {
                operation: NextOperation::StudioRead,
                input: NextInput {
                    studio_id: Some(studio_id.to_string()),
                    path: path.to_string(),
                },
            },
        }
    }

    /// A conflict on a script file: `next` is `sync.read_script` of the file (`path`, relative
    /// to the project folder), with the `studio_id` the write used, if any. `studio_path` is
    /// the mapped Studio script, when the mapping names one.
    ///
    /// # Panics
    ///
    /// If `reason` isn't a script reason: a bug in the caller.
    pub fn script(
        reason: ConflictReason,
        resource: ResourceRef,
        path: &str,
        studio_path: Option<&str>,
        studio_id: Option<&str>,
    ) -> Self {
        assert!(
            reason.is_script(),
            "{} is not a script reason",
            reason.as_str()
        );
        Self {
            resource,
            reason,
            cause: None,
            studio_id: None,
            path: None,
            expected_revision: None,
            current_revision: None,
            properties: Vec::new(),
            other_changed: Vec::new(),
            script: studio_path.map(|studio_path| ScriptConflict {
                path: path.to_string(),
                studio_path: studio_path.to_string(),
                studio_revision: None,
            }),
            next: NextRead {
                operation: NextOperation::SyncReadScript,
                input: NextInput {
                    studio_id: studio_id.map(str::to_string),
                    path: path.to_string(),
                },
            },
        }
    }

    /// Sets `cause`.
    pub fn with_cause(mut self, cause: &str) -> Self {
        self.cause = Some(cause.to_string());
        self
    }

    /// Sets `expected_revision`.
    pub fn with_expected(mut self, expected: Option<Revision>) -> Self {
        self.expected_revision = expected;
        self
    }

    /// Sets `current_revision`.
    pub fn with_current(mut self, current: Option<Revision>) -> Self {
        self.current_revision = current;
        self
    }

    /// Sets `properties`.
    pub fn with_properties(mut self, properties: Vec<PropertyConflict>) -> Self {
        self.properties = properties;
        self
    }

    /// Sets `other_changed`.
    pub fn with_other_changed(mut self, names: Vec<String>) -> Self {
        self.other_changed = names;
        self
    }

    /// Sets the script's Studio text revision (only on a script report with a `script`).
    pub fn with_studio_revision(mut self, revision: Option<Revision>) -> Self {
        if let Some(script) = &mut self.script {
            script.studio_revision = revision;
        }
        self
    }

    /// Sets the Studio the settling `sync.read_script` reads from (a script report's
    /// `next.input.studio_id`).
    pub fn with_next_studio_id(mut self, studio_id: Option<&str>) -> Self {
        if self.next.operation == NextOperation::SyncReadScript {
            self.next.input.studio_id = studio_id.map(str::to_string);
        }
        self
    }

    /// Sets the mapped Studio script, when the report was built without one.
    pub fn with_script_path(mut self, studio_path: &str) -> Self {
        if self.reason.is_script() && self.script.is_none() {
            self.script = Some(ScriptConflict {
                path: self.next.input.path.clone(),
                studio_path: studio_path.to_string(),
                studio_revision: None,
            });
        }
        self
    }

    /// The report as JSON, for an error's `details`.
    pub fn to_details(&self) -> Value {
        serde_json::to_value(self).expect("a conflict report is JSON")
    }

    /// Reads a report back from an error's `details`. Fails if `details` isn't one.
    pub fn from_details(details: &Value) -> Result<Self, serde_json::Error> {
        Self::deserialize(details)
    }

    /// Reads the report of a `stale_revision` error. `None` for any other error, or for one
    /// whose `details` isn't a report.
    pub fn of_error(error: &OperationError) -> Option<Self> {
        if error.code != ErrorCode::StaleRevision {
            return None;
        }
        Self::from_details(error.details.as_ref()?).ok()
    }

    /// The `stale_revision` error carrying this report as its whole `details`, about
    /// `self.resource`. Never retriable: the agent must read first.
    pub fn into_error(self, message: impl Into<String>) -> OperationError {
        OperationError {
            code: ErrorCode::StaleRevision,
            message: message.into(),
            resource: Some(self.resource.clone()),
            details: Some(self.to_details()),
            retriable: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::json;

    use super::*;
    use crate::ids::{ResourceId, ResourceKind};

    fn resource(kind: &str, id: &str) -> ResourceRef {
        ResourceRef {
            kind: ResourceKind::parse(kind).unwrap(),
            id: ResourceId::parse(id).unwrap(),
        }
    }

    fn rev(s: &str) -> Revision {
        Revision::parse(s).unwrap()
    }

    /// A report of `reason` with every field it can hold filled.
    fn full(reason: ConflictReason) -> ConflictReport {
        if reason.is_script() {
            ConflictReport::script(
                reason,
                resource("file", "scripts/A.luau"),
                "scripts/A.luau",
                Some("ServerScriptService.A"),
                Some("<studio-id-1>"),
            )
            .with_cause("while_waiting")
            .with_expected(Some(rev("file:sha256:aa")))
            .with_current(Some(rev("file:sha256:bb")))
            .with_studio_revision(Some(rev("studio:sha256:cc")))
        } else {
            ConflictReport::studio(
                reason,
                resource("studio_instance", "<studio-id-1>:RBX1"),
                "<studio-id-1>",
                "Workspace.Part",
            )
            .with_cause("template")
            .with_expected(Some(rev("studio:0123:1")))
            .with_current(Some(rev("studio:0123:2")))
            .with_properties(vec![PropertyConflict {
                property: "Transparency".into(),
                baseline: Some(json!(0)),
                live: Some(json!(0.5)),
                sent: Some(json!(1)),
            }])
            .with_other_changed(vec!["Color".into(), "Size".into()])
        }
    }

    fn keys(v: &Value) -> BTreeSet<String> {
        v.as_object().unwrap().keys().cloned().collect()
    }

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn conflict_every_reason_round_trips_through_details() {
        for reason in ConflictReason::ALL {
            let report = full(reason);
            let details = report.to_details();
            assert_eq!(details["reason"], reason.as_str());
            let back = ConflictReport::from_details(&details).unwrap();
            assert_eq!(back, report, "{}", reason.as_str());
            let error = report.clone().into_error("x");
            assert_eq!(error.code, ErrorCode::StaleRevision);
            assert!(!error.retriable);
            assert_eq!(error.resource.as_ref(), Some(&report.resource));
            assert_eq!(ConflictReport::of_error(&error), Some(report));
        }
    }

    // Nothing in a report can hold script text: every field, at every level, is one of these.
    #[test]
    fn conflict_field_lists_are_closed_and_hold_no_text() {
        let top = set(&[
            "resource",
            "reason",
            "cause",
            "studio_id",
            "path",
            "expected_revision",
            "current_revision",
            "properties",
            "other_changed",
            "script",
            "next",
        ]);
        for reason in ConflictReason::ALL {
            let details = full(reason).to_details();
            assert!(keys(&details).is_subset(&top), "{details:#}");
            assert_eq!(keys(&details["resource"]), set(&["kind", "id"]));
            assert_eq!(keys(&details["next"]), set(&["operation", "input"]));
            assert_eq!(keys(&details["next"]["input"]), set(&["studio_id", "path"]));
            if reason.is_script() {
                assert_eq!(details["next"]["operation"], "sync.read_script");
                assert_eq!(
                    keys(&details["script"]),
                    set(&["path", "studio_path", "studio_revision"])
                );
                assert!(details.get("properties").is_none());
                assert!(details.get("other_changed").is_none());
            } else {
                assert_eq!(details["next"]["operation"], "studio.read");
                assert!(details.get("script").is_none());
                for p in details["properties"].as_array().unwrap() {
                    assert!(keys(p).is_subset(&set(&["property", "baseline", "live", "sent"])));
                }
                assert!(
                    details["other_changed"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .all(Value::is_string),
                    "names only"
                );
            }
        }
    }

    #[test]
    fn conflict_optional_fields_are_left_out_when_empty() {
        let bare = ConflictReport::studio(
            ConflictReason::NoBaseline,
            resource("studio_instance", "<studio-id-1>:path=Workspace.Part"),
            "<studio-id-1>",
            "Workspace.Part",
        )
        .to_details();
        assert_eq!(
            keys(&bare),
            set(&["resource", "reason", "studio_id", "path", "next"])
        );
        let script = ConflictReport::script(
            ConflictReason::FileChanged,
            resource("file", "a.luau"),
            "a.luau",
            None,
            None,
        )
        .to_details();
        assert_eq!(keys(&script), set(&["resource", "reason", "next"]));
        assert_eq!(keys(&script["next"]["input"]), set(&["path"]));
    }

    #[test]
    fn conflict_a_script_report_gains_its_studio_path_and_studio_id_later() {
        let report = ConflictReport::script(
            ConflictReason::FileChanged,
            resource("file", "a.luau"),
            "a.luau",
            None,
            None,
        )
        .with_script_path("ServerScriptService.A")
        .with_next_studio_id(Some("<studio-id-1>"));
        let script = report.script.as_ref().unwrap();
        assert_eq!(script.path, "a.luau");
        assert_eq!(script.studio_path, "ServerScriptService.A");
        assert_eq!(
            report.next.input.studio_id.as_deref(),
            Some("<studio-id-1>")
        );
    }

    #[test]
    fn conflict_from_details_refuses_what_isnt_a_report() {
        for v in [
            json!(null),
            json!({ "reason": "conflict", "path": "Workspace.Part" }),
            json!({
                "resource": { "kind": "file", "id": "a" },
                "reason": "not_a_reason",
                "next": { "operation": "sync.read_script", "input": { "path": "a" } }
            }),
            json!({
                "resource": { "kind": "file", "id": "a" },
                "reason": "file_changed",
                "next": { "operation": "sync.write_script", "input": { "path": "a" } }
            }),
        ] {
            assert!(ConflictReport::from_details(&v).is_err(), "{v}");
        }
        let other = OperationError {
            code: ErrorCode::Timeout,
            message: "x".into(),
            resource: None,
            details: Some(full(ConflictReason::FileChanged).to_details()),
            retriable: true,
        };
        assert_eq!(ConflictReport::of_error(&other), None);
    }

    #[test]
    #[should_panic(expected = "is a script reason")]
    fn conflict_a_studio_report_refuses_a_script_reason() {
        ConflictReport::studio(
            ConflictReason::StudioDiffers,
            resource("studio_instance", "s:1"),
            "s",
            "p",
        );
    }

    #[test]
    #[should_panic(expected = "is not a script reason")]
    fn conflict_a_script_report_refuses_a_studio_reason() {
        ConflictReport::script(
            ConflictReason::NoBaseline,
            resource("file", "a"),
            "a",
            None,
            None,
        );
    }

    /// A `revision_moved` report of a write on an older revision (decision 0011 rule 10)
    /// round-trips, and a report from before `other_changed` existed still reads.
    #[test]
    fn conflict_a_revision_moved_report_with_other_changed_round_trips() {
        let report = ConflictReport::studio(
            ConflictReason::RevisionMoved,
            resource("studio_instance", "<studio-id-1>:RBX1"),
            "<studio-id-1>",
            "Workspace.Part",
        )
        .with_cause("properties_changed")
        .with_expected(Some(rev("studio:0123:1")))
        .with_current(Some(rev("studio:0123:3")))
        .with_properties(vec![PropertyConflict {
            property: "Size".into(),
            baseline: Some(json!({ "type": "Vector3", "x": 4, "y": 1, "z": 2 })),
            live: Some(json!({ "type": "Vector3", "x": 8, "y": 1, "z": 2 })),
            sent: None,
        }])
        .with_other_changed(vec!["Color".into()]);
        let details = report.to_details();
        assert_eq!(details["other_changed"], json!(["Color"]));
        assert_eq!(ConflictReport::from_details(&details).unwrap(), report);
        let mut older = details.clone();
        older.as_object_mut().unwrap().remove("other_changed");
        let back = ConflictReport::from_details(&older).unwrap();
        assert!(back.other_changed.is_empty());
    }

    #[test]
    fn conflict_reason_names_match_their_serde_names() {
        for reason in ConflictReason::ALL {
            assert_eq!(serde_json::to_value(reason).unwrap(), reason.as_str());
        }
    }
}
