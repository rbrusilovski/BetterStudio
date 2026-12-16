//! `betterstudio sync status` (decision 0008 rule 10): what the daemon knows about this project's
//! sync before roadmap 1.6, and nothing more.
//!
//! It never starts the daemon. It calls `sync.status` with the remembered `studio_id` (which
//! `sync.status` takes as optional, so this command passes it itself), lists the Studio
//! instances the daemon tracks with their revisions, and says script sync isn't available yet.
//! It never calls anything synced or verified (spec §23).

use betterstudio_protocol::AccessLevel;
use betterstudio_sdk::frontdoor::{FrontDoorError, exit, open_session, project_folder, studio};
use serde_json::{Value, json};

use crate::args::ProjectArgs;
use crate::daemon::address;
use crate::output::{Output, client_name};

/// What the human text says about scripts until 1.6.
pub const SCRIPTS_LINE: &str = "Script sync: not available yet (roadmap 1.6).";

/// `betterstudio sync status`.
pub async fn run(out: Output, args: ProjectArgs) -> u8 {
    match status(out, args).await {
        Ok(code) => code,
        Err(err) => out.fail(&err),
    }
}

async fn status(out: Output, args: ProjectArgs) -> Result<u8, FrontDoorError> {
    let folder = project_folder(args.project.as_deref())?;
    let address = address().await?;
    let mut client = open_session(&address, &folder, AccessLevel::ReadOnly, client_name()).await?;
    let choice = studio::read_choice(&folder)?;
    let input = match &choice {
        Some(choice) => json!({ "studio_id": choice.studio_id }),
        None => json!({}),
    };
    let request = client.request("sync.status", 1, input);
    let raw = client
        .call_raw(&request)
        .await
        .map_err(|err| FrontDoorError::client(&err))?;
    let code = exit::exit_code(&raw.result);
    if out.json {
        out.line(&raw.text);
        return Ok(code);
    }
    let Some(output) = raw.result.output.as_ref().filter(|_| code == exit::SUCCESS) else {
        out.human(&betterstudio_sdk::frontdoor::summarize(&raw.result));
        return Ok(code);
    };
    out.human(&render(
        output,
        choice.as_ref().map(|c| c.studio_id.as_str()),
    ));
    Ok(code)
}

fn render(output: &Value, studio_id: Option<&str>) -> String {
    let mut text = format!(
        "Project {}\n",
        output["project"].as_str().unwrap_or("(unknown)")
    );
    match studio_id {
        Some(id) => text.push_str(&format!(
            "Studio: {id} (remembered in .betterstudio/studio.json)\n"
        )),
        None => text.push_str(
            "Studio: none chosen (run `betterstudio connect`); showing every Studio's tracked \
             instances\n",
        ),
    }
    text.push_str(
        "Tracked Studio instances (read or written by any session of this daemon since it \
         started):\n",
    );
    let instances = output["instances"].as_array().cloned().unwrap_or_default();
    if instances.is_empty() {
        text.push_str("  none yet: an instance is tracked once something reads or writes it\n");
    }
    for i in &instances {
        let baseline: Vec<&str> = i["baseline_properties"]
            .as_array()
            .map(|names| names.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        text.push_str(&format!(
            "  {} ({})  revision {}{}\n",
            i["path"].as_str().unwrap_or("?"),
            i["class_name"].as_str().unwrap_or("?"),
            i["revision"].as_str().unwrap_or("?"),
            if studio_id.is_none() {
                format!("  in Studio {}", i["studio_id"].as_str().unwrap_or("?"))
            } else {
                String::new()
            }
        ));
        if !baseline.is_empty() {
            text.push_str(&format!("    baseline: {}\n", baseline.join(", ")));
        }
    }
    text.push_str(SCRIPTS_LINE);
    text
}
