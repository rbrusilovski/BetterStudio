//! The storm of roadmap 1.10 (decision 0014 rule 14): several agents read and edit one part at
//! random, all at once, and then every edit is replayed in the order of its revision. One copy for
//! the test against the fake Studio (`core/tests/several_agents.rs`) and the one against a real one
//! (`sdk/cli/tests/several_agents.rs`).

use std::collections::BTreeMap;

use betterstudio_protocol::{
    ChangeState, ConflictReason, ConflictReport, OperationResult, Revision, Status,
};
use serde_json::{Value, json};

/// An agent in the storm, however it reaches BetterStudio. It never names a revision.
pub trait Seat {
    /// The output of a `studio.read` of the part they all work on.
    fn look(&self) -> Value;
    /// Sets `properties` of that part.
    fn edit(&self, properties: Value) -> OperationResult;
}

pub fn landed(result: &OperationResult) -> Revision {
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    let verified = |c: &betterstudio_protocol::Change| c.state == ChangeState::Verified;
    assert!(result.changes.iter().all(verified), "{result:#?}");
    result.revision_after.clone().expect("a new revision")
}

/// The conflict report of an edit refused because a property it sets changed.
pub fn stopped(result: &OperationResult) -> ConflictReport {
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    let report = ConflictReport::of_error(&result.errors[0]).expect("a conflict report");
    assert_eq!(report.reason, ConflictReason::RevisionMoved, "{report:#?}");
    assert_eq!(report.cause.as_deref(), Some("properties_changed"));
    report
}

pub fn warned<'r>(result: &'r OperationResult, about: &str) -> Vec<&'r str> {
    let messages = result.warnings.iter().map(|w| w.message.as_str());
    messages.filter(|m| m.contains(about)).collect()
}

/// What one agent did that counts: a read, or an edit that landed.
pub enum Event {
    Read {
        revision: u64,
        values: Values,
    },
    Edit {
        revision: u64,
        property: &'static str,
        value: Value,
        /// The value the agent last saw there; `None` if it was told that it had changed since.
        believed: Option<Value>,
    },
}

pub type Values = BTreeMap<&'static str, Value>;

const PROPERTIES: [&str; 3] = ["Transparency", "Reflectance", "MaterialVariant"];

/// The storm's properties in a read's output.
fn values(seen: &Value) -> Values {
    PROPERTIES
        .map(|p| (p, seen["properties"][p].clone()))
        .into()
}

/// A revision's own number, which grows with every change.
pub fn number(revision: &Value) -> u64 {
    let last = revision.as_str().unwrap().rsplit(':').next().unwrap();
    last.parse().unwrap()
}

/// One agent's part in the storm: `steps` reads and edits picked by `seed`, never naming a
/// revision. Every value it writes is its own (`first`, `first + 1`, …), so an edit can be
/// recognised. After a conflict it reads, as the report tells it to. Returns what it did, and how
/// many edits were refused.
pub fn rampage(agent: &impl Seat, steps: usize, seed: u64, first: usize) -> (Vec<Event>, usize) {
    let mut state = seed;
    let mut pick = |n: usize| {
        // xorshift64
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    let look = |known: &mut BTreeMap<&'static str, Option<Value>>| {
        let seen = agent.look();
        let values = values(&seen);
        *known = values.iter().map(|(p, v)| (*p, Some(v.clone()))).collect();
        let revision = number(&seen["revision"]);
        Event::Read { revision, values }
    };
    let mut known = BTreeMap::new();
    let (mut events, mut refused) = (vec![look(&mut known)], 0);
    for step in first..first + steps {
        if pick(4) == 0 {
            events.push(look(&mut known));
            continue;
        }
        let property = PROPERTIES[pick(3)];
        let value = match property {
            "MaterialVariant" => json!(format!("m{step}")),
            _ => json!(step as f64 / 1024.0),
        };
        let result = agent.edit(json!({ property: value }));
        if result.status == Status::Failed {
            stopped(&result);
            refused += 1;
            events.push(look(&mut known));
            continue;
        }
        let revision = number(&json!(landed(&result)));
        let believed = known.insert(property, Some(value.clone())).unwrap();
        for other in PROPERTIES {
            if other != property && !warned(&result, other).is_empty() {
                known.insert(other, None);
            }
        }
        events.push(Event::Edit {
            revision,
            property,
            value,
            believed,
        });
    }
    (events, refused)
}

/// Replays every edit in the order of its revision, from the part as it was `before` to how it is
/// `now` (two reads' outputs), and checks what the agents were told on the way. Returns how many
/// edits landed. `storm` names the storm in a failure.
pub fn replay(before: &Value, now: &Value, events: &[Event], storm: &str) -> usize {
    let mut edits = BTreeMap::new();
    for event in events {
        if let Event::Edit { revision, .. } = event {
            assert!(edits.insert(*revision, event).is_none(), "{storm}");
        }
    }
    // The instance after no edit, after the first, after the first two, …
    let mut states = vec![values(before)];
    for edit in edits.values() {
        let Event::Edit {
            property,
            value,
            believed,
            ..
        } = edit
        else {
            unreachable!()
        };
        let mut state = states.last().unwrap().clone();
        let replaced = state.insert(*property, value.clone());
        assert!(
            believed.is_none() || *believed == replaced,
            "{storm}: {property} was {replaced:?}, its agent believed {believed:?}, and it \
             overwrote it without being told"
        );
        states.push(state);
    }
    for event in events {
        if let Event::Read { revision, values } = event {
            let done = edits.range(..=revision).count();
            let running = states.get(done + 1);
            assert!(
                states[done] == *values || running == Some(values),
                "{storm}: revision {revision} read as {values:?}, but it was {:?}",
                states[done]
            );
        }
    }
    assert_eq!(values(now), *states.last().unwrap(), "{storm}");
    edits.len()
}
