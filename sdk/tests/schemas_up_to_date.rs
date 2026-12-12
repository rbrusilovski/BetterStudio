//! Fails while `sdk/schemas/` differs from what the Rust types produce (decision 0004 rule 4).

use std::path::Path;

use betterstudio_sdk::schemas::{diff, read_dir, registry, render};

#[test]
fn schemas_up_to_date() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas");
    let actual = read_dir(&dir).unwrap_or_else(|err| panic!("cannot read sdk/schemas/: {err}"));
    let drift = diff(&render(&registry()), &actual);
    let report: Vec<String> = drift.iter().map(ToString::to_string).collect();
    assert!(
        drift.is_empty(),
        "sdk/schemas/ is out of date:\n{}\nRun `cargo run -p betterstudio-sdk --bin gen-schemas` and commit sdk/schemas/.",
        report.join("\n")
    );
}
