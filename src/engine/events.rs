//! Ordered event dispatch. Both the immediate path and a nested answer
//! enter the same stage machine. Each paused event owns its queue suffix.
mod emit;

use super::triggers::AbilityEvent;
use super::*;
use crate::dict;
use crate::val::Val;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug)]
enum Stage {
    Source,
    Defender,
    Listeners,
    Emblems,
    Complete,
}

#[derive(Clone)]
pub(crate) struct PendingEvent {
    pub(super) event: GameEvent,
    next: Stage,
    pub(super) remaining: VecDeque<GameEvent>,
}

impl PendingEvent {
    pub(super) fn visit_refs(&self, visit: &mut impl FnMut(&Val)) {
        for ev in std::iter::once(&self.event).chain(&self.remaining) {
            for (_, v) in &ev.metadata.0 {
                visit(v);
            }
        }
    }

    // The legacy diagnostic format labels the last stage completed.
    pub(crate) fn snapshot(&self) -> Dict {
        let label = match self.next {
            Stage::Source => "faith_done",
            // Only combat dispatches a defender. An evolution or attack
            // choice goes directly from its source to the listeners.
            Stage::Listeners if self.event.etype == EventType::CombatStarted => "target_done",
            Stage::Defender | Stage::Listeners => "source_done",
            Stage::Emblems => "listeners_done",
            Stage::Complete => "emblems_done",
        };
        let pending = self.remaining.iter().cloned().map(|e| Val::Event(Box::new(e))).collect();
        dict! {
            "remaining_events"=>Val::List(pending),
            "event"=>Val::Event(Box::new(self.event.clone())),
            "source"=>self.event.ability_source().clone(),
            "target"=>self.event.metadata.getv("target").clone(),
            "ability_event"=>self.event.ability().map_or(Val::None,|a|Val::Enum(a.as_str())),
            "phase"=>label,
        }
    }
}

impl GameEvent {
    fn ability_source(&self) -> &Val {
        let source = self.metadata.getv("source");
        if source.is_none() {
            self.metadata.getv("definition")
        } else {
            source
        }
    }

    fn ability(&self) -> Option<AbilityEvent> {
        let ability = AbilityEvent::for_event(self.etype)?;
        if !matches!(self.etype, EventType::FollowerEvolved | EventType::FollowerSuperEvolved)
            && self.metadata.get("trigger_abilities") == Some(&Val::Bool(false))
        {
            return None;
        }
        if self.etype == EventType::FollowerSummoned && self.metadata.getv("via").as_str() != Some("play") {
            return None;
        }
        Some(ability)
    }
}

impl Engine {
    /// Standard settlement after a command, effect or timing window.
    /// Some stages explicitly defer deaths and dispatch events only.
    /// A new choice suspends work. It never counts as a settled turn.
    #[inline]
    pub fn settle(&mut self) -> RuleResult {
        self.resolve_event_queue()?;
        self.stabilize()?;
        Ok(())
    }

    pub fn resolve_event_queue(&mut self) -> RuleResult {
        self.check_leader_death()?;
        if self.card_listener_batch_active() {
            return Ok(());
        }
        loop {
            while let Some(ev) = {
                if self.state.event_queue.front().is_some_and(|ev| ev.etype == EventType::AmuletDestroyed)
                    && self.state.effect_stack.iter().any(|frame| frame.amulet_activation)
                {
                    return Ok(());
                }
                if self.state.event_queue.is_empty() {
                    None
                } else {
                    self.step()?;
                    self.state.event_queue.pop_front()
                }
            } {
                if self.terminated() {
                    continue;
                }
                if ev.etype == EventType::FollowerDestroyed {
                    self.resolve_super_evolution_attack_bonus(ev.source_id)?;
                    if self.terminated() {
                        continue;
                    }
                }
                if ev.faith_sources.as_deref().is_none_or(|fs| !fs.is_empty())
                    && self.state.players.get(ev.player_index as usize).is_some_and(|p| !p.faiths.is_empty())
                {
                    let trigger = match ev.etype {
                        EventType::CardPlayed if self.event_is_enhanced_card_play(&ev) => Some(FaithTrigger::CardEnhanced),
                        EventType::FollowerSummoned => Some(FaithTrigger::FollowerSummoned),
                        EventType::AmuletDestroyed => Some(FaithTrigger::AmuletDestroyed),
                        EventType::ModeSelected => Some(FaithTrigger::ModeSelected),
                        _ if Self::event_counts_as_evolution(&ev) => Some(FaithTrigger::FollowerEvolved),
                        _ => None,
                    };
                    if let Some(trigger) = trigger {
                        self.advance_faiths_for_event(ev.player_index, trigger, &ev)?;
                    }
                }
                if self.state.pending_choice().is_none()
                    && ev.copy_slots.is_empty()
                    && ev.listener_sources.as_deref().is_some_and(<[_]>::is_empty)
                    && ev.emblem_sources.as_deref().is_some_and(<[_]>::is_empty)
                    && !matches!(
                        ev.etype,
                        EventType::AttackDeclared
                            | EventType::CombatStarted
                            | EventType::FollowerEvolved
                            | EventType::FollowerSuperEvolved
                    )
                {
                    continue;
                }
                if let Some(next) = self.dispatch_stages(&ev, Stage::Source)? {
                    let remaining = std::mem::take(&mut self.state.event_queue);
                    self.resolution.suspended_event_stack.push(PendingEvent { event: ev, next, remaining });
                    return Ok(());
                }
            }
            if self.state.pending_choice().is_some()
                || self.resolution.suspended_event_stack.is_empty()
                || self.event_trigger_batch_active()
            {
                return Ok(());
            }
            let Some(mut frame) = self.resolution.suspended_event_stack.pop() else { return Ok(()) };
            if let Some(next) = self.dispatch_stages(&frame.event, frame.next)? {
                frame.next = next;
                self.resolution.suspended_event_stack.push(frame);
                return Ok(());
            }
            self.state.event_queue.append(&mut frame.remaining);
        }
    }

    /// Return the next unexecuted stage if a trigger requested input.
    fn dispatch_stages(&mut self, ev: &GameEvent, mut stage: Stage) -> RuleResult<Option<Stage>> {
        loop {
            if self.state.pending_choice().is_some() {
                return Ok(Some(stage));
            }
            match stage {
                Stage::Source => {
                    stage = Stage::Listeners;
                    // Other event types have listener rules only. They need
                    // neither a board lookup nor an owned Unit snapshot.
                    if matches!(
                        ev.etype,
                        EventType::AttackDeclared
                            | EventType::CombatStarted
                            | EventType::FollowerEvolved
                            | EventType::FollowerSuperEvolved
                    ) {
                        if let Some(ability) = ev.ability() {
                            let source = ev.ability_source();
                            if !source.is_none() {
                                self.dispatch_unit_event(ev, ability, source, ev.metadata.getv("target"), ev.player_index)?;
                                if ev.etype == EventType::CombatStarted {
                                    stage = Stage::Defender;
                                }
                            }
                        }
                    }
                }
                Stage::Defender => {
                    self.dispatch_unit_event(
                        ev,
                        AbilityEvent::BeforeCombat,
                        ev.metadata.getv("target"),
                        ev.ability_source(),
                        1 - ev.player_index,
                    )?;
                    stage = Stage::Listeners;
                }
                Stage::Listeners => {
                    if !ev.copy_slots.is_empty() || !ev.listener_sources.as_deref().is_some_and(<[_]>::is_empty) {
                        self.dispatch_card_listeners(ev)?;
                    }
                    stage = Stage::Emblems;
                }
                Stage::Emblems => {
                    if !ev.emblem_sources.as_deref().is_some_and(<[_]>::is_empty) {
                        if let Some(trigger) = Self::emblem_trigger_for_event(ev) {
                            self.dispatch_emblem_triggers(
                                trigger,
                                Some(ev.player_index),
                                ev.source_id,
                                Some(&ev.metadata),
                                ev.emblem_sources.as_deref(),
                                false,
                            )?;
                        }
                    }
                    stage = Stage::Complete;
                }
                Stage::Complete => return Ok(None),
            }
        }
    }

    fn event_is_enhanced_card_play(&self, ev: &GameEvent) -> bool {
        if ev.etype != EventType::CardPlayed {
            return false;
        }
        match (ev.metadata.get("card_id"), ev.metadata.get("mode_id")) {
            (Some(Val::Int(cid)), Some(Val::Str(mid))) => {
                rb().modes_for(*cid).iter().any(|m| m.mode_id == *mid && m.is_enhance())
            }
            _ => false,
        }
    }

    pub(super) fn resolve_super_evolution_attack_bonus(&mut self, destroyed: Option<i64>) -> RuleResult {
        let ctx = match &mut self.resolution.active_super_evolution_attack {
            None => return Ok(()),
            Some(c) => c,
        };
        if ctx.bonus_resolved || destroyed != Some(ctx.target_id) {
            return Ok(());
        }
        ctx.bonus_resolved = true;
        let (controller, attacker_id, acid, tid) = (ctx.controller, ctx.attacker_id, ctx.attacker_card_id, ctx.target_id);
        let tp = 1 - controller;
        let mut e = GameEvent::new(EventType::SuperEvolutionAttackBonus, controller);
        e.source_id = Some(attacker_id);
        e.target_id = Some(leader_target_id(tp));
        e.amount = 1;
        e.metadata = dict! {"attacker_card_id" => acid, "destroyed_follower_id" => tid};
        self.emit(e);
        let dealer = combat::DamageSource { entity_id: Some(attacker_id), card_id: Some(acid) };
        self.apply_damage_from(dealer, None, 1, DamageType::Effect, controller, None, Some(tp))?;
        self.check_game_over()?;
        Ok(())
    }
}
