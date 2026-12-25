//! What a text means, as 384 numbers: the more two texts mean the same, the more alike their
//! numbers are (roadmap 2H). It runs one small model, all-MiniLM-L6-v2 in its 8-bit form, in Rust
//! alone, and never uses the internet or a graphics card.
//!
//! **It gives the same bits on every computer**, so that the same question finds the same passages
//! everywhere. The usual libraries don't: they add up in another order on another processor. So no
//! step may use the system's own `exp`, a fused multiplication or an order that depends on the
//! processor. A test compares every way this processor has.
//!
//! This crate only reads the bytes it is given. Who calls it checks that they are the model's.

#![warn(missing_docs)]
#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::undocumented_unsafe_blocks)]

mod file;
mod model;
mod steps;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
mod tokens;

use std::sync::atomic::{AtomicUsize, Ordering};

use model::{Model, Room};
use steps::LANES;
use tokens::Tokens;

/// How many numbers a text has.
pub const WIDTH: usize = 384;

/// The numbers of one text. Together they have the length 1.
pub type Vector = [f32; WIDTH];

/// How many texts the model reads at once. It rounds the numbers of all of them in one way, so this
/// is part of the result.
const AT_ONCE: usize = 8;

/// The model, ready to read texts.
pub struct TextMeaning {
    tokens: Tokens,
    model: Model,
}

impl std::fmt::Debug for TextMeaning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The numbers of the model would be millions of lines.
        f.write_str("TextMeaning")
    }
}

impl TextMeaning {
    /// Reads the model from the bytes of its `model_quantized.onnx` and `tokenizer.json`.
    ///
    /// # Errors
    ///
    /// Says what is missing when they are another model's.
    pub fn read(model: &[u8], tokenizer: &[u8]) -> Result<Self, String> {
        let tokens = Tokens::read(tokenizer).ok_or("the model's list of tokens can't be read")?;
        let model = Model::read(model)?;
        if tokens.highest() as usize >= model.tokens() {
            return Err("the model's list of tokens is for another model".into());
        }
        Ok(Self { tokens, model })
    }

    /// The numbers of one text, read by itself. Only its first 256 tokens count.
    pub fn of(&self, text: &str) -> Vector {
        let tokens = self.tokens.of(text);
        self.model.vectors(&[&tokens], &mut Room::default())[0]
    }

    /// The numbers of each of `texts`, by `threads` threads. Texts of about the same length are read
    /// together, which changes the last digits: the same text can have others in another list.
    /// `done` is told how many texts are done, as it goes.
    pub fn of_all(
        &self,
        texts: &[String],
        threads: usize,
        done: &(dyn Fn(usize) + Sync),
    ) -> Vec<Vector> {
        let tokens: Vec<Vec<u32>> = texts.iter().map(|text| self.tokens.of(text)).collect();
        let mut by_length: Vec<usize> = (0..texts.len()).collect();
        by_length.sort_by_key(|at| tokens[*at].len());
        // The longest first, so that no thread is left with them at the end.
        let batches: Vec<&[usize]> = by_length.chunks(AT_ONCE).rev().collect();
        let (next, finished) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let work = || {
            let mut room = Room::default();
            let mut mine = Vec::new();
            while let Some(batch) = batches.get(next.fetch_add(1, Ordering::Relaxed)) {
                let given: Vec<&[u32]> = batch.iter().map(|at| &*tokens[*at]).collect();
                let made = self.model.vectors(&given, &mut room);
                mine.extend(batch.iter().copied().zip(made));
                done(finished.fetch_add(batch.len(), Ordering::Relaxed) + batch.len());
            }
            mine
        };
        let mut all = vec![[0.0; WIDTH]; texts.len()];
        std::thread::scope(|scope| {
            let threads: Vec<_> = (0..threads.max(1)).map(|_| scope.spawn(work)).collect();
            for thread in threads {
                for (at, vector) in thread.join().expect("the model doesn't panic") {
                    all[at] = vector;
                }
            }
        });
        all
    }
}

/// How alike two texts are, from about 0 for nothing in common to 1.
pub fn alike(one: &Vector, other: &Vector) -> f32 {
    let mut sums = [0f32; LANES];
    let (one, other) = (one.as_chunks::<LANES>().0, other.as_chunks::<LANES>().0);
    for (one, other) in one.iter().zip(other) {
        for ((sum, one), other) in sums.iter_mut().zip(one).zip(other) {
            *sum += one * other;
        }
    }
    sums.iter().sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_that_mean_the_same_are_alike() {
        let (model, tokens) = testing::groups(&[&["door", "gate"], &["wind", "gust"]]);
        let model = TextMeaning::read(&model, &tokens).unwrap();
        let door = model.of("A door!");
        assert!(alike(&door, &model.of("the GATE")) > 0.99);
        assert!(alike(&door, &model.of("the gust")) < 0.2);
        let both = alike(&door, &model.of("wind at the gate"));
        assert!((0.6..0.8).contains(&both), "{both}");
        assert_eq!(alike(&door, &model.of("nothing that it knows")), 0.0);
    }

    #[test]
    fn many_threads_give_what_one_gives() {
        let words = ["door", "gate", "wind", "gust", "of", "the"];
        let (model, tokens) = testing::chance(&words);
        let model = TextMeaning::read(&model, &tokens).unwrap();
        let text = |at: usize| (0..at % 9).map(move |word| words[(at + word) % 6]);
        let texts: Vec<String> = (0..30)
            .map(|at| text(at).collect::<Vec<_>>().join(" "))
            .collect();
        let told = std::sync::Mutex::new(Vec::new());
        let tell = |done| told.lock().unwrap().push(done);
        let one = model.of_all(&texts, 1, &tell);
        assert_eq!(told.lock().unwrap().last(), Some(&30));
        assert!(model.of_all(&texts, 5, &|_| {}) == one);
        assert!(model.of_all(&[], 5, &|_| {}).is_empty());
        // And the same as when this was written, because how many are read at once counts too. If
        // this changes, what users have prepared is wrong: read the crate's README first.
        let all = one.iter().flatten().fold(0u64, |all, value| {
            all.wrapping_mul(0x100_0000_01b3)
                .wrapping_add(value.to_bits().into())
        });
        assert_eq!(all, 17_257_803_259_582_009_326);
    }

    #[test]
    fn refuses_what_is_not_the_model() {
        let (model, tokens) = testing::groups(&[&["door"]]);
        let refused = |model: &[u8], tokens: &[u8]| TextMeaning::read(model, tokens).unwrap_err();
        assert!(refused(b"", &tokens).contains("the model has no"));
        assert!(refused(&model[..model.len() - 1], &tokens).contains("isn't an ONNX file"));
        assert!(refused(&model, b"{}").contains("list of tokens can't be read"));
        let (_, more) = testing::groups(&[&["door", "gate"]]);
        assert!(refused(&model, &more).contains("for another model"));
    }
}
