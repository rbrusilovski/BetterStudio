//! Test-only: a program that behaves as badly as its first argument says, for the tests of what
//! stops it. `<mode> [<value>] [<pids file>]`:
//!
//! - `say <n>`: writes `n` letters to stdout and exits.
//! - `hang <pids file>`: ignores every polite request to stop, starts a second program that does
//!   the same, writes both process IDs to the file, and never ends by itself.
//! - `leave <pids file>`: as `hang`, but it exits at once and leaves the second one running.
//! - `crash`: complains on stderr and exits 3.
//! - `flood`: writes to stdout without end.
//!
//! Whatever happens, no copy lives longer than a minute, so a failing test leaves nothing behind.

use std::io::Write;
use std::process::{Command, Stdio, exit};
use std::time::Duration;

fn main() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(60));
        exit(9);
    });
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |n: usize| args.get(n).map(String::as_str).unwrap_or_default();
    let mut stdout = std::io::stdout();
    match arg(0) {
        "say" => {
            let text = "x".repeat(arg(1).parse().expect("a number"));
            stdout.write_all(text.as_bytes()).unwrap();
        }
        "hang" => {
            deaf("hang-deaf", arg(1));
            hang();
        }
        "hang-deaf" => {
            start_second(arg(1));
            hang();
        }
        "leave" => {
            start_second(arg(1));
            print!("left");
        }
        "wait" => hang(),
        "crash" => {
            eprintln!("it broke");
            exit(3);
        }
        "flood" => while stdout.write_all(&[b'x'; 4096]).is_ok() {},
        other => panic!("unknown mode {other:?}"),
    }
}

fn hang() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Runs this program again, in this process, with the polite signals ignored: a shell can turn
/// them off, and what it starts inherits that. Windows has no polite request for a program without
/// a window or console, so there it goes on as it is.
#[cfg(unix)]
fn deaf(mode: &str, pids: &str) {
    use std::os::unix::process::CommandExt;
    let err = Command::new("/bin/sh")
        .args(["-c", "trap '' HUP INT TERM; exec \"$0\" \"$@\""])
        .arg(std::env::current_exe().unwrap())
        .args([mode, pids])
        .exec();
    panic!("couldn't start again: {err}");
}

#[cfg(windows)]
fn deaf(_mode: &str, pids: &str) {
    start_second(pids);
}

/// Starts the second program, which keeps this one's stdout open, and writes both process IDs.
#[allow(clippy::zombie_processes)] // Leaving it behind is the point.
fn start_second(pids: &str) {
    let second = Command::new(std::env::current_exe().unwrap())
        .arg("wait")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    // Renamed into place, so a test never reads half of it.
    let half = format!("{pids}.half");
    std::fs::write(&half, format!("{} {}", std::process::id(), second.id())).unwrap();
    std::fs::rename(&half, pids).unwrap();
}
