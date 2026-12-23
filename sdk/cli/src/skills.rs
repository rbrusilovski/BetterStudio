//! `betterstudio skills check`: the checker for whoever writes a skill (decision 0019). Installing
//! and using skills are later steps of roadmap 2B.

use betterstudio_sdk::frontdoor::reports::{SkillCheckReport, SkillNote, SkillPartReport};
use betterstudio_sdk::frontdoor::{FrontDoorError, exit};
use betterstudio_skill_package::{Finding, Package, Reason, Refused, tokens};

use crate::args::SkillsCheckArgs;
use crate::output::Output;

/// Checks the package in a folder and prints what an author wants to know. None of the package's
/// own text is printed, because an agent may be reading and no person has approved the package (0019
/// rule 6).
pub fn check(out: Output, args: SkillsCheckArgs) -> u8 {
    let report = match report(&args) {
        Ok(report) => report,
        Err(refused) => return out.fail(&error(&refused)),
    };
    if out.json {
        out.json(&report);
    } else {
        out.human(&human(&report));
    }
    exit::SUCCESS
}

fn report(args: &SkillsCheckArgs) -> Result<SkillCheckReport, Refused> {
    let package = Package::read_folder(&args.folder)?;
    let notes = package.check(&betterstudio_core::daemon::registry().list())?;
    let manifest = package.manifest();
    let parts = manifest.parts.iter().enumerate().map(|(at, part)| {
        let field = format!("parts[{at}]");
        SkillPartReport {
            line: package.line(&field),
            field,
            kind: part.kind.word().into(),
            tokens: tokens::count(package.text(&part.path).unwrap_or_default()),
            most_tokens: part.kind.most_tokens(),
        }
    });
    let notes = notes.into_iter().map(|note| SkillNote {
        file: note.file,
        line: note.line,
        field: note.field,
        message: note.message,
    });
    Ok(SkillCheckReport {
        id: manifest.id.to_string(),
        version: manifest.version.to_string(),
        sha256: package.checksum(),
        parts: parts.collect(),
        notes: notes.collect(),
    })
}

fn error(refused: &Refused) -> FrontDoorError {
    let error = refused.to_operation_error();
    let what = match refused.reason {
        Reason::Unreadable => "the skill package couldn't be checked, so nothing is known about it",
        Reason::Broken | Reason::NewerFormat => "the skill package was refused",
    };
    FrontDoorError {
        code: error.code,
        message: format!("{what}:\n{}", error.message),
        exit: exit::exit_code_for_error(error.code),
        details: error.details,
    }
}

fn human(report: &SkillCheckReport) -> String {
    let mut text = format!(
        "{} {} is a good package.\n  checksum {}\n",
        report.id, report.version, report.sha256
    );
    for part in &report.parts {
        let line = part.line.map(|line| format!(", line {line}"));
        text.push_str(&format!(
            "  `{}`{} ({}): about {} of {} tokens\n",
            part.field,
            line.unwrap_or_default(),
            part.kind,
            part.tokens,
            part.most_tokens
        ));
    }
    for note in &report.notes {
        let note = Finding {
            file: note.file.clone(),
            line: note.line,
            field: note.field.clone(),
            message: note.message.clone(),
            ..Finding::default()
        };
        text.push_str(&format!("  Note: {note}\n"));
    }
    text
}
