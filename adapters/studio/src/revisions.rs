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

/// Why a write to a tracked instance can't start sending (see [`Revisions::begin_write`]).
#[derive(Debug, Clone, PartialEq)]
pub enum WriteBlocked {
    /// The instance has no baseline any more: it was dropped since the write looked.
    Forgotten,
    /// An earlier write to it has an unknown outcome (decision 0010 rule 9).
    InDoubt {
        /// The kept revision.
        revision: Revision,
        /// What the earlier write sent (boxed: it carries the error, and the refusals are rare).
        record: Box<InDoubt>,
    },
    /// Another write to it is still running, so its outcome isn't known yet.
    InFlight {
        /// The instance's current revision.
        revision: Revision,
        /// What that write is sending.
        properties: Vec<SentProperty>,
    },
    /// Its revision moved since the write looked.
    Moved {
        /// The instance's current revision.
        revision: Revision,
    },
}

/// A write's claim on an instance (see [`Revisions::begin_write`]).
#[derive(Debug)]
struct Claim {
    /// What the write is sending.
    sending: Vec<SentProperty>,
    /// Why the instance's baseline was dropped while the write held the claim, if it was.
    forgotten: Option<LostReason>,
}

/// Every revision and baseline one adapter tracks.
#[derive(Debug)]
pub struct Revisions {
    run: String,
    next: u64,
    tracked: HashMap<(String, InstanceKey), Tracked>,
    /// The instances a write is sending to now, with what it sends: at most one write per
    /// instance runs at a time (decision 0010 rule 9).
    in_flight: HashMap<(String, InstanceKey), Claim>,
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
            in_flight: HashMap::new(),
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
    /// new revision is issued. `None` if the instance has no baseline (it was dropped), or if it
    /// is in doubt: no write builds on a revision whose last write's outcome is unknown until a
    /// read settles it (decision 0010 rule 9), so the mark and the kept revision stay as they are.
    pub fn record_write(
        &mut self,
        studio_id: &str,
        key: &InstanceKey,
        written: Map<String, Value>,
    ) -> Option<Revision> {
        let slot = (studio_id.to_string(), key.clone());
        if self.tracked.get(&slot).is_none_or(|t| t.in_doubt.is_some()) {
            return None;
        }
        let revision = self.issue();
        let t = self.tracked.get_mut(&slot).expect("checked above");
        t.baseline.extend(written);
        t.revision = revision.clone();
        Some(revision)
    }

    /// Claims `key` for a write about to send `sending`, built on `revision`. Checked and
    /// claimed under one lock, so two writes to the same instance can't both pass: refused if
    /// the instance was forgotten, is in doubt, has another write in flight, or is no longer at
    /// `revision`. Call [`Revisions::end_write`] when the write has answered (after marking the
    /// instance in doubt, if it was cut off).
    pub fn begin_write(
        &mut self,
        studio_id: &str,
        key: &InstanceKey,
        revision: &Revision,
        sending: Vec<SentProperty>,
    ) -> Result<(), WriteBlocked> {
        let slot = (studio_id.to_string(), key.clone());
        let Some(t) = self.tracked.get(&slot) else {
            return Err(WriteBlocked::Forgotten);
        };
        if let Some(record) = &t.in_doubt {
            return Err(WriteBlocked::InDoubt {
                revision: t.revision.clone(),
                record: Box::new(record.clone()),
            });
        }
        if let Some(claim) = self.in_flight.get(&slot) {
            return Err(WriteBlocked::InFlight {
                revision: t.revision.clone(),
                properties: claim.sending.clone(),
            });
        }
        if t.revision != *revision {
            return Err(WriteBlocked::Moved {
                revision: t.revision.clone(),
            });
        }
        self.in_flight.insert(
            slot,
            Claim {
                sending,
                forgotten: None,
            },
        );
        Ok(())
    }

    /// Releases the claim [`Revisions::begin_write`] made.
    pub fn end_write(&mut self, studio_id: &str, key: &InstanceKey) {
        self.in_flight.remove(&(studio_id.to_string(), key.clone()));
    }

    /// Whether a write to `key` is in flight.
    pub fn write_in_flight(&self, studio_id: &str, key: &InstanceKey) -> bool {
        self.in_flight
            .contains_key(&(studio_id.to_string(), key.clone()))
    }

    /// What the write in flight to `key` is sending, if one is.
    pub fn in_flight(&self, studio_id: &str, key: &InstanceKey) -> Option<Vec<SentProperty>> {
        self.in_flight
            .get(&(studio_id.to_string(), key.clone()))
            .map(|claim| claim.sending.clone())
    }

    /// Drops `key`'s baseline for a write that hasn't claimed it (its check before sending found
    /// the instance replaced or its values changed), unless another write still needs it:
    /// refused, and nothing dropped, while the instance is in doubt (that write's record stays
    /// until a read settles it, decision 0010 rule 9) or another write holds its claim (its
    /// outcome isn't known yet). `Ok(false)` if it has no baseline.
    pub fn drop_unless_busy(
        &mut self,
        studio_id: &str,
        key: &InstanceKey,
    ) -> Result<bool, WriteBlocked> {
        let slot = (studio_id.to_string(), key.clone());
        let Some(t) = self.tracked.get(&slot) else {
            return Ok(false);
        };
        if let Some(record) = &t.in_doubt {
            return Err(WriteBlocked::InDoubt {
                revision: t.revision.clone(),
                record: Box::new(record.clone()),
            });
        }
        if let Some(claim) = self.in_flight.get(&slot) {
            return Err(WriteBlocked::InFlight {
                revision: t.revision.clone(),
                properties: claim.sending.clone(),
            });
        }
        Ok(self.drop_instance(studio_id, key))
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
    /// `instance_replaced`. Drops nothing else, so a write calls it only while it holds the
    /// instance's claim (then the instance isn't in doubt: [`Revisions::begin_write`] refused
    /// that); before claiming, a write goes through [`Revisions::drop_unless_busy`].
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

    /// Moves `tracked`'s in-doubt record, if any, to the lost list, and notes on a write's
    /// claim on it why its baseline went.
    fn lose(&mut self, studio_id: &str, key: &InstanceKey, tracked: Tracked, reason: LostReason) {
        if let Some(claim) = self
            .in_flight
            .get_mut(&(studio_id.to_string(), key.clone()))
        {
            claim.forgotten = Some(reason);
        }
        if let Some(record) = tracked.in_doubt {
            self.push_lost(studio_id, key, tracked.path, record, reason);
        }
    }

    /// Adds an entry to the lost list (only for an instance with a `uniqueId`, the only kind a
    /// write reaches), dropping the oldest when it is full.
    fn push_lost(
        &mut self,
        studio_id: &str,
        key: &InstanceKey,
        path: String,
        record: InDoubt,
        reason: LostReason,
    ) {
        let InstanceKey::UniqueId(uid) = key else {
            return;
        };
        if self.lost.len() >= LOST_CAP {
            self.lost.pop_front();
            self.lost_dropped += 1;
        }
        self.lost.push_back(Lost {
            studio_id: studio_id.to_string(),
            path,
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

    /// Marks `key` in doubt after a write that holds its claim was cut off (decision 0010 rule
    /// 9). If its baseline was dropped while the write ran (its Studio went away, or a read
    /// found another instance at the path), there is nothing to mark, so the record goes to the
    /// lost list instead (rule 11), with the reason the baseline went (noted on the claim;
    /// `instance_replaced` if no claim says), and that reason is returned: an unknown write is
    /// never forgotten. `None` when the instance was marked.
    pub fn mark_in_doubt_or_lose(
        &mut self,
        studio_id: &str,
        key: &InstanceKey,
        path: &str,
        record: InDoubt,
    ) -> Option<LostReason> {
        let slot = (studio_id.to_string(), key.clone());
        if let Some(t) = self.tracked.get_mut(&slot) {
            t.in_doubt = Some(record);
            return None;
        }
        let reason = self
            .in_flight
            .get(&slot)
            .and_then(|claim| claim.forgotten)
            .unwrap_or(LostReason::InstanceReplaced);
        self.push_lost(studio_id, key, path.to_string(), record, reason);
        Some(reason)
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

    fn record() -> InDoubt {
        InDoubt {
            operation: "studio.set_properties".into(),
            properties: vec![sent(0.5)],
            error: OperationError {
                code: betterstudio_protocol::ErrorCode::Timeout,
                message: "cut off".into(),
                retriable: false,
                resource: None,
                details: None,
            },
            since: SystemTime::now(),
            cut_off: Instant::now(),
        }
    }

    fn sent(t: f64) -> SentProperty {
        SentProperty {
            property: "Transparency".into(),
            sent: PropertyValue::Number(t),
            baseline: Some(json!(0.0)),
        }
    }

    #[test]
    fn a_write_to_an_instance_in_doubt_is_never_recorded() {
        let mut r = Revisions::new();
        let first = r.observe("s1", uid("a"), "p", "Part", props(0.0)).revision;
        assert!(r.mark_in_doubt("s1", &uid("a"), record()));
        assert_eq!(r.record_write("s1", &uid("a"), props(0.25)), None);
        let t = r.current("s1", &uid("a")).unwrap();
        assert_eq!(t.revision, first, "the kept revision stays");
        assert_eq!(t.baseline["Transparency"], json!(0.0));
        assert!(t.in_doubt.is_some(), "the mark stays");
    }

    #[test]
    fn only_one_write_per_instance_is_in_flight() {
        let mut r = Revisions::new();
        let rev = r.observe("s1", uid("a"), "p", "Part", props(0.0)).revision;
        r.observe("s1", uid("b"), "q", "Part", props(0.0));
        assert_eq!(
            r.begin_write("s1", &uid("a"), &rev, vec![sent(0.5)]),
            Ok(())
        );
        assert!(r.write_in_flight("s1", &uid("a")));
        assert_eq!(
            r.begin_write("s1", &uid("a"), &rev, vec![sent(0.25)]),
            Err(WriteBlocked::InFlight {
                revision: rev.clone(),
                properties: vec![sent(0.5)],
            })
        );
        // Another instance isn't held up.
        let b = r.current("s1", &uid("b")).unwrap().revision.clone();
        assert_eq!(r.begin_write("s1", &uid("b"), &b, vec![]), Ok(()));
        // Cut off: marked in doubt before the claim ends, so the next write finds the mark.
        assert!(r.mark_in_doubt("s1", &uid("a"), record()));
        r.end_write("s1", &uid("a"));
        assert!(!r.write_in_flight("s1", &uid("a")));
        assert!(matches!(
            r.begin_write("s1", &uid("a"), &rev, vec![]),
            Err(WriteBlocked::InDoubt { .. })
        ));
        // A read settles it; a write built on the old revision then finds it moved.
        let now = r.observe("s1", uid("a"), "p", "Part", props(0.5)).revision;
        assert_eq!(
            r.begin_write("s1", &uid("a"), &rev, vec![]),
            Err(WriteBlocked::Moved {
                revision: now.clone()
            })
        );
        assert_eq!(r.begin_write("s1", &uid("a"), &now, vec![]), Ok(()));
        assert_eq!(
            r.begin_write("s9", &uid("a"), &now, vec![]),
            Err(WriteBlocked::Forgotten)
        );
    }

    #[test]
    fn a_cut_off_write_whose_baseline_went_is_lost_not_forgotten() {
        // Re-review fix 3 (decision 0010 rules 9 and 11): the write held the claim while its
        // instance's baseline went, so there is nothing to mark in doubt; the record goes to the
        // lost list with the reason the baseline went.
        let mut r = Revisions::new();
        for (sid, gone) in [
            ("s1", LostReason::StudioGone),
            ("s2", LostReason::InstanceReplaced),
        ] {
            let rev = r.observe(sid, uid("a"), "p", "Part", props(0.0)).revision;
            r.begin_write(sid, &uid("a"), &rev, vec![sent(0.5)])
                .unwrap();
            let before = r.lost().count();
            match gone {
                LostReason::StudioGone => assert_eq!(r.drop_studio(sid), 1),
                LostReason::InstanceReplaced => assert!(!r.replaced(sid, &uid("a"))),
            }
            assert_eq!(r.lost().count(), before, "nothing was in doubt yet");
            assert_eq!(
                r.mark_in_doubt_or_lose(sid, &uid("a"), "p", record()),
                Some(gone)
            );
            r.end_write(sid, &uid("a"));
            let lost = r.lost().last().unwrap().clone();
            assert_eq!(lost.studio_id, sid);
            assert_eq!(lost.unique_id, "a");
            assert_eq!(lost.path, "p");
            assert_eq!(lost.reason, gone);
            assert_eq!(lost.record, record_like(&lost.record));
        }
        assert_eq!(r.lost().count(), 2);
        // With its baseline still there, the instance is marked and nothing is lost.
        let rev = r.observe("s3", uid("a"), "p", "Part", props(0.0)).revision;
        r.begin_write("s3", &uid("a"), &rev, vec![sent(0.5)])
            .unwrap();
        assert_eq!(
            r.mark_in_doubt_or_lose("s3", &uid("a"), "p", record()),
            None
        );
        assert!(r.current("s3", &uid("a")).unwrap().in_doubt.is_some());
        assert_eq!(r.lost().count(), 2);
    }

    /// [`record`] with `since` and `cut_off` taken from `other`, to compare the rest.
    fn record_like(other: &InDoubt) -> InDoubt {
        InDoubt {
            since: other.since,
            cut_off: other.cut_off,
            ..record()
        }
    }

    #[test]
    fn a_write_before_its_claim_never_drops_an_instance_another_write_needs() {
        // Re-review fix 2 (decision 0010 rule 9): while another write holds the claim, or the
        // instance is in doubt, a write's check before sending drops nothing and is refused.
        let mut r = Revisions::new();
        let rev = r.observe("s1", uid("a"), "p", "Part", props(0.0)).revision;
        r.begin_write("s1", &uid("a"), &rev, vec![sent(0.5)])
            .unwrap();
        assert_eq!(r.in_flight("s1", &uid("a")), Some(vec![sent(0.5)]));
        assert_eq!(
            r.drop_unless_busy("s1", &uid("a")),
            Err(WriteBlocked::InFlight {
                revision: rev.clone(),
                properties: vec![sent(0.5)],
            })
        );
        assert!(r.current("s1", &uid("a")).is_some(), "nothing dropped");
        // Cut off: in doubt and still claimed, then released; the record wins either way.
        assert!(r.mark_in_doubt("s1", &uid("a"), record()));
        for _ in 0..2 {
            assert!(matches!(
                r.drop_unless_busy("s1", &uid("a")),
                Err(WriteBlocked::InDoubt { ref revision, .. }) if *revision == rev
            ));
            r.end_write("s1", &uid("a"));
        }
        assert_eq!(r.in_flight("s1", &uid("a")), None);
        assert!(r.current("s1", &uid("a")).unwrap().in_doubt.is_some());
        assert_eq!(
            r.lost().count(),
            0,
            "the record never went to the lost list"
        );
        // Settled by a read, and with no write in flight, the drop goes ahead.
        r.observe("s1", uid("a"), "p", "Part", props(0.5));
        assert_eq!(r.drop_unless_busy("s1", &uid("a")), Ok(true));
        assert_eq!(r.drop_unless_busy("s1", &uid("a")), Ok(false));
        assert_eq!(r.lost().count(), 0);
    }
}
