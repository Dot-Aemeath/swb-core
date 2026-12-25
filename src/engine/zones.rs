//! Zone lookups and board object lifetime.
use super::*;
use crate::val::Val;

impl Engine {
    pub fn try_find_board_entity(&self, id: i64) -> Option<&BoardCard> {
        self.state.players.iter().flat_map(|p| p.board.iter()).find(|e| e.entity_id() == id)
    }
    pub fn find_board_entity(&self, id: Option<i64>) -> RuleResult<&BoardCard> {
        let id = match id {
            None => return Err(EngineError::invariant("A board entity target is required")),
            Some(i) => i,
        };
        Ok(match self.try_find_board_entity(id) {
            Some(e) => e,
            None => return Err(EngineError::invariant(format!("Board entity {id} does not exist"))),
        })
    }
    pub fn find_board_entity_mut(&mut self, id: i64) -> RuleResult<&mut BoardCard> {
        for p in self.state.players.iter_mut() {
            for e in p.board.iter_mut() {
                if e.entity_id() == id {
                    return Ok(e);
                }
            }
        }
        Err(EngineError::invariant(format!("Board entity {id} does not exist")))
    }
    pub fn find_unit(&self, id: i64) -> RuleResult<&Unit> {
        Ok(match self.find_board_entity(Some(id))? {
            BoardCard::Unit(u) => u,
            _ => return Err(EngineError::invariant(format!("Unit {id} is not on the expected board"))),
        })
    }
    pub(in crate::engine) fn find_amulet_mut(&mut self, id: i64) -> RuleResult<&mut Amulet> {
        self.find_board_entity_mut(id)?
            .as_amulet_mut()
            .ok_or_else(|| EngineError::invariant(format!("Board entity {id} is not an amulet")))
    }
    pub fn find_unit_mut(&mut self, id: i64) -> RuleResult<&mut Unit> {
        Ok(match self.find_board_entity_mut(id)? {
            BoardCard::Unit(u) => u,
            _ => return Err(EngineError::invariant(format!("Unit {id} is not on the expected board"))),
        })
    }
    pub(in crate::engine) fn entity_owner(&self, id: i64) -> RuleResult<i64> {
        for (i, p) in self.state.players.iter().enumerate() {
            if p.board.iter().any(|e| e.entity_id() == id) {
                return Ok(i as i64);
            }
        }
        Err(EngineError::invariant(format!("Board entity {id} does not have an owner")))
    }
    pub(in crate::engine) fn try_entity_owner(&self, id: i64) -> Option<i64> {
        self.state.players.iter().position(|p| p.board.iter().any(|e| e.entity_id() == id)).map(|i| i as i64)
    }
    pub(in crate::engine) fn board_index(&self, pi: i64, id: i64) -> Option<usize> {
        self.p(pi).board.iter().position(|e| e.entity_id() == id)
    }

    /// `_find_hand_card` → index (None if absent; callers raise as needed).
    pub fn find_hand_card(&self, pi: i64, id: i64) -> Option<usize> {
        self.p(pi).hand.iter().position(|c| c.entity_id == id)
    }
    pub(in crate::engine) fn find_hand_card_req(&self, pi: i64, id: Option<i64>) -> RuleResult<usize> {
        let id = match id {
            None => return Err(EngineError::invariant("A hand target is required")),
            Some(i) => i,
        };
        Ok(match self.find_hand_card(pi, id) {
            Some(i) => i,
            None => return Err(EngineError::invariant(format!("Hand entity {id} does not exist"))),
        })
    }
    pub(in crate::engine) fn find_hand_card_with_owner(&self, id: Option<i64>) -> RuleResult<(i64, usize)> {
        let id = match id {
            None => return Err(EngineError::invariant("A hand target is required")),
            Some(i) => i,
        };
        for owner in 0..2 {
            if let Some(i) = self.find_hand_card(owner, id) {
                return Ok((owner, i));
            }
        }
        Err(EngineError::invariant(format!("Hand entity {id} does not exist")))
    }

    /// Resolve an object reference stored in event metadata to the live board
    /// entity (Python keeps the object; we keep a snapshot + id).
    pub(in crate::engine) fn live_board<'a>(&'a self, v: &'a Val) -> Option<&'a BoardCard> {
        match v {
            Val::Board(b) => self.resolve_object(b),
            _ => None,
        }
    }

    /// The current state of the Python object a snapshot refers to.
    pub fn resolve_object(&self, r: &crate::val::ObjRef) -> Option<&BoardCard> {
        let oid = r.oid;
        if let Some(e) = self.state.players.iter().flat_map(|p| p.board.iter()).find(|e| e.oid() == oid) {
            return Some(e);
        }
        self.departed.iter().rev().find(|e| e.oid() == oid)
    }

    pub fn remove_board_at(&mut self, pi: i64, idx: usize) -> BoardCard {
        let e = self.pm(pi).board.remove(idx);
        self.clear_board_object_state(e.entity_id());
        self.departed.push(e.clone());
        e
    }

    /// A transformation or graveyard return can reuse the entity number.
    /// Listener limits and pending destruction belong to the old object.
    fn clear_board_object_state(&mut self, id: i64) {
        if self.state.listener_once_per_turn_used.iter().any(|k| k.0 == id) {
            hist_mut(&mut self.state.listener_once_per_turn_used).retain(|k| k.0 != id);
        }
        if self.state.listener_activation_counts.iter().any(|(k, _)| k.0 == id) {
            hist_mut(&mut self.state.listener_activation_counts).retain(|(k, _)| k.0 != id);
        }
        self.resolution.death_causes.retain(|(k, _)| *k != id);
    }

    /// Drop departed objects nothing references any more (called between
    /// transitions; keeps clones memcpy-cheap).
    pub fn prune_departed(&mut self) {
        if self.departed.is_empty() {
            return;
        }
        let mut live: Vec<u64> = vec![];
        fn from_frame(f: &EffectFrame, out: &mut Vec<u64>) {
            if let Some(snaps) = &f.choices().snapshots {
                out.extend(snaps.iter().filter_map(|s| s.board_object.map(|o| o.oid)));
            }
            if let Some(o) = &f.event_source_object {
                out.push(o.oid);
            }
            for binding in f.target_bindings.iter() {
                out.extend(binding.snapshots.iter().filter_map(|t| t.board_object.map(|o| o.oid)));
            }
            for ev in &f.deferred_events {
                ev.metadata.0.iter().for_each(|(_, i)| walk(i, out));
            }
        }
        fn walk(v: &Val, out: &mut Vec<u64>) {
            match v {
                Val::Board(b) => out.push(b.oid),
                Val::Bound(b) => out.extend(b.board_object.map(|o| o.oid)),
                Val::List(x) | Val::Set(x) => x.iter().for_each(|i| walk(i, out)),
                Val::Dict(d) => d.0.iter().for_each(|(_, i)| walk(i, out)),
                Val::IntDict(d) => d.iter().for_each(|(_, i)| walk(i, out)),
                Val::Event(e) => e.metadata.0.iter().for_each(|(_, i)| walk(i, out)),
                Val::Frame(f) => from_frame(f, out),
                _ => {}
            }
        }
        for e in self
            .state
            .event_queue
            .iter()
            .chain(self.resolution.deferred_start_summons.iter().flatten())
            .chain(self.resolution.deferred_departures.iter().map(|(_, ev)| ev))
        {
            e.metadata.0.iter().for_each(|(_, v)| walk(v, &mut live));
        }
        for f in &self.state.effect_stack {
            from_frame(f, &mut live);
        }
        self.visit_continuation_refs(|v| walk(v, &mut live));
        self.resolution.listener_batches.visit_refs(|v| walk(v, &mut live));
        self.departed.retain(|e| live.contains(&e.oid()));
    }

    pub fn replace_board_at(&mut self, pi: i64, idx: usize, new: BoardCard) {
        let old = std::mem::replace(&mut self.pm(pi).board[idx], new);
        self.clear_board_object_state(old.entity_id());
        self.departed.push(old);
    }

    pub(in crate::engine) fn leader_area_listener_sources(&self, pi: i64) -> Vec<(i64, i64, i64)> {
        let p = self.p(pi);
        let mut v: Vec<(i64, i64, i64)> = p.emblems.iter().map(|e| (e.created_sequence, 0, e.entity_id)).collect();
        v.extend(p.faiths.iter().map(|f| (f.created_sequence, 1, f.entity_id)));
        v.sort();
        v
    }

    pub(super) fn leader_area_card_id(&self, pi: i64, eid: i64) -> Option<i64> {
        let p = self.p(pi);
        p.emblems
            .iter()
            .find(|e| e.entity_id == eid)
            .map(|e| e.source_card_id())
            .or_else(|| p.faiths.iter().find(|f| f.entity_id == eid).map(|f| f.source_card_id()))
    }

    pub(super) fn listener_still_live(&self, source: ListenerSource) -> bool {
        let ListenerSource { owner, zone, entity, card, oid } = source;
        self.listener_definition(owner, zone, entity, card.card_id, Some(oid)).is_some()
    }

    pub(in crate::engine) fn listener_source_definition(
        &self,
        owner: i64,
        zone: ListenerZone,
        entity_id: i64,
        card_id: i64,
    ) -> Option<Card> {
        self.listener_definition(owner, zone, entity_id, card_id, None)
    }

    fn listener_definition(
        &self,
        owner: i64,
        zone: ListenerZone,
        entity_id: i64,
        card_id: i64,
        oid: Option<u64>,
    ) -> Option<Card> {
        if owner != 0 && owner != 1 {
            return None;
        }
        let p = self.p(owner);
        match zone {
            ListenerZone::Board => {
                for e in &p.board {
                    if e.entity_id() == entity_id && e.definition().card_id == card_id && oid.is_none_or(|id| e.oid() == id)
                    {
                        if let BoardCard::Unit(u) = e {
                            if u.printed_abilities_removed {
                                return None;
                            }
                        }
                        return Some(e.definition());
                    }
                }
                None
            }
            ListenerZone::Hand => p
                .hand
                .iter()
                .find(|c| c.entity_id == entity_id && c.card_id() == card_id && oid.is_none_or(|id| c.form == id))
                .map(|c| c.definition),
            ListenerZone::LeaderArea => {
                let present = p.emblems.iter().any(|e| e.entity_id == entity_id && e.source_card_id() == card_id)
                    || p.faiths.iter().any(|f| f.entity_id == entity_id && f.source_card_id() == card_id);
                if !present {
                    return None;
                }
                if let Some(c) = rb().card(card_id) {
                    return Some(c);
                }
                self.deck_lists[owner as usize].iter().find(|c| c.card_id == card_id).copied()
            }
        }
    }
}
