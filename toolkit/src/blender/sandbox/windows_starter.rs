//! The process that starts Blender in its AppContainer, waits for it and ends as it does.
//!
//! It makes the desktop Blender gets, in a window station that isn't the person's. From a desktop in the
//! person's, Blender could open theirs, read the titles of its windows and see the screen. Then it starts
//! Blender stopped, looks from outside whether Windows really holds it as it was asked to, and only then
//! lets it go.
//!
//! It says nothing on stdout or stderr, which are Blender's. Whether Blender was started, it writes to a file
//! that Blender can't reach.
//!
//! Each block of `unsafe` code says why it is sound. What is made here and isn't closed goes with the
//! process, which is there for this alone.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Seek, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::process::ExitCode;
use std::ptr;

use windows_sys::Win32::Foundation::{GENERIC_ALL, HANDLE, LocalFree, WAIT_OBJECT_0};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::Isolation::DeriveAppContainerSidFromAppContainerName;
use windows_sys::Win32::Security::{
    AccessCheck, DeriveCapabilitySidsFromName, DuplicateToken, EqualSid, GENERIC_MAPPING,
    GetTokenInformation, PRIVILEGE_SET, PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES,
    SID_AND_ATTRIBUTES, SecurityIdentification, TOKEN_APPCONTAINER_INFORMATION, TOKEN_DUPLICATE,
    TOKEN_GROUPS, TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TokenAppContainerSid, TokenCapabilities,
    TokenIsAppContainer,
};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    CreateDesktopW, CreateWindowStationW, GetUserObjectInformationW, SetProcessWindowStation,
    UOI_NAME,
};
use windows_sys::Win32::System::SystemServices::{
    MAXIMUM_ALLOWED, PROCESS_MITIGATION_CHILD_PROCESS_POLICY, SE_GROUP_ENABLED,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CreateProcessW, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
    GetProcessMitigationPolicy, INFINITE, InitializeProcThreadAttributeList, OpenProcessToken,
    PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, ProcessChildProcessPolicy,
    ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

use super::{text_at, wide, worked};

/// The argument that makes the program a starter. After it come the profile's name, the file for its word,
/// Blender's folder to run in, Blender itself and its arguments.
pub(super) const START: &str = "start-blender-for-the-daemon";

/// Its word when Blender was started. Any other says why not.
pub(super) const STARTED: &str = "started";

/// Without the first, Blender can't load its libraries. Without the second, which lets it ask for Windows'
/// services, it takes a second longer to start.
const CAPABILITIES: [&str; 2] = ["registryRead", "lpacCom"];

/// Every less privileged AppContainer.
const ALL_OF_THEM: &str = "S-1-15-2-2";

/// To make a desktop in a window station (WINSTA_CREATEDESKTOP) and to read the station's name
/// (WINSTA_READATTRIBUTES).
const MAKE_AND_NAME: u32 = 0x0008 | 0x0002;

/// What Blender may do with the station: read who may use it (READ_CONTROL), share short texts, by a number that
/// Windows gives each (WINSTA_ACCESSGLOBALATOMS), and read its name (WINSTA_READATTRIBUTES). Measured with
/// 5.2.5: without either of the first two, Windows ends it before it starts; without the third, it takes 0.9
/// seconds longer; no other made a difference. So not the clipboard, which every run could read.
///
/// All of this sign-in's runs share the station, and so do ordinary programs with a sandbox of their own, such as
/// browsers. The rights are of whoever made it first. If that was another program, they can be wider than these,
/// and nothing checks that.
const STATION: &str = "0x20022";

/// PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT, which makes it a less privileged one.
const LESS_PRIVILEGED: u32 = 1;
/// PROCESS_CREATION_CHILD_PROCESS_RESTRICTED
const NO_CHILD: u32 = 1;

/// Starts Blender, waits for it and gives its exit code, if this program was started for that.
pub fn start_if_asked() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(OsStr::new(START)) {
        return None;
    }
    // Blender gets this from its parent. Without it, Windows shows the person a box when Blender can't start
    // or breaks down, and waits for their answer.
    // SAFETY: the call only takes a number.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
    let mut next = || args.next().unwrap_or_default();
    let (profile, word, folder, program) = (next(), next(), next(), next());
    let more: Vec<OsString> = args.collect();
    // Only ever a new file, so this argument can't be used to overwrite another. Without one the daemon hears
    // that this broke down.
    let Ok(mut word) = File::create_new(word) else {
        return Some(ExitCode::FAILURE);
    };
    let started = sid_of(&profile).and_then(|sid| {
        let desktop = own_desktop(sid).map_err(because("it got no desktop of its own"))?;
        let blender = start(
            sid,
            desktop,
            &AS_DECIDED,
            Path::new(&folder),
            &program,
            &more,
        )?;
        blender.is_held()?;
        // Before it runs, so that this is there however it ends.
        word.write_all(STARTED.as_bytes())?;
        blender.run()
    });
    match started {
        // Not every code of Windows fits in an `ExitCode`.
        Ok(code) => std::process::exit(code.cast_signed()),
        Err(err) => {
            let _ = word.set_len(0);
            let _ = word.rewind();
            let _ = word.write_all(err.to_string().as_bytes());
            Some(ExitCode::FAILURE)
        }
    }
}

/// Says what couldn't be done, with Windows' reason.
fn because(what: &'static str) -> impl Fn(io::Error) -> io::Error {
    move |err| io::Error::other(format!("{what}: {err}"))
}

/// Windows' error for the last call, if that gave 0.
fn unless_zero(result: i32) -> io::Result<()> {
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Blender, started but stopped before its first instruction. It ends when this is dropped before
/// [`Started::run`] is through.
struct Started {
    process: HANDLE,
    thread: HANDLE,
    /// The AppContainer it has to be in, and the capabilities it may have there.
    container: PSID,
    capabilities: [PSID; 2],
}

impl Drop for Started {
    fn drop(&mut self) {
        // SAFETY: the handle is Blender's own and open. If it has ended by itself, this does nothing.
        unsafe { TerminateProcess(self.process, 1) };
    }
}

/// The SID of a profile's AppContainer.
fn sid_of(profile: &OsStr) -> io::Result<PSID> {
    let mut sid = ptr::null_mut();
    // SAFETY: the name ends in a zero, and `sid` is a place for the result.
    worked(unsafe { DeriveAppContainerSidFromAppContainerName(wide(profile).as_ptr(), &mut sid) })
        .map_err(because("Windows doesn't know its profile"))?;
    Ok(sid)
}

/// What a program in the AppContainer may do.
struct Rights {
    capabilities: &'static [&'static str],
    less_privileged: bool,
    may_start_programs: bool,
}

/// Decision 0020, rule 4. Only a test asks for others, to see [`Started::is_held`] refuse them.
const AS_DECIDED: Rights = Rights {
    capabilities: &CAPABILITIES,
    less_privileged: true,
    may_start_programs: false,
};

/// Starts Blender in the AppContainer `sid` and on `desktop`, stopped before its first instruction.
fn start(
    sid: PSID,
    mut desktop: Vec<u16>,
    rights: &Rights,
    folder: &Path,
    program: &OsStr,
    args: &[OsString],
) -> io::Result<Started> {
    let enabled = rights.capabilities.iter().map(|name| {
        Ok(SID_AND_ATTRIBUTES {
            Sid: capability(name)?,
            Attributes: SE_GROUP_ENABLED as u32,
        })
    });
    let mut enabled = enabled.collect::<io::Result<Vec<_>>>()?;
    let capabilities = [capability(CAPABILITIES[0])?, capability(CAPABILITIES[1])?];
    let container = SECURITY_CAPABILITIES {
        AppContainerSid: sid,
        Capabilities: enabled.as_mut_ptr(),
        CapabilityCount: enabled.len() as u32,
        Reserved: 0,
    };
    let (program, folder) = (wide(program), wide(folder));
    let mut line = command_line(&program, args);
    let mut made = PROCESS_INFORMATION::default();
    // SAFETY: every pointer is to something that lives until after CreateProcessW: the attribute list keeps
    // only pointers to `container`, `handles` and the two constants. Its buffer has the size that Windows
    // asked for. All texts end in a zero.
    unsafe {
        let handles = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
            .map(|which| GetStdHandle(which));
        let mut size = 0;
        InitializeProcThreadAttributeList(ptr::null_mut(), 4, 0, &mut size);
        let mut buffer = vec![0u64; size.div_ceil(8)];
        let list = buffer.as_mut_ptr().cast();
        unless_zero(InitializeProcThreadAttributeList(list, 4, 0, &mut size))?;
        let set = |what: u32, value: *const core::ffi::c_void, size: usize| {
            let (was, was_size) = (ptr::null_mut(), ptr::null());
            unless_zero(UpdateProcThreadAttribute(
                list,
                0,
                what as usize,
                value,
                size,
                was,
                was_size,
            ))
        };
        set(
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
            ptr::from_ref(&container).cast(),
            size_of_val(&container),
        )?;
        // Blender gets these three handles and no other.
        set(
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
            handles.as_ptr().cast(),
            size_of_val(&handles),
        )?;
        if !rights.may_start_programs {
            set(
                PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
                ptr::from_ref(&NO_CHILD).cast(),
                size_of_val(&NO_CHILD),
            )?;
        }
        if rights.less_privileged {
            set(
                PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
                ptr::from_ref(&LESS_PRIVILEGED).cast(),
                size_of_val(&LESS_PRIVILEGED),
            )?;
        }
        let mut start = STARTUPINFOEXW::default();
        start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        start.StartupInfo.hStdInput = handles[0];
        start.StartupInfo.hStdOutput = handles[1];
        start.StartupInfo.hStdError = handles[2];
        start.StartupInfo.lpDesktop = desktop.as_mut_ptr();
        start.lpAttributeList = list;
        unless_zero(CreateProcessW(
            program.as_ptr(),
            line.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED,
            ptr::null(),
            folder.as_ptr(),
            ptr::from_ref(&start).cast(),
            &mut made,
        ))
        .map_err(because("Windows didn't start Blender in it"))?;
    }
    Ok(Started {
        process: made.hProcess,
        thread: made.hThread,
        container: sid,
        capabilities,
    })
}

impl Started {
    /// Looks whether Windows holds it as it was asked to: in this AppContainer, a less privileged one, with
    /// these capabilities and no others, and with no right to start a program. The check from inside sees
    /// only some of what depends on that.
    fn is_held(&self) -> io::Result<()> {
        let mut token = ptr::null_mut();
        // SAFETY: the process is there, and `token` is a place for the result.
        unless_zero(unsafe {
            OpenProcessToken(self.process, TOKEN_QUERY | TOKEN_DUPLICATE, &mut token)
        })
        .map_err(because("Windows doesn't show how it holds Blender"))?;
        let ask = |what| {
            token_says(token, what).map_err(because("Windows doesn't say how it holds Blender"))
        };
        if ask(TokenIsAppContainer)?[0] as u32 == 0 {
            return Err(io::Error::other(
                "Windows didn't put Blender in an AppContainer",
            ));
        }
        let gets = rights_among_appcontainers(token)
            .map_err(because("Windows doesn't say what it lets Blender do"))?;
        if gets != FOR_LESS_PRIVILEGED {
            return Err(io::Error::other(
                "Windows didn't put Blender in a less privileged AppContainer",
            ));
        }
        let (container, groups) = (ask(TokenAppContainerSid)?, ask(TokenCapabilities)?);
        let mut policy = PROCESS_MITIGATION_CHILD_PROCESS_POLICY::default();
        // SAFETY: Windows filled both buffers with these structures, whose pointers lead into the same
        // buffers, and says how many groups there are. The buffers are aligned for them. `policy` has the
        // class and size given, and is only read as the number it is.
        let (is_its_own, has_only, starts_nothing) = unsafe {
            let container = &*container.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>();
            let groups = groups.as_ptr().cast::<TOKEN_GROUPS>();
            let count = (*groups).GroupCount as usize;
            let first = ptr::addr_of!((*groups).Groups).cast::<SID_AND_ATTRIBUTES>();
            let groups = std::slice::from_raw_parts(first, count);
            let is_one = |sid| (self.capabilities.iter()).any(|known| EqualSid(sid, *known) != 0);
            unless_zero(GetProcessMitigationPolicy(
                self.process,
                ProcessChildProcessPolicy,
                ptr::from_mut(&mut policy).cast(),
                size_of_val(&policy),
            ))
            .map_err(because("Windows doesn't say what Blender may start"))?;
            (
                EqualSid(container.TokenAppContainer, self.container) != 0,
                groups.iter().all(|group| is_one(group.Sid)),
                policy.Anonymous.Flags & NO_CHILD != 0,
            )
        };
        if !(is_its_own && has_only && starts_nothing) {
            return Err(io::Error::other(
                "Windows gives Blender more rights in it than it was asked to",
            ));
        }
        Ok(())
    }

    /// Lets it go, and gives its exit code once it has ended.
    fn run(self) -> io::Result<u32> {
        let mut code = 0;
        // SAFETY: both handles are Blender's own and open, and `code` is a place for the result.
        unsafe {
            if ResumeThread(self.thread) == u32::MAX
                || WaitForSingleObject(self.process, INFINITE) != WAIT_OBJECT_0
            {
                return Err(io::Error::last_os_error());
            }
            unless_zero(GetExitCodeProcess(self.process, &mut code))?;
        }
        Ok(code)
    }
}

/// What a token says of one thing, in a buffer that is aligned for any structure.
fn token_says(token: HANDLE, what: TOKEN_INFORMATION_CLASS) -> io::Result<Vec<u64>> {
    let mut said = vec![0u64; 512];
    let mut length = 0;
    // SAFETY: the token is open, and the buffer has the size given.
    unless_zero(unsafe {
        let size = size_of_val(&said[..]) as u32;
        GetTokenInformation(token, what, said.as_mut_ptr().cast(), size, &mut length)
    })?;
    Ok(said)
}

/// A right that only plain AppContainers get in [`rights_among_appcontainers`], and one that all get.
const FOR_PLAIN: u32 = 1;
const FOR_LESS_PRIVILEGED: u32 = 2;

/// Which of these two rights a program with this token gets. Windows knows a question for this
/// (`TokenIsLessPrivilegedAppContainer`), but answers it with an error.
fn rights_among_appcontainers(token: HANDLE) -> io::Result<u32> {
    // Everyone may do both, but an AppContainer also needs a right of its own: AC is every plain one.
    let rights = wide(format!(
        "O:SYG:SYD:(A;;0x3;;;WD)(A;;{FOR_PLAIN:#x};;;AC)(A;;{FOR_LESS_PRIVILEGED:#x};;;{ALL_OF_THEM})\
         S:(ML;;NW;;;LW)"
    ));
    let mapping = GENERIC_MAPPING {
        GenericRead: FOR_PLAIN | FOR_LESS_PRIVILEGED,
        GenericWrite: 0,
        GenericExecute: 0,
        GenericAll: FOR_PLAIN | FOR_LESS_PRIVILEGED,
    };
    let (mut security, mut asks) = (ptr::null_mut(), ptr::null_mut());
    let mut privileges = PRIVILEGE_SET::default();
    let mut size = size_of_val(&privileges) as u32;
    let (mut gets, mut any) = (0, 0);
    // SAFETY: the token is open and may be copied. The text ends in a zero, and the rest are places for the
    // results, with their size where Windows asks for it.
    unsafe {
        unless_zero(DuplicateToken(token, SecurityIdentification, &mut asks))?;
        unless_zero(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rights.as_ptr(),
            SDDL_REVISION_1,
            &mut security,
            ptr::null_mut(),
        ))?;
        unless_zero(AccessCheck(
            security,
            asks,
            MAXIMUM_ALLOWED,
            &mapping,
            &mut privileges,
            &mut size,
            &mut gets,
            &mut any,
        ))?;
    }
    Ok(if any == 0 { 0 } else { gets })
}

/// The SID that stands for the capability `name`.
fn capability(name: &str) -> io::Result<PSID> {
    let (mut groups, mut sids) = (ptr::null_mut(), ptr::null_mut());
    let (mut group_count, mut count) = (0, 0);
    // SAFETY: the name ends in a zero, and the rest are places for the results. The first SID is read only if
    // there is one.
    unsafe {
        unless_zero(DeriveCapabilitySidsFromName(
            wide(name).as_ptr(),
            &mut groups,
            &mut group_count,
            &mut sids,
            &mut count,
        ))
        .map_err(because("Windows doesn't know what it needs"))?;
        if count == 0 {
            return Err(io::Error::other("Windows doesn't know what it needs"));
        }
        Ok(*sids)
    }
}

/// Makes a desktop that only this account and the AppContainer `sid` may use, in a window station apart from
/// the person's. Gives the name to start a program on it. Both are there as long as this process is.
fn own_desktop(sid: PSID) -> io::Result<Vec<u16>> {
    // Windows names the station after the sign-in, so all runs share one, and other programs may use it too:
    // then it has the rights that the first of them gave it.
    let station = made_for(ALL_OF_THEM, STATION, |security| {
        // SAFETY: `security` is valid for this call.
        unsafe { CreateWindowStationW(ptr::null(), 0, MAKE_AND_NAME, security) }
    })?;
    let mut station_name = [0u16; 256];
    // The same as the profile's would do, but this one is told apart in a log.
    let name = "blender-".to_string() + &std::process::id().to_string();
    // SAFETY: the station is open, the buffer has the size given and stays longer than the calls, and the
    // texts end in a zero.
    unsafe {
        unless_zero(GetUserObjectInformationW(
            station,
            UOI_NAME,
            station_name.as_mut_ptr().cast(),
            // Its last place stays a zero.
            size_of_val(&station_name) as u32 - 2,
            ptr::null_mut(),
        ))?;
        unless_zero(SetProcessWindowStation(station))?;
        let mut text = ptr::null_mut();
        unless_zero(ConvertSidToStringSidW(sid, &mut text))?;
        let only = text_at(text).to_string_lossy().into_owned();
        LocalFree(text.cast());
        made_for(&only, "GA", |security| {
            CreateDesktopW(
                wide(&name).as_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                GENERIC_ALL,
                security,
            )
        })?;
        let mut whole = text_at(station_name.as_ptr());
        whole.push(r"\");
        whole.push(name);
        Ok(wide(whole))
    }
}

/// Has `make` make something that this account may use, and `sid` with `rights`, and nobody else.
fn made_for(
    sid: &str,
    rights: &str,
    make: impl FnOnce(*const SECURITY_ATTRIBUTES) -> HANDLE,
) -> io::Result<HANDLE> {
    // The last part lets in a program with a low integrity level, as all in an AppContainer are.
    let rights = wide(format!(
        "D:(A;;GA;;;OW)(A;;{rights};;;{sid})S:(ML;;NW;;;LW)"
    ));
    let mut security = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: ptr::null_mut(),
        bInheritHandle: 0,
    };
    // SAFETY: the text ends in a zero. Windows makes the descriptor, which is freed once, after its last use.
    unsafe {
        unless_zero(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rights.as_ptr(),
            SDDL_REVISION_1,
            &mut security.lpSecurityDescriptor,
            ptr::null_mut(),
        ))?;
        let made = make(&security);
        let error = io::Error::last_os_error();
        LocalFree(security.lpSecurityDescriptor.cast());
        if made.is_null() { Err(error) } else { Ok(made) }
    }
}

/// The line that a program written in C takes apart into `program` and `args` again.
fn command_line(program: &[u16], args: &[OsString]) -> Vec<u16> {
    const QUOTE: u16 = b'"' as u16;
    const BACKSLASH: u16 = b'\\' as u16;
    // A path holds no quotes. Its zero isn't part of it.
    let mut line = vec![QUOTE];
    line.extend(&program[..program.len() - 1]);
    line.push(QUOTE);
    for arg in args {
        line.extend([b' '.into(), QUOTE]);
        let mut backslashes = 0;
        for unit in arg.encode_wide() {
            // Backslashes count for themselves only where no quote follows them.
            if unit == QUOTE {
                line.extend(std::iter::repeat_n(BACKSLASH, backslashes + 1));
            }
            backslashes = if unit == BACKSLASH {
                backslashes + 1
            } else {
                0
            };
            line.push(unit);
        }
        line.extend(std::iter::repeat_n(BACKSLASH, backslashes));
        line.push(QUOTE);
    }
    line.push(0);
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether a program that Windows started with these rights passes for one that is held. It never runs.
    fn passes(rights: &Rights) -> Result<(), String> {
        let profile = super::super::Profile::new().unwrap();
        let sid = sid_of(profile.name.as_ref()).unwrap();
        let program = OsStr::new(r"C:\Windows\System32\cmd.exe");
        let folder = Path::new(r"C:\Windows\System32");
        let started = start(sid, wide(""), rights, folder, program, &[]).unwrap();
        started.is_held().map_err(|err| err.to_string())
    }

    #[test]
    fn a_program_that_is_held_less_than_decided_is_refused() {
        assert_eq!(passes(&AS_DECIDED), Ok(()));
        let more = "Windows gives Blender more rights in it than it was asked to";
        for (rights, expected) in [
            (
                Rights {
                    less_privileged: false,
                    ..AS_DECIDED
                },
                "Windows didn't put Blender in a less privileged AppContainer",
            ),
            (
                Rights {
                    may_start_programs: true,
                    ..AS_DECIDED
                },
                more,
            ),
            (
                Rights {
                    capabilities: &["registryRead", "lpacCom", "internetClient"],
                    ..AS_DECIDED
                },
                more,
            ),
        ] {
            assert_eq!(passes(&rights), Err(expected.to_string()));
        }
    }

    #[test]
    fn a_program_outside_an_appcontainer_or_in_another_is_refused() {
        let profile = super::super::Profile::new().unwrap();
        let other = super::super::Profile::new().unwrap();
        let [sid, other] = [&profile, &other].map(|one| sid_of(one.name.as_ref()).unwrap());
        let program = OsStr::new(r"C:\Windows\System32\cmd.exe");
        let folder = Path::new(r"C:\Windows\System32");
        let mut in_another = start(other, wide(""), &AS_DECIDED, folder, program, &[]).unwrap();
        in_another.container = sid;
        let said = in_another.is_held().unwrap_err().to_string();
        assert!(said.contains("more rights"), "{said}");

        // This program itself is in none. `ManuallyDrop`, because dropping it would end it.
        let outside = std::mem::ManuallyDrop::new(Started {
            // SAFETY: the call only gives a number that means this process.
            process: unsafe { windows_sys::Win32::System::Threading::GetCurrentProcess() },
            thread: ptr::null_mut(),
            container: sid,
            capabilities: in_another.capabilities,
        });
        let said = outside.is_held().unwrap_err().to_string();
        assert!(
            said.contains("didn't put Blender in an AppContainer"),
            "{said}"
        );
    }

    #[test]
    fn a_program_gets_each_argument_as_it_was_given() {
        let args = ["plain", "a b", "é \"x\"", r"C:\ends\", r#"\\"q\"#, ""].map(OsString::from);
        let line = command_line(&wide(r"C:\a b\blender.exe"), &args);
        let line = String::from_utf16(&line).unwrap();
        assert_eq!(
            line,
            "\"C:\\a b\\blender.exe\" \"plain\" \"a b\" \"é \\\"x\\\"\" \"C:\\ends\\\\\" \
             \"\\\\\\\\\\\"q\\\\\" \"\"\0"
        );
    }
}
