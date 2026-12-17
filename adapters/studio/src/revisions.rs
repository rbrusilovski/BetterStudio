//! Revisions and property baselines, per `(studio_id, instance)` (decision 0001 rule 5, 0007
//! rule 9).
//!
//! A revision string is `studio:<run>:<n>`: `<run>` is a v4 UUID made when the adapter starts
//! (32 lowercase hex digits), and `<n>` a counter shared by every instance, so no string repeats
//! within a run or across runs, and nothing is persisted. Everything here lives in memory until
//! 1.8 decides what to keep.
//!
//! **In doubt** (decision 0010 rules 9–11, amending 0007 rules 3 and 9): a write whose outcome
//! became unknown after it was sent, and that no readback settled, doesn't drop the instance's
//! baseline and revision. It keeps them, marked with an [`InDoubt`] record of what the write
//! sent, until a read settles it. When the Studio goes away (0007 rule 6) its baselines are still
//! dropped, but each in-doubt record moves to the **lost** list ([`Lost`]), at most
//! [`LOST_CAP`] entries, so nobody believes those writes landed.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::time::{Instant, SystemTime};

use betterstudio_protocol::{OperationError, Revision};
use serde_json::{Map, Value};

use crate::luau::PropertyValue;

/// The most entries the lost list keeps; the oldest goes first (decision 0010 rule 11).
pub const LOST_CAP: usize = 100;

/// One property an in-doubt write sent.
#[derive(Debug, Clone, PartialEq)]
pub struct SentProperty {
    /// The property.
    pub property: String,
    /// The value the write sent.
    pub sent: PropertyValue,
    /// The baseline value it was checked against, in the sent value's JSON form, when there was
    /// one the adapter could compare.
    pub baseline: Option<Value>,
}

/// What a write whose outcome is unknown sent, and when (decision 0010 rule 9).
#[derive(Debug, Clone, PartialEq)]
pub struct InDoubt {
    /// The operation that sent it (`studio.set_properties`).
    pub operation: String,
    /// The properties still unsettled, with the values sent and their baselines.
    pub properties: Vec<SentProperty>,
    /// The error that made the outcome unknown.
    pub error: OperationError,
    /// When the write was cut off, for people.
    pub since: SystemTime,
    /// When the write was cut off, for the 5-second rule (decision 0010 rule 10).
    pub cut_off: Instant,
}

/// Why an in-doubt record moved to the lost list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LostReason {
    /// `studio_gone`: its Studio answered "not connected", the probe no longer listed it, or
    /// Studio's MCP server said no Studio is connected.
    StudioGone,
    /// `instance_replaced`: a read found another instance at the path.
    InstanceReplaced,
}

impl LostReason {
    /// The reason's name.
    pub fn name(self) -> &'static str {
        match self {
            LostReason::StudioGone => "studio_gone",
            LostReason::InstanceReplaced => "instance_replaced",
        }
    }
}

/// An in-doubt write whose Studio or instance went away (decision 0010 rule 11).
#[derive(Debug, Clone, PartialEq)]
pub struct Lost {
    /// The Studio it was sent to.
    pub studio_id: String,
    /// The path it was sent to.
    pub path: String,
    /// The instance's `uniqueId`.
    pub unique_id: String,
    /// What was sent.
    pub record: InDoubt,
    /// Why it is lost.
    pub reason: LostReason,
}

/// How the adapter names one instance within one Studio (0007 rule 8).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum InstanceKey {
    /// Its `uniqueId`, from `inspect_instance`.
    UniqueId(String),
    /// Path plus class, for an instance whose reply had no `uniqueId`. Readable, never written.
    PathClass {
        /// The instance's path.
        path: String,
        /// Its class.
        class: String,
    },
}

/// One tracked instance: its current revision and the property values it had then.
#[derive(Debug, Clone, PartialEq)]
pub struct Tracked {
    /// The instance's current revision.
    pub revision: Revision,
    /// Every property value from the last read or acknowledged write.
    pub baseline: Map<String, Value>,
    /// The path it was read at.
    pub path: String,
    /// Its class.
    pub class: String,
    /// Set while a write to it has an unknown outcome that no read has settled.
    pub in_doubt: Option<InDoubt>,
}

/// One tracked instance as [`Revisions::tracked`] summarises it, for reporting (`sync.status`,
/// decision 0008 rule 10). Every listed instance holds a baseline: a dropped one is forgotten.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackedSummary {
    /// The Studio it was read in.
    pub studio_id: String,
    /// How the adapter names it.
    pub key: InstanceKey,
    /// The path it was read at.
    pub path: String,
    /// Its class.
    pub class: String,
    /// Its current revision.
    pub revision: Revision,
    /// The names of the properties its baseline holds, sorted.
    pub baseline_properties: Vec<String>,
    /// Its in-doubt record, when a write to it has an unknown outcome.
    pub in_doubt: Option<InDoubt>,
}

/// What a read did to an instance's revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    /// The instance's revision after the read.
    pub revision: Revision,
    /// Whether a baseline existed and the read found other values (someone else changed it).
    pub changed_since_last_read: bool,
}

/// Every revision and baseline one adapter tracks.
#[derive(Debug)]
pub struct Revisions {
    run: String,
    next: u64,
    tracked: HashMap<(String, InstanceKey), Tracked>,
    lost: VecDeque<Lost>,
    /// How many lost entries were dropped because the list was full.
    lost_dropped: usize,
}

impl Default for Revisions {
    fn default() -> Self {
        Self::new()
    }
}

impl Revisions {
    /// A new run: a fresh run ID and nothing tracked.
    pub fn new() -> Self {
        Self {
            run: uuid::Uuid::new_v4().simple().to_string(),
            next: 1,
            tracked: HashMap::new(),
            lost: VecDeque::new(),
            lost_dropped: 0,
        }
    }

    /// This run's ID, the middle part of every revision it issues.
    pub fn run(&self) -> &str {
        &self.run
    }

    fn issue(&mut self) -> Revision {
        let n = self.next;
        self.next += 1;
        Revision::parse(format!("studio:{}:{n}", self.run)).expect("a revision string is valid")
    }

    /// Records a read of `key` in `studio_id` that found `properties`. A first read (or the
    /// first after the baseline was dropped) and a read that finds other values issue a new
    /// revision; a read that finds the same values keeps the current one. Clears an in-doubt
    /// mark: call it only for a read that settled it (or found none).
    pub fn observe(
        &mut self,
        studio_id: &str,
        key: InstanceKey,
        path: &str,
        class: &str,
        properties: Map<String, Value>,
    ) -> Observation {
        let slot = (studio_id.to_string(), key);
        if let Some(t) = self.tracked.get_mut(&slot)
            && t.baseline == properties
        {
            t.in_doubt = None;
            return Observation {
                revision: t.revision.clone(),
                changed_since_last_read: false,
            };
        }
        let changed = self.tracked.contains_key(&slot);
        let revision = self.issue();
        self.tracked.insert(
            slot,
            Tracked {
                revision: revision.clone(),
                baseline: properties,
                path: path.to_string(),
                class: class.to_string(),
                in_doubt: None,
            },
        );
        Observation {
            revision,
            changed_since_last_read: changed,
        }
    }

    /// Records an acknowledged write: `written` replaces those properties in the baseline and a
    /// new revision is issued. `None` if the instance has no baseline (it was dropped).
    pub fn record_write(
        &mut self,
        studio_id: &str,
        key: &InstanceKey,
        written: Map<String, Value>,
    ) -> Option<Revision> {
        let slot = (studio_id.to_string(), key.clone());
        if !self.tracked.contains_key(&slot) {
            return None;
        }
        let revision = self.issue();
        let t = self.tracked.get_mut(&slot).expect("checked above");
        t.baseline.extend(written);
        t.revision = revision.clone();
        Some(revision)
    }

    /// The tracked instance of `studio_id` read at `path`: the one read at exactly that path,
    /// else the only one whose path matches ignoring ASCII case (Studio's own path lookups ignore
    /// case). `None` if none is, or several are.
    pub fn find_path(&self, studio_id: &str, path: &str) -> Option<(InstanceKey, Tracked)> {
        let mut candidates: Vec<(&InstanceKey, &Tracked)> = self
            .tracked
            .iter()
            .filter(|((sid, _), t)| sid == studio_id && t.path.eq_ignore_ascii_case(path))
            .map(|((_, key), t)| (key, t))
            .collect();
        if let Some(exact) = candidates.iter().position(|(_, t)| t.path == path) {
            let (key, t) = candidates.swap_remove(exact);
            return Some((key.clone(), t.clone()));
        }
        match candidates.as_slice() {
            [(key, t)] => Some(((*key).clone(), (*t).clone())),
            _ => None,
        }
    }

    /// Replaces an instance's baseline without issuing a revision: after an acknowledged write,
    /// with what the independent readback found. `false` if it has no baseline.
    pub fn set_baseline(
        &mut self,
        studio_id: &str,
        key: &InstanceKey,
        properties: Map<String, Value>,
    ) -> bool {
        match self.tracked.get_mut(&(studio_id.to_string(), key.clone())) {
            Some(t) => {
                t.baseline = properties;
                true
            }
            None => false,
        }
    }

    /// The instance's current revision and baseline, if it has one.
    pub fn current(&self, studio_id: &str, key: &InstanceKey) -> Option<&Tracked> {
        self.tracked.get(&(studio_id.to_string(), key.clone()))
    }

    /// Drops one instance's baseline (a `stale_revision` that found the instance replaced or
    /// its values changed). An in-doubt record it held moves to the lost list as
    /// `instance_replaced`; no write reaches these drops while its instance is in doubt, since
    /// it is refused first.
    pub fn drop_instance(&mut self, studio_id: &str, key: &InstanceKey) -> bool {
        match self.tracked.remove(&(studio_id.to_string(), key.clone())) {
            Some(t) => {
                self.lose(studio_id, key, t, LostReason::InstanceReplaced);
                true
            }
            None => false,
        }
    }

    /// Drops every baseline of a `studio_id` the server says isn't connected (0007 rule 6);
    /// its in-doubt records move to the lost list as `studio_gone` (decision 0010 rule 11).
    /// Returns how many baselines were dropped.
    pub fn drop_studio(&mut self, studio_id: &str) -> usize {
        self.drop_where(|sid| sid == studio_id)
    }

    /// Drops every baseline whose `studio_id` isn't in `listed` (a probe's list), moving their
    /// in-doubt records to the lost list. Returns the dropped `studio_id`s.
    pub fn retain_studios(&mut self, listed: &BTreeSet<String>) -> BTreeSet<String> {
        let gone: BTreeSet<String> = self
            .tracked
            .keys()
            .map(|(sid, _)| sid.clone())
            .filter(|sid| !listed.contains(sid))
            .collect();
        self.drop_where(|sid| !listed.contains(sid));
        gone
    }

    fn drop_where(&mut self, gone: impl Fn(&str) -> bool) -> usize {
        let keys: Vec<(String, InstanceKey)> = self
            .tracked
            .keys()
            .filter(|(sid, _)| gone(sid))
            .cloned()
            .collect();
        for (sid, key) in &keys {
            if let Some(t) = self.tracked.remove(&(sid.clone(), key.clone())) {
                self.lose(sid, key, t, LostReason::StudioGone);
            }
        }
        keys.len()
    }

    /// Moves `tracked`'s in-doubt record, if any, to the lost list.
    fn lose(&mut self, studio_id: &str, key: &InstanceKey, tracked: Tracked, reason: LostReason) {
        let (Some(record), InstanceKey::UniqueId(uid)) = (tracked.in_doubt, key) else {
            return;
        };
        if self.lost.len() >= LOST_CAP {
            self.lost.pop_front();
            self.lost_dropped += 1;
        }
        self.lost.push_back(Lost {
            studio_id: studio_id.to_string(),
            path: tracked.path,
            unique_id: uid.clone(),
            record,
            reason,
        });
    }

    /// Marks a tracked instance in doubt (decision 0010 rule 9): its baseline and revision are
    /// kept, and no write may build on them until a read settles the record. `false` if it has
    /// no baseline.
    pub fn mark_in_doubt(&mut self, studio_id: &str, key: &InstanceKey, record: InDoubt) -> bool {
        match self.tracked.get_mut(&(studio_id.to_string(), key.clone())) {
            Some(t) => {
                t.in_doubt = Some(record);
                true
            }
            None => false,
        }
    }

    /// Keeps only the properties named in `unsettled` in `key`'s in-doubt record: a recovery
    /// readback settled the others (decision 0010 rule 13).
    pub fn narrow_in_doubt(&mut self, studio_id: &str, key: &InstanceKey, unsettled: &[String]) {
        if let Some(record) = self
            .tracked
            .get_mut(&(studio_id.to_string(), key.clone()))
            .and_then(|t| t.in_doubt.as_mut())
        {
            record
                .properties
                .retain(|p| unsettled.contains(&p.property));
        }
    }

    /// A read found another instance at the path of `key`: the old one is forgotten, and its
    /// in-doubt record, if any, moves to the lost list as `instance_replaced` (decision 0010
    /// rule 10). `true` if a record moved.
    pub fn replaced(&mut self, studio_id: &str, key: &InstanceKey) -> bool {
        let Some(t) = self.tracked.remove(&(studio_id.to_string(), key.clone())) else {
            return false;
        };
        let had = t.in_doubt.is_some();
        self.lose(studio_id, key, t, LostReason::InstanceReplaced);
        had
    }

    /// Takes the newest lost entry of `unique_id` in `studio_id`, if there is one: a read of the
    /// same instance in the same Studio settles it (decision 0010 rule 11). A new `studio_id`
    /// never matches.
    pub fn take_lost(&mut self, studio_id: &str, unique_id: &str) -> Option<Lost> {
        let at = self
            .lost
            .iter()
            .rposition(|l| l.studio_id == studio_id && l.unique_id == unique_id)?;
        self.lost.remove(at)
    }

    /// The lost list, oldest first.
    pub fn lost(&self) -> impl Iterator<Item = &Lost> {
        self.lost.iter()
    }

    /// How many lost entries were dropped because the list was full.
    pub fn lost_dropped(&self) -> usize {
        self.lost_dropped
    }

    /// Every tracked instance of `studio_id`, or of every Studio when `None`, sorted by Studio,
    /// path, then `uniqueId` (or class). Reads memory only.
    pub fn tracked(&self, studio_id: Option<&str>) -> Vec<TrackedSummary> {
        let mut listed: Vec<TrackedSummary> = self
            .tracked
            .iter()
            .filter(|((sid, _), _)| studio_id.is_none_or(|wanted| sid == wanted))
            .map(|((sid, key), t)| {
                let mut baseline_properties: Vec<String> = t.baseline.keys().cloned().collect();
                baseline_properties.sort();
                TrackedSummary {
                    studio_id: sid.clone(),
                    key: key.clone(),
                    path: t.path.clone(),
                    class: t.class.clone(),
                    revision: t.revision.clone(),
                    baseline_properties,
                    in_doubt: t.in_doubt.clone(),
                }
            })
            .collect();
        listed.sort_by(|a, b| {
            let tie = |s: &TrackedSummary| match &s.key {
                InstanceKey::UniqueId(id) => (0, id.clone()),
                InstanceKey::PathClass { class, .. } => (1, class.clone()),
            };
            (&a.studio_id, &a.path, tie(a)).cmp(&(&b.studio_id, &b.path, tie(b)))
        });
        listed
    }

    /// How many instances are tracked.
    pub fn len(&self) -> usize {
        self.tracked.len()
    }

    /// Whether nothing is tracked.
    pub fn is_empty(&self) -> bool {
        self.tracked.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn props(t: f64) -> Map<String, Value> {
        Map::from_iter([("Transparency".to_string(), json!(t))])
    }

    fn uid(s: &str) -> InstanceKey {
        InstanceKey::UniqueId(s.into())
    }

    #[test]
    fn revision_strings_have_the_decided_form() {
        let mut r = Revisions::new();
        let o = r.observe("s1", uid("a"), "Workspace.A", "Part", props(0.0));
        let s = o.revision.as_str();
        let parts: Vec<&str> = s.split(':').collect();
        assert_eq!(parts.len(), 3, "{s}");
        assert_eq!(parts[0], "studio");
        assert_eq!(parts[1], r.run());
        assert_eq!(parts[1].len(), 32);
        assert!(
            parts[1]
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_eq!(parts[2], "1");
        assert!(Revision::parse(s).is_ok());
    }

    #[test]
    fn same_values_keep_the_revision_and_new_values_move_it() {
        let mut r = Revisions::new();
        let first = r.observe("s1", uid("a"), "Workspace.A", "Part", props(0.0));
        assert!(!first.changed_since_last_read);
        let again = r.observe("s1", uid("a"), "Workspace.A", "Part", props(0.0));
        assert_eq!(again.revision, first.revision);
        assert!(!again.changed_since_last_read);
        let changed = r.observe("s1", uid("a"), "Workspace.A", "Part", props(0.5));
        assert_ne!(changed.revision, first.revision);
        assert!(changed.changed_since_last_read);
    }

    #[test]
    fn numbers_never_repeat_across_instances_or_after_a_drop() {
        let mut r = Revisions::new();
        let mut seen = std::collections::HashSet::new();
        for (sid, id) in [("s1", "a"), ("s1", "b"), ("s2", "a")] {
            assert!(seen.insert(r.observe(sid, uid(id), "p", "Part", props(0.0)).revision));
        }
        assert_eq!(r.drop_studio("s1"), 2);
        assert_eq!(r.len(), 1);
        let back = r.observe("s1", uid("a"), "p", "Part", props(0.0));
        assert!(
            seen.insert(back.revision),
            "a re-read after a drop gets a new revision"
        );
        assert!(!back.changed_since_last_read, "no baseline to compare with");
    }

    #[test]
    fn retain_studios_drops_unlisted_ones() {
        let mut r = Revisions::new();
        r.observe("s1", uid("a"), "p", "Part", props(0.0));
        r.observe("s2", uid("a"), "p", "Part", props(0.0));
        let gone = r.retain_studios(&BTreeSet::from(["s2".to_string()]));
        assert_eq!(gone, BTreeSet::from(["s1".to_string()]));
        assert!(r.current("s1", &uid("a")).is_none());
        assert!(r.current("s2", &uid("a")).is_some());
    }

    #[test]
    fn two_runs_never_issue_the_same_revision() {
        let mut a = Revisions::new();
        let mut b = Revisions::new();
        assert_ne!(a.run(), b.run());
        let ra = a.observe("s1", uid("a"), "p", "Part", props(0.0)).revision;
        let rb = b.observe("s1", uid("a"), "p", "Part", props(0.0)).revision;
        assert_ne!(ra, rb);
    }

    #[test]
    fn instances_are_found_by_the_path_they_were_read_at() {
        let mut r = Revisions::new();
        r.observe("s1", uid("a"), "Workspace.A", "Part", props(0.0));
        r.observe("s1", uid("b"), "Workspace.B", "Part", props(0.0));
        r.observe("s2", uid("c"), "Workspace.A", "Part", props(0.0));
        assert_eq!(r.find_path("s1", "Workspace.A").unwrap().0, uid("a"));
        assert_eq!(r.find_path("s1", "workspace.b").unwrap().0, uid("b"));
        assert_eq!(r.find_path("s2", "Workspace.A").unwrap().0, uid("c"));
        assert!(r.find_path("s1", "Workspace.C").is_none());
        // Two instances whose paths differ only in case: only the exact one is found.
        r.observe("s1", uid("d"), "Workspace.a", "Part", props(0.0));
        assert_eq!(r.find_path("s1", "Workspace.a").unwrap().0, uid("d"));
        assert!(r.find_path("s1", "WORKSPACE.A").is_none());
        assert!(r.set_baseline("s1", &uid("a"), props(0.75)));
        assert_eq!(
            r.current("s1", &uid("a")).unwrap().baseline["Transparency"],
            json!(0.75)
        );
        assert!(!r.set_baseline("s9", &uid("a"), props(0.0)));
    }

    #[test]
    fn tracked_lists_one_studio_or_all_sorted_with_current_revisions() {
        let mut r = Revisions::new();
        assert!(r.tracked(None).is_empty());
        r.observe("s2", uid("z"), "Workspace.A", "Part", props(0.0));
        let b = r.observe("s1", uid("b"), "Workspace.B", "Part", props(0.0));
        r.observe("s1", uid("a"), "Workspace.A", "Part", props(0.0));
        let written = r.record_write("s1", &uid("b"), props(0.5)).unwrap();
        assert_ne!(written, b.revision);

        let s1 = r.tracked(Some("s1"));
        let paths: Vec<&str> = s1.iter().map(|t| t.path.as_str()).collect();
        assert_eq!(paths, ["Workspace.A", "Workspace.B"]);
        assert_eq!(s1[1].key, uid("b"));
        assert_eq!(
            s1[1].revision, written,
            "the write's revision, not the read's"
        );
        assert_eq!(s1[1].baseline_properties, ["Transparency"]);
        assert_eq!(s1[1].class, "Part");

        let all = r.tracked(None);
        let all: Vec<&str> = all.iter().map(|t| t.studio_id.as_str()).collect();
        assert_eq!(all, ["s1", "s1", "s2"]);
        assert!(r.tracked(Some("s9")).is_empty());
        // Reading the list changes nothing.
        assert_eq!(r.len(), 3);
        assert_eq!(r.current("s1", &uid("b")).unwrap().revision, written);
    }

    #[test]
    fn a_write_moves_the_revision_and_updates_the_baseline() {
        let mut r = Revisions::new();
        let first = r.observe("s1", uid("a"), "p", "Part", props(0.0)).revision;
        let after = r.record_write("s1", &uid("a"), props(0.25)).unwrap();
        assert_ne!(after, first);
        let t = r.current("s1", &uid("a")).unwrap();
        assert_eq!(t.revision, after);
        assert_eq!(t.baseline["Transparency"], json!(0.25));
        assert!(r.drop_instance("s1", &uid("a")));
        assert_eq!(r.record_write("s1", &uid("a"), props(0.5)), None);
    }
}
