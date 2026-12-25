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
    (file(&table, Filling(None)), tokenizer(&words))
}

/// A model in which every number counts and no two parts are the same, and that means nothing.
pub fn chance(words: &[&str]) -> (Vec<u8>, Vec<u8>) {
    let mut chance = Chance(2);
    let rows = FIRST_WORD + words.len();
    let table: Vec<u8> = (0..rows * WIDTH).map(|_| chance.next()).collect();
    (file(&table, Filling(Some(Chance(3)))), tokenizer(words))
}

fn tokenizer(words: &[&str]) -> Vec<u8> {
    let mut list = String::new();
    for (at, word) in words.iter().enumerate() {
        let comma = if at == 0 { "" } else { "," };
        let _ = write!(list, "{comma}{word:?}:{}", FIRST_WORD + at);
    }
    format!(r#"{{"model":{{"vocab":{{{list}}}}}}}"#).into_bytes()
}

/// What a model's tables are filled with: chance, or else what changes nothing.
struct Filling(Option<Chance>);

impl Filling {
    fn whole(&mut self, count: usize, nothing: u8) -> Vec<u8> {
        let mut next = || self.0.as_mut().map_or(nothing, Chance::next);
        (0..count).map(|_| next()).collect()
    }

    /// Between `low` and `high`.
    fn floats(&mut self, count: usize, nothing: f32, low: f32, high: f32) -> Vec<u8> {
        let mut next = || match &mut self.0 {
            Some(chance) => low + f32::from(chance.next()) / 256.0 * (high - low),
            None => nothing,
        };
        (0..count).flat_map(|_| next().to_le_bytes()).collect()
    }
}

fn file(words: &[u8], mut filling: Filling) -> Vec<u8> {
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
    let position = filling.whole(LONGEST * WIDTH, 128);
    let kind = filling.whole(WIDTH, 128);
    for (name, values) in [
        ("word", words),
        ("position", &position),
        ("token_type", &kind),
    ] {
        let name = format!("embeddings.{name}_embeddings.weight");
        let dims = [values.len() / WIDTH, WIDTH];
        add(&format!("{name}_quantized"), &dims, values);
        add(&format!("{name}_scale"), &[], &0.01f32.to_le_bytes());
    }
    let mut norms = vec!["embeddings".to_string()];
    for layer in 0..LAYERS {
        norms.push(format!("encoder.layer.{layer}.attention.output"));
        norms.push(format!("encoder.layer.{layer}.output"));
    }
    for name in norms {
        let name = format!("{name}.LayerNorm");
        let weight = filling.floats(WIDTH, 1.0, 0.5, 1.5);
        add(&format!("{name}.weight"), &[WIDTH], &weight);
        let bias = filling.floats(WIDTH, 0.0, -0.1, 0.1);
        add(&format!("{name}.bias"), &[WIDTH], &bias);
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
            let weights = filling.whole(from * to, 0);
            add(&format!("{table}_quantized"), &[from, to], &weights);
            let scales = filling.floats(to, 0.0, 0.001, 0.003);
            add(&format!("{table}_scale"), &[to], &scales);
            let bias = filling.floats(to, 0.0, -0.1, 0.1);
            let name = format!("encoder.layer.{layer}.{name}.bias");
            add(&name, &[to], &bias);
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
