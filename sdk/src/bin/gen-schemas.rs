//! Regenerates `sdk/schemas/` from the schema registry in `betterstudio_sdk::schemas`.
//!
//! Run: `cargo run -p betterstudio-sdk --bin gen-schemas`

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use betterstudio_sdk::schemas::{self, Drift, SchemaEntry};

fn main() -> ExitCode {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas");
    let result = regenerate(&dir, &schemas::registry(), &mut io::stdout());
    match result {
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

/// Writes the schemas of `entries` into `dir`, creating it if needed, then prints each file it
/// added, changed or removed to `out`. If the write fails, nothing is printed.
fn regenerate(dir: &Path, entries: &[SchemaEntry], out: &mut impl Write) -> io::Result<usize> {
    let expected = schemas::render(entries);
    let changes = schemas::diff(&expected, &schemas::read_dir(dir)?);
    schemas::write(dir, &expected)?;
    for change in changes {
        match change {
            Drift::Missing(file) => writeln!(out, "wrote {file}")?,
            Drift::Stale(file) => writeln!(out, "updated {file}")?,
            Drift::Extra(file) => writeln!(out, "removed {file}")?,
        }
    }
    Ok(expected.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A fresh, empty folder under the system temp dir, unique to this test and process.
    fn test_dir(test: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "betterstudio-gen-schemas-{test}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn probe_entry() -> SchemaEntry {
        SchemaEntry {
            name: "probe",
            schema: schemars::schema_for!(u32),
        }
    }

    #[test]
    fn reports_each_change_it_made() {
        let dir = test_dir("reports_each_change_it_made");
        fs::write(dir.join("old.schema.json"), "{}\n").unwrap();
        let mut out = Vec::new();

        let count = regenerate(&dir, &[probe_entry()], &mut out).unwrap();

        assert_eq!(count, 1);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "removed old.schema.json\nwrote probe.schema.json\n"
        );
        assert!(dir.join("probe.schema.json").is_file());
        assert!(!dir.join("old.schema.json").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn creates_a_missing_folder() {
        let parent = test_dir("creates_a_missing_folder");
        let dir = parent.join("schemas");
        let mut out = Vec::new();

        regenerate(&dir, &[probe_entry()], &mut out).unwrap();

        assert_eq!(String::from_utf8(out).unwrap(), "wrote probe.schema.json\n");
        assert!(dir.join("probe.schema.json").is_file());
        fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn reports_nothing_when_the_write_fails() {
        let dir = test_dir("reports_nothing_when_the_write_fails");
        // A folder where the schema file should go makes the write fail on every OS.
        fs::create_dir(dir.join("probe.schema.json")).unwrap();
        let mut out = Vec::new();

        let result = regenerate(&dir, &[probe_entry()], &mut out);

        assert!(result.is_err(), "writing over a folder must fail");
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "",
            "no change may be reported"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
