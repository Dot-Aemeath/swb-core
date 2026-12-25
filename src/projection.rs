//! Shared representation of visible effects on copied cards. A grant is
//! a reference into trusted rule data. The snapshot never contains a new
//! executable operation or a private choice of the actual source slot.
use crate::bundle::bundle;
use crate::kw::Rt;
use crate::state::{CopyRuntime, CostModifier, ModifierLifetime, StatModifier};
use crate::types::{CostChangeMode, EffectKind, Ops, Trigger, TurnEndDestroyTiming};
use serde::{Deserialize, Serialize};

fn is_zero(v: &i64) -> bool {
    *v == 0
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// Expiration follows the seat in this view (0 viewer, 1 opponent), even
/// for effects granted by a card on the other side of the board.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LiveModifier<T> {
    pub value: T,
    #[serde(flatten)]
    pub lifetime: ModifierLifetime,
}

impl<T> LiveModifier<T> {
    pub(crate) fn view(value: T, lifetime: ModifierLifetime, viewer: i64) -> Self {
        Self { value, lifetime: lifetime.relative_to(viewer) }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LiveStats {
    pub atk: i64,
    pub hp: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LiveCost {
    pub mode: CostChangeMode,
    pub amount: i64,
}
impl LiveModifier<LiveCost> {
    pub(crate) fn cost(m: &CostModifier, viewer: i64) -> Self {
        Self::view(LiveCost { mode: m.mode, amount: m.amount }, m.lifetime, viewer)
    }
}
impl LiveModifier<LiveStats> {
    pub(crate) fn stats(m: &StatModifier, viewer: i64) -> Self {
        Self::view(LiveStats { atk: m.attack_delta, hp: m.health_delta }, m.lifetime, viewer)
    }
}

/// Identify an existing grant by its position in the loaded rules. A live
/// snapshot cannot supply executable operations. Identical grants from
/// different sources have the same behavior and use the smallest reference.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LiveGrant {
    pub card: i64,
    pub trigger: Trigger,
    pub index: usize,
}

impl LiveGrant {
    pub(crate) fn find_kind(ops: &Ops, kind: EffectKind, timing: Option<TurnEndDestroyTiming>) -> Option<Self> {
        bundle()
            .rules
            .iter()
            .filter_map(|(&(card, trigger), rules)| {
                let index = rules.iter().position(|op| {
                    op.kind == kind && op.turn_end_ability_timing == timing && op.granted_operations == *ops
                })?;
                Some(Self { card, trigger, index })
            })
            .min()
    }

    pub(crate) fn find(ops: &Ops, timing: Option<TurnEndDestroyTiming>) -> Option<Self> {
        let kind = if timing.is_some() { EffectKind::GrantTurnEndAbility } else { EffectKind::GrantLastWords };
        Self::find_kind(ops, kind, timing)
    }
}

/// Only sent to the player who knew these cards at the time of copying.
/// Neither the identity of the chosen source nor its entity id is recorded.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Hash)]
pub struct LiveCopyRuntime {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cost_modifiers: Vec<LiveModifier<LiveCost>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stat_modifiers: Vec<LiveModifier<LiveStats>>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub spellboost: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub uncertain_cost: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ub_bonus: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kw: Vec<Rt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kw_removed: Vec<Rt>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub last_words_removed: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub effect_destroy_immunity: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_last_words: Vec<LiveGrant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fusion_used_turn: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub material_refs: Vec<(bool, i64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacement: Option<i64>,
}

impl LiveCopyRuntime {
    pub(crate) fn view(r: &CopyRuntime, viewer: i64) -> Self {
        let names = |mask| Rt::ALL.iter().copied().filter(|k| mask & k.bit() != 0).collect();
        Self {
            cost_modifiers: r.mods.cost_modifiers.iter().map(|m| LiveModifier::cost(m, viewer)).collect(),
            stat_modifiers: r.mods.stat_modifiers.iter().map(|m| LiveModifier::stats(m, viewer)).collect(),
            spellboost: r.mods.spellboost_count,
            ub_bonus: r.gauge_bonus,
            uncertain_cost: r.uncertain_cost,
            kw: names(r.added),
            kw_removed: names(r.removed),
            last_words_removed: r.last_words_removed,
            effect_destroy_immunity: r.effect_destroy_immunity,
            granted_last_words: r.granted_last_words.iter().filter_map(|ops| LiveGrant::find(ops, None)).collect(),
            material_refs: r.material_refs.clone(),
            fusion_used_turn: r.fusion_used_turn,
            replacement: r.replacement.map(|c| c.card_id),
        }
    }
}
