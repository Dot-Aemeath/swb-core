//! Damage caps, barriers, attack and targeting restrictions.
use super::*;

impl Engine {
    pub(super) fn execute_add_leader_damage_modifier(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let f = self.fr(fid)?;
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let pi = if effect.target == TargetKind::OwnLeader { controller } else { 1 - controller };
        let bound = effect.duration == ModifierDuration::WhileSourceInPlay;
        let mid = self.allocate_modifier_id();
        let m = LeaderDamageModifier {
            modifier_id: mid,
            amount: effect.amount,
            lifetime: ModifierLifetime::for_effect(effect.duration, controller, self.state.active_player()),
            source_controller: if bound { Some(controller) } else { None },
            source_entity_id: if bound { seid } else { None },
            source_card_id: if bound { Some(scid) } else { None },
            mode: effect.leader_damage_mode,
        };
        self.pm(pi).leader_damage_modifiers.push(m);
        let mut ev = GameEvent::new(EventType::LeaderDamageModifierAdded, controller);
        ev.source_id = seid;
        ev.amount = effect.amount;
        ev.metadata = dict! {
            "target_player" => pi,
            "duration" => effect.duration.as_str(),
            "modifier_id" => mid,
            "damage_mode" => effect.leader_damage_mode.as_str(),
        };
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_add_leader_barrier(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let f = self.fr(fid)?;
        let (controller, seid) = (f.controller, f.source_entity_id);
        let pi = if effect.target == TargetKind::OwnLeader { controller } else { 1 - controller };
        self.pm(pi).leader_barrier_charges += effect.amount;
        let charges = self.p(pi).leader_barrier_charges;
        let mut ev = GameEvent::new(EventType::LeaderBarrierGranted, controller);
        ev.source_id = seid;
        ev.amount = effect.amount;
        ev.metadata = dict! {"target_player" => pi, "charges" => charges};
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_attack_restriction(
        &mut self,
        effect: &OpRef,
        fid: u64,
        target_id: Option<i64>,
        add: bool,
    ) -> RuleResult {
        let r = match effect.restriction.as_deref().and_then(AttackRestriction::from_str_opt) {
            Some(r) => r,
            None => return Err(EngineError::invariant(format!("{} requires a restriction", effect.kind.as_str()))),
        };
        let tid = self.find_board_entity(target_id)?.entity_id();
        let controller = self.fr(fid)?.controller;
        let lifetime = ModifierLifetime::for_effect(effect.duration, controller, self.state.active_player());
        let u = match self.find_board_entity_mut(tid)? {
            BoardCard::Unit(u) => u,
            _ => return Err(EngineError::invariant("Attack restriction target must be a follower")),
        };
        if add {
            u.add_attack_restriction(r, lifetime);
        } else {
            u.remove_attack_restriction(r);
        }
        Ok(())
    }

    pub(super) fn execute_targeting_restriction(
        &mut self,
        effect: &OpRef,
        fid: u64,
        target_id: Option<i64>,
        add: bool,
    ) -> RuleResult {
        let r = match effect.restriction.as_deref().and_then(TargetingRestriction::from_str_opt) {
            Some(r) => r,
            None => return Err(EngineError::invariant(format!("{} requires a restriction", effect.kind.as_str()))),
        };
        let tid = self.find_board_entity(target_id)?.entity_id();
        let controller = self.fr(fid)?.controller;
        let lifetime = ModifierLifetime::for_effect(effect.duration, controller, self.state.active_player());
        let u = match self.find_board_entity_mut(tid)? {
            BoardCard::Unit(u) => u,
            _ => return Err(EngineError::invariant("Targeting restriction target must be a follower")),
        };
        if add {
            u.add_targeting_restriction(r, lifetime);
        } else {
            u.remove_targeting_restriction(r);
        }
        Ok(())
    }
}
