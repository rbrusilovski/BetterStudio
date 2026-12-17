//! The MCP server's one daemon session (decision 0008 rule 12, as decision 0010 rule 19 amends
//! it): opened at start, starting the daemon if none answers, and opened again on the next call
//! after the connection broke. A new session has a new session ID and baseline.
//!
//! **Sending again.** A read-only call or a dry run whose connection broke before any answer is
//! sent once more on a new session. A changing call is sent with an idempotency key (the
//! agent's, or one this server makes) through [`Daemon::call`]'s one changing path, which is the
//! only place a changing request is ever sent: after a broken connection or no answer within its
//! deadline plus 10 s, it opens a new session and compares the `welcome`'s `daemon_run`. The same
//! run still holds the key (decision 0006 rule 10), so the same request with the same key gets
//! the first result and can't run twice; any other run (or none) knows nothing of it, so the
//! request is **never** sent again, and the error carries a read of what is there now
//! (`details.readback`).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use betterstudio_protocol::{
    AccessLevel, ErrorCode, IdempotencyKey, OperationDescriptor, OperationList, SideEffects, Status,
};
use betterstudio_sdk::client::{Client, ClientError, RawResult};
use betterstudio_sdk::frontdoor::{FrontDoorError, Invocation, exit, read_timeout, readback};
use serde_json::{Value, json};

use super::note;
use crate::daemon::{address, ensure_session};
use crate::op::{find, list_in_session};
use crate::output::client_name;

/// The most new sessions one changing call opens to find out what happened to it (decision
/// 0010 rule 19).
const MAX_RECONNECTS: usize = 3;
/// How many times a reconnect after a broken change tries to open a new session, and how long
/// it waits between tries. Connecting never sends the change; it only finds which daemon run
/// answers.
const CONNECT_TRIES: usize = 10;
const CONNECT_RETRY_WAIT: Duration = Duration::from_millis(500);

/// How long to wait before asking again while the daemon says the key is still running.
const STILL_RUNNING_WAIT: Duration = Duration::from_secs(1);

/// The session and what the daemon listed when it opened.
pub struct Daemon {
    folder: PathBuf,
    access: AccessLevel,
    client: Option<Client>,
    operations: Vec<OperationDescriptor>,
    /// Keys this server made, so each is new (with the session it was made in).
    keys_made: u64,
}

impl Daemon {
    /// No session yet, for the project in `folder`, asking for `access`.
    pub fn new(folder: PathBuf, access: AccessLevel) -> Self {
        Self {
            folder,
            access,
            client: None,
            operations: Vec::new(),
            keys_made: 0,
        }
    }

    /// The operations `daemon.operations` listed when the session last opened (or was
    /// refreshed); empty before any session opened.
    pub fn operations(&self) -> &[OperationDescriptor] {
        &self.operations
    }

    /// The open session, opening one if there is none or the old one's connection broke: starts
    /// the daemon if nothing answers (decision 0008 rules 7 and 12), sends the `hello` and lists
    /// the operations.
    pub async fn connect(&mut self) -> Result<&mut Client, FrontDoorError> {
        if self
            .client
            .as_mut()
            .is_some_and(|client| client.connection().is_broken())
        {
            self.client = None;
        }
        if self.client.is_none() {
            let address = address().await?;
            let (mut client, started) =
                ensure_session(&address, &self.folder, self.access, client_name()).await?;
            if started.is_some() {
                note("started the BetterStudio daemon; stop it with `betterstudio daemon stop`");
            }
            let list = list_in_session(&mut client).await?;
            let granted = client.welcome().access;
            note(&format!(
                "session open ({}), {} operations listed",
                access_name(granted),
                list.operations.len()
            ));
            self.operations = list.operations;
            self.client = Some(client);
        }
        Ok(self.client.as_mut().expect("just opened"))
    }

    /// The `daemon_run` of the open session's daemon, if a session is open and its `welcome`
    /// named one (decision 0010 rule 17).
    fn daemon_run(&self) -> Option<String> {
        self.client
            .as_ref()
            .and_then(|client| client.welcome().daemon_run.clone())
    }

    /// Lists the operations again in the open session, keeping the new list.
    pub async fn refresh_operations(&mut self) -> Result<OperationList, FrontDoorError> {
        let client = self.connect().await?;
        match list_in_session(client).await {
            Ok(list) => {
                self.operations = list.operations.clone();
                Ok(list)
            }
            Err(err) => {
                self.drop_if_broken();
                Err(err)
            }
        }
    }

    /// Sends `invocation` (of `descriptor`'s operation) in the session and returns the result
    /// as the daemon sent it. If the connection broke, the session is dropped so the next call
    /// opens a new one.
    ///
    /// - A read-only call, or a dry run, that never got an answer at all is sent once more on a
    ///   new session; otherwise a broken read fails with `not_connected` (exit 3's meaning).
    /// - A changing call in a `read_write` session goes through [`Self::change`]: the only path
    ///   that sends a changing request, and it sends one again only to the same `daemon_run`
    ///   with the same idempotency key (decision 0010 rule 19).
    pub async fn call(
        &mut self,
        invocation: &Invocation,
        descriptor: &OperationDescriptor,
    ) -> Result<RawResult, FrontDoorError> {
        let changing = descriptor.side_effects != SideEffects::ReadOnly && !invocation.dry_run;
        if changing && self.connect().await?.welcome().access == AccessLevel::ReadWrite {
            return self.change(invocation, descriptor).await;
        }
        // A read, a dry run, or a change in a read_only session (which the daemon refuses
        // before running anything): none can have applied, so one more send is safe.
        let mut retried = false;
        loop {
            let client = self.connect().await?;
            let request = invocation.to_request(client);
            // Wait as long as the daemon may take: the deadline plus 10 s (0010 rule 18).
            match client
                .call_raw_within(&request, read_timeout(Some(descriptor)))
                .await
            {
                Ok(raw) => return Ok(raw),
                Err(err) => {
                    let broke = self.drop_if_broken();
                    let unanswered = matches!(err, ClientError::Io(_) | ClientError::Closed);
                    if broke && unanswered && !retried {
                        note("the daemon connection broke; opening a new session");
                        retried = true;
                        continue;
                    }
                    let operation = invocation.operation.as_str();
                    let mut front =
                        FrontDoorError::after_sending(&err, operation, &invocation.input, false);
                    if broke {
                        front.message = format!(
                            "the connection to the BetterStudio daemon broke ({err}); whether this \
                             request ran is unknown. The next call opens a new session."
                        );
                    }
                    return Err(front);
                }
            }
        }
    }

    /// A changing call (decision 0010 rule 19): sent with an idempotency key; after a broken
    /// connection or no answer within its deadline plus 10 s, a new session, and the same
    /// request with the same key only if the daemon's run is the same. Otherwise never sent
    /// again: `not_connected`, outcome unknown, with a readback when a daemon answers.
    async fn change(
        &mut self,
        invocation: &Invocation,
        descriptor: &OperationDescriptor,
    ) -> Result<RawResult, FrontDoorError> {
        let mut invocation = invocation.clone();
        if invocation.idempotency_key.is_none() {
            invocation.idempotency_key = Some(self.new_key());
        }
        let operation = invocation.operation.as_str().to_string();
        let wait = read_timeout(Some(descriptor));
        let first_run = self.daemon_run();
        // Set at the first broken connection: the time the same run has to give the answer.
        let mut resend_until: Option<Instant> = None;
        let mut reconnects = 0;
        loop {
            let client = self.connect().await?;
            let request = invocation.to_request(client);
            let err = match client.call_raw_within(&request, wait).await {
                Ok(raw) if resend_until.is_some() && still_running(&raw) => {
                    // The first send is still running in the same daemon: ask again shortly,
                    // with the same key, until it answers or the time is up.
                    if resend_until.is_some_and(|until| Instant::now() >= until) {
                        return Err(self.unknown(
                            &invocation,
                            "it was still running when \
                            the wait ran out",
                            None,
                        ));
                    }
                    tokio::time::sleep(STILL_RUNNING_WAIT).await;
                    continue;
                }
                Ok(raw) => return Ok(raw),
                Err(err) => err,
            };
            self.drop_if_broken();
            if !exit::outcome_unknown(&err) {
                // A frame this client can't read: not a broken connection; nothing is resent.
                return Err(FrontDoorError::after_sending(
                    &err,
                    &operation,
                    &invocation.input,
                    true,
                ));
            }
            // The connection broke, or no answer came in time: drop it and open a new session.
            self.client = None;
            let until = *resend_until.get_or_insert_with(|| Instant::now() + wait);
            if reconnects >= MAX_RECONNECTS || Instant::now() >= until {
                return Err(self.unknown(
                    &invocation,
                    &format!("no answer came after {reconnects} new session(s) ({err})"),
                    None,
                ));
            }
            reconnects += 1;
            note("the daemon connection broke during a change; opening a new session");
            // On Windows a killed daemon's pipe can still accept a connection for a moment and
            // then close it, before a new daemon is listening (CI, F2): try again briefly.
            let mut tries = 0;
            loop {
                match self.connect().await {
                    Ok(_) => break,
                    Err(open) => {
                        self.client = None;
                        tries += 1;
                        if tries >= CONNECT_TRIES || Instant::now() >= until {
                            return Err(self.unknown(
                                &invocation,
                                &format!("no daemon answers ({})", open.message),
                                None,
                            ));
                        }
                        tokio::time::sleep(CONNECT_RETRY_WAIT).await;
                    }
                }
            }
            let run = self.daemon_run();
            if first_run.is_some() && run == first_run {
                // The same daemon run: it ran (or is running) the request to the end and keeps
                // its key, so sending it again with the same key returns the first result.
                note("the same daemon answers; asking for the change's result by its key");
                continue;
            }
            // Another run (or one that doesn't say): the keys are gone, so the request is never
            // sent again. Read what is there now instead, on the new session.
            let readback = self.readback(&invocation).await;
            return Err(self.unknown(
                &invocation,
                "the daemon restarted while this change was running; it was not sent again",
                readback,
            ));
        }
    }

    /// A key for a changing call the agent sent without one: `mcp-` and 32 hex digits, new for
    /// each call (decision 0010 rule 19).
    fn new_key(&mut self) -> IdempotencyKey {
        use std::hash::{BuildHasher, Hash, Hasher};
        self.keys_made += 1;
        // Two randomly keyed hashes of this call's count, the process and the time: 128 bits,
        // without a new dependency. The key only has to be new; it is never a secret.
        let mut digits = String::from("mcp-");
        for half in 0..2u8 {
            let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
            (half, self.keys_made, std::process::id()).hash(&mut hasher);
            std::time::SystemTime::now().hash(&mut hasher);
            digits.push_str(&format!("{:016x}", hasher.finish()));
        }
        IdempotencyKey::parse(digits).expect("mcp- and hex digits make a valid key")
    }

    /// The read that shows what `invocation`'s change left behind, run read-only on the open
    /// session (decision 0010 rule 19): `{"readback": <its result envelope>}`, or
    /// `{"readback": {"error": …}}` if it couldn't run, or `None` for an operation with no
    /// settling read.
    async fn readback(&mut self, invocation: &Invocation) -> Option<Value> {
        let (read, input) =
            readback::settling_read(invocation.operation.as_str(), &invocation.input)?;
        let descriptor = find(
            &OperationList {
                operations: self.operations.clone(),
            },
            read,
            None,
        )
        .cloned();
        let version = descriptor.as_ref().map_or(1, |d| d.version.get());
        let outcome = match Invocation::new(read, version, input) {
            Ok(read_invocation) => match self.connect().await {
                Ok(client) => {
                    let request = read_invocation.to_request(client);
                    match client
                        .call_raw_within(&request, read_timeout(descriptor.as_ref()))
                        .await
                    {
                        Ok(raw) => Ok(serde_json::from_str::<Value>(&raw.text).unwrap_or_default()),
                        Err(err) => {
                            self.drop_if_broken();
                            Err(FrontDoorError::client(&err))
                        }
                    }
                }
                Err(err) => Err(err),
            },
            Err(err) => Err(err),
        };
        Some(match outcome {
            Ok(envelope) => json!({ "readback": envelope }),
            Err(err) => json!({ "readback": err.report() }),
        })
    }

    /// The error for a change whose outcome is unknown (exit 4's meaning): `not_connected`,
    /// saying why and which read settles it, with `readback` attached as `details`.
    fn unknown(
        &self,
        invocation: &Invocation,
        why: &str,
        readback: Option<Value>,
    ) -> FrontDoorError {
        let operation = invocation.operation.as_str();
        let read = match readback::settling_read(operation, &invocation.input) {
            Some(("studio.read", _)) => "scene_read (studio.read)",
            Some(_) => "project's sync.check",
            None => "a read",
        };
        let attached = if readback.is_some() {
            " What is there now is attached as details.readback."
        } else {
            ""
        };
        FrontDoorError {
            code: ErrorCode::NotConnected,
            message: format!(
                "the outcome of {operation} is unknown: {why}. The change may have applied. \
                 Read back with {read} before trying it again.{attached} The next call opens a \
                 new session."
            ),
            exit: exit::NEEDS_READBACK,
            details: readback,
        }
    }

    /// Drops the session if its connection broke; says whether it did.
    fn drop_if_broken(&mut self) -> bool {
        let broken = self
            .client
            .as_mut()
            .is_none_or(|client| client.connection().is_broken());
        if broken {
            self.client = None;
        }
        broken
    }

    /// Closes the session's connection, ending the session.
    pub fn close(&mut self) {
        self.client = None;
    }
}

/// Whether the daemon answered that a request with this key is still running (decision 0006
/// rule 10): `failed`, one retriable `invalid_request`, nothing changed.
fn still_running(raw: &RawResult) -> bool {
    let result = &raw.result;
    result.status == Status::Failed
        && result.changes.is_empty()
        && result.errors.len() == 1
        && result.errors[0].code == ErrorCode::InvalidRequest
        && result.errors[0].retriable
}

fn access_name(access: AccessLevel) -> &'static str {
    match access {
        AccessLevel::ReadOnly => "read_only",
        AccessLevel::ReadWrite => "read_write",
    }
}
