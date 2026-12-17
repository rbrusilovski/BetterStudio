//! The MCP server's one daemon session (decision 0008 rule 12): opened at start, starting the
//! daemon if none answers, and opened again on the next call after the connection broke. A
//! new session has a new session ID and baseline; idempotency keys from the old one are gone
//! (decision 0006 rule 10).

use std::path::PathBuf;

use betterstudio_protocol::{AccessLevel, OperationDescriptor, OperationList, SideEffects};
use betterstudio_sdk::client::{Client, ClientError, RawResult};
use betterstudio_sdk::frontdoor::{FrontDoorError, Invocation, exit, read_timeout};

use super::note;
use crate::daemon::{address, ensure_session};
use crate::op::list_in_session;
use crate::output::client_name;

/// The session and what the daemon listed when it opened.
pub struct Daemon {
    folder: PathBuf,
    access: AccessLevel,
    client: Option<Client>,
    operations: Vec<OperationDescriptor>,
}

impl Daemon {
    /// No session yet, for the project in `folder`, asking for `access`.
    pub fn new(folder: PathBuf, access: AccessLevel) -> Self {
        Self {
            folder,
            access,
            client: None,
            operations: Vec::new(),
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

    /// Sends `invocation` in the session and returns the result as the daemon sent it. If the
    /// connection broke, the session is dropped so the next call opens a new one. A read-only
    /// call (`read_only`) that never got an answer at all is sent once more on a new session;
    /// otherwise a broken read fails with `not_connected` (exit 3's meaning). A change whose
    /// connection broke or timed out after it was sent fails with `not_connected` and exit 4's
    /// meaning (Rik's call, 2026-12-16): it may have applied, so its outcome is unknown and the
    /// client must read back before trying again. It is never sent twice.
    pub async fn call(
        &mut self,
        invocation: &Invocation,
        descriptor: &OperationDescriptor,
    ) -> Result<RawResult, FrontDoorError> {
        let read_only = descriptor.side_effects == SideEffects::ReadOnly;
        let mut retried = false;
        loop {
            let client = self.connect().await?;
            // The daemon refuses a change in a read_only session, so only a read_write one can
            // have applied it.
            let changing = !read_only && client.welcome().access == AccessLevel::ReadWrite;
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
                    if broke && unanswered && read_only && !retried {
                        note("the daemon connection broke; opening a new session");
                        retried = true;
                        continue;
                    }
                    let operation = invocation.operation.as_str();
                    let mut front = FrontDoorError::after_sending(&err, operation, changing);
                    if front.exit == exit::NEEDS_READBACK {
                        front.message = format!(
                            "the connection to the BetterStudio daemon broke after {operation} \
                             was sent ({err}); its outcome is unknown: the change may have \
                             applied. Read back with scene_read (for example studio.read) \
                             before trying it again. The next call opens a new session."
                        );
                    } else if broke {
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

fn access_name(access: AccessLevel) -> &'static str {
    match access {
        AccessLevel::ReadOnly => "read_only",
        AccessLevel::ReadWrite => "read_write",
    }
}
