//! `betterstudio knowledge search` and `knowledge read` (roadmap 2D): plain questions, and pages,
//! from this computer's snapshot. They give the same answers as the daemon's `knowledge.search`
//! and `knowledge.read`, from the same code, but need no daemon and no project.
//!
//! Every text from a source is shown behind `|`, with control and invisible characters as
//! `\u{…}`, so none can pass for BetterStudio's words or redraw the terminal.

use std::fmt::Write as _;

use betterstudio_knowledge::lookup::{Reader, Refused};
use betterstudio_knowledge::search::{
    Disagreement, Found, PageQuery, PageText, Question, SearchAnswer,
};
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
        |place| {
            let found = Reader::default().search(place, &question);
            found.map_err(refusal)
        },
        |found| wrapped(&search_text(found)),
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
        |place| {
            let page = Reader::default().read_page(place, &query);
            page.map_err(refusal)
        },
        |page| wrapped(&page_text(page)),
    )
}

/// A refusal, in the commands' words where a person reads it. With `--json` too: it is this
/// command that refuses.
fn refusal(refused: Refused) -> Refused {
    match refused {
        Refused::Query(message) => Refused::Query(in_commands(&message)),
        other => other,
    }
}

/// The widest line, in columns: what a terminal usually has.
const WIDEST: usize = 78;

/// `text` with its long lines broken between words. A terminal would break them anywhere, and then
/// the rest of a source's title could stand where BetterStudio's own lines begin. The rest of a
/// quote stays behind its `|`, and other rests are further in than any line of ours.
fn wrapped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        // Commands are there to be copied.
        let copied = ["  Read on: ", "  Look up: "];
        if copied.iter().any(|start| line.starts_with(start)) {
            out.push_str(line);
            continue;
        }
        let rest_after = if line.starts_with("  | ") {
            "  | "
        } else {
            "        "
        };
        let mut column = 0;
        for word in line.split_inclusive(' ') {
            // Other alphabets can have letters of two columns.
            let letters = word.trim_end().chars();
            let wide: usize = letters.map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
            if column > rest_after.len() && column + wide > WIDEST {
                out.truncate(out.trim_end_matches(' ').len());
                out.push('\n');
                out.push_str(rest_after);
                column = rest_after.len();
            }
            out.push_str(word);
            column += wide + word.len() - word.trim_end().len();
        }
    }
    out
}

/// `text` as a quote: each line safe to print, and marked.
fn quoted(text: &str) -> String {
    text.lines()
        .map(|line| format!("  | {}\n", escape_invisible(line)))
        .collect()
}

/// BetterStudio's own words in an answer, which name the operations, with the commands instead.
fn in_commands(says: &str) -> String {
    let mut says = says.replace("with this `from`", "with this `--from`");
    for (operation, command) in [
        ("`from` ", "`--from` "),
        ("`knowledge.lookup`", "`knowledge lookup`"),
        ("`knowledge.read`", "`knowledge read`"),
        ("`read_on`", "\"Read on\""),
        ("`look_up`", "\"Look up\""),
        ("`disagreements` has", "\"Sources disagree\" has"),
        ("See `names`.", "See below."),
    ] {
        says = says.replace(operation, command);
    }
    escape_invisible(&says)
}

/// A command to copy. An id or a name that a shell could take for something else gets none.
fn command(name: &str, value: &str, rest: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || " ._-/:+,@".contains(c);
    let value = escape_invisible(value);
    if value.chars().all(plain) {
        format!("betterstudio knowledge {name} \"{value}\"{rest}")
    } else {
        format!("`knowledge {name}`{rest}, with this between quotes that suit your shell: {value}")
    }
}

fn disagreements(all: &[Disagreement]) -> String {
    let mut text = String::new();
    let mut line = |indent: usize, line: &str| {
        let _ = writeln!(text, "{}{}", " ".repeat(indent), escape_invisible(line));
    };
    for disagreement in all {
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
        if let Some(missing) = &disagreement.missing {
            line(2, missing);
        }
    }
    text
}

fn search_text(found: &SearchAnswer) -> String {
    let mut text = format!("{}\n", in_commands(&found.says));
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
    text.push_str(&disagreements(&found.disagreements));
    let mut line = |indent: usize, line: &str| {
        let _ = writeln!(text, "{}{}", " ".repeat(indent), escape_invisible(line));
    };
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
        let _ = writeln!(text, "\n{}", in_commands(left_out));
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
        let read = command("read", &on.page, &format!(" --from {}", on.from));
        let _ = writeln!(text, "  Read on: {read}");
    }
    if let Some(name) = &passage.look_up {
        let _ = writeln!(text, "  Look up: {}", command("lookup", name, ""));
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
    text.push_str(&disagreements(&page.disagreements));
    text.push('\n');
    text.push_str(&sources(&page.sources));
    text.push_str(&snapshot(&page.snapshot));
    text
}
