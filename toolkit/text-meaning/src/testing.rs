//! Made-up models for tests, in the form of the real one. The real one isn't in the repository.

use std::fmt::Write as _;

use crate::WIDTH;
use crate::model::LAYERS;
use crate::steps::INNER;
use crate::tokens::LONGEST;

/// The first tokens are the reader's own.
const FIRST_WORD: usize = 103;

/// Numbers that look like chance and are the same each time.
struct Chance(u32);

impl Chance {
    fn next(&mut self) -> u8 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 24) as u8
    }
}

/// A model that only knows the words in `groups`, and for which all words of one group mean the
/// same, and nothing else. Gives the bytes of its two files.
pub fn groups(groups: &[&[&str]]) -> (Vec<u8>, Vec<u8>) {
    let mut chance = Chance(1);
    let mut table = vec![128; FIRST_WORD * WIDTH];
    let mut words = Vec::new();
    for group in groups {
        let numbers: Vec<u8> = (0..WIDTH)
            .map(|_| if chance.next() < 128 { 28 } else { 228 })
            .collect();
        for word in *group {
            table.extend(&numbers);
            words.push(*word);
        }
    }
    (file(table, |_| 0, 0.0), tokenizer(&words))
}

/// A model in which every number counts, and that means nothing.
pub fn chance(words: &[&str]) -> (Vec<u8>, Vec<u8>) {
    let (mut one, mut other) = (Chance(2), Chance(3));
    let rows = FIRST_WORD + words.len();
    let table = (0..rows * WIDTH).map(|_| one.next()).collect();
    (file(table, |_| other.next(), 0.002), tokenizer(words))
}

fn tokenizer(words: &[&str]) -> Vec<u8> {
    let mut list = String::new();
    for (at, word) in words.iter().enumerate() {
        let comma = if at == 0 { "" } else { "," };
        let _ = write!(list, "{comma}{word:?}:{}", FIRST_WORD + at);
    }
    format!(r#"{{"model":{{"vocab":{{{list}}}}}}}"#).into_bytes()
}

fn file(words: Vec<u8>, mut weight: impl FnMut(usize) -> u8, scale: f32) -> Vec<u8> {
    let mut graph = Vec::new();
    let mut add = |name: &str, dims: &[usize], raw: &[u8]| {
        let mut tensor = Vec::new();
        for dim in dims {
            number(&mut tensor, 1 << 3);
            number(&mut tensor, *dim);
        }
        field(&mut tensor, 8, name.as_bytes());
        field(&mut tensor, 9, raw);
        field(&mut graph, 5, &tensor);
    };
    let floats = |value: f32, count: usize| value.to_le_bytes().repeat(count);
    let mut table = |name: &str, values: &[u8]| {
        let name = format!("embeddings.{name}_embeddings.weight");
        let dims = [values.len() / WIDTH, WIDTH];
        add(&format!("{name}_quantized"), &dims, values);
        add(&format!("{name}_scale"), &[], &floats(0.01, 1));
    };
    table("word", &words);
    table("position", &vec![128; LONGEST * WIDTH]);
    table("token_type", &[128; WIDTH]);
    let mut norm = |name: &str| {
        add(
            &format!("{name}.LayerNorm.weight"),
            &[WIDTH],
            &floats(1.0, WIDTH),
        );
        add(
            &format!("{name}.LayerNorm.bias"),
            &[WIDTH],
            &floats(0.0, WIDTH),
        );
    };
    norm("embeddings");
    for layer in 0..LAYERS {
        norm(&format!("encoder.layer.{layer}.attention.output"));
        norm(&format!("encoder.layer.{layer}.output"));
    }
    for layer in 0..LAYERS {
        for (more, name, from, to) in [
            (0, "attention.self.query", WIDTH, WIDTH),
            (1, "attention.self.key", WIDTH, WIDTH),
            (4, "attention.self.value", WIDTH, WIDTH),
            (10, "attention.output.dense", WIDTH, WIDTH),
            (11, "intermediate.dense", WIDTH, INNER),
            (12, "output.dense", INNER, WIDTH),
        ] {
            let table = format!("onnx::MatMul_{}", 787 + 13 * layer + more);
            let weights: Vec<u8> = (0..from * to).map(&mut weight).collect();
            add(&format!("{table}_quantized"), &[from, to], &weights);
            add(&format!("{table}_scale"), &[to], &floats(scale, to));
            let bias = format!("encoder.layer.{layer}.{name}.bias");
            add(&bias, &[to], &floats(scale, to));
        }
    }
    let mut file = Vec::new();
    field(&mut file, 7, &graph);
    file
}

fn number(out: &mut Vec<u8>, mut value: usize) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn field(out: &mut Vec<u8>, tag: usize, bytes: &[u8]) {
    number(out, tag << 3 | 2);
    number(out, bytes.len());
    out.extend(bytes);
}
