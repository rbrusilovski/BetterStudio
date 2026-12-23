//! What programs may use together ([`betterstudio_toolkit::process::shared_bytes`]). By itself, because
//! the limit is one for the whole process, and other tests' programs would count too.

use std::process::Command;
use std::time::{Duration, Instant};

use betterstudio_toolkit::process::{Ended, Finished, Limits, Over, run, share_only};

const LONG: Duration = Duration::from_secs(20);

/// Runs a program that uses `megabytes` and then hangs, or exits after a while if it may.
fn eats(megabytes: u64) -> Finished {
    let mut command = Command::new(env!("CARGO_BIN_EXE_betterstudio-toolkit-stubborn"));
    command.args(["eat-some", &megabytes.to_string()]);
    let limits = Limits {
        ends: Instant::now() + LONG,
        stdout_bytes: 1000,
        memory_bytes: Some(8 << 30),
    };
    run(command, limits).unwrap()
}

#[test]
fn programs_share_a_limit_on_their_memory() {
    share_only(400 << 20);
    // One that couldn't have its way alone either is told apart.
    let alone = eats(1000);
    assert_eq!(alone.ended, Ended::TooMuchMemory(Over::Alone));
    assert!(alone.all_gone);
    // Of two that are too much only together, the bigger one is stopped, and the other goes on.
    let (small, big) = std::thread::scope(|scope| {
        let small = scope.spawn(|| eats(180));
        let big = scope.spawn(|| eats(300));
        (small.join().unwrap(), big.join().unwrap())
    });
    assert_eq!(big.ended, Ended::TooMuchMemory(Over::Shared));
    assert!(
        matches!(small.ended, Ended::Exited(status) if status.success()),
        "{small:?}"
    );
}
