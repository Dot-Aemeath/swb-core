//! Stat modifiers, stat replacement and countdown changes.
use super::*;

impl Engine {
    /// Keep a publicly deducible swap independent of earlier private buffs.
    pub(super) fn execute_swap_stats(&mut self, fid: u64, target_id: Option<i64>) -> RuleResult {
        let controller = self.fr(fid)?.controller;
        let (owner, hi) = self.find_hand_card_with_owner(target_id)?;
        if owner != controller {
            return Err(EngineError::invariant("Hand stat swap target belongs to the wrong player"));
        }
        let hc = &self.p(owner).hand[hi];
        if !hc.definition.is_follower {
            return Err(EngineError::invariant("Hand stat swap target must be a follower"));
        }
        let base = (hc.definition.attack.unwrap_or(0), hc.definition.life.unwrap_or(0));
        let sum = |(atk, hp), m: &StatModifier| (atk + m.attack_delta, hp + m.health_delta);
        let swap = |(atk, hp): (i64, i64)| (hp.max(1) - atk, atk.max(0) - hp);
        let actual = swap(hc.stat_modifiers.iter().fold(base, sum));
        let public = self.public_self_listener(self.fr(fid)?, hc).then(|| swap(hc.public_stat_modifiers().fold(base, sum)));
        let mut add = |(attack_delta, health_delta), visible| {
            let modifier_id = self.allocate_modifier_id();
            let h = &mut self.pm(owner).hand[hi];
            if visible {
                h.record_public_modifier(modifier_id);
            }
            h.add_stat_modifier(StatModifier {
                modifier_id,
                attack_delta,
                health_delta,
                lifetime: ModifierLifetime::PERMANENT,
            });
        };
        if let Some(known) = public {
            add(known, true);
            // The residual restores the true result without revealing
            // the selected target through the public swap's deltas.
            if actual != known {
                add((actual.0 - known.0, actual.1 - known.1), false);
            }
        } else {
            add(actual, false);
        }
        Ok(())
    }

    pub(super) fn execute_set_stats(&mut self, effect: &OpRef, _fid: u64, target_id: Option<i64>) -> RuleResult {
        let tid = self.find_board_entity(target_id)?.entity_id();
        let u = match self.find_board_entity_mut(tid)? {
            BoardCard::Unit(u) => u,
            _ => return Err(EngineError::invariant("SET_STATS target must be a follower")),
        };
        // amount_expr / secondary_expr were resolved by `_checked_execute`.
        let a = if effect.set_attack { Some(effect.amount.max(0)) } else { None };
        let h = if effect.set_health { Some(effect.secondary_amount.max(1)) } else { None };
        u.set_stats(a, h);
        Ok(())
    }

    pub(super) fn execute_buff_unit(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let frame = self.fr(fid)?;
        let controller = frame.controller;
        let source_entity_id = frame.source_entity_id;
        let source_card_id = frame.source_card_id;
        let tid = match target_id.or(source_entity_id) {
            Some(t) => t,
            None => return Err(EngineError::invariant("Buff target must be a follower")),
        };
        if !self.find_board_entity(Some(tid))?.is_unit() {
            return Err(EngineError::invariant("Buff target must be a follower"));
        }
        let mid = self.allocate_modifier_id();
        let m = StatModifier {
            modifier_id: mid,
            attack_delta: effect.amount,
            health_delta: effect.secondary_amount,
            lifetime: ModifierLifetime::for_effect(effect.duration, controller, self.state.active_player()),
        };
        self.find_unit_mut(tid)?.add_stat_modifier(m);
        let owner = self.entity_owner(tid)?;
        let def = self.find_board_entity(Some(tid))?.definition();
        if effect.amount > 0 || effect.secondary_amount > 0 {
            let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(tid))?));
            let mut ev = GameEvent::new(EventType::FollowerStatsIncreased, owner);
            ev.source_id = Some(tid);
            ev.amount = effect.amount.max(0);
            ev.metadata = dict! {
                "source" => snap,
                "card_id" => def.card_id,
                "attack_delta" => effect.amount.max(0),
                "health_delta" => effect.secondary_amount.max(0),
                "effect_source_card_id" => source_card_id,
                "effect_source_entity_id" => source_entity_id,
            };
            self.emit(ev);
        }
        if effect.amount < 0 || effect.secondary_amount < 0 {
            let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(tid))?));
            let mut ev = GameEvent::new(EventType::FollowerStatsDecreased, owner);
            ev.source_id = Some(tid);
            ev.amount = 0.max(-effect.amount).max(-effect.secondary_amount);
            ev.metadata = dict! {
                "source" => snap,
                "card_id" => def.card_id,
                "attack_delta" => effect.amount.min(0),
                "health_delta" => effect.secondary_amount.min(0),
                "effect_source_card_id" => source_card_id,
                "effect_source_entity_id" => source_entity_id,
            };
            self.emit(ev);
        }
        Ok(())
    }

    pub(super) fn execute_buff_hand_card(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let frame = self.fr(fid)?;
        let controller = frame.controller;
        let source_entity_id = frame.source_entity_id;
        let source_card_id = frame.source_card_id;
        let (owner, hi) = self.find_hand_card_with_owner(target_id)?;
        let expected = if matches!(effect.target, TargetKind::RandomEnemyHand | TargetKind::AllEnemyHand) {
            1 - controller
        } else {
            controller
        };
        if owner != expected {
            return Err(EngineError::invariant("Hand stat buff target belongs to the wrong player"));
        }
        if !self.p(owner).hand[hi].definition.is_follower {
            return Err(EngineError::invariant("Hand stat buff target must be a follower"));
        }
        let mid = self.allocate_modifier_id();
        let m = StatModifier {
            modifier_id: mid,
            attack_delta: effect.amount,
            health_delta: effect.secondary_amount,
            lifetime: ModifierLifetime::for_effect(effect.duration, controller, self.state.active_player()),
        };
        if self.public_hand_effect(effect, fid, owner, hi)? {
            self.pm(owner).hand[hi].record_public_modifier(mid);
        }
        let hc = &mut self.pm(owner).hand[hi];
        hc.add_stat_modifier(m);
        let (heid, hcid) = (hc.entity_id, hc.card_id());
        if effect.amount > 0 || effect.secondary_amount > 0 {
            let mut ev = GameEvent::new(EventType::HandFollowerStatsIncreased, owner);
            ev.source_id = source_entity_id;
            ev.target_id = Some(heid);
            ev.amount = effect.amount.max(0);
            ev.metadata = dict! {
                "card_id" => hcid,
                "attack_delta" => effect.amount.max(0),
                "health_delta" => effect.secondary_amount.max(0),
                "effect_source_card_id" => source_card_id,
                "effect_source_entity_id" => source_entity_id,
            };
            self.emit(ev);
        }
        Ok(())
    }

    pub(super) fn execute_countdown_change(
        &mut self,
        effect: &OpRef,
        fid: u64,
        target_id: Option<i64>,
        sign: i64,
    ) -> RuleResult {
        let delta = sign * effect.amount;
        let tid = match target_id {
            Some(t) if effect.amount > 0 => t,
            _ => return Ok(()),
        };
        let f = self.fr(fid)?;
        let (scid, seid) = (f.source_card_id, f.source_entity_id);
        if self.try_find_board_entity(tid).is_none() {
            let owner = match (0..2).find(|&o| self.p(o).emblems.iter().any(|e| e.entity_id == tid)) {
                None => return Ok(()),
                Some(o) => o,
            };
            let e = self.pm(owner).emblems.iter_mut().find(|e| e.entity_id == tid).unwrap();
            let prev = match e.countdown {
                None => return Ok(()),
                Some(c) => c,
            };
            e.countdown_before = Some(prev);
            let now = (prev + delta).max(0);
            e.countdown = Some(now);
            let (emid, escid) = (e.emblem_id.clone(), e.definition.source_card_id);
            let mut ev = GameEvent::new(EventType::EmblemCountdownChanged, owner);
            ev.source_id = Some(tid);
            ev.amount = now - prev;
            ev.metadata = dict! {
                "emblem_id" => Val::Str(emid),
                "entity_id" => tid,
                "source_card_id" => escid,
                "controller" => owner,
                "countdown_before" => prev,
                "countdown_after" => now,
                "effect_source_card_id" => scid,
                "effect_source_entity_id" => seid,
            };
            self.emit(ev);
            if now == 0 {
                self.expire_emblem(owner, tid)?;
            }
            return Ok(());
        }
        let owner = self.entity_owner(tid)?;
        let a = match self.find_board_entity_mut(tid)? {
            BoardCard::Amulet(a) if a.countdown.is_some() && !a.pending_destroy => a,
            _ => return Ok(()),
        };
        let prev = a.countdown.unwrap();
        let now = (prev + delta).max(0);
        a.countdown = Some(now);
        let cid = a.definition.card_id;
        let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(tid))?));
        let mut ev = GameEvent::new(EventType::AmuletCountdownChanged, owner);
        ev.source_id = Some(tid);
        ev.amount = now - prev;
        ev.metadata = dict! {
            "source" => snap,
            "card_id" => cid,
            "countdown_before" => prev,
            "countdown_after" => now,
            "effect_source_card_id" => scid,
            "effect_source_entity_id" => seid,
        };
        self.emit(ev);
        if now == 0 {
            self.find_amulet_mut(tid)?.pending_destroy = true;
        }
        Ok(())
    }
}
