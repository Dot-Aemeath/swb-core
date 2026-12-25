//! Trigger order is the active seat first, then zone, slot and definition.
//! Board objects are identified by both entity and incarnation.
use super::pending::{Listener, ListenerBatch};
use super::triggers::activation_step;
use super::*;
use crate::eval::{evaluate_conditions_without_target, Partial};
use crate::val::Val;

impl Engine {
    pub(super) fn end_hand_health(metadata: &Dict, entity: i64) -> Option<i64> {
        metadata.int("end_next_entity").filter(|&next| entity < next)?;
        metadata.int("end_health")
    }

    pub(super) fn listener_scope_matches(
        owner: i64,
        d: &CardListenerDefinition,
        ev: &GameEvent,
        active: i64,
        sid: i64,
    ) -> bool {
        if d.event_scope == EventScope::OwnerEvent && ev.player_index != owner {
            return false;
        }
        if d.event_scope == EventScope::OpponentEvent && ev.player_index == owner {
            return false;
        }
        if d.turn_scope == TurnScope::OwnerTurn && active != owner {
            return false;
        }
        if d.turn_scope == TurnScope::OpponentTurn && active == owner {
            return false;
        }
        match d.source_relation {
            SourceRelation::SelfRel => ev.source_id == Some(sid),
            SourceRelation::Other => ev.source_id.is_some_and(|s| s != sid),
            SourceRelation::Any => true,
        }
    }

    fn listener_can_activate(&self, eid: i64, cid: i64, di: i64, d: &CardListenerDefinition) -> bool {
        let key = (eid, cid, di);
        if d.once_per_turn && self.state.listener_once_per_turn_used.contains(&key) {
            return false;
        }
        match d.max_activations {
            None => true,
            Some(m) => self.state.listener_activation_counts.iter().find(|(k, _)| *k == key).map_or(0, |(_, v)| *v) < m,
        }
    }

    fn record_listener_activation(&mut self, eid: i64, cid: i64, di: i64, d: &CardListenerDefinition) -> i64 {
        let key = (eid, cid, di);
        let counts = hist_mut(&mut self.state.listener_activation_counts);
        let c = match counts.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => {
                slot.1 += 1;
                slot.1
            }
            None => {
                counts.push((key, 1));
                1
            }
        };
        if d.once_per_turn && !self.state.listener_once_per_turn_used.contains(&key) {
            hist_mut(&mut self.state.listener_once_per_turn_used).push(key);
        }
        c
    }

    /// A paid super evolution has a separate FollowerEvolved event. An
    /// effect can report both facts on one record. Use the same match in
    /// the rule index, source scan and the final listener check.
    pub(super) fn matches_listener_event(ev: &GameEvent, has: impl Fn(EventType) -> bool) -> bool {
        has(ev.etype)
            || (ev.etype == EventType::FollowerSuperEvolved
                && Self::event_counts_as_evolution(ev)
                && has(EventType::FollowerEvolved))
    }

    pub(super) fn listener_source_records(&self, ev: &GameEvent) -> Vec<Listener> {
        if !Self::matches_listener_event(ev, |ty| rb().has_listener_event(ty))
            || ev.listener_sources.as_ref().is_some_and(|eligible| {
                !eligible.iter().any(|s| Self::matches_listener_event(ev, |ty| s.card.listens_to(ty)))
            })
        {
            return vec![];
        }
        let active = if matches!(ev.etype, EventType::TurnStarted | EventType::TurnEnded) {
            ev.player_index
        } else {
            self.state.active_player()
        };
        let rules = rb();
        let check_board = Self::matches_listener_event(ev, |ty| rules.has_zone_listener_event(ListenerZone::Board, ty));
        let check_hand = Self::matches_listener_event(ev, |ty| rules.has_zone_listener_event(ListenerZone::Hand, ty));
        let check_leader =
            Self::matches_listener_event(ev, |ty| rules.has_zone_listener_event(ListenerZone::LeaderArea, ty));
        let mut records = vec![];
        for owner in [active, 1 - active] {
            let p = self.p(owner);
            let mut collect = |zone: ListenerZone, seq: i64, sub: i64, eid: i64, card: Card, oid: u64| {
                if !card.has_listeners || !Self::matches_listener_event(ev, |ty| card.listens_in_zone(zone, ty)) {
                    return;
                }
                let source = ListenerSource { owner, zone, entity: eid, card, oid };
                if ev.listener_sources.as_ref().is_some_and(|eligible| !eligible.contains(&source)) {
                    return;
                }
                let z = match zone {
                    ListenerZone::Board => 0,
                    ListenerZone::Hand => 1,
                    ListenerZone::LeaderArea => 2,
                };
                for (di, &d) in rules.listeners_for(card.card_id).iter().enumerate() {
                    if d.zone != zone
                        || !Self::matches_listener_event(ev, |ty| d.event == ty)
                        || !Self::listener_scope_matches(owner, d, ev, active, eid)
                    {
                        continue;
                    }
                    if let Some(f) = &d.event_filter {
                        if !self.event_card_filter_matches(Some(f), d.event.as_str(), Some(&ev.metadata)) {
                            continue;
                        }
                    }
                    if !self.listener_can_activate(eid, card.card_id, di as i64, d) {
                        continue;
                    }
                    records.push(Listener {
                        source,
                        index: di,
                        order: [i64::from(owner != active), z, seq, sub, di as i64],
                        declared: None,
                    });
                }
            };
            if check_board {
                for (i, e) in p.board.iter().enumerate() {
                    collect(ListenerZone::Board, i as i64, 0, e.entity_id(), e.definition(), e.oid());
                }
            }
            if check_hand {
                for (i, c) in p.hand.iter().enumerate() {
                    collect(ListenerZone::Hand, i as i64, 0, c.entity_id, c.definition, c.form);
                }
            }
            if check_leader && (!p.emblems.is_empty() || !p.faiths.is_empty()) {
                for (seq, sub, eid) in self.leader_area_listener_sources(owner) {
                    if let Some(card) = self
                        .leader_area_card_id(owner, eid)
                        .and_then(|cid| self.listener_source_definition(owner, ListenerZone::LeaderArea, eid, cid))
                    {
                        collect(ListenerZone::LeaderArea, seq, sub, eid, card, 0);
                    }
                }
            }
        }
        records
    }

    #[cfg(feature = "search")]
    /// Pending events name the hand cards that may still react. After a
    /// redraw those names must come from the sampled hand. Keeping the real
    /// ones would let a search tell a correct guess from a wrong one.
    pub(crate) fn resample_hand_listeners(&mut self, owner: i64) {
        let state = &mut self.state;
        let hidden: Vec<ListenerSource> = state.players[owner as usize]
            .hand
            .iter()
            .filter(|c| !c.public_known)
            .map(|c| ListenerSource::hand(owner, c))
            .collect();
        let unseen = |s: &ListenerSource| {
            s.owner == owner && s.zone == ListenerZone::Hand && hidden.iter().any(|h| h.entity == s.entity)
        };
        let renew = |ev: &mut GameEvent| {
            let Some(mut sources) = ev.listener_sources.take() else { return };
            sources.retain(|s| !unseen(s));
            sources.extend(hidden.iter().filter(|s| {
                s.entity < ev.hand_limit
                    && s.card.has_listeners
                    && Self::matches_listener_event(ev, |ty| s.card.listens_in_zone(ListenerZone::Hand, ty))
            }));
            ev.listener_sources = Some(sources);
        };
        let work = &mut self.resolution;
        state.event_queue.iter_mut().for_each(renew);
        state.effect_stack.iter_mut().flat_map(|f| f.deferred_events.iter_mut()).for_each(renew);
        work.suspended_event_stack.iter_mut().flat_map(|p| p.remaining.iter_mut().chain([&mut p.event])).for_each(renew);
        work.deferred_departures.iter_mut().map(|(_, ev)| ev).for_each(renew);
        work.deferred_start_summons.iter_mut().flatten().for_each(renew);
        // Reactions already declared belong to the real cards.
        work.listener_batches.for_each(|b| b.records.retain(|r| !unseen(&r.source)));
    }

    pub fn dispatch_card_listeners(&mut self, ev: &GameEvent) -> RuleResult {
        if !ev.copy_slots.is_empty() && !self.terminated() {
            self.record_copy_listeners(ev);
        }
        let records = self.listener_source_records(ev);
        self.dispatch_listener_records(ev, records)?;
        Ok(())
    }

    pub(super) fn dispatch_listener_records(&mut self, ev: &GameEvent, records: Vec<Listener>) -> RuleResult {
        if records.is_empty() {
            return Ok(());
        }
        let id = self.resolution.listener_batches.insert(ListenerBatch::new(ev, records));
        let depth = self.state.effect_stack.len();
        self.queue_next_card_listener(id)?;
        self.continue_effects_depth(Some(depth))?;
        Ok(())
    }

    pub(super) fn listener_player(&self, frame: &EffectFrame) -> Option<i64> {
        frame.listener_batch_id.and_then(|bid| self.resolution.listener_batches.get(bid)).map(|b| b.player)
    }

    pub(in crate::engine) fn queue_next_card_listener(&mut self, bid: i64) -> RuleResult {
        while !self.terminated() {
            let Some(batch) = self.resolution.listener_batches.get_mut(bid) else { return Ok(()) };
            let Some(record) = batch.records.pop_front() else { break };
            self.step()?;
            let Listener { source: captured, index, declared, .. } = record;
            let ListenerSource { owner, entity: eid, card, zone, .. } = captured;
            let cid = card.card_id;
            let di = index as i64;
            // A declared board reaction may retain a departed source. It
            // must never target the replacement on a same-id transform.
            let live = self.listener_still_live(captured);
            if !live && declared.is_none() {
                continue;
            }
            let d = rb().listeners_for(cid)[index];
            if declared.is_none() && !self.listener_can_activate(eid, cid, di, d) {
                continue;
            }
            let sb = if zone == ListenerZone::Hand {
                let Some(i) = self.find_hand_card(owner, eid) else { continue };
                self.p(owner).hand[i].spellboost_count
            } else {
                0
            };
            let b = self.resolution.listener_batches.get(bid).expect("active listener batch");
            if declared.is_none() && !d.conditions.is_empty() {
                let mut ctx = self.ectx(owner);
                ctx.source_entity_id = Some(eid);
                ctx.source_spellboost_count = sb;
                if b.event == EventType::TurnEnded && b.player == owner {
                    ctx.combo_override = b.metadata.int("cards_played_this_turn");
                    if zone == ListenerZone::Hand {
                        ctx.health_override = Self::end_hand_health(&b.metadata, eid);
                    }
                }
                if evaluate_conditions_without_target(&d.conditions, &ctx) != Partial::True {
                    continue;
                }
            }
            let event = b.event;
            let source = b.source;
            let base_cost = b.metadata.int("base_cost").filter(|c| *c >= 0);
            let object = match b.metadata.get("source") {
                Some(Val::Board(o)) => Some(*o),
                _ => None,
            };
            // A departed source must never reinsert its cleared counters.
            let count = if live {
                self.record_listener_activation(eid, cid, di, d)
            } else {
                declared.as_ref().expect("departure was declared").activation
            };
            let opts = StartOpts {
                source_spellboost_count: sb,
                source_snapshot: declared.map(|s| *s.source),
                listener: Some(ListenerActivation { source: captured, index }),
                ..Default::default()
            };
            let fi = self.queue_effects(
                card,
                Some(eid),
                d.operations.clone(),
                owner,
                &format!("监听 {}", event.as_str()),
                opts,
            )?;
            let f = &mut self.state.effect_stack[fi];
            f.listener_batch_id = Some(bid);
            f.listener_activation_count = activation_step(count, d.activation_period);
            f.event_source_entity_id = source;
            f.event_source_object = object;
            f.event_source_base_cost = base_cost;
            return Ok(());
        }
        self.resolution.listener_batches.remove(bid);
        Ok(())
    }

    pub(in crate::engine) fn card_listener_batch_active(&self) -> bool {
        self.state.effect_stack.iter().any(|f| f.listener_batch_id.is_some())
    }
}
