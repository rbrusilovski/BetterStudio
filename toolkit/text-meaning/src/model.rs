//! The model itself: which step follows which, with the weights of its file.

use crate::file::{Failed, Weights};
#[cfg(target_arch = "aarch64")]
use crate::steps::Dot;
#[cfg(target_arch = "x86_64")]
use crate::steps::{Avx2, Avx512};
use crate::steps::{
    COLUMNS, Four, GROUPS, HEAD, HEADS, INNER, LANES, Lanes, Norm, On, Processor, ROWS, TOGETHER,
    Whole, real_only, total,
};
use crate::tokens::LONGEST;
use crate::{Vector, WIDTH};

pub const LAYERS: usize = 6;

/// One table of 8-bit numbers for tokens, places or kinds.
struct Table {
    values: Vec<u8>,
    scale: f32,
}

impl Table {
    /// Reads a table with at least `rows` rows.
    fn read(weights: &Weights<'_>, name: &str, rows: usize) -> Result<Self, Failed> {
        Ok(Self {
            values: weights
                .rows(&format!("{name}_quantized"), rows, WIDTH)?
                .to_vec(),
            scale: weights.floats(&format!("{name}_scale"), &[])?[0],
        })
    }

    fn row(&self, row: usize) -> impl Iterator<Item = f32> + '_ {
        let row = &self.values[row * WIDTH..][..WIDTH];
        row.iter()
            .map(|value| (f32::from(*value) - 128.0) * self.scale)
    }
}

/// A step that mixes the numbers of each token by whole numbers.
struct Dense {
    from: usize,
    to: usize,
    /// All that make the first [`COLUMNS`] numbers stand first.
    weights: Vec<Four>,
    /// The sum of the weights of each number that comes out.
    sums: Vec<i32>,
    scales: Vec<f32>,
    bias: Vec<f32>,
}

impl Dense {
    fn read(
        weights: &Weights<'_>,
        number: usize,
        bias: &str,
        from: usize,
        to: usize,
    ) -> Result<Self, Failed> {
        let given = weights.bytes(&format!("onnx::MatMul_{number}_quantized"), &[from, to])?;
        let mut packed = vec![[0; 4 * COLUMNS]; from * to / (4 * COLUMNS)];
        let mut sums = vec![0; to];
        for (row, values) in given.chunks_exact(to).enumerate() {
            for (column, value) in values.iter().enumerate() {
                let four = column / COLUMNS * (from / 4) + row / 4;
                let value = value.cast_signed();
                packed[four][column % COLUMNS * 4 + row % 4] = value;
                sums[column] += i32::from(value);
            }
        }
        Ok(Self {
            from,
            to,
            weights: packed,
            sums,
            scales: weights.floats(&format!("onnx::MatMul_{number}_scale"), &[to])?,
            bias: weights.floats(&format!("{bias}.bias"), &[to])?,
        })
    }

    /// `out` gets what this makes of `given`.
    fn apply<P: Processor>(&self, on: &On<P>, given: &Whole, out: &mut [f32]) {
        let blocks = self.weights.chunks_exact(self.from / 4).enumerate();
        for (block, weights) in blocks {
            let at = block * COLUMNS;
            let part = at..at + COLUMNS;
            let scales: &[f32; COLUMNS] = self.scales[part.clone()].try_into().expect("as long");
            let sums: &[i32; COLUMNS] = self.sums[part.clone()].try_into().expect("as long");
            let bias: &[f32; COLUMNS] = self.bias[part.clone()].try_into().expect("as long");
            let rows = given.values.chunks(ROWS * self.from);
            for (rows, out) in rows.zip(out.chunks_mut(ROWS * self.to)) {
                let count = rows.len() / self.from;
                // Where there are fewer, the last one stands in for those that are missing.
                let row = |row: usize| &rows[row.min(count - 1) * self.from..][..self.from];
                let rows: [&[[u8; 4]]; ROWS] = std::array::from_fn(|at| row(at).as_chunks().0);
                let made = on.block(rows, weights);
                for (made, out) in made.iter().zip(out.chunks_exact_mut(self.to)) {
                    let out = &mut out[part.clone()];
                    for at in 0..COLUMNS {
                        let sum = made[at] - given.zero * sums[at];
                        out[at] = sum as f32 * (given.scale * scales[at]) + bias[at];
                    }
                }
            }
        }
    }
}

struct Layer {
    query: Dense,
    key: Dense,
    value: Dense,
    joined: Dense,
    after_joined: Norm,
    wider: Dense,
    back: Dense,
    after_back: Norm,
}

/// Room to work in, kept from batch to batch.
#[derive(Default)]
pub struct Room {
    states: Vec<f32>,
    query: Vec<f32>,
    key: Vec<f32>,
    value: Vec<f32>,
    mixed: Vec<f32>,
    wide: Vec<f32>,
    whole: Whole,
    seen: Seen,
}

#[derive(Default)]
struct Seen {
    scores: Vec<Lanes>,
    keys: Vec<Lanes>,
    values: Vec<Lanes>,
}

/// The weights of the whole model.
pub struct Model {
    words: Table,
    places: Table,
    kinds: Table,
    first: Norm,
    layers: Vec<Layer>,
}

impl Model {
    pub fn read(file: &[u8]) -> Result<Self, Failed> {
        let weights = Weights::read(file)?;
        let mut layers = Vec::new();
        for layer in 0..LAYERS {
            // The file numbers its tables through, 13 for each layer.
            let table = 787 + 13 * layer;
            let name = format!("encoder.layer.{layer}");
            let dense = |more: usize, bias: &str, from, to| {
                Dense::read(&weights, table + more, &format!("{name}.{bias}"), from, to)
            };
            layers.push(Layer {
                query: dense(0, "attention.self.query", WIDTH, WIDTH)?,
                key: dense(1, "attention.self.key", WIDTH, WIDTH)?,
                value: dense(4, "attention.self.value", WIDTH, WIDTH)?,
                joined: dense(10, "attention.output.dense", WIDTH, WIDTH)?,
                after_joined: Norm::read(&weights, &format!("{name}.attention.output"))?,
                wider: dense(11, "intermediate.dense", WIDTH, INNER)?,
                back: dense(12, "output.dense", INNER, WIDTH)?,
                after_back: Norm::read(&weights, &format!("{name}.output"))?,
            });
        }
        Ok(Self {
            words: Table::read(&weights, "embeddings.word_embeddings.weight", 1)?,
            places: Table::read(&weights, "embeddings.position_embeddings.weight", LONGEST)?,
            kinds: Table::read(&weights, "embeddings.token_type_embeddings.weight", 1)?,
            first: Norm::read(&weights, "embeddings")?,
            layers,
        })
    }

    /// How many different tokens it knows. One from there on makes [`Model::vectors`] panic.
    pub fn tokens(&self) -> usize {
        self.words.values.len() / WIDTH
    }

    /// What the model makes of each of `texts`, given as tokens and read as one batch.
    pub fn vectors(&self, texts: &[&[u32]], room: &mut Room) -> Vec<Vector> {
        #[cfg(target_arch = "x86_64")]
        if let Some(on) = On::<Avx512>::this_processor() {
            return self.read_batch(&on, texts, room);
        } else if let Some(on) = On::<Avx2>::this_processor() {
            return self.read_batch(&on, texts, room);
        }
        #[cfg(target_arch = "aarch64")]
        if let Some(on) = On::<Dot>::this_processor() {
            return self.read_batch(&on, texts, room);
        }
        self.read_batch(&On::plain(), texts, room)
    }

    fn read_batch<P: Processor>(
        &self,
        on: &On<P>,
        texts: &[&[u32]],
        room: &mut Room,
    ) -> Vec<Vector> {
        let longest = texts.iter().map(|text| text.len()).max().unwrap_or(0);
        if longest == 0 {
            return vec![[0.0; WIDTH]; texts.len()];
        }
        let tokens = texts.len() * longest;
        let Room {
            states,
            query,
            key,
            value,
            mixed,
            wide,
            whole,
            seen,
        } = room;
        for same in [&mut *states, query, key, value, mixed] {
            same.resize(tokens * WIDTH, 0.0);
        }
        wide.resize(tokens * INNER, 0.0);
        for (row, out) in states.as_chunks_mut::<WIDTH>().0.iter_mut().enumerate() {
            let (text, place) = (texts[row / longest], row % longest);
            // Shorter texts are filled up with token 0, which nothing looks at.
            let token = text.get(place).copied().unwrap_or(0) as usize;
            let parts = self
                .words
                .row(token)
                .zip(self.kinds.row(0))
                .zip(self.places.row(place));
            for (out, ((word, kind), place)) in out.iter_mut().zip(parts) {
                *out = word + kind + place;
            }
        }
        on.norm(&self.first, states);
        for layer in &self.layers {
            on.whole(states, whole);
            layer.query.apply(on, whole, query);
            layer.key.apply(on, whole, key);
            layer.value.apply(on, whole, value);
            for (at, text) in texts.iter().enumerate() {
                let part = at * longest * WIDTH..(at + 1) * longest * WIDTH;
                attend(
                    on,
                    [
                        &query[part.clone()],
                        &key[part.clone()],
                        &value[part.clone()],
                    ],
                    text.len(),
                    &mut mixed[part],
                    seen,
                );
            }
            on.whole(mixed, whole);
            layer.joined.apply(on, whole, query);
            add(states, query);
            on.norm(&layer.after_joined, states);
            on.whole(states, whole);
            layer.wider.apply(on, whole, wide);
            on.gelu(wide);
            on.whole(wide, whole);
            layer.back.apply(on, whole, query);
            add(states, query);
            on.norm(&layer.after_back, states);
        }
        let texts = texts.iter().zip(states.chunks_exact(longest * WIDTH));
        texts
            .map(|(text, states)| {
                let mut mean = [0f32; WIDTH];
                for row in &states.as_chunks::<WIDTH>().0[..text.len()] {
                    add(&mut mean, row);
                }
                let count = text.len() as f32;
                mean.iter_mut().for_each(|value| *value /= count);
                let length = total(&mean, |x| x * x).sqrt();
                // A text of nothing but zeros stays that.
                let length = if length > 0.0 { length } else { 1.0 };
                mean.map(|value| value / length)
            })
            .collect()
    }
}

#[inline(always)]
fn add(to: &mut [f32], more: &[f32]) {
    for (to, more) in to.iter_mut().zip(more) {
        *to += more;
    }
}

/// Lets each token of one text look at the text's `length` real ones.
fn attend<P: Processor>(
    on: &On<P>,
    [query, key, value]: [&[f32]; 3],
    length: usize,
    out: &mut [f32],
    seen: &mut Seen,
) {
    let [query, key, value] = [query, key, value].map(|of| of.as_chunks::<WIDTH>().0);
    let Seen {
        scores,
        keys,
        values,
    } = seen;
    // Rounded up, so that whole groups are worked on. What is behind the last token counts as 0.
    let groups = length.div_ceil(LANES * GROUPS);
    scores.resize(groups, [[0.0; LANES]; GROUPS]);
    for head in 0..HEADS {
        let from = head * HEAD;
        keys.clear();
        keys.resize(groups * HEAD, [[0.0; LANES]; GROUPS]);
        for (at, key) in key[..length].iter().enumerate() {
            let (group, place) = (at / (LANES * GROUPS), at % (LANES * GROUPS));
            for (number, key) in key[from..from + HEAD].iter().enumerate() {
                keys[group * HEAD + number][place / LANES][place % LANES] = *key;
            }
        }
        values.clear();
        values.resize(groups * LANES * GROUPS / TOGETHER, [[0.0; LANES]; GROUPS]);
        for (at, value) in value[..length].iter().enumerate() {
            let values = values[at / TOGETHER].as_flattened_mut();
            values[at % TOGETHER * HEAD..][..HEAD].copy_from_slice(&value[from..from + HEAD]);
        }
        for (query, out) in query.iter().zip(out.as_chunks_mut::<WIDTH>().0) {
            for (scores, keys) in scores.iter_mut().zip(keys.as_chunks::<HEAD>().0) {
                *scores = on.products(&query[from..from + HEAD], keys);
            }
            let real = &mut scores.as_flattened_mut().as_flattened_mut()[..length];
            on.shares(real);
            real_only(scores, length);
            out[from..from + HEAD].copy_from_slice(&on.mix(scores, values));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_to_run_it_gives_the_same_bits_as_ever() {
        let (file, _) = crate::testing::chance(&["door"; 400]);
        let model = Model::read(&file).unwrap();
        // Alone, together, and longer than what is worked on together.
        let texts: Vec<Vec<u32>> = [2, 5, 64, 65, 100]
            .map(|length| (0..length).map(|at| at * 37 % 500).collect())
            .to_vec();
        let texts: Vec<&[u32]> = texts.iter().map(Vec::as_slice).collect();
        fn by<P: Processor>(model: &Model, on: Option<On<P>>, texts: &[&[u32]]) -> Vec<u32> {
            let Some(on) = on else { return Vec::new() };
            let mut room = Room::default();
            // The room of a longer batch must not leave anything behind.
            let first = model.read_batch(&on, texts, &mut room);
            let alone = model.read_batch(&on, &texts[..1], &mut room);
            let all = first.iter().chain(&alone).flatten();
            all.map(|value| value.to_bits()).collect()
        }
        let plain = by(&model, Some(On::plain()), &texts);
        assert!(plain.iter().any(|bits| *bits != plain[0]));
        let others: &[Vec<u32>] = &[
            #[cfg(target_arch = "x86_64")]
            by(&model, On::<Avx2>::this_processor(), &texts),
            #[cfg(target_arch = "x86_64")]
            by(&model, On::<Avx512>::this_processor(), &texts),
            #[cfg(target_arch = "aarch64")]
            by(&model, On::<Dot>::this_processor(), &texts),
        ];
        for other in others.iter().filter(|other| !other.is_empty()) {
            assert!(*other == plain);
        }
        // And the same as when this was written. If a change to the code changes these, what users
        // have prepared is wrong: read the crate's README first.
        let all = plain.iter().fold(0u64, |all, bits| {
            all.wrapping_mul(0x100_0000_01b3)
                .wrapping_add((*bits).into())
        });
        assert_eq!(
            (plain[0], plain[1], all),
            (3_157_029_194, 3_158_972_578, 17_599_285_772_094_438_135)
        );
    }
}
