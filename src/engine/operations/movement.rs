//! Return a board card to hand or move it into the deck.
use super::*;

impl Engine {
    fn left_play_md(snap: &Val, def: Card, card_type: &'static str, owner: i64, cause: &'static str) -> crate::val::Dict {
        dict! {
            "source" => snap.clone(),
            "definition" => Val::Card(def),
            "card_id" => def.card_id,
            "card_type" => card_type,
            "owner" => owner,
            "cause" => cause,
        }
    }

    pub fn execute_return_to_hand(&mut self, target_id: Option<i64>, _fid: u64) -> RuleResult {
        let eid = self.find_board_entity(target_id)?.entity_id();
        let owner = self.entity_owner(eid)?;
        if self.p(owner).hand.len() >= self.cfg.max_hand || self.banishes_on_leave(self.find_board_entity(Some(eid))?) {
            self.banish_board_entity(eid, owner, Some(DeathCause::ReturnToHand))?;
            return Ok(());
        }
        let idx = self.board_index(owner, eid).unwrap();
        let entity = self.remove_board_at(owner, idx);
        let def = entity.definition();
        let snap = Val::Board(ObjRef::of(&entity));
        let fused = entity.fused_material_ids();
        let hid = self.append_hand_card_fused(owner, DeckEntry::plain(def), entity.origin(), entity.source_origin(), fused);
        if let Some(hi) = self.find_hand_card(owner, hid) {
            self.pm(owner).hand[hi].public_known = true;
        }
        let mut ev = GameEvent::new(EventType::CardReturnedToHand, owner);
        ev.source_id = Some(eid);
        ev.metadata = dict! {"source" => snap.clone()};
        self.emit(ev);
        let mut ev = GameEvent::new(EventType::EntityLeftPlay, owner);
        ev.source_id = Some(eid);
        ev.metadata = Self::left_play_md(&snap, def, entity.effective_card_type(), owner, "return_to_hand");
        self.emit(ev);
        Ok(())
    }

    pub(super) fn return_to_deck(&mut self, target_id: Option<i64>, fid: u64, all_hand: bool) -> RuleResult {
        let tid = match target_id {
            None => return Ok(()),
            Some(t) => t,
        };
        let controller = self.fr(fid)?.controller;
        if let Some(idx) = self.find_hand_card(controller, tid) {
            let candidates = if all_hand {
                self.pm(controller).retire_hand_span();
                self.obscure_hand_exit(controller, idx, false);
                let h = &self.p(controller).hand[idx];
                if h.public_known {
                    vec![h.card_id()]
                } else {
                    vec![]
                }
            } else {
                self.private_hand_exit(controller, idx, true)
            };
            let p = self.pm(controller);
            let hc = p.hand.remove(idx);
            let n = p.deck.len() as i64;
            if !candidates.is_empty() || !p.deck_changes.is_empty() {
                hist_mut(&mut p.deck_changes).push(DeckChange::Insert { before: n as usize, candidates });
            }
            let pos = self.rng.randint(0, n) as usize;
            self.pm(controller).deck.insert(pos, DeckEntry::from_hand_card(&hc));
            let mut ev = GameEvent::new(EventType::CardReturnedToDeck, controller);
            ev.source_id = Some(tid);
            ev.metadata = dict! {"source" => Val::Card(hc.definition)};
            self.emit(ev);
            return Ok(());
        }
        let eid = self.find_board_entity(Some(tid))?.entity_id();
        let owner = self.entity_owner(eid)?;
        if self.banishes_on_leave(self.find_board_entity(Some(eid))?) {
            self.banish_board_entity(eid, owner, Some(DeathCause::ReturnToDeck))?;
            return Ok(());
        }
        let idx = self.board_index(owner, eid).unwrap();
        let entity = self.remove_board_at(owner, idx);
        let def = entity.definition();
        let n = self.p(owner).deck.len() as i64;
        hist_mut(&mut self.pm(owner).deck_changes)
            .push(DeckChange::Insert { before: n as usize, candidates: vec![def.card_id] });
        let pos = self.rng.randint(0, n) as usize;
        self.pm(owner).deck.insert(pos, DeckEntry::plain(def));
        let snap = Val::Board(ObjRef::of(&entity));
        let mut ev = GameEvent::new(EventType::CardReturnedToDeck, owner);
        ev.source_id = Some(eid);
        ev.metadata = dict! {"source" => snap.clone()};
        self.emit(ev);
        let mut ev = GameEvent::new(EventType::EntityLeftPlay, owner);
        ev.source_id = Some(eid);
        ev.metadata = Self::left_play_md(&snap, def, entity.effective_card_type(), owner, "return_to_deck");
        self.emit(ev);
        Ok(())
    }

    pub(super) fn hand_full_to_graveyard(&mut self, controller: i64, def: Card) {
        let origin = origin_for_added_card(def);
        let token = def.is_token() || origin == CardOrigin::Token;
        self.send_to_graveyard_full(controller, def, "hand_full", None, true, origin, token, None);
    }
}
