//! The daemon's entry point (decision 0006 rule 5): runs the daemon in the foreground until
//! Ctrl-C, SIGTERM (Unix) or a `daemon.shutdown` request. Both `betterstudio-daemon run` and the
//! CLI's `betterstudio daemon run` call [`run`] (decision 0008 rule 2), so they are the same code.
//!
//! It logs to stderr, without secrets or full home paths. Exit codes (decision 0006 rule 5): 0
//! clean stop; 1 couldn't start (unsafe folder, address too long, bind failed, or the address
//! held by another user); 3 another daemon of this user already answers at the address.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use betterstudio_protocol::channel::{ADDRESS_ENV, Address};

use crate::channel::{self, ChannelOptions};
use crate::dispatch::{DEFAULT_IDEMPOTENCY_CAP, Dispatcher};
use crate::registry::Registry;
use crate::session::SessionTable;
use crate::state::DAEMON_VERSION;

fn log(message: &str) {
    eprintln!("betterstudio-daemon: {message}");
}

/// Runs the daemon in the foreground on this user's address (decision 0006 rule 2, or
/// `BETTERSTUDIO_DAEMON_ADDR`) and returns its exit code once it has stopped.
pub fn run() -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            log(&format!("couldn't start the async runtime: {err}"));
            return ExitCode::from(1);
        }
    };
    let (code, talked_on) = runtime.block_on(serve());
    end(runtime, talked_on);
    code
}

/// Waits for blocking work that is still running, for [`EXIT_GRACE`] at most, of which `talked_on`
/// is over already. `serve` has given in-flight requests the drain timeout before that. A handler
/// still running now is stuck on a blocking thread that dropping the runtime would wait for without
/// end (decision 0006 rule 5), or saves evidence on a slow disk.
fn end(runtime: tokio::runtime::Runtime, talked_on: Duration) {
    runtime.shutdown_timeout(EXIT_GRACE.saturating_sub(talked_on));
}

/// How long the runtime waits, after the drain, for blocking work that is still running.
const EXIT_GRACE: Duration = Duration::from_secs(1);

/// Every operation this BetterStudio has, tools included: what the daemon runs with, and what
/// `betterstudio skills check` compares a skill's pages with, without a daemon.
pub fn registry() -> Registry {
    let mut registry = Registry::builtin();
    registry.add_tool(crate::tools::mesh_inspect::MeshInspect::default());
    registry.add_tool(crate::tools::studio_capture::StudioCapture);
    registry.add_tool(crate::tools::rig_inspect::RigInspect);
    #[cfg(feature = "test-support")]
    crate::tools::test_tool::add_if_asked(&mut registry);
    registry
}

/// Its exit code, and what [`channel::serve`] returned.
async fn serve() -> (ExitCode, Duration) {
    let address = match channel::daemon_address() {
        Ok(address) => address,
        Err(err) => {
            log(&format!("couldn't work out the address: {err}"));
            return (ExitCode::from(err.exit_code()), Duration::ZERO);
        }
    };
    let shown = show_address(&address);
    let listener = match channel::bind(&address).await {
        Ok(listener) => listener,
        Err(err) => {
            log(&format!("couldn't listen on {shown}: {err}"));
            return (ExitCode::from(err.exit_code()), Duration::ZERO);
        }
    };

    let dispatcher = Arc::new(Dispatcher::new(
        registry(),
        Arc::new(SessionTable::new()),
        DEFAULT_IDEMPOTENCY_CAP,
    ));
    let on_signal = Arc::clone(&dispatcher);
    tokio::spawn(async move {
        let signal = stop_signal().await;
        log(&format!("{signal} received"));
        on_signal.state().shutdown().request();
    });
    dispatcher.state().shutdown().on_request(|| log("stopping"));

    log(&format!("{DAEMON_VERSION} listening on {shown}"));
    let talked_on = channel::serve(listener, dispatcher, ChannelOptions::default()).await;
    log("stopped");
    (ExitCode::SUCCESS, talked_on)
}

/// Waits for Ctrl-C, or SIGTERM on Unix, and names it.
async fn stop_signal() -> &'static str {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => tokio::select! {
                _ = tokio::signal::ctrl_c() => "Ctrl-C",
                _ = terminate.recv() => "SIGTERM",
            },
            Err(err) => {
                log(&format!(
                    "can't watch for SIGTERM ({err}); Ctrl-C still works"
                ));
                let _ = tokio::signal::ctrl_c().await;
                "Ctrl-C"
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
        "Ctrl-C"
    }
}

/// The address for the log, with the home folder shown as `~` so a log never holds a full home
/// path, and where it came from.
fn show_address(address: &Address) -> String {
    let mut text = address.to_string();
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_default();
    if home.len() > 1
        && let Some(rest) = text.strip_prefix(home.trim_end_matches(['/', '\\']))
    {
        text = format!("~{rest}");
    }
    let source = if std::env::var_os(ADDRESS_ENV).is_some_and(|value| !value.is_empty()) {
        ADDRESS_ENV
    } else {
        "the default address"
    };
    format!("{text} (from {source})")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// How long [`end`] takes while something is stuck, when `talked_on` is over already.
    fn end_takes(talked_on: Duration) -> Duration {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (_stuck, forever) = std::sync::mpsc::channel::<()>();
        runtime.spawn_blocking(move || forever.recv());
        let started = Instant::now();
        end(runtime, talked_on);
        started.elapsed()
    }

    /// Evidence that a slow disk still saves has a whole second when the time of in-flight requests
    /// is up, or what clients left of it: no less, or it is lost, and no more, or a stop takes
    /// longer.
    #[test]
    fn what_goes_on_has_what_is_left_of_a_second() {
        let second = Duration::from_secs(1);
        assert!(end_takes(Duration::ZERO) >= second);
        assert!(end_takes(second / 2) >= second / 2);
        // A machine that stands still can make one of these late, but not three.
        let soon = |talked_on, most| (0..3).any(|_| end_takes(talked_on) < most);
        assert!(soon(second, second / 2));
        assert!(soon(Duration::ZERO, second * 3 / 2));
    }
}
