//! Earth sigil stacks and Earth Rite.
use super::*;

impl Engine {
    fn emit_earth_sigils_changed(
        &mut self,
        pi: i64,
        source_id: Option<i64>,
        before: i64,
        after: i64,
        change: &'static str,
        scid: Option<i64>,
    ) {
        let mut ev = GameEvent::new(EventType::EarthSigilsChanged, pi);
        ev.source_id = source_id;
        ev.amount = (after - before).abs();
        ev.metadata = dict! {
            "change" => change,
            "earth_sigils_before" => before,
            "earth_sigils_after" => after,
            "source_card_id" => scid,
        };
        self.emit(ev);
    }

    pub fn initialize_earth_sigil(&mut self, amulet_id: i64, pi: i64) -> RuleResult {
        self.initialize_earth_sigil_n(amulet_id, pi, 1)?;
        Ok(())
    }

    /// Initialize an entering Clue / Earth Sigil amulet's own counter
    /// immediately, and schedule absorption of any older allied Clue / Earth
    /// Sigil amulets for after the enclosing skill frame finishes (or run it
    /// immediately when no skill frame is active, e.g. playing a vanilla Clue
    /// amulet from hand).
    fn initialize_earth_sigil_n(&mut self, amulet_id: i64, pi: i64, initial_count: i64) -> RuleResult {
        let mut needs_merge = false;
        if matches!(
            self.try_find_board_entity(amulet_id),
            Some(e) if Self::is_clue_amulet(e) && e.as_amulet().is_some_and(|a| a.clue_count == 0)
        ) {
            if let Some(a) = self.find_board_entity_mut(amulet_id)?.as_amulet_mut() {
                a.clue_count = 1;
            }
            needs_merge = true;
        }
        if initial_count <= 0 {
            return Err(EngineError::invariant("Earth Sigil initial count must be positive"));
        }
        if matches!(self.try_find_board_entity(amulet_id), Some(e) if Self::is_earth_sigil_amulet(e)) {
            let before: i64 = self
                .p(pi)
                .board
                .iter()
                .filter(|e| Self::is_earth_sigil_amulet(e) && e.entity_id() != amulet_id)
                .filter_map(BoardCard::as_amulet)
                .map(|a| a.earth_sigil_count)
                .sum();
            if let Some(BoardCard::Amulet(a)) = self.pm(pi).board.iter_mut().find(|e| e.entity_id() == amulet_id) {
                a.earth_sigil_count = initial_count;
            }
            self.emit_earth_sigils_changed(pi, Some(amulet_id), before, before + initial_count, "enter", None);
            needs_merge = true;
        }
        if !needs_merge {
            return Ok(());
        }
        let owner_idx = self
            .state
            .effect_stack
            .iter()
            .rposition(|f| !f.is_subframe)
            .or_else(|| self.state.effect_stack.len().checked_sub(1));
        if let Some(idx) = owner_idx {
            let dm = &mut self.state.effect_stack[idx].deferred_merges;
            if !dm.contains(&(amulet_id, pi)) {
                dm.push((amulet_id, pi));
            }
        } else {
            self.merge_stacking_amulet(amulet_id, pi)?;
        }
        Ok(())
    }

    pub fn merge_stacking_amulet(&mut self, amulet_id: i64, pi: i64) -> RuleResult {
        if self.board_index(pi, amulet_id).is_none() {
            return Ok(());
        }
        if matches!(self.try_find_board_entity(amulet_id), Some(e) if Self::is_clue_amulet(e)) {
            self.merge_clue(amulet_id, pi)?;
        }
        if self.board_index(pi, amulet_id).is_none() {
            return Ok(());
        }
        if !matches!(self.try_find_board_entity(amulet_id), Some(e) if Self::is_earth_sigil_amulet(e)) {
            return Ok(());
        }
        let existing: Vec<i64> = self
            .p(pi)
            .board
            .iter()
            .filter(|e| Self::is_earth_sigil_amulet(e) && e.entity_id() != amulet_id)
            .map(BoardCard::entity_id)
            .collect();
        if existing.is_empty() {
            return Ok(());
        }
        let mut before = 0;
        let mut merged = vec![];
        for id in existing {
            let Some(idx) = self.board_index(pi, id) else { continue };
            let e = self.remove_board_at(pi, idx);
            before +=
                e.as_amulet().ok_or_else(|| EngineError::invariant("earth sigil is not an amulet"))?.earth_sigil_count;
            let def = e.definition();
            hist_mut(&mut self.pm(pi).banished).push(def);
            merged.push(e.entity_id());
            let snap = Val::Board(ObjRef::of(&e));
            let mut ev = GameEvent::new(EventType::CardBanished, pi);
            ev.source_id = Some(e.entity_id());
            ev.metadata = dict! {"source" => snap.clone(), "cause" => "earth_sigil_merge"};
            self.emit(ev);
            let mut ev = GameEvent::new(EventType::EntityLeftPlay, pi);
            ev.source_id = Some(e.entity_id());
            ev.metadata = dict! {
                "source" => snap,
                "definition" => Val::Card(def),
                "card_id" => def.card_id,
                "card_type" => Val::Str(def.card_type.clone()),
                "owner" => pi,
                // Absorption is a banish, as for Clues. Its public record keeps the
                // specific cause; reactions to a banished card must still trigger.
                "cause" => "banish",
            };
            self.emit(ev);
        }
        let mut after = before;
        if let Some(BoardCard::Amulet(a)) = self.pm(pi).board.iter_mut().find(|e| e.entity_id() == amulet_id) {
            a.earth_sigil_count += before;
            after = a.earth_sigil_count;
        }
        if !merged.is_empty() {
            let mut ev = GameEvent::new(EventType::EarthSigilsMerged, pi);
            ev.source_id = Some(amulet_id);
            ev.amount = after;
            ev.metadata = dict! {
                "merged_entity_ids" => Val::ints(&merged),
                "earth_sigils_before" => before,
                "earth_sigils_after" => after,
            };
            self.emit(ev);
        }
        Ok(())
    }

    fn earth_sigil_ids(&self, pi: i64) -> Vec<i64> {
        self.p(pi).board.iter().filter(|e| Self::is_earth_sigil_amulet(e)).map(|e| e.entity_id()).collect()
    }

    pub(super) fn execute_add_earth_sigils(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let amount = effect.amount;
        if amount <= 0 {
            return Ok(());
        }
        let f = self.fr(fid)?;
        let (controller, scid) = (f.controller, f.source_card_id);
        let sigils = self.earth_sigil_ids(controller);
        if let Some(&sid) = sigils.first() {
            let a = self.find_amulet_mut(sid)?;
            let before = a.earth_sigil_count;
            a.earth_sigil_count += amount;
            let after = a.earth_sigil_count;
            self.emit_earth_sigils_changed(controller, Some(sid), before, after, "gain", Some(scid));
            return Ok(());
        }
        if self.p(controller).board.len() >= self.cfg.max_board {
            return Ok(());
        }
        let token = match rb().card(EARTH_SIGIL_TOKEN_CARD_ID) {
            None => {
                return Err(EngineError::invariant(format!(
                    "Card {EARTH_SIGIL_TOKEN_CARD_ID} not found for Earth Sigil token"
                )))
            }
            Some(t) => t,
        };
        if !token.is_amulet || !token.has_ability(AbilityKeyword::EarthSigil) {
            return Err(EngineError::invariant("Earth Sigil token definition is invalid"));
        }
        let eid = self.state.allocate_entity_id();
        let mut a = Amulet::new(token, eid, CardOrigin::Token).with_oid(self.new_oid());
        a.countdown = rb().countdown_for(token.card_id);
        a.entered_turn = self.turn();
        self.pm(controller).board.push(BoardCard::Amulet(a));
        let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(eid))?));
        let mut ev = GameEvent::new(EventType::AmuletEntered, controller);
        ev.source_id = Some(eid);
        ev.metadata = dict! {"source" => snap, "origin" => "token", "token" => true, "via" => "earth_sigil_gain"};
        self.emit(ev);
        self.initialize_earth_sigil_n(eid, controller, amount)?;
        Ok(())
    }

    pub(super) fn execute_earth_rite(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let f = self.fr(fid)?.clone();
        let sigils = self.earth_sigil_ids(f.controller);
        let sid = match sigils.first() {
            None => return Ok(()),
            Some(&s) => s,
        };
        let cost = effect.amount;
        let a = self.find_amulet_mut(sid)?;
        let before = a.earth_sigil_count;
        if before < cost {
            return Ok(());
        }
        a.earth_sigil_count -= cost;
        let after = a.earth_sigil_count;
        let mut ev = GameEvent::new(EventType::EarthRiteActivated, f.controller);
        ev.source_id = f.source_entity_id;
        ev.amount = cost;
        ev.metadata = dict! {
            "earth_sigils_before" => before,
            "earth_sigils_after" => after,
            "earth_sigil_entity_id" => sid,
            "source_card_id" => f.source_card_id,
        };
        self.emit(ev);
        self.emit_earth_sigils_changed(f.controller, Some(sid), before, after, "spend", Some(f.source_card_id));
        if after == 0 {
            self.find_amulet_mut(sid)?.pending_destroy = true;
        }
        self.queue_effects_from_frame(&f, effect.earth_rite_operations.clone(), "土之秘术", None)?;
        Ok(())
    }
}
