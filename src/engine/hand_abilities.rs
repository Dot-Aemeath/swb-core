//! Evidence a player can derive from another player's hand effects.
use super::*;
use crate::kw::Rt;

/// Only accept a fresh public card created in this very frame. A child
/// random or selection frame inherits the bindings, not the public proof.
fn created_here(frame: &EffectFrame, key: &str, card: &HandCard) -> bool {
    card.public_known
        && frame.target_bindings.get(key).is_some_and(|b| b.ids().eq([card.entity_id]))
        && frame.operations.iter().any(|op| {
            op.kind == EffectKind::AddCard && op.card_id == Some(card.card_id()) && op.target_key.as_deref() == Some(key)
        })
}

fn visible_condition(c: &Condition) -> bool {
    match c.ctype {
        ConditionType::ControllerComboAtLeast => true,
        ConditionType::Compare => {
            matches!(c.left.as_deref(), Some(e) if e.etype == ExprType::ControllerBoardCount)
                && matches!(c.right.as_deref(), Some(e) if e.etype == ExprType::Constant)
        }
        _ => false,
    }
}

// The real hand may no longer match a public name. Drop the evidence on
// both branches, before consulting the actual target or its current cost.
fn retire_if_ambiguous(p: &mut PlayerState, ambiguous: impl Fn(&HandCard) -> bool) {
    let span = p.public_hand_span();
    let mut retire_span = false;
    for (slot, card) in p.hand.iter_mut().enumerate() {
        if !card.public_known || !ambiguous(card) {
            continue;
        }
        retire_span |= span.is_some_and(|[lo, hi]| (lo..hi).contains(&slot));
        p.hand_links = Default::default();
        card.public_known = false;
        card.public_runtime = None;
        card.copy_source = None;
    }
    if let Some([lo, hi]) = span.filter(|_| retire_span) {
        // A newly uncertain name can interleave with any previously
        // hidden slot. Its neighbours' names are still public.
        for h in &mut p.hand[lo..hi] {
            if !h.public_known {
                h.public_runtime = None;
                h.copy_source = None;
            }
        }
        if p.hand[lo..hi].iter().all(|h| !h.public_known) {
            p.hand_span = None;
        }
    }
}

impl Engine {
    /// A private choice is an opportunity for every eligible revealed
    /// card, even after another turn or a live reconstruction.
    pub(super) fn record_private_hand_change(&mut self, owner: i64, effect: &OpRef) {
        if effect.target != TargetKind::OwnHand || effect.amount <= 0 {
            return;
        }
        let amount = u16::try_from(effect.amount).unwrap_or(u16::MAX);
        for h in &mut self.pm(owner).hand {
            // A private price change can explain a later payment. Mark the
            // opportunity for all possible recipients, never just the hit.
            if effect.kind == EffectKind::ChangeCost {
                if let Some(s) =
                    h.copy_source.as_mut().filter(|s| s.candidate_owner.is_some() && !s.candidate_runtime.is_empty())
                {
                    let s = std::sync::Arc::make_mut(s);
                    for (&card, r) in s.candidates.iter().zip(&mut s.candidate_runtime) {
                        if effect
                            .hand_filter
                            .as_ref()
                            .is_none_or(|f| crate::eval::hand_filter_matches_card(f, r.replacement.unwrap_or(card)))
                        {
                            r.uncertain_cost = true;
                        }
                    }
                }
            }
            if !h.public_known
                || effect.hand_filter.as_ref().is_some_and(|f| !crate::eval::hand_filter_matches_card(f, h.definition))
            {
                continue;
            }
            let v = match effect.kind {
                EffectKind::ChangeCost => match effect.mode {
                    Some(CostChangeMode::Add) => &mut h.public_runtime_mut().uncertainty.surcharge,
                    Some(CostChangeMode::Subtract) => &mut h.public_runtime_mut().uncertainty.discount,
                    _ => continue,
                },
                EffectKind::SpellboostHand
                    if h.definition.listens_to(EventType::Spellboosted)
                        && rb().listeners_for(h.card_id()).iter().any(|l| {
                            l.event == EventType::Spellboosted
                                && l.operations.iter().any(|op| op.kind == EffectKind::Transform)
                        }) =>
                {
                    &mut h.public_runtime_mut().uncertainty.extra_boosts
                }
                _ => continue,
            };
            *v = v.saturating_add(amount);
        }
        if effect.kind == EffectKind::SpellboostHand {
            self.retire_boost_thresholds(owner, None, 0);
        }
    }

    pub(super) fn retire_cost_thresholds(&mut self, owner: i64, filter: Option<&HandFilter>) {
        let Some(f) = filter.filter(|f| f.cost_min.is_some() || f.cost_max.is_some()) else { return };
        retire_if_ambiguous(self.pm(owner), |h| {
            let Some(r) = &h.public_runtime else { return false };
            let u = r.uncertainty;
            if u.surcharge == 0 && u.discount == 0 {
                return false;
            }
            let mods: Vec<_> = h.public_cost_modifiers().cloned().collect();
            let cost = apply_cost_modifiers(h.definition.cost, &mods) - r.spellboost * h.spellboost_cost_reduction();
            let low = (cost - i64::from(u.discount)).max(0);
            let high = (cost + i64::from(u.surcharge)).max(0);
            let first = low.max(f.cost_min.unwrap_or(0));
            first <= high
                && crate::eval::hand_filter_matches_def(f, h.definition, first)
                && (low < first || f.cost_max.is_some_and(|max| high > max))
        });
    }

    pub(super) fn retire_boost_thresholds(&mut self, owner: i64, recipient: Option<i64>, public_increase: i64) {
        retire_if_ambiguous(self.pm(owner), |h| {
            if recipient.is_some_and(|id| h.entity_id != id) {
                return false;
            }
            let Some(r) = &h.public_runtime else { return false };
            let extra = i64::from(r.uncertainty.extra_boosts);
            if extra == 0 {
                return false;
            }
            let minimum = r.spellboost.saturating_add(public_increase);
            rb().listeners_for(h.card_id()).iter().any(|l| {
                l.event == EventType::Spellboosted
                    && l.operations.iter().any(|op| op.kind == EffectKind::Transform)
                    && l.conditions.iter().any(|cond| {
                        cond.ctype == ConditionType::SourceSpellboostCountAtLeast
                            && minimum < cond.value
                            && cond.value <= minimum.saturating_add(extra)
                    })
            })
        });
    }

    /// The event and every condition must be public. A name alone says
    /// nothing about a private choice, a draw or a targeted Spellboost.
    pub(super) fn public_self_listener(&self, frame: &EffectFrame, card: &HandCard) -> bool {
        let Some(active) = frame.hand_listener() else { return false };
        if !card.public_known || active.source.entity != card.entity_id || active.source.card.card_id != card.card_id() {
            return false;
        }
        let Some(d) = rb().listeners_for(card.card_id()).get(active.index) else { return false };
        if d.conditions
            .iter()
            .any(|c| !matches!(c.ctype, ConditionType::ControllerHealthAtMost | ConditionType::ControllerComboAtLeast))
            || d.operations.iter().any(|op| {
                op.target != TargetKind::SelfTarget
                    || !op.conditions.is_empty()
                    || op.amount_expr.is_some()
                    || op.secondary_expr.is_some()
                    || !matches!(op.kind, EffectKind::SwapStats | EffectKind::BuffHandCard | EffectKind::ChangeCost)
            })
        {
            return false;
        }
        match d.event {
            EventType::Spellboosted => frame
                .listener_batch_id
                .and_then(|bid| self.resolution.listener_batches.get(bid))
                .is_some_and(|b| b.metadata.getv("public_boost").truthy()),
            other => super::copy_boosts::visible_hand_event(other),
        }
    }

    pub(super) fn public_hand_grant(&self, frame: &EffectFrame, effect: &OpRef, owner: i64, index: usize) -> bool {
        let card = &self.p(owner).hand[index];
        if !card.public_known
            || effect.duration != ModifierDuration::Permanent
            || !effect.conditions.iter().all(visible_condition)
        {
            return false;
        }
        match effect.target {
            TargetKind::PreviousTarget => effect.target_key.as_deref().is_some_and(|key| created_here(frame, key, card)),
            TargetKind::SelfTarget => {
                let Some(active) = frame.hand_listener() else { return false };
                rb().listeners_for(card.card_id()).get(active.index).is_some_and(|d| {
                    d.event == EventType::FollowerSuperEvolved
                        && d.conditions.is_empty()
                        && d.event_filter.is_none()
                        && d.operations.len() == 1
                        && d.operations[0].kind == EffectKind::AddKeyword
                })
            }
            _ => false,
        }
    }

    /// Remember a uniform one-of grant before drawing randomness. Never
    /// derive the set by inspecting what ended up in the opponent's hand.
    pub(super) fn record_hand_keyword_options(&mut self, frame: &EffectFrame, effect: &OpRef) {
        if effect.amount != 1 || effect.random_choice_history_key.is_some() || !effect.conditions.is_empty() {
            return;
        }
        let mut mask = 0;
        let mut target = None;
        for option in &effect.random_choice_options {
            if option.operations.len() != 1 {
                return;
            }
            let op = &option.operations[0];
            if op.kind != EffectKind::AddKeyword
                || op.target != TargetKind::PreviousTarget
                || op.duration != ModifierDuration::Permanent
                || !op.conditions.is_empty()
            {
                return;
            }
            let Some(key) = op.target_key.as_deref() else { return };
            if target.is_some_and(|prev| key != prev) {
                return;
            }
            target = Some(key);
            let Some(rt) = op.keyword.as_deref().and_then(Rt::from_name_normalized) else { return };
            if mask & rt.bit() != 0 {
                return;
            }
            mask |= rt.bit();
        }
        let Some(key) = target else { return };
        let Some(id) = frame.target_bindings.get(key).and_then(|b| b.ids().next()) else { return };
        let pi = frame.controller;
        let Some(index) = self.find_hand_card(pi, id) else { return };
        if created_here(frame, key, &self.p(pi).hand[index]) {
            self.pm(pi).hand[index].public_runtime_mut().abilities.one_of = mask;
        }
    }
}
