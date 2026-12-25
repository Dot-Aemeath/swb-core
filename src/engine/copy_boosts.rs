//! What a player can infer from hand effects after an opponent makes an
//! exact private copy of one of that player's cards. The same public
//! opportunity advances every candidate, regardless of the real outcome.
use super::*;
use std::sync::Arc;

fn self_boosts(card: Card) -> impl Iterator<Item = &'static CardListenerDefinition> {
    rb().listeners_for(card.card_id).iter().copied().filter(|rule| {
        rule.event == EventType::Spellboosted
            && rule.zone == ListenerZone::Hand
            && rule.source_relation == SourceRelation::SelfRel
            && rule.event_scope == EventScope::OwnerEvent
            && rule.turn_scope == TurnScope::AnyTurn
            && rule.event_filter.is_none()
            && !rule.once_per_turn
            && rule.max_activations.is_none()
            && rule.activation_period.is_none()
    })
}

impl CopyRuntime {
    pub(crate) fn boost_stats(card: Card, count: i64) -> Vec<StatModifier> {
        let mut stats = Vec::new();
        if count <= 0 || !card.is_follower || !card.listens_to(EventType::Spellboosted) {
            return stats;
        }
        for rule in self_boosts(card).filter(|r| r.conditions.is_empty()) {
            for op in rule.operations.iter() {
                if op.kind == EffectKind::BuffHandCard
                    && op.target == TargetKind::SelfTarget
                    && op.conditions.is_empty()
                    && op.amount_expr.is_none()
                    && op.secondary_expr.is_none()
                    && op.duration == ModifierDuration::Permanent
                {
                    stats.push(StatModifier {
                        modifier_id: 0,
                        attack_delta: count * op.amount,
                        health_delta: count * op.secondary_amount,
                        lifetime: ModifierLifetime::PERMANENT,
                    });
                }
            }
        }
        stats
    }

    fn boost(&mut self, source: Card, amount: i64) {
        let card = self.replacement.unwrap_or(source);
        if !card.has_ability(crate::kw::AbilityKeyword::Spellboost) {
            return;
        }
        self.mods.spellboost_count += amount;
        if !card.listens_to(EventType::Spellboosted) {
            return;
        }
        self.mods.stat_modifiers.extend(Self::boost_stats(card, amount));
        for rule in self_boosts(card) {
            let [c] = &rule.conditions[..] else { continue };
            if c.ctype != ConditionType::SourceSpellboostCountAtLeast || self.mods.spellboost_count < c.value {
                continue;
            }
            for op in rule.operations.iter() {
                if op.kind == EffectKind::Transform
                    && op.target == TargetKind::EventSource
                    && op.conditions.is_empty()
                    && op.mode.is_none()
                {
                    if let Some(next) = op.card_id.and_then(|id| rb().card(id)) {
                        // The current threshold spell turns into a non-boostable card.
                        *self = Self { replacement: Some(next), ..Default::default() };
                        return;
                    }
                }
            }
        }
    }
}

pub(super) fn record_copy_boost(h: &mut HandCard, amount: i64) {
    let Some(src) = &h.copy_source else { return };
    // A private hand transformation into a random enemy-deck card
    // also has an owner-known source pool, even when its slot is unknown.
    if src.candidate_owner.is_none() {
        Arc::make_mut(h.copy_source.as_mut().unwrap()).public_boosts += amount;
        return;
    }
    advance_exact_copy(h, |r, card| r.boost(card, amount));
}

impl Engine {
    /// Resolve a public, filtered whole-hand effect against each possible
    /// definition before inspecting the private list of recipients. Even
    /// an empty set of actual targets must produce the same evidence.
    pub(super) fn record_copy_filter(&mut self, owner: i64, controller: i64, op: &Op, fid: u64) -> RuleResult {
        let Some(filter) = &op.hand_filter else {
            return Ok(());
        };
        if !matches!(op.kind, EffectKind::ChangeCost | EffectKind::BuffHandCard)
            || filter.cost_min.is_some()
            || filter.cost_max.is_some()
            || !self.public_hand_condition(op, fid)?
        {
            return Ok(());
        }
        let lifetime = ModifierLifetime::for_effect(op.duration, controller, self.current_player());
        for h in &mut self.pm(owner).hand {
            if !h.copy_source.as_deref().is_some_and(|s| s.candidate_owner.is_some()) {
                continue;
            }
            advance_exact_copy(h, |r, card| {
                let card = r.replacement.unwrap_or(card);
                if !crate::eval::hand_filter_matches_card(filter, card) {
                    return;
                }
                r.apply_hand_op(card, op, lifetime);
            });
        }
        Ok(())
    }
}

/// Only public events for which hand effects can be predicted. Self
/// draws and fusions are private. Spellboost has its own per-card path.
pub(super) fn visible_hand_event(event: EventType) -> bool {
    matches!(
        event,
        EventType::AmuletActivated
            | EventType::FollowerSuperEvolved
            | EventType::FollowerEvolved
            | EventType::FollowerSummoned
            | EventType::EntityLeftPlay
            | EventType::EarthRiteActivated
            | EventType::TurnEnded
            | EventType::CardPlayed
    )
}

impl Engine {
    /// The event's own source abilities can add a new card. Only copies
    /// present at emission can react, including hypothetical listeners
    /// that the privately selected card did not have.
    pub(super) fn record_copy_listeners(&mut self, ev: &GameEvent) {
        use crate::eval::{evaluate_conditions_without_target, Partial};
        let active = if ev.etype == EventType::TurnEnded { ev.player_index } else { self.current_player() };
        for &(owner, eid, form) in &ev.copy_slots {
            let Some(i) = self.find_hand_card(owner, eid) else { continue };
            let h = &self.p(owner).hand[i];
            if h.form != form {
                continue;
            }
            let Some(s) = h.copy_source.as_deref().filter(|s| s.candidate_owner.is_some()) else { continue };
            let mut effects = Vec::new();
            for (k, &source) in s.candidates.iter().enumerate() {
                let card = s.candidate_runtime.get(k).and_then(|r| r.replacement).unwrap_or(source);
                if !Self::matches_listener_event(ev, |ty| card.listens_to(ty)) {
                    continue;
                }
                for d in rb().listeners_for(card.card_id) {
                    if !Self::matches_listener_event(ev, |ty| d.event == ty)
                        || d.zone != ListenerZone::Hand
                        || d.once_per_turn
                        || d.max_activations.is_some()
                        || d.activation_period.is_some()
                        || !Self::listener_scope_matches(owner, d, ev, active, eid)
                        || !self.event_card_filter_matches(d.event_filter.as_ref(), d.event.as_str(), Some(&ev.metadata))
                        || d.conditions.iter().any(|c| {
                            !matches!(
                                c.ctype,
                                ConditionType::ControllerHealthAtMost | ConditionType::ControllerComboAtLeast
                            )
                        })
                    {
                        continue;
                    }
                    if !d.conditions.is_empty() {
                        let mut ctx = self.ectx(owner);
                        if ev.etype == EventType::TurnEnded && ev.player_index == owner {
                            ctx.combo_override = ev.metadata.int("cards_played_this_turn");
                            ctx.health_override = Self::end_hand_health(&ev.metadata, eid);
                        }
                        if evaluate_conditions_without_target(&d.conditions, &ctx) != Partial::True {
                            continue;
                        }
                    }
                    for op in d.operations.iter().filter(|op| {
                        op.target == TargetKind::SelfTarget
                            && op.conditions.is_empty()
                            && op.amount_expr.is_none()
                            && op.secondary_expr.is_none()
                    }) {
                        effects.push((k, op));
                    }
                }
            }
            // Common post-copy changes must be consumed even with no
            // matching listener. Otherwise a private candidate would
            // control whether the recipient can see a public increment.
            if effects.is_empty() && h.public_runtime.is_none() && s.evolutions_base == h.evolutions_while_in_hand {
                continue;
            }
            let mut ordinal = 0;
            advance_exact_copy(&mut self.pm(owner).hand[i], |r, source| {
                let card = r.replacement.unwrap_or(source);
                for &(_, op) in effects.iter().filter(|(k, _)| *k == ordinal) {
                    let lifetime = ModifierLifetime::for_effect(op.duration, owner, active);
                    r.apply_hand_op(card, op, lifetime);
                }
                ordinal += 1;
            });
        }
    }
}

impl CopyRuntime {
    fn apply_hand_op(&mut self, card: Card, op: &Op, lifetime: ModifierLifetime) {
        match op.kind {
            EffectKind::ChangeCost => {
                if let Some(mode) = op.mode {
                    self.mods.cost_modifiers.push(CostModifier { modifier_id: 0, mode, amount: op.amount, lifetime });
                }
            }
            EffectKind::BuffHandCard | EffectKind::SwapStats if card.is_follower => {
                let (attack_delta, health_delta) = if op.kind == EffectKind::SwapStats {
                    let (a, b) = self
                        .mods
                        .stat_modifiers
                        .iter()
                        .fold((card.attack.unwrap_or(0), card.life.unwrap_or(0)), |(a, b), m| {
                            (a + m.attack_delta, b + m.health_delta)
                        });
                    (b.max(1) - a, a.max(0) - b)
                } else {
                    (op.amount, op.secondary_amount)
                };
                self.mods.stat_modifiers.push(StatModifier { modifier_id: 0, attack_delta, health_delta, lifetime });
            }
            EffectKind::AddKeyword if card.is_follower && op.duration == ModifierDuration::Permanent => {
                if let Some(k) = op.keyword.as_deref().and_then(crate::kw::Rt::from_name_normalized) {
                    self.removed &= !k.bit();
                    self.added |= k.bit();
                }
            }
            _ => {}
        }
    }
}

fn advance_exact_copy(h: &mut HandCard, mut apply: impl FnMut(&mut CopyRuntime, Card)) {
    let Some(src) = &h.copy_source else { return };
    // Consume the post-copy changes on *all* branches. Even the presence
    // of an earlier discount must not reveal whether a transform occurred.
    let costs: Vec<_> = h.public_cost_modifiers().cloned().collect();
    let stats: Vec<_> = h.public_stat_modifiers().cloned().collect();
    let gauge = (h.evolutions_while_in_hand - src.evolutions_base).max(0)
        + h.public_runtime.as_deref().map_or(0, |r| r.union_bonus);
    let s = Arc::make_mut(h.copy_source.as_mut().unwrap());
    if s.exact_enemy_copy && s.selection == CopySelection::Independent && !costs.is_empty() {
        s.folded_discount = match &costs[..] {
            [m] if m.mode == CostChangeMode::Subtract && m.amount > 0 && m.lifetime == ModifierLifetime::PERMANENT => {
                Some(m.amount)
            }
            _ => None,
        };
    }
    s.candidate_runtime.resize_with(s.candidates.len(), Default::default);
    for (&card, r) in s.candidates.iter().zip(&mut s.candidate_runtime) {
        r.mods.cost_modifiers.extend_from_slice(&costs);
        if r.replacement.unwrap_or(card).is_follower {
            r.mods.stat_modifiers.extend_from_slice(&stats);
        }
        r.gauge_bonus += gauge;
        r.clear_ids();
        apply(r, card);
    }
    s.candidate_runtime = CopyRuntime::compact(std::mem::take(&mut s.candidate_runtime));
    s.evolutions_base = h.evolutions_while_in_hand;
    s.public_boosts = 0;
    h.public_runtime = None;
}
