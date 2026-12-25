//! Batch execution with borrowed outputs and deterministic per-slot resets.
//! No pointer addresses cross the worker boundary.
#![forbid(unsafe_code)]
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use crate::bundle::Card;
use crate::engine::EngineError;
use crate::env::{Env, ACTION_SIZE};
use crate::obs::{self, OBS_SIZE, OBS_V3_SIZE, ORACLE_OBS_SIZE};
use crate::obs_v4::{self, ObsV4Unknown, OBS_V4_SIZE, ORACLE_V4_SIZE};
use crate::state::Phase;

mod buffers;
mod pool;
mod visited;
pub use buffers::{Bufs, Layout, ObsFormat, OracleFormat, Step};
pub use pool::{DeckPair, Pool};
use visited::{bit_get, bit_set, obs_hash, xxh64_round};

/// `visited` keys are already full-width XXH64 state hashes; hashing them a
/// second time with SipHash is pure overhead in the step hot loop.
#[derive(Default)]
struct IdentityHasher(u64);

impl Hasher for IdentityHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = self.0.rotate_left(8) ^ b as u64;
        }
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = i;
    }
}

type VisitedMap = HashMap<u64, [u64; 2], BuildHasherDefault<IdentityHasher>>;

const INLINE_VISITED: usize = 8;

/// Small inline table for per-turn anti-loop states, spilling to a HashMap
/// only on unusually long turns (>8 distinct states). Zero heap allocation on
/// common turns.
struct VisitedTable {
    inline: [(u64, [u64; 2]); INLINE_VISITED],
    len: u8,
    overflow: Option<VisitedMap>,
}

impl Default for VisitedTable {
    fn default() -> Self {
        Self { inline: [(0, [0; 2]); INLINE_VISITED], len: 0, overflow: None }
    }
}

impl VisitedTable {
    #[inline]
    fn clear(&mut self) {
        self.len = 0;
        if let Some(map) = &mut self.overflow {
            map.clear();
        }
    }

    #[inline]
    fn get(&self, key: u64) -> Option<&[u64; 2]> {
        for &(k, ref v) in &self.inline[..self.len as usize] {
            if k == key {
                return Some(v);
            }
        }
        self.overflow.as_ref().and_then(|m| m.get(&key))
    }

    #[inline]
    fn record(&mut self, key: u64, act: usize) {
        let n = self.len as usize;
        for &mut (k, ref mut v) in &mut self.inline[..n] {
            if k == key {
                bit_set(v, act);
                return;
            }
        }
        if n < INLINE_VISITED {
            let mut bits = [0u64; 2];
            bit_set(&mut bits, act);
            self.inline[n] = (key, bits);
            self.len = (n + 1) as u8;
            return;
        }
        let map = self.overflow.get_or_insert_with(VisitedMap::default);
        bit_set(map.entry(key).or_default(), act);
    }
}

pub struct Slot {
    pub env: Env,
    pub seed: u64,
    pub episodes: u64,
    pub error: u8,
    /// Result of the last step, retained across the automatic reset.
    pub last_truncated: bool,
    /// Clock after resolving a terminal action, before automatic reset.
    pub terminal_turn: Option<i64>,
    pub turn_key: (i64, i64, i64),
    /// A failed reset/encoder may leave an unfinished game. No further
    /// steps are accepted for this row until reset or reconfiguration.
    needs_reset: bool,
    visited: VisitedTable,
    pub last_hash: u64,
}

impl Slot {
    pub fn new(env: Env, seed: u64) -> Self {
        Slot {
            env,
            seed,
            episodes: 0,
            error: 0,
            last_truncated: false,
            terminal_turn: None,
            turn_key: (-1, -1, -1),
            needs_reset: false,
            visited: VisitedTable::default(),
            last_hash: 0,
        }
    }

    pub fn is_quarantined(&self) -> bool {
        self.needs_reset
    }

    fn clear_turn_mem(&mut self) {
        self.turn_key = (-1, -1, -1);
        self.visited.clear();
        self.last_hash = 0;
    }

    fn replace(&mut self, env: Env, seed: u64) {
        self.env = env;
        self.seed = seed;
        self.needs_reset = false;
        self.error = 0;
        self.last_truncated = false;
        self.terminal_turn = None;
        self.clear_turn_mem();
    }

    fn advance(
        &mut self,
        act: i64,
        reward: &mut f32,
        done: &mut u8,
        anti_loop: bool,
        stride: u64,
    ) -> Result<(), EngineError> {
        *reward = 0.0;
        *done = 0;
        if anti_loop && self.last_hash != 0 && act >= 0 {
            self.visited.record(self.last_hash, act as usize);
        }
        let action = usize::try_from(act).unwrap_or(ACTION_SIZE);
        let finished = match self.env.step(action) {
            Ok(out) => {
                *reward = out.reward;
                self.error = 0;
                self.last_truncated = out.truncated;
                self.terminal_turn = out.terminated.then(|| self.env.core.turn());
                out.terminated || out.truncated
            }
            Err(e) => {
                self.error = err_code(&e);
                true
            }
        };
        if finished {
            *done = 1;
            self.episodes += 1;
            self.seed = self.seed.wrapping_add(stride);
            self.clear_turn_mem();
            self.env.reset(self.seed)?;
        }
        Ok(())
    }
}

pub fn err_code(e: &EngineError) -> u8 {
    match e {
        EngineError::Illegal(_) => 1,
        EngineError::Unsupported(_) => 2,
        _ => 3,
    }
}

fn write_obs_mask(
    s: &mut Slot,
    b: &Layout<'_>,
    obs_out: &mut [u8],
    oracle_out: Option<&mut [u8]>,
    mask_out: &mut [u8],
) -> Result<(), EngineError> {
    let legal_cnt = {
        let m = s.env.action_mask_ref()?;
        let mut cnt = 0usize;
        for (o, &bit) in mask_out.iter_mut().zip(m.iter()) {
            let v = bit as u8;
            *o = v;
            cnt += v as usize;
        }
        cnt
    };
    let dp = s.env.decision_player();
    let enc_res: Result<(), EngineError> = match b.obs_format {
        ObsFormat::V2 => obs::encode_with_page(&s.env.core, dp, s.env.graveyard_page, obs_out),
        ObsFormat::V3 => obs::encode_v3_with_page(&s.env.core, dp, s.env.graveyard_page, obs_out),
        ObsFormat::V4 => {
            let fallback;
            let unknown = if let Some(u) = b.v4_unknown.or(s.env.v4_unknown.as_ref()) {
                u
            } else {
                fallback = ObsV4Unknown { format_id: b.format_id, ..ObsV4Unknown::default() };
                &fallback
            };
            obs_v4::encode_v4_prepared(&s.env, dp, unknown, obs_out)
        }
    };
    enc_res?;
    if let Some(or_buf) = oracle_out {
        let or_res: Result<(), EngineError> = match b.oracle_format {
            OracleFormat::V3 => obs::encode_oracle(&s.env.core, dp, or_buf),
            OracleFormat::V4 => obs_v4::encode_oracle_v4(&s.env.core, dp, false, or_buf),
            OracleFormat::None => Ok(()),
        };
        or_res?;
    }
    if b.anti_loop && s.env.core.state.phase() != Phase::Mulligan {
        let tk = (s.env.core.turn(), s.env.core.state.active_player(), dp);
        if s.turn_key != tk {
            s.turn_key = tk;
            s.visited.clear();
        }
        // The same V2 prefix can describe different V3 fusion
        // sources, materials or selected options. Use the public
        // decision as presented, before clearing any tried bits.
        let h = xxh64_round(obs_hash(obs_out), obs_hash(mask_out));
        s.last_hash = h;
        if let Some(tried) = s.visited.get(h) {
            let remaining = mask_out.iter().enumerate().filter(|&(a, &legal)| legal != 0 && !bit_get(tried, a)).count();
            if remaining > 0 && remaining < legal_cnt {
                for (a, bit) in mask_out.iter_mut().enumerate() {
                    if bit_get(tried, a) {
                        *bit = 0;
                    }
                }
            }
        }
    } else {
        s.last_hash = 0;
    }
    Ok(())
}

#[cfg(test)]
mod decision_tests;
#[cfg(test)]
mod pool_tests;
