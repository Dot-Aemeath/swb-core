//! Enter play from a definition, the deck or the hand.
use super::*;

impl Engine {
    pub(in crate::engine) fn summon_and_bind(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let cid = match effect.card_id {
            None => return Err(EngineError::invariant("SUMMON requires a card_id")),
            Some(c) => c,
        };
        let def = match rb().card(cid) {
            None => return Err(EngineError::invariant(format!("Card {cid} not found for SUMMON"))),
            Some(d) => d,
        };
        let controller = self.fr(fid)?.controller;
        let owner = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
        if self.p(owner).board.len() >= self.cfg.max_board {
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[], effect, None)?;
            }
            return Ok(());
        }
        if let Some(mode_id) = &effect.summon_mode_id {
            let mode =
                rb().modes_for(def.card_id).iter().find(|m| m.is_crystallize() && &m.mode_id == mode_id).ok_or_else(
                    || EngineError::invariant(format!("Card {} has no crystallize mode {mode_id}", def.card_id)),
                )?;
            let origin = origin_for_summoned_card(def);
            let eid = self.state.allocate_entity_id();
            let mut a = Amulet::new(def, eid, origin).with_oid(self.new_oid());
            a.countdown = mode.countdown;
            a.play_mode_id = Some(mode.mode_id.clone());
            a.entered_turn = self.turn();
            self.pm(owner).board.push(BoardCard::Amulet(a));
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[eid], effect, None)?;
            }
            let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(eid))?));
            let mut ev = GameEvent::new(EventType::AmuletEntered, owner);
            ev.source_id = Some(eid);
            ev.metadata = dict! {"source" => snap};
            self.emit(ev);
            self.initialize_earth_sigil(eid, owner)?;
            return Ok(());
        }
        if def.is_follower {
            let origin = origin_for_summoned_card(def);
            let uid = match self.summon_follower_to_board(owner, def, "effect_summon", origin) {
                None => {
                    if let Some(tk) = &effect.target_key {
                        self.bind_targets(fid, tk, &[], effect, None)?;
                    }
                    return Ok(());
                }
                Some(u) => u,
            };
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[uid], effect, None)?;
            }
            let u = self.find_unit(uid)?;
            let o = u.origin;
            let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(uid))?));
            let mut ev = GameEvent::new(EventType::FollowerSummoned, owner);
            ev.source_id = Some(uid);
            ev.metadata = dict! {
                "source" => snap,
                "card_id" => def.card_id,
                "origin" => o.as_str(),
                "derived" => o.is_derived(),
                "token" => def.is_token() || o == CardOrigin::Token,
                "via" => "effect_summon",
            };
            self.emit(ev);
        } else if def.is_amulet {
            let origin = origin_for_summoned_card(def);
            let eid = self.state.allocate_entity_id();
            let mut a = Amulet::new(def, eid, origin).with_oid(self.new_oid());
            a.countdown = rb().countdown_for(def.card_id);
            a.entered_turn = self.turn();
            self.pm(owner).board.push(BoardCard::Amulet(a));
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[eid], effect, None)?;
            }
            let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(eid))?));
            let mut ev = GameEvent::new(EventType::AmuletEntered, owner);
            ev.source_id = Some(eid);
            ev.metadata = dict! {"source" => snap};
            self.emit(ev);
            self.initialize_earth_sigil(eid, owner)?;
        } else if let Some(tk) = &effect.target_key {
            self.bind_targets(fid, tk, &[], effect, None)?;
        }
        Ok(())
    }

    pub(in crate::engine) fn summon_deck_follower(
        &mut self,
        pi: i64,
        entry: &DeckEntry,
        cause: &'static str,
    ) -> RuleResult<Option<i64>> {
        let Some(uid) = self.summon_follower_to_board(pi, entry.card, cause, CardOrigin::Deck) else { return Ok(None) };
        if let Some(m) = &entry.mods {
            for sm in &m.stat_modifiers {
                let mut sm = sm.clone();
                sm.modifier_id = self.allocate_modifier_id();
                self.find_unit_mut(uid)?.add_stat_modifier(sm);
            }
        }
        Ok(Some(uid))
    }

    pub(super) fn execute_summon_from_deck(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        if effect.amount <= 0 {
            return Err(EngineError::invariant("SUMMON_FROM_DECK requires a positive amount"));
        }
        let df = match &effect.deck_filter {
            Some(f) if matches!(f.card_type.as_deref(), Some("随从") | Some("护符")) => f.clone(),
            _ => return Err(EngineError::invariant("SUMMON_FROM_DECK requires a follower or amulet deck filter")),
        };
        let f = self.fr(fid)?;
        let (controller, scid) = (f.controller, f.source_card_id);
        let slots = self.cfg.max_board as i64 - self.p(controller).board.len() as i64;
        if slots <= 0 {
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[], effect, None)?;
            }
            return Ok(());
        }
        let mut cands: Vec<(usize, DeckEntry)> = self
            .p(controller)
            .deck
            .iter()
            .enumerate()
            .filter(|(_, c)| deck_filter_matches_entry(&df, c))
            .map(|(i, c)| (i, c.clone()))
            .collect();
        let mut selected: Vec<(usize, DeckEntry)> = vec![];
        let limit = effect.amount.min(slots) as usize;
        while !cands.is_empty() && selected.len() < limit {
            let ch = cands[self.rng.choice_index(cands.len())].clone();
            let chosen_name = ch.1.card.name.clone();
            selected.push(ch);
            cands.retain(|c| c.1.card.name != chosen_name);
        }
        if selected.is_empty() {
            self.note_exhausted_search(controller, &df, vec![]);
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[], effect, None)?;
            }
            return Ok(());
        }
        let mut order: Vec<usize> = selected.iter().map(|(di, _)| *di).collect();
        order.sort_by(|a, b| b.cmp(a));
        for di in order {
            self.pm(controller).deck.remove(di);
        }
        let count = selected.len() as i64;
        let mut ids = vec![];
        for (si, (_, entry)) in selected.iter().enumerate() {
            let def = entry.card;
            let mut md = dict! {
                "card_id" => def.card_id,
                "origin" => "deck",
                "derived" => false,
                "token" => def.is_token(),
                "via" => "deck_summon",
                "source_card_id" => scid,
                "deck_summon_index" => si as i64,
                "deck_summon_count" => count,
            };
            if def.is_follower {
                let uid = match self.summon_deck_follower(controller, entry, "deck_summon")? {
                    None => return Err(EngineError::invariant("Board capacity changed during direct-summon resolution")),
                    Some(u) => u,
                };
                md.set("source", Val::Board(ObjRef::of(self.find_board_entity(Some(uid))?)));
                ids.push(uid);
                let mut ev = GameEvent::new(EventType::FollowerSummoned, controller);
                ev.source_id = Some(uid);
                ev.metadata = md;
                self.emit(ev);
                continue;
            }
            let eid = self.state.allocate_entity_id();
            let mut a = Amulet::new(def, eid, CardOrigin::Deck).with_oid(self.new_oid());
            a.countdown = rb().countdown_for(def.card_id);
            a.entered_turn = self.turn();
            self.pm(controller).board.push(BoardCard::Amulet(a));
            ids.push(eid);
            md.set("source", Val::Board(ObjRef::of(self.find_board_entity(Some(eid))?)));
            let mut ev = GameEvent::new(EventType::AmuletEntered, controller);
            ev.source_id = Some(eid);
            ev.metadata = md;
            self.emit(ev);
            self.initialize_earth_sigil(eid, controller)?;
        }
        if selected.len() < limit {
            let names = selected.iter().map(|(_, e)| e.card.card_id).collect();
            self.note_exhausted_search(controller, &df, names);
        }
        if let Some(tk) = &effect.target_key {
            self.bind_targets(fid, tk, &ids, effect, None)?;
        }
        Ok(())
    }

    pub(super) fn execute_summon_from_hand(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let f = self.fr(fid)?;
        let (controller, scid) = (f.controller, f.source_card_id);
        let hi = match target_id.and_then(|t| self.find_hand_card(controller, t)) {
            None => return Ok(()),
            Some(i) => i,
        };
        let hc = self.p(controller).hand[hi].clone();
        // A bound hand card (e.g. one just drawn) that is not a matching
        // follower is skipped.
        if effect.target == TargetKind::PreviousTarget
            && (!hc.definition.is_follower
                || effect.hand_filter.as_ref().is_some_and(|hf| !crate::eval::hand_filter_matches_hand(hf, &hc)))
        {
            return Ok(());
        }
        if !hc.definition.is_follower {
            return Err(EngineError::invariant("SUMMON_FROM_HAND requires a follower in hand"));
        }
        if self.p(controller).board.len() >= self.cfg.max_board {
            return Ok(());
        }
        let origin = self.record_visible_hand_exit(controller, hi, None);
        let p = self.pm(controller);
        p.hand.remove(hi);
        let uid = match self.summon_follower_to_board(
            controller,
            hc.definition,
            "summon_from_hand",
            FollowerEntry {
                entity_id: Some(hc.entity_id),
                source_origin: hc.source_origin,
                fused_material_ids: &hc.fused_material_ids,
                ..FollowerEntry::from(origin)
            },
        ) {
            None => {
                let p = self.pm(controller);
                p.hand.insert(hi, hc.clone());
                return Ok(());
            }
            Some(u) => u,
        };
        for m in &hc.stat_modifiers {
            self.find_unit_mut(uid)?.add_stat_modifier(m.clone());
        }
        self.apply_hand_card_runtime_to_unit(&hc, uid)?;
        let (o, d) = {
            let u = self.find_unit(uid)?;
            (u.origin, u.definition)
        };
        let mut ev = GameEvent::new(EventType::HandCardSummoned, controller);
        ev.source_id = Some(uid);
        ev.metadata = dict! {
            "card_id" => d.card_id,
            "entity_id" => uid,
            "source_card_id" => scid,
            "from_zone" => "hand",
            "to_zone" => "board",
        };
        self.emit(ev);
        let md = dict! {
            "source" => self.snap(uid)?,
            "card_id" => d.card_id,
            "via" => "summon_from_hand",
            "origin" => o.as_str(),
            "derived" => o.is_derived(),
            "token" => d.is_token() || o == CardOrigin::Token,
            "source_card_id" => scid,
        };
        self.summoned_event(controller, uid, md);
        Ok(())
    }

    pub(super) fn execute_summon_source_card(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let scid = self.fr(fid)?.source_card_id;
        let op = Self::op_with(effect, |o| {
            o.kind = EffectKind::Summon;
            o.card_id = Some(scid);
        });
        self.execute_summon(&op, fid)?;
        Ok(())
    }
}
