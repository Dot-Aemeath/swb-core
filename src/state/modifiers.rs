//! Temporary keywords, stats, costs, permissions and turn-end abilities.
use super::*;

#[derive(Clone, Debug, PartialEq)]
pub struct KeywordModifier {
    pub keyword: Rt,
    pub lifetime: ModifierLifetime,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeywordRemovalModifier {
    pub keyword: Rt,
    pub lifetime: ModifierLifetime,
    pub restore_barrier_charge: bool,
    pub restore_ambush: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct StatModifier {
    pub modifier_id: i64,
    pub attack_delta: i64,
    pub health_delta: i64,
    pub lifetime: ModifierLifetime,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttackCapacityModifier {
    pub attacks_per_turn: i64,
    pub lifetime: ModifierLifetime,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LeaderDamageModifier {
    pub modifier_id: i64,
    pub amount: i64,
    pub lifetime: ModifierLifetime,
    pub source_controller: Option<i64>,
    pub source_entity_id: Option<i64>,
    pub source_card_id: Option<i64>,
    pub mode: LeaderDamageMode,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttackRestrictionModifier {
    pub restriction: AttackRestriction,
    pub lifetime: ModifierLifetime,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TargetingRestrictionModifier {
    pub restriction: TargetingRestriction,
    pub lifetime: ModifierLifetime,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CostModifier {
    pub modifier_id: i64,
    pub mode: CostChangeMode,
    pub amount: i64,
    pub lifetime: ModifierLifetime,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GrantedTurnEndAbility {
    pub timing: TurnEndDestroyTiming,
    pub operations: Ops,
}

pub fn apply_cost_modifiers(base: i64, mods: &[CostModifier]) -> i64 {
    let mut cost = base;
    for m in mods {
        match m.mode {
            CostChangeMode::Set => cost = m.amount,
            CostChangeMode::Add => cost += m.amount,
            CostChangeMode::Subtract => cost -= m.amount,
            CostChangeMode::HalveRoundUp => cost = (cost + 1).div_euclid(2),
        }
    }
    cost
}
