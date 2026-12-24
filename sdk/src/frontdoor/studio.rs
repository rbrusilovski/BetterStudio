//! The remembered Studio (decision 0008 rule 8): `.betterstudio/studio.json`, written by
//! `betterstudio connect` when a person chooses a Studio, and read by both front doors to fill
//! `studio_id` into a request whose operation's input requires one and leaves it out, and, by
//! name, into `sync.check`, `sync.read_script` and `sync.write_script`, whose `studio_id` is
//! optional (decision 0009 rule 12, amending 0008 rule 8; decision 0010 rule 7).
//!
//! `studio.probe`'s `studio_id` is optional, so it is never filled: no command adds a hidden undo
//! waypoint in Studio (decision 0007 rule 12). The three sync operations call no `execute_luau`,
//! so filling theirs adds none either. Nothing here ever picks a Studio.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use betterstudio_protocol::{
    ErrorCode, OperationDescriptor, OperationError, STUDIO_CHOICE_FILE,
    STUDIO_CHOICE_FORMAT_VERSION, StudioChoice,
};
use serde_json::Value;

use super::{FrontDoorError, Invocation, asked_for};

/// The project's BetterStudio folder, as `betterstudio_core::project::CONFIG_DIR` names it. The
/// sdk can't depend on core, so the name is repeated here; a CLI test checks they agree.
pub const CONFIG_DIR: &str = ".betterstudio";

/// What the person sees for the file, relative to the project folder.
fn shown() -> String {
    format!("{CONFIG_DIR}/{STUDIO_CHOICE_FILE}")
}

/// `<folder>/.betterstudio/studio.json`.
pub fn choice_path(folder: &Path) -> PathBuf {
    folder.join(CONFIG_DIR).join(STUDIO_CHOICE_FILE)
}

/// Reads the remembered Studio of the project in `folder`: `None` if there is no
/// `studio.json`. A file that isn't a valid choice is `invalid_request` (exit 2), with the file
/// named relative to the project folder.
pub fn read_choice(folder: &Path) -> Result<Option<StudioChoice>, FrontDoorError> {
    let text = match fs::read_to_string(choice_path(folder)) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(FrontDoorError::local(format!(
                "couldn't read {}: {err}",
                shown()
            )));
        }
    };
    parse_choice(&text).map(Some)
}

/// Parses a `studio.json`, checking `format_version` first so it gets its own message.
pub fn parse_choice(text: &str) -> Result<StudioChoice, FrontDoorError> {
    let malformed = |reason: String| {
        FrontDoorError::invalid(format!(
            "{} is malformed: {reason}; run `betterstudio connect` to choose a Studio again",
            shown()
        ))
    };
    let value: Value = serde_json::from_str(text).map_err(|err| malformed(err.to_string()))?;
    match value.get("format_version") {
        Some(found) if found.as_u64() != Some(u64::from(STUDIO_CHOICE_FORMAT_VERSION)) => {
            return Err(FrontDoorError::invalid(format!(
                "{} has format_version {found}; this build reads {STUDIO_CHOICE_FORMAT_VERSION}",
                shown()
            )));
        }
        _ => {}
    }
    let choice: StudioChoice =
        serde_json::from_value(value).map_err(|err| malformed(err.to_string()))?;
    if choice.studio_id.is_empty() {
        return Err(malformed("studio_id is empty".into()));
    }
    Ok(choice)
}

/// Writes `choice` as the project's remembered Studio, through a temporary file in
/// `.betterstudio/` and a rename, so a crash never leaves half a file and a reader sees the old
/// choice or the new one. Replaces an earlier choice. `.betterstudio/` must already exist as a
/// real folder (the project is initialised); nothing is written through a link.
pub fn write_choice(folder: &Path, choice: &StudioChoice) -> Result<(), FrontDoorError> {
    let json = serde_json::to_string_pretty(choice).expect("a Studio choice always serializes");
    write_config_file(folder, STUDIO_CHOICE_FILE, json.as_bytes())
}

/// Writes `name` in the project's `.betterstudio/` folder through a temporary file there and a
/// rename, replacing any earlier file. `.betterstudio/` must already exist as a real folder (the
/// project is initialised); nothing is written through a link, and nothing outside it.
pub fn write_config_file(folder: &Path, name: &str, bytes: &[u8]) -> Result<(), FrontDoorError> {
    let shown = format!("{CONFIG_DIR}/{name}");
    let config = folder.join(CONFIG_DIR);
    match fs::symlink_metadata(&config) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(FrontDoorError::local(format!(
                "{CONFIG_DIR} isn't a folder, so {shown} wasn't written"
            )));
        }
        Err(err) => {
            return Err(FrontDoorError::local(format!(
                "couldn't find {CONFIG_DIR}: {err}"
            )));
        }
    }
    let temp = config.join(format!("{name}.{}-{}.tmp", std::process::id(), nanos()));
    let written = write_new(&temp, bytes).and_then(|()| fs::rename(&temp, config.join(name)));
    if let Err(err) = written {
        let _ = fs::remove_file(&temp);
        return Err(FrontDoorError::local(format!(
            "couldn't write {shown}: {err}"
        )));
    }
    Ok(())
}

/// Something that differs between two temporary files of one process.
fn nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Whether an operation's input requires a `studio_id`: its input schema lists `studio_id` as
/// `required`. `studio.probe`'s is optional, so it is never filled.
pub fn requires_studio_id(descriptor: &OperationDescriptor) -> bool {
    descriptor
        .input_schema
        .get("required")
        .and_then(Value::as_array)
        .is_some_and(|required| required.iter().any(|field| field == "studio_id"))
}

/// The operations whose `studio_id` is optional but filled all the same (decision 0009 rule 12,
/// and decision 0010 rule 7 for `sync.read_script`): none calls `execute_luau`, so filling adds
/// no hidden undo waypoint, and without it a script write is never checked against Studio.
pub const FILLED_BY_NAME: [&str; 3] = ["sync.check", "sync.read_script", "sync.write_script"];

/// Whether a front door fills the remembered `studio_id` into this operation's input when it is
/// left out: its input requires one (0008 rule 8), or it is named in [`FILLED_BY_NAME`] (0009
/// rule 12).
pub fn fills_studio_id(descriptor: &OperationDescriptor) -> bool {
    requires_studio_id(descriptor) || FILLED_BY_NAME.contains(&descriptor.name.as_str())
}

/// What [`fill_studio_id`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filled {
    /// The caller's input already names a `studio_id`; it is kept.
    Given,
    /// The operation's input doesn't take a filled one (or the operation isn't known), or it is
    /// optional and no Studio has been chosen, so nothing was added.
    NotRequired,
    /// It is required, but no Studio has been chosen: the daemon will refuse the request.
    NoChoice,
    /// The remembered Studio's id was added.
    FromChoice(String),
}

/// Which operation's input `invocation` gives a `studio_id` in: `own`, which describes its operation,
/// or the tool that it runs for a skill, from `all`.
pub fn takes_the_studio<'a>(
    invocation: &Invocation,
    own: Option<&'a OperationDescriptor>,
    all: &'a [OperationDescriptor],
) -> Option<&'a OperationDescriptor> {
    let operation = invocation.operation.as_str();
    match asked_for(operation, &invocation.input).0 {
        asked if asked == operation => own,
        tool => {
            let tools = all.iter().filter(|d| d.name.as_str() == tool);
            tools.max_by_key(|d| d.version.get())
        }
    }
}

/// Fills the remembered `studio_id` into `invocation`'s input when [`fills_studio_id`] says so of
/// `descriptor`, from [`takes_the_studio`], and the input leaves it out (decision 0008 rule 8, 0009
/// rule 12). Never overrides a `studio_id` the caller gave, and never fills one into any other
/// operation whose `studio_id` is optional.
pub fn fill_studio_id(
    invocation: &mut Invocation,
    descriptor: Option<&OperationDescriptor>,
    choice: Option<&StudioChoice>,
) -> Filled {
    if invocation.names_studio() {
        return Filled::Given;
    }
    let Some(descriptor) = descriptor.filter(|d| fills_studio_id(d)) else {
        return Filled::NotRequired;
    };
    let Some(choice) = choice else {
        return if requires_studio_id(descriptor) {
            Filled::NoChoice
        } else {
            Filled::NotRequired
        };
    };
    let operation = invocation.operation.as_str();
    let for_a_skill = asked_for(operation, &invocation.input).0 != operation;
    let input = match for_a_skill {
        true => &mut invocation.input["input"],
        false => &mut invocation.input,
    };
    let Some(input) = input.as_object_mut() else {
        return Filled::NotRequired;
    };
    input.insert("studio_id".into(), Value::String(choice.studio_id.clone()));
    Filled::FromChoice(choice.studio_id.clone())
}

/// The hint a front door adds when a request whose `studio_id` came from `studio.json` fails
/// because that Studio [`is_gone`] (decision 0008 rule 8).
pub const CHOOSE_AGAIN: &str = "run `betterstudio connect` to choose a Studio again";

/// Whether `error` says that the Studio it was sent to isn't there: `not_connected`, as Studio's
/// MCP server answered, or a write that was cut off and whose readback was answered so. When
/// BetterStudio's own connection broke or its daemon is stopping, that is `not_connected` too, but
/// choosing a Studio again wouldn't help.
pub fn is_gone(error: &OperationError) -> bool {
    let details = error.details.as_ref();
    let answered = details.is_some_and(|details| details.get("reply").is_some());
    let recovery = details.and_then(|details| details.pointer("/recovery/reason"));
    (error.code == ErrorCode::NotConnected && answered)
        || recovery.is_some_and(|reason| reason == "studio_gone")
}

/// The hint when an operation needs a Studio and none has been chosen.
pub const CHOOSE_FIRST: &str = "no Studio is chosen for this project: run `betterstudio connect`, or give studio_id in the input";

#[cfg(test)]
mod tests {
    use super::*;
    use betterstudio_protocol::{DurationClass, OperationName, OperationVersion, SideEffects};
    use serde_json::json;

    fn descriptor(name: &str, required: &[&str]) -> OperationDescriptor {
        OperationDescriptor {
            name: OperationName::parse(name).unwrap(),
            version: OperationVersion::new(1).unwrap(),
            description: String::new(),
            side_effects: SideEffects::ReadOnly,
            required_access: SideEffects::ReadOnly.required_access(),
            needs_approval: false,
            duration: DurationClass::Instant,
            cost: String::new(),
            needs_editor: true,
            deadline_seconds: None,
            input_schema: json!({ "type": "object", "required": required }),
            output_schema: json!({}),
            tool: None,
        }
    }

    fn choice(id: &str) -> StudioChoice {
        StudioChoice {
            format_version: 1,
            studio_id: id.into(),
            studio_name: Some("Fixture".into()),
            place_name: None,
        }
    }

    fn temp_project() -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("bs-frontdoor-{}-{}", std::process::id(), nanos()));
        fs::create_dir_all(dir.join(CONFIG_DIR)).unwrap();
        dir
    }

    /// Decision 0008 rule 8: the hint is for a Studio that isn't there any more, not for every
    /// `not_connected`.
    #[test]
    fn frontdoor_says_to_choose_again_only_when_the_chosen_studio_is_gone() {
        let error = |code, details: Value| OperationError {
            code,
            message: String::new(),
            resource: None,
            details: Some(details),
            retriable: true,
        };
        let not_connected = |details| error(ErrorCode::NotConnected, details);
        for reply in [
            "studio_id_not_connected",
            "place_not_open",
            "no_studio_connected",
        ] {
            assert!(
                is_gone(&not_connected(json!({ "reply": reply }))),
                "{reply}"
            );
        }
        // A write that was cut off, whose readback then found the Studio gone.
        let recovery = json!({ "state": "not_attempted", "reason": "studio_gone" });
        let stage = "tools/call execute_luau";
        assert!(is_gone(&not_connected(
            json!({ "stage": stage, "recovery": recovery })
        )));
        // Studio's server broke off, or the daemon is stopping: the choice still holds.
        for details in [
            json!({ "stage": "tools/call inspect_instance" }),
            json!({ "reason": "edit_turn", "studio_id": "<studio-id-1>" }),
            json!({ "reason": "file_turn" }),
        ] {
            assert!(!is_gone(&not_connected(details.clone())), "{details}");
        }
        let missing = json!({ "reply": "instance_not_found" });
        assert!(!is_gone(&error(ErrorCode::InvalidRequest, missing)));
    }

    #[test]
    fn frontdoor_studio_id_is_filled_only_where_required_and_missing() {
        let read = descriptor("studio.read", &["path", "studio_id"]);
        let probe = descriptor("studio.probe", &[]);
        let remembered = choice("<studio-id-1>");

        let mut inv = Invocation::new("studio.read", 2, json!({ "path": "Workspace" })).unwrap();
        assert_eq!(
            fill_studio_id(&mut inv, Some(&read), Some(&remembered)),
            Filled::FromChoice("<studio-id-1>".into())
        );
        assert_eq!(inv.input["studio_id"], "<studio-id-1>");

        // The caller's own id is kept.
        let mut inv = Invocation::new(
            "studio.read",
            1,
            json!({ "path": "Workspace", "studio_id": "<mine>" }),
        )
        .unwrap();
        assert_eq!(
            fill_studio_id(&mut inv, Some(&read), Some(&remembered)),
            Filled::Given
        );
        assert_eq!(inv.input["studio_id"], "<mine>");

        // Never for the probe, whose studio_id is optional.
        let mut inv = Invocation::new("studio.probe", 1, json!({})).unwrap();
        assert_eq!(
            fill_studio_id(&mut inv, Some(&probe), Some(&remembered)),
            Filled::NotRequired
        );
        assert_eq!(inv.input, json!({}));

        // No choice: nothing added.
        let mut inv = Invocation::new("studio.read", 2, json!({ "path": "Workspace" })).unwrap();
        assert_eq!(
            fill_studio_id(&mut inv, Some(&read), None),
            Filled::NoChoice
        );
        assert!(inv.input.get("studio_id").is_none());

        // The sync operations, by name, though their studio_id is optional (0009 rule 12).
        for name in FILLED_BY_NAME {
            let sync = descriptor(name, &[]);
            let mut inv = Invocation::new(name, 1, json!({})).unwrap();
            assert_eq!(
                fill_studio_id(&mut inv, Some(&sync), Some(&remembered)),
                Filled::FromChoice("<studio-id-1>".into()),
                "{name}"
            );
            let mut inv = Invocation::new(name, 1, json!({})).unwrap();
            assert_eq!(
                fill_studio_id(&mut inv, Some(&sync), None),
                Filled::NotRequired,
                "{name}: no choice is no error, the operation reports it"
            );
        }
        let status = descriptor("sync.status", &[]);
        let mut inv = Invocation::new("sync.status", 2, json!({})).unwrap();
        assert_eq!(
            fill_studio_id(&mut inv, Some(&status), Some(&remembered)),
            Filled::NotRequired
        );

        // A tool that runs for a skill gets it in its own input, by the same rule.
        let all = [
            descriptor("asset.import", &["file", "studio_id"]),
            descriptor("mesh.inspect", &["file"]),
        ];
        let run = descriptor("skills.run_change", &["use", "tool", "input"]);
        for (tool, given, filled) in [
            (
                "asset.import",
                json!({}),
                json!({ "studio_id": "<studio-id-1>" }),
            ),
            (
                "asset.import",
                json!({ "studio_id": "s" }),
                json!({ "studio_id": "s" }),
            ),
            ("mesh.inspect", json!({}), json!({})),
            ("no.tool", json!({}), json!({})),
            ("asset.import", json!(1), json!(1)),
        ] {
            let input = json!({ "use": "u", "tool": tool, "input": given });
            let mut inv = Invocation::new("skills.run_change", 1, input).unwrap();
            let takes = takes_the_studio(&inv, Some(&run), &all);
            fill_studio_id(&mut inv, takes, Some(&remembered));
            let wanted = json!({ "use": "u", "tool": tool, "input": filled });
            assert_eq!(inv.input, wanted);
        }

        // An operation the daemon didn't list: nothing added.
        let mut inv = Invocation::new("studio.read", 2, json!({})).unwrap();
        assert_eq!(
            fill_studio_id(&mut inv, None, Some(&remembered)),
            Filled::NotRequired
        );
    }

    #[test]
    fn frontdoor_studio_choice_absent_present_and_replaced() {
        let project = temp_project();
        assert_eq!(read_choice(&project).unwrap(), None, "absent file");
        write_choice(&project, &choice("<studio-id-1>")).unwrap();
        assert_eq!(
            read_choice(&project).unwrap(),
            Some(choice("<studio-id-1>"))
        );
        write_choice(&project, &choice("<studio-id-2>")).unwrap();
        assert_eq!(
            read_choice(&project).unwrap(),
            Some(choice("<studio-id-2>"))
        );
        let left: Vec<_> = fs::read_dir(project.join(CONFIG_DIR))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(left, ["studio.json"], "no temporary file is left");
        fs::remove_dir_all(&project).unwrap();
    }

    #[test]
    fn frontdoor_malformed_studio_choice_is_invalid_request_named_relative() {
        let project = temp_project();
        let path = choice_path(&project);
        for (text, needle) in [
            ("not json", "malformed"),
            (r#"{"format_version":1}"#, "studio_id"),
            (r#"{"format_version":1,"studio_id":"a","extra":1}"#, "extra"),
            (
                r#"{"format_version":2,"studio_id":"a"}"#,
                "format_version 2",
            ),
            (r#"{"format_version":1,"studio_id":""}"#, "empty"),
        ] {
            fs::write(&path, text).unwrap();
            let err = read_choice(&project).unwrap_err();
            assert_eq!(
                (err.code, err.exit),
                (ErrorCode::InvalidRequest, 2),
                "{text}"
            );
            assert!(err.message.contains(".betterstudio/studio.json"), "{err}");
            assert!(err.message.contains(needle), "{text}: {err}");
            let full = project.to_string_lossy().into_owned();
            assert!(!err.message.contains(&full), "no full path: {err}");
        }
        fs::remove_dir_all(&project).unwrap();
    }

    #[test]
    fn frontdoor_studio_choice_is_not_written_without_the_config_folder() {
        let project = temp_project();
        fs::remove_dir(project.join(CONFIG_DIR)).unwrap();
        let err = write_choice(&project, &choice("a")).unwrap_err();
        assert_eq!(err.exit, 1);
        assert!(!project.join(CONFIG_DIR).exists(), "nothing created");
        fs::remove_dir_all(&project).unwrap();
    }
}
