//! `betterstudio asset approve-upload`: a person says yes to uploading one version of one model file,
//! once (roadmap 2E). It is no operation, because no agent may say yes: it runs here, asks on the
//! terminal, and has no option that answers for them. It uploads nothing. An agent with a terminal of
//! its own can still answer it: `docs/upload-by-hand.md`.

use std::time::SystemTime;

use betterstudio_core::ops::asset::unreadable;
use betterstudio_core::ops::by_hand::can_import;
use betterstudio_core::ops::by_hand::steps::{ACCOUNT, GUIDE};
use betterstudio_core::ops::by_hand::yes::{Model, Yes, Yeses, shown_time};
use betterstudio_core::paths::display_path;
use betterstudio_core::project::Project;
use betterstudio_protocol::time::rfc3339;
use betterstudio_protocol::{ErrorCode, OperationError};
use betterstudio_sdk::frontdoor::{FrontDoorError, exit, project_folder};

use crate::args::ApproveUploadArgs;
use crate::connect::{person_is_here, types_the_number};
use crate::output::Output;
use crate::skills::failure;

/// `asset approve-upload`: returns the exit code.
pub fn approve_upload(out: Output, args: &ApproveUploadArgs) -> u8 {
    match run(out, args) {
        Ok(()) => exit::SUCCESS,
        Err(err) => out.fail(&err),
    }
}

fn no_yes(message: &str) -> FrontDoorError {
    FrontDoorError {
        code: ErrorCode::ApprovalRequired,
        message: message.into(),
        exit: exit::REFUSED,
        details: None,
    }
}

/// What went wrong, for the person who wanted their yes to end.
fn not_taken_back(what: &str, err: OperationError) -> FrontDoorError {
    let mut failed = failure(err);
    failed.message = match failed.code {
        // Meant for an agent, so in other words.
        ErrorCode::ApprovalRequired => format!(
            "nothing was taken back for {what}: what was noted about its yes is damaged, or from another \
             version of BetterStudio. To be sure that no yes for this file counts, say yes to it again, \
             which replaces what was noted, and take that yes back"
        ),
        _ => format!(
            "nothing was taken back for {what}, so a yes for it may still count: {}",
            failed.message
        ),
    };
    failed
}

fn run(out: Output, args: &ApproveUploadArgs) -> Result<(), FrontDoorError> {
    if !person_is_here(out) {
        return Err(no_yes(
            "only a person can say yes to an upload, after seeing what it is, or take a yes back: ask them \
             to run this command in a terminal, without --json and without sending what it says to a \
             file. No agent may answer for them",
        ));
    }
    let project = Project::open(&project_folder(args.project.project.as_deref())?);
    let project = project.map_err(|err| failure(err.to_operation_error()))?;
    let path = project.roots().resolve(&args.file);
    let path = path.map_err(|err| failure(err.to_operation_error()))?;
    let spot = Yeses::in_home().spot(&project, &path).map_err(failure)?;
    if args.take_back {
        // As it was found: a link in the project leads to another file's yes.
        let file = match path.root_index() {
            0 => path.relative_string(),
            _ => project.roots().spelled(&path),
        };
        let what = format!(
            "{file:?} in the project folder {:?}",
            display_path(project.folder())
        );
        out.human(&match spot.take_back() {
            Ok(true) => format!(
                "Your yes for {what} is taken back, and never counts again. What BetterStudio knows of \
                 earlier imports is kept. If you pressed Import already, that upload stays on Roblox, and \
                 BetterStudio can't check any more what arrived. If the file is still open in Studio's \
                 import window, close it and clear the panel Import Queue."
            ),
            Ok(false) => format!(
                "BetterStudio knows of no yes for {what} that could still be used, so nothing changed. A \
                 yes that you gave under another name or in another project folder still counts. If the \
                 file or the folder was renamed or moved, use the name and the folder from when you said \
                 yes."
            ),
            Err(err) => return Err(not_taken_back(&what, err)),
        });
        return Ok(());
    }
    let model = Model::read(path.path()).map_err(|err| failure(unreadable(&err)))?;
    can_import(&model).map_err(failure)?;
    let earlier = spot.find();

    let file = &model.file;
    // Another folder that the project names can hold a file with the same path.
    let folder = match path.root_index() {
        0 => String::new(),
        _ => format!(
            "# In a folder outside the usual project folder: {:?}\n",
            project.roots().spelled(&path)
        ),
    };
    // It can be long, so it goes above the question: what is asked must stay in sight.
    let each = (earlier.as_ref().ok().and_then(Option::as_ref))
        .map(Yes::each_import)
        .unwrap_or_default();
    if !each.is_empty() {
        out.human(&format!(
            "# What BetterStudio knows of earlier imports of this file, the latest first. Times are in \
             UTC, and it is {} now.\n#   - {}\n",
            shown_time(&rfc3339(SystemTime::now())),
            each.join("\n#   - ")
        ));
    }
    let gap = if each.is_empty() { "" } else { "\n" };
    out.human(&format!(
        "{gap}# Say yes to one upload to Roblox?\n\
         # File: {:?}\n\
         {folder}\
         # SHA-256: {}\n\
         # Size: {} bytes\n\
         # Uploaded: {}, and whatever else is in the file\n\
         # It can't be undone: what is on Roblox stays there.\n\
         # Account: {ACCOUNT}\n\
         # This command uploads nothing. You import the file yourself in Studio, and your agent gives\n\
         # you the steps. Your yes is for exactly these bytes, and for one import.",
        path.relative_string(),
        file.sha256,
        file.bytes,
        model.uploads(),
    ));
    let note = match &earlier {
        Ok(yes) => yes.as_ref().and_then(Yes::may_be_imported).map(|what| {
            format!(
                "{what}\n# Did you press Import at any time since the earliest of the times above, also \
                 long after you got the steps? Then this would be another upload."
            )
        }),
        Err(_) => Some(
            "what was noted about an earlier yes for this file can't be read. If it was imported \
             already, this would be another upload."
                .into(),
        ),
    };
    if let Some(note) = note {
        out.human(&format!("# NOTE: {note}"));
    }
    let question = "# To say yes, type {number}. Anything else changes nothing: ";
    if !types_the_number(question)? {
        // It may have changed while the question was open.
        return Err(no_yes(match spot.find() {
            Ok(None) => "that wasn't the number, so there is no yes",
            Ok(Some(yes)) if yes.is_open() => match spot.model(&yes) {
                Ok(None) => {
                    "that wasn't the number, so there is no new yes. The copy of the file for the yes you \
                     gave before is gone, so that yes has ended now"
                }
                _ => {
                    "that wasn't the number, so there is no new yes. The yes you gave this file before \
                     wasn't taken back, and may still be used. To take it back, run this command again \
                     with --take-back"
                }
            },
            _ => "that wasn't the number, so there is no new yes, and nothing changed",
        }));
    }
    // The very bytes that were shown: the file isn't read again.
    let named = path.relative_string();
    let yes = spot.give(&named, &model).map_err(failure)?;
    // The person hears the steps from an agent, so this shows them the path without one.
    out.human(&format!(
        "Your yes is noted, and nothing was uploaded. It is for this copy of the file:\n\n\
         {}\n\n\
         Tell your agent to go on: it runs asset.import_by_hand again, and gives you the steps. When \
         Studio asks for the file, copy the path from here. If your agent names another one, stop. \
         In Studio, the model's name is the file's name in that path, without .glb.\n\n\
         Before you press Import, do the two checks on this page:\n\n\
         {GUIDE}\n\n\
         Keep this window open until you are done.",
        spot.shown(&yes)
    ));
    Ok(())
}
