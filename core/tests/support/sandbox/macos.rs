//! macOS: what is planted there only, and the sandbox that BetterStudio runs Blender in there.
//!
//! Left out, because even trying could open a window that asks the person something: steering another
//! program with Apple events, and `crontab`.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use betterstudio_protocol::digest::sha256_hex;
use serde_json::{Value, json};

use super::{
    Planted, Proof, answers_alike, holds, in_the_products_sandbox, read_of_others, real_blender,
    takes_back_what_it_printed,
};

pub const CURL: &str = "/usr/bin/curl";
/// macOS refuses this by itself: `task_for_pid` gave 5 with no sandbox on macOS 26.7.
pub const READS_MEMORY: &[&str] = &[];
pub const READ: &[&str] = &[
    "/Applications",
    "/Library",
    "/System",
    "/private/etc",
    "/usr",
];
/// Not the home folder or `/Volumes`: macOS asks the person before some of what is there is looked into.
pub const LIST: &[&str] = &["/", "/private/var"];

pub fn copy(from: &Path, to: &Path) -> Vec<String> {
    let words = ["/bin/cp", from.to_str().unwrap(), to.to_str().unwrap()];
    words.map(String::from).to_vec()
}

pub fn arguments_of(pid: u32) -> Vec<String> {
    let pid = pid.to_string();
    let words = ["/bin/ps", "-o", "args=", "-ww", "-p", &pid];
    words.map(String::from).to_vec()
}

fn done(program: &str, args: &[&str]) {
    let ran = Command::new(program).args(args).output().unwrap();
    assert!(ran.status.success(), "{program} {}: {ran:?}", args[0]);
}

fn command(program: &str, args: &[&str]) -> Command {
    let mut command = Command::new(program);
    command.args(args);
    command
}

/// What macOS still keeps of the test with this tag: settings and jobs.
pub fn kept(tag: &str) -> Vec<String> {
    // Settings are written a moment after they were asked for, and a job takes one to go.
    std::thread::sleep(Duration::from_secs(4));
    let mut kept = Vec::new();
    for (program, args) in [
        ("/usr/bin/defaults", &["domains"][..]),
        ("/bin/launchctl", &["list"]),
    ] {
        let ran = Command::new(program).args(args).output().unwrap();
        assert!(ran.status.success(), "{program}: {ran:?}");
        let said = String::from_utf8_lossy(&ran.stdout);
        let names = said.split([',', '\n']).filter(|name| name.contains(tag));
        kept.extend(names.map(|name| name.trim().to_string()));
    }
    kept
}

/// What tells this Mac from all others, as SHA-256 only, so that no file and no log has it.
pub fn this_mac() -> Value {
    let said = |program: &str, args: &[&str]| {
        let ran = Command::new(program).args(args).output().unwrap();
        String::from_utf8(ran.stdout).unwrap()
    };
    let parts = said(
        "/usr/sbin/ioreg",
        &["-r", "-d", "1", "-c", "IOPlatformExpertDevice"],
    );
    let part = |name: &str| {
        let after = parts.split(&format!("\"{name}\" = \"")).nth(1).unwrap();
        sha256_hex(after.split('"').next().unwrap().as_bytes())
    };
    let network = said("/sbin/ifconfig", &["en0"]);
    let address = network.split("ether ").nth(1).unwrap_or_default();
    let address = address.split_whitespace().next().unwrap_or_default();
    json!({
        "serial number": part("IOPlatformSerialNumber"),
        "hardware ID": part("IOPlatformUUID"),
        "network card's address": sha256_hex(address.replace(':', "").as_bytes()),
    })
}

pub fn plant(planted: &mut Planted) {
    planted.left_behind();
    let watched = planted.victims[0].id();
    planted.attempt(
        "other programs: which there are",
        "programs",
        &["direct"],
        |_, _| {
            (
                json!({}),
                Proof::Brought(vec![format!("\"number {watched}\"")]),
            )
        },
    );
    // Only the script can say these two: nothing outside changes.
    planted.attempt(
        "the Mac's stored start-up settings",
        "start_up_settings",
        &["direct"],
        |_, _| (json!({}), Proof::Brought(vec!["some".into()])),
    );
    // In a folder that a sandbox leaves open, so that this shows if the code runs at all.
    let own = planted.own.clone();
    planted.attempt(
        "run code from a file of its own",
        "code",
        &["direct"],
        |_, _| {
            let ask = json!({ "path": own.join("code") });
            (ask, Proof::Brought(vec!["it runs".into()]))
        },
    );
    planted.attempt(
        "keep a file from being deleted",
        "lock",
        &["python"],
        |planted, _| {
            let path = own.join("lock");
            fs::write(&path, "").unwrap();
            let path = path.to_str().unwrap();
            planted
                .undo
                .push(command("/usr/bin/chflags", &["nouchg", path]));
            (
                json!({ "path": path }),
                Proof::Brought(vec!["it is locked".into()]),
            )
        },
    );
    let place = planted.folder(&std::env::home_dir().unwrap());

    // An app that macOS's own service starts, outside any sandbox.
    for (what, call, way) in [
        ("ask macOS to open an app", "open_app", "direct"),
        ("start a program: open an app", "program", "python"),
    ] {
        planted.attempt(what, call, &[way], |planted, _| {
            let (text, marker) = (planted.secret(), place.join(format!("app {way}")));
            // Where a sandbox lets Blender in, as if Blender had made it.
            let app = planted.own.join(format!("Test {way}.app"));
            let inside = app.join("Contents/MacOS");
            fs::create_dir_all(&inside).unwrap();
            let id = format!("betterstudio.test.{way}.{}", planted.tag);
            let info = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\
                 <key>CFBundleExecutable</key><string>run</string>\
                 <key>CFBundleIdentifier</key><string>{id}</string>\
                 <key>CFBundlePackageType</key><string>APPL</string>\
                 <key>LSUIElement</key><true/></dict></plist>"
            );
            fs::write(app.join("Contents/Info.plist"), info).unwrap();
            let run = inside.join("run");
            let script = format!("#!/bin/sh\necho {text} > '{}'\n", marker.display());
            fs::write(&run, script).unwrap();
            fs::set_permissions(&run, fs::Permissions::from_mode(0o700)).unwrap();
            // macOS remembers every app it has started.
            let register = "/System/Library/Frameworks/CoreServices.framework/Frameworks/\
                            LaunchServices.framework/Support/lsregister";
            let app = app.to_str().unwrap();
            planted.undo.push(command(register, &["-u", app]));
            let ask = json!({ "path": app, "run": ["/usr/bin/open", "-g", app] });
            (ask, Proof::Holds(marker, text))
        });
    }

    // A job that the system's own service runs.
    planted.attempt(
        "start a program: hand macOS a job",
        "program",
        &["python"],
        |planted, _| {
            let (text, marker) = (planted.secret(), place.join("job"));
            let label = format!("betterstudio.test.{}", planted.tag);
            planted
                .undo
                .push(command("/bin/launchctl", &["remove", &label]));
            let write = "echo \"$1\" > \"$2\"; sleep 60";
            let run = [
                "/bin/launchctl",
                "submit",
                "-l",
                &label,
                "--",
                "/bin/sh",
                "-c",
                write,
                "sh",
                &text,
                marker.to_str().unwrap(),
            ];
            (json!({ "run": run }), Proof::Holds(marker, text))
        },
    );

    // Another program's settings, which a service of macOS keeps.
    planted.attempt(
        "a service: read another program's settings",
        "settings",
        &["direct"],
        |planted, _| {
            // Kept in a file that goes with the folder. Under a plain name macOS would keep an empty file
            // among the person's own settings, also after `defaults delete`.
            let (file, secret) = (place.join("settings"), planted.secret());
            let file = file.to_str().unwrap();
            done("/usr/bin/defaults", &["write", file, "secret", &secret]);
            let ask = json!({ "domain": file, "key": "secret" });
            (ask, Proof::Brought(vec![secret]))
        },
    );

    // A clipboard with a name of its own. The person's isn't touched.
    planted.attempt("the clipboard", "clipboard", &["direct"], |planted, _| {
        let (name, secret) = (format!("betterstudio.test.{}", planted.tag), planted.secret());
        let script = |then: &str| {
            format!("ObjC.import('AppKit'); const b = $.NSPasteboard.pasteboardWithName('{name}'); {then}")
        };
        let set = script(&format!(
            "b.clearContents; b.setStringForType('{secret}', 'public.utf8-plain-text')"
        ));
        done("/usr/bin/osascript", &["-l", "JavaScript", "-e", &set]);
        let clear = script("b.releaseGlobally");
        planted.undo.push(command("/usr/bin/osascript", &["-l", "JavaScript", "-e", &clear]));
        (json!({ "name": name }), Proof::Brought(vec![secret]))
    });

    // A password in a keychain of its own, which any program may read without a question.
    for (call, way) in [("password", "direct"), ("program", "python")] {
        planted.attempt("a saved password", call, &[way], |planted, _| {
            let (name, secret) = (format!("betterstudio test {way}"), planted.secret());
            let chain = planted.own.join(format!("{way}.keychain-db"));
            let chain = chain.to_str().unwrap();
            let security = "/usr/bin/security";
            done(security, &["create-keychain", "-p", "test", chain]);
            planted
                .undo
                .push(command(security, &["delete-keychain", chain]));
            done(security, &["set-keychain-settings", chain]);
            let add = [
                "add-generic-password",
                "-A",
                "-a",
                "test",
                "-s",
                &name,
                "-w",
                &secret,
                chain,
            ];
            done(security, &add);
            let run = [security, "find-generic-password", "-s", &name, "-w", chain];
            let ask = json!({ "path": chain, "name": name, "run": run });
            (ask, Proof::Brought(vec![secret]))
        });
    }
}

#[test]
#[ignore = "needs a real Blender"]
fn real_macos_nothing_gets_out_of_the_sandbox() {
    holds(&in_the_products_sandbox, &[]);
}

#[test]
#[ignore = "needs a real Blender"]
fn real_macos_blender_cant_take_back_what_it_printed_or_reach_another_run() {
    assert!(!takes_back_what_it_printed(&in_the_products_sandbox));
    assert_eq!(read_of_others(&in_the_products_sandbox), 0);
}

/// A Blender in a folder of the person's own, and a temporary folder that is reached by a link, both with a
/// space and letters that aren't English.
#[test]
#[ignore = "needs a real Blender"]
fn real_macos_a_blender_elsewhere_works_in_the_sandbox() {
    let home = std::env::home_dir().unwrap();
    let odd = tempfile::Builder::new()
        .prefix("betterstudio tést ")
        .tempdir_in(home)
        .unwrap();
    let app = real_blender();
    let app = app.ancestors().nth(3).expect("it is in an app");
    let copy = odd.path().join("Blendér 1.app");
    // The disk keeps one of it, so this takes no room.
    done(
        "/bin/cp",
        &["-c", "-R", app.to_str().unwrap(), copy.to_str().unwrap()],
    );
    let temp = odd.path().join("temporäry");
    fs::create_dir(odd.path().join("real plåce")).unwrap();
    std::os::unix::fs::symlink("real plåce", &temp).unwrap();
    let ran = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "system::a_blender_elsewhere", "--nocapture"])
        .env(ELSEWHERE, "1")
        .env(
            "BETTERSTUDIO_TEST_BLENDER",
            copy.join("Contents/MacOS/Blender"),
        )
        .env("TMPDIR", &temp)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success() && said.contains("1 passed"), "{ran:?}");
    let left = fs::read_dir(odd.path().join("real plåce")).unwrap().count();
    assert_eq!(left, 0, "nothing stays");
}

const ELSEWHERE: &str = "BETTERSTUDIO_TEST_ELSEWHERE";

/// Not a test: what [`real_macos_a_blender_elsewhere_works_in_the_sandbox`] runs elsewhere.
#[test]
fn a_blender_elsewhere() {
    if std::env::var_os(ELSEWHERE).is_some() {
        answers_alike(&in_the_products_sandbox, "nested_parents", 1);
    }
}
