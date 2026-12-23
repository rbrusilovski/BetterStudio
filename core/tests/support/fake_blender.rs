//! Test-only: a stand-in for Blender, so that what surrounds `mesh.inspect` is tested without one.
//! It is copied beside the files that say what it should do:
//!
//! - `version`: what it says to `--version`.
//! - `result.json`: what it finds, whatever it is asked.
//! - `names.json`: if there, the names of all objects, which it gives besides.
//! - `runs`: it adds a line here for each script it runs.
//! - `edit`: if there, the path of a file it adds a byte to while it runs.
//! - `wait_version`, `wait`: if there, it never ends by itself when it is asked its version, or when it
//!   runs a script.
//! - `crash`: if there, it breaks down instead of giving a result.
//! - `killed`, `killed_version`: if there, something else ends it with this signal instead, or when it is
//!   asked its version. Not on Windows.
//!
//! It adds a line to `versions` each time it is asked its version. It leaves the `.blend` files it was
//! given in `given/`, and what it was asked in `asked.json`.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

fn main() {
    let beside = std::env::current_exe().unwrap();
    let beside = beside.parent().unwrap();
    let args: Vec<_> = std::env::args_os().collect();
    let add = |file: PathBuf, text: &str| {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    };
    let wait_if = |name: &str| {
        while beside.join(name).exists() {
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let killed_if = |name: &str| {
        if let Ok(signal) = fs::read_to_string(beside.join(name)) {
            #[cfg(unix)]
            stop_ignoring_signals();
            let itself = std::process::id().to_string();
            let _ = Command::new("kill").args(["-s", &signal, &itself]).status();
            // It gets there a moment later.
            std::thread::sleep(Duration::from_secs(10));
        }
    };
    if args.iter().any(|arg| arg == "--version") {
        add(beside.join("versions"), "asked\n");
        wait_if("wait_version");
        killed_if("killed_version");
        print!("{}", fs::read_to_string(beside.join("version")).unwrap());
        return;
    }
    add(beside.join("runs"), "run\n");
    wait_if("wait");
    if let Ok(edited) = fs::read_to_string(beside.join("edit")) {
        add(edited.into(), "x");
    }
    let script = args.iter().position(|arg| arg == "--python").unwrap() + 1;
    let script = PathBuf::from(&args[script]);
    let given = beside.join("given");
    let _ = fs::remove_dir_all(&given);
    fs::create_dir(&given).unwrap();
    for entry in fs::read_dir(script.parent().unwrap()).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        // Whatever isn't the script's own is something a Blender could open.
        if !["script.py", "request.json", "temp"].contains(&name) {
            fs::copy(&path, given.join(name)).unwrap();
        }
    }
    fs::copy(
        script.with_file_name("request.json"),
        beside.join("asked.json"),
    )
    .unwrap();
    if beside.join("crash").exists() {
        std::process::abort();
    }
    killed_if("killed");
    let result = script.with_file_name("result.json");
    fs::copy(beside.join("result.json"), result).unwrap();
    if beside.join("names.json").exists() {
        fs::copy(
            beside.join("names.json"),
            script.with_file_name("names.json"),
        )
        .unwrap();
    }
}

/// Lets SIGHUP and SIGINT end this program. One that a shell starts with `&` ignores the second, one
/// started with `nohup` the first, and so does all that they start: such as tests, and this.
#[cfg(unix)]
fn stop_ignoring_signals() {
    unsafe extern "C" {
        fn signal(number: i32, handler: usize) -> usize;
    }
    const SIGHUP: i32 = 1;
    const SIGINT: i32 = 2;
    const SIG_DFL: usize = 0;
    for number in [SIGHUP, SIGINT] {
        // SAFETY: this is C's `signal`, whose handler is as wide as a pointer. The default one runs no
        // code of this program.
        unsafe { signal(number, SIG_DFL) };
    }
}
