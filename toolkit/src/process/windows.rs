//! Windows: a job object.
//!
//! The program starts suspended and joins the job before its first instruction, so nothing it
//! starts can be outside. The job kills all it holds when its last handle closes, and this process
//! has the only one, so everything ends when this process does, however it ends.
//!
//! One gap: if this process is killed in the instant between starting the program and putting it
//! in the job, the program stays, suspended, having done nothing.
//!
//! Each block of `unsafe` code says why it is sound.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::{ChildExt, CommandExt};
use std::process::{Child, Command};
use std::thread;
use std::time::Instant;

use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_JOB_MEMORY,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED, ResumeThread};

use super::{GONE_WAIT, POLL};

pub(super) struct Group {
    job: OwnedHandle,
    child: Child,
    ended: bool,
}

impl Group {
    /// Starts `command` inside a new job.
    pub(super) fn start(
        mut command: Command,
        _ends: Instant,
        memory: Option<u64>,
    ) -> io::Result<Self> {
        let job = new_job(memory)?;
        let child = command
            .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW)
            .spawn()?;
        let mut group = Self {
            job,
            child,
            ended: false,
        };
        // SAFETY: both handles are open and owned by `group`, which outlives the call.
        let joined = unsafe {
            AssignProcessToJobObject(group.job.as_raw_handle(), group.child.as_raw_handle())
        };
        // SAFETY: the thread handle is the child's own, open for as long as `group.child`.
        let resumed = joined != 0
            && unsafe { ResumeThread(group.child.main_thread_handle().as_raw_handle()) }
                != u32::MAX;
        if resumed {
            return Ok(group);
        }
        let err = io::Error::last_os_error();
        // It may not be in the job, so it is killed by itself as well.
        let _ = group.child.kill();
        Err(err)
    }

    pub(super) fn child(&mut self) -> &mut Child {
        &mut self.child
    }

    /// Kills everything in the job and waits until it is gone. `false` if that couldn't be
    /// confirmed in time.
    pub(super) fn end(&mut self) -> bool {
        if self.ended {
            return true;
        }
        self.ended = true;
        // SAFETY: the job handle is open and owned by `self`.
        unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) };
        let deadline = Instant::now() + GONE_WAIT;
        loop {
            if matches!(self.child.try_wait(), Ok(Some(_))) && self.running() == Some(0) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(POLL);
        }
    }

    /// The most memory the job has used, in bytes, as far as Windows says.
    pub(super) fn memory(&mut self) -> u64 {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: `info` is a valid, writable structure of the class and size given, and the job
        // handle is open and owned by `self`.
        let ok = unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return 0;
        }
        info.PeakJobMemoryUsed as u64
    }

    /// How many processes in the job are still running, if Windows says.
    fn running(&self) -> Option<u32> {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: `info` is a valid, writable structure of the class and size given, and the job
        // handle is open and owned by `self`.
        let ok = unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then_some(info.ActiveProcesses)
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.end();
    }
}

/// The memory of this computer.
pub(super) fn memory() -> Option<u64> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is a valid, writable structure that says its own size.
    let ok = unsafe { GlobalMemoryStatusEx(&raw mut status) };
    (ok != 0).then_some(status.ullTotalPhys)
}

/// A job that kills all it holds when its last handle closes, and that nothing may leave. Windows
/// gives it a quarter more than `memory` and then refuses, because it promises memory the moment a
/// program asks, and that could leave none for other programs before anyone looks.
fn new_job(memory: Option<u64>) -> io::Result<OwnedHandle> {
    // SAFETY: null attributes and a null name are allowed: a job without a name, whose handle no
    // child inherits.
    let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call gave a new, open handle that nothing else owns.
    let job = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if let Some(memory) = memory {
        limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_JOB_MEMORY;
        limits.JobMemoryLimit = usize::try_from(memory / 4 * 5).unwrap_or(usize::MAX);
    }
    // SAFETY: `limits` is a valid structure of the class and size given, and the handle is open.
    let ok = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}
