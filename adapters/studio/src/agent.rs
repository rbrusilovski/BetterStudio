//! What BetterStudio last told each agent about an instance: that agent's own baseline (spec §23,
//! decision 0014 rules 6 to 8).
//!
//! The adapter's baseline ([`crate::revisions`]) moves with every agent's reads and edits, so it
//! can't say what one agent knows. Core keeps an [`AgentRevisions`] with each session, and the
//! adapter fills it and compares with it: a read says what changed since the agent that asks last
//! saw the instance, and an edit that names no revision is checked from there, so another agent's
//! change to the same property stops it instead of being overwritten unseen.
//!
//! It holds revisions, not values: what changed since one comes from the instance's revision
//! history (decision 0011), like a revision the agent names itself.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use betterstudio_protocol::Revision;

use crate::StudioAdapter;
use crate::revisions::InstanceKey;

/// The instance an agent was told about, and the revision it was told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    /// The instance. Not the one at the path any more, if it was replaced since.
    pub key: InstanceKey,
    /// Its revision then.
    pub revision: Revision,
}

/// The last revision one agent was given for each instance it read or edited, by Studio and path
/// (without case, as Studio finds paths). In memory, for as long as the agent's session.
#[derive(Debug, Default)]
pub struct AgentRevisions {
    told: Mutex<HashMap<(String, String), Told>>,
    started_over: AtomicBool,
}

impl AgentRevisions {
    /// An agent that was told nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// The agent had another session before this one, and what it read there is gone with it
    /// (decision 0014 rule 11). Until it has read an instance here, its edits of that instance must
    /// name a revision, and its first read says that it can't tell what changed.
    pub fn start_over(&self) {
        self.started_over.store(true, Ordering::Relaxed);
    }

    pub(crate) fn has_started_over(&self) -> bool {
        self.started_over.load(Ordering::Relaxed)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<(String, String), Told>> {
        self.told.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What the agent was last told about the instance at `path` in `studio_id`.
    pub fn told(&self, studio_id: &str, path: &str) -> Option<Told> {
        self.lock().get(&slot(studio_id, path)).cloned()
    }

    /// Notes that the agent has been given `revision` of `key`, at `path`.
    pub(crate) fn tell(&self, studio_id: &str, path: &str, key: InstanceKey, revision: Revision) {
        let told = Told { key, revision };
        self.lock().insert(slot(studio_id, path), told);
    }
}

fn slot(studio_id: &str, path: &str) -> (String, String) {
    (studio_id.to_string(), path.to_ascii_lowercase())
}

/// An edit that has arrived: which agent sent it, and the revision it is checked from when it
/// names none. Taken before the edit waits for its turn, so what lands meanwhile counts as a
/// change (decision 0014 rule 7).
#[derive(Debug)]
pub struct Arrival<'a> {
    pub(crate) agent: &'a AgentRevisions,
    /// `None` if nobody had read the instance, or the agent has started over and hasn't: then the
    /// edit must name a revision, even if somebody reads the instance before its turn comes.
    pub(crate) from: Option<Told>,
}

impl StudioAdapter {
    /// Notes that `agent`'s edit of the instance at `path` has arrived. It is checked from what
    /// the agent was last told; for an agent that was told nothing, from the instance's current
    /// revision, unless it has started over ([`AgentRevisions::start_over`]). Calls nothing.
    pub fn arrive<'a>(
        &self,
        studio_id: &str,
        path: &str,
        agent: &'a AgentRevisions,
    ) -> Arrival<'a> {
        let from = agent.told(studio_id, path).or_else(|| {
            if agent.has_started_over() {
                return None;
            }
            let (key, tracked) = self.revisions().find_path(studio_id, path)?;
            let revision = tracked.revision;
            Some(Told { key, revision })
        });
        Arrival { agent, from }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(id: &str, n: u64) -> Told {
        Told {
            key: InstanceKey::UniqueId(id.into()),
            revision: Revision::parse(format!("studio:0123456789abcdef0123456789abcdef:{n}"))
                .unwrap(),
        }
    }

    #[test]
    fn what_an_agent_was_told_is_kept_by_studio_and_path() {
        let agent = AgentRevisions::new();
        let tell = |studio: &str, path: &str, t: Told| agent.tell(studio, path, t.key, t.revision);
        assert_eq!(agent.told("s1", "Workspace.Part"), None);
        tell("s1", "Workspace.Part", told("a", 1));
        tell("s2", "Workspace.Part", told("b", 2));
        tell("s1", "Workspace.Other", told("c", 3));
        assert_eq!(agent.told("s1", "Workspace.Part"), Some(told("a", 1)));
        assert_eq!(agent.told("s2", "Workspace.Part"), Some(told("b", 2)));
        assert_eq!(agent.told("s3", "Workspace.Part"), None);
        // Whatever the case, as Studio finds paths. The last word counts.
        assert_eq!(agent.told("s1", "workspace.PART"), Some(told("a", 1)));
        tell("s1", "WORKSPACE.part", told("d", 4));
        assert_eq!(agent.told("s1", "Workspace.Part"), Some(told("d", 4)));
        assert_eq!(AgentRevisions::new().told("s1", "Workspace.Part"), None);
    }
}
