//! Deck eligibility is captured independently of the later board-space check.
use super::*;
use std::collections::VecDeque;

impl Engine {
    fn summon_invoked_follower(&mut self, pi: i64, entry: &DeckEntry) -> RuleResult<i64> {
        let card = entry.card;
        let uid = match self.summon_deck_follower(pi, entry, "invocation")? {
            Some(u) => u,
            None => return Err(EngineError::invariant("Invocation failed after board-space validation")),
        };
        let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(uid))?));
        let origin = self.find_unit(uid)?.origin;
        let mut ev = GameEvent::new(EventType::FollowerSummoned, pi);
        ev.source_id = Some(uid);
        ev.metadata = dict! {
            "source" => snap.clone(),
            "card_id" => card.card_id,
            "origin" => origin.as_str(),
            "derived" => false,
            "token" => false,
            "via" => "invocation",
        };
        self.emit(ev);
        let mut ev = GameEvent::new(EventType::CardInvoked, pi);
        ev.source_id = Some(uid);
        ev.metadata = dict! {"source" => snap, "card_id" => card.card_id, "origin" => origin.as_str()};
        self.emit(ev);
        Ok(uid)
    }

    /// `_invoke_turn_end_cards`: deck-zone Invocation checked at the end of
    /// the owner's turn, once per card id and at most once per turn number.
    pub(super) fn invoke_turn_end_cards(&mut self, pi: i64) -> RuleResult {
        if self.turn_end_invocation_turn == Some(self.turn()) {
            return Ok(());
        }
        self.turn_end_invocation_turn = Some(self.turn());
        if self.p(pi).board.len() >= self.cfg.max_board {
            return Ok(());
        }
        let checks = self.public_invocation_checks(pi, Trigger::TurnEnd);
        if checks.is_empty() {
            return Ok(());
        }
        // A public check already fixes the trigger and conditions. Capture
        // just the first eligible copy of each card id in top-to-bottom order.
        let mut snapshot: Vec<DeckEntry> = vec![];
        for entry in self.p(pi).deck.iter().rev() {
            if entry.card.flags.invocation
                && entry.card.is_follower
                && checks.contains(&entry.card.card_id)
                && !snapshot.iter().any(|seen| seen.card.card_id == entry.card.card_id)
            {
                snapshot.push(entry.clone());
            }
        }
        if snapshot.is_empty() {
            self.note_missing_invocations(pi, checks);
            return Ok(());
        }
        for entry in snapshot {
            if self.p(pi).board.len() >= self.cfg.max_board {
                break;
            }
            // `player.deck.remove(card)`: first equal entry.
            let Some(i) = self.p(pi).deck.iter().position(|e| *e == entry) else {
                return Err(EngineError::invariant("list.remove(x): x not in list"));
            };
            self.pm(pi).deck.remove(i);
            self.summon_invoked_follower(pi, &entry)?;
        }
        Ok(())
    }
    pub(super) fn turn_start_invocation_candidates(&self, pi: i64, checks: &[i64]) -> Vec<i64> {
        if checks.is_empty() {
            return vec![];
        }
        self.p(pi)
            .deck
            .iter()
            .filter(|c| c.card.is_follower && checks.contains(&c.card.card_id))
            .map(|c| c.card.card_id)
            .collect()
    }

    pub(crate) fn invocation_conditions_met(&self, pi: i64, cid: i64) -> bool {
        match rb().invocation_for(cid) {
            None => false,
            Some(d) => evaluate_conditions_without_target(&d.conditions, &self.ectx(pi)) == Partial::True,
        }
    }

    /// Both current invocation gates use public counters (evolutions and
    /// played base costs). Evaluate them independently of deck contents.
    pub(super) fn public_invocation_checks(&self, pi: i64, trigger: Trigger) -> Vec<i64> {
        let mut checks: Vec<_> = rb()
            .invocation_defs
            .iter()
            .filter_map(|(&id, def)| (def.trigger == trigger && self.invocation_conditions_met(pi, id)).then_some(id))
            .collect();
        checks.sort_unstable();
        checks
    }

    pub(super) fn note_missing_invocations(&mut self, pi: i64, checks: Vec<i64>) {
        if !checks.is_empty() {
            let filter = DeckFilter { card_ids: checks, ..Default::default() };
            self.note_exhausted_search(pi, &filter, vec![]);
        }
    }
    // One invocation at a time so entry reactions can suspend the scan
    // or finish the match before another invocation.
    pub(super) fn invoke_next(
        &mut self,
        pi: i64,
        remaining: &mut Vec<i64>,
        invoked: &mut VecDeque<Frozen>,
    ) -> RuleResult<bool> {
        while !remaining.is_empty() {
            if self.p(pi).board.len() >= self.cfg.max_board {
                break;
            }
            let eligible: Vec<i64> =
                remaining.iter().copied().filter(|cid| self.p(pi).deck.iter().any(|c| c.card.card_id == *cid)).collect();
            if eligible.is_empty() {
                break;
            }
            let single = eligible.iter().all(|id| *id == eligible[0]);
            let cid = if single { eligible[0] } else { eligible[self.rng.choice_index(eligible.len())] };
            remaining.retain(|r| *r != cid);
            match rb().invocation_for(cid) {
                Some(d) if d.trigger == Trigger::TurnStart => {}
                _ => continue,
            }
            let di = match (0..self.p(pi).deck.len()).rev().find(|&i| self.p(pi).deck[i].card.card_id == cid) {
                None => continue,
                Some(i) => i,
            };
            if !self.p(pi).deck[di].card.is_follower {
                continue;
            }
            let entry = self.pm(pi).deck.remove(di);
            let uid = self.summon_invoked_follower(pi, &entry)?;
            let iops = rb().operations_for(entry.card.card_id, Trigger::Invoke).clone();
            if !iops.is_empty() {
                let source = Self::source_snapshot_from_board_card(self.find_board_entity(Some(uid))?, pi);
                invoked.push_back(Frozen { card: entry.card, entity: uid, owner: pi, ops: iops, source });
            }
            self.settle()?;
            return Ok(true);
        }
        Ok(false)
    }
}
