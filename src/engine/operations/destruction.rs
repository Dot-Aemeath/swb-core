//! Board destruction, banishment and discard.
use super::*;

impl Engine {
    pub(super) fn execute_destroy(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let frame = self.fr(fid)?;
        let controller = frame.controller;
        let source_entity_id = frame.source_entity_id;
        let source_card_id = frame.source_card_id;
        let tid = match target_id {
            Some(t) if self.try_find_board_entity(t).is_some() => t,
            _ => return Err(EngineError::invariant(format!("Entity {:?} is not on the board", target_id))),
        };
        let snap = if effect.bind_successful_targets { Some(self.bound_target_snapshot(tid)?) } else { None };
        if self.find_board_entity(Some(tid))?.is_unit() {
            if !self.attempt_effect_destroy_unit(tid, controller, source_entity_id, Some(source_card_id))? {
                return Ok(());
            }
            // The single-target and all-target modes can look
            // identical. Two destroyed followers distinguish them.
            if effect.target == TargetKind::AllEnemyUnits
                && !effect.conditions.is_empty()
                && self.p(1 - controller).board.iter().filter(|b| b.is_unit() && b.pending_death()).nth(1).is_some()
            {
                self.note_unique_payoff(controller, effect);
            }
        } else {
            if Self::is_earth_sigil_amulet(self.find_board_entity(Some(tid))?) {
                let mut ev = GameEvent::new(EventType::EarthSigilDestroyPrevented, controller);
                ev.source_id = source_entity_id;
                ev.target_id = Some(tid);
                ev.metadata = dict! {"source_card_id" => source_card_id};
                self.emit(ev);
                return Ok(());
            }
            self.find_amulet_mut(tid)?.pending_destroy = true;
        }
        if effect.bind_successful_targets {
            if let Some(s) = snap {
                let tk = effect.target_key.clone().unwrap_or_else(|| "".into());
                let f = self.fr(fid)?;
                let mut ids: Vec<i64> = f.binding_ids(&tk).unwrap_or_default();
                let mut snaps: Vec<BoundTargetSnapshot> = f.binding_snapshots(&tk).cloned().unwrap_or_default();
                ids.push(tid);
                snaps.push(s);
                self.bind_targets(fid, &tk, &ids, effect, Some(snaps))?;
            }
        }
        Ok(())
    }

    /// `destroy_same_name`: effect-destroy every enemy follower sharing the
    /// bound snapshot's name.
    pub(super) fn execute_destroy_same_name(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let Some(snap) = self.bound_snapshot_for_effect(effect, fid, target_id)? else { return Ok(()) };
        let f = self.fr(fid)?;
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let ids: Vec<i64> = self
            .p(1 - controller)
            .board
            .iter()
            .filter(|e| e.is_unit() && e.definition().name == snap.card_name)
            .map(|e| e.entity_id())
            .collect();
        for id in ids {
            let alive = matches!(self.try_find_board_entity(id), Some(BoardCard::Unit(u)) if u.health > 0);
            if alive {
                self.attempt_effect_destroy_unit(id, controller, seid, Some(scid))?;
            }
        }
        Ok(())
    }

    /// `banish_hand`: the card leaves the hand for the banished zone; no
    /// leave-play events.
    pub(super) fn execute_banish_hand(&mut self, fid: u64, target_id: Option<i64>) -> RuleResult {
        let Some(t) = target_id else { return Ok(()) };
        let f = self.fr(fid)?;
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let Some(i) = self.find_hand_card(controller, t) else { return Ok(()) };
        self.private_hand_exit(controller, i, false);
        let p = self.pm(controller);
        let hc = p.hand.remove(i);
        hist_mut(&mut p.banished).push(hc.definition);

        // Like a deck banish, this belongs to the private replay. No
        // board snapshot, EntityLeftPlay event or Banished ability.
        let mut ev = GameEvent::new(EventType::CardBanished, controller);
        ev.source_id = seid;
        ev.target_id = Some(hc.entity_id);
        ev.metadata = dict! {
            "source_card_id" => scid,
            "card_id" => hc.card_id(),
            "definition" => Val::Card(hc.definition),
            "from_zone" => "hand",
            "current_cost" => hc.current_cost(),
        };
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_banish_same_name(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let snap = match self.bound_snapshot_for_effect(effect, fid, target_id)? {
            None => return Ok(()),
            Some(s) => s,
        };
        let opp = 1 - self.fr(fid)?.controller;
        let ids: Vec<i64> = self
            .p(opp)
            .board
            .iter()
            .filter(|e| e.is_unit() && e.definition().name == snap.card_name)
            .map(|e| e.entity_id())
            .collect();
        for id in ids {
            if let Some(owner) = self.try_entity_owner(id) {
                self.banish_board_entity(id, owner, None)?;
            }
        }
        Ok(())
    }

    pub(super) fn execute_discard(&mut self, target_id: Option<i64>, fid: u64) -> RuleResult {
        let tid = match target_id {
            None => return Ok(()),
            Some(t) => t,
        };
        let controller = self.fr(fid)?.controller;
        let idx = match self.find_hand_card(controller, tid) {
            None => return Ok(()),
            Some(i) => i,
        };
        let hc = self.p(controller).hand[idx].clone();
        let def = hc.definition;
        let cost = hc.current_cost();
        let origin = self.record_visible_hand_exit(controller, idx, None);
        let p = self.pm(controller);
        p.hand.remove(idx);
        let token = def.is_token() || origin == CardOrigin::Token;
        self.send_to_graveyard_full(
            controller,
            def,
            "discard",
            Some(tid),
            origin.is_derived(),
            origin,
            token,
            hc.source_origin,
        );
        let mut ev = GameEvent::new(EventType::CardDiscarded, controller);
        ev.source_id = Some(tid);
        ev.metadata = dict! {
            "card_id" => def.card_id,
            "card" => Val::Card(def),
            "source" => Val::Hand(Box::new(hc.clone())),
            "origin" => origin.as_str(),
            "cost" => cost,
        };
        self.emit(ev);
        if !rb().operations_for(def.card_id, Trigger::Discarded).is_empty() {
            // Put the trigger on the enclosing ability. A choose-one,
            // replayed fanfare, or other inline branch can still be pending.
            let stack = &mut self.state.effect_stack;
            let here = stack.iter().rposition(|f| f.fid == fid).expect("discard needs its resolving frame");
            let at = stack[..=here].iter().rposition(|f| !f.is_subframe).unwrap_or(here);
            stack[at].deferred_discards.push_back(DiscardTrigger {
                card: def,
                entity_id: tid,
                cost,
                spellboost: hc.spellboost_count,
            });
        }
        Ok(())
    }
}
