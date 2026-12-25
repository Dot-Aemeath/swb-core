//! Turn-macro planning inside one determinized world.
//!
//! `plan` runs a level-synchronous beam search over the decider's actions
//! until the decision passes to the other player (normally: END_TURN has
//! been resolved, including end-of-turn effects and the opponent's draw).
//! Every beam level is scored in one `Evaluator::eval_batch` call, so a GPU
//! evaluator sees whole levels. Selection reserves up to `per_root`
//! descendants per first action before filling the remaining beam slots.
//!
//! `find_lethal` looks for a winning sequence with a depth-first search,
//! transpositions and a node budget. A missed line is inconclusive.

use std::collections::HashSet;

mod beam;
mod lethal;
mod scoring;
use crate::env::*;
pub(super) use beam::reply_scores;
pub use beam::{plan_many, try_plan_many};
pub use lethal::{find_lethal, lethal_bound};
pub(super) use lethal::{lethal_support, paid_evolution};
pub(super) use scoring::{score_pairs_with, validate_policy, win_value};

use super::eval::{terminal_value, EvalPosition, Evaluator};
use super::hash::{public_key, state_key};

pub const NO_ACTION: u16 = u16::MAX;

#[derive(Clone, Debug)]
pub struct PlanCfg {
    pub beam: usize,
    pub per_root: usize,
    pub max_depth: usize,
    pub node_cap: usize,
    /// Only these first actions are expanded at the root (policy prior
    /// Top-K); `None` expands every legal action.
    pub root_only: Option<std::sync::Arc<HashSet<u16>>>,
    /// Completed leaves are first ranked by the beam evaluator; only the best
    /// `leaf_top` of each group (per search, and per first action when
    /// `leaf_by_first`) get `eval_leaves`, the rest are dropped. Terminal
    /// leaves are always kept. 0 sends every leaf to `eval_leaves`.
    pub leaf_top: usize,
    pub leaf_by_first: bool,
    /// Per-layer policy prior Top-K inside a turn (0 = disabled, expand all legal actions).
    /// When > 0 and the evaluator supports `policy_batch`, each frontier node expands only
    /// its top `step_prior_k` legal actions (plus END_TURN when legal).
    pub step_prior_k: usize,
}

impl Default for PlanCfg {
    fn default() -> Self {
        PlanCfg {
            beam: 24,
            per_root: 2,
            max_depth: 40,
            node_cap: 20_000,
            root_only: None,
            leaf_top: 0,
            leaf_by_first: true,
            step_prior_k: 0,
        }
    }
}

/// A failure in a sampled world invalidates the decision as a whole. The
/// error can cross public interfaces without exposing hidden cards or RNG.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchFailure {
    pub turn: i64,
    pub action: Option<u16>,
    pub issue: SearchIssue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchIssue {
    InvalidWorld,
    Mask,
    NoLegalAction,
    RejectedLegalAction,
    MissingOrNonFiniteValue,
    InvalidPolicyLength,
    NonFiniteLogit,
    InvalidWinValue,
    InvalidReplyWeight,
    NonFiniteScore,
    Cancelled,
}

impl SearchFailure {
    pub(super) fn at(env: &Env, issue: SearchIssue) -> Self {
        Self { turn: env.core.turn(), action: None, issue }
    }
    fn step(turn: i64, action: u16) -> Self {
        Self { turn, action: Some(action), issue: SearchIssue::RejectedLegalAction }
    }
}
impl std::fmt::Display for SearchFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "search failed on turn {}", self.turn)?;
        if let Some(a) = self.action {
            write!(f, " at action {a}")?;
        }
        write!(f, " ({:?})", self.issue)
    }
}
impl std::error::Error for SearchFailure {}

#[derive(Default, Clone, Debug)]
pub struct Stats {
    pub expanded: u64,
    pub evaluated: u64,
    pub eval_calls: u64,
    pub leaves: u64,
    pub errors: u64,
    pub first_error: Option<SearchFailure>,
    pub lethal_nodes: u64,
    pub lethal_skipped: u64,
}

impl Stats {
    pub(super) fn record(&mut self, error: SearchFailure) {
        self.errors += 1;
        self.first_error.get_or_insert(error);
    }

    pub fn add(&mut self, o: &Stats) {
        self.expanded += o.expanded;
        self.evaluated += o.evaluated;
        self.eval_calls += o.eval_calls;
        self.leaves += o.leaves;
        self.errors += o.errors;
        self.first_error = self.first_error.or(o.first_error);
        self.lethal_nodes += o.lethal_nodes;
        self.lethal_skipped += o.lethal_skipped;
    }
}

pub struct Leaf {
    pub env: Env,
    pub first: u16,
    pub seq: Vec<u16>,
    pub value: f32,
}

pub fn legal(env: &mut Env) -> Vec<u16> {
    try_legal(env).unwrap_or_default()
}

pub(super) fn try_legal(env: &mut Env) -> Result<Vec<u16>, crate::engine::EngineError> {
    let mask = env.action_mask()?;
    Ok(mask.iter().enumerate().filter(|(_, &b)| b).map(|(i, _)| i as u16).collect())
}

/// Nonterminal search nodes must have at least one legal continuation.
fn actions(env: &mut Env) -> Result<Vec<u16>, SearchFailure> {
    let acts = try_legal(env).map_err(|_| SearchFailure::at(env, SearchIssue::Mask))?;
    if acts.is_empty() {
        return Err(SearchFailure::at(env, SearchIssue::NoLegalAction));
    }
    Ok(acts)
}

#[inline]
pub fn done(env: &Env, me: i64) -> bool {
    env.core.terminated() || env.truncated || env.decision_player() != me
}

/// Beam search over `me`'s actions from `root`; returns completed leaves
/// (decision passed to the other player, or game over) with values for `me`.
pub fn plan(root: &Env, me: i64, ev: &dyn Evaluator, cfg: &PlanCfg, stats: &mut Stats) -> Vec<Leaf> {
    plan_many(&[(root, me)], ev, cfg, None, &HashSet::new(), stats).pop().unwrap_or_default()
}
