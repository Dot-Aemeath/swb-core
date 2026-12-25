//! Unit abilities and shared event filters.

use super::*;
use crate::eval::*;
use crate::val::{Dict, Val};

// Limit checks, observations and snapshots use total activations. Only
// the operations of an explicitly repeating sequence see a cyclic index.
pub(super) fn activation_step(count: i64, period: Option<std::num::NonZeroU16>) -> i64 {
    period.map_or(count, |p| 1 + (count - 1) % i64::from(p.get()))
}

crate::str_enum!(AbilityEvent {
    CardPlayed = "card_played",
    FollowerSummoned = "follower_summoned",
    FollowerEvolved = "follower_evolved",
    FollowerSuperEvolved = "follower_super_evolved",
    BeforeAttack = "before_attack",
    BeforeCombat = "before_combat",
    AfterDamage = "after_damage",
    FollowerDestroyed = "follower_destroyed",
});

impl AbilityEvent {
    pub fn for_event(t: EventType) -> Option<Self> {
        Some(match t {
            EventType::CardPlayed => AbilityEvent::CardPlayed,
            EventType::FollowerSummoned => AbilityEvent::FollowerSummoned,
            EventType::FollowerEvolved => AbilityEvent::FollowerEvolved,
            EventType::FollowerSuperEvolved => AbilityEvent::FollowerSuperEvolved,
            EventType::AttackDeclared => AbilityEvent::BeforeAttack,
            EventType::CombatStarted => AbilityEvent::BeforeCombat,
            EventType::DamageDealt => AbilityEvent::AfterDamage,
            EventType::FollowerDestroyed => AbilityEvent::FollowerDestroyed,
            _ => return None,
        })
    }
}

impl Engine {
    /// Keep only immutable identity until the queued effects run. Board
    /// ownership and target identity come from the live or departed object.
    pub(super) fn dispatch_unit_event(
        &mut self,
        ev: &GameEvent,
        event: AbilityEvent,
        source: &Val,
        target: &Val,
        owner: i64,
    ) -> RuleResult {
        let Some(unit) = self.live_board(source).and_then(BoardCard::as_unit) else { return Ok(()) };
        let (card, entity, silenced) = (unit.definition, unit.entity_id, unit.printed_abilities_removed);
        let granted_attacks: Vec<Ops> = if event == AbilityEvent::BeforeAttack && !unit.granted_attack_abilities.is_empty()
        {
            unit.granted_attack_abilities.clone()
        } else {
            vec![]
        };
        if silenced && granted_attacks.is_empty() {
            return Ok(());
        }
        let triggers = if silenced {
            [None, None, None]
        } else {
            match event {
                AbilityEvent::BeforeAttack => [Some(Trigger::Attack), None, None],
                AbilityEvent::BeforeCombat => [Some(Trigger::Clash), None, None],
                AbilityEvent::FollowerEvolved | AbilityEvent::FollowerSuperEvolved => {
                    let sup = event == AbilityEvent::FollowerSuperEvolved;
                    let use_keyword = ev.metadata.get("trigger_abilities") != Some(&Val::Bool(false));
                    [
                        Self::event_counts_as_evolution(ev).then_some(Trigger::SelfEvolved),
                        sup.then_some(Trigger::SelfSuperEvolved),
                        use_keyword.then_some(if sup { Trigger::SuperEvolve } else { Trigger::Evolve }),
                    ]
                }
                _ => return Ok(()),
            }
        };
        let depth = self.state.effect_stack.len();
        let at = if matches!(event, AbilityEvent::BeforeAttack | AbilityEvent::BeforeCombat) {
            self.live_board(target).and_then(BoardCard::as_unit).map(|u| u.entity_id)
        } else {
            None
        };
        for ops in granted_attacks.into_iter().rev() {
            if ops.is_empty() {
                continue;
            }
            self.queue_effects(
                card,
                Some(entity),
                ops,
                owner,
                Trigger::Attack.as_str(),
                StartOpts { attack_target_entity_id: at, ..Default::default() },
            )?;
        }
        for trigger in triggers.into_iter().rev().flatten() {
            let ops = card.operations(trigger);
            if ops.is_empty() {
                continue;
            }
            self.queue_effects(
                card,
                Some(entity),
                ops.clone(),
                owner,
                trigger.as_str(),
                StartOpts { attack_target_entity_id: at, ..Default::default() },
            )?;
        }
        if self.state.effect_stack.len() != depth {
            self.continue_effects_depth(Some(depth))?;
        }
        Ok(())
    }

    pub(in crate::engine) fn event_card_filter_matches(
        &self,
        f: Option<&EventCardFilter>,
        event_type: &'static str,
        md: Option<&Dict>,
    ) -> bool {
        let f = match f {
            None => return true,
            Some(f) => f,
        };
        let empty = Dict::new();
        let md = md.unwrap_or(&empty);
        if let Some(cause) = &f.leave_cause {
            if md.get("cause").and_then(|v| v.as_str()) != Some(&**cause) {
                return false;
            }
        }
        if let Some(want) = f.health_decreased {
            let decreased = md.get("health_delta").and_then(|v| v.as_int()).unwrap_or(0) < 0;
            if decreased != want {
                return false;
            }
        }
        if event_type == "card_fused" {
            return match md.get("material_definitions") {
                Some(Val::List(defs)) => defs.iter().any(|d| match d {
                    Val::Card(c) => event_filter_matches(
                        f,
                        Some(c),
                        &EventSourceView { unit: None, current_cost: None, has_keyword: None, card_type: None },
                        None,
                        false,
                        false,
                    ),
                    _ => false,
                }),
                _ => false,
            };
        }
        let mut source = md.getv("source");
        if source.is_none() {
            source = md.getv("definition");
        }
        if source.is_none() {
            source = md.getv("card");
        }
        let mut enhanced = false;
        if event_type == "card_played" {
            if let (Some(Val::Int(cid)), Some(Val::Str(mid))) = (md.get("card_id"), md.get("mode_id")) {
                enhanced = rb().modes_for(*cid).iter().any(|m| m.mode_id == *mid && m.is_enhance());
            }
        }
        let kws: Option<Vec<Str>> = match md.get("keywords") {
            Some(Val::List(v)) => Some(
                v.iter()
                    .filter_map(|x| match x {
                        Val::Str(s) => Some(s.clone()),
                        _ => None,
                    })
                    .collect(),
            ),
            _ => None,
        };
        let cost_changed = md.get("cost_changed").is_some_and(|v| v.truthy());
        let md_card_type = if f.card_type.is_some() { md.get("card_type").and_then(|v| v.as_str()) } else { None };
        match source {
            Val::Card(c) => event_filter_matches(
                f,
                Some(c),
                &EventSourceView { unit: None, current_cost: None, has_keyword: None, card_type: md_card_type },
                kws.as_deref(),
                enhanced,
                cost_changed,
            ),
            Val::Board(_) => {
                let e = self.live_board(source).unwrap();
                match e {
                    BoardCard::Unit(u) => {
                        let hk = |k: &str| u.has_keyword(k);
                        event_filter_matches(
                            f,
                            Some(u.definition),
                            &EventSourceView { unit: Some(u), current_cost: None, has_keyword: Some(&hk), card_type: None },
                            kws.as_deref(),
                            enhanced,
                            cost_changed,
                        )
                    }
                    BoardCard::Amulet(a) => event_filter_matches(
                        f,
                        Some(a.definition),
                        &EventSourceView { unit: None, current_cost: None, has_keyword: None, card_type: Some("护符") },
                        kws.as_deref(),
                        enhanced,
                        cost_changed,
                    ),
                }
            }
            Val::Hand(h) => {
                let hk = |k: &str| h.has_keyword(k);
                event_filter_matches(
                    f,
                    Some(h.definition),
                    &EventSourceView {
                        unit: None,
                        current_cost: Some(h.current_cost()),
                        has_keyword: Some(&hk),
                        card_type: None,
                    },
                    kws.as_deref(),
                    enhanced,
                    cost_changed,
                )
            }
            other => event_filter_matches(
                f,
                other.card_definition(),
                &EventSourceView { unit: None, current_cost: None, has_keyword: None, card_type: md_card_type },
                kws.as_deref(),
                enhanced,
                cost_changed,
            ),
        }
    }

    pub(in crate::engine) fn event_counts_as_evolution(ev: &GameEvent) -> bool {
        ev.etype == EventType::FollowerEvolved
            || (ev.etype == EventType::FollowerSuperEvolved
                && ev.metadata.get("counts_as_evolution").is_none_or(|v| v.truthy()))
    }
}
