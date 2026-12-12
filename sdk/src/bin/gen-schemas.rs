//! Regenerates `sdk/schemas/` from the schema registry in `betterstudio_sdk::schemas`.
//!
//! Run: `cargo run -p betterstudio-sdk --bin gen-schemas`

use std::fs;
use std::io;
use std::path::Path;
use std::process::ExitCode;

use betterstudio_sdk::schemas::{self, Drift};

fn main() -> ExitCode {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas");
    match regenerate(&dir) {
        Ok(count) => {
            println!("{count} schema file(s) up to date in sdk/schemas/");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("gen-schemas: sdk/schemas/: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Writes the registry's schemas into `dir`, printing each file it adds, changes or removes.
fn regenerate(dir: &Path) -> io::Result<usize> {
    fs::create_dir_all(dir)?;
    let expected = schemas::render(&schemas::registry());
    for change in schemas::diff(&expected, &schemas::read_dir(dir)?) {
        match change {
            Drift::Missing(file) => println!("wrote {file}"),
            Drift::Stale(file) => println!("updated {file}"),
            Drift::Extra(file) => println!("removed {file}"),
        }
    }
    schemas::write(dir, &expected)?;
    Ok(expected.len())
}
