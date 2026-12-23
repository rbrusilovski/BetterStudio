//! What macOS says about processes and memory. Each block of `unsafe` code says why it is sound.

use std::ffi::c_int;

/// The memory of this computer.
pub(super) fn memory() -> Option<u64> {
    // SAFETY: `sysconf` only takes a number, and gives -1 for one it doesn't know.
    let (pages, bytes) = unsafe {
        (
            libc::sysconf(libc::_SC_PHYS_PAGES),
            libc::sysconf(libc::_SC_PAGESIZE),
        )
    };
    let (pages, bytes) = (u64::try_from(pages).ok()?, u64::try_from(bytes).ok()?);
    pages.checked_mul(bytes).filter(|memory| *memory > 0)
}

/// What a process uses, as Activity Monitor counts it, in bytes.
pub(super) fn used(pid: i32) -> Option<u64> {
    // SAFETY: the structure holds only numbers, for which zero is fine.
    let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a valid, writable structure of the kind the second argument names. It goes
    // no further than that structure.
    let failed =
        unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, (&raw mut info).cast()) };
    (failed == 0).then_some(info.ri_phys_footprint)
}

/// The processes of a group.
pub(super) fn running(group: i32) -> Option<Vec<i32>> {
    let mut found: Vec<c_int> = vec![0; 1024];
    // SAFETY: the buffer is writable and has the size given, in bytes.
    let count = unsafe {
        libc::proc_listpgrppids(
            group,
            found.as_mut_ptr().cast(),
            size_of_val(&found[..]) as c_int,
        )
    };
    found.truncate(usize::try_from(count).ok()?);
    found.retain(|pid| *pid > 0);
    Some(found)
}
