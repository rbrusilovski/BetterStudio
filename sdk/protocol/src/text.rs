//! Text from outside BetterStudio (a client's name, a name in a place) as it may be shown to a
//! person or a model: on one line, without anything that could pass for more than that text.

/// `text` for showing: letters and digits of any script, printable ASCII and spaces, trimmed and
/// cut to `max` characters. Everything else is dropped: terminal escapes, line breaks, marks that
/// reverse the text, and also combining marks and other scripts' punctuation. For names on a
/// screen, never for telling two apart.
pub fn shown(text: &str, max: usize) -> String {
    let kept: String = text
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_ascii_graphic() || *c == ' ')
        .collect();
    let cut: String = kept.trim().chars().take(max).collect();
    cut.trim_end().to_string()
}

/// `text` on one line of a terminal: each control character (line breaks and escapes included) and
/// each mark that reverses the text becomes a space. For BetterStudio's own sentences, which may
/// quote a place or a path.
pub fn one_line(text: &str) -> String {
    const REVERSES: [std::ops::RangeInclusive<char>; 4] = [
        '\u{61c}'..='\u{61c}',
        '\u{200e}'..='\u{200f}',
        '\u{202a}'..='\u{202e}',
        '\u{2066}'..='\u{2069}',
    ];
    text.chars()
        .map(|c| {
            if c.is_control() || REVERSES.iter().any(|marks| marks.contains(&c)) {
                ' '
            } else {
                c
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_keeps_names_and_drops_what_isnt_one() {
        for same in [
            "codex-mcp-client",
            "Claude Code",
            "agente-español",
            "エージェント",
        ] {
            assert_eq!(shown(same, 64), same);
        }
        assert_eq!(
            shown("  a\r\nb\t\u{1b}]0;x\u{7} \u{202e}c ", 64),
            "ab]0;x c"
        );
        assert_eq!(shown("\u{1b}\u{0}\n", 64), "");
        assert_eq!(shown(&"é".repeat(300), 64).chars().count(), 64);
        assert_eq!(shown("ab cd", 3), "ab");
        // Said in the comment: a combining mark isn't kept.
        assert_eq!(shown("e\u{301}", 64), "e");
    }

    #[test]
    fn one_line_keeps_the_words_and_no_control_character() {
        assert_eq!(one_line("a: \"é\" – b"), "a: \"é\" – b");
        assert_eq!(
            one_line("a\nwarning: b\u{1b}[2K\u{202e}c"),
            "a warning: b [2K c"
        );
    }
}
