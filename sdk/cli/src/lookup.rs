//! `betterstudio knowledge lookup` (roadmap 2D): exact Roblox API names, from this computer's
//! snapshot. It gives the same answer as the daemon's `knowledge.lookup`, from the same code, but
//! needs no daemon and no project.
//!
//! Roblox's own sentences are shown after `Roblox says:`, their other lines behind `|`, with every
//! control and invisible character as `\u{…}`, so none can pass for BetterStudio's words or redraw
//! the terminal. As in a search, that holds for a terminal of 80 columns or more.

use std::fmt::Write as _;

use betterstudio_knowledge::lookup::{
    Answer, Lookup, MOST_TOKENS, Match, Query, Reader, Refused, Security, SnapshotUsed, Source,
};
use betterstudio_knowledge::place::Place;
use betterstudio_protocol::ErrorCode;
use betterstudio_protocol::ids::escape_invisible;
use betterstudio_sdk::frontdoor::{FrontDoorError, exit};
use betterstudio_skill_package::tokens;
use serde::Serialize;
use serde_json::json;

use crate::args::LookupArgs;
use crate::output::Output;
use crate::search::wrapped;

/// `knowledge lookup`. Exits 0 whenever the reference could be read, also for a name that isn't
/// in it.
pub fn run(out: Output, args: LookupArgs) -> u8 {
    let query = Query {
        names: args.names,
        read: args.read.map(Into::into),
        from: args.from,
        snapshot: args.snapshot,
    };
    answer(
        out,
        |reader, place| reader.look_up(place, &query),
        |found| wrapped(&text(found)),
    )
}

/// Shows what `read` finds in this computer's snapshot, or why it can't. An answer is measured as
/// JSON, and its text can cost more: then it is asked again with less in it.
pub fn answer<T: Serialize>(
    out: Output,
    read: impl Fn(&Reader, &Place) -> Result<T, Refused>,
    text: impl Fn(&T) -> String,
) -> u8 {
    let found = Place::of_this_user().map_err(Refused::Snapshot);
    let found = found.and_then(|place| {
        let mut reader = Reader::default();
        loop {
            let found = read(&reader, &place)?;
            if out.json {
                return Ok(found);
            }
            let tokens = tokens::count(&text(&found));
            if tokens <= MOST_TOKENS || !reader.make_room(tokens) {
                return Ok(found);
            }
        }
    });
    show_or_fail(out, found.map_err(why), text)
}

/// A refusal as the command line gives it.
pub fn why(refused: Refused) -> FrontDoorError {
    match refused {
        Refused::Query(message) => FrontDoorError::invalid(message),
        // As the operation says it, so that both can be read the same way.
        Refused::Snapshot(err) => {
            let (reason, message) = Refused::unavailable(&err);
            FrontDoorError {
                code: ErrorCode::CapabilityUnavailable,
                message,
                exit: exit::STUDIO_UNAVAILABLE,
                details: Some(json!({ "reason": reason })),
            }
        }
    }
}

/// Shows what was found, or why there is nothing, and gives the exit code.
pub fn show_or_fail<T: Serialize>(
    out: Output,
    found: Result<T, FrontDoorError>,
    text: impl FnOnce(&T) -> String,
) -> u8 {
    match found {
        Ok(found) if out.json => out.json(&found),
        Ok(found) => out.human(&text(&found)),
        Err(err) => return out.fail(&err),
    }
    exit::SUCCESS
}

/// A source's `text`, each line safe to print. All but the first are moved to the right and marked,
/// so that none reads like a line of ours.
pub fn lines(text: &str, by: usize) -> String {
    let safe = text.lines().map(escape_invisible);
    safe.collect::<Vec<_>>()
        .join(&format!("\n{}| ", " ".repeat(by)))
}

fn text(lookup: &Lookup) -> String {
    let mut text = String::new();
    for answer in &lookup.answers {
        show(&mut text, answer);
        text.push('\n');
    }
    if let Some(left_out) = &lookup.left_out {
        let _ = writeln!(text, "{left_out}\n");
    }
    text.push_str(&sources(&lookup.sources));
    text.push_str(&snapshot(&lookup.snapshot));
    text
}

/// Each source with its link and credits.
pub fn sources(sources: &[Source]) -> String {
    let mut text = String::new();
    for source in sources {
        let (file, link) = (
            escape_invisible(&source.file),
            escape_invisible(&source.link),
        );
        let _ = writeln!(text, "Source: {file}\n  {link}");
        for credit in &source.credits {
            let _ = writeln!(text, "  {}", escape_invisible(credit));
        }
    }
    text
}

/// Which snapshot answered, and what to know about it.
pub fn snapshot(used: &SnapshotUsed) -> String {
    let mut text = String::new();
    let _ = write!(
        text,
        "Snapshot: Studio {}, from {}, content id {}",
        escape_invisible(&used.studio_build),
        escape_invisible(&used.commit_date),
        escape_invisible(&used.content_id)
    );
    if let Some(warning) = &used.warning {
        let _ = write!(text, "\nWarning: {warning}");
    }
    if !used.missing.is_empty() {
        let _ = write!(
            text,
            "\nEngine data was removed from it. Missing: {}.",
            used.missing.join("; ")
        );
    }
    text
}

fn show(text: &mut String, answer: &Answer) {
    let _ = writeln!(
        text,
        "{}: {}",
        escape_invisible(&answer.asked),
        escape_invisible(&answer.says)
    );
    for found in &answer.matches {
        show_match(text, found);
    }
    for (what, list) in [
        ("On classes below it", &answer.on_subclasses),
        ("Elsewhere", &answer.elsewhere),
        (
            "Spelled alike, but not what you asked for",
            &answer.close_names,
        ),
    ] {
        if !list.is_empty() {
            let _ = writeln!(text, "  {what}: {}", escape_invisible(&list.join(", ")));
        }
    }
    for more in &answer.more {
        let read = serde_json::to_value(more.read).unwrap_or_default();
        let _ = writeln!(
            text,
            "  There is more: --read {} --from {} --snapshot {} (of {})",
            read.as_str().unwrap_or_default(),
            more.from,
            escape_invisible(&more.snapshot),
            more.of
        );
    }
}

fn show_match(text: &mut String, found: &Match) {
    let mut line = |label: &str, value: &str| {
        let _ = writeln!(text, "    {label}{}", lines(value, 6));
    };
    line("", &format!("{} ({})", found.name, found.kind));
    if let Some(signature) = &found.signature {
        line("  ", signature);
    }
    if let Some(class) = &found.inherited_by {
        line("Inherited by: ", class);
    }
    match &found.security {
        Some(Security::Both(level)) => line("Security: ", level),
        Some(Security::Split(split)) => line(
            "Security: ",
            &format!("read {}, write {}", split.read, split.write),
        ),
        None => {}
    }
    if let Some(needed) = &found.capabilities {
        let none = if needed.is_empty() { "none" } else { "" };
        line("Capabilities: ", &(needed.join(", ") + none));
    }
    if let Some(safety) = &found.thread_safety {
        line("Thread safety: ", safety);
    }
    if !found.not_given.is_empty() {
        line("Not stated in the reference: ", &found.not_given.join(", "));
    }
    if let Some(deprecated) = &found.deprecated {
        let label = match deprecated.tagged {
            Some(true) => "Deprecated",
            Some(false) => "Not tagged deprecated, but there is a message",
            None => "There is a deprecation message",
        };
        match &deprecated.roblox_says {
            Some(says) => line(&format!("{label}. Roblox says: "), says),
            None => line(label, "."),
        }
    }
    if !found.deprecated_types.is_empty() {
        line(
            "Types that are deprecated, or have a message about that: ",
            &found.deprecated_types.join(", "),
        );
    }
    for (label, list) in [
        ("Tags: ", &found.tags),
        ("Hides: ", &found.hides),
        ("Inherits: ", found.inherits.as_ref().unwrap_or(&Vec::new())),
    ] {
        if !list.is_empty() {
            line(label, &list.join(", "));
        }
    }
    // Any name can stand here, also one that reads like a label of ours.
    for (name, value) in &found.other {
        let label = format!("Roblox's field `{}`: ", escape_invisible(name));
        line(&label, &value.to_string());
    }
    let says = [&found.roblox_says.summary, &found.roblox_says.text];
    for says in says.into_iter().flatten() {
        line("Roblox says: ", says);
    }
    for parameter in &found.parameters {
        if let Some(says) = &parameter.roblox_says {
            let name = parameter.name.as_deref().unwrap_or("a parameter");
            line(
                &format!("Roblox says of {}: ", escape_invisible(name)),
                says,
            );
        }
    }
    for returned in &found.returns {
        if let Some(says) = &returned.roblox_says {
            line("Roblox says of what it returns: ", says);
        }
    }
    for members in &found.members {
        let kind = escape_invisible(&members.kind.replace('_', " "));
        line(&format!("{kind}: "), &members.names.join(", "));
    }
    if !found.children.is_empty() {
        line("Classes that inherit from it: ", &found.children.join(", "));
    }
}

#[cfg(test)]
mod tests {
    use betterstudio_knowledge::lookup::{
        Deprecated, Members, Parameter, Returned, RobloxSays, Split,
    };

    use super::*;

    /// A crafted snapshot could hold characters that turn a terminal's text around, in any field.
    #[test]
    fn every_field_of_a_match_is_shown_escaped() {
        let hostile = || "a\u{202e}\u{1b}b".to_string();
        let found = Match {
            name: hostile(),
            kind: hostile(),
            source: hostile(),
            inherited_by: Some(hostile()),
            hides: vec![hostile()],
            signature: Some(hostile()),
            security: Some(Security::Split(Split {
                read: hostile(),
                write: hostile(),
            })),
            capabilities: Some(vec![hostile()]),
            thread_safety: Some(hostile()),
            not_given: vec![hostile()],
            deprecated: Some(Deprecated {
                tagged: Some(true),
                roblox_says: Some(hostile()),
            }),
            deprecated_types: vec![hostile()],
            tags: vec![hostile()],
            inherits: Some(vec![hostile()]),
            parameters: vec![Parameter {
                name: Some(hostile()),
                of_type: None,
                default: None,
                roblox_says: Some(hostile()),
            }],
            returns: vec![Returned {
                of_type: None,
                roblox_says: Some(hostile()),
            }],
            other: [(hostile(), json!(hostile()))].into_iter().collect(),
            roblox_says: RobloxSays {
                summary: Some(hostile()),
                text: Some(hostile()),
            },
            members: vec![Members {
                kind: hostile(),
                names: vec![hostile()],
            }],
            children: vec![hostile()],
        };
        let mut text = String::new();
        show_match(&mut text, &found);
        assert!(!text.contains(['\u{202e}', '\u{1b}']), "{text:?}");
        // All of them were shown.
        assert!(text.matches("202e").count() >= 22, "{text}");
    }

    /// Wherever a terminal of 80 columns breaks a line, and wherever a text has its own.
    #[test]
    fn robloxs_words_cannot_begin_a_line_of_ours() {
        for before in 0..90 {
            let posing = "Security:\u{a0}None";
            let says = format!("{}\u{a0}{posing}\n{posing}", "x".repeat(before));
            let text = format!("    Roblox says: {}\n", lines(&says, 6));
            for line in wrapped(&text).lines() {
                assert!(line.chars().count() <= 80, "{before}: {line}");
                let further_in = line.starts_with("        ");
                let posing = line.trim_start().starts_with(posing);
                assert!(!posing || further_in, "{before}: {line}");
            }
        }
    }
}
