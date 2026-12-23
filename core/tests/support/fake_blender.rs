//! Test-only: a stand-in for Blender, so that what surrounds `mesh.inspect` is tested without one.
//! It is copied beside the files that say what it should do:
//!
//! - `version`: what it says to `--version`.
//! - `result.json`: what it finds, whatever it is asked.
//! - `runs`: it adds a line here for each script it runs.
//! - `edit`: if there, the path of a file it adds a byte to while it runs.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

fn main() {
    let beside = std::env::current_exe().unwrap();
    let beside = beside.parent().unwrap();
    let args: Vec<_> = std::env::args_os().collect();
    if args.iter().any(|arg| arg == "--version") {
        print!("{}", fs::read_to_string(beside.join("version")).unwrap());
        return;
    }
    let add = |file: PathBuf, text: &str| {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    };
    add(beside.join("runs"), "run\n");
    if let Ok(edited) = fs::read_to_string(beside.join("edit")) {
        add(edited.into(), "x");
    }
    let script = args.iter().position(|arg| arg == "--python").unwrap() + 1;
    let folder = PathBuf::from(&args[script]);
    let result = folder.with_file_name("result.json");
    fs::copy(beside.join("result.json"), result).unwrap();
}
