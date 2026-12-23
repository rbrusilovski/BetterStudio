//! `betterstudio knowledge search` and `knowledge read` (roadmap 2D): plain questions, and pages,
//! from this computer's snapshot. They give the same answers as the daemon's `knowledge.search`
//! and `knowledge.read`, from the same code, but need no daemon and no project.
//!
//! Every text from a source is shown behind `|`, with control and invisible characters as
//! `\u{…}`, so none can pass for BetterStudio's words or redraw the terminal.

use std::fmt::Write as _;

use betterstudio_knowledge::lookup::Reader;
use betterstudio_knowledge::search::{Found, PageQuery, PageText, Question, SearchAnswer};
use betterstudio_protocol::ids::escape_invisible;

use crate::args::{ReadArgs, SearchArgs};
use crate::lookup::{answer, snapshot, sources};
use crate::output::Output;

/// `knowledge search`. Exits 0 whenever the snapshot could be read, also when nothing fits.
pub fn search(out: Output, args: SearchArgs) -> u8 {
    let question = Question {
        question: args.question.join(" "),
        from: args.from,
    };
    answer(
        out,
        |place| Reader::default().search(place, &question),
        search_text,
    )
}

/// `knowledge read`.
pub fn read(out: Output, args: ReadArgs) -> u8 {
    let query = PageQuery {
        page: args.page,
        from: args.from,
    };
    answer(
        out,
        |place| Reader::default().read_page(place, &query),
        page_text,
    )
}

/// `text` as a quote: each line safe to print, and marked.
fn quoted(text: &str) -> String {
    text.lines()
        .map(|line| format!("  | {}\n", escape_invisible(line)))
        .collect()
}

fn search_text(found: &SearchAnswer) -> String {
    let mut text = format!("{}\n", escape_invisible(&found.says));
    let mut line = |indent: usize, line: &str| {
        let _ = writeln!(text, "{}{}", " ".repeat(indent), escape_invisible(line));
    };
    for word in &found.read_as {
        line(
            0,
            &format!("Read \"{}\" as \"{}\".", word.asked, word.read_as),
        );
    }
    for name in &found.names {
        line(0, "");
        line(0, &format!("{}: {}", name.name, name.says));
        if name.deprecated {
            line(2, "Roblox's reference calls it deprecated.");
        }
        for (what, list) in [
            ("Elsewhere", &name.elsewhere),
            ("Spelled alike", &name.close_names),
        ] {
            if !list.is_empty() {
                line(2, &format!("{what}: {}", list.join(", ")));
            }
        }
    }
    for disagreement in &found.disagreements {
        line(0, "");
        line(0, &format!("Sources disagree: {}", disagreement.about));
        for side in &disagreement.positions {
            line(2, &format!("{}: {}", whose(&side.whose), side.says));
            line(4, &format!("As of: {}", side.as_of));
            line(4, &format!("Applies to: {}", side.applies_to));
            line(4, &side.link);
            if let Some(changed) = &side.changed {
                line(4, changed);
            }
        }
    }
    for ours in &found.our_findings {
        line(0, "");
        line(0, &format!("BetterStudio measured: {}", ours.says));
        line(2, &ours.as_of);
        line(2, &format!("Applies to: {}", ours.applies_to));
        line(2, &ours.evidence);
    }
    for passage in &found.passages {
        show(&mut text, passage);
    }
    if let Some(left_out) = &found.left_out {
        let _ = writeln!(text, "\n{left_out}");
    }
    text.push('\n');
    text.push_str(&sources(&found.sources));
    text.push_str(&snapshot(&found.snapshot));
    text
}

fn whose(words: &str) -> &str {
    match words {
        "ours" => "BetterStudio measured",
        "roblox" => "Roblox's page",
        _ => "A community page",
    }
}

fn show(text: &mut String, passage: &Found) {
    let mut line = |line: &str| {
        let _ = writeln!(text, "{}", escape_invisible(line));
    };
    line("");
    line(&format!("{}: {}", whose(&passage.whose), passage.title));
    line(&format!("  {}", passage.as_of));
    for careful in &passage.careful {
        line(&format!("  Careful: {careful}"));
    }
    if !passage.lacks.is_empty() {
        line(&format!("  Not in it: {}", passage.lacks.join(", ")));
    }
    text.push_str(&quoted(&passage.quote));
    if let Some(on) = &passage.read_on {
        let _ = writeln!(
            text,
            "  Read on: betterstudio knowledge read \"{}\" --from {}",
            escape_invisible(&on.page),
            on.from
        );
    }
    if let Some(name) = &passage.look_up {
        let _ = writeln!(
            text,
            "  Look up: betterstudio knowledge lookup \"{}\"",
            escape_invisible(name)
        );
    }
}

fn page_text(page: &PageText) -> String {
    let mut text = format!(
        "{}: {}\n{}\n",
        whose(&page.whose),
        escape_invisible(&page.title),
        escape_invisible(&page.as_of)
    );
    for careful in &page.careful {
        let _ = writeln!(text, "Careful: {careful}");
    }
    text.push_str(&quoted(&page.quote));
    if let Some(more) = page.more {
        let _ = writeln!(text, "There is more: --from {more} (of {})", page.of);
    }
    text.push('\n');
    text.push_str(&sources(std::slice::from_ref(&page.source)));
    text.push_str(&snapshot(&page.snapshot));
    text
}
