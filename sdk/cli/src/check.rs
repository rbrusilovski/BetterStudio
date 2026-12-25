//! `betterstudio knowledge check` (roadmap 2F): which uses of Roblox's API in a script are
//! mistakes. It gives the same answer as the daemon's `knowledge.check`, from the same code and
//! under the same limits, but needs no daemon and no project.
//!
//! What the script has is shown after `written:`, with every control and invisible character as
//! `\u{…}`.

use std::fmt::Write as _;
use std::pin::pin;
use std::sync::{Arc, mpsc};
use std::thread;

use betterstudio_knowledge::check::{self, Checked, Failed, Finding, KnownKind, More, Verdict};
use betterstudio_knowledge::lookup::{MOST_TOKENS, Refused, short_id};
use betterstudio_knowledge::place::Place;
use betterstudio_protocol::ErrorCode;
use betterstudio_protocol::ids::escape_invisible;
use betterstudio_sdk::frontdoor::{FrontDoorError, exit};
use betterstudio_skill_package::tokens;
use betterstudio_toolkit::process::Stop;
use serde_json::json;

use crate::args::CheckArgs;
use crate::lookup::{lines, show_or_fail, snapshot, sources};
use crate::output::Output;
use crate::search::wrapped;

/// `knowledge check`. Exits 0 whenever the script could be checked, whatever was found.
pub fn run(out: Output, args: &CheckArgs) -> u8 {
    let from = args.from.unwrap_or(0) as usize;
    let place = Place::of_this_user().map_err(Refused::Snapshot);
    let script = place.and_then(|place| Ok((place, check::read(&args.file)?)));
    let checked = script.map_err(Failed::Refused).and_then(|(place, script)| {
        let kind = KnownKind::of_file(args.kind.map(Into::into), &args.file);
        let snapshot = args.snapshot.as_deref();
        check::check_apart(&place, &script, kind, from, snapshot, &stopped_by_ctrl_c())
    });
    show_or_fail(out, checked.map_err(why), |found| {
        fitting(found.clone(), from)
    })
}

/// The answer from finding `from` on as text, with the last findings left for later while it costs
/// too much. It is measured as JSON, and its text can cost more.
fn fitting(mut checked: Checked, from: usize) -> String {
    loop {
        let text = wrapped(&text(&checked));
        let shown = checked.findings.len();
        if tokens::count(&text) <= MOST_TOKENS || shown < 2 {
            return text;
        }
        checked.findings.pop();
        let number = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let of = checked.more.map_or(number(from + shown), |more| more.of);
        let from = number(from + shown - 1);
        let snapshot = short_id(&checked.snapshot.content_id);
        checked.more = Some(More { from, of, snapshot });
    }
}

/// Ctrl-C reaches only this program, so it has to pass it on: the one that checks would work on. When
/// this returns, it listens.
fn stopped_by_ctrl_c() -> Arc<Stop> {
    let stop = Arc::new(Stop::default());
    let asked = Arc::clone(&stop);
    let (listens, listening) = mpsc::channel();
    thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let Ok(runtime) = runtime else { return };
        let pressed = runtime.block_on(async {
            let mut pressed = pin!(tokio::signal::ctrl_c());
            // It listens from the first time it is asked.
            tokio::select! {
                biased;
                pressed = &mut pressed => return pressed,
                () = std::future::ready(()) => {}
            }
            let _ = listens.send(());
            pressed.await
        });
        if pressed.is_ok() {
            asked.ask("cancel_requested");
        }
    });
    // It fails when nothing can listen. Then Ctrl-C ends this program at once.
    let _ = listening.recv();
    stop
}

fn why(failed: Failed) -> FrontDoorError {
    match failed {
        Failed::Refused(refused) => crate::lookup::why(refused),
        Failed::Stopped { all_gone } => FrontDoorError {
            code: ErrorCode::Cancelled,
            message: "the check was stopped, so it gives no result".into(),
            exit: exit::FAILED,
            details: Some(json!({ "reason": "cancel_requested", "all_gone": all_gone })),
        },
        Failed::Unfinished {
            code,
            reason,
            message,
            all_gone,
            ..
        } => FrontDoorError {
            code,
            message,
            exit: match code {
                ErrorCode::InvalidRequest => exit::INVALID,
                _ => exit::FAILED,
            },
            details: Some(json!({ "reason": reason, "all_gone": all_gone })),
        },
    }
}

fn text(checked: &Checked) -> String {
    let mut text = format!("{}\n\n", escape_invisible(&checked.says));
    let _ = match checked.kind {
        Some(kind) => writeln!(text, "Judged as: {}\n", kind.as_str()),
        None => writeln!(text, "Judged as: not known, --kind can tell\n"),
    };
    for place in &checked.unread {
        let why = escape_invisible(&place.why);
        let _ = writeln!(text, "Line {} can't be read: {why}.", place.line);
    }
    if !checked.unread.is_empty() {
        text.push('\n');
    }
    for finding in &checked.findings {
        show(&mut text, finding);
        text.push('\n');
    }
    if let Some(more) = &checked.more {
        let _ = writeln!(
            text,
            "There is more: --from {} --snapshot {} (of {})\n",
            more.from,
            escape_invisible(&more.snapshot),
            more.of
        );
    }
    text.push_str("Not checked:\n");
    for what in &checked.not_checked {
        let _ = writeln!(text, "  {what}");
    }
    text.push('\n');
    text.push_str(&sources(&checked.sources));
    text.push_str(&snapshot(&checked.snapshot));
    text
}

fn show(text: &mut String, finding: &Finding) {
    let verdict = match finding.verdict {
        Verdict::Mistake => "mistake",
        Verdict::Outdated => "outdated",
        Verdict::Unsure => "unsure",
    };
    let reason = serde_json::to_value(finding.reason).unwrap_or_default();
    let _ = writeln!(
        text,
        "{}:{} {verdict} ({})\n  written: {}\n  {}",
        finding.line,
        finding.column,
        reason.as_str().unwrap_or_default(),
        escape_invisible(&finding.written),
        escape_invisible(&finding.says),
    );
    let mut line = |label: &str, value: &str| {
        let _ = writeln!(text, "  {label}: {}", lines(value, 4));
    };
    if let Some(name) = &finding.right_name {
        line("Use instead", name);
    }
    if !finding.close_names.is_empty() {
        line("Spelled alike", &finding.close_names.join(", "));
    }
    if let Some(says) = &finding.roblox_says {
        line("Roblox says", says);
    }
    if let Some(times) = finding.times {
        let also: Vec<String> = finding.also_on.iter().map(u32::to_string).collect();
        let also = match also.is_empty() {
            true => String::new(),
            false => format!(", also on line {}", also.join(", ")),
        };
        line("In the script", &format!("{times} times{also}"));
    }
    if let Some(link) = &finding.link {
        line("Source", link);
    }
}

#[cfg(test)]
mod tests {
    use betterstudio_knowledge::check::Reason;

    use super::*;

    /// The text can cost more than the JSON that was measured. What is left out must be readable
    /// from where the text ends, and only from the same copy.
    #[test]
    fn what_the_text_leaves_out_says_where_to_go_on() {
        let finding = json!({
            "verdict": "mistake", "reason": "made_up", "line": 1, "column": 2,
            "written": "Made.Up", "says": "made up words ".repeat(60),
        });
        let checked = serde_json::from_value(json!({
            "snapshot": {
                "studio_build": "0.1.2.3", "content_id": "0123456789abcdef".repeat(4),
                "commit_date": "2026-01-01T00:00:00Z", "fetched_at": "2026-01-02T00:00:00Z",
                "up_to_date": true, "checked": true,
            },
            "says": "It says.", "judged": 60, "not_judged": 0, "findings": vec![finding; 60],
            "not_checked": [], "sources": [],
        }));
        let text = fitting(checked.unwrap(), 7);
        assert!(tokens::count(&text) <= MOST_TOKENS);
        let shown = text.matches("1:2 mistake").count();
        assert!((1..60).contains(&shown), "{shown}");
        let more = format!("--from {} --snapshot 0123456789ab (of 67)", 7 + shown);
        assert!(text.contains(&more), "{text}");
    }

    /// A script, or a crafted snapshot, could hold characters that turn a terminal's text around.
    #[test]
    fn every_field_of_a_finding_is_shown_escaped() {
        let hostile = || "a\u{202e}\u{1b}b".to_string();
        let finding = Finding {
            verdict: Verdict::Mistake,
            reason: Reason::MadeUp,
            line: 1,
            column: 2,
            written: hostile(),
            says: hostile(),
            right_name: Some(hostile()),
            close_names: vec![hostile()],
            roblox_says: Some(hostile()),
            link: Some(hostile()),
            times: Some(3),
            also_on: vec![4, 5],
        };
        let mut text = String::new();
        show(&mut text, &finding);
        assert!(!text.contains(['\u{202e}', '\u{1b}']), "{text:?}");
        assert_eq!(text.matches("202e").count(), 6, "{text}");
        assert!(text.contains("3 times, also on line 4, 5"), "{text}");
    }
}
