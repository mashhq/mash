//! Integer-seeded `NumPy` `RandomState` stream: MT19937 and cached polar normals.
//! Algorithm reference: NumPy2.5.5 random/src/{mt19937,legacy} (BSD-3-Clause).
//! Retained upstream notices: `../THIRD_PARTY_NOTICES.txt` (including MT19937).
use super::{Result, Work};

#[expect(
    dead_code,
    reason = "the cached normal serves draws the retired LDA fit consumed; the stream is kept intact for parity"
)]
pub(in super::super) struct RandomState {
    state: [u32; 624],
    position: usize,
    normal: Option<f64>,
}

#[expect(
    dead_code,
    reason = "normal and lda_gamma served the retired LDA fit; kept intact so the shared NumPy stream stays byte-identical to its parity-tested source"
)]
impl RandomState {
    pub fn new(seed: u32) -> Self {
        let mut state = [0; 624];
        state[0] = seed;
        for (index, position) in (1..624).zip(1_u32..624) {
            let previous = state[index - 1];
            state[index] = 1_812_433_253_u32
                .wrapping_mul(previous ^ (previous >> 30))
                .wrapping_add(position);
        }
        Self {
            state,
            position: 624,
            normal: None,
        }
    }

    pub fn integer(&mut self) -> u32 {
        if self.position == 624 {
            // In-place twist: wrapped references intentionally see already-twisted words.
            for index in 0..624 {
                let joined = (self.state[index] & 0x8000_0000)
                    | (self.state[(index + 1) % 624] & 0x7fff_ffff);
                self.state[index] = self.state[(index + 397) % 624]
                    ^ (joined >> 1)
                    ^ if joined & 1 == 0 { 0 } else { 0x9908_b0df };
            }
            self.position = 0;
        }
        let mut value = self.state[self.position];
        self.position += 1;
        value ^= value >> 11;
        value ^= (value << 7) & 0x9d2c_5680;
        value ^= (value << 15) & 0xefc6_0000;
        value ^ (value >> 18)
    }

    pub(in super::super) fn uniform(&mut self) -> f64 {
        let high = f64::from(self.integer() >> 5);
        let low = f64::from(self.integer() >> 6);
        (high * 67_108_864.0 + low) / 9_007_199_254_740_992.0
    }

    pub fn normal(&mut self, work: &Work<'_>) -> Result<f64> {
        work.check()?;
        if let Some(value) = self.normal.take() {
            return Ok(value);
        }
        loop {
            work.check()?;
            let first = 2.0 * self.uniform() - 1.0;
            let second = 2.0 * self.uniform() - 1.0;
            let radius = first * first + second * second;
            if radius >= 1.0 || radius == 0.0 {
                continue;
            }
            let scale = (-2.0 * radius.ln() / radius).sqrt();
            self.normal = Some(first * scale);
            return Ok(second * scale);
        }
    }

    /// The concrete gamma(100, 0.01) initialization used by sklearn batch LDA.
    /// Preserve `NumPy`'s legacy rejection/draw order, including cached normals.
    pub fn lda_gamma(&mut self, work: &Work<'_>) -> Result<f64> {
        let offset = 100.0 - 1.0 / 3.0;
        let scale = 1.0 / (9.0_f64 * offset).sqrt();
        loop {
            work.check()?;
            let normal = self.normal(work)?;
            let candidate = 1.0 + scale * normal;
            if candidate <= 0.0 {
                continue;
            }
            let candidate = candidate * candidate * candidate;
            let uniform = self.uniform();
            if uniform < 1.0 - 0.0331 * (normal * normal) * (normal * normal)
                || uniform.ln()
                    < 0.5 * normal * normal + offset * (1.0 - candidate + candidate.ln())
            {
                return Ok(0.01 * (offset * candidate));
            }
        }
    }
}
