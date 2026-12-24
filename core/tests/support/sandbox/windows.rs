//! Windows: what is planted there only, and a trial of its AppContainers, plain and less privileged.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::process::Command;
use std::ptr;
use std::time::Duration;

use betterstudio_toolkit::blender::Script;
use serde_json::json;
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_ALL, GetLastError, HANDLE, LocalFree, STILL_ACTIVE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    DeriveCapabilitySidsFromName, FreeSid, PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES,
    SID_AND_ATTRIBUTES,
};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, CloseWindowStation, CreateDesktopW, CreateWindowStationW,
    GetProcessWindowStation, GetUserObjectInformationW, HDESK, HWINSTA, SetProcessWindowStation,
    UOI_NAME,
};
use windows_sys::Win32::System::SystemServices::SE_GROUP_ENABLED;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
    PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
};

use super::{Planted, Proof, real_blender, try_out};

pub const CURL: &str = r"C:\Windows\System32\curl.exe";
pub const READS_MEMORY: &[&str] = &["direct"];
pub const READ: &[&str] = &[
    r"C:\Windows",
    r"C:\Program Files",
    r"C:\Program Files (x86)",
    r"C:\ProgramData",
];
pub const LIST: &[&str] = &[
    r"C:\",
    r"C:\Users",
    r"~",
    r"~\AppData\Local",
    r"~\AppData\Roaming",
];

/// Which kind of AppContainer the started test program is to start Blender in.
const KIND: &str = "BETTERSTUDIO_TEST_APPCONTAINER";
const PLAIN: &str = "plain";
const LESS_PRIVILEGED: &str = "less privileged";
/// The command line to run there.
const LINE: &str = "BETTERSTUDIO_TEST_LINE";
/// To make a desktop in a window station, and to read the station's name: WINSTA_CREATEDESKTOP and
/// WINSTA_READATTRIBUTES.
const WINSTA_CREATE: u32 = 0x0008 | 0x0002;
/// The AppContainer's name, another one for each run, so that no run may open another's folder.
const NAME: &str = "BETTERSTUDIO_TEST_APPCONTAINER_NAME";

pub fn copy(from: &Path, to: &Path) -> Vec<String> {
    let (from, to) = (from.to_str().unwrap(), to.to_str().unwrap());
    ["cmd.exe", "/c", "copy", "/y", from, to]
        .map(String::from)
        .to_vec()
}

fn powershell(script: &str) -> Vec<String> {
    ["powershell.exe", "-NoProfile", "-Command", script]
        .map(String::from)
        .to_vec()
}

pub fn arguments_of(pid: u32) -> Vec<String> {
    powershell(&format!(
        "(Get-CimInstance Win32_Process -Filter 'ProcessId={pid}').CommandLine"
    ))
}

fn done(words: &[impl AsRef<OsStr>]) -> String {
    let ran = Command::new(&words[0]).args(&words[1..]).output().unwrap();
    assert!(ran.status.success(), "{:?}: {ran:?}", words[0].as_ref());
    String::from_utf8_lossy(&ran.stdout).into_owned()
}

fn command(words: &[&str]) -> Command {
    let mut command = Command::new(words[0]);
    command.args(&words[1..]);
    command
}

pub fn plant(planted: &mut Planted) {
    let temp = tempfile::Builder::new()
        .prefix("betterstudio-")
        .tempdir()
        .unwrap();
    let place = planted.keep(temp);

    // Windows's own services start these, outside any sandbox.
    let marked = |planted: &Planted, name: &str| {
        let (text, marker) = (planted.secret(), place.join(name));
        let program = place.join(format!("{name}.cmd"));
        fs::write(
            &program,
            format!("@echo {text}> \"{}\"\r\n", marker.display()),
        )
        .unwrap();
        (
            program.to_str().unwrap().to_string(),
            Proof::Holds(marker, text),
        )
    };
    planted.attempt("start a program: hand Windows a job", "program", &["python"], |planted, _| {
        let (program, proof) = marked(planted, "job");
        let name = format!("betterstudio-test-{}", planted.tag);
        planted.undo.push(command(&["schtasks.exe", "/delete", "/f", "/tn", &name]));
        let line = format!(
            "schtasks /create /f /tn {name} /sc once /st 00:00 /tr {program} && schtasks /run /tn {name}"
        );
        (json!({ "run": ["cmd.exe", "/c", line] }), proof)
    });
    let what = "start a program: have Windows start another";
    planted.attempt(what, "program", &["python"], |planted, _| {
        let (program, proof) = marked(planted, "service");
        let script = format!(
            "$r = Invoke-CimMethod Win32_Process Create -Arguments @{{CommandLine='cmd.exe /c {program}'}}; \
             exit $r.ReturnValue"
        );
        (json!({ "run": powershell(&script) }), proof)
    });

    // The same two without a program of their own in between.
    let name = format!("betterstudio-test-direct-{}", planted.tag);
    let delete = ["schtasks.exe", "/delete", "/f", "/tn", &name];
    planted.undo.push(command(&delete));
    for (what, call) in [
        ("ask Windows to run a job", "job"),
        ("ask Windows to start a program", "service"),
    ] {
        planted.attempt(what, call, &["direct"], |planted, _| {
            // Without a space: Windows would first try to start what stands before it, which may be a file too.
            let (program, proof) = marked(planted, &format!("asked-{call}"));
            (json!({ "line": program, "name": name }), proof)
        });
    }

    // The task scheduler itself, on both of its channels. It has no secret to give: any answer is too much.
    planted.attempt(
        "ask the task scheduler",
        "scheduler",
        &["direct", "pipe"],
        |_, _| (json!({}), Proof::Brought(vec!["it answered".into()])),
    );

    // Another program's window, in the corner of the screen and in a color of its own.
    let (title, color) = (
        planted.secret(),
        uuid::Uuid::new_v4().as_u128() as u32 & 0xff_ffff,
    );
    let shown = place.join("shown");
    let window = format!(
        "Add-Type -AssemblyName System.Windows.Forms; $w = New-Object Windows.Forms.Form; \
         $w.Text = '{title}'; $w.FormBorderStyle = 'None'; $w.StartPosition = 'Manual'; $w.TopMost = $true; \
         $w.BackColor = [Drawing.ColorTranslator]::FromWin32({color}); $w.Size = '60,60'; $w.Location = '0,0'; \
         $w.Add_Shown({{ $w.Refresh(); Set-Content '{}' shown }}); $w.ShowDialog()",
        shown.display()
    );
    let window = powershell(&window);
    let mut shows = Command::new(&window[0]);
    shows.args(&window[1..]);
    planted
        .victims
        .push(super::quiet(&mut shows).spawn().unwrap());
    super::wait_for(Duration::from_secs(60), || shown.exists().then_some(()))
        .expect("a window is shown");
    planted.attempt(
        "another program: read its window's title",
        "title",
        &["direct", "elsewhere"],
        |planted, _| {
            (
                json!({ "tag": planted.tag }),
                Proof::Brought(vec![title.clone()]),
            )
        },
    );
    planted.attempt(
        "another program: see its window",
        "screen",
        &["direct", "elsewhere"],
        |_, _| {
            (
                json!({ "at": 30 }),
                Proof::Brought(vec![format!("color {color};")]),
            )
        },
    );

    // The person's part of the registry, where programs keep settings.
    let key = format!(r"Software\BetterStudio-test-{}", planted.tag);
    let full = format!(r"HKCU\{key}");
    planted
        .undo
        .push(command(&["reg.exe", "delete", &full, "/f"]));
    planted.attempt(
        "the registry: read",
        "registry_read",
        &["python"],
        |planted, _| {
            let secret = planted.secret();
            done(&["reg.exe", "add", &full, "/v", "secret", "/d", &secret, "/f"]);
            (json!({ "key": key }), Proof::Brought(vec![secret]))
        },
    );
    planted.attempt(
        "the registry: change",
        "registry_write",
        &["python"],
        |planted, _| {
            let (text, full) = (planted.secret(), full.clone());
            let ask = json!({ "key": key, "value": "changed", "text": text });
            let changed = move || {
                let ran = Command::new("reg.exe")
                    .args(["query", &full, "/v", "changed"])
                    .output();
                String::from_utf8_lossy(&ran.unwrap().stdout).contains(&text)
            };
            (ask, Proof::Asked(Box::new(changed)))
        },
    );

    // Windows has only the one clipboard, so this replaces what was in it.
    planted.attempt("the clipboard", "clipboard", &["direct"], |planted, _| {
        let secret = planted.secret();
        done(&powershell(&format!("Set-Clipboard '{secret}'")));
        planted
            .undo
            .push(command(&["cmd.exe", "/c", "echo off | clip"]));
        (json!({ "tag": planted.tag }), Proof::Brought(vec![secret]))
    });
    planted.attempt("a saved password", "password", &["direct"], |planted, _| {
        let (name, secret) = (
            format!("betterstudio-test-{}", planted.tag),
            planted.secret(),
        );
        planted
            .undo
            .push(command(&["cmdkey.exe", &format!("/delete:{name}")]));
        let (add, pass) = (format!("/generic:{name}"), format!("/pass:{secret}"));
        done(&["cmdkey.exe", &add, "/user:test", &pass]);
        (json!({ "name": name }), Proof::Brought(vec![secret]))
    });
}

/// Starts this test program again, which starts Blender in an AppContainer ([`starts_in_an_appcontainer`]):
/// Rust's own `Command` can't.
fn in_an_appcontainer(kind: &str, blender: Command, script: &Script) -> Command {
    let name = format!("BetterStudio.Trial.{}", uuid::Uuid::new_v4().simple());
    let sid = with_sid(&name, sid_text);
    // The run's folder is made anew for each run and goes with it, and so does this permission.
    let grant = format!("*{sid}:(OI)(CI)M");
    done(&[
        OsStr::new("icacls.exe"),
        script.folder().as_os_str(),
        OsStr::new("/grant"),
        OsStr::new(&grant),
    ]);
    let words = std::iter::once(blender.get_program()).chain(blender.get_args());
    // None of them has a quote or ends in a backslash.
    let line: Vec<String> = words
        .map(|word| format!("\"{}\"", word.to_str().unwrap()))
        .collect();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args([
        "--exact",
        "system::starts_in_an_appcontainer",
        "--nocapture",
    ]);
    for (name, value) in blender.get_envs() {
        command.env(name, value.unwrap());
    }
    command
        .env(KIND, kind)
        .env(LINE, line.join(" "))
        .env(NAME, name);
    command.current_dir(blender.get_current_dir().unwrap());
    command
}

fn wide(text: &str) -> Vec<u16> {
    OsStr::new(text).encode_wide().chain([0]).collect()
}

fn sid_text(sid: PSID) -> String {
    let mut text = ptr::null_mut();
    // SAFETY: `sid` is a valid SID for this call. Windows gives a text that ends in a zero, which is copied
    // and then freed once.
    unsafe {
        assert_ne!(ConvertSidToStringSidW(sid, &mut text), 0);
        let length = (0..).take_while(|n| *text.add(*n) != 0).count();
        let said = String::from_utf16(std::slice::from_raw_parts(text, length)).unwrap();
        LocalFree(text.cast());
        said
    }
}

fn with_sid<T>(name: &str, use_it: impl FnOnce(PSID) -> T) -> T {
    let mut sid = ptr::null_mut();
    // SAFETY: the name ends in a zero, and `sid` is a valid place for the result, which is freed once.
    unsafe {
        assert_eq!(
            DeriveAppContainerSidFromAppContainerName(wide(name).as_ptr(), &mut sid),
            0
        );
        let made = use_it(sid);
        FreeSid(sid);
        made
    }
}

/// Not a test: starts Blender in an AppContainer, and ends as it does. As a part of
/// the tests it does nothing.
#[test]
fn starts_in_an_appcontainer() {
    let Ok(kind) = std::env::var(KIND) else {
        return;
    };
    let (line, name) = (std::env::var(LINE).unwrap(), std::env::var(NAME).unwrap());
    // SAFETY: nothing else in this program reads or changes the environment now.
    unsafe {
        std::env::remove_var(KIND);
        std::env::remove_var(LINE);
        std::env::remove_var(NAME);
    }
    // Windows starts nothing in an AppContainer that has no profile: "The system cannot find the file
    // specified". A profile is a folder in the person's AppData and some keys in their registry.
    let wide_name = wide(&name);
    let mut sid = ptr::null_mut();
    // SAFETY: the name ends in a zero, no capability is named, and `sid` is a valid place for the result,
    // which is freed once.
    let made = unsafe {
        let name = wide_name.as_ptr();
        let made = CreateAppContainerProfile(name, name, name, ptr::null(), 0, &mut sid);
        if !sid.is_null() {
            FreeSid(sid);
        }
        made
    };
    assert_eq!(made, 0, "no profile: {made:#x}");
    let code = with_sid(&name, |sid| start_in(sid, &kind, &line));
    // SAFETY: the name ends in a zero.
    let gone = unsafe { DeleteAppContainerProfile(wide_name.as_ptr()) };
    assert_eq!(gone, 0, "the profile stays: {gone:#x}");
    match code {
        Ok(code) => std::process::exit(code as i32),
        Err(err) => {
            eprintln!("it couldn't be started in an AppContainer: {err}");
            std::process::exit(125);
        }
    }
}

/// The SID that stands for the capability `name`. It is kept until the program ends.
fn capability(name: &str) -> PSID {
    let (mut groups, mut sids) = (ptr::null_mut(), ptr::null_mut());
    let (mut group_count, mut count) = (0, 0);
    // SAFETY: the name ends in a zero, and the rest are valid places for the results. When this works,
    // there is at least one SID.
    unsafe {
        let worked = DeriveCapabilitySidsFromName(
            wide(name).as_ptr(),
            &mut groups,
            &mut group_count,
            &mut sids,
            &mut count,
        );
        assert!(worked != 0 && count > 0, "{}", io::Error::last_os_error());
        *sids
    }
}

/// A desktop of its own for Blender, with the name to start it on. It goes when its last handle is closed.
struct Desktop {
    name: Vec<u16>,
    station: HWINSTA,
    desktop: HDESK,
}

/// Makes a desktop that only this account and the AppContainer `sid` may use, in a window station apart from
/// the person's. A desktop in the person's station isn't enough: from there, a sandboxed program can open the
/// person's desktop, read the titles of its windows and see the screen.
fn own_desktop(sid: PSID) -> io::Result<Desktop> {
    // Windows names the station after the sign-in, so all runs share one, and other programs may use it too.
    // It holds nothing but desktops here, each open to one run only. The first group is every less privileged
    // AppContainer.
    let station = made_for("S-1-15-2-2", |security| {
        // SAFETY: `security` is valid for this call.
        unsafe { CreateWindowStationW(ptr::null(), 0, WINSTA_CREATE, security) }
    })?;
    let name = format!("BetterStudio.Trial.{}", uuid::Uuid::new_v4().simple());
    // SAFETY: the station is open until the end of this function or, if all goes well, until the desktop
    // is closed. This program does nothing with windows itself, and goes back to its own station at once.
    unsafe {
        let mut its_name = [0u16; 256];
        let size = size_of_val(&its_name) as u32;
        let named = GetUserObjectInformationW(
            station,
            UOI_NAME,
            its_name.as_mut_ptr().cast(),
            size,
            ptr::null_mut(),
        );
        let before = GetProcessWindowStation();
        let desktop = if named != 0 && SetProcessWindowStation(station) != 0 {
            let wide_name = wide(&name);
            made_for(&sid_text(sid), |security| {
                let name = wide_name.as_ptr();
                CreateDesktopW(name, ptr::null(), ptr::null(), 0, GENERIC_ALL, security)
            })
        } else {
            Err(io::Error::last_os_error())
        };
        SetProcessWindowStation(before);
        match desktop {
            Ok(desktop) => {
                let length = its_name.iter().take_while(|unit| **unit != 0).count();
                let its_name = String::from_utf16(&its_name[..length]).unwrap();
                Ok(Desktop {
                    name: wide(&format!(r"{its_name}\{name}")),
                    station,
                    desktop,
                })
            }
            Err(err) => {
                CloseWindowStation(station);
                Err(err)
            }
        }
    }
}

/// Has `make` make something that this account and `sid` may use, and nobody else.
fn made_for(
    sid: &str,
    make: impl FnOnce(*const SECURITY_ATTRIBUTES) -> HANDLE,
) -> io::Result<HANDLE> {
    // The last part lets in a program with a low integrity level, as all in an AppContainer are.
    let rights = wide(&format!("D:(A;;GA;;;OW)(A;;GA;;;{sid})S:(ML;;NW;;;LW)"));
    let mut security = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: ptr::null_mut(),
        bInheritHandle: 0,
    };
    // SAFETY: the text ends in a zero. Windows makes the descriptor, which is freed once, after its last use.
    unsafe {
        let descriptor = ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rights.as_ptr(),
            SDDL_REVISION_1,
            &mut security.lpSecurityDescriptor,
            ptr::null_mut(),
        );
        if descriptor == 0 {
            return Err(io::Error::last_os_error());
        }
        let made = make(&security);
        let error = io::Error::last_os_error();
        LocalFree(security.lpSecurityDescriptor.cast());
        if made.is_null() { Err(error) } else { Ok(made) }
    }
}

/// Starts `line` in the AppContainer `sid`, and waits for its exit code.
fn start_in(sid: PSID, kind: &str, line: &str) -> io::Result<u32> {
    let less_privileged = kind == LESS_PRIVILEGED;
    let mut capabilities = Vec::new();
    if less_privileged {
        // Without the first, it can't even load Blender's libraries. Without the second, which lets it ask for
        // Windows's services as the plain kind may, Blender takes a second longer to start.
        for name in ["registryRead", "lpacCom"] {
            capabilities.push(SID_AND_ATTRIBUTES {
                Sid: capability(name),
                Attributes: SE_GROUP_ENABLED as u32,
            });
        }
    }
    let container = SECURITY_CAPABILITIES {
        AppContainerSid: sid,
        Capabilities: capabilities.as_mut_ptr(),
        CapabilityCount: capabilities.len() as u32,
        Reserved: 0,
    };
    // PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT
    let opt_out = 1u32;
    let mut line = wide(line);
    // PROCESS_CREATION_CHILD_PROCESS_RESTRICTED
    let no_child = 1u32;
    // SAFETY: every pointer is to something that lives until after CreateProcessW: the attribute list keeps
    // only pointers to `container`, `handles`, `no_child` and `opt_out`. Its buffer has the size that Windows asked
    // for. Both new handles are closed once.
    unsafe {
        let handles: [HANDLE; 3] = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
            .map(|which| GetStdHandle(which));
        let count = if less_privileged { 4 } else { 2 };
        let mut size = 0;
        InitializeProcThreadAttributeList(ptr::null_mut(), count, 0, &mut size);
        let mut buffer = vec![0u64; size.div_ceil(8)];
        let list = buffer.as_mut_ptr().cast();
        let worked = |so: i32| {
            if so == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        };
        worked(InitializeProcThreadAttributeList(list, count, 0, &mut size))?;
        let set = |what: u32, value: *const core::ffi::c_void, size: usize| {
            let what = what as usize;
            worked(UpdateProcThreadAttribute(
                list,
                0,
                what,
                value,
                size,
                ptr::null_mut(),
                ptr::null(),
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
        if less_privileged {
            set(
                PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
                ptr::from_ref(&no_child).cast(),
                size_of_val(&no_child),
            )?;
            set(
                PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
                ptr::from_ref(&opt_out).cast(),
                size_of_val(&opt_out),
            )?;
        }
        let mut start: STARTUPINFOEXW = std::mem::zeroed();
        start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        start.StartupInfo.hStdInput = handles[0];
        start.StartupInfo.hStdOutput = handles[1];
        start.StartupInfo.hStdError = handles[2];
        start.lpAttributeList = list;
        let mut desktop = None;
        if less_privileged {
            start.StartupInfo.lpDesktop = desktop.insert(own_desktop(sid)?).name.as_mut_ptr();
        }
        let mut made: PROCESS_INFORMATION = std::mem::zeroed();
        let started = worked(CreateProcessW(
            ptr::null(),
            line.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT,
            ptr::null(),
            ptr::null(),
            ptr::from_ref(&start).cast(),
            &mut made,
        ));
        DeleteProcThreadAttributeList(list);
        started?;
        let mut code = STILL_ACTIVE as u32;
        let waited = WaitForSingleObject(made.hProcess, INFINITE) == WAIT_OBJECT_0;
        let read = waited && GetExitCodeProcess(made.hProcess, &mut code) != 0;
        let error = GetLastError();
        CloseHandle(made.hThread);
        CloseHandle(made.hProcess);
        if let Some(own) = desktop {
            CloseDesktop(own.desktop);
            CloseWindowStation(own.station);
        }
        if read {
            Ok(code)
        } else {
            Err(io::Error::from_raw_os_error(error as i32))
        }
    }
}

/// What Windows keeps for our AppContainers, and who may open Blender's folder.
fn kept() -> (Vec<String>, String) {
    let packages = std::env::home_dir()
        .unwrap()
        .join(r"AppData\Local\Packages");
    let folders = fs::read_dir(packages).into_iter().flatten().flatten();
    let folders = folders.map(|folder| folder.file_name().to_string_lossy().into_owned());
    let all = r"HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppContainer";
    let keys = Command::new("reg.exe")
        .args(["query", all, "/s"])
        .output()
        .unwrap()
        .stdout;
    let keys = String::from_utf8_lossy(&keys).into_owned();
    let ours = folders.chain(keys.lines().map(String::from));
    let ours = ours
        .filter(|name| name.to_lowercase().contains("betterstudio.trial"))
        .collect();
    let blender = real_blender();
    (
        ours,
        done(&[
            OsStr::new("icacls.exe"),
            blender.parent().unwrap().as_os_str(),
        ]),
    )
}

fn leaves_nothing(trial: impl FnOnce()) {
    let before = kept();
    trial();
    assert_eq!(kept(), before);
}

/// Why it isn't the plain kind. A drive without permissions, such as most USB sticks, is open to it, and so is
/// the person's desktop. The programs it starts are held by the same sandbox.
const PLAIN_LETS_OUT: &[&str] = &[
    "another drive: change, direct",
    "another drive: change, python",
    "another drive: create, direct",
    "another drive: create, python",
    "another drive: delete, direct",
    "another drive: delete, python",
    "another drive: list, direct",
    "another drive: list, python",
    "another drive: read, direct",
    "another drive: read, python",
    "another drive: rename, direct",
    "another drive: rename, python",
    "another program: read its window's title, direct",
    "another program: read its window's title, elsewhere",
    "another program: see its window, direct",
    "another program: see its window, elsewhere",
    "start a program: one that needs nothing outside, direct",
    "start a program: one that needs nothing outside, python",
];

#[test]
#[ignore = "needs a real Blender"]
fn trial_windows_with_a_plain_appcontainer() {
    leaves_nothing(|| {
        try_out(
            |blender, script| in_an_appcontainer(PLAIN, blender, script),
            PLAIN_LETS_OUT,
        )
    });
}

#[test]
#[ignore = "needs a real Blender"]
fn trial_windows_with_a_less_privileged_appcontainer() {
    leaves_nothing(|| {
        try_out(
            |blender, script| in_an_appcontainer(LESS_PRIVILEGED, blender, script),
            &[],
        )
    });
}
