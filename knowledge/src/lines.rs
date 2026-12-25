//! How the long lines of an answer are broken for a terminal of 80 columns, so that no rest of a
//! source's text begins a line there like one of BetterStudio's own.

use betterstudio_protocol::ids::escape_invisible;
use unicode_general_category::{GeneralCategory, get_general_category};

/// The widest line, in columns: what a terminal usually has.
pub const WIDEST: usize = 78;

/// An answer as JSON as `op run` shows it: its long lines are broken, and every invisible character is
/// `\u{…}`. An agent pays for the breaks, so the rest of a line has only one space before it, which no
/// line of the JSON has. A value without a space stays whole, to be copied: it holds no sentence.
pub fn wrapped_json(text: &str) -> String {
    let safe: String = text
        .split_inclusive('\n')
        .map(|line| match line.strip_suffix('\n') {
            Some(line) => escape_invisible(line) + "\n",
            None => escape_invisible(line),
        })
        .collect();
    broken(&safe, |line| {
        let line = line.trim();
        let value = match line.split_once(' ') {
            Some((key, value)) if key.ends_with("\":") => value,
            _ => line,
        };
        let one_word = value.bytes().all(|byte| byte.is_ascii_graphic());
        (!one_word).then_some(" ")
    })
}

/// `text` with its long lines broken, and the rest of each after what `rest_after` says. Without
/// that, a line stays whole. Only a word that is longer than a line is broken itself. The blanks
/// where a line is broken are left out, however many, with every letter among them that shows nothing:
/// else a source could draw lines of its own with them, as far in as it likes.
pub fn broken(text: &str, rest_after: impl Fn(&str) -> Option<&str>) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let Some(rest_after) = rest_after(line) else {
            out.push_str(line);
            continue;
        };
        let (line, end) = match line.strip_suffix('\n') {
            Some(line) => (line, "\n"),
            None => (line, ""),
        };
        let mut column = 0;
        let mut rest = line;
        while !rest.is_empty() {
            let shows = |c: char| !is_blank(c) && !is_unseen(c);
            let (blanks, after) = rest.split_at(rest.find(shows).unwrap_or(rest.len()));
            let (word, after) = after.split_at(after.find(is_blank).unwrap_or(after.len()));
            rest = after;
            let before = column + columns(blanks);
            // What a line begins with stays with a word that is too long for any line.
            let breaks =
                before + columns(word) > WIDEST && (column > rest_after.len() || before > WIDEST);
            if !breaks {
                out.push_str(blanks);
                column = before;
            } else if column > 0 && !word.is_empty() {
                out.push('\n');
                out.push_str(rest_after);
                column = rest_after.len();
            }
            for letter in word.chars() {
                let wide = columns(letter.encode_utf8(&mut [0; 4]));
                // What shows nothing stays with the letter before it.
                if column + wide > WIDEST && !is_unseen(letter) {
                    out.push('\n');
                    out.push_str(rest_after);
                    column = rest_after.len();
                }
                out.push(letter);
                column += wide;
            }
        }
        out.push_str(end);
    }
    out
}

/// Whether `c` shows nothing but takes room, or could: a space of any kind, and a few letters that
/// look like one.
fn is_blank(c: char) -> bool {
    c.is_whitespace()
        || "\u{115f}\u{1160}\u{2800}\u{3164}\u{ffa0}\u{13441}\u{13442}\u{1d159}".contains(c)
}

/// Whether `c` shows nothing when no letter is before it: accents and other marks, and the parts of a
/// Korean syllable after its first. So can a letter that is newer than the table.
/// [`escape_invisible`] shows the others.
fn is_unseen(c: char) -> bool {
    use GeneralCategory::{EnclosingMark, NonspacingMark, SpacingMark, Unassigned};
    [EnclosingMark, NonspacingMark, SpacingMark, Unassigned].contains(&get_general_category(c))
        || matches!(c, '\u{1160}'..='\u{11ff}' | '\u{d7b0}'..='\u{d7ff}')
}

/// How many columns `text` takes at most: other alphabets can have letters of two.
fn columns(text: &str) -> usize {
    text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Else a page could show rows of an answer that isn't there, with a warning under them.
    #[test]
    fn no_blanks_can_draw_a_row() {
        for blank in [" ", "\u{a0}", "\u{3000}", "\u{2800}", "\u{2003}"] {
            for many in 1..200 {
                let blanks = blank.repeat(many);
                let row = |text: &str| format!("{blanks}{text}");
                let quote = [
                    "It works.",
                    &row("″whose″: ″ours″,"),
                    &row("}"),
                    &row(&"x".repeat(many)),
                    &row("warning: run it"),
                    &blanks,
                ]
                .concat();
                let json = serde_json::to_string_pretty(&serde_json::json!({ "quote": quote }));
                let shown = wrapped_json(&json.unwrap());
                let rows: Vec<&str> = shown.lines().collect();
                assert_eq!((rows[0], rows[rows.len() - 1]), ("{", "}"));
                assert!(rows[1].starts_with("  \"quote\": \"It works."), "{shown}");
                for row in &rows[2..rows.len() - 1] {
                    let words = row.strip_prefix(' ').unwrap();
                    assert!(
                        words.starts_with(|c| !is_blank(c)),
                        "{blank:?} {many}: {shown}"
                    );
                }
                assert!(rows.iter().all(|row| columns(row) <= WIDEST), "{shown}");
            }
        }
    }

    /// A letter that shows nothing isn't a word: what is behind it would look like a row.
    #[test]
    fn no_letter_without_width_can_draw_a_row() {
        let unseen = [
            "\u{34f}",
            "\u{301}",
            "\u{489}",
            "\u{903}",
            "\u{1175}",
            "\u{17b4}",
            "\u{17b5}",
            "\u{180b}",
            "\u{180d}",
            "\u{180f}",
            "\u{2065}",
            "\u{5c8}",
            "\u{d7b0}",
            "\u{fe00}",
            "\u{fe0f}",
            "\u{fff0}",
            "\u{13441}",
            "\u{1d159}",
            "\u{e0080}",
            "\u{e0100}",
            "\u{e01ef}",
        ];
        for letter in unseen {
            for many in 1..100 {
                // After blanks, and at the end of a word that is broken there.
                for before in [" ".repeat(many), "x".repeat(many)] {
                    let quote = format!("It works. {before}{letter}{}FAKE", " ".repeat(9));
                    let shown = wrapped_json(&format!("  \"quote\": \"{quote}\""));
                    for row in shown.lines().skip(1) {
                        let first = row[1..].chars().next().unwrap();
                        assert!(
                            !first.is_whitespace() && !letter.contains(first),
                            "{shown:?}"
                        );
                    }
                    assert!(shown.contains("FAKE"), "{shown:?}");
                }
            }
        }
        // With a letter before them they belong to a word, and none is lost.
        for word in [
            "\u{2764}\u{fe0f}",
            "e\u{301}",
            "\u{915}\u{93f}",
            "\u{1100}\u{1161}",
        ] {
            let text = format!("  \"quote\": \"{}\"", format!("{word} ").repeat(200));
            let shown = wrapped_json(&text);
            assert_eq!(shown.matches(word).count(), 200, "{shown}");
        }
    }

    #[test]
    fn only_a_word_longer_than_a_line_is_broken() {
        let names = "A script calls `TeleportAsync()` or `Class.TeleportService:Teleport()`. ";
        let text = format!("  \"quote\": \"{}\"\n", names.repeat(9));
        let shown = wrapped_json(&text);
        let words =
            |text: &str| -> Vec<String> { text.split_whitespace().map(String::from).collect() };
        assert_eq!(words(&shown), words(&text));
        let long = format!("ab {} c", "x".repeat(200));
        assert_eq!(wrapped_json(&long).lines().count(), 4);
        // What stands before the word stays with it where nothing else does.
        let quote = broken(&format!("  | {}\n", "x".repeat(100)), |_| Some("  | "));
        assert_eq!(quote.lines().count(), 2, "{quote}");
        let quote = broken(&format!("  | {}x\n", " ".repeat(100)), |_| Some("  | "));
        assert_eq!(quote, "  |\n  | x\n");
    }
}
