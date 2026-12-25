//! Eligibility and ordered delivery of emblem triggers.
use super::pending::{EmblemBatch, EmblemReaction};
use super::triggers::activation_step;
mod expiration;
use super::*;
use crate::eval::*;
use crate::targeting::*;

impl Engine {
    pub(in crate::engine) fn player_has_emblem_passive(&self, pi: i64, passive: EmblemPassive) -> bool {
        self.p(pi).emblems.iter().any(|e| e.definition.passives.contains(&passive))
    }

    pub(in crate::engine) fn emblem_trigger_for_event(ev: &GameEvent) -> Option<&'static str> {
        let t = match ev.etype {
            EventType::CardPlayed => Some("card_played"),
            EventType::CardDrawn => Some("card_drawn"),
            EventType::CardFused => Some("card_fused"),
            EventType::FollowerSummoned => Some("follower_summoned"),
            EventType::FollowerEvolved => Some("follower_evolved"),
            EventType::FollowerDestroyed => Some("follower_destroyed"),
            EventType::AmuletDestroyed => Some("amulet_destroyed"),
            EventType::DeathBatchEnd => Some("death_batch_end"),
            EventType::LeaderHealed => Some("leader_healed"),
            EventType::LeaderDamaged => Some("leader_damaged"),
            EventType::AmuletActivated => Some("amulet_activated"),
            EventType::AttackDeclared => Some("attack_declared"),
            _ => None,
        };
        if ev.etype == EventType::FollowerSuperEvolved && Self::event_counts_as_evolution(ev) {
            return Some("follower_evolved");
        }
        t
    }

    fn check_emblem_trigger_scope(
        &self,
        pi: i64,
        tr: &EmblemTriggerRule,
        event_type: &'static str,
        event_player: Option<i64>,
    ) -> bool {
        let active = self.state.active_player();
        let ts_turn = matches!(event_type, "turn_start" | "turn_end");
        let ts = tr.turn_scope.unwrap_or(if ts_turn { TurnScope::OwnerTurn } else { TurnScope::AnyTurn });
        let es = tr.event_scope.unwrap_or(if ts_turn { EventScope::AnyEvent } else { EventScope::OwnerEvent });
        if ts == TurnScope::OwnerTurn && active != pi {
            return false;
        }
        if ts == TurnScope::OpponentTurn && active == pi {
            return false;
        }
        match es {
            EventScope::OwnerEvent => event_player == Some(pi),
            EventScope::OpponentEvent => event_player.is_some_and(|e| e != pi),
            EventScope::AnyEvent => true,
        }
    }

    pub(in crate::engine) fn dispatch_emblem_triggers(
        &mut self,
        event_type: &'static str,
        event_player: Option<i64>,
        source_id: Option<i64>,
        md: Option<&Dict>,
        eligible: Option<&[(i64, i64)]>,
        freeze: bool,
    ) -> RuleResult {
        if eligible.is_some_and(|ids| ids.is_empty()) {
            return Ok(());
        }
        let mut records = vec![];
        let at = if event_type == "attack_declared" { md.and_then(|m| m.getv("target").entity_id()) } else { None };
        for pi in 0..2i64 {
            for ei in &self.p(pi).emblems {
                if let Some(el) = eligible {
                    if !el.contains(&(pi, ei.entity_id)) {
                        continue;
                    }
                }
                for (ti, tr) in ei.definition.triggers.iter().enumerate() {
                    if &*tr.trigger != event_type {
                        continue;
                    }
                    if !(ei.can_activate(ti)
                        && self.check_emblem_trigger_scope(pi, tr, event_type, event_player)
                        && self.event_card_filter_matches(tr.event_filter.as_ref(), event_type, md))
                    {
                        continue;
                    }
                    if freeze {
                        let mut c = self.ectx(pi);
                        c.source_entity_id = source_id;
                        c.attack_target_entity_id = at;
                        if evaluate_conditions_without_target(&tr.conditions, &c) != Partial::True {
                            continue;
                        }
                        let step = activation_step(ei.activation_count(ti) + 1, tr.activation_period);
                        if tr.operations.is_empty()
                            || !tr
                                .operations
                                .iter()
                                .any(|op| self.emblem_operation_can_start(op, pi, source_id, Some(ei.entity_id), step))
                        {
                            continue;
                        }
                    }
                    records.push(EmblemReaction {
                        owner: pi,
                        entity: ei.entity_id,
                        trigger: ti,
                        order: (pi != self.state.active_player(), ei.created_sequence, ti),
                    });
                }
            }
        }
        records.sort_by_key(|r| r.order);
        if records.is_empty() {
            return Ok(());
        }
        let attr = |key| md.and_then(|m| m.int(key));
        let bid = self.resolution.emblem_batches.insert(EmblemBatch {
            records: records.into(),
            event: event_type,
            frozen: freeze,
            source: source_id,
            target: at,
            player: event_player,
            batch_id: attr("batch_id"),
            order_index: attr("batch_order_index"),
            record_count: attr("batch_record_count"),
        });
        let depth = self.state.effect_stack.len();
        self.queue_next_emblem_trigger(bid)?;
        self.continue_effects_depth(Some(depth))?;
        Ok(())
    }

    pub(in crate::engine) fn queue_next_emblem_trigger(&mut self, bid: i64) -> RuleResult {
        while !self.terminated() {
            let Some(batch) = self.resolution.emblem_batches.get_mut(bid) else { return Ok(()) };
            let Some(EmblemReaction { owner: pi, entity: eid, trigger: ti, .. }) = batch.records.pop_front() else { break };
            let (bsrc, bat, et, frozen) = (batch.source, batch.target, batch.event, batch.frozen);
            let Some(ei) = self.p(pi).emblems.iter().find(|e| e.entity_id == eid) else { continue };
            let Some(tr) = ei.definition.triggers.get(ti) else { continue };
            if tr.trigger.as_str() != et || !ei.can_activate(ti) {
                continue;
            }
            if !tr.conditions.is_empty() && !frozen {
                let mut c = self.ectx(pi);
                c.source_entity_id = bsrc;
                c.attack_target_entity_id = bat;
                if evaluate_conditions_without_target(&tr.conditions, &c) != Partial::True {
                    continue;
                }
            }
            if tr.operations.is_empty() {
                continue;
            }
            let step = activation_step(ei.activation_count(ti) + 1, tr.activation_period);
            if !frozen
                && !tr.operations.iter().any(|op| self.emblem_operation_can_start(op, pi, bsrc, Some(ei.entity_id), step))
            {
                continue;
            }
            let source_card = match rb().card(ei.definition.source_card_id) {
                Some(c) => c,
                None => {
                    return Err(EngineError::unsupported_box(format!(
                        "emblem source card {} missing",
                        ei.definition.source_card_id
                    )))
                }
            };
            let fi = self.queue_effects(
                source_card,
                bsrc,
                tr.operations.clone(),
                pi,
                &format!("纹章 {et}"),
                StartOpts { attack_target_entity_id: bat, ..Default::default() },
            )?;
            let f = &mut self.state.effect_stack[fi];
            f.event_source_entity_id = bsrc;
            f.emblem_batch_id = Some(bid);
            f.emblem_activation_owner = Some(pi);
            f.emblem_activation_entity_id = Some(eid);
            f.emblem_activation_trigger_index = Some(ti as i64);
            f.listener_activation_count = step;
            return Ok(());
        }
        self.resolution.emblem_batches.remove(bid);
        Ok(())
    }

    pub(in crate::engine) fn record_emblem_frame_activation(&mut self, f: &EffectFrame) {
        let (pi, eid, ti) =
            match (f.emblem_activation_owner, f.emblem_activation_entity_id, f.emblem_activation_trigger_index) {
                (Some(a), Some(b), Some(c)) => (a, b, c as usize),
                _ => return,
            };
        if f.choices().declined == Some(true) && !f.choices().accepted {
            return;
        }
        if let Some(e) = self.pm(pi).emblems.iter_mut().find(|e| e.entity_id == eid) {
            if e.can_activate(ti) {
                e.record_activation(ti);
            }
        }
    }

    pub(in crate::engine) fn emblem_operation_can_start(
        &self,
        op: &Op,
        controller: i64,
        sid: Option<i64>,
        emblem_eid: Option<i64>,
        activation_count: i64,
    ) -> bool {
        if op.kind == EffectKind::TargetExists {
            let branch =
                if self.target_exists_for(op, controller, sid, 0) { &op.then_operations } else { &op.else_operations };
            return !branch.is_empty();
        }
        let cs = {
            let mut c = self.ectx(controller);
            c.source_entity_id = sid;
            c.listener_activation_count = activation_count;
            evaluate_conditions_without_target(&op.conditions, &c)
        };
        if op.kind == EffectKind::Conditional {
            // Entering an ordered step consumes it even when its random
            // effect has no target (831a4204, steps 55, 66 and 68).
            if cs == Partial::True
                && !op.then_operations.is_empty()
                && op.conditions.iter().any(Condition::uses_activation_count)
            {
                return true;
            }
            let branch: Vec<OpRef> = match cs {
                Partial::True => op.then_operations.to_vec(),
                Partial::False => op.else_operations.to_vec(),
                Partial::DependsOnTarget => {
                    let mut v = op.then_operations.to_vec();
                    v.extend(op.else_operations.iter().cloned());
                    v
                }
            };
            return branch
                .iter()
                .any(|b| self.emblem_operation_can_start(b, controller, sid, emblem_eid, activation_count));
        }
        if cs == Partial::False {
            return false;
        }
        match op.target {
            TargetKind::OwnLeader | TargetKind::EnemyLeader => return true,
            TargetKind::EmblemSelf => {
                return emblem_eid
                    .is_some_and(|e| self.state.players.iter().any(|p| p.emblems.iter().any(|x| x.entity_id == e)))
            }
            TargetKind::SelfTarget => {
                let s = match sid {
                    None => return false,
                    Some(s) => s,
                };
                if self.try_find_board_entity(s).is_none() {
                    return matches!(op.kind, EffectKind::ReduceCountdown | EffectKind::IncreaseCountdown)
                        && self.state.players.iter().any(|p| p.emblems.iter().any(|x| x.entity_id == s));
                }
                return true;
            }
            TargetKind::PreviousTarget => return false,
            _ => {}
        }
        if op.kind == EffectKind::DistributeDamage {
            return op.include_leader || self.p(1 - controller).board.iter().any(|e| e.is_unit());
        }
        match op.target {
            TargetKind::OwnHand
            | TargetKind::RandomOwnHand
            | TargetKind::RandomEnemyHand
            | TargetKind::AllOwnHand
            | TargetKind::AllEnemyHand => return !hand_candidates(op, controller, &self.state.players, sid).1.is_empty(),
            TargetKind::AllLeaders => return !leader_target_ids(op, &self.state.players).is_empty(),
            TargetKind::AllEnemyUnitsAndLeader => return true,
            TargetKind::AllOwnEmblems => {
                return self
                    .p(controller)
                    .emblems
                    .iter()
                    .any(|e| e.countdown.is_some() && op.emblem_id.as_ref().is_none_or(|id| *id == e.emblem_id))
            }
            _ => {}
        }
        if is_graveyard_target(op.target) {
            return !graveyard_candidates(op, controller, &self.state.players).is_empty();
        }
        if is_choice_target(op.target) || is_random_target(op.target) || is_all_target(op.target) {
            let mut c = target_candidates(op, controller, &self.state.players, sid);
            if cs == Partial::DependsOnTarget {
                c.retain(|&e| self.target_conditions_met(&op.conditions, e, controller, sid, 0));
            }
            return !c.is_empty();
        }
        true
    }
}
