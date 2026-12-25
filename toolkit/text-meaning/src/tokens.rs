//! Cuts a text into the tokens that the model knows, as its `tokenizer.json` says: BERT's way, in
//! small letters and without accents.

use std::collections::HashMap;

use unicode_general_category::{GeneralCategory, get_general_category};
use unicode_normalization::UnicodeNormalization;

/// How many tokens of a text the model reads, with the one before it and the one after it.
pub const LONGEST: usize = 256;
const START: u32 = 101;
const END: u32 = 102;
const UNKNOWN: u32 = 100;
/// A longer word is unknown as a whole.
const LONGEST_WORD: usize = 100;

/// The list of tokens.
pub struct Tokens {
    /// Pieces that begin a word, and with `##` in front those that go on in one.
    pieces: HashMap<String, u32>,
}

impl Tokens {
    pub fn read(file: &[u8]) -> Option<Self> {
        #[derive(serde::Deserialize)]
        struct File {
            model: Model,
        }
        #[derive(serde::Deserialize)]
        struct Model {
            vocab: HashMap<String, u32>,
        }
        let file: File = serde_json::from_slice(file).ok()?;
        Some(Self {
            pieces: file.model.vocab,
        })
    }

    /// The highest number that a token can have.
    pub fn highest(&self) -> u32 {
        let known = self.pieces.values().copied();
        known.chain([START, END, UNKNOWN]).max().unwrap_or(0)
    }

    /// The tokens of `text`, at most [`LONGEST`]. The rest of it is never looked at.
    pub fn of(&self, text: &str) -> Vec<u32> {
        let mut tokens = vec![START];
        let mut word = String::new();
        for letter in text.chars().filter(|letter| !is_left_out(*letter)) {
            if tokens.len() >= LONGEST {
                break;
            }
            if letter.is_whitespace() {
                self.end(&mut word, &mut tokens);
            } else if is_chinese(letter) {
                self.end(&mut word, &mut tokens);
                word.push(letter);
                self.end(&mut word, &mut tokens);
            } else {
                // One letter at a time gives the same as all of them: marks are left out anyway.
                for part in std::iter::once(letter).nfd() {
                    if get_general_category(part) == GeneralCategory::NonspacingMark {
                        continue;
                    }
                    for part in part.to_lowercase() {
                        if is_punctuation(part) {
                            self.end(&mut word, &mut tokens);
                            word.push(part);
                            self.end(&mut word, &mut tokens);
                        } else {
                            word.push(part);
                        }
                    }
                }
            }
        }
        self.end(&mut word, &mut tokens);
        tokens.truncate(LONGEST - 1);
        tokens.push(END);
        tokens
    }

    /// Adds the tokens of `word`, always the longest piece that fits, and empties it.
    fn end(&self, word: &mut String, tokens: &mut Vec<u32>) {
        if word.is_empty() {
            return;
        }
        let before = tokens.len();
        if word.chars().count() > LONGEST_WORD {
            tokens.push(UNKNOWN);
            word.clear();
            return;
        }
        let mut from = 0;
        while from < word.len() {
            let ends = word[from..]
                .char_indices()
                .rev()
                .map(|(at, c)| from + at + c.len_utf8());
            let piece = ends
                .map(|end| (end, &word[from..end]))
                .find_map(|(end, piece)| {
                    let id = if from == 0 {
                        self.pieces.get(piece)
                    } else {
                        self.pieces.get(&format!("##{piece}"))
                    };
                    id.map(|id| (end, *id))
                });
            let Some((end, id)) = piece else {
                tokens.truncate(before);
                tokens.push(UNKNOWN);
                break;
            };
            tokens.push(id);
            from = end;
        }
        word.clear();
    }
}

/// Signs that only steer, and the one that stands for a broken letter.
fn is_left_out(letter: char) -> bool {
    use GeneralCategory::{Control, Format, PrivateUse, Surrogate};
    !letter.is_whitespace()
        && (letter == '\u{fffd}'
            || matches!(
                get_general_category(letter),
                Control | Format | PrivateUse | Surrogate
            ))
}

fn is_punctuation(letter: char) -> bool {
    use GeneralCategory::{
        ClosePunctuation, ConnectorPunctuation, DashPunctuation, FinalPunctuation,
        InitialPunctuation, OpenPunctuation, OtherPunctuation,
    };
    letter.is_ascii_punctuation()
        || matches!(
            get_general_category(letter),
            ClosePunctuation
                | ConnectorPunctuation
                | DashPunctuation
                | FinalPunctuation
                | InitialPunctuation
                | OpenPunctuation
                | OtherPunctuation
        )
}

/// Chinese signs, which are words of their own.
fn is_chinese(letter: char) -> bool {
    matches!(letter,
        '\u{4e00}'..='\u{9fff}' | '\u{3400}'..='\u{4dbf}' | '\u{20000}'..='\u{2a6df}'
        | '\u{2a700}'..='\u{2b73f}' | '\u{2b740}'..='\u{2b81f}' | '\u{2b920}'..='\u{2ceaf}'
        | '\u{f900}'..='\u{faff}' | '\u{2f800}'..='\u{2fa1f}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(text: &str) -> Vec<u32> {
        let pieces = [
            "door", "do", "##or", "##s", "cafe", "!", "\u{95e8}", "\u{df}",
        ];
        let numbered = (200..).zip(pieces);
        let pieces = numbered
            .map(|(id, piece)| (piece.to_string(), id))
            .collect();
        let read = Tokens { pieces }.of(text);
        assert_eq!((read[0], read[read.len() - 1]), (START, END));
        read[1..read.len() - 1].to_vec()
    }

    #[test]
    fn a_word_is_cut_into_the_longest_pieces() {
        assert_eq!(tokens("Doors DO!"), [200, 203, 201, 205]);
        assert_eq!(tokens("doorx"), [UNKNOWN]);
        assert_eq!(tokens(&"o".repeat(101)), [UNKNOWN]);
    }

    #[test]
    fn accents_and_signs_that_only_steer_are_left_out() {
        assert_eq!(tokens("Caf\u{e9} do\u{200b}or\u{7}"), [204, 200]);
        assert_eq!(tokens("door\u{95e8}door"), [200, 206, 200]);
    }

    #[test]
    fn only_the_beginning_of_a_long_text_counts() {
        let long = "door ".repeat(300);
        assert_eq!(tokens(&long).len(), LONGEST - 2);
        assert_eq!(tokens(&long), tokens(&format!("{long} cafe")));
    }
}
