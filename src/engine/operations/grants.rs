//! Attach triggered or ongoing abilities to hand and board cards.
use super::*;

enum Grantable {
    Hand(i64, usize),
    Board(i64),
}

impl Engine {
    fn grantable_follower_target(&self, target_id: Option<i64>) -> Option<Grantable> {
        let t = target_id?;
        for o in 0..2 {
            if let Some(i) = self.find_hand_card(o, t) {
                return if self.p(o).hand[i].definition.is_follower { Some(Grantable::Hand(o, i)) } else { None };
            }
        }
        match self.try_find_board_entity(t) {
            Some(BoardCard::Unit(_)) => Some(Grantable::Board(t)),
            _ => None,
        }
    }

    fn ability_granted(&mut self, fid: u64, tid: i64, cid: i64, ability: &'static str, zone: &'static str) -> RuleResult {
        let f = self.fr(fid)?;
        let mut ev = GameEvent::new(EventType::CardAbilityGranted, f.controller);
        ev.source_id = f.source_entity_id;
        ev.target_id = Some(tid);
        ev.metadata = dict! {"card_id" => cid, "ability" => ability, "zone" => zone, "source_card_id" => f.source_card_id};
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_grant_last_words(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let t = match self.grantable_follower_target(target_id) {
            None => return Ok(()),
            Some(t) => t,
        };
        if effect.granted_operations.is_empty() {
            return Err(EngineError::invariant("grant_last_words requires operations"));
        }
        let ops = effect.granted_operations.clone();
        match t {
            Grantable::Hand(o, i) => {
                let c = &mut self.pm(o).hand[i];
                c.granted_last_words.push(ops);
                let (eid, cid) = (c.entity_id, c.card_id());
                self.ability_granted(fid, eid, cid, "last_words", "hand")?;
            }
            Grantable::Board(id) => {
                let u = self.find_unit_mut(id)?;
                u.granted_last_words.push(ops);
                let cid = u.definition.card_id;
                self.ability_granted(fid, id, cid, "last_words", "board")?;
            }
        }
        Ok(())
    }

    pub(super) fn execute_grant_effect_destroy_immunity(&mut self, fid: u64, target_id: Option<i64>) -> RuleResult {
        match self.grantable_follower_target(target_id) {
            None => {}
            Some(Grantable::Hand(o, i)) => {
                let c = &mut self.pm(o).hand[i];
                c.effect_destroy_immunity = true;
                let (eid, cid) = (c.entity_id, c.card_id());
                self.ability_granted(fid, eid, cid, "cannot_be_destroyed_by_effects", "hand")?;
            }
            Some(Grantable::Board(id)) => {
                let u = self.find_unit_mut(id)?;
                u.effect_destroy_immunity = true;
                let cid = u.definition.card_id;
                self.ability_granted(fid, id, cid, "cannot_be_destroyed_by_effects", "board")?;
            }
        }
        Ok(())
    }

    pub(super) fn execute_replay_source_fanfare(&mut self, fid: u64, target_id: Option<i64>) -> RuleResult {
        let e = self.find_board_entity(target_id)?;
        let f = self.fr(fid)?.clone();
        match e {
            BoardCard::Unit(u) if Some(u.entity_id) == f.source_entity_id => {}
            _ => return Ok(()),
        }
        let ops = rb().operations_for(e.definition().card_id, Trigger::Fanfare).clone();
        if ops.is_empty() {
            return Ok(());
        }
        let label = format!("{}/replay_fanfare", f.label);
        self.queue_effects_from_frame(&f, ops, &label, None)?;
        Ok(())
    }

    pub(super) fn execute_grant_attacks_per_turn(
        &mut self,
        effect: &OpRef,
        fid: u64,
        target_id: Option<i64>,
    ) -> RuleResult {
        let tid = self.find_board_entity(target_id)?.entity_id();
        let f = self.fr(fid)?;
        let (controller, seid) = (f.controller, f.source_entity_id);
        let lifetime = ModifierLifetime::for_effect(effect.duration, controller, self.state.active_player());
        let u = match self.find_board_entity_mut(tid)? {
            BoardCard::Unit(u) => u,
            _ => return Err(EngineError::invariant("grant_attacks_per_turn target must be a follower")),
        };
        let before = u.attacks_per_turn();
        u.grant_attacks_per_turn(effect.amount, lifetime);
        let after = u.attacks_per_turn();
        let mut ev = GameEvent::new(EventType::FollowerAttackCapacityGranted, controller);
        ev.source_id = seid;
        ev.target_id = Some(tid);
        ev.amount = after;
        ev.metadata = dict! {"before" => before, "duration" => effect.duration.as_str()};
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_grant_turn_end_destroy(
        &mut self,
        effect: &OpRef,
        fid: u64,
        target_id: Option<i64>,
        banish: bool,
    ) -> RuleResult {
        let timing = if banish { effect.turn_end_banish_timing } else { effect.turn_end_destroy_timing };
        let timing = match timing {
            None => {
                return Err(EngineError::invariant(format!(
                    "GRANT_TURN_END_{} requires timing",
                    if banish { "BANISH" } else { "DESTROY" }
                )))
            }
            Some(t) => t,
        };
        let tid = self.find_board_entity(target_id)?.entity_id();
        let owner = self.entity_owner(tid)?;
        let f = self.fr(fid)?;
        let (seid, scid) = (f.source_entity_id, f.source_card_id);
        let u = match self.find_board_entity_mut(tid)? {
            BoardCard::Unit(u) => u,
            _ => return Err(EngineError::invariant("grant_turn_end target must be a follower")),
        };
        let bit = timing_bit(timing);
        let slot = if banish { &mut u.turn_end_banish_timings } else { &mut u.turn_end_destroy_timings };
        if *slot & bit == bit {
            return Ok(());
        }
        *slot |= bit;
        let cid = u.definition.card_id;
        let et = if banish { EventType::FollowerTurnEndBanishGranted } else { EventType::FollowerTurnEndDestroyGranted };
        let mut ev = GameEvent::new(et, owner);
        ev.source_id = seid;
        ev.target_id = Some(tid);
        ev.metadata = dict! {"source_card_id" => scid, "target_card_id" => cid, "timing" => timing.as_str()};
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_grant_turn_end_ability(
        &mut self,
        effect: &OpRef,
        fid: u64,
        target_id: Option<i64>,
    ) -> RuleResult {
        let timing = match effect.turn_end_ability_timing {
            Some(t) if !effect.granted_operations.is_empty() => t,
            _ => return Err(EngineError::invariant("GRANT_TURN_END_ABILITY requires timing and operations")),
        };
        let tid = self.find_board_entity(target_id)?.entity_id();
        let f = self.fr(fid)?;
        let (seid, scid) = (f.source_entity_id, f.source_card_id);
        let u = match self.find_board_entity_mut(tid)? {
            BoardCard::Unit(u) => u,
            _ => return Err(EngineError::invariant("grant_turn_end_ability target must be a follower")),
        };
        u.granted_turn_end_abilities.push(GrantedTurnEndAbility { timing, operations: effect.granted_operations.clone() });
        let cid = u.definition.card_id;
        let owner = self.entity_owner(tid)?;
        let mut ev = GameEvent::new(EventType::FollowerTurnEndAbilityGranted, owner);
        ev.source_id = seid;
        ev.target_id = Some(tid);
        ev.metadata = dict! {
            "source_card_id" => scid,
            "target_card_id" => cid,
            "timing" => timing.as_str(),
            "operation_count" => effect.granted_operations.len() as i64,
        };
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_grant_attack_ability(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        if effect.granted_operations.is_empty() {
            return Err(EngineError::invariant("GRANT_ATTACK_ABILITY requires operations"));
        }
        let tid = self.find_board_entity(target_id)?.entity_id();
        let u = match self.find_board_entity_mut(tid)? {
            BoardCard::Unit(u) => u,
            _ => return Err(EngineError::invariant("grant_attack_ability target must be a follower")),
        };
        u.granted_attack_abilities.push(effect.granted_operations.clone());
        let cid = u.definition.card_id;
        self.ability_granted(fid, tid, cid, "attack", "board")?;
        Ok(())
    }

    pub(super) fn execute_grant_ignores_ward(&mut self, fid: u64, target_id: Option<i64>) -> RuleResult {
        let tid = self.find_board_entity(target_id)?.entity_id();
        let u = match self.find_board_entity_mut(tid)? {
            BoardCard::Unit(u) => u,
            _ => return Err(EngineError::invariant("grant_ignores_ward target must be a follower")),
        };
        u.ignores_ward = true;
        let cid = u.definition.card_id;
        self.ability_granted(fid, tid, cid, "ignores_ward", "board")?;
        Ok(())
    }

    pub(super) fn execute_add_tribe(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let tid = self.find_board_entity(target_id)?.entity_id();
        let tribe_id = if effect.amount_expr.is_some() {
            let f = self.fr(fid)?;
            evaluate_expression(effect.amount_expr.as_ref(), Some(&self.bctx(f, target_id)))
        } else {
            effect.amount
        };
        let u = match self.find_board_entity_mut(tid)? {
            BoardCard::Unit(u) => u,
            _ => return Err(EngineError::invariant("add_tribe target must be a follower")),
        };
        if (1..32).contains(&tribe_id) {
            u.extra_tribes |= 1u32 << (tribe_id as u32);
        }
        Ok(())
    }
}
