//! The token estimate (0019 rule 8). It can be too low: the format page says by how much, and on
//! what text.

/// About how many tokens `text` costs an agent.
///
/// A word is one letter and the lowercase letters right after it, and costs its letters divided by
/// 3, rounded up. All spaces together cost their number divided by 3, rounded up. Every other byte
/// costs one.
pub fn count(text: &str) -> usize {
    let bytes = text.as_bytes();
    let (mut tokens, mut spaces, mut at) = (0, 0, 0);
    while let Some(&byte) = bytes.get(at) {
        at += 1;
        if byte == b' ' {
            spaces += 1;
        } else if byte.is_ascii_alphabetic() {
            let rest = bytes[at..].iter();
            let rest = rest.take_while(|b| b.is_ascii_lowercase()).count();
            at += rest;
            tokens += (1 + rest).div_ceil(3);
        } else {
            tokens += 1;
        }
    }
    tokens + usize::div_ceil(spaces, 3)
}

#[cfg(test)]
mod tests {
    use super::count;

    #[test]
    fn counts_as_the_format_page_does() {
        assert_eq!(count("Hello World\n"), 6);
        assert_eq!(count("mesh.inspect"), 6);
        assert_eq!(count("检查"), 6);
    }

    #[test]
    fn each_part_of_the_rule() {
        assert_eq!(count(""), 0);
        // A capital always starts a new word.
        assert_eq!(count("ABC"), 3);
        assert_eq!(count("abC"), 2);
        assert_eq!(count("abc"), 1);
        assert_eq!(count("abcd"), 2);
        // Spaces are added up over the whole text, not run by run.
        assert_eq!(count("a b c d"), 4 + 1);
        assert_eq!(count("a b c d e"), 5 + 2);
        // Tabs, line ends, digits and signs cost one each.
        assert_eq!(count("\t\r\n1_"), 5);
        assert_eq!(count("é"), 2);
    }
}
