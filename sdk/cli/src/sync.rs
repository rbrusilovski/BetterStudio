//! `betterstudio sync status` and `betterstudio sync map` (decision 0008 rule 10, decision 0009
//! rules 11 and 13).
//!
//! `sync status` never starts the daemon and never calls Studio. It calls `sync.status` v2 with
//! the remembered `studio_id` (which `sync.status` takes as optional, so this command passes it
//! itself) and prints the scripts section: the sync tool, each mapped script file with its
//! revision and Git state, and the state a check or write last saw while the file is unchanged.
//! Below that it lists the Studio instances the daemon tracks, then what it isn't sure about:
//! instances in doubt (with the `studio.read` that settles each) and lost writes (check the
//! place by hand), for this daemon run only (decision 0010 rule 21), and how many changes were
//! never confirmed, a count that outlives a restart, with the command that lists them (decision
//! 0012 rule 12). It never calls anything verified (spec §23).
//!
//! `sync map` is the one command that writes `.betterstudio/sync.json`: it declares a folder
//! Script Sync keeps in step with a Studio instance. It asks first (`--yes` skips the question),
//! writes nothing else, and never starts the daemon.

use std::fs;
use std::io::Read;
use std::path::Path;

use betterstudio_adapter_filesystem::mapping::is_dot_path;
use betterstudio_adapter_filesystem::{
    SyncMappingProblem, SyncMappingRule, same_sync_dir, validate_sync_file,
};
use betterstudio_core::project::{Project, ProjectError};
use betterstudio_protocol::{
    AccessLevel, ErrorCode, SYNC_MAPPING_FILE, SYNC_MAPPING_FORMAT_VERSION, SyncFile, SyncFolder,
};
use betterstudio_sdk::frontdoor::reports::SyncMapReport;
use betterstudio_sdk::frontdoor::{FrontDoorError, exit, open_session, project_folder, studio};
use serde_json::{Value, json};

use crate::args::{MapArgs, MapTool, ProjectArgs};
use crate::connect::{ask, can_ask};
use crate::daemon::address;
use crate::output::{Output, client_name};

/// The largest `sync.json` `sync map` reads (decision 0009 rule 5).
const MAX_MAPPING_BYTES: u64 = 1024 * 1024;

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
    let request = client.request("sync.status", 2, input);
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
    let warnings: Vec<&str> = raw
        .result
        .warnings
        .iter()
        .map(|w| w.message.as_str())
        .collect();
    out.human(&render(
        output,
        choice.as_ref().map(|c| c.studio_id.as_str()),
        &warnings,
    ));
    Ok(code)
}

fn render(output: &Value, studio_id: Option<&str>, warnings: &[&str]) -> String {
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
    render_scripts(&mut text, &output["scripts"]);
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
    render_doubt(&mut text, output, !warnings.is_empty());
    for warning in warnings {
        text.push_str(&format!("Warning: {warning}\n"));
    }
    text
}

/// The in-doubt and lost lists (decision 0010 rule 21): what BetterStudio isn't sure about, and
/// what to run. Both cover this daemon run only, and the text says so. Then the changes never
/// confirmed, from before a restart too, and the command that lists them (decision 0012 rule 12);
/// nothing when there are none or the count is left out (a warning then says why). The lists hold only
/// property changes, so with a warning, which can be about another change in doubt, they say so.
fn render_doubt(text: &mut String, output: &Value, warned: bool) {
    let list = |name: &str| output[name].as_array().cloned().unwrap_or_default();
    let (in_doubt, lost) = (list("in_doubt"), list("lost"));
    let names = |entry: &Value| {
        entry["properties"]
            .as_array()
            .map(|p| {
                p.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default()
    };
    text.push_str(&format!(
        "In doubt and lost: this daemon run only (run {}, started {})\n",
        output["daemon_run"].as_str().unwrap_or("unknown"),
        output["daemon_started"].as_str().unwrap_or("unknown"),
    ));
    if in_doubt.is_empty() && lost.is_empty() {
        text.push_str(if warned {
            "  no property change in doubt or lost; the warnings below may name other changes\n"
        } else {
            "  nothing in doubt or lost\n"
        });
    }
    if !in_doubt.is_empty() {
        text.push_str(
            "In doubt (a write's outcome is unknown; no write to it goes ahead until a read \
             settles it):\n",
        );
    }
    for entry in &in_doubt {
        let studio = entry["studio_id"].as_str().unwrap_or("?");
        let path = entry["path"].as_str().unwrap_or("?");
        text.push_str(&format!(
            "  {path} ({}) in Studio {studio}, since {}, {}\n",
            names(entry),
            entry["since"].as_str().unwrap_or("?"),
            entry["error"]["code"].as_str().unwrap_or("unknown"),
        ));
        let read = serde_json::json!({ "studio_id": studio, "path": path });
        text.push_str(&format!(
            "    settle it: {}\n",
            betterstudio_sdk::frontdoor::readback::op_run_command("studio.read", &read)
        ));
    }
    if !lost.is_empty() {
        text.push_str(
            "Lost (in doubt when the Studio that had it went away, or the instance was replaced; \
             nobody can tell whether it landed: check the place by hand):\n",
        );
    }
    for entry in &lost {
        text.push_str(&format!(
            "  {} ({}) in Studio {}, since {}: {}\n",
            entry["path"].as_str().unwrap_or("?"),
            names(entry),
            entry["studio_id"].as_str().unwrap_or("?"),
            entry["since"].as_str().unwrap_or("?"),
            entry["reason"].as_str().unwrap_or("?"),
        ));
    }
    if let Some(count) = output["unknown_outcomes"]["count"]
        .as_u64()
        .filter(|&count| count > 0)
    {
        text.push_str(&format!(
            "{count} change(s) never confirmed: run \"betterstudio evidence list --result \
             inconclusive\"\n"
        ));
    }
}

/// The scripts section: what the daemon read from the disk and its memory, never from Studio.
fn render_scripts(text: &mut String, scripts: &Value) {
    let str_of = |v: &Value| v.as_str().unwrap_or("?").to_string();
    if scripts["state"] != "available" {
        let reason = scripts["reason"].as_str().unwrap_or("unknown");
        text.push_str(&format!("Script sync: not available ({reason}).\n"));
        if reason == "no_sync_tool" {
            text.push_str(
                "  For Script Sync, declare its folder with `betterstudio sync map <dir> \
                 <studio-path>`; a Rojo project's default.project.json is read as it is.\n",
            );
        }
    } else {
        let tool = match scripts["tool"].as_str() {
            Some("script_sync") => "Script Sync",
            Some("rojo") => "Rojo",
            _ => "none",
        };
        text.push_str(&format!(
            "Script sync: {tool}, mapping from {}{}\n",
            scripts["mapping_source"].as_str().unwrap_or("?"),
            scripts["git_head"]
                .as_str()
                .map(|head| format!(", Git HEAD {head}"))
                .unwrap_or_default()
        ));
        let files = scripts["files"].as_array().cloned().unwrap_or_default();
        if files.is_empty() {
            text.push_str("  no mapped script files yet\n");
        }
        for f in &files {
            text.push_str(&format!(
                "  {} -> {} ({})\n    revision {}  git {}\n",
                str_of(&f["path"]),
                str_of(&f["studio_path"]),
                str_of(&f["class_name"]),
                f["revision"].as_str().unwrap_or("none (no file)"),
                str_of(&f["git_state"]),
            ));
            if let Some(state) = f["last_state"].as_str() {
                text.push_str(&format!(
                    "    last seen {state}{} at {}\n",
                    f["last_reason"]
                        .as_str()
                        .map(|r| format!(" ({r})"))
                        .unwrap_or_default(),
                    str_of(&f["last_checked"])
                ));
            } else if f["changed_since_last_check"] == true {
                text.push_str(
                    "    changed on disk since it was last checked; run sync.check again\n",
                );
            } else {
                text.push_str("    not checked yet: run sync.check\n");
            }
        }
    }
    for note in scripts["warnings"].as_array().into_iter().flatten() {
        text.push_str(&format!(
            "  mapping note ({}): {}\n",
            str_of(&note["reason"]),
            str_of(&note["message"])
        ));
    }
}

// ---------------------------------------------------------------------------------------------
// sync map (decision 0009 rule 13)
// ---------------------------------------------------------------------------------------------

/// `betterstudio sync map <dir> <studio-path>`.
pub fn map(out: Output, args: MapArgs) -> u8 {
    match map_folder(out, &args) {
        Ok(report) => {
            if out.json {
                out.json(&report);
            } else {
                out.human(&format!(
                    "Wrote {}: Script Sync keeps {} in step with {} ({}). The daemon reads it \
                     on the next sync operation.",
                    report.file,
                    report.folder.dir,
                    report.folder.studio_path,
                    if report.replaced {
                        "replaced the entry for that folder"
                    } else {
                        "added"
                    }
                ));
            }
            exit::SUCCESS
        }
        Err(err) => out.fail(&err),
    }
}

fn refused(code: ErrorCode, message: impl Into<String>) -> FrontDoorError {
    FrontDoorError {
        code,
        message: message.into(),
        exit: exit::exit_code_for_error(code),
        details: None,
    }
}

fn map_folder(out: Output, args: &MapArgs) -> Result<SyncMapReport, FrontDoorError> {
    let MapTool::ScriptSync = args.tool;
    let folder = project_folder(args.project.project.as_deref())?;
    let shown = format!("{}/{SYNC_MAPPING_FILE}", studio::CONFIG_DIR);
    let project = match Project::open(&folder) {
        Ok(project) => project,
        Err(ProjectError::NotInitialised) => {
            return Err(FrontDoorError::invalid(
                "the folder isn't a BetterStudio project yet: run `betterstudio connect` first; \
                 nothing was written",
            ));
        }
        Err(err) => {
            return Err(FrontDoorError::invalid(format!(
                "{err}; nothing was written"
            )));
        }
    };

    // 1. The Studio path: a dot path of non-empty names.
    if !is_dot_path(&args.studio_path) {
        return Err(FrontDoorError::invalid(format!(
            "{:?} isn't a Studio dot path such as ServerScriptService or \
             ReplicatedStorage.Shared; nothing was written",
            args.studio_path
        )));
    }

    // 2. The folder, through core's path check, inside the project folder itself.
    let scoped = project
        .roots()
        .resolve(&args.dir)
        .map_err(|err| refused(err.code(), format!("{err}; nothing was written")))?;
    if scoped.root_index() != 0 {
        return Err(refused(
            ErrorCode::PathOutsideProject,
            "the folder must be inside the project folder, not an extra root; nothing was written",
        ));
    }
    let dir = scoped.relative_string();
    let first = dir.split('/').next().unwrap_or_default();
    if dir == "." || first.eq_ignore_ascii_case(studio::CONFIG_DIR) {
        return Err(refused(
            ErrorCode::PathOutsideProject,
            format!(
                "pick a folder inside the project folder, other than the project folder itself \
                 and {}; nothing was written",
                studio::CONFIG_DIR
            ),
        ));
    }
    let mut warnings = Vec::new();
    match fs::metadata(scoped.path()) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(FrontDoorError::invalid(format!(
                "{dir} is a file, not a folder; nothing was written"
            )));
        }
        Err(_) => warnings.push(format!(
            "{dir} doesn't exist yet: Script Sync creates it when you sync {} into its parent \
             folder",
            args.studio_path
        )),
    }
    let last_part = dir.rsplit('/').next().unwrap_or_default();
    let last_name = args.studio_path.rsplit('.').next().unwrap_or_default();
    if last_part != last_name {
        warnings.push(format!(
            "the folder's last part {last_part:?} isn't the Studio instance's name \
             {last_name:?}: Script Sync writes the synced instance as a folder named after it \
             inside the folder you pick, so if you picked {dir} in Script Sync, map \
             {dir}/{last_name} instead"
        ));
    }
    let entry = SyncFolder {
        dir: dir.clone(),
        studio_path: args.studio_path.clone(),
    };

    // 3. Merge with the existing file, which is untrusted input like any mapping, then check
    // the result with the same rules the loader applies, on the same resolved `dir`s (decision
    // 0009 rule 3), so `sync map` never writes a mapping the loader would refuse.
    let mut folders = read_existing(&folder, &shown)?;
    let (index, replaced) = match folders.iter().position(|f| same_sync_dir(&f.dir, &dir)) {
        Some(index) => {
            folders[index] = entry.clone();
            (index, true)
        }
        None => {
            folders.push(entry.clone());
            (folders.len() - 1, false)
        }
    };
    // The loader checks each `dir` in its resolved, project-relative form, so a hand-edited
    // spelling of a folder (`x/../scripts/A`) compares equal to the plain one; check the same
    // form here. A `dir` the path check refuses is compared as written (the loader drops it with
    // a warning). The file keeps every `dir` as written.
    let checked = SyncFile::ScriptSync {
        format_version: SYNC_MAPPING_FORMAT_VERSION,
        folders: folders
            .iter()
            .map(|f| SyncFolder {
                dir: project
                    .roots()
                    .resolve(&f.dir)
                    .map_or_else(|_| f.dir.clone(), |resolved| resolved.relative_string()),
                studio_path: f.studio_path.clone(),
            })
            .collect(),
    };
    let mapping = SyncFile::ScriptSync {
        format_version: SYNC_MAPPING_FORMAT_VERSION,
        folders,
    };
    if let Some(problem) = validate_sync_file(&checked).first() {
        return Err(mapping_refused(problem, &mapping, index, &shown));
    }

    // 4. Ask before writing (spec §13.2: configuration only with permission).
    if !args.yes {
        if !can_ask(out) {
            return Err(FrontDoorError::invalid(format!(
                "sync map writes {shown}: pass --yes to write it (with --json, or without a \
                 terminal, it can't ask); nothing was written"
            )));
        }
        for warning in &warnings {
            out.note(warning);
        }
        let answer = ask(&format!(
            "Declare that Script Sync keeps {dir} in step with {} in {shown}? [y/N] ",
            entry.studio_path
        ))?;
        if !matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes") {
            return Err(FrontDoorError::invalid("nothing was written"));
        }
    } else if !out.json {
        for warning in &warnings {
            out.note(warning);
        }
    }

    // 5. Write through a temporary file and a rename.
    let mut bytes = serde_json::to_vec_pretty(&mapping).expect("a sync mapping always serializes");
    bytes.push(b'\n');
    studio::write_config_file(&folder, SYNC_MAPPING_FILE, &bytes)?;
    Ok(SyncMapReport {
        file: shown,
        folder: entry,
        replaced,
        mapping,
        warnings,
    })
}

/// The folders already in `sync.json`, or none when there's no file. Refuses a file it can't
/// read, one that isn't valid, and one that names Rojo.
fn read_existing(folder: &Path, shown: &str) -> Result<Vec<SyncFolder>, FrontDoorError> {
    let path = folder.join(studio::CONFIG_DIR).join(SYNC_MAPPING_FILE);
    match fs::symlink_metadata(&path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(FrontDoorError::local(format!(
                "couldn't read {shown}: {err}; nothing was written"
            )));
        }
        Ok(meta) if !meta.is_file() => {
            return Err(FrontDoorError::invalid(format!(
                "{shown} isn't a regular file; remove it, then run sync map again; nothing was \
                 written"
            )));
        }
        Ok(meta) if meta.len() > MAX_MAPPING_BYTES => {
            return Err(FrontDoorError::invalid(format!(
                "{shown} is larger than 1 MiB; nothing was written"
            )));
        }
        Ok(_) => {}
    }
    let mut text = String::new();
    fs::File::open(&path)
        .and_then(|file| file.take(MAX_MAPPING_BYTES + 1).read_to_string(&mut text))
        .map_err(|err| {
            FrontDoorError::local(format!("couldn't read {shown}: {err}; nothing was written"))
        })?;
    let file: SyncFile = serde_json::from_str(&text).map_err(|err| {
        FrontDoorError::invalid(format!(
            "{shown} isn't a valid sync mapping ({err}); fix or remove it, then run sync map \
             again; nothing was written"
        ))
    })?;
    if file.format_version() != SYNC_MAPPING_FORMAT_VERSION {
        return Err(FrontDoorError::invalid(format!(
            "{shown} has format_version {}, which this build doesn't read; nothing was written",
            file.format_version()
        )));
    }
    match file {
        SyncFile::ScriptSync { folders, .. } => Ok(folders),
        SyncFile::Rojo { .. } => Err(FrontDoorError::invalid(format!(
            "{shown} names Rojo: a Rojo project is read from its project file, so it needs no \
             sync map; nothing was written"
        ))),
    }
}

/// Why the merged mapping can't be written, with a fix-it message (Rik's call: refuse and say
/// how to fix it). `index` is the new entry's place in the mapping's folders. A problem between
/// the new entry and an existing one names that entry; one between existing entries means the
/// file was already broken.
fn mapping_refused(
    problem: &SyncMappingProblem,
    mapping: &SyncFile,
    index: usize,
    shown: &str,
) -> FrontDoorError {
    let SyncFile::ScriptSync { folders, .. } = mapping else {
        return FrontDoorError::invalid(format!(
            "{shown} wouldn't be a valid sync mapping ({}); nothing was written",
            problem.message
        ));
    };
    if !problem.folders.contains(&index) {
        return FrontDoorError::invalid(format!(
            "{shown} already breaks a mapping rule ({}); fix or remove it, then run sync map \
             again; nothing was written",
            problem.message
        ));
    }
    let entry = &folders[index];
    let other = problem
        .folders
        .iter()
        .find(|&&i| i != index)
        .map(|&i| &folders[i]);
    let message = match (problem.rule, other) {
        (SyncMappingRule::OverlappingFolders, Some(other)) => format!(
            "{} overlaps {} already in {shown}; folders may not overlap, so nothing was \
             written. To map {} instead, delete {shown} (or that entry in it) and run sync map \
             again",
            entry.dir, other.dir, entry.dir
        ),
        (SyncMappingRule::DuplicateStudioPath, Some(other)) => format!(
            "{} is already mapped to {} in {shown} as {} (Studio paths are compared without \
             case); nothing was written. To map it to {} instead, delete {shown} (or that entry \
             in it) and run sync map again",
            entry.studio_path, other.dir, other.studio_path, entry.dir
        ),
        _ => format!(
            "{shown} wouldn't be a valid sync mapping ({}); nothing was written",
            problem.message
        ),
    };
    FrontDoorError::invalid(message)
}
