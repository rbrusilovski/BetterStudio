//! Which characters a package may hold (the format page, "Characters").

use std::collections::BTreeSet;

use pulldown_cmark::{Event, Parser, Tag};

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

/// The lines, from 1, that start with a heading in a Markdown page, as CommonMark has them. In a code
/// block or a comment, `## Steps` is none.
pub(crate) fn heading_lines(page: &str) -> BTreeSet<usize> {
    // CommonMark lets a tab follow the mark that closes a code block, and this reader only spaces.
    // Every line keeps its length, so the places stay right.
    let mut spaced = String::with_capacity(page.len());
    for line in page.split_inclusive('\n') {
        let text = line.trim_end_matches([' ', '\t', '\n']);
        spaced.push_str(text);
        spaced.push_str(&line[text.len()..].replace('\t', " "));
    }
    let events = Parser::new(&spaced).into_offset_iter();
    let headings = events.filter(|(event, _)| matches!(event, Event::Start(Tag::Heading { .. })));
    let starts: BTreeSet<_> = headings.map(|(_, at)| at.start).collect();
    let mut start = 0;
    let lines = page.split_inclusive('\n').map(|line| {
        start += line.len();
        start - line.len()
    });
    let lines = (1..).zip(lines);
    lines
        .filter_map(|(number, start)| starts.contains(&start).then_some(number))
        .collect()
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
    fn a_heading_is_one_outside_code_and_comments() {
        // Each `## x` that is a heading, and each `## no` that only looks like one.
        for page in [
            "## x",
            "a\n## x\nb\n\n## x",
            "```\n## no\n```\n## x",
            "~~~ a`b\n## no\n```\n## no\n~~~\n## x",
            // Closed only by as many marks of the same kind, with nothing after them.
            "````\n```\n~~~~\n```` x\n## no\n`````  \n## x",
            "  ```\n## no\n   ```\n## x",
            // A tab after the closing mark can't be seen, and changes nothing.
            "```\n## no\n```\t\n## x",
            "~~~\n## no\n~~~ \t \n## x\n\t\n## x",
            // Never closed: the rest is code.
            "## x\n```\n## no\n\n## no",
            // Code within a line.
            "```x``` a\n## x",
            "``\n## x",
            "<!-- a\n## no\n\n## no\nc --> d\n## x",
            "<!-- ## no -->\n## x",
            "a `<!--`\n## x",
            "<!--\n```\n-->\n## x",
            "```\n<!--\n```\n## x",
            // A block that starts on a list's line, or belongs to an entry some other way.
            "1. ```sh\n   ls\n   ```\n\n## x",
            "- ~~~\n  ls\n  ~~~\n## x",
            "-\t```\n\tls\n\t```\n## x",
            "1. a\n\n    ```\n    ls\n   ```\n\n## x",
            "- a\n  - b\n\n    ```\n    ls\n    ```\n## x",
            // Never closed, but the entry ends.
            "- ```\n  ls\n\n## x",
            "1. a\n   ```\n   ls\n## x",
            "> ```\n> ls\n## x",
            // After a list, an ordinary block is one again.
            "- a\n\n```\n## no\n```\n## x",
            "- a\n\nb\n  ```\n## no\n  ```\n## x",
        ] {
            let wanted = (1..).zip(page.lines()).filter(|(_, line)| *line == "## x");
            let wanted: BTreeSet<_> = wanted.map(|(at, _)| at).collect();
            assert_eq!(heading_lines(page), wanted, "{page:?}");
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
