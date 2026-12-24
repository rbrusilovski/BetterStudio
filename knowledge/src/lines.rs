//! How the long lines of an answer are broken for a terminal of 80 columns, so that no rest of a
//! source's text begins a line there like one of BetterStudio's own.

use betterstudio_protocol::ids::escape_invisible;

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
    broken(&safe, 40, |line| {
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
/// that, a line stays whole. A word goes to the next line when no more than `empty` columns stay
/// empty for it, and is broken itself otherwise.
pub fn broken(text: &str, empty: usize, rest_after: impl Fn(&str) -> Option<&str>) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let Some(rest_after) = rest_after(line) else {
            out.push_str(line);
            continue;
        };
        let mut column = 0;
        for word in line.split_inclusive(' ') {
            let spaces = word.len() - word.trim_end_matches([' ', '\n']).len();
            let wide = columns(word) - spaces;
            let fits = column + wide <= WIDEST;
            if !fits && column > rest_after.len() && WIDEST.saturating_sub(column) <= empty {
                out.truncate(out.trim_end_matches(' ').len());
                out.push('\n');
                out.push_str(rest_after);
                column = rest_after.len();
            }
            if column + wide <= WIDEST {
                out.push_str(word);
                column += wide + spaces;
                continue;
            }
            // Words can hang together by a sign that only looks like a space.
            for letter in word.chars() {
                let wide = match letter {
                    ' ' | '\n' => 0,
                    _ => columns(letter.encode_utf8(&mut [0; 4])),
                };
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

/// How many columns `text` takes at most: other alphabets can have letters of two.
fn columns(text: &str) -> usize {
    text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}
