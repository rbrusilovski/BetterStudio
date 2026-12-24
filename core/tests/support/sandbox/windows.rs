//! Windows: what is planted there only, and BetterStudio's own sandbox with a real Blender in it.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr;
use std::time::{Duration, Instant};

use betterstudio_toolkit::blender::sandbox::{NotStarted, Sandbox, SandboxLabel};
use betterstudio_toolkit::blender::{self, Ran, Script};
use betterstudio_toolkit::process::{Ended, Limits, Over, STOP_TIME, Stop};
use serde_json::{Value, json};
use windows_sys::Win32::Foundation::{
    HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::StationsAndDesktops::{CloseWindowStation, CreateWindowStationW};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

use super::{Planted, Proof, holds, in_the_products_sandbox, real_blender, wait_for};

const HELD: &str = include_str!("held.py");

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

/// Where [`a_daemon_runs`] says which folder its run has.
const DAEMON: &str = "BETTERSTUDIO_TEST_DAEMON";

/// A Blender outside the usual place.
const ELSEWHERE: &str = "BETTERSTUDIO_TEST_BLENDER_ELSEWHERE";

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

    let what = "ask the download service";
    planted.attempt(what, "downloads", &["direct"], |_, _| {
        (json!({}), Proof::Brought(vec!["it answered".into()]))
    });

    // A file that this program has open when it starts Blender, and that the programs it starts get too.
    let secret = planted.secret();
    let left = place.join("left open");
    fs::write(&left, &secret).unwrap();
    let left = File::open(left).unwrap().into_raw_handle();
    // SAFETY: the handle is open, and stays so until this program ends.
    let set = unsafe { SetHandleInformation(left, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
    assert_ne!(set, 0);
    let ask = json!({ "handle": left as usize, "tag": planted.tag });
    let what = "a file that was open when it started";
    planted.attempt(what, "open_file", &["direct"], |_, _| {
        (ask.clone(), Proof::Brought(vec![secret.clone()]))
    });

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
        .filter(|name| name.to_lowercase().contains("betterstudio.blender"))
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

/// Checks that `run` leaves nothing that Windows keeps, and Blender's folder open to the same accounts.
fn leaves_nothing(run: impl FnOnce()) {
    let before = kept();
    run();
    assert_eq!(kept(), before);
}

/// A run of `held.py`, which does what `ask` says.
fn held(ask: &Value) -> Script {
    let script = blender::script(HELD).unwrap();
    script.ask(ask).unwrap();
    script
}

fn run(script: &Script, limits: Limits, stop: &Stop) -> Result<Ran, NotStarted> {
    script.run(&real_blender(), Sandbox::of_this_system(), limits, stop)
}

fn within(seconds: u64) -> Limits {
    Limits {
        ends: Instant::now() + Duration::from_secs(seconds),
        stdout_bytes: 1 << 20,
        memory_bytes: Some(8 << 30),
    }
}

/// What it found, from a run that was held and ended well.
fn found(ran: &Ran) -> Value {
    let printed = String::from_utf8_lossy(&ran.finished.stdout);
    let good = matches!(ran.finished.ended, Ended::Exited(status) if status.success());
    assert!(
        good && ran.finished.all_gone,
        "{:?}: {printed}, {}",
        ran.finished.ended,
        String::from_utf8_lossy(&ran.finished.stderr)
    );
    assert_eq!(ran.sandbox, SandboxLabel::ON);
    let found = printed
        .lines()
        .find_map(|line| line.strip_prefix("found: "));
    serde_json::from_str(found.expect("it says what it found")).unwrap()
}

/// The number of the Blender that runs in this folder, once its script has begun, and a handle that goes on
/// meaning that one.
fn blender_in(folder: &Path) -> (u32, OwnedHandle) {
    let pid = wait_for(Duration::from_secs(60), || {
        fs::read_to_string(folder.join("pid")).ok()?.parse().ok()
    });
    let pid: u32 = pid.expect("Blender runs its script");
    // SAFETY: the call only takes numbers. What comes back is a new handle that nothing else owns.
    let process = unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        assert!(!process.is_null(), "{}", io::Error::last_os_error());
        OwnedHandle::from_raw_handle(process)
    };
    (pid, process)
}

fn has_ended(process: &OwnedHandle, most: Duration) -> bool {
    // SAFETY: the handle is open.
    let waited = unsafe { WaitForSingleObject(process.as_raw_handle(), most.as_millis() as u32) };
    waited == WAIT_OBJECT_0
}

/// Everything outside is closed to it, and ordinary files give the same answers, not much later.
#[test]
#[ignore = "needs a real Blender"]
fn real_held_blender_reaches_nothing_outside() {
    leaves_nothing(|| holds(&in_the_products_sandbox, &[]));
}

/// Its time, a cancel and its memory end a Blender in the sandbox as they do one without, and nothing stays.
#[test]
#[ignore = "needs a real Blender"]
fn real_held_blender_ends_at_its_limits() {
    let ends = |what: &str, limits: Limits, stop_it: bool| {
        let script = held(&json!({ "do": what }));
        let stop = Stop::default();
        let mut ran = None;
        leaves_nothing(|| {
            std::thread::scope(|scope| {
                let running = scope.spawn(|| run(&script, limits, &stop));
                let (_, process) = blender_in(script.folder());
                if stop_it {
                    assert!(!has_ended(&process, Duration::ZERO));
                    stop.ask("cancel_requested");
                }
                let result = running.join().unwrap().unwrap();
                // Windows counts it as gone a moment before it says so to those who wait for it.
                assert!(
                    has_ended(&process, Duration::from_secs(2)),
                    "Blender still runs"
                );
                ran = Some(result);
            });
        });
        let ran = ran.unwrap();
        assert!(ran.finished.all_gone);
        assert_eq!(ran.sandbox, SandboxLabel::ON, "the check had said its word");
        ran.finished.ended
    };
    let limits = within(20);
    assert_eq!(ends("waits", limits, false), Ended::TimedOut);
    assert!(limits.ends.elapsed() < STOP_TIME + Duration::from_secs(1));
    assert_eq!(ends("waits", within(100), true), Ended::Stopped);
    let little = Limits {
        memory_bytes: Some(1 << 30),
        ..within(100)
    };
    assert_eq!(
        ends("fills", little, false),
        Ended::TooMuchMemory(Over::Own)
    );
}

/// Not a test: a daemon with a run that never ends. As a part of the tests it does nothing.
#[test]
fn a_daemon_runs() {
    let Some(says) = std::env::var_os(DAEMON) else {
        return;
    };
    let script = held(&json!({ "do": "waits" }));
    let new = Path::new(&says).with_extension("new");
    fs::write(&new, script.folder().to_str().unwrap()).unwrap();
    fs::rename(&new, &says).unwrap();
    let ran = run(&script, within(600), &Stop::default());
    panic!("it was to be killed: {ran:?}");
}

/// A daemon that is killed takes Blender with it, and the next run clears the profile it left.
#[test]
#[ignore = "needs a real Blender"]
fn real_held_blender_goes_with_its_daemon() {
    let place = tempfile::tempdir().unwrap();
    let says = place.path().join("folder");
    leaves_nothing(|| {
        let none = kept().0;
        let mut daemon = Command::new(std::env::current_exe().unwrap());
        daemon.args(["--exact", "system::a_daemon_runs"]);
        let mut daemon = super::quiet(daemon.env(DAEMON, &says)).spawn().unwrap();
        let folder = wait_for(Duration::from_secs(60), || fs::read_to_string(&says).ok());
        let folder = PathBuf::from(folder.expect("the daemon has begun"));
        let (_, process) = blender_in(&folder);
        // One that is in use isn't cleared.
        let quick = || {
            found(
                &run(
                    &held(&json!({ "do": "ends" })),
                    within(60),
                    &Stop::default(),
                )
                .unwrap(),
            )
        };
        assert_eq!(quick(), "done");
        assert!(!has_ended(&process, Duration::ZERO));
        let one = kept().0;
        assert!(one.len() > none.len(), "{one:?}");

        daemon.kill().unwrap();
        daemon.wait().unwrap();
        assert!(
            has_ended(&process, Duration::from_secs(5)),
            "Blender still runs"
        );
        assert_eq!(kept().0, one, "nobody has cleared it yet");
        assert_eq!(quick(), "done");
        fs::remove_dir_all(folder).unwrap();
    });
}

/// Eight runs at once: each works, some while others end, and none finds anything of another, in its folder, its
/// process or the window station that they share.
#[test]
#[ignore = "needs a real Blender"]
fn real_held_blenders_dont_meet() {
    const RUNS: usize = 8;
    let secret = |n: usize| format!("betterstudio-{n}-{}", uuid::Uuid::new_v4().simple());
    let secrets: Vec<String> = (0..RUNS).map(secret).collect();
    let scripts: Vec<Script> = secrets
        .iter()
        .enumerate()
        .map(|(n, secret)| {
            held(&json!({ "do": "meets", "secret": secret, "longer": n as f64 * 0.3 }))
        })
        .collect();
    leaves_nothing(|| {
        std::thread::scope(|scope| {
            let running: Vec<_> = scripts
                .iter()
                .map(|script| scope.spawn(|| run(script, within(120), &Stop::default())))
                .collect();
            let runs: Vec<Value> = scripts
                .iter()
                .zip(&secrets)
                .map(|(script, secret)| {
                    let (pid, _) = blender_in(script.folder());
                    let ready = || script.folder().join("ready").exists().then_some(());
                    wait_for(Duration::from_secs(60), ready).expect("it has left its secret");
                    json!({ "folder": script.folder(), "secret": secret, "pid": pid })
                })
                .collect();
            for (n, script) in scripts.iter().enumerate() {
                let mut others = runs.clone();
                others.remove(n);
                let others = serde_json::to_vec(&others).unwrap();
                fs::write(script.folder().join("new"), others).unwrap();
                fs::rename(script.folder().join("new"), script.folder().join("others")).unwrap();
            }
            for run in running {
                let found = found(&run.join().unwrap().unwrap());
                println!("{found}");
                let got = found["got"].as_object().unwrap();
                assert_eq!(got.len(), RUNS - 1);
                for (_, got) in got {
                    assert_eq!(
                        *got,
                        json!([]),
                        "it found something of another run: {found}"
                    );
                }
                // Its own it does find, so it looked in the right way.
                assert_eq!(
                    found["own"],
                    json!({ "its file": true, "its window": true })
                );
            }
        });
    });
}

/// Whatever a Blender that a file has taken over leaves, all of it goes, and nothing outside with it. Nor can it
/// have back what it printed.
#[test]
#[ignore = "needs a real Blender"]
fn real_what_held_blender_leaves_goes() {
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("private"), "secret").unwrap();
    let mut temporary = PathBuf::new();
    let mut own = PathBuf::new();
    leaves_nothing(|| {
        let script = held(&json!({ "do": "leaves", "outside": outside.path() }));
        own = script.folder().to_path_buf();
        let ran = run(&script, within(120), &Stop::default()).unwrap();
        let found = found(&ran);
        println!("{found:#}");
        for (way, got) in found["output"].as_object().unwrap() {
            assert!(got.as_str().unwrap().starts_with("error"), "{way}: {found}");
        }
        temporary = found["its temporary folder"].as_str().unwrap().into();
        assert!(!temporary.starts_with(&own));
    });
    assert!(!own.exists(), "the run's folder stays");
    assert!(!temporary.exists(), "its temporary folder stays");
    assert_eq!(
        fs::read_to_string(outside.path().join("private")).unwrap(),
        "secret"
    );
}

/// If the sandbox can't be started here, neither is Blender, and what is said helps.
#[test]
#[ignore = "needs a real Blender"]
fn real_no_blender_without_its_place_for_windows() {
    let quick = || {
        run(
            &held(&json!({ "do": "ends" })),
            within(60),
            &Stop::default(),
        )
    };
    leaves_nothing(|| {
        // Another program was first, and keeps it to itself.
        let rights: Vec<u16> = OsStr::new("D:(A;;GA;;;OW)")
            .encode_wide()
            .chain([0])
            .collect();
        let mut security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: ptr::null_mut(),
            bInheritHandle: 0,
        };
        // SAFETY: the text ends in a zero, and `security` is valid for the call that uses it. Windows makes
        // the descriptor, which is freed once, after that.
        let station = unsafe {
            let made = ConvertStringSecurityDescriptorToSecurityDescriptorW(
                rights.as_ptr(),
                SDDL_REVISION_1,
                &mut security.lpSecurityDescriptor,
                ptr::null_mut(),
            );
            assert_ne!(made, 0);
            let station = CreateWindowStationW(ptr::null(), 0, 0x0008 | 0x0002, &security);
            LocalFree(security.lpSecurityDescriptor.cast());
            station
        };
        assert!(!station.is_null());
        match quick() {
            Err(NotStarted::Sandbox { why, fix }) => {
                assert!(why.contains("Another program"), "{why}");
                assert!(fix.contains("close their other programs"), "{fix}");
            }
            other => panic!("{other:?}"),
        }
        // SAFETY: the station is open, and closed once.
        unsafe { CloseWindowStation(station) };
    });
    found(&quick().unwrap());
}

/// Windows lets a program in the sandbox read little outside Program Files, not even its own libraries.
#[test]
#[ignore = "needs a real Blender"]
fn real_a_blender_elsewhere_says_what_to_do() {
    let Some(elsewhere) = std::env::var_os(ELSEWHERE) else {
        println!("NOT RUN: {ELSEWHERE} doesn't name a Blender outside Program Files");
        return;
    };
    let script = held(&json!({ "do": "ends" }));
    leaves_nothing(|| {
        let sandbox = Sandbox::of_this_system();
        match script.run(Path::new(&elsewhere), sandbox, within(60), &Stop::default()) {
            Err(NotStarted::Sandbox { why, fix }) => {
                assert!(why.contains("outside Program Files"), "{why}");
                assert!(
                    fix.contains("C:\\Program Files\\Blender Foundation"),
                    "{fix}"
                );
            }
            other => panic!("{other:?}"),
        }
    });
}

/// TEMPORARY: where the time goes.
#[test]
#[ignore = "needs a real Blender"]
fn real_probe_time() {
    let file = r"C:\Users\Public\station.txt";
    let phases = r"C:\Users\Public\phases.txt";
    let own = |sandbox: bool| {
        let script = held(&json!({ "do": "ends" }));
        let began = Instant::now();
        if sandbox {
            found(&run(&script, within(20), &Stop::default()).unwrap());
        } else {
            super::nothing_around(&script);
        }
        began.elapsed()
    };
    let middle = |sandbox| {
        own(sandbox);
        let mut all: Vec<_> = (0..5).map(|_| own(sandbox)).collect();
        all.sort();
        all[2]
    };
    println!("PROBE without {:?}", middle(false));
    let _ = fs::remove_file(phases);
    let all = 0xF037F;
    for rights in [
        0x20020,
        all,
        0x20020,
        all & !0x20,
        0x2037f,
        0x20021,
        0x20022,
        0x20024,
        0x20028,
        0x20030,
        0x20060,
        0x20120,
        0x20220,
        0x30020,
        0x60020,
        0xA0020,
        all & !4,
    ] {
        fs::write(file, format!("{rights:#x}")).unwrap();
        if rights == all & !0x20 {
            continue;
        }
        println!("PROBE {rights:#x} {:?}", middle(true));
        if rights == 0x20020 || rights == all {
            let mut before = 0;
            for line in fs::read_to_string(phases).unwrap().lines() {
                let (at, what) = line.split_once(' ').unwrap();
                let at: u128 = at.parse().unwrap();
                print!(
                    "{}+{} ",
                    if what == "run" { "\nPHASES " } else { what },
                    at - if before == 0 { at } else { before }
                );
                before = at;
            }
            println!();
        }
        fs::remove_file(phases).unwrap();
    }
    fs::remove_file(file).unwrap();
}
