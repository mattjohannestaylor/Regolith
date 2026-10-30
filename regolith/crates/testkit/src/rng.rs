//! A small deterministic random number generator (SplitMix64).
//!
//! Fixtures must be reproducible from a seed on every machine and for every toolchain version
//! (section 5.12). A library generator can change its output between releases, so the testkit owns
//! its generator. The algorithm and its first outputs are pinned by tests below.

use crate::hash::fnv1a64;

/// Seed used when the caller does not choose one. The bytes spell "REGOLITH".
pub const DEFAULT_SEED: u64 = 0x5245_474F_4C49_5448;

/// Deterministic generator. Cloning copies the stream position.
#[derive(Clone, Debug)]
pub struct Rng {
    state: u64,
}

impl Rng {
    /// A generator that starts from `seed`.
    pub fn new(seed: u64) -> Self {
        Rng { state: seed }
    }

    /// An independent stream for one named purpose, so two fixtures made from the same seed do not
    /// share random numbers (changing one fixture then never changes another).
    pub fn derive(seed: u64, label: &str) -> Self {
        Rng::new(fnv1a64(label.as_bytes()) ^ seed)
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A value in `0..n`. Returns 0 when `n` is 0.
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            return 0;
        }
        let wide = u128::from(self.next_u64()) * u128::from(n);
        (wide >> 64) as u64
    }

    /// A value in `0..len`, for indexing. Returns 0 when `len` is 0.
    pub fn index(&mut self, len: usize) -> usize {
        self.below(len as u64) as usize
    }

    /// A value in `lo..=hi`. `lo` must not exceed `hi`.
    pub fn range_inclusive(&mut self, lo: usize, hi: usize) -> usize {
        assert!(lo <= hi, "range_inclusive: lo {lo} is greater than hi {hi}");
        lo + self.below((hi - lo + 1) as u64) as usize
    }

    /// True with probability `num / den`.
    pub fn chance(&mut self, num: u64, den: u64) -> bool {
        self.below(den) < num
    }

    /// One element of a non-empty slice.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        assert!(!items.is_empty(), "pick: empty slice");
        &items[self.index(items.len())]
    }

    /// Shuffle a slice in place (Fisher-Yates).
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.index(i + 1);
            items.swap(i, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitmix64_matches_reference_outputs_for_seed_zero() {
        let mut r = Rng::new(0);
        assert_eq!(r.next_u64(), 0xe220_a839_7b1d_cdaf);
        assert_eq!(r.next_u64(), 0x6e78_9e6a_a1b9_65f4);
        assert_eq!(r.next_u64(), 0x06c4_5d18_8009_454f);
    }

    #[test]
    fn splitmix64_matches_reference_outputs_for_seed_one() {
        let mut r = Rng::new(1);
        assert_eq!(r.next_u64(), 0x910a_2dec_8902_5cc1);
        assert_eq!(r.next_u64(), 0xbeeb_8da1_658e_ec67);
        assert_eq!(r.next_u64(), 0xf893_a2ee_fb32_555e);
    }

    #[test]
    fn derive_is_pinned_and_depends_on_label_and_seed() {
        let mut r = Rng::derive(42, "notes");
        assert_eq!(r.next_u64(), 0x3ca2_e03e_d52c_76b8);
        assert_ne!(
            Rng::derive(42, "notes").next_u64(),
            Rng::derive(42, "other").next_u64()
        );
        assert_ne!(
            Rng::derive(42, "notes").next_u64(),
            Rng::derive(43, "notes").next_u64()
        );
    }

    #[test]
    fn below_uses_the_high_bits() {
        // First output for seed 0 is 0xe220a8397b1dcdaf; (that * 100) >> 64 is 88.
        assert_eq!(Rng::new(0).below(100), 88);
        assert_eq!(Rng::new(0).below(0), 0);
    }

    #[test]
    fn range_inclusive_stays_inside_its_bounds() {
        let mut r = Rng::new(7);
        for _ in 0..10_000 {
            let v = r.range_inclusive(3, 9);
            assert!((3..=9).contains(&v));
        }
        assert_eq!(r.range_inclusive(5, 5), 5);
    }

    #[test]
    fn shuffle_is_a_deterministic_permutation() {
        let mut a: Vec<u32> = (0..50).collect();
        let mut b = a.clone();
        Rng::new(9).shuffle(&mut a);
        Rng::new(9).shuffle(&mut b);
        assert_eq!(a, b);
        let mut sorted = a.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..50).collect::<Vec<u32>>());
        assert_ne!(a, (0..50).collect::<Vec<u32>>());
    }

    #[test]
    fn same_seed_gives_same_stream() {
        let mut a = Rng::new(DEFAULT_SEED);
        let mut b = Rng::new(DEFAULT_SEED);
        for _ in 0..1000 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }
}
