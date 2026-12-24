//! Test-only: a program that behaves as badly as its first argument says, for the tests of what
//! stops it. `<mode> [<value>] [<pids file>]`:
//!
//! - `say <n>`: writes `n` letters to stdout and exits.
//! - `hang <pids file>`: ignores every polite request to stop, starts a second program that does
//!   the same, writes both process IDs to the file, and never ends by itself. Until it exits, each
//!   holds a lock on `<pids file>.<its ID>.alive`.
//! - `leave <pids file>`: as `hang`, but it exits at once and leaves the second one running.
//! - `crash`: complains on stderr and exits 3.
//! - `flood`: writes to stdout without end.
//! - `escape`: says `half`, leaves its group in a way nothing finds, and exits while that one still
//!   holds stdout open for some seconds. Not on Windows, where nothing can leave.
//! - `escape-quietly`: the same, but that one holds only stderr.
//! - `relay <ms> <file>`: starts three programs that each start a next one and exit, without end,
//!   and add a byte to the file each time; it exits itself after `ms`. So at any instant something
//!   is just starting something else.
//! - `big <pids file>`: as `hang`, with many threads and much memory, so it takes a while to die.
//! - `eat`: uses more and more memory, up to 2 GB, and then hangs.
//! - `eat-some <n>`: uses `n` MB, keeps them for three seconds, and exits.
//! - `eat-second`: starts a second program that does.
//! - `env`: writes the names of its environment variables, one on each line, and then its folder.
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
        "big" => {
            for _ in 0..8 {
                std::thread::spawn(|| {
                    let memory = vec![1u8; 64 * 1024 * 1024];
                    hang_with(&memory)
                });
            }
            std::thread::sleep(Duration::from_millis(500));
            start_second(arg(1));
            hang();
        }
        "eat" => {
            let mut eaten = Vec::new();
            for _ in 0..200 {
                eaten.push(vec![1u8; 10 << 20]);
                std::thread::sleep(Duration::from_millis(5));
            }
            std::hint::black_box(&eaten);
            hang();
        }
        "eat-some" => {
            let mut eaten = Vec::new();
            for _ in 0..arg(1).parse().expect("a number") {
                eaten.push(vec![1u8; 1 << 20]);
            }
            std::thread::sleep(Duration::from_secs(3));
            std::hint::black_box(&eaten);
        }
        "eat-second" => {
            let program = std::env::current_exe().unwrap();
            let _ = Command::new(program).arg("eat").status();
        }
        "leave" => {
            start_second(arg(1));
            print!("left");
        }
        "wait" => {
            let _alive = hold_alive(arg(1));
            // Renamed into place, so a test never reads half of it.
            let half = format!("{}.half", arg(1));
            std::fs::write(&half, format!("{} {}", arg(2), std::process::id())).unwrap();
            std::fs::rename(&half, arg(1)).unwrap();
            hang();
        }
        "crash" => {
            eprintln!("it broke");
            exit(3);
        }
        "flood" => while stdout.write_all(&[b'x'; 4096]).is_ok() {},
        "escape" => {
            print!("half");
            escape(Stdio::inherit());
        }
        "escape-quietly" => {
            print!("whole");
            escape(Stdio::null());
        }
        "relay" => {
            for _ in 0..3 {
                next_in_relay(arg(2), "0");
            }
            std::thread::sleep(Duration::from_millis(arg(1).parse().expect("a number")));
        }
        "relay-next" => {
            let mut options = std::fs::OpenOptions::new();
            let mut file = options.append(true).create(true).open(arg(1)).unwrap();
            file.write_all(b".").unwrap();
            // An end, so that a failing test leaves nothing behind.
            let turn: u32 = arg(2).parse().expect("a number");
            if turn < 20_000 {
                next_in_relay(arg(1), &(turn + 1).to_string());
            }
        }
        "env" => {
            for (name, _) in std::env::vars_os() {
                println!("{}", name.to_string_lossy());
            }
            println!("{}", std::env::current_dir().unwrap().display());
        }
        other => panic!("unknown mode {other:?}"),
    }
}

#[allow(clippy::zombie_processes)] // Nobody waits for it on purpose.
fn next_in_relay(file: &str, turn: &str) {
    Command::new(std::env::current_exe().unwrap())
        .args(["relay-next", file, turn])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
}

/// Starts a program in a group of its own, which holds this one's stderr, and `stdout`, for 5
/// seconds.
#[cfg(unix)]
#[allow(clippy::zombie_processes)] // Leaving it behind is the point.
fn escape(stdout: Stdio) {
    use std::os::unix::process::CommandExt;
    let mut sleep = Command::new("/bin/sleep");
    sleep.arg("5").stdout(stdout).process_group(0);
    sleep.spawn().unwrap();
}

#[cfg(windows)]
fn escape(_stdout: Stdio) {}

fn hang_with(memory: &[u8]) -> ! {
    std::hint::black_box(memory);
    hang()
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

/// Starts the second program, which keeps this one's stdout open, and returns once that one has
/// written both process IDs. By then both hold their locks.
#[allow(clippy::zombie_processes)] // Leaving it behind is the point.
fn start_second(pids: &str) {
    // Not closed before this program exits.
    std::mem::forget(hold_alive(pids));
    Command::new(std::env::current_exe().unwrap())
        .args(["wait", pids, &std::process::id().to_string()])
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    while !std::path::Path::new(pids).exists() {
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Locks this program's `.alive` file for as long as it is open. An ID alone can't tell a program that
/// runs from one that has finished: Windows can still list it, or have given its ID to another.
fn hold_alive(pids: &str) -> std::fs::File {
    let path = format!("{pids}.{}.alive", std::process::id());
    let file = std::fs::File::create(path).unwrap();
    file.lock().unwrap();
    file
}
