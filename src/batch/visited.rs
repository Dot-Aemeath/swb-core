//! Hash the complete public observation and the offered actions for loop suppression.
const XXH64_P1: u64 = 0x9e3779b185ebca87;
const XXH64_P2: u64 = 0xc2b2ae3d27d4eb4f;
const XXH64_P3: u64 = 0x165667b19e3779f9;
const XXH64_P4: u64 = 0x85ebca77c2b2ae63;
const XXH64_P5: u64 = 0x27d4eb2f165667c5;

#[inline]
pub(super) fn xxh64_round(acc: u64, input: u64) -> u64 {
    acc.wrapping_add(input.wrapping_mul(XXH64_P2)).rotate_left(31).wrapping_mul(XXH64_P1)
}

#[inline]
fn xxh64_merge_round(acc: u64, val: u64) -> u64 {
    (acc ^ xxh64_round(0, val)).wrapping_mul(XXH64_P1).wrapping_add(XXH64_P4)
}

#[inline]
fn u64le(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(bytes[..8].try_into().unwrap())
}

/// XXH64 over the observation bytes. The anti-loop table only needs a stable
/// state key; unlike byte-at-a-time FNV this processes the mostly-zero
/// observation in four parallel 64-bit lanes.
pub(super) fn obs_hash(bytes: &[u8]) -> u64 {
    let len = bytes.len() as u64;
    let mut h;
    let mut rest = bytes;
    if bytes.len() >= 32 {
        let mut v1 = XXH64_P1.wrapping_add(XXH64_P2);
        let mut v2 = XXH64_P2;
        let mut v3 = 0;
        let mut v4 = 0u64.wrapping_sub(XXH64_P1);
        let mut chunks = bytes.chunks_exact(32);
        for c in &mut chunks {
            v1 = xxh64_round(v1, u64le(&c[0..]));
            v2 = xxh64_round(v2, u64le(&c[8..]));
            v3 = xxh64_round(v3, u64le(&c[16..]));
            v4 = xxh64_round(v4, u64le(&c[24..]));
        }
        h = v1
            .rotate_left(1)
            .wrapping_add(v2.rotate_left(7))
            .wrapping_add(v3.rotate_left(12))
            .wrapping_add(v4.rotate_left(18));
        h = xxh64_merge_round(h, v1);
        h = xxh64_merge_round(h, v2);
        h = xxh64_merge_round(h, v3);
        h = xxh64_merge_round(h, v4);
        rest = chunks.remainder();
    } else {
        h = XXH64_P5;
    }
    h = h.wrapping_add(len);
    while rest.len() >= 8 {
        h ^= xxh64_round(0, u64le(rest));
        h = h.rotate_left(27).wrapping_mul(XXH64_P1).wrapping_add(XXH64_P4);
        rest = &rest[8..];
    }
    if rest.len() >= 4 {
        h ^= (u32::from_le_bytes(rest[..4].try_into().unwrap()) as u64).wrapping_mul(XXH64_P1);
        h = h.rotate_left(23).wrapping_mul(XXH64_P2).wrapping_add(XXH64_P3);
        rest = &rest[4..];
    }
    for &b in rest {
        h ^= (b as u64).wrapping_mul(XXH64_P5);
        h = h.rotate_left(11).wrapping_mul(XXH64_P1);
    }
    h ^= h >> 33;
    h = h.wrapping_mul(XXH64_P2);
    h ^= h >> 29;
    h = h.wrapping_mul(XXH64_P3);
    h ^ (h >> 32)
}

#[inline]
pub(super) fn bit_get(bits: &[u64; 2], idx: usize) -> bool {
    if idx < 64 {
        (bits[0] >> idx) & 1 != 0
    } else if idx < 128 {
        (bits[1] >> (idx - 64)) & 1 != 0
    } else {
        false
    }
}

#[inline]
pub(super) fn bit_set(bits: &mut [u64; 2], idx: usize) {
    if idx < 64 {
        bits[0] |= 1u64 << idx;
    } else if idx < 128 {
        bits[1] |= 1u64 << (idx - 64);
    }
}

#[cfg(test)]
mod obs_hash_tests {
    #[test]
    fn xxh64_empty_vector_and_zero_run_sensitivity() {
        assert_eq!(super::obs_hash(b""), 0xef46db3751d8e999);
        let mut a = vec![0u8; 1024];
        let mut b = vec![0u8; 1024];
        b[17] = 1;
        assert_ne!(super::obs_hash(&a), super::obs_hash(&b));
        a[895] = 2;
        b[895] = 2;
        assert_ne!(super::obs_hash(&a), super::obs_hash(&b));
        assert_eq!(super::obs_hash(&a), super::obs_hash(&a.clone()));
    }
}
