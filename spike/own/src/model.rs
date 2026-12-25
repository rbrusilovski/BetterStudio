//! all-MiniLM-L6-v2 in its 8-bit form, run in Rust alone.
//!
//! It gives the same bits on every system: whole numbers where the model has them, and otherwise
//! only additions, multiplications, divisions and roots, in an order that is written here. Nothing
//! uses the system's own `exp`, and nothing is fused.

use std::collections::HashMap;

/// How many numbers a token has.
pub const WIDTH: usize = 384;
const INNER: usize = 4 * WIDTH;
const HEADS: usize = 12;
const HEAD: usize = WIDTH / HEADS;
const LAYERS: usize = 6;
/// Numbers that are worked on together. It decides the order of sums, so it is part of the result.
const LANES: usize = 16;
/// Groups of these that are worked on together, because a processor can begin several sums before the
/// first one is done, and how many tokens' numbers of one head that is.
const GROUPS: usize = 4;
const TOGETHER: usize = GROUPS * LANES / HEAD;
/// Added to a variance, as the model says.
const TINY: f32 = 1e-12;

type Failed = String;

/// A weight of the model as its file has it.
struct Tensor<'a> {
    dims: Vec<usize>,
    raw: &'a [u8],
}

/// The fields of a protobuf message: each number, and what is in it.
enum Field<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

fn number(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (first, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u64::from(first & 0x7f) << shift;
        if first & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn fields(mut bytes: &[u8]) -> Option<Vec<(u64, Field<'_>)>> {
    let mut found = Vec::new();
    while !bytes.is_empty() {
        let key = number(&mut bytes)?;
        let field = match key & 7 {
            0 => Field::Number(number(&mut bytes)?),
            kind @ (1 | 2 | 5) => {
                let length = match kind {
                    1 => 8,
                    5 => 4,
                    _ => usize::try_from(number(&mut bytes)?).ok()?,
                };
                let (inside, rest) = bytes.split_at_checked(length)?;
                bytes = rest;
                Field::Bytes(inside)
            }
            _ => return None,
        };
        found.push((key >> 3, field));
    }
    Some(found)
}

/// The weights in an ONNX file, by name.
fn tensors(file: &[u8]) -> Option<HashMap<&str, Tensor<'_>>> {
    const GRAPH: u64 = 7;
    const INITIALIZER: u64 = 5;
    let mut found = HashMap::new();
    for (tag, graph) in fields(file)? {
        let (GRAPH, Field::Bytes(graph)) = (tag, graph) else { continue };
        for (tag, tensor) in fields(graph)? {
            let (INITIALIZER, Field::Bytes(tensor)) = (tag, tensor) else { continue };
            let (mut name, mut dims, mut raw) = ("", Vec::new(), &[][..]);
            for (tag, field) in fields(tensor)? {
                match (tag, field) {
                    (1, Field::Number(length)) => dims.push(usize::try_from(length).ok()?),
                    (8, Field::Bytes(bytes)) => name = std::str::from_utf8(bytes).ok()?,
                    // Numbers of 4 bytes stand in a field of their own, or as raw bytes.
                    (4 | 9, Field::Bytes(bytes)) => raw = bytes,
                    _ => {}
                }
            }
            found.insert(name, Tensor { dims, raw });
        }
    }
    Some(found)
}

struct Weights<'a>(HashMap<&'a str, Tensor<'a>>);

impl Weights<'_> {
    fn raw(&self, name: &str, dims: &[usize]) -> Result<&[u8], Failed> {
        let tensor = self.0.get(name).filter(|tensor| tensor.dims == dims);
        tensor.map(|tensor| tensor.raw).ok_or_else(|| format!("the model has no {name} as expected"))
    }

    fn floats(&self, name: &str, dims: &[usize]) -> Result<Vec<f32>, Failed> {
        let raw = self.raw(name, dims)?;
        let (values, rest) = raw.as_chunks::<4>();
        if values.len() != dims.iter().product::<usize>() || !rest.is_empty() {
            return Err(format!("{name} in the model has another length"));
        }
        Ok(values.iter().map(|value| f32::from_le_bytes(*value)).collect())
    }

    fn bytes(&self, name: &str, dims: &[usize]) -> Result<&[u8], Failed> {
        let raw = self.raw(name, dims)?;
        if raw.len() != dims.iter().product::<usize>() {
            return Err(format!("{name} in the model has another length"));
        }
        Ok(raw)
    }
}

/// One table of 8-bit numbers for tokens, places or kinds.
struct Table {
    values: Vec<u8>,
    scale: f32,
}

impl Table {
    fn read(weights: &Weights<'_>, name: &str, rows: usize) -> Result<Self, Failed> {
        Ok(Self {
            values: weights.bytes(&format!("{name}_quantized"), &[rows, WIDTH])?.to_vec(),
            scale: weights.floats(&format!("{name}_scale"), &[])?[0],
        })
    }

    fn row(&self, row: usize) -> impl Iterator<Item = f32> + '_ {
        let row = &self.values[row * WIDTH..][..WIDTH];
        row.iter().map(|value| (f32::from(*value) - 128.0) * self.scale)
    }
}

/// How many tokens a [`Processor`] works on together, and how many numbers it makes for each.
const ROWS: usize = 8;
const COLUMNS: usize = 16;

/// The weights for [`COLUMNS`] numbers that come out, and 4 that go in: first the 4 of the first.
type Four = [i8; 4 * COLUMNS];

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
    ///
    /// # Safety
    ///
    /// As for [`Processor`].
    unsafe fn apply<P: Processor>(&self, given: &Whole, out: &mut [f32]) {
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
                // SAFETY: as this function asks.
                let made = unsafe { P::block(rows, weights) };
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

/// The steps that take the time, each built once for every kind of processor. All give the same
/// bits. Each is a function of its own, because the compiler makes much slower code of them inside a
/// longer one.
trait Processor {
    /// For each row, the sums of its numbers with the weights of each column.
    ///
    /// # Safety
    ///
    /// The processor must have what the implementation is named after. Each row is as long as
    /// `weights`.
    unsafe fn block(rows: [&[[u8; 4]]; ROWS], weights: &[Four]) -> [[i32; COLUMNS]; ROWS];
    unsafe fn whole(given: &[f32], out: &mut Whole);
    unsafe fn norm(norm: &Norm, values: &mut [f32]);
    unsafe fn gelu(values: &mut [f32]);
    unsafe fn products(query: &[f32], keys: &[[[f32; LANES]; GROUPS]]) -> [[f32; LANES]; GROUPS];
    unsafe fn shares(scores: &mut [f32]);
    unsafe fn mix(scores: &[[[f32; LANES]; GROUPS]], values: &[[[f32; LANES]; GROUPS]]) -> [f32; HEAD];
}

/// All steps but `block`, which are the same code for each processor.
macro_rules! other_steps {
    ($(#[$with:meta])*) => {
        $(#[$with])*
        unsafe fn whole(given: &[f32], out: &mut Whole) {
            out.set(given);
        }
        $(#[$with])*
        unsafe fn norm(norm: &Norm, values: &mut [f32]) {
            norm.apply(values);
        }
        $(#[$with])*
        unsafe fn gelu(values: &mut [f32]) {
            gelu(values);
        }
        $(#[$with])*
        unsafe fn products(query: &[f32], keys: &[[[f32; LANES]; GROUPS]]) -> [[f32; LANES]; GROUPS] {
            products(query, keys)
        }
        $(#[$with])*
        unsafe fn shares(scores: &mut [f32]) {
            shares(scores);
        }
        $(#[$with])*
        unsafe fn mix(scores: &[[[f32; LANES]; GROUPS]], values: &[[[f32; LANES]; GROUPS]]) -> [f32; HEAD] {
            mix(scores, values)
        }
    };
}

struct Plain;

impl Processor for Plain {
    other_steps!();

    unsafe fn block(rows: [&[[u8; 4]]; ROWS], weights: &[Four]) -> [[i32; COLUMNS]; ROWS] {
        rows.map(|row| {
            let mut sums = [0; COLUMNS];
            for (four, weights) in row.iter().zip(weights) {
                let four = four.map(i32::from);
                for (sum, weights) in sums.iter_mut().zip(weights.as_chunks::<4>().0) {
                    let weights = weights.map(i32::from);
                    *sum += four[0] * weights[0]
                        + four[1] * weights[1]
                        + four[2] * weights[2]
                        + four[3] * weights[3];
                }
            }
            sums
        })
    }
}

#[cfg(target_arch = "x86_64")]
struct Avx2;

#[cfg(target_arch = "x86_64")]
impl Processor for Avx2 {
    other_steps!(#[target_feature(enable = "avx2")]);

    #[target_feature(enable = "avx2")]
    unsafe fn block(rows: [&[[u8; 4]]; ROWS], weights: &[Four]) -> [[i32; COLUMNS]; ROWS] {
        use std::arch::x86_64::{
            __m256i, _mm_loadu_si128, _mm256_add_epi32, _mm256_cvtepi8_epi16, _mm256_madd_epi16,
            _mm256_set1_epi64x, _mm256_setzero_si256, _mm256_storeu_si256,
        };
        // Each row once in 16 bits. No step is longer than `INNER`.
        let mut wide = [[0i64; INNER / 4]; ROWS];
        for (wide, row) in wide.iter_mut().zip(&rows) {
            for (wide, row) in wide.iter_mut().zip(*row) {
                let [a, b, c, d] = row.map(i64::from);
                *wide = a | b << 16 | c << 32 | d << 48;
            }
        }
        let mut out = [[0; COLUMNS]; ROWS];
        let to_sums = |low: __m256i, high: __m256i, out: &mut [i32]| {
            let mut pairs = [[0i32; 2]; 8];
            let [first, second] = pairs.as_chunks_mut::<4>().0 else { return };
            // SAFETY: each has the 32 bytes that are written.
            unsafe {
                _mm256_storeu_si256(first.as_mut_ptr().cast(), low);
                _mm256_storeu_si256(second.as_mut_ptr().cast(), high);
            }
            for (out, [a, b]) in out.iter_mut().zip(pairs) {
                *out = a + b;
            }
        };
        // Four rows and 8 columns at a time fit in the registers.
        for (rows, out) in wide.as_chunks::<4>().0.iter().zip(out.as_chunks_mut::<4>().0) {
            for half in 0..2 {
                let zero = _mm256_setzero_si256();
                let [mut a, mut b, mut c, mut d] = [zero; 4];
                let [mut e, mut f, mut g, mut h] = [zero; 4];
                for (at, weights) in weights.iter().enumerate() {
                    let sixteen = &weights.as_chunks::<16>().0[2 * half..];
                    // SAFETY: each has the 16 bytes that are read.
                    let (low, high) = unsafe {
                        (
                            _mm256_cvtepi8_epi16(_mm_loadu_si128(sixteen[0].as_ptr().cast())),
                            _mm256_cvtepi8_epi16(_mm_loadu_si128(sixteen[1].as_ptr().cast())),
                        )
                    };
                    let four = _mm256_set1_epi64x(rows[0][at]);
                    a = _mm256_add_epi32(a, _mm256_madd_epi16(four, low));
                    b = _mm256_add_epi32(b, _mm256_madd_epi16(four, high));
                    let four = _mm256_set1_epi64x(rows[1][at]);
                    c = _mm256_add_epi32(c, _mm256_madd_epi16(four, low));
                    d = _mm256_add_epi32(d, _mm256_madd_epi16(four, high));
                    let four = _mm256_set1_epi64x(rows[2][at]);
                    e = _mm256_add_epi32(e, _mm256_madd_epi16(four, low));
                    f = _mm256_add_epi32(f, _mm256_madd_epi16(four, high));
                    let four = _mm256_set1_epi64x(rows[3][at]);
                    g = _mm256_add_epi32(g, _mm256_madd_epi16(four, low));
                    h = _mm256_add_epi32(h, _mm256_madd_epi16(four, high));
                }
                let part = half * 8..half * 8 + 8;
                to_sums(a, b, &mut out[0][part.clone()]);
                to_sums(c, d, &mut out[1][part.clone()]);
                to_sums(e, f, &mut out[2][part.clone()]);
                to_sums(g, h, &mut out[3][part]);
            }
        }
        out
    }
}

#[cfg(target_arch = "x86_64")]
struct Avx512;

#[cfg(target_arch = "x86_64")]
impl Processor for Avx512 {
    other_steps!(#[target_feature(enable = "avx512f,avx512vl,avx512bw,avx512dq,avx512vnni,avx2")]);

    #[target_feature(enable = "avx512f,avx512vl,avx512bw,avx512dq,avx512vnni,avx2")]
    unsafe fn block(rows: [&[[u8; 4]]; ROWS], weights: &[Four]) -> [[i32; COLUMNS]; ROWS] {
        use std::arch::x86_64::{
            _mm512_dpbusd_epi32, _mm512_loadu_si512, _mm512_set1_epi32, _mm512_setzero_si512,
            _mm512_storeu_si512,
        };
        let mut sums = [_mm512_setzero_si512(); ROWS];
        for (at, weights) in weights.iter().enumerate() {
            // SAFETY: it has the 64 bytes that are read.
            let weights = unsafe { _mm512_loadu_si512(weights.as_ptr().cast()) };
            for (sum, row) in sums.iter_mut().zip(&rows) {
                let four = _mm512_set1_epi32(i32::from_le_bytes(row[at]));
                *sum = _mm512_dpbusd_epi32(*sum, four, weights);
            }
        }
        sums.map(|sum| {
            let mut out = [0; COLUMNS];
            // SAFETY: it has the 64 bytes that are written.
            unsafe { _mm512_storeu_si512(out.as_mut_ptr().cast(), sum) };
            out
        })
    }
}

#[cfg(target_arch = "aarch64")]
struct Dot;

#[cfg(target_arch = "aarch64")]
impl Processor for Dot {
    other_steps!(#[target_feature(enable = "neon,dotprod")]);

    #[target_feature(enable = "neon,dotprod")]
    unsafe fn block(rows: [&[[u8; 4]]; ROWS], weights: &[Four]) -> [[i32; COLUMNS]; ROWS] {
        use std::arch::aarch64::{
            vaddq_s32, vdotq_s32, vdupq_n_s32, vld1q_s8, vreinterpretq_s8_s32, vst1q_s32,
        };
        let mut out = [[0; COLUMNS]; ROWS];
        // It has no step for a signed and an unsigned number, so 128 is taken off and added again.
        let mut added = [vdupq_n_s32(0); 4];
        for (rows, out) in rows.as_chunks::<4>().0.iter().zip(out.as_chunks_mut::<4>().0) {
            let mut sums = [[vdupq_n_s32(0); 4]; 4];
            added = [vdupq_n_s32(0); 4];
            for (at, weights) in weights.iter().enumerate() {
                let sixteen = weights.as_chunks::<16>().0;
                let sixteen: [_; 4] = std::array::from_fn(|part| {
                    // SAFETY: it has the 16 bytes that are read.
                    unsafe { vld1q_s8(sixteen[part].as_ptr()) }
                });
                for (sums, row) in sums.iter_mut().zip(rows) {
                    let four = u32::from_le_bytes(row[at]) ^ 0x8080_8080;
                    let four = vreinterpretq_s8_s32(vdupq_n_s32(four.cast_signed()));
                    for (sum, sixteen) in sums.iter_mut().zip(sixteen) {
                        *sum = vdotq_s32(*sum, four, sixteen);
                    }
                }
                let all = vreinterpretq_s8_s32(vdupq_n_s32(0x4040_4040));
                for (added, sixteen) in added.iter_mut().zip(sixteen) {
                    *added = vdotq_s32(*added, all, sixteen);
                }
            }
            for (sums, out) in sums.iter().zip(out) {
                for ((sum, added), out) in sums.iter().zip(added).zip(out.as_chunks_mut::<4>().0) {
                    let sum = vaddq_s32(vaddq_s32(*sum, added), added);
                    // SAFETY: it has the 16 bytes that are written.
                    unsafe { vst1q_s32(out.as_mut_ptr(), sum) };
                }
            }
        }
        out
    }
}

/// Numbers brought to 0 to 255.
#[derive(Default)]
struct Whole {
    values: Vec<u8>,
    scale: f32,
    /// The one that stands for zero.
    zero: i32,
}

impl Whole {
    /// As ONNX's `DynamicQuantizeLinear` says: the range is that of the whole batch.
    #[inline(always)]
    fn set(&mut self, given: &[f32]) {
        let mut low = [0f32; LANES];
        let mut high = [0f32; LANES];
        for chunk in given.as_chunks::<LANES>().0 {
            for at in 0..LANES {
                low[at] = if chunk[at] < low[at] { chunk[at] } else { low[at] };
                high[at] = if chunk[at] > high[at] { chunk[at] } else { high[at] };
            }
        }
        let low = low.iter().fold(0f32, |a, b| a.min(*b));
        let high = high.iter().fold(0f32, |a, b| a.max(*b));
        self.scale = if high > low { (high - low) / 255.0 } else { 1.0 };
        let zero = (0.0 - low / self.scale).clamp(0.0, 255.0).round_ties_even();
        self.values.clear();
        let scale = self.scale;
        let (least, most) = (0.0 - zero, 255.0 - zero);
        self.zero = zero as i32;
        self.values.resize(given.len(), 0);
        for (out, value) in self.values.iter_mut().zip(given) {
            let value = value / scale;
            let value = if value < least { least } else { value };
            let value = if value > most { most } else { value };
            // Adding this rounds to the nearest whole number, to the even one between two.
            const ROUND: f32 = 12_582_912.0;
            *out = ((value + ROUND).to_bits() as i32 - ROUND.to_bits() as i32 + self.zero) as u8;
        }
    }
}

/// Brings each token's numbers to the same middle and spread.
struct Norm {
    weight: Vec<f32>,
    bias: Vec<f32>,
}

impl Norm {
    fn read(weights: &Weights<'_>, name: &str) -> Result<Self, Failed> {
        Ok(Self {
            weight: weights.floats(&format!("{name}.LayerNorm.weight"), &[WIDTH])?,
            bias: weights.floats(&format!("{name}.LayerNorm.bias"), &[WIDTH])?,
        })
    }

    #[inline(always)]
    fn apply(&self, values: &mut [f32]) {
        for row in values.as_chunks_mut::<WIDTH>().0 {
            let mean = total(row, |x| x) / WIDTH as f32;
            let spread = total(row, |x| (x - mean) * (x - mean)) / WIDTH as f32;
            let spread = (spread + TINY).sqrt();
            for ((value, weight), bias) in row.iter_mut().zip(&self.weight).zip(&self.bias) {
                *value = (*value - mean) / spread * weight + bias;
            }
        }
    }
}

/// A sum in an order that is the same everywhere.
#[inline(always)]
fn total(values: &[f32], of: impl Fn(f32) -> f32) -> f32 {
    let mut sums = [0f32; LANES];
    for chunk in values.as_chunks::<LANES>().0 {
        for at in 0..LANES {
            sums[at] += of(chunk[at]);
        }
    }
    sums.iter().sum()
}

/// `e` to the power of `x`, for `x` up to 0.
#[inline(always)]
fn exp(x: f32) -> f32 {
    const ROUND: f32 = 12_582_912.0;
    let x = if x < -87.0 { -87.0 } else { x };
    let whole = x * std::f32::consts::LOG2_E + ROUND;
    let power = (whole.to_bits() as i32).wrapping_sub(ROUND.to_bits() as i32);
    let whole = whole - ROUND;
    // ln 2 in two parts, so that nothing is lost.
    let rest = x - whole * 0.693_359_4;
    let rest = rest + whole * 2.121_944_4e-4;
    let mut y = 1.383_681e-3;
    y = y * rest + 8.374_816e-3;
    y = y * rest + 4.166_822_6e-2;
    y = y * rest + 1.666_642e-1;
    y = y * rest + 4.999_999_2e-1;
    y = y * rest + 1.0;
    y = y * rest + 1.0;
    y * f32::from_bits(((power + 127) << 23) as u32)
}

/// The error function, by polynomials fitted for this: below 1 directly, and above it by the
/// logarithm of what is missing to 1.
#[inline(always)]
fn erf(x: f32) -> f32 {
    let far = f32::from_bits(x.to_bits() & 0x7fff_ffff);
    let square = x * x;
    let mut near = -9.641_49e-6;
    near = near * square + 1.125_693_8e-4;
    near = near * square - 8.482_827e-4;
    near = near * square + 5.220_945_3e-3;
    near = near * square - 2.686_54e-2;
    near = near * square + 1.128_378_2e-1;
    near = near * square - 3.761_263_8e-1;
    near = near * square + 1.128_379_2;
    near *= x;
    let far = if far > 4.0 { 4.0 } else { far };
    let mut y = -1.334_547_4e-5;
    y = y * far + 3.181_895e-4;
    y = y * far - 3.441_248_7e-3;
    y = y * far + 2.263_864_4e-2;
    y = y * far - 1.033_555_3e-1;
    y = y * far - 6.390_471_6e-1;
    y = y * far - 1.125_957;
    y = y * far - 7.484_149e-4;
    let away = 1.0 - exp(y);
    let away = f32::from_bits(away.to_bits() | (x.to_bits() & 0x8000_0000));
    if far < 1.0 { near } else { away }
}

#[inline(always)]
fn gelu(values: &mut [f32]) {
    for value in values {
        *value = *value * (erf(*value / std::f32::consts::SQRT_2) + 1.0) * 0.5;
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
    scores: Vec<[[f32; LANES]; GROUPS]>,
    keys: Vec<[[f32; LANES]; GROUPS]>,
    values: Vec<[[f32; LANES]; GROUPS]>,
}

pub struct Model {
    words: Table,
    places: Table,
    kinds: Table,
    first: Norm,
    layers: Vec<Layer>,
}

impl Model {
    pub fn read(file: &[u8]) -> Result<Self, Failed> {
        let weights = Weights(tensors(file).ok_or("the model isn't an ONNX file")?);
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
            words: Table::read(&weights, "embeddings.word_embeddings.weight", 30_522)?,
            places: Table::read(&weights, "embeddings.position_embeddings.weight", 512)?,
            kinds: Table::read(&weights, "embeddings.token_type_embeddings.weight", 2)?,
            first: Norm::read(&weights, "embeddings")?,
            layers,
        })
    }

    /// What the model makes of each of `texts`, given as tokens and read as one batch.
    pub fn vectors(&self, texts: &[&[u32]], room: &mut Room) -> Vec<[f32; WIDTH]> {
        #[cfg(target_arch = "x86_64")]
        {
            if std::env::var_os("PLAIN").is_none() {
            if std::arch::is_x86_feature_detected!("avx512vnni") && std::env::var_os("NO512").is_none() {
                // SAFETY: this processor has it.
                return unsafe { self.read_batch::<Avx512>(texts, room) };
            }
            if std::arch::is_x86_feature_detected!("avx2") {
                // SAFETY: this processor has it.
                return unsafe { self.read_batch::<Avx2>(texts, room) };
            }
            }
        }
        #[cfg(target_arch = "aarch64")]
        if std::arch::is_aarch64_feature_detected!("dotprod") {
            // SAFETY: this processor has it.
            return unsafe { self.read_batch::<Dot>(texts, room) };
        }
        unsafe { self.read_batch::<Plain>(texts, room) }
    }

    unsafe fn read_batch<P: Processor>(&self, texts: &[&[u32]], room: &mut Room) -> Vec<[f32; WIDTH]> {
        let longest = texts.iter().map(|text| text.len()).max().unwrap_or(0);
        let tokens = texts.len() * longest;
        let Room { states, query, key, value, mixed, wide, whole, seen } = room;
        for same in [&mut *states, query, key, value, mixed] {
            same.resize(tokens * WIDTH, 0.0);
        }
        wide.resize(tokens * INNER, 0.0);
        for (row, out) in states.as_chunks_mut::<WIDTH>().0.iter_mut().enumerate() {
            let (text, place) = (texts[row / longest], row % longest);
            // Shorter texts are filled up with token 0, which nothing looks at.
            let token = text.get(place).copied().unwrap_or(0) as usize;
            let parts = self.words.row(token).zip(self.kinds.row(0)).zip(self.places.row(place));
            for (out, ((word, kind), place)) in out.iter_mut().zip(parts) {
                *out = word + kind + place;
            }
        }
        unsafe { P::norm(&self.first, states) };
        for layer in &self.layers {
            unsafe { P::whole(states, whole) };
            unsafe{layer.query.apply::<P>(whole, query)};
            unsafe{layer.key.apply::<P>(whole, key)};
            unsafe{layer.value.apply::<P>(whole, value)};
            for (at, text) in texts.iter().enumerate() {
                let part = at * longest * WIDTH..(at + 1) * longest * WIDTH;
                unsafe{attend::<P>(
                    [&query[part.clone()], &key[part.clone()], &value[part.clone()]],
                    text.len(),
                    &mut mixed[part],
                    seen,
                )};
            }
            unsafe { P::whole(mixed, whole) };
            unsafe{layer.joined.apply::<P>(whole, query)};
            add(states, query);
            unsafe { P::norm(&layer.after_joined, states) };
            unsafe { P::whole(states, whole) };
            unsafe{layer.wider.apply::<P>(whole, wide)};
            unsafe { P::gelu(wide) };
            unsafe { P::whole(wide, whole) };
            unsafe{layer.back.apply::<P>(whole, query)};
            add(states, query);
            unsafe { P::norm(&layer.after_back, states) };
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
unsafe fn attend<P: Processor>(
    [query, key, value]: [&[f32]; 3],
    length: usize,
    out: &mut [f32],
    seen: &mut Seen,
) {
    let [query, key, value] = [query, key, value].map(|of| of.as_chunks::<WIDTH>().0);
    let Seen { scores, keys, values } = seen;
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
            for (scores, keys) in scores.iter_mut().zip(keys.chunks_exact(HEAD)) {
                *scores = unsafe { P::products(&query[from..from + HEAD], keys) };
            }
            let real = &mut scores.as_flattened_mut().as_flattened_mut()[..length];
            unsafe { P::shares(real) };
            real_only(scores, length);
            out[from..from + HEAD].copy_from_slice(&unsafe { P::mix(scores, values) });
        }
    }
}

/// Everything behind the last token counts as 0.
#[inline(always)]
fn real_only(scores: &mut [[[f32; LANES]; GROUPS]], length: usize) {
    scores.as_flattened_mut().as_flattened_mut()[length..].fill(0.0);
}

/// What `query` has in common with each token of a group.
#[inline(always)]
fn products(query: &[f32], keys: &[[[f32; LANES]; GROUPS]]) -> [[f32; LANES]; GROUPS] {
    // One variable for each group: the compiler makes slow code of a loop over them.
    let [mut a, mut b, mut c, mut d] = [[0f32; LANES]; GROUPS];
    for (query, keys) in query.iter().zip(keys) {
        a = plus(a, *query, &keys[0]);
        b = plus(b, *query, &keys[1]);
        c = plus(c, *query, &keys[2]);
        d = plus(d, *query, &keys[3]);
    }
    [a, b, c, d]
}

/// `sums`, and `times` as much as `more`.
#[inline(always)]
fn plus(mut sums: [f32; LANES], times: f32, more: &[f32; LANES]) -> [f32; LANES] {
    for (sum, more) in sums.iter_mut().zip(more) {
        *sum += times * more;
    }
    sums
}

/// Makes `scores` shares that are 1 together.
#[inline(always)]
fn shares(scores: &mut [f32]) {
    let root = (HEAD as f32).sqrt();
    let mut most = [f32::MIN; LANES];
    for scores in scores.chunks_mut(LANES) {
        for (score, most) in scores.iter_mut().zip(&mut most) {
            *score /= root;
            *most = if *score > *most { *score } else { *most };
        }
    }
    let most = most.iter().fold(f32::MIN, |a, b| a.max(*b));
    let mut sums = [0f32; LANES];
    for scores in scores.chunks_mut(LANES) {
        for (score, sum) in scores.iter_mut().zip(&mut sums) {
            *score = exp(*score - most);
            *sum += *score;
        }
    }
    let sum: f32 = sums.iter().sum();
    scores.iter_mut().for_each(|score| *score /= sum);
}

/// The numbers of all tokens, each as much as its score says. Every second token is added up by
/// itself first.
#[inline(always)]
fn mix(scores: &[[[f32; LANES]; GROUPS]], values: &[[[f32; LANES]; GROUPS]]) -> [f32; HEAD] {
    let mut sums = [[0f32; LANES]; GROUPS];
    let scores = scores.as_flattened().as_flattened().as_chunks::<TOGETHER>().0;
    for (scores, values) in scores.iter().zip(values) {
        for (at, (sums, values)) in sums.iter_mut().zip(values).enumerate() {
            let score = scores[at * LANES / HEAD];
            for (sum, value) in sums.iter_mut().zip(values) {
                *sum += score * value;
            }
        }
    }
    let sums = sums.as_flattened();
    std::array::from_fn(|at| sums[at] + sums[at + HEAD])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn curves() {
        let mut worst = 0f64;
        for n in -120_000..=0 {
            let x = n as f32 / 4000.0;
            worst = worst.max((f64::from(exp(x)) / f64::from(x).exp() - 1.0).abs());
        }
        assert!(worst < 3e-7, "{worst}");
    }
}
