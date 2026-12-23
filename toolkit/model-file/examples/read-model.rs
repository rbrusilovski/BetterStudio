//! Prints what a `.glb` file holds, or why it was refused:
//! `cargo run -p betterstudio-model-file --example read-model -- prop.glb`

use std::path::Path;
use std::process::ExitCode;

/// JSON as it is safe to print: marks that JSON allows but a terminal could act on, or that change
/// the order of the text, become `\u` escapes.
fn escaped(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c != '\n' && c.escape_debug().nth(1) == Some('u') {
            for unit in c.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("usage: read-model <file.glb>");
        return ExitCode::from(2);
    };
    match betterstudio_model_file::read_file(Path::new(&path)) {
        Ok(model) => {
            println!("{}", escaped(&format!("{:#}", serde_json::json!(model))));
            ExitCode::SUCCESS
        }
        Err(refused) => {
            eprintln!("{refused}");
            ExitCode::FAILURE
        }
    }
}
