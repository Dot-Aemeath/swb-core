//! Player resources, evolution points and counters.
use super::*;

impl Engine {
    pub(super) fn execute_restore_mana(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let frame = self.fr(fid)?;
        let controller = frame.controller;
        let cap = self.effective_mana_cap(controller);
        let p = self.pm(controller);
        let restored = effect.amount.min(cap - p.mana);
        p.mana += restored;
        self.record_mana_effect(controller, "mana_restored", restored, effect.amount);
        if restored > 0 {
            self.note_unique_payoff(controller, effect);
        }
        Ok(())
    }

    pub(super) fn execute_restore_evolution_points(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        use EffectKind as K;
        let frame = self.fr(fid)?;
        let controller = frame.controller;
        let source_entity_id = frame.source_entity_id;
        let source_card_id = frame.source_card_id;
        let is_super = effect.kind == K::RestoreSuperEvolutionPoints;
        let maximum = if is_super { self.cfg.starting_super_evolution_points } else { self.cfg.starting_evolution_points };
        let p = self.pm(controller);
        let slot = if is_super { &mut p.super_evolution_points } else { &mut p.evolution_points };
        let before = *slot;
        let after = maximum.min(before + effect.amount);
        *slot = after;
        let et = if is_super { EventType::SuperEvolutionPointsRestored } else { EventType::EvolutionPointsRestored };
        let mut ev = GameEvent::new(et, controller);
        ev.source_id = source_entity_id;
        ev.amount = after - before;
        ev.metadata = dict! {
            "source_card_id" => source_card_id,
            "requested_amount" => effect.amount,
            "before" => before,
            "after" => after,
            "maximum" => maximum,
        };
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_change_max_mana(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let frame = self.fr(fid)?;
        let controller = frame.controller;
        let source_entity_id = frame.source_entity_id;
        let source_card_id = frame.source_card_id;
        let ti = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
        let max_mana = self.cfg.max_mana;
        let p = self.pm(ti);
        let bm = p.max_mana;
        let bmana = p.mana;
        p.max_mana = 0.max(max_mana.min(bm + effect.amount));
        let cap = self.effective_mana_cap(ti);
        let p = self.pm(ti);
        p.mana = p.mana.min(cap);
        let (am, amana) = (p.max_mana, p.mana);
        let mut ev = GameEvent::new(EventType::MaxManaChanged, ti);
        ev.source_id = source_entity_id;
        ev.metadata = dict! {
            "source_card_id" => source_card_id,
            "requested_amount" => effect.amount,
            "applied_amount" => am - bm,
            "before_max_mana" => bm,
            "after_max_mana" => am,
            "before_mana" => bmana,
            "after_mana" => amana,
        };
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_add_union_burst_gauge(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let frame = self.fr(fid)?;
        let controller = frame.controller;
        let source_entity_id = frame.source_entity_id;
        let source_card_id = frame.source_card_id;
        let (owner, hi) = self.find_hand_card_with_owner(target_id)?;
        if owner != controller {
            return Err(EngineError::invariant("Union Burst gauge target must be in the controller's hand"));
        }
        let cid = self.p(owner).hand[hi].card_id();
        if rb().union_bursts_for(cid).is_empty() {
            return Ok(());
        }
        let ts = self.p(owner).turns_started;
        if self.p(owner).hand[hi].public_known && self.public_hand_effect(effect, fid, owner, hi)? {
            self.pm(owner).hand[hi].public_runtime_mut().union_bonus += effect.amount;
        }
        let hc = &mut self.pm(owner).hand[hi];
        let before = hc.union_burst_gauge(ts);
        hc.union_burst_gauge_bonus += effect.amount;
        let after = hc.union_burst_gauge(ts);
        let heid = hc.entity_id;
        let mut ev = GameEvent::new(EventType::UnionBurstGaugeChanged, owner);
        ev.source_id = source_entity_id;
        ev.target_id = Some(heid);
        ev.amount = effect.amount;
        ev.metadata = dict! {
            "card_id" => cid,
            "gauge_before" => before,
            "gauge_after" => after,
            "source_card_id" => source_card_id,
        };
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_add_combo(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        if effect.amount < 0 {
            return Err(EngineError::invariant("add_combo amount must be non-negative"));
        }
        let f = self.fr(fid)?;
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let pi = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
        self.record_combo(pi, effect.amount, Some(scid), seid, "effect");
        Ok(())
    }

    pub(super) fn execute_add_shadows(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        if effect.amount < 0 {
            return Err(EngineError::invariant("add_shadows amount must be non-negative"));
        }
        if effect.amount == 0 {
            return Ok(());
        }
        let f = self.fr(fid)?;
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let pi = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
        let p = self.pm(pi);
        let before = p.shadows;
        p.add_shadows(effect.amount);
        let after = p.shadows;
        let mut ev = GameEvent::new(EventType::ShadowsChanged, pi);
        ev.source_id = seid;
        ev.amount = effect.amount;
        ev.metadata = dict! {
            "change" => "gain",
            "shadows_before" => before,
            "shadows_after" => after,
            "source_card_id" => scid,
            "target_player" => pi,
        };
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_spend_mana(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let f = self.fr(fid)?.clone();
        if self.p(f.controller).mana < effect.amount {
            return Ok(());
        }
        self.commit_extra_pp_for_cost(f.controller, effect.amount);
        self.pm(f.controller).mana -= effect.amount;
        self.record_mana_effect(f.controller, "mana_spent_by_effect", effect.amount, effect.amount);
        if !effect.earth_rite_operations.is_empty() {
            self.queue_effects_from_frame(&f, effect.earth_rite_operations.clone(), "消耗能量点", None)?;
        }
        Ok(())
    }
}
