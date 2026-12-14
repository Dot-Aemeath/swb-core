//! Natural and forced countdowns have different ordering. Both use
//! the same printed expiration operations and exactly one removal.
use crate::dict;
use crate::engine::pending::EmblemWords;
use crate::engine::*;
use crate::val::Val;

impl Engine {
    pub(in crate::engine) fn expire_emblem(&mut self, owner: i64, entity: i64) -> RuleResult {
        let bid = self.resolution.emblem_expiration_batches.insert(Expiration { remaining: Some((owner, entity)) });
        self.queue_next_emblem_expiration(bid)?;
        Ok(())
    }

    // Natural countdowns retire the crest immediately. Its Last Words
    // wait until all automatic countdowns (including amulets) have run.
    pub(in crate::engine) fn collect_emblem_countdowns(&mut self, pi: i64) -> RuleResult<Vec<EmblemWords>> {
        if self.terminated() {
            return Ok(vec![]);
        }
        let mut words = vec![];
        let mut i = 0;
        while i < self.p(pi).emblems.len() {
            let e = &mut self.pm(pi).emblems[i];
            if let Some(c) = e.countdown {
                e.countdown_before = Some(c);
                e.countdown = Some(c - 1);
                let (eid, emid, scid, before, after) =
                    (e.entity_id, e.emblem_id.clone(), e.definition.source_card_id, c, c - 1);
                let mut ev = GameEvent::new(EventType::EmblemCountdownChanged, pi);
                ev.source_id = Some(eid);
                ev.metadata = dict! {
                    "emblem_id" => Val::Str(emid),
                    "entity_id" => eid,
                    "source_card_id" => scid,
                    "controller" => pi,
                    "countdown_before" => before,
                    "countdown_after" => after,
                };
                self.emit(ev);
                if after <= 0 {
                    let ei = self.p(pi).emblems[i].clone();
                    self.emit_emblem_expired(pi, &ei);
                    self.remove_emblem_instance(pi, eid, "countdown");
                    let ops = Self::emblem_expiration_ops(ei.definition);
                    if !ops.is_empty() {
                        let sc = self.emblem_effect_source_card(ei.definition)?;
                        words.push(EmblemWords { card: sc, entity: eid, operations: ops });
                    }
                    continue;
                }
            }
            i += 1;
        }
        Ok(words)
    }

    fn emblem_expiration_ops(def: &EmblemDefinition) -> Ops {
        // Recurring abilities have already had their turn-start opportunity.
        // Forced expiry outside turn start doesn't grant an extra one either.
        if def.expiry_repeats_turn_start() || def.on_expire.is_empty() {
            return def.last_words.clone();
        }
        let mut ops = def.on_expire.to_vec();
        ops.extend(def.last_words.iter().cloned());
        Ops::from(ops)
    }

    pub(in crate::engine) fn run_emblem_last_words(&mut self, pi: i64, words: Vec<EmblemWords>) -> RuleResult {
        if words.is_empty() || self.terminated() {
            return Ok(());
        }
        let depth = self.state.effect_stack.len();
        for rec in words.into_iter().rev() {
            self.queue_effects(rec.card, Some(rec.entity), rec.operations, pi, "纹章 到期/谢幕曲", StartOpts::default())?;
        }
        self.continue_effects_depth(Some(depth))?;
        Ok(())
    }

    fn queue_next_emblem_expiration(&mut self, bid: i64) -> RuleResult {
        if !self.terminated() {
            if let Some((pi, eid)) = self.resolution.emblem_expiration_batches.get_mut(bid).and_then(|b| b.remaining.take())
            {
                if self.p(pi).emblems.iter().any(|e| e.entity_id == eid && e.countdown.is_some_and(|c| c <= 0))
                    && self.start_emblem_expiration(bid, pi, eid)?
                {
                    return Ok(());
                }
            }
        }
        self.resolution.emblem_expiration_batches.remove(bid);
        Ok(())
    }

    fn emit_emblem_expired(&mut self, pi: i64, ei: &EmblemInstance) {
        let eid = ei.entity_id;
        let mut ev = GameEvent::new(EventType::EmblemExpired, pi);
        ev.source_id = Some(eid);
        ev.metadata = dict! {
            "emblem_id" => Val::Str(ei.emblem_id.clone()),
            "emblem_entity_id" => eid,
            "owner" => pi,
            "cause" => "countdown",
            "countdown_before" => ei.countdown_before,
            "countdown_after" => ei.countdown,
            "source_card_id" => ei.definition.source_card_id,
        };
        self.emit(ev);
    }

    fn start_emblem_expiration(&mut self, bid: i64, pi: i64, eid: i64) -> RuleResult<bool> {
        let ei = match self.p(pi).emblems.iter().find(|e| e.entity_id == eid) {
            None => return Ok(false),
            Some(e) => e.clone(),
        };
        self.emit_emblem_expired(pi, &ei);
        let ops = Self::emblem_expiration_ops(ei.definition);
        if !ops.is_empty() {
            let sc = self.emblem_effect_source_card(ei.definition)?;
            let fi = self.queue_effects(sc, None, ops, pi, "纹章 到期/谢幕曲", StartOpts::default())?;
            let f = &mut self.state.effect_stack[fi];
            f.emblem_expiration_batch_id = Some(bid);
            f.expiring_emblem_owner = Some(pi);
            f.expiring_emblem_entity_id = Some(eid);
            return Ok(true);
        }
        self.remove_emblem_instance(pi, eid, "countdown");
        Ok(false)
    }

    pub(in crate::engine) fn complete_emblem_expiration(
        &mut self,
        bid: i64,
        pi: Option<i64>,
        eid: Option<i64>,
    ) -> RuleResult {
        if let (Some(p), Some(e)) = (pi, eid) {
            if self.p(p).emblems.iter().any(|x| x.entity_id == e) {
                self.remove_emblem_instance(p, e, "countdown");
            }
        }
        self.queue_next_emblem_expiration(bid)?;
        Ok(())
    }
}
