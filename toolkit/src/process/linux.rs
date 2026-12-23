//! What Linux says about processes and memory, in the files under `/proc`.

use std::fs;

/// The memory of this computer, or of the container this runs in if that has less.
pub(super) fn memory() -> Option<u64> {
    let said = fs::read_to_string("/proc/meminfo").ok()?;
    let all = kilobytes(&said, "MemTotal:")?;
    let limits = [
        "/sys/fs/cgroup/memory.max",
        "/sys/fs/cgroup/memory/memory.limit_in_bytes",
    ];
    let limits = limits.iter().filter_map(|file| {
        let said = fs::read_to_string(file).ok()?;
        said.trim().parse::<u64>().ok()
    });
    Some(limits.fold(all, u64::min))
}

/// What a process uses that isn't in a file, in bytes.
pub(super) fn used(pid: i32) -> Option<u64> {
    let said = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let one = |name| kilobytes(&said, name);
    // Some systems don't tell the kinds apart.
    let resident = match one("RssAnon:") {
        Some(own) => own + one("RssShmem:").unwrap_or(0),
        None => one("VmRSS:")?,
    };
    Some(resident + one("VmSwap:").unwrap_or(0))
}

fn kilobytes(said: &str, name: &str) -> Option<u64> {
    let line = said.lines().find_map(|line| line.strip_prefix(name))?;
    let number: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(number * 1024)
}

/// The processes of a group that still run. The dead nobody has waited for yet still belong to it:
/// the guard always, and whatever a program left behind until the system gets to it, which in some
/// containers is seconds later or never. `None` if they can't be listed.
pub(super) fn running(group: i32) -> Option<Vec<i32>> {
    let group = group.to_string();
    let running = fs::read_dir("/proc").ok()?.flatten().filter_map(|process| {
        let pid: i32 = process.file_name().to_str()?.parse().ok()?;
        // "<pid> (<name>) <state> <parent> <group> …", where the name can hold anything.
        let stat = fs::read(process.path().join("stat")).ok()?;
        let stat = String::from_utf8_lossy(&stat);
        let mut fields = stat.rsplit(')').next().unwrap_or_default().split(' ');
        let state = fields.nth(1).unwrap_or_default();
        let ours = fields.nth(1) == Some(&group);
        // A program whose first thread is dead reads as dead while others still run.
        let threads = fields.nth(14).and_then(|n| n.parse::<u32>().ok());
        let is_dead = matches!(state, "Z" | "X") && threads.unwrap_or(0) <= 1;
        (ours && !is_dead).then_some(pid)
    });
    Some(running.collect())
}

/// Has Linux choose this process first, not the one that started it, if the computer runs out of
/// memory all the same.
pub(super) fn choose_first(pid: u32) {
    let _ = fs::write(format!("/proc/{pid}/oom_score_adj"), "1000");
}
