//! Read-only counters shared between the compact and full layouts.
use super::*;
use crate::state::ModifierLifetime;
use crate::types::{CostChangeMode, ModifierDuration};
/// The cap can differ even after the reservation has been paid. Payments
/// and pending reservations are public to both players for this half-turn.
pub(crate) fn extra_pp_flags(me: &PlayerState, op: &PlayerState, turn: i64) -> u8 {
    let paid = |p: &PlayerState| u8::from(!p.extra_pp_pending && p.extra_pp_active_turn == Some(turn));
    paid(me) | (u8::from(op.extra_pp_pending) << 1) | (paid(op) << 2)
}

/// Public progress towards playing all costs 1..=8. The played form,
/// not the printed follower or actual PP payment, determines its base
/// cost. Neither the identity log nor its newest 40 entries suffice.
pub(crate) fn played_cost_mask(p: &PlayerState) -> u8 {
    p.plays.cost_mask()
}

/// Sums of visible additive changes across the opposing hand.
pub(crate) fn public_hand_cost_changes(p: &PlayerState) -> [u8; 2] {
    // A slot can have both public and private adjustments. The public
    // record permits counting the announced amounts, never looking up
    // printed costs, inferring floors, or revealing a card's position.
    let mut amounts = [0u8; 2];
    for h in &p.hand {
        if h.public_runtime.is_none() || h.cost_modifiers.is_empty() {
            continue;
        }
        for m in h.public_cost_modifiers() {
            let i = match m.mode {
                CostChangeMode::Add => 0,
                CostChangeMode::Subtract => 1,
                _ => continue,
            };
            amounts[i] = amounts[i].saturating_add(c8(m.amount));
        }
    }
    amounts
}

/// Only the viewer's own hand. Suppress printed abilities, including cards
/// whose text mentions a keyword that is conditional on a later event.
pub(crate) fn hand_runtime(c: &HandCard) -> u8 {
    if c.permanent_keywords == 0
        && c.temporary_keywords.is_empty()
        && !c.last_words_removed
        && c.granted_last_words.is_empty()
    {
        return 0;
    }
    let added = c.effective_rt() & !c.definition.intrinsic_rt();
    ((added & Rt::Storm.bit() != 0) as u8)
        | (((added & Rt::Rush.bit() != 0) as u8) << 1)
        | (((added & Rt::Ward.bit() != 0) as u8) << 2)
        | (((added & Rt::Bane.bit() != 0) as u8) << 3)
        | ((c.last_words_removed as u8) << 4)
        | ((c.granted_last_words.len().min(7) as u8) << 5)
}

// Keep the nine keyword bits intact. Attack bans can change the next
// turn's legal targets even when the unit has no attacks left right now.
const _: () = assert!(Rt::ALL.len() <= 9);

#[inline]
pub(crate) fn attack_bans(u: &Unit, active: i64, owner_max_mana: i64) -> u8 {
    if u.attack_restrictions.is_empty() {
        return 0;
    }
    use AttackRestriction::*;
    use ModifierDuration::*;
    let (mut units, mut leader) = (0, 0);
    for m in &u.attack_restrictions {
        if m.restriction == CannotAttackUnlessOverflow {
            if owner_max_mana < 7 {
                units = 3;
                leader = 3;
            }
            continue;
        }
        let through = match (m.lifetime.duration(), m.lifetime.player()) {
            (UntilEndOfTurn | UntilEndOfControllerTurn | UntilEndOfOpponentTurn, Some(pi)) => {
                if pi == active {
                    1
                } else {
                    2
                }
            }
            (UntilStartOfNextTurn | UntilStartOfControllerNextTurn, Some(pi)) => {
                if pi == active {
                    2
                } else {
                    1
                }
            }
            _ => 3,
        };
        if matches!(m.restriction, CannotAttack | CannotAttackUnits) {
            units = units.max(through);
        }
        if matches!(m.restriction, CannotAttack | CannotAttackLeader) {
            leader = leader.max(through);
        }
    }
    units | (leader << 2)
}

/// Grants of the same duration take the maximum, never add. Zero for
/// an ordinary one-attack unit keeps old observations a valid baseline.
#[inline]
pub(crate) fn attack_limits(u: &Unit) -> u8 {
    if u.attack_capacity_modifiers.is_empty() {
        return 0;
    }
    let mut permanent = 1;
    let mut temporary = 1;
    for m in &u.attack_capacity_modifiers {
        if m.lifetime == ModifierLifetime::PERMANENT {
            permanent = permanent.max(m.attacks_per_turn);
        } else {
            temporary = temporary.max(m.attacks_per_turn);
        }
    }
    (permanent - 1).min(3) as u8 | (((temporary - 1).min(3) as u8) << 2)
}

// The current bundle has at most one stateful trigger per board object
// or emblem. A contract test checks this and the two-bit range. Counts
// without a limit, cycle or once-per-turn gate have no effect on play.
fn phase(count: i64, period: Option<std::num::NonZeroU16>, maximum: Option<i64>) -> u8 {
    if let Some(p) = period {
        count.rem_euclid(i64::from(p.get())).min(3) as u8
    } else if maximum.is_some() {
        count.clamp(0, 3) as u8
    } else {
        0
    }
}

pub(crate) fn listener_progress(st: &GameState, eid: i64, card: i64, zone: crate::types::ListenerZone) -> u8 {
    if st.listener_activation_counts.is_empty() && st.listener_once_per_turn_used.is_empty() {
        return 0;
    }
    for (i, def) in crate::bundle::bundle().listeners_for(card).iter().enumerate() {
        if def.zone != zone {
            continue;
        }
        let key = (eid, card, i as i64);
        if def.once_per_turn && st.listener_once_per_turn_used.contains(&key) {
            return 1;
        }
        if def.activation_period.is_some() || def.max_activations.is_some() {
            let n = st.listener_activation_counts.iter().find(|(k, _)| *k == key).map_or(0, |(_, n)| *n);
            return phase(n, def.activation_period, def.max_activations);
        }
    }
    0
}

/// The random event announces each selected option. The next effect
/// depends on the set, independent of its order. tests/random_progress.rs
/// checks that the content fits a single three-option set per source.
pub(crate) fn used_options(history: &[(crate::types::Str, Vec<i64>)]) -> u8 {
    let mut mask = 0;
    for (_, used) in history {
        for &option in used {
            if (0..3).contains(&option) {
                mask |= 1 << option;
            }
        }
    }
    mask
}

pub(crate) fn emblem_progress(st: &GameState, em: &EmblemInstance) -> u8 {
    if !em.once_per_turn_used.is_empty() {
        return 1;
    }
    for (i, tr) in em.definition.triggers.iter().enumerate() {
        if tr.activation_period.is_some() || tr.max_activations.is_some() {
            return phase(em.activation_count(i), tr.activation_period, tr.max_activations);
        }
    }
    listener_progress(st, em.entity_id, em.source_card_id(), crate::types::ListenerZone::LeaderArea)
}
