//! Leaf evaluation. `Evaluator` is the seam for learned value networks:
//! the planner hands it whole batches (one beam level at a time), so a GPU
//! evaluator sees large batches without any change to the search code.

use crate::engine::Engine;
use crate::engine::EngineError;
use crate::env::Env;
use crate::kw::Rt;
use crate::obs::{encode_v3_with_page, encode_with_page, OBS_SIZE, OBS_V3_SIZE};
use crate::obs_v4::{encode_v4_from_engine, ObsV4Unknown, OBS_V4_SIZE};
use crate::state::*;
use crate::types::{EffectKind, EventType, ListenerZone, OpRef, TargetKind, Trigger};

/// A policy and a value request for the same decision must address the
/// same action slots. The page belongs to Env and cannot be read from Engine.
#[derive(Clone, Copy)]
pub struct EvalPosition<'a> {
    pub engine: &'a Engine,
    pub perspective: i64,
    pub page: usize,
    pub unknown: Option<&'a ObsV4Unknown>,
}

impl<'a> EvalPosition<'a> {
    pub fn new(env: &'a Env, perspective: i64) -> Self {
        Self { engine: &env.core, perspective, page: env.graveyard_page, unknown: env.v4_unknown.as_ref() }
    }

    pub fn first_page(engine: &'a Engine, perspective: i64) -> Self {
        Self { engine, perspective, page: 0, unknown: None }
    }

    pub fn encode_policy(self, dst: &mut [u8]) -> Result<(), EngineError> {
        match dst.len() {
            OBS_SIZE => encode_with_page(self.engine, self.perspective, self.page, dst),
            OBS_V3_SIZE => encode_v3_with_page(self.engine, self.perspective, self.page, dst),
            OBS_V4_SIZE => {
                let fallback;
                let unknown = if let Some(overlay) = self.unknown {
                    overlay
                } else {
                    fallback = ObsV4Unknown::default();
                    &fallback
                };
                encode_v4_from_engine(self.engine, self.perspective, self.page, unknown, dst)
            }
            n => Err(EngineError::Illegal(format!("unsupported observation width {n}"))),
        }
    }

    /// Value heads are relative to whoever must respond to this prompt.
    /// Return whether the caller needs to negate the result.
    pub fn encode_value(self, dst: &mut [u8]) -> Result<bool, EngineError> {
        let view = if self.engine.terminated() { self.perspective } else { self.engine.decision_player() };
        Self { perspective: view, ..self }.encode_policy(dst)?;
        Ok(view != self.perspective)
    }
}

/// Value for `perspective`, in the evaluator's own units. Terminal states are
/// scored by the planner (`win_value`), never by the evaluator.
pub trait Evaluator: Sync {
    /// Stop work when the caller can no longer consume any of its results.
    fn cancelled(&self) -> bool {
        false
    }
    /// Ranking inside a turn (every beam level).
    /// Fill every row with a finite prediction. Missing writes invalidate
    /// the whole analysis, including rows already evaluated in other worlds.
    fn eval_batch(&self, items: &[(&Engine, i64)], out: &mut [f32]);
    /// Completed leaves (decision passed on, e.g. after END_TURN). A network
    /// evaluator scores only these on the GPU; defaults to `eval_batch`.
    fn eval_leaves(&self, items: &[(&Engine, i64)], out: &mut [f32]) {
        self.eval_batch(items, out)
    }
    /// Magnitude assigned to a won / lost terminal state.
    fn win_value(&self) -> f32;
    /// Policy logits over the 112 actions for `view` (the decider), if the
    /// evaluator has a policy head.
    fn policy(&self, _e: &Engine, _view: i64) -> Option<Vec<f32>> {
        None
    }
    /// Batched policy logits (`items.len() * 112`) for per-layer policy-guided expansion.
    fn policy_batch(&self, _items: &[(&Engine, i64)]) -> Option<Vec<f32>> {
        None
    }
    /// The defaults keep engine-only evaluators source compatible.
    fn policy_position(&self, p: EvalPosition<'_>) -> Option<Vec<f32>> {
        self.policy(p.engine, p.perspective)
    }
    fn policy_positions(&self, items: &[EvalPosition<'_>]) -> Option<Vec<f32>> {
        let engines: Vec<_> = items.iter().map(|p| (p.engine, p.perspective)).collect();
        self.policy_batch(&engines)
    }
    fn eval_positions(&self, items: &[EvalPosition<'_>], out: &mut [f32], leaves: bool) {
        let engines: Vec<_> = items.iter().map(|p| (p.engine, p.perspective)).collect();
        if leaves {
            self.eval_leaves(&engines, out)
        } else {
            self.eval_batch(&engines, out)
        }
    }
}

#[derive(Clone, Debug)]
pub struct Weights {
    pub leader: f32,
    pub leader_low_bonus: f32,
    pub low_hp: i64,
    pub unit_attack: f32,
    pub unit_health: f32,
    pub ready_attack: f32,
    pub amulet: f32,
    pub hand_card: f32,
    pub hand_cap: usize,
    pub evo_point: f32,
    pub super_evo_point: f32,
    pub deck_empty_penalty: f32,
    pub kw_ward: f32,
    pub kw_bane: f32,
    pub kw_drain: f32,
    pub kw_storm: f32,
    pub kw_rush: f32,
    pub kw_barrier: f32,
    pub kw_aura: f32,
    pub kw_ambush: f32,
    pub kw_intimidate: f32,
    /// Penalty when the opponent's board can reach this leader next turn.
    pub threat: f32,
    /// Raw heuristic units per tanh unit: values are reported as
    /// `0.5 * tanh(raw / scale)`, inside the [-1, 1] scale of terminal
    /// outcomes and of a value network.
    pub scale: f32,
    pub win: f32,
    /// Multiplier on the body of a unit that destroys itself at a turn end
    /// (e.g. puppets "destroyed at the end of the opponent's turn"); its
    /// ward bonus is kept. 1.0 = no discount (the original heuristic).
    pub ephemeral: f32,
    /// Per hand card: `hand_card + hand_power * min(card_power, hand_power_cap)`.
    /// 0.0 = flat value per card (the original heuristic).
    pub hand_power: f32,
    pub hand_power_cap: f32,
}

impl Default for Weights {
    fn default() -> Self {
        Weights {
            leader: 1.0,
            leader_low_bonus: 0.6,
            low_hp: 10,
            unit_attack: 1.0,
            unit_health: 0.8,
            ready_attack: 0.0,
            amulet: 1.5,
            hand_card: 0.9,
            hand_cap: 8,
            evo_point: 0.8,
            super_evo_point: 1.4,
            deck_empty_penalty: 30.0,
            kw_ward: 1.0,
            kw_bane: 1.5,
            kw_drain: 1.0,
            kw_storm: 0.5,
            kw_rush: 0.3,
            kw_barrier: 1.5,
            kw_aura: 1.0,
            kw_ambush: 1.0,
            kw_intimidate: 0.5,
            threat: 25.0,
            scale: 30.0,
            win: 1.0,
            ephemeral: 1.0,
            hand_power: 0.0,
            hand_power_cap: 10.0,
        }
    }
}

/// Unconditional self-removal, whether implemented as an end-of-turn
/// operation (Ghost) or a listener (Puppet).
pub fn self_destroys_at_turn_end(card_id: i64) -> bool {
    printed_turn_end_removal(card_id, false)
}

fn printed_turn_end_removal(card_id: i64, immune: bool) -> bool {
    let rules = crate::engine::rb();
    let removes = |o: &OpRef| {
        o.target == TargetKind::SelfTarget
            && o.conditions.is_empty()
            && (o.kind == EffectKind::Banish || (!immune && o.kind == EffectKind::Destroy))
    };
    rules.operations_for(card_id, Trigger::TurnEnd).iter().any(removes)
        || rules.listeners_for(card_id).iter().any(|l| {
            l.zone == ListenerZone::Board
                && l.event == EventType::TurnEnded
                && l.conditions.is_empty()
                && l.operations.iter().any(removes)
        })
}

fn ephemeral(u: &Unit) -> bool {
    let immune = u.effect_destroy_immunity || (!u.printed_abilities_removed && u.definition.passive.destroy_immune);
    u.turn_end_banish_timings != 0
        || (u.turn_end_destroy_timings != 0 && !immune)
        || (!u.printed_abilities_removed && printed_turn_end_removal(u.definition.card_id, immune))
}

/// Printed strength of a card in hand (unit-value scale).
fn card_power(c: &crate::bundle::Card, w: &Weights, temporary: bool) -> f32 {
    match (c.attack, c.life) {
        (Some(a), Some(l)) => {
            let rt = c.orig_rt;
            let has = |k: Rt| rt & k.bit() != 0;
            let mut v = w.unit_attack * a.max(0) as f32 + w.unit_health * l.max(0) as f32;
            for (k, b) in [
                (Rt::Ward, w.kw_ward),
                (Rt::Bane, w.kw_bane),
                (Rt::Drain, w.kw_drain),
                (Rt::Storm, w.kw_storm),
                (Rt::Rush, w.kw_rush),
                (Rt::Barrier, w.kw_barrier),
                (Rt::Aura, w.kw_aura),
            ] {
                if has(k) {
                    v += b;
                }
            }
            if temporary {
                v *= w.ephemeral;
            }
            v
        }
        _ => 1.2 * c.cost.max(0) as f32,
    }
}

fn unit_value(u: &Unit, w: &Weights) -> f32 {
    let rt = u.effective_rt();
    let has = |k: Rt| rt & k.bit() != 0;
    let blocks = has(Rt::Ward) && Engine::is_follower_attack_target(u);
    let mut v = w.unit_attack * u.attack.max(0) as f32 + w.unit_health * u.health.max(0) as f32;
    if w.ephemeral != 1.0 && ephemeral(u) {
        // Gone at the next turn end: the body is worth little; a ward still blocks.
        v *= w.ephemeral;
        if blocks {
            v += w.kw_ward;
        }
        return v;
    }
    if blocks {
        v += w.kw_ward;
    }
    if has(Rt::Bane) {
        v += w.kw_bane;
    }
    if has(Rt::Drain) {
        v += w.kw_drain;
    }
    if has(Rt::Storm) {
        v += w.kw_storm;
    }
    if has(Rt::Rush) {
        v += w.kw_rush;
    }
    if u.barrier_charges > 0 {
        v += w.kw_barrier;
    }
    if has(Rt::Aura) {
        v += w.kw_aura;
    }
    if u.ambush_active {
        v += w.kw_ambush;
    }
    if has(Rt::Intimidate) {
        v += w.kw_intimidate;
    }
    v
}

fn side_value(p: &PlayerState, w: &Weights) -> f32 {
    let hp = p.health;
    let mut v = w.leader * hp as f32 - w.leader_low_bonus * (w.low_hp - hp).max(0) as f32;
    for e in &p.board {
        match e {
            BoardCard::Unit(u) => v += unit_value(u, w),
            BoardCard::Amulet(_) => v += w.amulet,
        }
    }
    if w.hand_power == 0.0 {
        v += w.hand_card * p.hand.len().min(w.hand_cap) as f32;
    } else {
        // Best `hand_cap` cards count (an overfull hand's weakest cards add nothing).
        let mut vals: Vec<f32> = p
            .hand
            .iter()
            .map(|h| {
                let temporary = w.ephemeral != 1.0
                    && h.definition.is_follower
                    && printed_turn_end_removal(h.definition.card_id, h.effect_destroy_immunity);
                let power = card_power(&h.definition, w, temporary);
                if temporary {
                    // A token that dies at the next turn end can only trade this
                    // turn: just above its (discounted) board value, so it is
                    // neither dumped for free nor hoarded instead of trading.
                    1.1 * power + 0.02
                } else {
                    w.hand_card + w.hand_power * power.min(w.hand_power_cap)
                }
            })
            .collect();
        vals.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
        v += vals.iter().take(w.hand_cap).sum::<f32>();
    }
    v += w.evo_point * p.evolution_points as f32;
    v += w.super_evo_point * p.super_evolution_points as f32;
    if p.deck.is_empty() {
        v += match p.empty_deck_outcome {
            crate::types::EmptyDeckOutcome::Victory => w.deck_empty_penalty,
            crate::types::EmptyDeckOutcome::Defeat => -w.deck_empty_penalty,
        };
    }
    v
}

/// Damage the `attacker` side's board could deal to the other leader on its
/// next turn. Keep the one-hit approximation, counting only hits the
/// attacker can make and a ward can actually intercept.
fn board_reach(e: &Engine, attacker: &PlayerState, defender: &PlayerState) -> i64 {
    let ward =
        defender.board.iter().filter_map(BoardCard::as_unit).any(|u| u.has_guard() && Engine::is_follower_attack_target(u));
    let mut total = 0;
    let mut blocked = 0;
    for u in attacker.board.iter().filter_map(BoardCard::as_unit) {
        if u.blocked_by_overflow(attacker.max_mana)
            || u.attack_restrictions.iter().any(|r| {
                r.lifetime == ModifierLifetime::PERMANENT
                    && matches!(r.restriction, AttackRestriction::CannotAttack | AttackRestriction::CannotAttackLeader)
            })
        {
            continue;
        }
        total += u.attack.max(0);
        if ward && !e.unit_ignores_ward(u) {
            blocked = blocked.max(u.attack);
        }
    }
    total - blocked
}

pub fn heuristic(e: &Engine, me: i64, w: &Weights) -> f32 {
    let st = &e.state;
    let mine = &st.players[me as usize];
    let theirs = &st.players[(1 - me) as usize];
    let mut v = side_value(mine, w) - side_value(theirs, w);
    if w.threat != 0.0 {
        if board_reach(e, theirs, mine) >= mine.health {
            v -= w.threat;
        }
        if board_reach(e, mine, theirs) >= theirs.health {
            v += w.threat;
        }
    }
    v
}

pub struct Heuristic {
    pub w: Weights,
}

impl Evaluator for Heuristic {
    fn eval_positions(&self, items: &[EvalPosition<'_>], out: &mut [f32], _leaves: bool) {
        for (i, p) in items.iter().enumerate() {
            out[i] = 0.5 * (heuristic(p.engine, p.perspective, &self.w) / self.w.scale).tanh();
        }
    }
    fn eval_batch(&self, items: &[(&Engine, i64)], out: &mut [f32]) {
        for (i, (e, me)) in items.iter().enumerate() {
            // Non-terminal values stay inside [-0.5, 0.5] so a proven win or
            // loss (+-1) always dominates any ordinary board advantage.
            out[i] = 0.5 * (heuristic(e, *me, &self.w) / self.w.scale).tanh();
        }
    }
    fn win_value(&self) -> f32 {
        self.w.win
    }
}

/// Terminal score for `me`, if the game is over.
pub fn terminal_value(e: &Engine, me: i64, win: f32) -> Option<f32> {
    if !e.terminated() {
        return None;
    }
    Some(match e.state.winner() {
        None => 0.0,
        Some(w) if w == me => win,
        Some(_) => -win,
    })
}
