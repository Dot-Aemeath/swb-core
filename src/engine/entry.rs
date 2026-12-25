//! Card entry, cooperation, combo, printed keywords and initial passives.
use super::*;
use crate::dict;

/// The provenance carried into a board slot. Newly summoned units have
/// a fresh entity, while explicit moves may carry one from another zone.
#[derive(Clone, Copy, Debug)]
pub struct FollowerEntry<'a> {
    pub entity_id: Option<i64>,
    pub origin: CardOrigin,
    pub source_origin: Option<CardOrigin>,
    pub fused_material_ids: &'a [i64],
}

impl From<CardOrigin> for FollowerEntry<'_> {
    fn from(origin: CardOrigin) -> Self {
        Self { origin, entity_id: None, source_origin: None, fused_material_ids: &[] }
    }
}

impl Engine {
    pub(in crate::engine) fn record_cooperation(
        &mut self,
        pi: i64,
        amount: i64,
        source_card_id: Option<i64>,
        source_entity_id: Option<i64>,
        summon_cause: &'static str,
    ) {
        if amount == 0 {
            return;
        }
        let p = self.pm(pi);
        let before = p.cooperation;
        p.add_cooperation(amount);
        let after = p.cooperation;
        let mut ev = GameEvent::new(EventType::CooperationChanged, pi);
        ev.amount = amount;
        ev.source_id = source_entity_id;
        ev.metadata = dict! {
            "cooperation_before" => before,
            "cooperation_after" => after,
            "source_card_id" => source_card_id,
            "source_entity_id" => source_entity_id,
            "summon_cause" => summon_cause,
        };
        self.emit(ev);
    }

    pub(in crate::engine) fn record_combo(
        &mut self,
        pi: i64,
        amount: i64,
        source_card_id: Option<i64>,
        source_entity_id: Option<i64>,
        cause: &'static str,
    ) {
        if amount == 0 {
            return;
        }
        let p = self.pm(pi);
        let before = p.cards_played_this_turn;
        p.add_combo(amount);
        let after = p.cards_played_this_turn;
        let mut ev = GameEvent::new(EventType::ComboChanged, pi);
        ev.amount = amount;
        ev.source_id = source_entity_id;
        ev.metadata = dict! {
            "combo_before" => before,
            "combo_after" => after,
            "source_card_id" => source_card_id,
            "source_entity_id" => source_entity_id,
            "cause" => cause,
        };
        self.emit(ev);
    }

    /// Returns the new unit's entity id (None when the board is full).
    pub fn summon_follower_to_board<'a>(
        &mut self,
        pi: i64,
        def: Card,
        summon_cause: &'static str,
        entry: impl Into<FollowerEntry<'a>>,
    ) -> Option<i64> {
        let FollowerEntry { entity_id, origin, source_origin, fused_material_ids } = entry.into();
        if self.p(pi).board.len() >= self.cfg.max_board {
            return None;
        }
        let eid = match entity_id {
            Some(e) => e,
            None => self.state.allocate_entity_id(),
        };
        let mut unit = Unit::summon(def, eid, origin, source_origin).with_oid(self.new_oid());
        Self::apply_initial_keyword_overrides(&mut unit);
        Self::apply_initial_passives(&mut unit);
        unit.reanimated = summon_cause == "reanimate";
        unit.fused_material_ids.extend_from_slice(fused_material_ids);
        self.pm(pi).board.push(BoardCard::Unit(unit));
        self.record_follower_entry(pi, def, summon_cause);
        self.record_cooperation(pi, 1, Some(def.card_id), Some(eid), summon_cause);
        Some(eid)
    }

    pub fn apply_initial_keyword_overrides(unit: &mut Unit) {
        let excluded = unit.definition.passive.excluded;
        if excluded != 0 {
            unit.removed_keywords |= excluded;
            unit.synchronize_keyword_state();
        }
    }

    pub fn apply_initial_passives(unit: &mut Unit) {
        if unit.definition.passive.cannot_attack {
            unit.add_attack_restriction(AttackRestriction::CannotAttack, ModifierLifetime::PERMANENT);
        }
        let apt = unit.definition.passive.attacks_per_turn;
        if apt > 1 {
            unit.grant_attacks_per_turn(apt, ModifierLifetime::PERMANENT);
        }
        if unit.definition.passive.forces_target {
            unit.add_targeting_restriction(TargetingRestriction::ForcesEnemyAbilityTarget, ModifierLifetime::PERMANENT);
        }
    }
}
