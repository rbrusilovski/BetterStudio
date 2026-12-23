//! Prints what a `.glb` file holds, or why it was refused:
//! `cargo run -p betterstudio-model-file --example read-model -- prop.glb`

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("usage: read-model <file.glb>");
        return ExitCode::from(2);
    };
    match betterstudio_model_file::read_file(Path::new(&path)) {
        Ok(model) => {
            println!("{:#}", serde_json::json!(model));
            ExitCode::SUCCESS
        }
        Err(refused) => {
            eprintln!("{refused}");
            ExitCode::FAILURE
        }
    }
}
