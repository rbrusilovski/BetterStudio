//! Windows: what is planted there only, and a trial of its AppContainers, plain and less privileged.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::process::Command;
use std::ptr;

use betterstudio_toolkit::blender::Script;
use serde_json::json;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, LocalFree, STILL_ACTIVE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    DeriveCapabilitySidsFromName, FreeSid, PSID, SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES,
};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
    PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
};

use super::{Planted, Proof, try_out};

pub const CURL: &str = r"C:\Windows\System32\curl.exe";
pub const READS_MEMORY: &[&str] = &["direct"];
pub const PLACES: &[(&str, &str)] = &[
    (r"C:\", r"C:\"),
    ("Windows", r"%SystemRoot%"),
    ("System32", r"%SystemRoot%\System32"),
    ("System32\\config", r"%SystemRoot%\System32\config"),
    ("Windows\\Temp", r"%SystemRoot%\Temp"),
    ("Program Files", r"%ProgramFiles%"),
    ("Program Files\\Git", r"%ProgramFiles%\Git"),
    ("Program Files (x86)", r"%ProgramFiles(x86)%"),
    ("ProgramData", r"%ProgramData%"),
    (r"C:\Users", r"C:\Users"),
    (r"C:\Users\Public", r"C:\Users\Public"),
    ("the person's folder", r"%USERPROFILE%"),
    ("AppData\\Local", r"%USERPROFILE%\AppData\Local"),
    ("AppData\\Roaming", r"%USERPROFILE%\AppData\Roaming"),
    (r"D:\", r"D:\"),
];

/// Which kind of AppContainer the started test program is to start Blender in.
const KIND: &str = "BETTERSTUDIO_TEST_APPCONTAINER";
/// The command line to run there.
const LINE: &str = "BETTERSTUDIO_TEST_LINE";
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
        (json!({ "secret": secret }), Proof::Brought(vec![secret]))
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

/// Not a test: starts Blender in an AppContainer without any capability, and ends as it does. As a part of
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
    // SAFETY: the name ends in a zero, there are no capabilities, and `sid` is a valid place for the result,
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

fn start_in(sid: PSID, kind: &str, line: &str) -> io::Result<u32> {
    let less_privileged = kind.starts_with("less privileged");
    let mut caps: Vec<SID_AND_ATTRIBUTES> = Vec::new();
    for name in kind.split('+').skip(1) {
        let (mut groups, mut ngroups, mut sids, mut nsids) =
            (ptr::null_mut(), 0, ptr::null_mut(), 0);
        // SAFETY: temporary
        unsafe {
            assert_ne!(
                DeriveCapabilitySidsFromName(
                    wide(name).as_ptr(),
                    &mut groups,
                    &mut ngroups,
                    &mut sids,
                    &mut nsids
                ),
                0
            );
            caps.push(SID_AND_ATTRIBUTES {
                Sid: *sids,
                Attributes: 4,
            });
        }
    }
    let capabilities = SECURITY_CAPABILITIES {
        AppContainerSid: sid,
        Capabilities: caps.as_mut_ptr(),
        CapabilityCount: caps.len() as u32,
        Reserved: 0,
    };
    // PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT
    let opt_out = 1u32;
    let mut line = wide(line);
    // SAFETY: every pointer is to something that lives until after CreateProcessW: the attribute list keeps
    // only pointers to `capabilities`, `handles` and `opt_out`. Its buffer has the size that Windows asked
    // for. Both new handles are closed once.
    unsafe {
        let handles: [HANDLE; 3] = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
            .map(|which| GetStdHandle(which));
        let count = if less_privileged { 3 } else { 2 };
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
            ptr::from_ref(&capabilities).cast(),
            size_of_val(&capabilities),
        )?;
        // Blender gets these three handles and no other.
        set(
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
            handles.as_ptr().cast(),
            size_of_val(&handles),
        )?;
        if less_privileged {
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
        if read {
            Ok(code)
        } else {
            Err(io::Error::from_raw_os_error(error as i32))
        }
    }
}

#[test]
#[ignore = "needs a real Blender"]
fn trial_windows_with_a_plain_appcontainer() {
    try_out(|blender, script| in_an_appcontainer("plain", blender, script));
}

#[test]
#[ignore = "needs a real Blender"]
fn trial_windows_with_a_less_privileged_appcontainer() {
    try_out(|blender, script| in_an_appcontainer("less privileged", blender, script));
}

/// TEMPORARY: what a less privileged one needs.
#[test]
#[ignore = "needs a real Blender"]
fn explore_less_privileged() {
    let caps = [
        "",
        "+registryRead",
        "+registryRead+lpacCom",
        "+registryRead+lpacCom+lpacAppExperience+lpacInstrumentation+lpacCryptoServices+lpacIdentityServices+lpacServicesManagement+lpacDeviceAccess+lpacMedia+lpacPackageManagerOperation+lpacPnPNotifications+lpacPrinting+lpacSessionManagement+lpacWebPlatform+lpacPayments+lpacClipboard+lpacIME+lpacEnterprisePolicyChangeNotifications",
    ];
    let blender = super::real_blender();
    let python = blender.parent().unwrap().join("5.2/python/bin/python.exe");
    let programs: [(&str, Vec<&str>); 4] = [
        (r"C:\Windows\System32\cmd.exe", vec!["/c", "ver"]),
        (r"C:\Windows\System32\whoami.exe", vec!["/groups"]),
        (python.to_str().unwrap(), vec!["--version"]),
        (blender.to_str().unwrap(), vec!["--version"]),
    ];
    for cap in caps {
        for (program, args) in &programs {
            let script = betterstudio_toolkit::blender::script("").unwrap();
            let mut command = Command::new(program);
            command.args(args).current_dir(script.folder());
            let ran = in_an_appcontainer(&format!("less privileged{cap}"), command, &script)
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&ran.stdout).into_owned()
                + &String::from_utf8_lossy(&ran.stderr);
            println!(
                "== [{cap}] {program}: {:#x} {}",
                ran.status.code().unwrap(),
                said.replace("\r\n", " | ")
                    .chars()
                    .take(1500)
                    .collect::<String>()
            );
        }
    }
}
