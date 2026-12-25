//! Read-only context for selectors, effect conditions and quantities.
mod conditions;
mod expressions;
mod filters;
pub use crate::bundle::ability_value_in;
pub use conditions::*;
pub use expressions::evaluate_expression;
pub use filters::*;

use crate::bundle::Card;
use crate::kw::normalize_name;
use crate::state::*;
use crate::types::*;
use crate::val::Val;

pub const OVERFLOW_MAX_MANA_THRESHOLD: i64 = 7;

#[derive(Clone)]
pub struct EvalContext<'a> {
    pub controller: i64,
    pub players: &'a [PlayerState],
    pub source_entity_id: Option<i64>,
    pub target_entity_id: Option<i64>,
    pub attack_target_entity_id: Option<i64>,
    pub source_card_id: Option<i64>,
    pub source_fusion_count: i64,
    pub source_fusion_distinct_name_count: i64,
    pub source_spellboost_count: i64,
    pub source_cost: i64,
    pub source_emblem_countdown: i64,
    pub distributed_value: i64,
    pub listener_activation_count: i64,
    pub event_source_entity_id: Option<i64>,
    pub event_source_base_cost: Option<i64>,
    pub source_snapshot: Option<&'a SourceStateSnapshot>,
    pub target_snapshot: Option<&'a BoundTargetSnapshot>,
    pub bound_targets: Option<&'a TargetBindings>,
    pub controller_super_evolution_unlocked: bool,
    pub opponent_super_evolution_unlocked: bool,
    pub turn: i64,
    pub destroyed_followers: &'a [DestroyedFollowerRecord],
    pub follower_entries: &'a [FollowerEntryRecord],
    /// `combo_override`: combo snapshot carried by `turn_ended` listeners.
    pub combo_override: Option<i64>,
    /// Controller health when an existing hand card became eligible at turn end.
    pub health_override: Option<i64>,
    /// From `EffectFrame::rally_override`: pre-play Rally snapshot used by a
    /// played follower's fanfare (excludes both the follower and copies summoned
    /// during the same fanfare).
    pub rally_override: Option<i64>,
}

impl<'a> EvalContext<'a> {
    pub fn new(controller: i64, players: &'a [PlayerState]) -> Self {
        EvalContext {
            controller,
            players,
            source_entity_id: None,
            target_entity_id: None,
            attack_target_entity_id: None,
            source_card_id: None,
            source_fusion_count: 0,
            source_fusion_distinct_name_count: 0,
            source_spellboost_count: 0,
            source_cost: 0,
            source_emblem_countdown: 0,
            distributed_value: 0,
            listener_activation_count: 0,
            event_source_entity_id: None,
            event_source_base_cost: None,
            source_snapshot: None,
            target_snapshot: None,
            bound_targets: None,
            controller_super_evolution_unlocked: false,
            opponent_super_evolution_unlocked: false,
            turn: 0,
            destroyed_followers: &[],
            follower_entries: &[],
            combo_override: None,
            health_override: None,
            rally_override: None,
        }
    }
    pub fn player(&self) -> &'a PlayerState {
        &self.players[self.controller as usize]
    }
    pub fn opponent(&self) -> &'a PlayerState {
        &self.players[(1 - self.controller) as usize]
    }
    /// Controller's Rally (协作) count as seen by this context.
    pub fn controller_cooperation(&self) -> i64 {
        self.rally_override.unwrap_or_else(|| self.player().cooperation)
    }
    pub fn find_board_entity(&self, entity_id: Option<i64>) -> Option<&'a BoardCard> {
        let id = entity_id?;
        for p in self.players {
            for e in &p.board {
                if e.entity_id() == id {
                    return Some(e);
                }
            }
        }
        None
    }
    pub fn source_entity(&self) -> Option<&'a BoardCard> {
        self.find_board_entity(self.source_entity_id)
    }
    pub fn target_entity(&self) -> Option<&'a BoardCard> {
        self.find_board_entity(self.target_entity_id)
    }
    fn bound(&self, key: &Option<Str>) -> &'a [BoundTargetSnapshot] {
        let k: &str = key.as_deref().unwrap_or("");
        self.bound_targets.and_then(|b| b.get(k)).map_or(&[], |v| v.snapshots.as_slice())
    }
}

fn distinct_entered_follower_count(ctx: &EvalContext, f: Option<&HandFilter>) -> i64 {
    let mut names: Vec<&str> = ctx
        .follower_entries
        .iter()
        .filter(|r| r.owner == ctx.controller && f.is_none_or(|f| hand_filter_matches_card(f, r.definition)))
        .map(|r| &*r.definition.name)
        .collect();
    names.sort();
    names.dedup();
    names.len() as i64
}

fn entered_follower_count(ctx: &EvalContext, f: Option<&HandFilter>) -> i64 {
    ctx.follower_entries
        .iter()
        .filter(|r| r.owner == ctx.controller && f.is_none_or(|f| hand_filter_matches_card(f, r.definition)))
        .count() as i64
}

/// Unused helper kept for symmetry with `Val` metadata readers.
pub fn val_is_card(v: &Val) -> bool {
    matches!(v, Val::Card(_))
}

/// Crystallized amulets share a definition with the follower. Only the form
/// gate affects ability presence; other conditions are checked on resolution.
pub fn entity_has_last_words(entity: &BoardCard) -> bool {
    if let BoardCard::Unit(u) = entity {
        if !u.granted_last_words.is_empty() {
            return true;
        }
        if u.printed_abilities_removed || u.last_words_removed {
            return false;
        }
    }
    crate::bundle::bundle().operations_for(entity.definition().card_id, Trigger::LastWords).iter().any(|op| {
        op.conditions.iter().all(|c| {
            c.ctype != ConditionType::SourceCardTypeIs || c.card_type.as_deref() == Some(entity.effective_card_type())
        })
    })
}
