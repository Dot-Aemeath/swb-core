//! Capture event facts once and schedule delivery separately. Events
//! deferred to a frame never pass through the queue until that frame ends.
use super::*;

impl Engine {
    pub(in crate::engine) fn capture_event(&mut self, mut ev: GameEvent) -> GameEvent {
        if ev.etype == EventType::CardPlayed {
            let played = match ev.metadata.get("card") {
                Some(Val::Card(c)) => Some(*c),
                _ => match ev.metadata.get("source") {
                    Some(v @ (Val::Board(_) | Val::Hand(_))) => v.card_definition(),
                    _ => None,
                },
            };
            if let Some(c) = played {
                let p = self.pm(ev.player_index);
                p.plays.record(c, ev.metadata.int("base_cost").unwrap_or(c.cost));
            }
        }
        self.log_public(&ev);
        if self.record_events {
            self.record_event(&ev);
        }
        if ev.listener_sources.is_none() {
            let copy_event = crate::engine::copy_boosts::visible_hand_event(ev.etype);
            let rules = rb();
            let check_board = ev.etype != EventType::TurnEnded
                && Self::matches_listener_event(&ev, |ty| rules.has_zone_listener_event(ListenerZone::Board, ty));
            let check_hand = Self::matches_listener_event(&ev, |ty| rules.has_zone_listener_event(ListenerZone::Hand, ty));
            let check_leader =
                Self::matches_listener_event(&ev, |ty| rules.has_zone_listener_event(ListenerZone::LeaderArea, ty));
            let mut ls = vec![];
            if check_board || check_hand || check_leader || copy_event {
                for owner in 0..2i64 {
                    let p = self.p(owner);
                    if check_board {
                        for e in &p.board {
                            // End-of-turn board abilities were captured alongside
                            // TurnEnd operations, before any sources could leave.
                            let def = e.definition();
                            if def.has_listeners
                                && Self::matches_listener_event(&ev, |ty| def.listens_in_zone(ListenerZone::Board, ty))
                            {
                                ls.push(ListenerSource::board(owner, e));
                            }
                        }
                    }
                    if copy_event {
                        for c in &p.hand {
                            if c.copy_source.as_deref().is_some_and(|s| s.candidate_owner.is_some()) {
                                ev.copy_slots.push((owner, c.entity_id, c.form));
                            }
                            if check_hand
                                && c.definition.has_listeners
                                && Self::matches_listener_event(&ev, |ty| {
                                    c.definition.listens_in_zone(ListenerZone::Hand, ty)
                                })
                            {
                                ls.push(ListenerSource::hand(owner, c));
                            }
                        }
                    } else if check_hand {
                        for c in &p.hand {
                            if c.definition.has_listeners
                                && Self::matches_listener_event(&ev, |ty| {
                                    c.definition.listens_in_zone(ListenerZone::Hand, ty)
                                })
                            {
                                ls.push(ListenerSource::hand(owner, c));
                            }
                        }
                    }
                    if check_leader && (!p.emblems.is_empty() || !p.faiths.is_empty()) {
                        for em in &p.emblems {
                            let card = em
                                .definition
                                .source_card_index
                                .and_then(|idx| rules.cards.get(idx as usize))
                                .or_else(|| rules.card(em.source_card_id()));
                            if let Some(c) = card.filter(|c| {
                                c.has_listeners
                                    && Self::matches_listener_event(&ev, |ty| {
                                        c.listens_in_zone(ListenerZone::LeaderArea, ty)
                                    })
                            }) {
                                ls.push(ListenerSource::leader(owner, em.entity_id, c));
                            }
                        }
                        for f in &p.faiths {
                            let card = f
                                .definition
                                .source_card_index
                                .and_then(|idx| rules.cards.get(idx as usize))
                                .or_else(|| rules.card(f.source_card_id()));
                            if let Some(c) = card.filter(|c| {
                                c.has_listeners
                                    && Self::matches_listener_event(&ev, |ty| {
                                        c.listens_in_zone(ListenerZone::LeaderArea, ty)
                                    })
                            }) {
                                ls.push(ListenerSource::leader(owner, f.entity_id, c));
                            }
                        }
                    }
                }
            }
            ev.listener_sources = Some(ls);
            ev.hand_limit = self.state.next_entity_id;
        }
        if ev.emblem_sources.is_none() {
            let mut es = vec![];
            if Self::emblem_trigger_for_event(&ev).is_some() {
                for (owner, p) in self.state.players.iter().enumerate() {
                    for e in &p.emblems {
                        es.push((owner as i64, e.entity_id));
                    }
                }
            }
            ev.emblem_sources = Some(es);
        }
        if ev.faith_sources.is_none() {
            let mut fs = vec![];
            let faith_event = matches!(
                ev.etype,
                EventType::CardPlayed
                    | EventType::FollowerSummoned
                    | EventType::AmuletDestroyed
                    | EventType::ModeSelected
                    | EventType::FollowerEvolved
                    | EventType::FollowerSuperEvolved
            );
            if faith_event {
                if let Some(p) = self.state.players.get(ev.player_index as usize) {
                    for f in &p.faiths {
                        let seqs: Vec<i64> = if f.granted_abilities.is_empty() {
                            Vec::new()
                        } else {
                            f.granted_abilities.iter().map(|a| a.granted_sequence).collect()
                        };
                        fs.push((ev.player_index, f.entity_id, seqs));
                    }
                }
            }
            ev.faith_sources = Some(fs);
        }
        self.events_emitted += 1;
        ev
    }

    pub fn emit(&mut self, ev: GameEvent) {
        let mut ev = self.capture_event(ev);
        // Amulets resolve their own Last Words before Faith and board listeners,
        // one amulet at a time. A subsequent banish during a deferred timing
        // window must not let listeners jump ahead of an earlier death batch.
        let after = match ev.etype {
            EventType::AmuletDestroyed => ev.source_id,
            EventType::EntityLeftPlay
                if self.resolution.defer_last_words && ev.metadata.getv("cause").as_str() == Some("banish") =>
            {
                self.resolution
                    .deferred_death_batches
                    .iter()
                    .rev()
                    .find_map(|w| w.remaining().next_back().map(|r| r.entity_id))
            }
            _ => None,
        };
        if let Some(id) = after {
            // A hidden hand listener must not determine whether the pending
            // public banishment exists. Wait even if no one will react to it.
            let listens = ev.etype == EventType::EntityLeftPlay
                || ev.listener_sources.iter().flatten().any(|source| {
                    source.card.listens_to(ev.etype)
                        && rb()
                            .listeners_for(source.card.card_id)
                            .iter()
                            .any(|l| l.event == ev.etype && l.zone == source.zone)
                });
            let faith = ev.etype == EventType::AmuletDestroyed
                && self
                    .p(ev.player_index)
                    .faiths
                    .iter()
                    .any(|f| f.definition.triggers.iter().any(|r| r.trigger == FaithTrigger::AmuletDestroyed));
            if listens || faith {
                // Keep the existing, independent emblem timing at removal.
                if ev.etype == EventType::AmuletDestroyed && ev.emblem_sources.iter().flatten().next().is_some() {
                    let mut immediate = ev.clone();
                    immediate.listener_sources = Some(vec![]);
                    immediate.faith_sources = Some(vec![]);
                    self.state.event_queue.push_back(immediate);
                    ev.emblem_sources = Some(vec![]);
                }
                self.resolution.deferred_departures.push((id, ev));
                return;
            }
        }
        if ev.etype == EventType::FollowerSummoned {
            if let Some(summons) = &mut self.resolution.deferred_start_summons {
                summons.push(ev);
                return;
            }
        }
        self.state.event_queue.push_back(ev);
    }
}
