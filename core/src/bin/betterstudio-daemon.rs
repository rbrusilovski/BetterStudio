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

use betterstudio_core::daemon::run;

const USAGE: &str = "\
Usage: betterstudio-daemon run
       betterstudio-daemon --help

Runs the BetterStudio core daemon in the foreground until Ctrl-C, SIGTERM or a daemon.shutdown
request. It listens on a Unix socket (macOS, Linux) or a named pipe (Windows) that only the
current user can reach. Set BETTERSTUDIO_DAEMON_ADDR to use another socket path or pipe name.

Exit codes: 0 stopped cleanly, 1 couldn't start (including an address held by another user),
3 already running at this address.";

fn main() -> ExitCode {
    if let Some(code) = betterstudio_core::tools::read_if_asked() {
        return code;
    }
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
