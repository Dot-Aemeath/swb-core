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
            let mut ls = vec![];
            for owner in 0..2i64 {
                let p = self.p(owner);
                for e in &p.board {
                    // End-of-turn board abilities were captured alongside
                    // TurnEnd operations, before any sources could leave.
                    if e.definition().has_listeners && ev.etype != EventType::TurnEnded {
                        ls.push(ListenerSource::board(owner, e));
                    }
                }
                for c in &p.hand {
                    if c.copy_source.as_deref().is_some_and(|s| s.candidate_owner.is_some())
                        && crate::engine::copy_boosts::visible_hand_event(ev.etype)
                    {
                        ev.copy_slots.push((owner, c.entity_id));
                    }
                    if c.definition.has_listeners {
                        ls.push(ListenerSource::hand(owner, c));
                    }
                }
                if !p.emblems.is_empty() || !p.faiths.is_empty() {
                    for (_, _, eid) in self.leader_area_listener_sources(owner) {
                        if let Some(c) =
                            self.leader_area_card_id(owner, eid).and_then(|cid| rb().card(cid)).filter(|c| c.has_listeners)
                        {
                            ls.push(ListenerSource::leader(owner, eid, c));
                        }
                    }
                }
            }
            ev.listener_sources = Some(ls);
        }
        if ev.emblem_sources.is_none() {
            let mut es = vec![];
            for (owner, p) in self.state.players.iter().enumerate() {
                for e in &p.emblems {
                    es.push((owner as i64, e.entity_id));
                }
            }
            ev.emblem_sources = Some(es);
        }
        if ev.faith_sources.is_none() {
            let mut fs = vec![];
            for (owner, p) in self.state.players.iter().enumerate() {
                for f in &p.faiths {
                    let seqs: Vec<i64> = f.granted_abilities.iter().map(|a| a.granted_sequence).collect();
                    fs.push((owner as i64, f.entity_id, seqs));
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
