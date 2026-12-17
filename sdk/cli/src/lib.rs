//! The `betterstudio` command (decision 0008): BetterStudio's CLI front door to the core
//! daemon, and its MCP server ([`mcp`], `betterstudio mcp`). Code both share with later clients
//! lives in `betterstudio_sdk::frontdoor`; this crate holds the argument parsing, rendering,
//! starting the daemon ([`daemon::ensure_daemon`], [`daemon::ensure_session`]) and `connect`'s
//! `init` through `betterstudio-core`.

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod args;
pub mod connect;
pub mod daemon;
pub mod doctor;
pub mod mcp;
pub mod op;
pub mod output;
pub mod sync;

use std::process::ExitCode;

use betterstudio_sdk::frontdoor::{FrontDoorError, exit};
use clap::Parser;
use clap::error::ErrorKind;

use crate::args::{Cli, Command, DaemonCommand, OpCommand, SyncCommand};
use crate::output::Output;

/// Parses the command line, runs the command and returns its exit code (decision 0008 rule 6).
pub fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => return usage_error(&err),
    };
    let command = match cli.command {
        // The daemon itself, with betterstudio-daemon's exit codes (0008 rule 2).
        Command::Daemon(DaemonCommand::Run) => return betterstudio_core::daemon::run(),
        // The MCP server, with its own runtime: stdout is the MCP protocol, so `--json` and the
        // human text don't apply (0008 rule 12).
        Command::Mcp(args) => return mcp::main(args),
        command => command,
    };
    let out = Output { json: cli.json };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            let err = FrontDoorError::local(format!("couldn't start the async runtime: {err}"));
            return ExitCode::from(out.fail(&err));
        }
    };
    ExitCode::from(runtime.block_on(run(out, command)))
}

async fn run(out: Output, command: Command) -> u8 {
    match command {
        Command::Doctor(args) => doctor::run(out, args).await,
        Command::Connect(args) => connect::run(out, args).await,
        Command::Sync(SyncCommand::Status(args)) => sync::run(out, args).await,
        Command::Sync(SyncCommand::Map(args)) => sync::map(out, args),
        Command::Daemon(DaemonCommand::Run) => unreachable!("handled before the runtime starts"),
        Command::Daemon(DaemonCommand::Start) => daemon::start(out).await,
        Command::Daemon(DaemonCommand::Stop) => daemon::stop(out).await,
        Command::Daemon(DaemonCommand::Status) => daemon::status(out).await,
        Command::Op(OpCommand::List) => op::list(out).await,
        Command::Op(OpCommand::Describe(args)) => op::describe(out, args).await,
        Command::Op(OpCommand::Run(args)) => op::run(out, args).await,
        Command::Mcp(_) => unreachable!("handled before the runtime starts"),
    }
}

/// Help and version go to stdout with exit 0. A usage error exits 2; with `--json` anywhere on
/// the command line it prints one JSON error object instead of clap's text (0008 rule 5).
fn usage_error(err: &clap::Error) -> ExitCode {
    match err.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
            let _ = err.print();
            ExitCode::SUCCESS
        }
        _ => {
            let json = std::env::args_os().any(|arg| arg == "--json");
            if json {
                let message = err.to_string();
                let message = message.trim_end().to_string();
                Output { json: true }.json(&FrontDoorError::invalid(message).report());
            } else {
                let _ = err.print();
            }
            ExitCode::from(exit::INVALID)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_sdk_and_core_name_the_same_config_folder() {
        assert_eq!(
            betterstudio_sdk::frontdoor::studio::CONFIG_DIR,
            betterstudio_core::project::CONFIG_DIR
        );
    }

    /// The front doors' read timeout allows for the daemon's longest `sync.write_script` wait
    /// (decision 0009 rule 9). The sdk can't depend on core, so the 30 s cap is written in both;
    /// this ties them together.
    #[test]
    fn the_front_doors_and_the_daemon_cap_a_script_wait_alike() {
        assert_eq!(
            betterstudio_sdk::frontdoor::MAX_SCRIPT_WAIT_SECONDS,
            u64::from(betterstudio_core::ops::sync::write::MAX_WAIT_SECONDS)
        );
    }
}
