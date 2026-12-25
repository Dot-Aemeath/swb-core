//! Batched M1 search. Prepare public worlds, choose action prefixes,
//! evaluate them and optionally promote finalists for more samples.
//! All policy I/O is owned by the caller. No Python runtime is required.
use std::collections::{BTreeMap, HashMap, HashSet};

use rayon::prelude::*;

use crate::env::{
    Env, ACTION_SIZE, ATTACK_OFFSET, END_TURN, EVOLVE_OFFSET, MAX_HAND, MAX_SPECIAL_MODES, MODE_PLAY_OFFSET, PLAY_OFFSET,
    TARGETS_PER_ATTACKER,
};
use crate::state::{BoardCard, ChoiceKind};

use super::continuations::winning_paths;
use super::determinize::{determinize, Belief};
use super::eval::{terminal_value, EvalPosition};
use super::hash::public_key;
use super::plan::{find_lethal, lethal_support, paid_evolution, Stats};
use super::rng::Rng;
mod candidates;
mod combo;
mod policy;
mod ranking;
mod root;
mod sequencing;
mod stage;

use policy::Policy;
pub use policy::{PolicyBatch, PolicyLayout, Predictions, RolloutPolicy};
use ranking::{Contest, Decision};
use root::Root;
use stage::RolloutSlot;
#[derive(Clone, Debug)]
pub struct M1Cfg {
    pub worlds: usize,
    pub top_k: usize,
    pub horizon: i64,
    pub max_steps: usize,
    pub prior_coef: f32,
    pub skip_prob: f32,
    pub rollout_temp: f32,
    pub lethal_budget: usize,
    pub blend_prev: f32,
    pub min_cand_prob: f32,
    /// Stage-1 worlds for 2-stage Sequential Halving (0 = disabled / single-stage).
    pub stage1_worlds: usize,
    /// Minimum number of finalists promoted to Stage 2.
    pub stage2_keep: usize,
    /// Also promote #3 if within `close_margin` of #1 after Stage 1.
    pub close_margin: f32,
    /// Optional early-exit margin after Stage 1 (0.0 = disabled).
    pub early_margin: f32,
    /// Non-terminal leaf potential per net Evolution Point (`evo_me - evo_opp`).
    pub evo_val: f32,
    /// Non-terminal leaf potential per net Super-Evolution Point (`sevo_me - sevo_opp`).
    pub sevo_val: f32,
    /// Exclude candidates eliminated after stage one from training labels.
    pub finalists_only: bool,
    /// Allow up to four verified sequences that first play one or two cards
    /// to meet a visible combo threshold. Off for existing policy runs.
    pub combo_prefixes: bool,
}

impl Default for M1Cfg {
    fn default() -> Self {
        M1Cfg {
            worlds: 8,
            top_k: 5,
            horizon: 3,
            max_steps: 56,
            prior_coef: 0.10,
            skip_prob: 0.97,
            rollout_temp: 0.15,
            lethal_budget: 1000,
            blend_prev: 0.25,
            min_cand_prob: 0.01,
            stage1_worlds: 3,
            stage2_keep: 2,
            close_margin: 0.08,
            early_margin: 0.0,
            evo_val: 0.18,
            sevo_val: 0.22,
            finalists_only: false,
            combo_prefixes: false,
        }
    }
}

impl M1Cfg {
    pub fn validate(&self) -> Result<(), String> {
        if self.top_k == 0 {
            return Err("top_k must be positive".into());
        }
        for (name, value) in [
            ("prior_coef", self.prior_coef),
            ("skip_prob", self.skip_prob),
            ("rollout_temp", self.rollout_temp),
            ("blend_prev", self.blend_prev),
            ("min_cand_prob", self.min_cand_prob),
            ("close_margin", self.close_margin),
            ("early_margin", self.early_margin),
            ("evo_val", self.evo_val),
            ("sevo_val", self.sevo_val),
        ] {
            if !value.is_finite() {
                return Err(format!("{name} must be finite"));
            }
        }
        if !(0.0..=1.0).contains(&self.blend_prev) {
            return Err("blend_prev must be in [0, 1]".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct M1Result {
    pub action: u16,
    /// (action, mean_q, score_with_prior, log_prob)
    pub candidates: Vec<(u16, f32, f32, f32)>,
    /// Worlds won by the best verified line starting with the selected action.
    pub lethal_worlds: usize,
    pub worlds: usize,
    pub skipped: bool,
    pub rollout_steps: u64,
    pub gpu_rows: u64,
}

#[inline]
fn is_face_attack(a: u16) -> Option<usize> {
    let au = a as usize;
    if (ATTACK_OFFSET..EVOLVE_OFFSET).contains(&au) {
        let rel = au - ATTACK_OFFSET;
        if rel.is_multiple_of(TARGETS_PER_ATTACKER) {
            return Some(rel / TARGETS_PER_ATTACKER);
        }
    }
    None
}

#[inline]
fn play_hand_slot(a: u16) -> Option<usize> {
    let au = a as usize;
    if (PLAY_OFFSET..PLAY_OFFSET + MAX_HAND).contains(&au) {
        return Some(au - PLAY_OFFSET);
    }
    if (MODE_PLAY_OFFSET..MODE_PLAY_OFFSET + MAX_HAND * MAX_SPECIAL_MODES).contains(&au) {
        return Some((au - MODE_PLAY_OFFSET) / MAX_SPECIAL_MODES);
    }
    None
}

fn sorted_face_attacks(env: &Env, acts: &[u16]) -> Vec<u16> {
    let board = &env.core.p(0).board;
    let mut fa: Vec<(i64, u16)> = acts
        .iter()
        .filter_map(|&a| {
            let slot = is_face_attack(a)?;
            let atk = match board.get(slot) {
                Some(BoardCard::Unit(u)) => u.attack,
                _ => 0,
            };
            Some((atk, a))
        })
        .collect();
    fa.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(&y.1)));
    fa.into_iter().map(|(_, a)| a).collect()
}

#[inline]
fn apply_evo_potential(v_raw: f32, env: &Env, root_evo_diff: i64, root_sevo_diff: i64, cfg: &M1Cfg) -> f32 {
    if cfg.evo_val == 0.0 && cfg.sevo_val == 0.0 {
        return v_raw;
    }
    let p0 = env.core.p(0);
    let p1 = env.core.p(1);
    let cur_e = p0.evolution_points - p1.evolution_points;
    let cur_s = p0.super_evolution_points - p1.super_evolution_points;
    let de = (cur_e - root_evo_diff) as f32;
    let ds = (cur_s - root_sevo_diff) as f32;
    if de == 0.0 && ds == 0.0 {
        return v_raw;
    }
    let z = v_raw.clamp(-0.985, 0.985).atanh();
    // Two individually finite weights can overflow in opposite directions.
    let shift = cfg.evo_val as f64 * de as f64 + cfg.sevo_val as f64 * ds as f64;
    (z as f64 + shift).tanh() as f32
}

fn masked_log_softmax(logits: &[f32], acts: &[u16]) -> Vec<(u16, f32, f32)> {
    let mut max_l = f32::NEG_INFINITY;
    for &a in acts {
        let v = logits[a as usize];
        if v > max_l {
            max_l = v;
        }
    }
    let mut sum_exp = 0.0f64;
    for &a in acts {
        sum_exp += (logits[a as usize] as f64 - max_l as f64).exp();
    }
    // Keep the normalization in shifted coordinates. Adding ln(n) to
    // a large common offset first can round it away even in f64.
    let log_z = sum_exp.ln();
    let mut out: Vec<(u16, f32, f32)> = acts
        .iter()
        .map(|&a| {
            let lp = (logits[a as usize] as f64 - max_l as f64 - log_z).max(f32::MIN as f64) as f32;
            (a, lp, lp.exp())
        })
        .collect();
    out.sort_by(|x, y| y.1.partial_cmp(&x.1).unwrap_or(std::cmp::Ordering::Equal).then(x.0.cmp(&y.0)));
    out
}

fn sample_action(logits: &[f32], acts: &[u16], temp: f32, rng: &mut Rng) -> u16 {
    if acts.len() == 1 {
        return acts[0];
    }
    if temp <= 1e-4 {
        let mut best = acts[0];
        let mut best_v = logits[best as usize];
        for &a in &acts[1..] {
            let v = logits[a as usize];
            if v > best_v {
                best_v = v;
                best = a;
            }
        }
        return best;
    }
    let inv_t = 1.0 / temp as f64;
    let mut max_l = f32::NEG_INFINITY;
    for &a in acts {
        let v = logits[a as usize];
        if v > max_l {
            max_l = v;
        }
    }
    let mut weights = [0.0f64; ACTION_SIZE];
    let n = acts.len();
    for (dst, &a) in weights[..n].iter_mut().zip(acts) {
        *dst = ((logits[a as usize] as f64 - max_l as f64) * inv_t).exp();
    }
    acts[rng.weighted(&weights[..n])]
}

/// A proof records actual step-by-step action indices. A compound
/// proposal can instead refer to the original hand and board throughout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slots {
    PerStep,
    AtRoot,
}

#[derive(Clone)]
struct CandSpec {
    /// Root action returned if this candidate wins.
    root_action: u16,
    /// Action prefix executed at step 0 (length 1 for standard, >=2 for `[face_attacks..., wipe_play]` or `[play, mode_i]`).
    prefix: Vec<u16>,
    slots: Slots,
    /// Actual masked log probability of the first action.
    log_pi: f32,
    /// Search-only priority, which may include the intended follow-up.
    priority: f32,
    /// True if this play is a provably vacuous zero-gain card burn (e.g., 0-target AoE spell on empty board).
    vacuous: bool,
}

impl CandSpec {
    fn score(&self, q: f32, prior_coef: f32) -> f32 {
        let penalty = if self.vacuous { -0.025 } else { 0.0 };
        // A legal near-zero prior can have a log probability at f32::MIN.
        // Keep the score finite even if its weight exceeds one.
        q + prior_score(prior_coef, self.priority) + penalty
    }
}

fn prior_score(coef: f32, lp: f32) -> f32 {
    (coef as f64 * lp as f64).clamp(f32::MIN as f64, f32::MAX as f64) as f32
}

fn decision_actions(env: &mut Env) -> Result<Vec<u16>, String> {
    super::plan::try_legal(env).map_err(|err| format!("M1 mask failed at turn {}: {err}", env.core.turn()))
}

/// Roots must be normalized to the decision maker in seat zero. Use a
/// public belief for play. The policy receives no private environment.
/// Invalid inputs, failed inference and failed legal steps abort the batch.
pub fn m1_search_batch(
    envs_and_seeds: Vec<(Env, u64)>,
    belief: &Belief,
    burst: Option<&HashSet<i64>>,
    backend: &dyn RolloutPolicy,
    cfg: &M1Cfg,
    pool: &rayon::ThreadPool,
) -> Result<Vec<M1Result>, String> {
    if !belief.is_public() {
        return Err("public belief required (arch or pool)".to_owned());
    }
    search_scenarios(envs_and_seeds, belief, burst, backend, cfg, pool)
}

/// Explicit oracle and full-state upper bounds are restricted to synthetic
/// diagnostics. Public batch entry points always check the belief first.
pub(crate) fn search_scenarios(
    envs_and_seeds: Vec<(Env, u64)>,
    belief: &Belief,
    burst: Option<&HashSet<i64>>,
    backend: &dyn RolloutPolicy,
    cfg: &M1Cfg,
    pool: &rayon::ThreadPool,
) -> Result<Vec<M1Result>, String> {
    cfg.validate()?;
    let policy = Policy::new(backend);
    let (mut decisions, mut rows) = root::prepare(envs_and_seeds, belief, burst, &policy, cfg, pool)?;
    let active = decisions.iter().filter(|d| matches!(d, Decision::Search(_))).count().max(1) as u64;
    let mut steps = 0;
    for second in [false, true] {
        let mut slots = vec![];
        for (pi, decision) in decisions.iter_mut().enumerate() {
            if let Decision::Search(root) = decision {
                root.append_stage(second, pi, cfg, &mut slots)?;
            }
        }
        if slots.is_empty() {
            break;
        }
        let (moves, evaluations) = stage::run_rollout_stage(slots, &policy, cfg, pool, &mut decisions)?;
        steps += moves;
        rows += evaluations;
    }
    // Preserve the batch-average workload counters used by the host ABI.
    Ok(decisions
        .into_iter()
        .map(|decision| match decision {
            Decision::Complete(done) => done,
            Decision::Search(root) => root.finish(cfg, steps / active, rows / active),
        })
        .collect())
}
