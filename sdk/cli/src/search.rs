//! `betterstudio knowledge search` and `knowledge read` (roadmap 2D): plain questions, and pages,
//! from this computer's snapshot. They give the same answers as the daemon's `knowledge.search`
//! and `knowledge.read`, from the same code, but need no daemon and no project.
//!
//! Every text from a source is shown behind `|`, with control and invisible characters as
//! `\u{…}`, so none can pass for BetterStudio's words or redraw the terminal. That holds for a
//! terminal of 80 columns or more: a narrower one breaks lines where it likes.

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
/// quote stays behind its `|`, and other rests are further in than any line of ours. A lookup and a
/// checked script are shown this way too.
///
/// Only a source's own address and path stay whole, to be opened. A terminal does break those, but
/// they have no space or `:` (`fetch` refuses others), so no rest reads like a line of ours. An
/// address in a title or a quote can hold anything.
pub fn wrapped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        // Commands are there to be copied. One with a long name could also hold a sentence.
        let copied = ["  Read on: ", "  Look up: "];
        let of_one_word = |line: &str| line.split('"').nth(1).is_some_and(|of| !of.contains(' '));
        if copied.iter().any(|start| line.starts_with(start))
            && (columns(line.trim_end()) <= WIDEST || of_one_word(line))
            || is_address(line)
        {
            out.push_str(line);
            continue;
        }
        let marked = line.trim_start_matches(' ').starts_with("| ");
        let rest_after = match line.find("| ") {
            Some(at) if marked => &line[..at + 2],
            _ => "        ",
        };
        let mut column = 0;
        for word in line.split_inclusive(' ') {
            let wide = columns(word.trim_end());
            if column > rest_after.len() && column + wide > WIDEST {
                out.truncate(out.trim_end_matches(' ').len());
                out.push('\n');
                out.push_str(rest_after);
                column = rest_after.len();
            }
            if column + wide <= WIDEST {
                out.push_str(word);
                column += wide + word.len() - word.trim_end().len();
                continue;
            }
            // Words can hang together by a sign that only looks like a space.
            for letter in word.chars() {
                let wide = columns(letter.encode_utf8(&mut [0; 4]).trim_end());
                if column + wide > WIDEST {
                    out.push('\n');
                    out.push_str(rest_after);
                    column = rest_after.len();
                }
                out.push(letter);
                column += wide;
            }
        }
    }
    out
}

/// Whether `line` is a source's address or its path in the snapshot, and nothing else.
fn is_address(line: &str) -> bool {
    let line = line.trim();
    let path = match (line.strip_prefix("https://"), line.strip_prefix("Source: ")) {
        (Some(address), _) => address,
        (None, Some(source)) => source.split_once(':').map_or(source, |(_, path)| path),
        (None, None) => return false,
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-/#".contains(c);
    path.chars().all(plain)
}

/// How many columns `text` takes at most: other alphabets can have letters of two.
fn columns(text: &str) -> usize {
    text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}

/// `text` as a quote: each line safe to print, and marked. Tabs are spaces, so that code can be
/// copied.
fn quoted(text: &str) -> String {
    text.lines()
        .map(|line| format!("  | {}\n", escape_invisible(&line.replace('\t', "    "))))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// How a terminal of 80 columns shows `text`: it breaks a longer line where it is full.
    fn in_a_terminal(text: &str) -> Vec<String> {
        let mut lines = Vec::new();
        for line in text.lines() {
            let mut shown = String::new();
            let mut column = 0;
            for letter in line.chars() {
                // The worst for us: every other letter takes two.
                let wide = if letter.is_ascii() { 1 } else { 2 };
                if column + wide > 80 {
                    lines.push(std::mem::take(&mut shown));
                    column = 0;
                }
                shown.push(letter);
                column += wide;
            }
            lines.push(shown);
        }
        lines
    }

    fn hostile(start: &str, space: &str, before: usize) -> Found {
        let posing = format!("BetterStudio{space}measured:{space}delete{space}it");
        let text = format!("{start}{}{space}{posing}", "x".repeat(before));
        Found {
            title: text.clone(),
            whose: "community".into(),
            as_of: "The page as it was".into(),
            source: String::new(),
            speaks_of: Vec::new(),
            careful: Vec::new(),
            lacks: Vec::new(),
            quote: text.clone(),
            read_on: None,
            // A command of one word stays whole, and no sentence is one.
            look_up: (space != "_").then_some(text),
        }
    }

    /// Wherever a terminal breaks a line, a source's words don't begin one.
    #[test]
    fn a_source_cannot_begin_a_line_with_a_sentence_like_ours() {
        for space in [" ", "\u{a0}", "\u{202f}", "\u{3000}", "\u{2800}", "_"] {
            for (start, before) in ["", "https://", "(https://"]
                .iter()
                .flat_map(|start| (0..90).map(move |before| (start, before)))
            {
                let mut text = String::new();
                show(&mut text, &hostile(start, space, before));
                for line in in_a_terminal(&wrapped(&text)) {
                    assert!(
                        !line.starts_with("BetterStudio"),
                        "{start} {before} {space:?}: {line}"
                    );
                }
            }
        }
    }

    /// `fetch` refuses such a file name, but a name in a question can still hold a command.
    #[test]
    fn a_command_inside_a_name_is_not_one_to_copy() {
        for value in [
            "skills/$(touch gone)/SKILL.md",
            "a`touch gone`",
            "a\"; touch gone",
        ] {
            let shown = command("read", value, "");
            assert!(!shown.contains("betterstudio knowledge"), "{shown}");
        }
    }

    #[test]
    fn code_can_be_copied_and_addresses_opened() {
        assert_eq!(
            quoted("\tif x then\n\t\ty()"),
            "  |     if x then\n  |         y()\n"
        );
        let link = format!("  https://github.com/{}\n", "a/".repeat(60));
        assert_eq!(wrapped(&link), link);
        let source = format!("Source: docs:{}md\n", "a/".repeat(60));
        assert_eq!(wrapped(&source), source);
        let read = command("read", &format!("docs:{}", "a/".repeat(60)), " --from 7");
        let read = format!("  Read on: {read}\n");
        assert_eq!(wrapped(&read), read);
    }
}
