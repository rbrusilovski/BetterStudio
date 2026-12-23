//! Which characters a package may hold (the format page, "Characters").

use crate::finding::Findings;
use crate::unicode::REFUSED;

/// Whether nothing in a package may hold `c`, not counting line feeds and tabs where they lay a
/// text out.
pub(crate) fn is_refused(c: char) -> bool {
    let c = u32::from(c);
    let after = REFUSED.partition_point(|&(first, _)| first <= c);
    after > 0 && c <= REFUSED[after - 1].1
}

/// What a message says about a character that isn't allowed.
pub(crate) fn describe(c: char) -> String {
    let hint = match c {
        '\t' => " (a tab)",
        '\n' => " (a line feed)",
        '\r' => " (a carriage return)",
        '\u{1b}' => " (a terminal escape)",
        '\u{a0}' => " (a space that never breaks, often copied from a web page)",
        '\u{200d}' => " (the invisible joiner in some emoji)",
        '\u{fe0e}' | '\u{fe0f}' => " (the invisible second half of some emoji)",
        '\u{feff}' => " (a byte order mark)",
        '\u{2800}' => " (it looks blank)",
        _ => "",
    };
    format!("U+{:04X}{hint}", u32::from(c))
}

/// Checks a text that may be laid out with line feeds and tabs. Names the first character that
/// isn't allowed, with its line, and says how many more there are.
pub(crate) fn check_laid_out(path: &str, text: &str, found: &mut Findings) {
    let mut bad = text
        .char_indices()
        .filter(|&(_, c)| c != '\n' && c != '\t' && is_refused(c));
    let Some((at, c)) = bad.next() else {
        return;
    };
    let more = match bad.count() {
        0 => String::new(),
        more => format!(", and {more} more like it"),
    };
    let what = describe(c);
    let line = line_at(text, at);
    found.line(
        path,
        line,
        format!("has the character {what}, which isn't allowed{more}"),
    );
}

/// The lines of a Markdown page that a reader sees as its text, with their numbers from 1: none of a
/// fenced code block or of a comment that starts a line. In those, `## Steps` is no heading.
pub(crate) fn lines_shown(page: &str) -> impl Iterator<Item = (usize, &str)> {
    enum In {
        Text,
        Code(char, usize),
        Comment,
    }
    let mut now = In::Text;
    page.lines().enumerate().filter_map(move |(at, line)| {
        // Four spaces or more make it a line of something else.
        let start = line.trim_start_matches(' ');
        let start = if line.len() - start.len() < 4 {
            start
        } else {
            ""
        };
        let mark = start.chars().next().unwrap_or(' ');
        let marks = start.chars().take_while(|&c| c == mark).count();
        match now {
            In::Text => {
                let after = &start[marks * mark.len_utf8()..];
                if marks >= 3 && (mark == '~' || mark == '`' && !after.contains('`')) {
                    now = In::Code(mark, marks);
                } else if start.starts_with("<!--") {
                    if !start.contains("-->") {
                        now = In::Comment;
                    }
                } else {
                    return Some((1 + at, line));
                }
            }
            In::Code(opened, least) => {
                let only_marks = start.trim_end().chars().all(|c| c == mark);
                if mark == opened && marks >= least && only_marks {
                    now = In::Text;
                }
            }
            In::Comment => {
                if line.contains("-->") {
                    now = In::Text;
                }
            }
        }
        None
    })
}

/// The line, from 1, that byte `at` of `text` is on.
pub(crate) fn line_at(text: &str, at: usize) -> usize {
    let before = &text.as_bytes()[..at.min(text.len())];
    1 + before.iter().filter(|&&b| b == b'\n').count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_blocks_and_comments_arent_shown() {
        let shown = |page| {
            let lines: Vec<_> = lines_shown(page).map(|(at, _)| at).collect();
            lines
        };
        for (page, lines) in [
            ("a\nb", &[1, 2][..]),
            ("a\n```\nx\n```\nb", &[1, 5]),
            ("```lua\nx\n```\nb", &[4]),
            ("~~~ a`b\n```\n~~~\nb", &[4]),
            // Closed only by as many marks of the same kind, with nothing after them.
            ("````\n```\n~~~~\n```` x\n`````  \nb", &[6]),
            ("  ```\nx\n   ```\nb", &[4]),
            ("a\n    ```\nb", &[1, 2, 3]),
            // Never closed: the rest is code.
            ("a\n```\nb\nc", &[1]),
            // Code within a line.
            ("```x``` a\nb", &[1, 2]),
            ("``\nb", &[1, 2]),
            ("<!-- a\nb\nc --> d\ne", &[4]),
            ("<!-- a -->\nb", &[2]),
            ("a `<!--`\nb", &[1, 2]),
            ("<!--\n```\n-->\nb", &[4]),
            ("```\n<!--\n```\nb", &[4]),
            ("", &[]),
        ] {
            assert_eq!(shown(page), lines, "{page:?}");
        }
    }

    #[test]
    fn the_table_is_in_order_and_doesnt_overlap() {
        assert!(REFUSED.iter().all(|(first, last)| first <= last));
        assert!(REFUSED.windows(2).all(|w| w[0].1 < w[1].0));
    }

    #[test]
    fn one_character_of_every_kind_the_page_names() {
        for (kind, c) in [
            ("control", '\u{0}'),
            ("control", '\u{1b}'),
            ("control", '\u{7f}'),
            ("control", '\u{85}'),
            ("format", '\u{ad}'),
            ("format", '\u{202e}'),
            ("format", '\u{feff}'),
            ("format", '\u{e0041}'),
            ("private use", '\u{e000}'),
            ("private use", '\u{10fffd}'),
            ("unassigned", '\u{378}'),
            ("unassigned", '\u{ffff}'),
            // Assigned only in Unicode 16.
            ("unassigned", '\u{1c89}'),
            ("line separator", '\u{2028}'),
            ("paragraph separator", '\u{2029}'),
            ("default ignorable", '\u{34f}'),
            ("default ignorable", '\u{115f}'),
            ("default ignorable", '\u{3164}'),
            ("variation selector", '\u{fe0f}'),
            ("variation selector", '\u{e0100}'),
            ("looks blank", '\u{2800}'),
            ("space", '\u{a0}'),
            ("space", '\u{3000}'),
        ] {
            assert!(is_refused(c), "{kind} U+{:04X}", u32::from(c));
        }
    }

    #[test]
    fn ordinary_text_is_allowed() {
        for c in " azAZ09~!é–“”…→✓检אبไ😀\u{301}\u{2801}".chars() {
            assert!(!is_refused(c), "U+{:04X}", u32::from(c));
        }
        // New in Unicode 15.1.
        assert!(!is_refused('\u{2ffc}'));
    }
}
