//! MT19937 bit-exact with CPython 3.12 `random.Random`.
//!
//! Only the integer-seeded path is implemented (`random.seed(int)`), which is
//! what the upstream engine uses. Every helper reproduces the exact number of
//! underlying `genrand_uint32` calls that CPython makes.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

const N: usize = 624;
const M: usize = 397;
const MATRIX_A: u32 = 0x9908_b0df;
const UPPER_MASK: u32 = 0x8000_0000;
const LOWER_MASK: u32 = 0x7fff_ffff;

struct MtBlock {
    words: [u32; N],
    digest: AtomicU64,
    digest_ready: AtomicBool,
}

impl Clone for MtBlock {
    fn clone(&self) -> Self {
        Self {
            words: self.words,
            digest: AtomicU64::new(self.digest.load(Ordering::Relaxed)),
            digest_ready: AtomicBool::new(self.digest_ready.load(Ordering::Relaxed)),
        }
    }
}

#[derive(Clone)]
pub struct Mt19937 {
    // Each branch advances its own cursor. The 624 words are shared
    // until a twist, reseed or explicit state restoration.
    mt: Arc<MtBlock>,
    index: usize,
}

impl std::fmt::Debug for Mt19937 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Mt19937(index={})", self.index)
    }
}

impl Default for Mt19937 {
    fn default() -> Self {
        Self::new(0)
    }
}

const SEED_TABLE: [u32; N] = {
    let mut mt = [0u32; N];
    mt[0] = 19_650_218;
    let mut i = 1usize;
    while i < N {
        let prev = mt[i - 1];
        mt[i] = 1_812_433_253u32.wrapping_mul(prev ^ (prev >> 30)).wrapping_add(i as u32);
        i += 1;
    }
    mt
};

impl Mt19937 {
    pub fn new(seed: u64) -> Self {
        let mut rng = Mt19937 {
            mt: Arc::new(MtBlock { words: [0; N], digest: AtomicU64::new(0), digest_ready: AtomicBool::new(false) }),
            index: N,
        };
        rng.seed(seed);
        rng
    }

    fn init_by_array(&mut self, key: &[u32]) {
        self.index = N;
        let block = Arc::make_mut(&mut self.mt);
        block.digest_ready.store(false, Ordering::Relaxed);
        let mt = &mut block.words;
        mt.copy_from_slice(&SEED_TABLE);
        let mut i = 1usize;
        if key.len() == 1 {
            let k0 = key[0];
            for idx in 1..N {
                let prev = mt[idx - 1];
                mt[idx] = (mt[idx] ^ (prev ^ (prev >> 30)).wrapping_mul(1_664_525)).wrapping_add(k0);
            }
            mt[0] = mt[N - 1];
            let prev = mt[0];
            mt[1] = (mt[1] ^ (prev ^ (prev >> 30)).wrapping_mul(1_664_525)).wrapping_add(k0);
            i = 2;
        } else if key.len() == 2 {
            let k0 = key[0];
            let k1 = key[1].wrapping_add(1);
            let mut j = 0usize;
            for _ in 0..N {
                let prev = mt[i - 1];
                let kv = if j == 0 { k0 } else { k1 };
                mt[i] = (mt[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1_664_525)).wrapping_add(kv);
                i += 1;
                j ^= 1;
                if i >= N {
                    mt[0] = mt[N - 1];
                    i = 1;
                }
            }
        } else {
            let mut j = 0usize;
            let mut k = N.max(key.len());
            while k > 0 {
                let prev = mt[i - 1];
                mt[i] = (mt[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1_664_525)).wrapping_add(key[j]).wrapping_add(j as u32);
                i += 1;
                j += 1;
                if i >= N {
                    mt[0] = mt[N - 1];
                    i = 1;
                }
                if j >= key.len() {
                    j = 0;
                }
                k -= 1;
            }
        }
        let mut k = N - 1;
        while k > 0 {
            let prev = mt[i - 1];
            mt[i] = (mt[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1_566_083_941)).wrapping_sub(i as u32);
            i += 1;
            if i >= N {
                mt[0] = mt[N - 1];
                i = 1;
            }
            k -= 1;
        }
        mt[0] = 0x8000_0000;
    }

    /// `random.seed(n)` for a non-negative integer `n`.
    pub fn seed(&mut self, seed: u64) {
        let key = [seed as u32, (seed >> 32) as u32];
        self.init_by_array(&key[..if key[1] == 0 { 1 } else { 2 }]);
    }

    /// `random.seed(n)` for an arbitrary-precision integer given as
    /// little-endian 32-bit words of `abs(n)`.
    pub fn seed_words(&mut self, words: &[u32]) {
        let key = words.iter().rposition(|&v| v != 0).map_or(&[0][..], |end| &words[..=end]);
        self.init_by_array(key);
    }

    #[cold]
    #[inline(never)]
    fn generate(&mut self) {
        let mag01 = [0u32, MATRIX_A];
        let block = Arc::make_mut(&mut self.mt);
        block.digest_ready.store(false, Ordering::Relaxed);
        let mt = &mut block.words;
        let mut kk = 0;
        while kk < N - M {
            let y = (mt[kk] & UPPER_MASK) | (mt[kk + 1] & LOWER_MASK);
            mt[kk] = mt[kk + M] ^ (y >> 1) ^ mag01[(y & 1) as usize];
            kk += 1;
        }
        while kk < N - 1 {
            let y = (mt[kk] & UPPER_MASK) | (mt[kk + 1] & LOWER_MASK);
            mt[kk] = mt[kk + M - N] ^ (y >> 1) ^ mag01[(y & 1) as usize];
            kk += 1;
        }
        let y = (mt[N - 1] & UPPER_MASK) | (mt[0] & LOWER_MASK);
        mt[N - 1] = mt[M - 1] ^ (y >> 1) ^ mag01[(y & 1) as usize];
        self.index = 0;
    }

    #[inline]
    pub fn genrand_uint32(&mut self) -> u32 {
        if self.index >= N {
            self.generate();
        }
        let mut y = self.mt.words[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    /// `getrandbits(k)` for `0 <= k <= 64`.
    #[inline]
    pub fn getrandbits(&mut self, k: u32) -> u64 {
        if k == 0 {
            return 0;
        }
        if k <= 32 {
            return (self.genrand_uint32() >> (32 - k)) as u64;
        }
        assert!(k <= 64, "getrandbits > 64 bits not supported");
        let low = self.genrand_uint32() as u64;
        let rest = k - 32;
        let high = (self.genrand_uint32() >> (32 - rest)) as u64;
        low | (high << 32)
    }

    /// `_randbelow_with_getrandbits(n)`; `n == 0` returns 0 like CPython.
    #[inline]
    pub fn randbelow(&mut self, n: u64) -> u64 {
        if n == 0 {
            return 0;
        }
        let k = 64 - n.leading_zeros();
        let mut r = self.getrandbits(k);
        while r >= n {
            r = self.getrandbits(k);
        }
        r
    }

    /// `randrange(stop)` (stop > 0).
    pub fn randrange(&mut self, stop: i64) -> i64 {
        assert!(stop > 0, "empty range for randrange()");
        self.randbelow(stop as u64) as i64
    }

    /// `randrange(start, stop)` with step 1.
    pub fn randrange2(&mut self, start: i64, stop: i64) -> i64 {
        let width = stop - start;
        assert!(width > 0, "empty range in randrange");
        start + self.randbelow(width as u64) as i64
    }

    /// `randint(a, b)` == `randrange(a, b + 1)`.
    pub fn randint(&mut self, a: i64, b: i64) -> i64 {
        self.randrange2(a, b + 1)
    }

    /// Index chosen by `choice(seq)` for `len(seq) == len`.
    #[inline]
    pub fn choice_index(&mut self, len: usize) -> usize {
        assert!(len > 0, "Cannot choose from an empty sequence");
        self.randbelow(len as u64) as usize
    }

    pub fn choice<'a, T>(&mut self, seq: &'a [T]) -> &'a T {
        let i = self.choice_index(seq.len());
        &seq[i]
    }

    pub fn shuffle<T>(&mut self, x: &mut [T]) {
        let n = x.len();
        if n < 2 {
            return;
        }
        for i in (1..n).rev() {
            let j = self.randbelow((i + 1) as u64) as usize;
            x.swap(i, j);
        }
    }

    /// Indices chosen by `sample(population, k)` for `len(population) == n`.
    pub fn sample_indices(&mut self, n: usize, k: usize) -> Vec<usize> {
        assert!(k <= n, "Sample larger than population or is negative");
        let mut result = Vec::with_capacity(k);
        let mut setsize: usize = 21;
        if k > 5 {
            let exp = ((k as f64 * 3.0).ln() / 4f64.ln()).ceil() as u32;
            setsize += 4usize.pow(exp);
        }
        if n <= setsize {
            let mut pool: Vec<usize> = (0..n).collect();
            for i in 0..k {
                let j = self.randbelow((n - i) as u64) as usize;
                result.push(pool[j]);
                pool[j] = pool[n - i - 1];
            }
        } else {
            let mut selected: Vec<usize> = Vec::with_capacity(k);
            for _ in 0..k {
                let mut j = self.randbelow(n as u64) as usize;
                while selected.contains(&j) {
                    j = self.randbelow(n as u64) as usize;
                }
                selected.push(j);
                result.push(j);
            }
        }
        result
    }

    pub fn sample<T: Clone>(&mut self, population: &[T], k: usize) -> Vec<T> {
        self.sample_indices(population.len(), k).into_iter().map(|i| population[i].clone()).collect()
    }

    /// `random()` in [0, 1).
    pub fn random(&mut self) -> f64 {
        let a = (self.genrand_uint32() >> 5) as f64;
        let b = (self.genrand_uint32() >> 6) as f64;
        (a * 67_108_864.0 + b) * (1.0 / 9_007_199_254_740_992.0)
    }

    /// `getstate()[1]`: 624 state words followed by the index.
    pub fn state_words(&self) -> Vec<u64> {
        let mut out: Vec<u64> = self.mt.words.iter().map(|&w| w as u64).collect();
        out.push(self.index as u64);
        out
    }

    pub fn set_state_words(&mut self, words: &[u64]) {
        assert_eq!(words.len(), N + 1);
        let block = Arc::make_mut(&mut self.mt);
        block.digest_ready.store(false, Ordering::Relaxed);
        for (dst, &word) in block.words.iter_mut().zip(words) {
            *dst = word as u32;
        }
        self.index = words[N] as usize;
    }

    #[inline]
    fn block_digest(&self) -> u64 {
        if self.mt.digest_ready.load(Ordering::Acquire) {
            return self.mt.digest.load(Ordering::Relaxed);
        }
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &w in self.mt.words.iter() {
            h ^= w as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        self.mt.digest.store(h, Ordering::Relaxed);
        self.mt.digest_ready.store(true, Ordering::Release);
        h
    }

    /// Cheap 64-bit digest of the full generator state for fast comparisons.
    pub fn digest(&self) -> u64 {
        (self.block_digest() ^ self.index as u64).wrapping_mul(0x0100_0000_01b3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forks_share_only_until_a_block_write() {
        let mut parent = Mt19937::new(0x1_ffff_ffff);
        parent.genrand_uint32();
        let mut child = parent.clone();
        let saved = parent.state_words();
        let digest = parent.digest();
        for _ in 1..N {
            child.genrand_uint32();
        }
        assert!(Arc::ptr_eq(&parent.mt, &child.mt));
        child.genrand_uint32();
        assert!(!Arc::ptr_eq(&parent.mt, &child.mt));
        let mut reference = parent.clone();
        for _ in 0..N {
            reference.genrand_uint32();
        }
        assert_eq!(child.state_words(), reference.state_words());
        let mut other = parent.clone();
        other.seed_words(&[0, 0, 0]);
        assert_eq!(other.state_words(), Mt19937::new(0).state_words());
        let mut restored = parent.clone();
        restored.set_state_words(&child.state_words());
        assert_eq!(restored.digest(), child.digest());
        assert_eq!(parent.state_words(), saved);
        assert_eq!(parent.digest(), digest);
        assert!(std::mem::size_of::<Mt19937>() <= 3 * std::mem::size_of::<u64>());
    }
}
