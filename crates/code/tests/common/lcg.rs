//! A small deterministic generator, the same numbers on every machine, that
//! the guards' random tests share. A failure names its seed, which makes
//! the same run again. It uses only `std`, and each test file includes it by
//! its path.

#![allow(
    dead_code,
    unreachable_pub,
    reason = "each test file that includes it uses some of it"
)]

/// A small deterministic generator, so a failure names its seed.
pub struct Lcg(pub u64);

impl Lcg {
    /// The next number: the high bits of the next state.
    pub fn next(&mut self) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap_or_default()
    }

    /// A number below `limit`, which is not zero.
    pub fn below(&mut self, limit: usize) -> usize {
        self.next() % limit
    }
}
