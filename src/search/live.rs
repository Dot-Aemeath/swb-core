//! Live positions: the contract between the real-client observer and search.
//!
//! [`LiveSpec`] holds what one player can see in the client (own hand and
//! deck list, both boards with displayed stats, public counters, the cards the
//! opponent has revealed). [`build`] turns it into an engine position with the
//! viewer as player 0 to act in its main phase; [`view`] projects an engine
//! position back to a `LiveSpec`, so the reconstruction can be checked against
//! the true state in simulation.
//!
//! When no modifier history is supplied, displayed stats become base stats.
//! Non-observed counters are not carried,
//! and the opponent's hidden hand/deck are placeholders that the
//! search belief redraws. The observed reveals are kept independently
//! of the placeholders and of the cards drawn by search.

use serde::{Deserialize, Serialize};

use crate::bundle::{bundle, Card};
use crate::engine::Engine;
use crate::env::{Env, CHOICE_OFFSET};
use crate::kw::{rt_names_sorted, Rt};
use crate::state::*;
use crate::types::{CostChangeMode, EffectKind, EmptyDeckOutcome, LeaderDamageMode, ListenerZone, ModifierDuration};
use crate::types::{FaithDefinition, FaithTrigger, Op, Ops, Str, Trigger, TurnEndDestroyTiming};

use super::determinize::revealed;

mod copies;
mod fusions;
mod history;
mod known;
pub use crate::projection::{LiveCopyRuntime, LiveCost, LiveGrant, LiveModifier, LiveStats};
pub(super) use copies::constraints;
pub use copies::LiveCopyConstraint;
pub(super) use fusions::material as visible_material;
pub use history::{EntryCause, LiveHistory};
pub(super) use known::hidden_costs;
pub use known::{LiveHiddenCost, LiveKnownRuntime};
mod board;
mod describe;
mod project;
mod restore;
mod restore_hand;
mod restore_history;
mod restore_leader;
mod schema;
pub(super) use board::make_unit;
use board::{make_amulet, view_board, visible_board_origin};
pub use describe::describe;
pub use project::view;
use restore::apply_side;
use restore_leader::restore_leader_damage;
pub use schema::*;

fn is_zero(v: &i64) -> bool {
    *v == 0
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn is_false(v: &bool) -> bool {
    !*v
}

impl LiveModifier<LiveCost> {
    fn restore_cost(&self, env: &mut Env) -> CostModifier {
        CostModifier {
            modifier_id: env.core.allocate_modifier_id(),
            mode: self.value.mode,
            amount: self.value.amount,
            lifetime: self.lifetime,
        }
    }
}

impl LiveModifier<LiveStats> {
    fn restore_stats(&self, env: &mut Env) -> StatModifier {
        StatModifier {
            modifier_id: env.core.allocate_modifier_id(),
            attack_delta: self.value.atk,
            health_delta: self.value.hp,
            lifetime: self.lifetime,
        }
    }
}

fn view_listeners(st: &GameState, eid: i64, cid: i64) -> Vec<LiveListener> {
    bundle()
        .listeners_for(cid)
        .iter()
        .enumerate()
        .filter_map(|(definition_index, def)| {
            let key = (eid, cid, definition_index as i64);
            let used_this_turn = def.once_per_turn && st.listener_once_per_turn_used.contains(&key);
            let activations = st.listener_activation_counts.iter().find(|(k, _)| *k == key)?.1;
            if !def.tracks_progress() {
                return None;
            }
            Some(LiveListener { definition_index, activations, used_this_turn })
        })
        .collect()
}

fn restore_listeners(
    st: &mut GameState,
    eid: i64,
    cid: i64,
    zone: ListenerZone,
    listeners: &[LiveListener],
) -> Result<(), String> {
    for entry in listeners {
        let def =
            bundle().listeners_for(cid).get(entry.definition_index).ok_or_else(|| format!("unknown listener on {cid}"))?;
        if def.zone != zone
            || (entry.used_this_turn && !def.once_per_turn)
            || entry.activations <= 0
            || def.max_activations.is_some_and(|max| entry.activations > max)
        {
            return Err(format!("invalid listener progress on {cid}"));
        }
        let key = (eid, cid, entry.definition_index as i64);
        hist_mut(&mut st.listener_activation_counts).push((key, entry.activations));
        if entry.used_this_turn {
            hist_mut(&mut st.listener_once_per_turn_used).push(key);
        }
    }
    Ok(())
}

impl LiveGrant {
    fn resolve(&self, expected: EffectKind) -> Result<&'static Op, String> {
        bundle()
            .operations_for(self.card, self.trigger)
            .get(self.index)
            .filter(|op| op.kind == expected && !op.granted_operations.is_empty())
            .map(|op| &**op)
            .ok_or_else(|| format!("invalid {} reference {self:?}", expected.as_str()))
    }

    fn last_words(&self) -> Result<Ops, String> {
        Ok(self.resolve(EffectKind::GrantLastWords)?.granted_operations.clone())
    }
}

type LiveChoices = Vec<(String, Vec<i64>)>;

fn view_choices(history: &[(Str, Vec<i64>)]) -> LiveChoices {
    history.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

fn restore_choices(history: &LiveChoices) -> Vec<(Str, Vec<i64>)> {
    history.iter().map(|(k, v)| (Str::owned(k), v.clone())).collect()
}

fn view_timings(bits: u8) -> Vec<TurnEndDestroyTiming> {
    // Public destruction/banish lists use the two individual flags. An
    // any-turn grant must never appear alongside a single matching flag.
    [TurnEndDestroyTiming::OwnerTurn, TurnEndDestroyTiming::OpponentTurn]
        .into_iter()
        .filter(|&t| timing_bit(t) & bits != 0)
        .collect()
}

fn restore_timings(timings: &[TurnEndDestroyTiming]) -> u8 {
    timings.iter().fold(0, |bits, &t| bits | timing_bit(t))
}

fn card(id: i64) -> Result<Card, String> {
    bundle().card(id).ok_or_else(|| format!("unknown card id {id}"))
}

fn placeholder(class_id: i64) -> Result<Card, String> {
    let b = bundle();
    let mut best: Option<Card> = None;
    for &id in &b.vanilla_card_ids {
        if let Some(c) = b.card(id) {
            if c.is_follower
                && (c.class_id == class_id || c.class_id == 0)
                && best.is_none_or(|x| {
                    (x.class_id != class_id && c.class_id == class_id) || c.card_id < x.card_id && x.class_id == c.class_id
                })
            {
                best = Some(c);
            }
        }
    }
    best.ok_or_else(|| format!("no placeholder follower for class {class_id}"))
}

fn ids(v: &[i64]) -> Result<Vec<Card>, String> {
    v.iter().map(|&i| card(i)).collect()
}

fn copy_source(private_copy: bool, from_token: bool) -> Option<CardOrigin> {
    if from_token {
        Some(CardOrigin::Token)
    } else {
        private_copy.then_some(CardOrigin::Unknown)
    }
}

pub(super) fn has_copy_source(origin: CardOrigin, source: Option<CardOrigin>) -> bool {
    // The token identity is public once played, but only the owner knows
    // whether this was a copy. Preserve an unknown parent across reloads.
    origin.concealed_copy(source) || (origin == CardOrigin::Token && source.is_some())
}

/// These bounds are shared by the observation and action encoders.
/// A sixth attacker, for example, would encode as the first evolve action.
pub(super) fn check_zone_sizes(hand: usize, board: usize) -> Result<(), String> {
    if hand > crate::env::MAX_HAND {
        return Err("hand exceeds the nine action slots".into());
    }
    if board > crate::env::MAX_BOARD {
        return Err("board exceeds the five action slots".into());
    }
    Ok(())
}

/// The real deal and the two keep-all choices preserve the seed stream,
/// entity allocation order and opening effects in both snapshot formats.
pub(super) fn prepare_position(env: &mut Env, seed: u64, first: i64, turn: i64) -> Result<(), String> {
    env.core.cfg.starting_player = Some(first);
    env.reset(seed).map_err(|err| err.to_string())?;
    for _ in 0..2 {
        if env.core.state.phase() != Phase::Mulligan {
            return Err("expected both opening exchanges".into());
        }
        env.step(CHOICE_OFFSET).map_err(|err| err.to_string())?;
    }
    if env.core.state.phase() != Phase::Main || env.core.pending_work().is_some() {
        return Err("opening failed to reach a settled main phase".into());
    }
    env.core.state.set_scenario_order(first, 0, turn)?;
    Ok(())
}

/// Engine position for `spec`: the viewer is player 0, to act in its main
/// phase, with no pending choice.
pub fn build(spec: &LiveSpec) -> Result<Env, String> {
    let deck_a = vec![placeholder(spec.me.class_id)?; 40];
    let deck_b = vec![placeholder(spec.opp.class_id)?; 40];
    let mut env = Env::new(deck_a, spec.me.class_id, deck_b, spec.opp.class_id, spec.seed);
    let turn = match spec.turn {
        Some(turn) => turn,
        None => spec.me.turns_started.checked_add(spec.opp.turns_started).ok_or("turn count overflow")?.max(1),
    };
    prepare_position(&mut env, spec.seed, spec.first, turn)?;
    env.core.public_log = Default::default();
    apply_side(&mut env, 0, &spec.me, true, turn)?;
    apply_side(&mut env, 1, &spec.opp, false, turn)?;
    // A modifier on either leader can refer to either board.
    restore_leader_damage(&mut env, 0, &spec.me)?;
    restore_leader_damage(&mut env, 1, &spec.opp)?;
    let mut rng = super::rng::Rng::new(spec.seed);
    for h in &mut env.core.pm(1).hand {
        if h.public_known {
            super::determinize::apply_known_grants(h, &mut rng);
        }
    }
    fusions::restore(&mut env, spec, turn)?;
    copies::validate_material_refs(&env)?;
    env.invalidate_decision();
    Ok(env)
}
