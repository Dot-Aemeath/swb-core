//! Faith progression and ordered grants.
use super::*;
use crate::dict;
use crate::val::Val;

impl Engine {
    pub(in crate::engine) fn advance_faiths_for_event(
        &mut self,
        pi: i64,
        trigger: FaithTrigger,
        ev: &GameEvent,
    ) -> RuleResult {
        if self.p(pi).faiths.is_empty() {
            return Ok(());
        }
        let mut order: Vec<usize> = (0..self.p(pi).faiths.len()).collect();
        order.sort_by_key(|&i| self.p(pi).faiths[i].created_sequence);
        for &i in &order {
            let faith_eid = self.p(pi).faiths[i].entity_id;
            if let Some(fs) = &ev.faith_sources {
                if !fs.iter().any(|(o, eid, _)| *o == pi && *eid == faith_eid) {
                    continue;
                }
            }
            let rules = &self.p(pi).faiths[i].definition.triggers;
            for rule in rules {
                if rule.trigger != trigger {
                    continue;
                }
                if !self.event_card_filter_matches(rule.event_filter.as_ref(), ev.etype.as_str(), Some(&ev.metadata)) {
                    continue;
                }
                // One completed mode selection is one trigger (Sham-Nacha
                // with 10353310). The event still reports every chosen mode.
                let delta = rule.amount;
                let inst = &mut self.pm(pi).faiths[i];
                let before = inst.value;
                inst.value += delta;
                let (eid, fid, scid, after) = (inst.entity_id, inst.faith_id().clone(), inst.source_card_id(), inst.value);
                let se = match ev.metadata.get("super_evolution") {
                    Some(v) => v.truthy(),
                    None => ev.etype == EventType::FollowerSuperEvolved,
                };
                let mut e = GameEvent::new(EventType::FaithValueChanged, pi);
                e.source_id = Some(eid);
                e.amount = delta;
                e.metadata = dict! {
                    "faith_id" => Val::Str(fid),
                    "source_card_id" => scid,
                    "faith_value_before" => before,
                    "faith_value_after" => after,
                    "trigger" => trigger.as_str(),
                    "trigger_source_id" => ev.source_id,
                    "super_evolution" => se,
                };
                self.emit(e);
            }
        }
        let mut accepted: Vec<(i64, Str, Str, i64, Ops, Card)> = vec![];
        for &i in &order {
            let inst = &self.p(pi).faiths[i];
            let allowed_seqs: Option<&[i64]> = match &ev.faith_sources {
                None => None,
                Some(fs) => match fs.iter().find(|(o, eid, _)| *o == pi && *eid == inst.entity_id) {
                    Some((_, _, seqs)) => Some(seqs.as_slice()),
                    None => continue,
                },
            };
            let sc = match self.listener_source_definition(
                pi,
                ListenerZone::LeaderArea,
                inst.entity_id,
                inst.source_card_id(),
            ) {
                None => continue,
                Some(c) => c,
            };
            let mut abil = inst.granted_abilities.clone();
            abil.sort_by_key(|a| a.granted_sequence);
            for a in abil {
                if let Some(seqs) = allowed_seqs {
                    if !seqs.contains(&a.granted_sequence) {
                        continue;
                    }
                }
                if a.trigger == trigger {
                    accepted.push((
                        inst.entity_id,
                        inst.faith_id().clone(),
                        a.ability_id.clone(),
                        a.granted_sequence,
                        a.operations.clone(),
                        sc,
                    ));
                }
            }
        }
        for (eid, fid, aid, gs, _, _) in &accepted {
            let mut e = GameEvent::new(EventType::FaithAbilityTriggered, pi);
            e.source_id = Some(*eid);
            e.target_id = ev.source_id;
            e.metadata = dict! {
                "faith_id" => Val::Str(fid.clone()),
                "ability_id" => Val::Str(aid.clone()),
                "faith_trigger" => trigger.as_str(),
                "granted_sequence" => *gs,
                "trigger_source_id" => ev.source_id,
            };
            self.emit(e);
        }
        let depth = self.state.effect_stack.len();
        for (eid, _, aid, _, ops, sc) in accepted.iter().rev() {
            self.queue_effects(sc, Some(*eid), ops.clone(), pi, &format!("信仰能力:{aid}"), StartOpts::default())?;
        }
        if !accepted.is_empty() {
            self.continue_effects_depth(Some(depth))?;
        }
        Ok(())
    }
}
