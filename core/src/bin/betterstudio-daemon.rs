//! `betterstudio-daemon`: the BetterStudio core daemon (decision 0006).
//!
//! `betterstudio-daemon run` listens in the foreground on this user's address (decision 0006
//! rule 2, or `BETTERSTUDIO_DAEMON_ADDR`) until Ctrl-C, SIGTERM (Unix) or a `daemon.shutdown`
//! request from a control connection, or from a `read_write` session that is the only session
//! open (decision 0006 rule 5). It logs to stderr, without secrets or full home paths.
//!
//! Exit codes (decision 0006 rule 5): 0 clean stop or `--help`; 1 couldn't start (unsafe folder,
//! address too long, bind failed, bad arguments, or the address held by another user); 3 another
//! daemon of this user already answers at the address.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use betterstudio_core::channel::{self, ChannelOptions};
use betterstudio_core::dispatch::{DEFAULT_IDEMPOTENCY_CAP, Dispatcher};
use betterstudio_core::registry::Registry;
use betterstudio_core::session::SessionTable;
use betterstudio_core::state::DAEMON_VERSION;
use betterstudio_protocol::channel::{ADDRESS_ENV, Address};

const USAGE: &str = "\
Usage: betterstudio-daemon run
       betterstudio-daemon --help

Runs the BetterStudio core daemon in the foreground until Ctrl-C, SIGTERM or a daemon.shutdown
request. It listens on a Unix socket (macOS, Linux) or a named pipe (Windows) that only the
current user can reach. Set BETTERSTUDIO_DAEMON_ADDR to use another socket path or pipe name.

Exit codes: 0 stopped cleanly, 1 couldn't start (including an address held by another user),
3 already running at this address.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["run"] => run(),
        ["--help" | "-h" | "help"] => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(1)
        }
    }
}

fn log(message: &str) {
    eprintln!("betterstudio-daemon: {message}");
}

fn run() -> ExitCode {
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
    let code = runtime.block_on(serve());
    // `serve` has already waited up to the drain timeout for in-flight requests. A handler
    // still running now is stuck on a blocking thread that dropping the runtime would wait for
    // without end, so give it at most a short grace and exit (decision 0006 rule 5).
    runtime.shutdown_timeout(EXIT_GRACE);
    code
}

/// How long the runtime waits, after the drain, for blocking work that is still running.
const EXIT_GRACE: Duration = Duration::from_secs(1);

async fn serve() -> ExitCode {
    let address = match channel::daemon_address() {
        Ok(address) => address,
        Err(err) => {
            log(&format!("couldn't work out the address: {err}"));
            return ExitCode::from(err.exit_code());
        }
    };
    let shown = show_address(&address);
    let listener = match channel::bind(&address).await {
        Ok(listener) => listener,
        Err(err) => {
            log(&format!("couldn't listen on {shown}: {err}"));
            return ExitCode::from(err.exit_code());
        }
    };

    let dispatcher = Arc::new(Dispatcher::new(
        Registry::builtin(),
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
    channel::serve(listener, dispatcher, ChannelOptions::default()).await;
    log("stopped");
    ExitCode::SUCCESS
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
