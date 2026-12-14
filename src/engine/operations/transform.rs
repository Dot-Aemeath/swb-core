//! Replace a definition in play, hand or deck.
use super::*;

impl Engine {
    fn transformed_md(snap: Val, old: Card, new: Card) -> crate::val::Dict {
        dict! {
            "source" => snap,
            "old_definition" => Val::Card(old),
            "new_definition" => Val::Card(new),
            "old_card_id" => old.card_id,
            "new_card_id" => new.card_id,
            "old_card_type" => Val::Str(old.card_type.clone()),
            "new_card_type" => Val::Str(new.card_type.clone()),
        }
    }

    pub(super) fn execute_transform(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let rid = match effect.card_id {
            None => return Err(EngineError::invariant("TRANSFORM requires a card_id")),
            Some(c) => c,
        };
        let replacement = match rb().card(rid) {
            None => return Err(EngineError::invariant(format!("Card {rid} not found for TRANSFORM"))),
            Some(c) => c,
        };
        self.execute_transform_to(effect, fid, target_id, replacement)?;
        Ok(())
    }

    fn execute_transform_to(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>, replacement: Card) -> RuleResult {
        let controller = self.fr(fid)?.controller;
        if let Some(hi) = target_id.and_then(|t| self.find_hand_card(controller, t)) {
            let hidden = !self.p(controller).hand[hi].public_known;
            // A threshold on a private hand listener (做作业啦！) does not
            // publicly announce that the card existed or changed. Conditional
            // all/random transforms likewise reveal no number of matches.
            let visible = !hidden
                || !matches!(effect.target, TargetKind::EventSource | TargetKind::AllOwnHand | TargetKind::RandomOwnHand);
            let prior = self.p(controller).hand[hi]
                .copy_source
                .as_ref()
                .filter(|s| hidden && effect.target == TargetKind::EventSource && s.candidate_owner.is_some())
                .cloned();
            let mut ev = if matches!(effect.target, TargetKind::OwnHand | TargetKind::RandomOwnHand) {
                self.transform_chosen_hand_card(controller, hi, replacement, effect)
            } else {
                self.transform_hand_card_visible(controller, hi, replacement, false, visible)
            };
            if let Some(mut s) = prior {
                // This private threshold changed only the real card. The
                // observer's candidates advanced together before the event.
                std::sync::Arc::make_mut(&mut s).evolutions_base = 0;
                let h = &mut self.pm(controller).hand[hi];
                h.copy_source = Some(s);
                h.public_runtime = None;
            }
            // Ambiguous matches were retired before checking real costs
            // and boost counts. Keep a certain result in the known group.
            // Moving it to an anonymous physical slot could disclose its
            // order relative to earlier hidden draws.
            if !hidden && matches!(effect.target, TargetKind::AllOwnHand | TargetKind::EventSource) {
                let hc = &mut self.pm(controller).hand[hi];
                hc.public_known = true;
                hc.copy_source = None;
            }
            if let Some(mode) = effect.mode {
                let mid = self.allocate_modifier_id();
                let m = CostModifier {
                    modifier_id: mid,
                    mode,
                    amount: effect.amount,
                    lifetime: ModifierLifetime::for_effect(effect.duration, controller, self.state.active_player()),
                };
                let hc = &mut self.pm(controller).hand[hi];
                hc.record_public_modifier(mid);
                hc.cost_modifiers.push(m);
                let ca = hc.current_cost();
                ev.metadata.set("cost_after", ca);
                ev.metadata.set("cost_mode", mode.as_str());
                ev.metadata.set("cost_amount", effect.amount);
                ev.metadata.set("cost_duration", effect.duration.as_str());
            }
            self.emit(ev);
            return Ok(());
        }
        let tid = self.find_board_entity(target_id)?.entity_id();
        if !replacement.is_follower && !replacement.is_amulet {
            return Err(EngineError::invariant("TRANSFORM board replacement must be a follower or amulet"));
        }
        let owner = self.entity_owner(tid)?;
        let idx = self.board_index(owner, tid).unwrap();
        let target = &self.p(owner).board[idx];
        let old = target.definition();
        let prev = target.source_origin().unwrap_or(target.origin());
        let fused = target.fused_material_ids().clone();
        // A transform preserves targeting by entity ID. The new object starts
        // with its own attack budget and abilities (BTT_10531065-66).
        let oid = self.new_oid();
        let fresh = if replacement.is_amulet {
            let mut a = Amulet::new(replacement, tid, CardOrigin::Transformed).with_oid(oid);
            a.countdown = rb().countdown_for(replacement.card_id);
            a.entered_turn = self.turn();
            a.source_origin = Some(prev);
            a.fused_material_ids = fused;
            BoardCard::Amulet(a)
        } else {
            let mut u = Unit::try_summon(replacement, tid, CardOrigin::Transformed, Some(prev))
                .map_err(EngineError::invariant)?
                .with_oid(oid);
            u.fused_material_ids = fused;
            Self::apply_initial_keyword_overrides(&mut u);
            Self::apply_initial_passives(&mut u);
            u.synchronize_keyword_state();
            BoardCard::Unit(u)
        };
        self.replace_board_at(owner, idx, fresh);
        let snap = Val::Board(ObjRef::of(&self.p(owner).board[idx]));
        let mut ev = GameEvent::new(EventType::BoardCardTransformed, owner);
        ev.source_id = Some(tid);
        ev.metadata = Self::transformed_md(snap, old, replacement);
        self.emit(ev);
        if replacement.is_amulet {
            self.initialize_earth_sigil(tid, owner)?;
        }
        Ok(())
    }

    pub(super) fn execute_transform_hand_from_random_enemy_deck(
        &mut self,
        effect: &OpRef,
        fid: u64,
        target_id: Option<i64>,
    ) -> RuleResult {
        let f = self.fr(fid)?;
        let (controller, scid) = (f.controller, f.source_card_id);
        let hi = match target_id.and_then(|t| self.find_hand_card(controller, t)) {
            None => return Ok(()),
            Some(i) => i,
        };
        if self.p(1 - controller).deck.is_empty() {
            return Ok(());
        }
        let n = self.p(1 - controller).deck.len();
        let pick = self.rng.choice_index(n);
        let sel = self.p(1 - controller).deck[pick].clone();
        let (candidates, states) = self.deck_copy_candidates(1 - controller);
        let mut ev = self.transform_chosen_hand_card(controller, hi, sel.card, effect);
        if let Some(m) = &sel.mods {
            self.apply_deck_mods_to_hand(controller, hi, m);
        }
        // Random result: the deck owner knows only its deck contents.
        self.mark_private_copy_from(controller, hi, candidates, Some(1 - controller));
        std::sync::Arc::make_mut(
            self.pm(controller).hand[hi]
                .copy_source
                .as_mut()
                .ok_or_else(|| EngineError::invariant("missing hand copy source"))?,
        )
        .candidate_runtime = states;
        let ca = self.p(controller).hand[hi].current_cost();
        ev.metadata.set("source_card_id", scid);
        ev.metadata.set("copied_from_zone", "enemy_deck");
        ev.metadata.set("copied_card_id", sel.card.card_id);
        ev.metadata.set("cost_after", ca);
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_transform_board_from_random_own_deck(
        &mut self,
        effect: &OpRef,
        fid: u64,
        target_id: Option<i64>,
    ) -> RuleResult {
        let df = match &effect.deck_filter {
            None => return Err(EngineError::invariant("TRANSFORM_BOARD_FROM_RANDOM_OWN_DECK requires a deck filter")),
            Some(d) => d.clone(),
        };
        let controller = self.fr(fid)?.controller;
        let cands: Vec<DeckEntry> =
            self.p(controller).deck.iter().filter(|e| deck_filter_matches_entry(&df, e)).cloned().collect();
        if cands.is_empty() {
            return Ok(());
        }
        let tid = match target_id.and_then(|t| self.try_find_board_entity(t)) {
            None => return Ok(()),
            Some(BoardCard::Unit(u)) => u.entity_id,
            Some(_) => {
                return Err(EngineError::invariant("TRANSFORM_BOARD_FROM_RANDOM_OWN_DECK target must be a follower"))
            }
        };
        let sel = cands[self.rng.choice_index(cands.len())].clone();
        let mut o = (**effect).clone();
        o.kind = EffectKind::Transform;
        o.card_id = Some(sel.card.card_id);
        self.execute_transform_to(&OpRef::new(o), fid, Some(tid), sel.card)?;
        if !self.find_board_entity(Some(tid))?.is_unit() {
            return Err(EngineError::invariant("TRANSFORM_BOARD_FROM_RANDOM_OWN_DECK replacement must be a follower"));
        }
        if let Some(m) = &sel.mods {
            for sm in &m.stat_modifiers {
                let mut sm = sm.clone();
                sm.modifier_id = self.allocate_modifier_id();
                self.find_unit_mut(tid)?.add_stat_modifier(sm);
            }
        }
        for ev in self.state.event_queue.iter_mut().rev() {
            if ev.etype == EventType::BoardCardTransformed && ev.source_id == Some(tid) {
                ev.metadata.set("copied_from_zone", "own_deck");
                ev.metadata.set("copied_card_id", sel.card.card_id);
                ev.metadata.set("exact_copy", true);
                ev.metadata.set("with_replacement", true);
                break;
            }
        }
        Ok(())
    }

    pub(super) fn execute_transform_deck_cards(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let cid = match effect.card_id {
            None => return Err(EngineError::invariant("TRANSFORM_DECK_CARDS requires a card_id")),
            Some(c) => c,
        };
        let df = match &effect.deck_filter {
            None => return Err(EngineError::invariant("TRANSFORM_DECK_CARDS requires a deck filter")),
            Some(d) => d.clone(),
        };
        let rep = match rb().card(cid) {
            None => return Err(EngineError::invariant(format!("Card {cid} not found for TRANSFORM_DECK_CARDS"))),
            Some(c) => c,
        };
        let f = self.fr(fid)?;
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let n = self.p(controller).deck.len();
        hist_mut(&mut self.pm(controller).deck_changes).push(DeckChange::Transform { filter: df.clone(), card_id: cid });
        for i in 0..n {
            if !deck_filter_matches_entry(&df, &self.p(controller).deck[i]) {
                continue;
            }
            let old = self.p(controller).deck[i].card;
            self.pm(controller).deck[i] = DeckEntry::plain(rep);
            let mut ev = GameEvent::new(EventType::DeckCardTransformed, controller);
            ev.source_id = seid;
            ev.metadata = dict! {
                "source_card_id" => scid,
                "old_card_id" => old.card_id,
                "new_card_id" => rep.card_id,
                "old_definition" => Val::Card(old),
                "new_definition" => Val::Card(rep),
                "deck_index" => i as i64,
            };
            self.emit(ev);
        }
        Ok(())
    }
}
