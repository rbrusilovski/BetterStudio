//! The steps of the model that take the time, once for every kind of processor. All give the same
//! bits: whole numbers where the model has them, and otherwise only additions, multiplications,
//! divisions and roots, in an order that is written here. Nothing uses the system's own `exp`, and
//! nothing is fused.

use std::marker::PhantomData;

use crate::WIDTH;
use crate::file::{Failed, Weights};

/// How many numbers a token has in the middle of a layer.
pub const INNER: usize = 4 * WIDTH;
pub const HEADS: usize = 12;
pub const HEAD: usize = WIDTH / HEADS;
/// Numbers that are worked on together. It decides the order of sums, so it is part of the result.
pub const LANES: usize = 16;
/// Groups of these that are worked on together, because a processor can begin several sums before the
/// first one is done.
pub const GROUPS: usize = 4;
pub type Lanes = [[f32; LANES]; GROUPS];
/// How many tokens' numbers of one head fit in [`Lanes`].
pub const TOGETHER: usize = GROUPS * LANES / HEAD;
/// Added to a variance, as the model says.
const TINY: f32 = 1e-12;

/// How many tokens a [`Processor`] works on together, and how many numbers it makes for each.
pub const ROWS: usize = 8;
pub const COLUMNS: usize = 16;

/// The weights for [`COLUMNS`] numbers that come out, and 4 that go in: first the 4 of the first.
pub type Four = [i8; 4 * COLUMNS];

/// The steps, each built once for every kind of processor. Each is a function of its own, because
/// the compiler makes much slower code of them inside a longer one.
///
/// # Safety
///
/// All of its functions may only be called on a processor that has what the implementation turns on.
/// Nothing else about them is unsafe.
pub trait Processor {
    /// Whether this processor has what these steps need.
    fn is_there() -> bool;
    /// For each row, the sums of its numbers with the weights of each column. Each row is as long
    /// as `weights`.
    unsafe fn block(rows: [&[[u8; 4]]; ROWS], weights: &[Four]) -> [[i32; COLUMNS]; ROWS];
    unsafe fn whole(given: &[f32], out: &mut Whole);
    unsafe fn norm(norm: &Norm, values: &mut [f32]);
    unsafe fn gelu(values: &mut [f32]);
    unsafe fn products(query: &[f32], keys: &[Lanes]) -> Lanes;
    unsafe fn shares(scores: &mut [f32]);
    unsafe fn mix(scores: &[Lanes], values: &[Lanes]) -> [f32; HEAD];
}

/// The steps of `P`, which only exists where this processor has what they need. That makes them safe
/// to call.
pub struct On<P>(PhantomData<P>);

impl On<Plain> {
    pub fn plain() -> Self {
        Self(PhantomData)
    }
}

impl<P: Processor> On<P> {
    pub fn this_processor() -> Option<Self> {
        P::is_there().then_some(Self(PhantomData))
    }

    pub fn block(&self, rows: [&[[u8; 4]]; ROWS], weights: &[Four]) -> [[i32; COLUMNS]; ROWS] {
        // SAFETY: there is no `On` unless this processor has what `P` needs. So too below.
        unsafe { P::block(rows, weights) }
    }

    pub fn whole(&self, given: &[f32], out: &mut Whole) {
        // SAFETY: as above.
        unsafe { P::whole(given, out) }
    }

    pub fn norm(&self, norm: &Norm, values: &mut [f32]) {
        // SAFETY: as above.
        unsafe { P::norm(norm, values) }
    }

    pub fn gelu(&self, values: &mut [f32]) {
        // SAFETY: as above.
        unsafe { P::gelu(values) }
    }

    pub fn products(&self, query: &[f32], keys: &[Lanes]) -> Lanes {
        // SAFETY: as above.
        unsafe { P::products(query, keys) }
    }

    pub fn shares(&self, scores: &mut [f32]) {
        // SAFETY: as above.
        unsafe { P::shares(scores) }
    }

    pub fn mix(&self, scores: &[Lanes], values: &[Lanes]) -> [f32; HEAD] {
        // SAFETY: as above.
        unsafe { P::mix(scores, values) }
    }
}

/// All steps but `block`. They are the same code for each processor.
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
        unsafe fn products(query: &[f32], keys: &[Lanes]) -> Lanes {
            products(query, keys)
        }
        $(#[$with])*
        unsafe fn shares(scores: &mut [f32]) {
            shares(scores);
        }
        $(#[$with])*
        unsafe fn mix(scores: &[Lanes], values: &[Lanes]) -> [f32; HEAD] {
            mix(scores, values)
        }
    };
}

pub struct Plain;

impl Processor for Plain {
    other_steps!();

    fn is_there() -> bool {
        true
    }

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
pub struct Avx2;

#[cfg(target_arch = "x86_64")]
impl Processor for Avx2 {
    other_steps!(#[target_feature(enable = "avx2")]);

    fn is_there() -> bool {
        std::arch::is_x86_feature_detected!("avx2")
    }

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
            let [first, second] = pairs.as_chunks_mut::<4>().0 else {
                return;
            };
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
        for (rows, out) in wide
            .as_chunks::<4>()
            .0
            .iter()
            .zip(out.as_chunks_mut::<4>().0)
        {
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
pub struct Avx512;

#[cfg(target_arch = "x86_64")]
impl Processor for Avx512 {
    other_steps!(#[target_feature(enable = "avx512f,avx512vl,avx512bw,avx512dq,avx512vnni,avx2")]);

    fn is_there() -> bool {
        use std::arch::is_x86_feature_detected as has;
        has!("avx512f")
            && has!("avx512vl")
            && has!("avx512bw")
            && has!("avx512dq")
            && has!("avx512vnni")
            && has!("avx2")
    }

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
pub struct Dot;

#[cfg(target_arch = "aarch64")]
impl Processor for Dot {
    other_steps!(#[target_feature(enable = "neon,dotprod")]);

    fn is_there() -> bool {
        use std::arch::is_aarch64_feature_detected as has;
        has!("neon") && has!("dotprod")
    }

    #[target_feature(enable = "neon,dotprod")]
    unsafe fn block(rows: [&[[u8; 4]]; ROWS], weights: &[Four]) -> [[i32; COLUMNS]; ROWS] {
        use std::arch::aarch64::{
            vaddq_s32, vdotq_s32, vdupq_n_s32, vld1q_s8, vreinterpretq_s8_s32, vst1q_s32,
        };
        let mut out = [[0; COLUMNS]; ROWS];
        for (rows, out) in rows
            .as_chunks::<4>()
            .0
            .iter()
            .zip(out.as_chunks_mut::<4>().0)
        {
            let mut sums = [[vdupq_n_s32(0); 4]; 4];
            // It has no step for a signed and an unsigned number, so 128 is taken off and added again.
            let mut added = [vdupq_n_s32(0); 4];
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
pub struct Whole {
    pub values: Vec<u8>,
    pub scale: f32,
    /// The one that stands for zero.
    pub zero: i32,
}

impl Whole {
    /// As ONNX's `DynamicQuantizeLinear` says: the range is that of the whole batch.
    #[inline(always)]
    fn set(&mut self, given: &[f32]) {
        let mut low = [0f32; LANES];
        let mut high = [0f32; LANES];
        for chunk in given.as_chunks::<LANES>().0 {
            for at in 0..LANES {
                low[at] = if chunk[at] < low[at] {
                    chunk[at]
                } else {
                    low[at]
                };
                high[at] = if chunk[at] > high[at] {
                    chunk[at]
                } else {
                    high[at]
                };
            }
        }
        let low = low.iter().fold(0f32, |a, b| a.min(*b));
        let high = high.iter().fold(0f32, |a, b| a.max(*b));
        self.scale = if high > low {
            (high - low) / 255.0
        } else {
            1.0
        };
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
pub struct Norm {
    weight: Vec<f32>,
    bias: Vec<f32>,
}

impl Norm {
    pub fn read(weights: &Weights<'_>, name: &str) -> Result<Self, Failed> {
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
pub fn total(values: &[f32], of: impl Fn(f32) -> f32) -> f32 {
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
    y = y * rest + 4.999_999e-1;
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
    near = near * square + std::f32::consts::FRAC_2_SQRT_PI;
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

#[inline(always)]
pub fn real_only(scores: &mut [Lanes], length: usize) {
    scores.as_flattened_mut().as_flattened_mut()[length..].fill(0.0);
}

/// What `query` has in common with each token of a group.
#[inline(always)]
fn products(query: &[f32], keys: &[Lanes]) -> Lanes {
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
fn mix(scores: &[Lanes], values: &[Lanes]) -> [f32; HEAD] {
    let mut sums = [[0f32; LANES]; GROUPS];
    let scores = scores
        .as_flattened()
        .as_flattened()
        .as_chunks::<TOGETHER>()
        .0;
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
    fn exp_and_erf_are_close_to_the_real_ones() {
        for n in -120_000..=0 {
            let x = n as f32 / 4000.0;
            let off = f64::from(exp(x)) / f64::from(x).exp() - 1.0;
            assert!(off.abs() < 3e-7, "exp({x}) is {off} off");
        }
        // To more digits than fit.
        for (x, real) in [
            (0.0, 0.0),
            (0.5, 0.520_499_9),
            (1.0, 0.842_700_8),
            (2.0, 0.995_322_3),
        ] {
            assert!((erf(x) - real).abs() < 3e-7, "{x}");
            assert!((erf(-x) + real).abs() < 3e-7, "{x}");
        }
        assert_eq!(erf(9.0), 1.0);
        // Small changes don't always reach the model's own numbers in the tests, so these have fixed
        // ones too.
        let bits = |of: fn(f32) -> f32, from: i32, to: i32| {
            (from..to).fold(0u64, |all, n| {
                let bits = of(n as f32 / 4000.0).to_bits();
                all.wrapping_mul(0x100_0000_01b3).wrapping_add(bits.into())
            })
        };
        assert_eq!(bits(exp, -120_000, 1), 9_354_160_549_806_711_188);
        assert_eq!(bits(erf, -20_000, 20_000), 13_445_617_506_877_997_592);
    }

    #[test]
    fn whole_numbers_keep_the_range_and_zero() {
        let mut given = vec![0.0; LANES];
        (given[0], given[3]) = (-1.0, 4.1);
        let mut whole = Whole::default();
        whole.set(&given);
        assert_eq!((whole.values[0], whole.values[3], whole.zero), (0, 255, 50));
        assert_eq!(i32::from(whole.values[1]), whole.zero);
    }
}
