//! Freeze end listeners before crests can change the board. New effects
//! and removals still settle while the ending player owns the turn.
use super::*;
use crate::engine::pending::{Declared, Listener};
use std::collections::VecDeque;

#[derive(Clone)]
pub(super) enum Record {
    Listener(Listener),
    Effect(Frozen),
}

/// Only cards already in hand can use the pre-crest health total.
/// Hand entries receive fresh entity ids, including draws in this window.
#[derive(Clone, Copy)]
pub(super) struct HandWindow {
    pub(super) health: i64,
    pub(super) next_entity: i64,
}

#[derive(Clone)]
pub(super) enum End {
    Begin,
    Refund,
    Freeze,
    Records(VecDeque<Record>, HandWindow),
    LastWords(HandWindow),
    Invoke(HandWindow),
    TurnEnded(HandWindow),
    Expire,
    Switch,
}

impl Engine {
    /// Only Switch returns None. In particular, an operation which
    /// requests a choice returns its successor, never a handoff.
    pub(super) fn advance_end(&mut self, pi: i64, phase: End) -> RuleResult<Option<End>> {
        use End::*;
        Ok(Some(match phase {
            Begin => {
                self.stabilize()?;
                Refund
            }
            Refund => {
                self.refund_pending_extra_pp(pi).map_err(|e| EngineError::settlement_error(Box::new(e)))?;
                self.resolve_event_queue()?;
                Freeze
            }
            Freeze => {
                let hand = HandWindow { health: self.p(pi).health, next_entity: self.state.next_entity_id };
                let records = self.collect_turn_end_records(pi)?;
                self.begin_last_words_deferral()?;
                self.dispatch_emblem_triggers("turn_end", Some(pi), None, None, None, true)?;
                Records(records, hand)
            }
            Records(mut rest, hand) => {
                match rest.pop_front() {
                    None => return Ok(Some(LastWords(hand))),
                    Some(Record::Listener(r)) => {
                        self.dispatch_listener_records(&self.turn_end_event(pi), vec![r])?;
                        if self.state.pending_choice().is_none() && !self.terminated() {
                            self.settle()?;
                        }
                    }
                    Some(Record::Effect(source)) => source.run(self, "回合结束")?,
                }
                Records(rest, hand)
            }
            LastWords(hand) => {
                if self.end_last_words_deferral()? {
                    Invoke(hand)
                } else {
                    LastWords(hand)
                }
            }
            Invoke(hand) => {
                self.invoke_turn_end_cards(pi)?;
                self.settle()?;
                TurnEnded(hand)
            }
            TurnEnded(hand) => {
                // Board listeners ran above. Hand listeners see the combo
                // and protection of this turn, before expiration.
                let mut event = self.turn_end_event(pi);
                if hand.health != self.p(pi).health {
                    event.metadata.set("end_health", hand.health);
                    event.metadata.set("end_next_entity", hand.next_entity);
                }
                self.emit(event);
                self.settle()?;
                Expire
            }
            Expire => {
                self.expire_modifiers(ModifierDuration::UntilEndOfTurn, pi);
                self.stabilize()?;
                Switch
            }
            Switch => return Ok(None),
        }))
    }

    fn turn_end_operations(&self, e: &BoardCard, owner: i64, ending: i64) -> Vec<OpRef> {
        let mut ops: Vec<OpRef> = vec![];
        if owner == ending && !matches!(e, BoardCard::Unit(u) if u.printed_abilities_removed) {
            ops.extend(rb().operations_for(e.definition().card_id, Trigger::TurnEnd).iter().cloned());
        }
        let timing = if owner == ending { TurnEndDestroyTiming::OwnerTurn } else { TurnEndDestroyTiming::OpponentTurn };
        if let BoardCard::Unit(u) = e {
            for g in &u.granted_turn_end_abilities {
                if timing_bit(g.timing) & timing_bit(timing) != 0 {
                    ops.extend(g.operations.iter().cloned());
                }
            }
            if u.turn_end_destroy_timings & timing_bit(timing) != 0 {
                ops.push(OpRef::new(Op::new(EffectKind::Destroy, TargetKind::SelfTarget)));
            }
            if u.turn_end_banish_timings & timing_bit(timing) != 0 {
                ops.push(OpRef::new(Op::new(EffectKind::Banish, TargetKind::SelfTarget)));
            }
        }
        ops
    }

    fn turn_end_event(&self, ending: i64) -> GameEvent {
        let mut ev = GameEvent::new(EventType::TurnEnded, ending);
        ev.metadata = dict! {"cards_played_this_turn" => self.p(ending).cards_played_this_turn};
        ev
    }

    /// Collect board listeners in the same window as printed and granted
    /// board operations. Otherwise a later grant (Damus) can destroy a
    /// card before its printed ability gets a chance to trigger.
    fn end_listeners(&self, ending: i64) -> RuleResult<Vec<Listener>> {
        if !self.state.players.iter().any(|p| p.board.iter().any(|e| e.definition().listens_to(EventType::TurnEnded))) {
            return Ok(vec![]);
        }
        let ev = self.turn_end_event(ending);
        let mut records = self.listener_source_records(&ev);
        records.retain_mut(|r| {
            if r.source.zone != ListenerZone::Board {
                return false;
            }
            let (owner, eid, cid, di) = (r.source.owner, r.source.entity, r.source.card.card_id, r.index as i64);
            if !self.listener_still_live(r.source) {
                return false;
            }
            let def = &rb().listeners_for(cid)[di as usize];
            if !def.conditions.is_empty() {
                let mut ctx = self.ectx(owner);
                ctx.source_entity_id = Some(eid);
                ctx.source_card_id = Some(cid);
                if evaluate_conditions_without_target(&def.conditions, &ctx) != Partial::True {
                    return false;
                }
            }
            let Some(source) = self.try_find_board_entity(eid) else { return false };
            let snap = Self::source_snapshot_from_board_card(source, owner);
            let n =
                self.state.listener_activation_counts.iter().find(|(k, _)| *k == (eid, cid, di)).map_or(1, |(_, n)| n + 1);
            r.declared = Some(Declared { source: Box::new(snap), activation: n });
            true
        });
        Ok(records)
    }

    fn collect_turn_end_records(&self, ending: i64) -> RuleResult<VecDeque<Record>> {
        let mut listeners = self.end_listeners(ending)?.into_iter().peekable();
        let mut out = VecDeque::new();
        // Listener records already have active-player, zone and slot order.
        for owner in [ending, 1 - ending] {
            for e in &self.p(owner).board {
                while let Some(r) = listeners.next_if(|r| r.source.entity == e.entity_id()) {
                    out.push_back(Record::Listener(r));
                }
                let raw = self.turn_end_operations(e, owner, ending);
                if raw.is_empty() {
                    continue;
                }
                let snap = Self::source_snapshot_from_board_card(e, owner);
                let ops = self.freeze_timing_operations(&raw, owner, e.entity_id(), &snap);
                if !ops.is_empty() {
                    out.push_back(Record::Effect(Frozen {
                        card: e.definition(),
                        entity: e.entity_id(),
                        owner,
                        ops,
                        source: snap,
                    }));
                }
            }
        }
        debug_assert!(listeners.next().is_none());
        Ok(out)
    }
}
