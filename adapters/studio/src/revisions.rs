//! Revisions and property baselines, per `(studio_id, instance)` (decision 0001 rule 5, 0007
//! rule 9).
//!
//! A revision string is `studio:<run>:<n>`: `<run>` is a v4 UUID made when the adapter starts
//! (32 lowercase hex digits), and `<n>` a counter shared by every instance, so no string repeats
//! within a run or across runs. Everything here lives in memory only, and a restart forgets it: an
//! evidence record keeps a changed object's revision only as data, which nothing loads back
//! (decision 0012 rule 13).
//!
//! **In doubt** (decision 0010 rules 9–11, amending 0007 rules 3 and 9): a write whose outcome
//! became unknown after it was sent, and that no readback settled, doesn't drop the instance's
//! baseline and revision. It keeps them, marked with an [`InDoubt`] record of what the write
//! sent, until a read settles it. When the Studio goes away (0007 rule 6) its baselines are still
//! dropped, but each in-doubt record moves to the **lost** list ([`Lost`]), at most
//! [`LOST_CAP`] entries, so nobody believes those writes landed.
//!
//! **Revision history** (decision 0011 rules 1–3, amending 0007 rule 9): each tracked instance
//! keeps its last [`HISTORY_PER_INSTANCE`] `(revision, property map)` entries, the current one (its
//! baseline) newest, within [`HISTORY_BYTES`] of kept maps across the adapter, each map counted as
//! its compact JSON length when it is added. Over the cap, the oldest entries across every instance
//! go first, by the order their revisions were issued; an instance's current entry never goes. Only
//! entries that can go are in the eviction order, so a cap check with nothing to evict costs
//! nothing however many instances are tracked, and the current entry shares its map with the
//! instance's baseline (one [`Arc`], not two copies). A history is dropped exactly when its
//! baseline is, on every drop path, and lives in memory only. Maps are compared with the one diff
//! helper ([`crate::diff::diff`]).
//!
//! **Overtaken looks** (decision 0014 rule 3): everything that is recorded is counted, so a read
//! (or an edit's readback) that took a [`Revisions::mark`] before it called Studio can tell whether
//! something newer than what it saw was recorded meanwhile ([`Revisions::newer`]).

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use betterstudio_protocol::{OperationError, Revision};
use serde_json::{Map, Value};

use crate::diff::{self, Changed};
use crate::luau::PropertyValue;

/// The most entries the lost list keeps; the oldest goes first (decision 0010 rule 11).
pub const LOST_CAP: usize = 100;

/// The most revision-history entries one instance keeps, its current one included (decision
/// 0011 rule 2).
pub const HISTORY_PER_INSTANCE: usize = 16;

/// The most bytes of kept property maps across the adapter, each counted as its compact JSON
/// length when it was added (decision 0011 rule 2): 32 MiB.
pub const HISTORY_BYTES: usize = 32 * 1024 * 1024;

/// One kept `(revision, property map)` entry of an instance's history.
#[derive(Debug, Clone)]
struct Entry {
    revision: Revision,
    /// The revision's number, the order revisions were issued in.
    seq: u64,
    map: Arc<Map<String, Value>>,
    /// The map's compact JSON length when it was added.
    bytes: usize,
}

/// A tracked instance's place in [`Revisions`]: its Studio and key.
type Slot = (String, InstanceKey);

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
    /// Every property value from the last read or acknowledged write: the same map as the
    /// newest entry of the instance's revision history (decision 0011 rule 1), shared.
    pub baseline: Arc<Map<String, Value>>,
    /// The path it was read at.
    pub path: String,
    /// Its class.
    pub class: String,
    /// Set while a write to it has an unknown outcome that no read has settled.
    pub in_doubt: Option<InDoubt>,
    /// The count of recordings when its baseline or its path last changed, or it was last left in
    /// doubt.
    changed_at: u64,
    /// The count of recordings when a look last found exactly what is recorded.
    confirmed_at: u64,
}

impl Tracked {
    fn recorded_at(&self) -> u64 {
        self.changed_at.max(self.confirmed_at)
    }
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
    /// Each tracked instance's revision history, oldest first; the newest entry is its current
    /// revision and baseline (decision 0011 rule 1).
    histories: HashMap<Slot, VecDeque<Entry>>,
    /// Every kept history entry that can be evicted, by its revision's number, for evicting the
    /// oldest first. An instance's newest (current) entry is never here: it goes in when a newer
    /// one is pushed, so a cap check with nothing evictable stops at once.
    order: BTreeMap<u64, Slot>,
    /// The bytes every kept history entry was counted as.
    history_bytes: usize,
    /// The cap on `history_bytes` ([`HISTORY_BYTES`]; smaller in tests).
    history_cap: usize,
    /// How many times anything about any instance was recorded: other values, another path, a look
    /// that found what was recorded already, or a write left in doubt.
    recordings: u64,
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
            histories: HashMap::new(),
            order: BTreeMap::new(),
            history_bytes: 0,
            history_cap: HISTORY_BYTES,
            recordings: 0,
        }
    }

    /// Where the count of recordings stands: take it before calling Studio, and [`Self::newer`]
    /// tells whether what the call saw may be out of date.
    pub fn mark(&self) -> u64 {
        self.recordings
    }

    /// What was recorded since `mark` that makes a look from then the older one. The look found
    /// `key` at `path` in `studio_id`, with `properties`. Newer is a change to that instance;
    /// another instance at that path; and a look that found what was recorded already, if this one
    /// found something else. The last of them, with what is recorded of it now.
    pub fn newer(
        &self,
        studio_id: &str,
        key: &InstanceKey,
        path: &str,
        properties: &Map<String, Value>,
        mark: u64,
    ) -> Option<(InstanceKey, Tracked)> {
        let newer = |other: &InstanceKey, t: &Tracked| {
            if other != key {
                return t.path == path && t.recorded_at() > mark;
            }
            let differs = || !diff::diff(&t.baseline, properties).is_empty();
            t.changed_at > mark || t.confirmed_at > mark && differs()
        };
        let all = self.tracked.iter();
        all.filter(|((sid, other), t)| sid == studio_id && newer(other, t))
            .max_by_key(|(_, t)| t.recorded_at())
            .map(|((_, other), t)| (other.clone(), t.clone()))
    }

    /// Whether anything about `key` in `studio_id` was recorded since `mark`.
    pub fn recorded_since(&self, studio_id: &str, key: &InstanceKey, mark: u64) -> bool {
        self.current(studio_id, key)
            .is_some_and(|t| t.recorded_at() > mark)
    }

    /// Counts one more recording, and returns the count.
    fn count(&mut self) -> u64 {
        self.recordings += 1;
        self.recordings
    }

    /// This run's ID, the middle part of every revision it issues.
    pub fn run(&self) -> &str {
        &self.run
    }

    fn issue(&mut self) -> (Revision, u64) {
        let n = self.next;
        self.next += 1;
        let revision = Revision::parse(format!("studio:{}:{n}", self.run))
            .expect("a revision string is valid");
        (revision, n)
    }

    /// Adds `map` as the newest entry of `slot`'s history, for a revision just issued, then
    /// keeps the per-instance and the byte caps (decision 0011 rules 1 and 2). The entry that
    /// was newest becomes evictable; the new one, the current, never is.
    fn push_history(
        &mut self,
        slot: &Slot,
        revision: Revision,
        seq: u64,
        map: Arc<Map<String, Value>>,
    ) {
        let bytes = map_bytes(&map);
        let history = self.histories.entry(slot.clone()).or_default();
        if let Some(was_current) = history.back() {
            self.order.insert(was_current.seq, slot.clone());
        }
        history.push_back(Entry {
            revision,
            seq,
            map,
            bytes,
        });
        self.history_bytes += bytes;
        if history.len() > HISTORY_PER_INSTANCE
            && let Some(old) = history.pop_front()
        {
            self.order.remove(&old.seq);
            self.history_bytes -= old.bytes;
        }
        self.keep_history_cap();
    }

    /// Replaces the newest entry's map of `slot`'s history (its baseline replaced without a new
    /// revision, decision 0011 rule 1), counting it again.
    fn replace_newest(&mut self, slot: &Slot, map: Arc<Map<String, Value>>) {
        let Some(newest) = self.histories.get_mut(slot).and_then(VecDeque::back_mut) else {
            return;
        };
        let bytes = map_bytes(&map);
        self.history_bytes = self.history_bytes - newest.bytes + bytes;
        newest.bytes = bytes;
        newest.map = map;
        self.keep_history_cap();
    }

    /// Evicts the oldest history entries across every instance, never an instance's current
    /// one, until the kept bytes fit the cap again (decision 0011 rule 2).
    ///
    /// `order` holds only evictable entries, so each step takes its first one, and a check with
    /// nothing evictable stops at once.
    fn keep_history_cap(&mut self) {
        while self.history_bytes > self.history_cap {
            // An instance's entries are in issue order, so its oldest evictable entry is the
            // front of its history.
            let Some((seq, slot)) = self.order.pop_first() else {
                return;
            };
            let old = self
                .histories
                .get_mut(&slot)
                .and_then(VecDeque::pop_front)
                .expect("an entry the order lists");
            debug_assert_eq!(old.seq, seq, "the order's oldest is its history's front");
            self.history_bytes -= old.bytes;
        }
    }

    /// Drops `slot`'s whole history, with its baseline (decision 0011 rule 3).
    fn drop_history(&mut self, slot: &Slot) {
        if let Some(history) = self.histories.remove(slot) {
            for entry in history {
                self.order.remove(&entry.seq);
                self.history_bytes -= entry.bytes;
            }
        }
    }

    /// Removes `slot`'s baseline and its history together: every drop path goes through here,
    /// so a history never outlives its baseline.
    fn untrack(&mut self, slot: &Slot) -> Option<Tracked> {
        self.drop_history(slot);
        self.tracked.remove(slot)
    }

    /// The property map `revision` had, if it is still in the history of `key` in `studio_id`.
    pub fn map_at(
        &self,
        studio_id: &str,
        key: &InstanceKey,
        revision: &Revision,
    ) -> Option<&Map<String, Value>> {
        self.histories
            .get(&(studio_id.to_string(), key.clone()))?
            .iter()
            .find(|e| e.revision == *revision)
            .map(|e| e.map.as_ref())
    }

    /// The properties of `key` in `studio_id` that changed between `revision` and its current
    /// revision (decision 0011 rules 4 and 6). `None` if `revision` isn't in its history:
    /// evicted, issued before a dropped baseline, another instance's or another run's.
    pub fn changed_since(
        &self,
        studio_id: &str,
        key: &InstanceKey,
        revision: &Revision,
    ) -> Option<Changed> {
        let then = self.map_at(studio_id, key, revision)?;
        let now = &self.current(studio_id, key)?.baseline;
        Some(diff::diff(then, now))
    }

    /// The revisions in the history of `key` in `studio_id`, oldest first.
    pub fn history(&self, studio_id: &str, key: &InstanceKey) -> Vec<Revision> {
        self.histories
            .get(&(studio_id.to_string(), key.clone()))
            .map(|h| h.iter().map(|e| e.revision.clone()).collect())
            .unwrap_or_default()
    }

    /// The bytes every kept history entry was counted as.
    pub fn history_bytes(&self) -> usize {
        self.history_bytes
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
        let recorded = self.count();
        if let Some(t) = self.tracked.get_mut(&slot)
            && diff::diff(&t.baseline, &properties).is_empty()
        {
            // The same values (by the diff helper's comparison): the revision and its map stay.
            t.confirmed_at = recorded;
            t.in_doubt = None;
            return Observation {
                revision: t.revision.clone(),
                changed_since_last_read: false,
            };
        }
        let changed = self.tracked.contains_key(&slot);
        if !changed {
            // A first read, or the first after a drop, starts a new history.
            self.drop_history(&slot);
        }
        let (revision, seq) = self.issue();
        let baseline = Arc::new(properties);
        self.push_history(&slot, revision.clone(), seq, Arc::clone(&baseline));
        self.tracked.insert(
            slot,
            Tracked {
                revision: revision.clone(),
                baseline,
                path: path.to_string(),
                class: class.to_string(),
                in_doubt: None,
                changed_at: recorded,
                confirmed_at: recorded,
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
        let (revision, seq) = self.issue();
        let changed_at = self.count();
        let t = self.tracked.get_mut(&slot).expect("checked above");
        let mut map = Map::clone(&t.baseline);
        map.extend(written);
        let map = Arc::new(map);
        t.changed_at = changed_at;
        t.baseline = Arc::clone(&map);
        t.revision = revision.clone();
        self.push_history(&slot, revision.clone(), seq, map);
        Some(revision)
    }

    /// Records an **observed revision** for a write (decision 0011 rule 9, amending 0007 rule
    /// 9): the check before sending found `live` at other values than the baseline, so `live`
    /// becomes the baseline of a new revision and the newest history entry. Only while the
    /// instance is still at `looked` (the revision the write looked at when it sent the check),
    /// isn't in doubt and has no write in flight; `None` otherwise, and nothing changes. Call it
    /// under the same hold of the lock as [`Revisions::begin_write`].
    pub fn observe_for_write(
        &mut self,
        studio_id: &str,
        key: &InstanceKey,
        looked: &Revision,
        live: Map<String, Value>,
    ) -> Option<Revision> {
        let slot = (studio_id.to_string(), key.clone());
        let t = self.tracked.get(&slot)?;
        if t.revision != *looked || t.in_doubt.is_some() || self.in_flight.contains_key(&slot) {
            return None;
        }
        let (revision, seq) = self.issue();
        let changed_at = self.count();
        let live = Arc::new(live);
        self.push_history(&slot, revision.clone(), seq, Arc::clone(&live));
        let t = self.tracked.get_mut(&slot).expect("checked above");
        t.changed_at = changed_at;
        t.baseline = live;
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
        let current = self.check_claim(studio_id, key)?;
        if current != *revision {
            return Err(WriteBlocked::Moved { revision: current });
        }
        let slot = (studio_id.to_string(), key.clone());
        self.in_flight.insert(
            slot,
            Claim {
                sending,
                forgotten: None,
            },
        );
        Ok(())
    }

    /// Whether a write could claim `key` now: its current revision, or why not (forgotten, in
    /// doubt, or another write in flight; decision 0010 rule 9). Claims nothing.
    pub fn check_claim(
        &self,
        studio_id: &str,
        key: &InstanceKey,
    ) -> Result<Revision, WriteBlocked> {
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
        Ok(t.revision.clone())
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

    /// [`Revisions::drop_unless_busy`] for a write whose check before sending found the
    /// instance replaced or a written property changed, which drops the baseline (and its
    /// history) only if the instance is still at `looked`, the revision the write looked at
    /// (decision 0011 rule 9). If another write moved it meanwhile, nothing is dropped:
    /// [`WriteBlocked::Moved`] with the current revision. Nor is anything when a look was recorded
    /// since `mark`, from before that check: it is the newer one (decision 0014 rule 3).
    pub fn drop_if_still_at(
        &mut self,
        studio_id: &str,
        key: &InstanceKey,
        looked: &Revision,
        mark: u64,
    ) -> Result<bool, WriteBlocked> {
        if let Some(t) = self.tracked.get(&(studio_id.to_string(), key.clone()))
            && t.in_doubt.is_none()
            && !self.write_in_flight(studio_id, key)
        {
            if t.revision != *looked {
                return Err(WriteBlocked::Moved {
                    revision: t.revision.clone(),
                });
            }
            if t.recorded_at() > mark {
                return Ok(false);
            }
        }
        self.drop_unless_busy(studio_id, key)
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
        let slot = (studio_id.to_string(), key.clone());
        let changed_at = self.count();
        match self.tracked.get_mut(&slot) {
            Some(t) => {
                let map = Arc::new(properties);
                t.changed_at = changed_at;
                t.baseline = Arc::clone(&map);
                self.replace_newest(&slot, map);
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
        match self.untrack(&(studio_id.to_string(), key.clone())) {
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

    /// Drops every baseline whose `studio_id` isn't `open` (as a probe's list says), moving their
    /// in-doubt records to the lost list. Returns the dropped `studio_id`s.
    pub fn retain_studios(&mut self, open: impl Fn(&str) -> bool) -> BTreeSet<String> {
        let gone: BTreeSet<String> = self
            .tracked
            .keys()
            .map(|(sid, _)| sid.clone())
            .filter(|sid| !open(sid))
            .collect();
        self.drop_where(|sid| gone.contains(sid));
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
            if let Some(t) = self.untrack(&(sid.clone(), key.clone())) {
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

    /// Puts an import whose outcome nothing can settle any more on the lost list (decision 0018
    /// rule 4). It sent no properties; `run` is its key.
    pub(crate) fn lose_import(&mut self, studio_id: &str, run: &str, path: &str, record: InDoubt) {
        let key = InstanceKey::UniqueId(run.to_string());
        let reason = LostReason::StudioGone;
        self.push_lost(studio_id, &key, path.to_string(), record, reason);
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
        let changed_at = self.count();
        match self.tracked.get_mut(&(studio_id.to_string(), key.clone())) {
            Some(t) => {
                t.in_doubt = Some(record);
                t.changed_at = changed_at;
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
        let changed_at = self.count();
        if let Some(t) = self.tracked.get_mut(&slot) {
            t.in_doubt = Some(record);
            t.changed_at = changed_at;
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

    /// Everything that a cut-off write of `key` sent was found in Studio, so its record goes: from
    /// the instance, or from the lost list if the instance was forgotten meanwhile.
    pub fn settle(&mut self, studio_id: &str, key: &InstanceKey) {
        if let Some(t) = self.tracked.get_mut(&(studio_id.to_string(), key.clone())) {
            t.in_doubt = None;
        }
        if let InstanceKey::UniqueId(uid) = key {
            self.take_lost(studio_id, uid);
        }
    }

    /// Notes that a read found `key` at `path`. That is where it is now, and any other instance
    /// last found at exactly that path was replaced or has moved away, so it is forgotten, its
    /// history too (decision 0011 rule 3): kept, it could be what [`Revisions::find_path`] finds
    /// there. `true` if one of those was in doubt.
    pub fn found_at(&mut self, studio_id: &str, key: &InstanceKey, path: &str) -> bool {
        let recorded = self.count();
        if let Some(t) = self.tracked.get_mut(&(studio_id.to_string(), key.clone()))
            && t.path != path
        {
            t.path = path.to_string();
            t.changed_at = recorded;
        }
        let others: Vec<InstanceKey> = self
            .tracked
            .iter()
            .filter(|((sid, other), t)| sid == studio_id && other != key && t.path == path)
            .map(|((_, other), _)| other.clone())
            .collect();
        let mut in_doubt = false;
        for other in others {
            in_doubt |= self.replaced(studio_id, &other);
        }
        in_doubt
    }

    /// Another instance is at the path of `key` now: the old one is forgotten, and its in-doubt
    /// record, if any, moves to the lost list as `instance_replaced` (decision 0010 rule 10).
    /// `true` if a record moved.
    fn replaced(&mut self, studio_id: &str, key: &InstanceKey) -> bool {
        let Some(t) = self.untrack(&(studio_id.to_string(), key.clone())) else {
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

/// A property map's compact JSON length, as the history's byte cap counts it.
fn map_bytes(map: &Map<String, Value>) -> usize {
    serde_json::to_vec(map)
        .expect("a property map serialises")
        .len()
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
        let gone = r.retain_studios(|sid| sid == "s2");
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

    // Decision 0011 rule 3: a path names one instance, and an instance is where it was last found.
    #[test]
    fn an_instance_found_at_a_path_takes_the_place_of_any_other() {
        let mut r = Revisions::new();
        r.observe("s1", uid("a"), "Workspace.A", "Part", props(0.0));
        r.observe("s1", uid("b"), "Workspace.B", "Part", props(0.0));
        r.observe("s1", uid("c"), "Workspace.a", "Part", props(0.0));
        r.observe("s2", uid("a"), "Workspace.A", "Part", props(0.0));
        // `b` moved to where `a` was.
        assert!(!r.found_at("s1", &uid("b"), "Workspace.A"));
        assert_eq!(r.find_path("s1", "Workspace.A").unwrap().0, uid("b"));
        assert!(r.find_path("s1", "Workspace.B").is_none());
        assert!(r.current("s1", &uid("a")).is_none());
        assert!(r.history("s1", &uid("a")).is_empty());
        // A path that differs in case is another one, and so is the same path in another Studio.
        assert!(r.current("s1", &uid("c")).is_some());
        assert!(r.current("s2", &uid("a")).is_some());
        // Nobody can settle the write of one in doubt any more.
        assert!(r.mark_in_doubt("s1", &uid("b"), record()));
        assert!(r.found_at("s1", &uid("d"), "Workspace.A"));
        assert_eq!(r.lost().count(), 1);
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

    /// A map of one property whose value has the same length for every `i` below 1000.
    fn named(i: usize) -> Map<String, Value> {
        Map::from_iter([("Name".to_string(), json!(format!("v{i:03}")))])
    }

    /// Records `n` revisions of `key` in `sid`, each with another [`named`] map.
    fn revisions_of(r: &mut Revisions, sid: &str, key: &str, n: usize) -> Vec<Revision> {
        (0..n)
            .map(|i| r.observe(sid, uid(key), "p", "Part", named(i)).revision)
            .collect()
    }

    #[test]
    fn history_keeps_sixteen_entries_and_the_seventeenth_evicts_the_oldest() {
        let mut r = Revisions::new();
        let revs = revisions_of(&mut r, "s1", "a", 16);
        assert_eq!(r.history("s1", &uid("a")), revs);
        assert!(r.changed_since("s1", &uid("a"), &revs[0]).is_some());
        let seventeenth = revisions_of(&mut r, "s1", "a", 17).pop().unwrap();
        let kept = r.history("s1", &uid("a"));
        assert_eq!(kept.len(), HISTORY_PER_INSTANCE);
        assert_eq!(kept.last(), Some(&seventeenth));
        assert_eq!(r.changed_since("s1", &uid("a"), &revs[0]), None, "aged out");
        let kept_bytes: usize = kept
            .iter()
            .map(|rev| map_bytes(r.map_at("s1", &uid("a"), rev).unwrap()))
            .sum();
        assert_eq!(
            r.history_bytes(),
            kept_bytes,
            "the count follows the kept entries"
        );
    }

    #[test]
    fn history_changed_since_names_what_changed_and_none_for_an_unknown_revision() {
        let mut r = Revisions::new();
        let first = r.observe("s1", uid("a"), "p", "Part", props(0.0)).revision;
        let mut two = props(0.0);
        two.insert("Color".into(), json!("1, 0, 0"));
        r.observe("s1", uid("a"), "p", "Part", two);
        let changed = r.changed_since("s1", &uid("a"), &first).unwrap();
        assert_eq!(changed.names(), ["Color"]);
        assert_eq!(changed.properties[0].before, None);
        assert_eq!(changed.properties[0].after, Some(json!("1, 0, 0")));
        let now = r.current("s1", &uid("a")).unwrap().revision.clone();
        assert!(r.changed_since("s1", &uid("a"), &now).unwrap().is_empty());
        // Another instance's revision, or one never issued, isn't in this history.
        let b = r.observe("s1", uid("b"), "q", "Part", props(0.0)).revision;
        assert_eq!(r.changed_since("s1", &uid("a"), &b), None);
        let never = Revision::parse(format!("studio:{}:999", r.run())).unwrap();
        assert_eq!(r.changed_since("s1", &uid("a"), &never), None);
    }

    #[test]
    fn history_byte_cap_evicts_across_instances_oldest_first_never_the_current_entry() {
        let mut r = Revisions::new();
        let one = map_bytes(&named(0));
        r.history_cap = one * 5;
        let a = revisions_of(&mut r, "s1", "a", 3); // entries 1, 2, 3
        let b = revisions_of(&mut r, "s2", "b", 2); // entries 4, 5
        assert_eq!(r.history_bytes(), one * 5);
        assert_eq!(r.history("s1", &uid("a")), a);
        // A sixth entry evicts the oldest across instances: a's first.
        let c = r.observe("s1", uid("c"), "p", "Part", named(0)).revision;
        assert_eq!(r.history("s1", &uid("a")), a[1..]);
        assert_eq!(r.history("s2", &uid("b")), b);
        assert_eq!(r.history("s1", &uid("c")), std::slice::from_ref(&c));
        assert!(r.history_bytes() <= one * 5);
        // Four more on b: a's second goes, then b's own oldest; a's and c's only entries are
        // current and never go.
        revisions_of(&mut r, "s2", "b", 4);
        assert_eq!(
            r.history("s1", &uid("a")),
            [a[2].clone()],
            "a keeps its current"
        );
        assert_eq!(r.history("s1", &uid("c")), [c]);
        assert!(r.history_bytes() <= one * 5);
        // A single map larger than the cap still serves as a baseline, with no older entries.
        let mut big = Map::new();
        big.insert("Name".into(), json!("x".repeat(one * 10)));
        let huge = r.observe("s3", uid("d"), "p", "Part", big).revision;
        assert_eq!(r.history("s3", &uid("d")), [huge]);
        for (sid, key) in [("s1", "a"), ("s1", "c"), ("s2", "b")] {
            assert_eq!(
                r.history(sid, &uid(key)).len(),
                1,
                "{key} keeps only its current"
            );
        }
    }

    /// The eviction order holds exactly the entries that can go: every kept entry but each
    /// instance's current one.
    fn assert_order_holds_only_evictable(r: &Revisions) {
        let mut evictable = BTreeMap::new();
        for (slot, history) in &r.histories {
            for entry in history.iter().take(history.len() - 1) {
                evictable.insert(entry.seq, slot.clone());
            }
        }
        assert_eq!(r.order, evictable);
    }

    #[test]
    fn history_cap_check_with_only_current_entries_has_nothing_to_walk() {
        let mut r = Revisions::new();
        r.history_cap = map_bytes(&named(0));
        // Many instances, each with only its current entry: far over the cap, nothing evictable.
        for i in 0..200 {
            r.observe("s1", uid(&format!("i{i}")), "p", "Part", named(i));
        }
        assert!(r.order.is_empty(), "current entries are never in the order");
        assert!(r.history_bytes() > r.history_cap);
        // A write and a replaced baseline keep it that way: the cap check finds no entry to
        // look at and stops.
        r.record_write("s1", &uid("i0"), named(999)).unwrap();
        assert_order_holds_only_evictable(&r);
        r.keep_history_cap();
        assert!(r.order.is_empty());
        assert_eq!(r.history("s1", &uid("i0")).len(), 1);
        assert!(r.set_baseline("s1", &uid("i1"), named(7)));
        assert!(r.order.is_empty());
        // The baseline and the newest history entry are one shared map, not two copies.
        for i in [0, 1, 2] {
            let key = uid(&format!("i{i}"));
            let t = r.current("s1", &key).unwrap();
            let newest = r.histories[&("s1".to_string(), key.clone())]
                .back()
                .unwrap();
            assert!(Arc::ptr_eq(&t.baseline, &newest.map), "i{i}");
        }
    }

    #[test]
    fn history_eviction_order_never_lists_a_current_entry() {
        let mut r = Revisions::new();
        r.history_cap = map_bytes(&named(0)) * 7;
        revisions_of(&mut r, "s1", "a", 20);
        assert_order_holds_only_evictable(&r);
        revisions_of(&mut r, "s2", "b", 3);
        assert_order_holds_only_evictable(&r);
        r.record_write("s1", &uid("a"), named(5)).unwrap();
        assert_order_holds_only_evictable(&r);
        r.drop_studio("s2");
        assert_order_holds_only_evictable(&r);
    }

    #[test]
    fn history_goes_with_every_baseline_drop() {
        let mut r = Revisions::new();
        let only = |r: &Revisions| r.history_bytes();
        // A conflict drops one instance.
        let old = revisions_of(&mut r, "s1", "a", 3);
        assert!(r.drop_instance("s1", &uid("a")));
        assert!(r.history("s1", &uid("a")).is_empty());
        assert_eq!(only(&r), 0);
        let back = r.observe("s1", uid("a"), "p", "Part", props(0.5)).revision;
        assert_eq!(
            r.history("s1", &uid("a")),
            [back],
            "a new history with one entry"
        );
        assert_eq!(r.changed_since("s1", &uid("a"), &old[0]), None);
        // A Studio gone, or unlisted.
        revisions_of(&mut r, "s2", "b", 2);
        assert_eq!(r.drop_studio("s1"), 1);
        assert!(r.history("s1", &uid("a")).is_empty());
        r.retain_studios(|_| false);
        assert!(r.history("s2", &uid("b")).is_empty());
        assert_eq!(only(&r), 0);
        // A read finding another instance at the path; a write's drop before its claim.
        revisions_of(&mut r, "s1", "a", 2);
        assert!(!r.replaced("s1", &uid("a")));
        assert!(r.history("s1", &uid("a")).is_empty());
        revisions_of(&mut r, "s1", "a", 2);
        assert_eq!(r.drop_unless_busy("s1", &uid("a")), Ok(true));
        assert!(r.history("s1", &uid("a")).is_empty());
        assert_eq!(only(&r), 0);
        assert!(r.histories.is_empty() && r.order.is_empty());
    }

    #[test]
    fn history_float32_rounding_keeps_the_revision_and_its_map() {
        let mut r = Revisions::new();
        let first = r.observe("s1", uid("a"), "p", "Part", props(0.3));
        let again = r.observe("s1", uid("a"), "p", "Part", props(0.30000001192092896));
        assert_eq!(again.revision, first.revision);
        assert!(!again.changed_since_last_read);
        assert_eq!(
            r.current("s1", &uid("a")).unwrap().baseline["Transparency"],
            json!(0.3),
            "the map stays"
        );
        assert_eq!(r.history("s1", &uid("a")).len(), 1);
    }

    #[test]
    fn history_follows_writes_and_the_readback_replaces_the_newest_map() {
        let mut r = Revisions::new();
        let read = r.observe("s1", uid("a"), "p", "Part", props(0.0)).revision;
        let wrote = r.record_write("s1", &uid("a"), props(0.5)).unwrap();
        assert_eq!(r.history("s1", &uid("a")), [read.clone(), wrote.clone()]);
        assert_eq!(r.map_at("s1", &uid("a"), &wrote), Some(&props(0.5)));
        let mut back = props(0.5);
        back.insert("Color".into(), json!("1, 0, 0"));
        assert!(r.set_baseline("s1", &uid("a"), back.clone()));
        assert_eq!(r.map_at("s1", &uid("a"), &wrote), Some(&back));
        assert_eq!(r.map_at("s1", &uid("a"), &read), Some(&props(0.0)));
        assert_eq!(
            r.history_bytes(),
            map_bytes(&props(0.0)) + map_bytes(&back),
            "the replaced map is counted again"
        );
    }

    #[test]
    fn history_observed_revision_only_while_at_the_revision_looked_at() {
        let mut r = Revisions::new();
        let looked = r.observe("s1", uid("a"), "p", "Part", props(0.0)).revision;
        let mut live = props(0.0);
        live.insert("Color".into(), json!("1, 0, 0"));
        // Moved meanwhile: nothing recorded.
        let moved = r.record_write("s1", &uid("a"), props(0.5)).unwrap();
        assert_eq!(
            r.observe_for_write("s1", &uid("a"), &looked, live.clone()),
            None
        );
        assert_eq!(r.current("s1", &uid("a")).unwrap().revision, moved);
        // At the revision looked at: a new revision, the live map its baseline.
        let observed = r
            .observe_for_write("s1", &uid("a"), &moved, live.clone())
            .unwrap();
        assert_ne!(observed, moved);
        let t = r.current("s1", &uid("a")).unwrap();
        assert_eq!(
            (t.revision.clone(), Map::clone(&t.baseline)),
            (observed.clone(), live.clone())
        );
        assert_eq!(
            r.history("s1", &uid("a")),
            [looked, moved, observed.clone()]
        );
        // Not while another write holds the claim, nor in doubt.
        r.begin_write("s1", &uid("a"), &observed, vec![]).unwrap();
        assert_eq!(
            r.observe_for_write("s1", &uid("a"), &observed, props(1.0)),
            None
        );
        r.end_write("s1", &uid("a"));
        assert!(r.mark_in_doubt("s1", &uid("a"), record()));
        assert_eq!(
            r.observe_for_write("s1", &uid("a"), &observed, props(1.0)),
            None
        );
        assert_eq!(
            r.observe_for_write("s9", &uid("a"), &observed, props(1.0)),
            None
        );
    }

    #[test]
    fn history_a_late_write_drops_only_the_baseline_it_looked_at() {
        let mut r = Revisions::new();
        let looked = r.observe("s1", uid("a"), "p", "Part", props(0.0)).revision;
        let moved = r.record_write("s1", &uid("a"), props(0.5)).unwrap();
        let mark = r.mark();
        assert_eq!(
            r.drop_if_still_at("s1", &uid("a"), &looked, mark),
            Err(WriteBlocked::Moved {
                revision: moved.clone()
            })
        );
        assert_eq!(r.history("s1", &uid("a")).len(), 2, "nothing dropped");
        // Nor when a look was recorded since the write's own began, though it found nothing new.
        r.observe("s1", uid("a"), "p", "Part", props(0.5));
        let dropped = r.drop_if_still_at("s1", &uid("a"), &moved, mark);
        assert_eq!(dropped, Ok(false));
        assert!(r.current("s1", &uid("a")).is_some());
        let mark = r.mark();
        let dropped = r.drop_if_still_at("s1", &uid("a"), &moved, mark);
        assert_eq!(dropped, Ok(true));
        assert!(r.history("s1", &uid("a")).is_empty());
        let dropped = r.drop_if_still_at("s1", &uid("a"), &moved, mark);
        assert_eq!(dropped, Ok(false));
    }

    // Decision 0014 rule 3: every way a baseline changes counts as overtaking a look that began
    // before it, for that instance only; a read that finds the same values changes nothing.
    #[test]
    fn a_look_is_the_older_one_once_its_own_instance_has_changed() {
        let (a, b) = (uid("a"), uid("b"));
        type Change = fn(&mut Revisions, &InstanceKey, Map<String, Value>);
        let changes: [(&str, Change); 5] = [
            ("a read", |r, k, m| {
                r.observe("s1", k.clone(), "W.A", "Part", m);
            }),
            ("an edit", |r, k, m| {
                r.record_write("s1", k, m).unwrap();
            }),
            ("an edit's readback", |r, k, m| {
                assert!(r.set_baseline("s1", k, m));
            }),
            ("an edit's check", |r, k, m| {
                let looked = r.current("s1", k).unwrap().revision.clone();
                r.observe_for_write("s1", k, &looked, m).unwrap();
            }),
            ("a cut-off edit", |r, k, _| {
                assert_eq!(r.mark_in_doubt_or_lose("s1", k, "W.A", record()), None);
            }),
        ];
        // A look that found `key` at `path` with Transparency `t`.
        let newer = |r: &Revisions, key, path, t, mark| {
            r.newer("s1", key, path, &props(t), mark)
                .map(|(key, _)| key)
        };
        for (what, change) in changes {
            let mut r = Revisions::new();
            r.observe("s1", a.clone(), "W.A", "Part", props(0.0));
            r.observe("s1", b.clone(), "W.B", "Part", props(0.0));
            let mark = r.mark();
            change(&mut r, &a, props(0.5));
            assert_eq!(newer(&r, &a, "W.A", 0.0, mark), Some(a.clone()), "{what}");
            assert_eq!(newer(&r, &b, "W.B", 0.0, mark), None, "{what}: another");
            let after = r.mark();
            assert_eq!(newer(&r, &a, "W.A", 0.0, after), None, "{what}: before");
        }
    }

    #[test]
    fn a_look_is_the_older_one_when_a_later_look_found_something_else() {
        let (a, b) = (uid("a"), uid("b"));
        let newer = |r: &Revisions, key, path, t, mark| {
            r.newer("s1", key, path, &props(t), mark)
                .map(|(key, t)| (key, t.path))
        };
        let mut r = Revisions::new();
        r.observe("s1", a.clone(), "W.A", "Part", props(0.0));
        // A later look finds what is recorded already. One that found the same agrees with it; one
        // that found another value, which someone has taken back since, is the older of the two.
        let mark = r.mark();
        r.observe("s1", a.clone(), "W.A", "Part", props(0.0));
        assert_eq!(newer(&r, &a, "W.A", 0.0, mark), None);
        let (key, path) = newer(&r, &a, "W.A", 0.5, mark).expect("the later look");
        assert_eq!((key, path.as_str()), (a.clone(), "W.A"));
        // A later look finds the instance at another path, and nothing else about it changed.
        let mark = r.mark();
        assert!(!r.found_at("s1", &a, "W.Moved"));
        let (key, path) = newer(&r, &a, "W.A", 0.0, mark).expect("where it is now");
        assert_eq!((key, path.as_str()), (a.clone(), "W.Moved"));
        // A later look finds another instance there.
        let mark = r.mark();
        r.found_at("s1", &b, "W.Moved");
        r.observe("s1", b.clone(), "W.Moved", "Part", props(0.0));
        let (key, _) = newer(&r, &a, "W.Moved", 0.0, mark).expect("the new one");
        assert_eq!(key, b);
        assert_eq!(newer(&r, &a, "W.Elsewhere", 0.0, mark), None);
        assert!(r.recorded_since("s1", &b, mark) && !r.recorded_since("s1", &b, r.mark()));
    }
}
