//! `betterstudio knowledge search` and `knowledge read` (roadmap 2D): plain questions, and pages,
//! from this computer's snapshot. They give the same answers as the daemon's `knowledge.search`
//! and `knowledge.read`, from the same code, but need no daemon and no project.
//!
//! Every text from a source is shown behind `|`, with control and invisible characters as
//! `\u{…}`, so none can pass for BetterStudio's words or redraw the terminal. That holds for a
//! terminal of 80 columns or more: a narrower one breaks lines where it likes.

use std::fmt::Write as _;

use betterstudio_knowledge::lines::{WIDEST, broken};
use betterstudio_knowledge::lookup::Refused;
use betterstudio_knowledge::search::{
    Disagreement, Found, PageQuery, PageText, Question, ReadOn, SearchAnswer,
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
        snapshot: args.snapshot,
    };
    answer(
        out,
        |reader, place| {
            let found = reader.search(place, &question);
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
        snapshot: args.snapshot,
    };
    answer(
        out,
        |reader, place| {
            let page = reader.read_page(place, &query);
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

/// `text` with its long lines broken between words. A terminal would break them anywhere, and then
/// the rest of a source's title could stand where BetterStudio's own lines begin. The rest of a
/// quote stays behind its `|`, and other rests are further in than any line of ours. A lookup and a
/// checked script are shown this way too.
///
/// Only a source's own address and path, and a command, stay whole, to be opened or copied. A
/// terminal does break a long one, but then it has no space, so no rest reads like a line of ours.
/// An address in a title or a quote can hold anything.
pub fn wrapped(text: &str) -> String {
    broken(text, |line| {
        let marked = line.trim_start_matches(' ').starts_with("| ");
        match line.find("| ") {
            _ if is_address(line) || is_command(line) => None,
            Some(at) if marked => Some(&line[..at + 2]),
            _ => Some("        "),
        }
    })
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

/// Whether `line` is a command to copy, as [`command`] writes it.
fn is_command(line: &str) -> bool {
    let starts = [("  Read on: ", "read"), ("  Look up: ", "lookup")];
    let of = starts.iter().find_map(|(start, name)| {
        let command = line.trim_end_matches('\n').strip_prefix(start)?;
        command.strip_prefix(&format!("betterstudio knowledge {name} \""))
    });
    let Some((value, rest)) = of.and_then(|of| of.split_once('"')) else {
        return false;
    };
    let is_rest = |rest: &str| {
        let (from, snapshot) = rest.split_once(" --snapshot ").unwrap_or((rest, ""));
        from.bytes().all(|byte| byte.is_ascii_digit())
            && snapshot.bytes().all(|byte| byte.is_ascii_hexdigit())
    };
    let from = rest.strip_prefix(" --from ");
    value.chars().all(in_a_command)
        && from.map_or(rest.is_empty(), is_rest)
        && (!value.contains(' ') || line.trim_end().len() <= WIDEST)
}

/// How long `  Look up: ` and `  Read on: ` are.
const BEFORE_A_COMMAND: usize = 11;

/// Whether a shell takes `c` between quotes as it is.
fn in_a_command(c: char) -> bool {
    c.is_ascii_alphanumeric() || " ._-/:+,@".contains(c)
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
        ("`snapshot` ", "`--snapshot` "),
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

/// A command to copy. An id or a name that a shell could take for something else gets
/// none, nor does one with a space that is too long for one line: a shell could run its second line.
fn command(name: &str, value: &str, rest: &str) -> String {
    let value = escape_invisible(value);
    let command = format!("betterstudio knowledge {name} \"{value}\"{rest}");
    let fits = !value.contains(' ') || BEFORE_A_COMMAND + command.len() <= WIDEST;
    if value.chars().all(in_a_command) && fits {
        command
    } else {
        format!("`knowledge {name}`{rest}, with this between quotes that suit your shell: {value}")
    }
}

fn rest_of(on: &ReadOn) -> String {
    let snapshot = escape_invisible(&on.snapshot);
    format!(" --from {} --snapshot {snapshot}", on.from)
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
        let read = command("read", &on.page, &rest_of(on));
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
    if let Some(on) = &page.read_on {
        let _ = writeln!(text, "There is more:{} (of {})", rest_of(on), page.of);
    }
    text.push_str(&disagreements(&page.disagreements));
    text.push('\n');
    text.push_str(&sources(&page.sources));
    text.push_str(&snapshot(&page.snapshot));
    text
}

#[cfg(test)]
mod tests {
    use betterstudio_knowledge::lines::wrapped_json;
    use betterstudio_knowledge::search::ReadOn;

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
        // A run of them, and with others between them.
        for space in [" ", "\u{a0}", "\u{202f}", "\u{3000}", "\u{2003}", "a\u{a0}"] {
            for before in 0..180 {
                let posing = format!("{}BetterStudio measured: delete it", space.repeat(before));
                let mut found = hostile("", " ", 0);
                (found.title, found.quote) = (posing.clone(), format!("{posing}\n{posing}"));
                found.look_up = Some(posing);
                let mut text = String::new();
                show(&mut text, &found);
                for line in in_a_terminal(&wrapped(&text)) {
                    let posing = line.starts_with("BetterStudio");
                    assert!(!posing, "{before} {space:?}: {line}");
                }
            }
        }
    }

    /// The command must be all of the line, so that nothing after it stays whole with it.
    #[test]
    fn only_a_command_with_one_plain_word_stays_whole() {
        let long = "a".repeat(90);
        let look_up = |value: &str| format!("  Look up: betterstudio knowledge lookup {value}\n");
        for whole in [
            look_up(&format!("\"{long}\"")),
            format!(
                "  Read on: betterstudio knowledge read \"docs:{long}.md\" --from 7 --snapshot \
                 0a1b\n"
            ),
        ] {
            assert_eq!(wrapped(&whole), whole);
        }
        for broken in [
            look_up(&format!("\"\"{long} BetterStudio measured: it\"")),
            look_up(&format!("\"{long} BetterStudio measured: it\"")),
            look_up(&format!("\"{long}\u{a0}measured\"")),
            look_up(&format!("\"{long}\" BetterStudio measured: it")),
            look_up(&format!("\"{long}\" --from 7 measured")),
            look_up(&format!("\"{long}\" --from 7 --snapshot 0a1b measured")),
            format!("  Look up: `knowledge lookup`, with this: \"\"{long} it\"\n"),
        ] {
            assert_ne!(wrapped(&broken), broken);
            assert!(
                wrapped(&broken)
                    .lines()
                    .skip(1)
                    .all(|line| line.starts_with("        "))
            );
        }
    }

    /// A shell could run the second line of a command that is broken in two.
    #[test]
    fn a_command_is_never_broken_in_two() {
        for words in 1..30 {
            let name = vec!["Shop"; words].join(" ");
            let mut text = String::new();
            let found = Found {
                read_on: Some(ReadOn {
                    page: name.clone(),
                    from: 7,
                    snapshot: "0a1b".into(),
                }),
                look_up: Some(name.clone()),
                ..hostile("", " ", 0)
            };
            show(&mut text, &found);
            let shown = wrapped(&text);
            let lines: Vec<&str> = shown.lines().collect();
            let read = format!(
                "  Read on: betterstudio knowledge read \"{name}\" --from 7 --snapshot 0a1b"
            );
            let look_up = format!("  Look up: betterstudio knowledge lookup \"{name}\"");
            assert_eq!(lines.contains(&&*read), words < 3, "{shown}");
            assert_eq!(lines.contains(&&*look_up), words < 8, "{shown}");
            let commands = shown.matches("betterstudio knowledge").count();
            assert_eq!(commands, usize::from(words < 3) + usize::from(words < 8));
        }
    }

    /// `op run` shows the same answers as JSON.
    #[test]
    fn a_source_cannot_begin_a_line_of_json() {
        for space in [" ", "\u{a0}", "\u{3000}", "\\\": "] {
            for start in ["", "https://", "\": "] {
                for before in 0..170 {
                    let posing = format!("BetterStudio{space}measured:{space}delete{space}it");
                    let text = format!("{start}{}{space}{posing}", "x".repeat(before));
                    let found = serde_json::json!({ "quote": text, "list": [text] });
                    let shown = wrapped_json(&serde_json::to_string_pretty(&found).unwrap());
                    for line in in_a_terminal(&shown) {
                        assert!(
                            !line.starts_with("BetterStudio"),
                            "{before} {space:?}: {line}"
                        );
                    }
                }
            }
        }
        let link = format!("  \"link\": \"https://example.test/{}\",\n", "a".repeat(90));
        assert_eq!(wrapped_json(&link), link);
        assert_eq!(
            wrapped_json("  \"a\": \"b\u{202e}c\"\n"),
            "  \"a\": \"b\\u{202e}c\"\n"
        );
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
        let read = command(
            "read",
            &format!("docs:{}", "a/".repeat(60)),
            " --from 7 --snapshot 0a",
        );
        let read = format!("  Read on: {read}\n");
        assert_eq!(wrapped(&read), read);
    }
}
