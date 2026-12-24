//! The recovery readback inside `studio.set_properties` (decision 0010 rules 12–14): after a write
//! whose template was sent and whose answer didn't come (or raised an error, or didn't parse), the
//! same operation makes the next call (which starts a new server if the old one is gone, with the
//! contract check), reads the instance back with one `inspect_instance`, and, if a sent value still
//! holds its baseline, once more `second_readback_after` (3 s) later. A look whose server goes away
//! under it is made again (decision 0014 rule 2: another agent's call may have taken it down). All
//! of it within the recovery budget (20 s), every call capped by the time left.
//!
//! It never calls `execute_luau` (so it adds no undo waypoint), never a tool outside 0007 rule
//! 4's allowlist, and never sends the write again. It only looks; `write.rs` decides what the
//! result says.

use std::sync::OnceLock;
use std::time::Instant;

use serde_json::{Map, Value, json};

use crate::connection::deadline;
use crate::contract::ToolStatus;
use crate::errors::ReplyKind;
use crate::luau::{self, Step};
use crate::tools::StudioTool;
use crate::{StudioAdapter, TIME_AFTER_STOP};

/// How the recovery ended (decision 0010 rule 13's `details.recovery.state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecoveryState {
    /// Every change is `verified`.
    Settled,
    /// The readback ran but left a change `unknown`.
    InDoubt,
    /// No readback could run.
    NotAttempted,
}

impl RecoveryState {
    fn name(self) -> &'static str {
        match self {
            RecoveryState::Settled => "settled",
            RecoveryState::InDoubt => "in_doubt",
            RecoveryState::NotAttempted => "not_attempted",
        }
    }
}

/// Where one sent property stood at the last readback.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Found {
    /// At the value sent: the write landed.
    Sent(Value),
    /// Still at its baseline: not landed yet, or never (a cut-off write can land later, D4).
    Baseline(Value),
    /// Neither, or not shown: someone else changed it.
    Other(Option<Value>),
}

/// What the recovery saw.
#[derive(Debug, Clone)]
pub(crate) struct Readback {
    pub(crate) state: RecoveryState,
    /// Why it isn't `settled`.
    pub(crate) reason: Option<&'static str>,
    /// Whether a new server was started during the recovery.
    pub(crate) server_restarted: bool,
    /// How long the last `inspect_instance` took.
    pub(crate) readback_ms: Option<u64>,
    /// The last readback that found the tracked instance.
    pub(crate) seen: Option<Seen>,
}

/// What a readback that found the tracked instance saw.
#[derive(Debug, Clone)]
pub(crate) struct Seen {
    /// Each sent property's place, in the steps' order.
    pub(crate) sent: Vec<Found>,
    /// Every property it returned.
    pub(crate) properties: Map<String, Value>,
    /// [`crate::revisions::Revisions::mark`] from before it: what it saw is only recorded if
    /// nothing newer was meanwhile (decision 0014 rule 3).
    pub(crate) mark: u64,
}

impl Readback {
    /// `details.recovery` (decision 0010 rule 13).
    pub(crate) fn details(&self) -> Value {
        let mut v = json!({
            "state": self.state.name(),
            "server_restarted": self.server_restarted,
        });
        if let Some(reason) = self.reason {
            v["reason"] = json!(reason);
        }
        if let Some(ms) = self.readback_ms {
            v["readback_ms"] = json!(ms);
        }
        v
    }
}

/// The instance a cut-off write named.
pub(crate) struct Target<'a> {
    pub(crate) studio_id: &'a str,
    pub(crate) path: &'a str,
    pub(crate) unique_id: &'a str,
    pub(crate) class: &'a str,
    pub(crate) steps: &'a [Step],
}

/// Why a readback call failed, as a recovery reason.
fn failure_reason(e: &betterstudio_protocol::OperationError) -> &'static str {
    let details = e.details.as_ref();
    let reply = details.and_then(|d| d["reply"].as_str()).unwrap_or("");
    let gone = [
        ReplyKind::StudioIdNotConnected.name(),
        ReplyKind::PlaceNotOpen.name(),
        ReplyKind::NoStudioConnected.name(),
    ];
    if gone.contains(&reply) {
        "studio_gone"
    } else if reply == ReplyKind::InstanceNotFound.name()
        || details.is_some_and(|d| d["reason"] == "ambiguous_path")
    {
        "instance_replaced"
    } else if details.is_some_and(|d| d["reason"] == "deadline") {
        "deadline"
    } else if details.is_some_and(|d| d.get("stage").is_some()) {
        // A failure of the connection itself: Studio still didn't answer.
        "not_connected"
    } else {
        "read_failed"
    }
}

/// A readback that found nothing, and why.
fn not_attempted(reason: &'static str) -> Readback {
    Readback {
        state: RecoveryState::NotAttempted,
        reason: Some(reason),
        server_restarted: false,
        readback_ms: None,
        seen: None,
    }
}

/// The first readback, when there was no time for the second: what it found stands.
fn out_of_time(first: Readback) -> Readback {
    Readback {
        reason: Some("deadline"),
        ..first
    }
}

impl StudioAdapter {
    /// Reads `target` back after its write was cut off, within the recovery budget (or the
    /// current phase, or the time a stopping daemon has, if that ends sooner). Call it with the
    /// instance already in doubt: a readback that finds its Studio gone drops the Studio, moving
    /// the record to the lost list.
    pub(crate) async fn recovery_readback(&self, target: &Target<'_>) -> Readback {
        let config = self.connection().config();
        let end = Instant::now() + config.recovery_budget;
        let starts = self.connection().starts();
        let first = OnceLock::new();
        let readback = deadline::within(end, self.readback_in_budget(target, &first));
        let no_time = async {
            self.stopping_for(TIME_AFTER_STOP).await;
            match first.get().cloned() {
                Some(first) => out_of_time(first),
                None => not_attempted("deadline"),
            }
        };
        let mut back = self.unless(no_time, readback).await;
        back.server_restarted = self.connection().starts() > starts;
        back
    }

    /// `first` gets what the first readback found when there is a second one to come.
    async fn readback_in_budget(
        &self,
        target: &Target<'_>,
        first: &OnceLock<Readback>,
    ) -> Readback {
        let config = self.connection().config();
        // 1. The next call: a new server if the old one is gone, and the contract check.
        let contract = match self.connection().contract().await {
            Ok(contract) => contract,
            Err(e) => {
                let e = crate::errors::from_call_error(&e);
                return not_attempted(failure_reason(&e));
            }
        };
        let inspect_ok = contract.tools.iter().any(|c| {
            c.tool == StudioTool::InspectInstance.name() && c.status == ToolStatus::Matches
        });
        if !inspect_ok {
            return not_attempted("contract");
        }
        // 2. One readback, and once more after a pause if a sent value is still at its baseline.
        let mut last: Option<Readback> = None;
        for attempt in 0..2 {
            if attempt == 1 {
                let wait = config.second_readback_after;
                let room =
                    deadline::time_left().is_none_or(|left| left >= wait + config.min_call_time);
                if !room {
                    return out_of_time(last.expect("a first readback"));
                }
                tokio::time::sleep(wait).await;
            }
            let t0 = Instant::now();
            let mark = self.revisions().mark();
            let read = self.inspect_through(target.studio_id, target.path).await;
            let readback_ms = Some(t0.elapsed().as_millis() as u64);
            let now = match read {
                Ok(now) => now,
                Err(e) => {
                    let reason = failure_reason(&e);
                    return match last {
                        // The second readback failed: the first one's findings stand.
                        Some(mut out) => {
                            out.reason = Some(reason);
                            out
                        }
                        None if reason == "instance_replaced" => Readback {
                            state: RecoveryState::InDoubt,
                            reason: Some(reason),
                            server_restarted: false,
                            readback_ms,
                            seen: None,
                        },
                        None => Readback {
                            readback_ms,
                            ..not_attempted(reason)
                        },
                    };
                }
            };
            // Rule 14: the same instance only if its uniqueId and class are the tracked ones.
            if now.unique_id.as_deref() != Some(target.unique_id) || now.class != target.class {
                return Readback {
                    state: RecoveryState::InDoubt,
                    reason: Some("instance_replaced"),
                    server_restarted: false,
                    readback_ms,
                    seen: None,
                };
            }
            let found: Vec<Found> = target
                .steps
                .iter()
                .map(|s| match s.value.current_in(&s.property, &now.properties) {
                    Some(live) if s.value.matches(&live) => Found::Sent(live),
                    Some(live) if s.baseline.as_ref().is_some_and(|b| luau::same(b, &live)) => {
                        Found::Baseline(live)
                    }
                    live => Found::Other(live),
                })
                .collect();
            let (state, reason) = if found.iter().any(|f| matches!(f, Found::Other(_))) {
                (RecoveryState::InDoubt, Some("values_changed"))
            } else if found.iter().any(|f| matches!(f, Found::Baseline(_))) {
                (RecoveryState::InDoubt, Some("not_landed_yet"))
            } else {
                (RecoveryState::Settled, None)
            };
            let out = Readback {
                state,
                reason,
                server_restarted: false,
                readback_ms,
                seen: Some(Seen {
                    sent: found,
                    properties: now.properties,
                    mark,
                }),
            };
            if reason != Some("not_landed_yet") {
                return out;
            }
            first.get_or_init(|| out.clone());
            last = Some(out);
        }
        last.expect("two readbacks")
    }
}
