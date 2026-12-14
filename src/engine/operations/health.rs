//! Damage and restoration to units and leaders.
use super::*;

impl Engine {
    pub(super) fn execute_heal_leader(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let frame = self.fr(fid)?;
        let controller = frame.controller;
        let source_entity_id = frame.source_entity_id;
        let source_card_id = frame.source_card_id;
        let ti = target_id.filter(|&t| t < 0).map_or(controller, leader_index_from_target_id);
        let tp = self.pm(ti);
        let before = tp.health;
        tp.health = tp.max_health.min(tp.health + effect.amount);
        let actual = tp.health - before;
        if actual > 0 {
            self.note_unique_payoff(controller, effect);
        }
        // Official Shadowverse WB fires LeaderHealed even at full HP (actual == 0)
        // whenever a positive heal is executed (verified live in replay 10b3f9f780
        // Steps 34/35/61: 10563110 至圣威仪, 10961110 条规成员, 10361120 圣骑士团员).
        if effect.amount > 0 {
            let mut ev = GameEvent::new(EventType::LeaderHealed, ti);
            ev.source_id = source_entity_id;
            ev.amount = actual;
            ev.metadata = dict! {"card_id" => source_card_id, "requested_amount" => effect.amount};
            self.emit(ev);
        }
        Ok(())
    }

    pub(super) fn execute_heal_unit(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        use EffectKind as K;
        let frame = self.fr(fid)?;
        let controller = frame.controller;
        let source_entity_id = frame.source_entity_id;
        let source_card_id = frame.source_card_id;
        let tid = target_id.ok_or_else(|| EngineError::invariant("Heal target must be a follower"))?;
        let owner = self.entity_owner(tid)?;
        let u = match self.find_board_entity_mut(tid)? {
            BoardCard::Unit(u) => u,
            _ => return Err(EngineError::invariant("Heal target must be a follower")),
        };
        let before = u.health;
        u.health = u.max_health.min(u.health + effect.amount);
        let actual = u.health - before;
        if actual > 0 {
            let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(tid))?));
            let mut ev = GameEvent::new(EventType::FollowerHealed, owner);
            ev.source_id = source_entity_id;
            ev.target_id = Some(tid);
            ev.amount = actual;
            ev.metadata = dict! {"card_id" => source_card_id, "target" => snap};
            self.emit(ev);
            if effect.kind == K::HealUnitAndLeader {
                let l = self.pm(controller);
                let lb = l.health;
                l.health = l.max_health.min(l.health + actual);
                let la = l.health - lb;
                let mut ev = GameEvent::new(EventType::LeaderHealed, controller);
                ev.source_id = source_entity_id;
                ev.amount = la;
                ev.metadata = dict! {"card_id" => source_card_id, "requested_amount" => actual};
                self.emit(ev);
            }
        }
        Ok(())
    }

    pub(super) fn execute_damage_leader(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let frame = self.fr(fid)?;
        let controller = frame.controller;
        let ti = if let Some(id @ -2..=-1) = target_id {
            leader_index_from_target_id(id)
        } else if effect.target == TargetKind::EnemyLeader {
            1 - controller
        } else {
            controller
        };
        let is_enemy = ti != controller;
        let dt = if is_enemy { DamageType::Effect } else { DamageType::Ability };
        let dealer = combat::DamageSource::effect(frame);
        self.apply_damage_from(dealer, None, effect.amount, dt, controller, None, Some(ti))?;
        self.ability_damage_breaks_ambush(dealer.entity_id, effect.amount)?;
        Ok(())
    }

    pub(super) fn execute_damage_unit(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let frame = self.fr(fid)?;
        let controller = frame.controller;
        let dealer = combat::DamageSource::effect(frame);
        if let Some(id @ -2..=-1) = target_id {
            let ti = leader_index_from_target_id(id);
            self.apply_damage_from(dealer, None, effect.amount, DamageType::Effect, controller, None, Some(ti))?;
            self.ability_damage_breaks_ambush(dealer.entity_id, effect.amount)?;
            return Ok(());
        }
        let tid = target_id.ok_or_else(|| EngineError::invariant("Damage target must be a follower"))?;
        if !self.find_board_entity(Some(tid))?.is_unit() {
            return Err(EngineError::invariant("Damage target must be a follower"));
        }
        let hit = self.apply_damage_from(dealer, Some(tid), effect.amount, DamageType::Effect, controller, None, None)?;
        if hit.actual_amount > 0 || hit.barrier_consumed {
            self.note_unique_payoff(controller, effect);
        }
        self.ability_damage_breaks_ambush(dealer.entity_id, effect.amount)?;
        Ok(())
    }

    pub fn execute_distribute_damage(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let mut remaining = effect.amount.max(0);
        if remaining == 0 {
            return Ok(());
        }
        let controller = self.fr(fid)?.controller;
        let dealer = combat::DamageSource::effect(self.fr(fid)?);
        let tp = 1 - controller;
        let followers: Vec<(i64, i64)> =
            self.p(tp).board.iter().filter_map(|e| e.as_unit()).map(|u| (u.entity_id, u.health)).collect();
        let mut alloc: Vec<(i64, i64)> = vec![];
        for (id, h) in &followers {
            if remaining <= 0 {
                break;
            }
            // Allocate against current defense before any prevention. Only
            // an explicit leader target receives unassigned damage.
            let amount = remaining.min((*h).max(0));
            if amount > 0 {
                alloc.push((*id, amount));
                remaining -= amount;
            }
        }
        let mut dealt = 0;
        for (id, amount) in alloc {
            self.apply_damage_from(dealer, Some(id), amount, DamageType::Effect, controller, None, None)?;
            dealt += amount;
        }
        if effect.include_leader && remaining > 0 {
            self.apply_damage_from(dealer, None, remaining, DamageType::Effect, controller, None, Some(tp))?;
            dealt += remaining;
        }
        self.ability_damage_breaks_ambush(dealer.entity_id, dealt)?;
        Ok(())
    }

    pub(super) fn execute_set_leader_max_health(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        use EffectKind as K;
        let frame = self.fr(fid)?;
        let controller = frame.controller;
        let source_entity_id = frame.source_entity_id;
        let source_card_id = frame.source_card_id;
        let ti = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
        let p = self.pm(ti);
        let pm = p.max_health;
        let ph = p.health;
        p.max_health = if effect.kind == K::SetLeaderMaxHealth && effect.mode == Some(CostChangeMode::HalveRoundUp) {
            1.max((pm + 1).div_euclid(2))
        } else if effect.kind == K::SetLeaderMaxHealth {
            effect.amount
        } else {
            1.max(pm + effect.amount)
        };
        p.health = p.health.min(p.max_health);
        let (cm, ch) = (p.max_health, p.health);
        let mut ev = GameEvent::new(EventType::LeaderMaxHealthChanged, ti);
        ev.source_id = source_entity_id;
        ev.amount = cm - pm;
        ev.metadata = dict! {
            "source_card_id" => source_card_id,
            "requested_amount" => effect.amount,
            "applied_amount" => cm - pm,
            "previous_max_health" => pm,
            "current_max_health" => cm,
            "previous_health" => ph,
            "current_health" => ch,
        };
        self.emit(ev);
        Ok(())
    }
}
