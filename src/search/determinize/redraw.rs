//! Rebuild affected runtime state using public changes. Unknown modifiers,
//! private ancestry and original roll results must not cross this boundary.
use super::*;
/// A face-down draw may have a public cost change, independent of its
/// private boosts, keyword grants and deck modifiers.
fn redraw_unseen(hc: &mut HandCard, def: Card) {
    let mut fresh = crate::engine::Engine::make_hand_card(def, hc.entity_id, CardOrigin::Deck, None, &[]);
    public_runtime(hc, &mut fresh);
    *hc = fresh;
}

/// Interleave the known and hidden subsequences with the search seed.
/// Neither subsequence changes order and no later draw may enter the span.
pub(super) fn sample_hand_positions(p: &mut PlayerState, rng: &mut Rng) -> Result<(), EngineError> {
    let Some([lo, hi]) = p.public_hand_span() else { return Ok(()) };
    if lo > hi || hi > p.hand.len() {
        return Err(EngineError::Internal("Invalid public hand span".into()));
    }
    let (mut known, mut hidden): (Vec<_>, Vec<_>) = p.hand.drain(lo..hi).partition(|h| h.public_known);
    if known.iter().any(|h| !h.fused_material_ids.is_empty()) {
        known.sort_by_key(|c| p.public_hand_order(c));
        let first = known.iter().take_while(|h| h.fused_material_ids.is_empty()).count();
        // The reveal of a previously unknown subject carries no position
        // relative to the other public cards either.
        for i in first..known.len() {
            let j = rng.below(i + 1);
            known[j..=i].rotate_right(1);
        }
    }
    known.reverse();
    hidden.reverse();
    for i in lo..hi {
        let h = if rng.below(known.len() + hidden.len()) < known.len() { known.pop() } else { hidden.pop() }
            .ok_or_else(|| EngineError::Internal("Missing public hand position".into()))?;
        p.hand.insert(i, h);
    }
    Ok(())
}

/// A private choice reveals no hand position. Sample a position from
/// unassigned slots, keeping entity IDs attached to their original slots.
pub(super) fn place_anonymous_transform(hand: &mut [HandCard], rng: &mut Rng) {
    let Some(i) = hand.iter().position(|c| !c.public_known && c.copy_source.as_ref().is_some_and(|s| s.anonymous_slot))
    else {
        return;
    };
    let width = hand[i].copy_source.as_ref().and_then(|s| s.anonymous_width).unwrap_or(hand.len());
    let available: Vec<_> = hand
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.public_known)
        .take(width)
        .filter(|(j, c)| {
            *j == i
                || c.copy_source.is_none()
                    && c.public_cost_modifiers().next().is_none()
                    && c.public_runtime.as_deref().and_then(|r| r.deck_step).is_none()
        })
        .map(|(j, _)| j)
        .collect();
    if available.is_empty() {
        return;
    }
    let j = available[rng.below(available.len())];
    let (a, b) = (hand[i].entity_id, hand[j].entity_id);
    hand.swap(i, j);
    hand[i].entity_id = a;
    hand[j].entity_id = b;
}

/// A sampled card must not carry the actual outcome's token marker or
/// the identity of a concealed card that was transformed.
fn sampled_origin(origin: CardOrigin, def: Card) -> CardOrigin {
    match origin {
        CardOrigin::Transformed | CardOrigin::PrivateTransform => CardOrigin::Transformed,
        _ => origin_for_added_card(def),
    }
}

/// Copies only the modifiers whose recipient was publicly implied by
/// the effect, even when some later choice modified the same card.
fn public_runtime(hc: &HandCard, fresh: &mut HandCard) {
    let Some(r) = &hc.public_runtime else { return };
    fresh.public_runtime = Some(r.clone());
    fresh.cost_modifiers = hc.public_cost_modifiers().cloned().collect();
    if fresh.definition.is_follower {
        fresh.stat_modifiers = hc.public_stat_modifiers().cloned().collect();
    }
    fresh.spellboost_count = r.spellboost;
    fresh.evolutions_while_in_hand = r.evolutions;
    fresh.union_burst_gauge_bonus = r.union_bonus;
}

/// Apply only the public evidence. A one-of grant uses the search seed,
/// independently of the original outcome and the engine's future draws.
pub(in crate::search) fn apply_known_grants(hc: &mut HandCard, rng: &mut Rng) {
    let Some(r) = &hc.public_runtime else { return };
    let a = r.abilities;
    hc.permanent_keywords |= a.added;
    hc.last_words_removed |= a.last_words_removed;
    if a.one_of != 0 {
        let mut mask = a.one_of;
        for _ in 0..rng.below(mask.count_ones() as usize) {
            mask &= mask - 1;
        }
        hc.permanent_keywords |= 1 << mask.trailing_zeros();
    }
}

pub(super) fn redraw_known(hc: &mut HandCard, rng: &mut Rng) {
    let origin = hc.public_origin();
    let mut fresh =
        crate::engine::Engine::make_hand_card(hc.definition, hc.entity_id, origin, None, &hc.fused_material_ids);
    fresh.public_known = true;
    fresh.fusion_used_turn = hc.fusion_used_turn;
    public_runtime(hc, &mut fresh);
    apply_known_grants(&mut fresh, rng);
    *hc = fresh;
}

/// Rebuilds a private copy/transform as `def`, keeping only what the viewer saw.
/// Never inherit buffs, costs or keywords from the true source. Candidate
/// definitions can respond to the known opportunities after the copy.
fn redraw_private_copy(hc: &mut HandCard, def: Card, base: Option<CopyRuntime>) {
    let replacement = base.as_ref().and_then(|r| r.replacement);
    let def = replacement.unwrap_or(def);
    let origin = if replacement.is_some() {
        CardOrigin::Transformed
    } else if hc.copy_source.as_ref().is_some_and(|s| s.exact_enemy_copy) {
        origin_for_added_card(def)
    } else {
        sampled_origin(hc.origin, def)
    };
    let mut fresh = crate::engine::Engine::make_hand_card(def, hc.entity_id, origin, Some(CardOrigin::Unknown), &[]);
    let Some(mut src) = hc.copy_source.clone() else {
        *hc = fresh;
        return;
    };
    public_runtime(hc, &mut fresh);
    fresh.spellboost_count = if def.has_ability(crate::kw::AbilityKeyword::Spellboost) { src.public_boosts } else { 0 };
    fresh.evolutions_while_in_hand = (hc.evolutions_while_in_hand - src.evolutions_base).max(0);
    fresh.public_known = false;
    // Another sample of this world must not subtract the old base twice.
    if src.evolutions_base != 0 {
        Arc::make_mut(&mut src).evolutions_base = 0;
    }
    fresh.copy_source = Some(src);
    if let Some(r) = base {
        r.apply_to(&mut fresh);
    }
    *hc = fresh;
}

/// Apply only unconditional stat bonuses for the sampled card's own boosts.
/// This is a consequence of the sampled identity, not a public stat modifier.
/// A new sample drops the bonus before computing it for its own definition.
fn restore_boost_stats(env: &mut Env, owner: i64, slot: usize, count: i64) {
    let card = env.core.p(owner).hand[slot].definition;
    for mut m in CopyRuntime::boost_stats(card, count) {
        m.modifier_id = env.core.allocate_modifier_id();
        env.core.pm(owner).hand[slot].add_stat_modifier(m);
    }
}

/// A search can switch perspective to evaluate the opponent's next turn.
/// Redact private ancestry there as well as in the current player's view.
pub(super) fn public_provenance(w: &mut Env, opp: i64) {
    // A viewer may know the copy it obtained, but cannot carry the source
    // player's private candidate list into a subsequent perspective switch.
    // Keep the copy tag and its public changes, so the later sample falls
    // back to the source class without consuming a normal draw.
    let viewer = w.core.pm(1 - opp);
    for s in viewer.hand.iter_mut().filter_map(|h| h.copy_source.as_mut()) {
        if s.candidate_owner == Some(opp) && !s.candidates.is_empty() {
            let source = Arc::make_mut(s);
            source.candidates.clear();
            source.candidate_runtime.clear();
            source.candidate_exits.clear();
        }
    }
    if viewer
        .fusion_materials
        .iter()
        .any(|m| m.copy_source.as_ref().is_some_and(|s| s.candidate_owner == Some(opp) && !s.candidates.is_empty()))
    {
        for s in hist_mut(&mut viewer.fusion_materials).iter_mut().filter_map(|m| m.copy_source.as_mut()) {
            if s.candidate_owner == Some(opp) && !s.candidates.is_empty() {
                let source = Arc::make_mut(s);
                source.candidates.clear();
                source.candidate_runtime.clear();
                source.candidate_exits.clear();
            }
        }
    }
    fn source(def: Card, origin: &mut CardOrigin, parent: &mut Option<CardOrigin>) {
        *origin = origin.for_viewer(def, *parent, false);
        *parent = None;
    }
    for b in &mut w.core.pm(opp).board {
        match b {
            BoardCard::Unit(u) => source(u.definition, &mut u.origin, &mut u.source_origin),
            BoardCard::Amulet(a) => source(a.definition, &mut a.origin, &mut a.source_origin),
        };
    }
    // Keep unchanged histories shared across worlds.
    macro_rules! redact {
        ($records:expr) => {{
            let records = &mut $records;
            if records.iter().any(|r| {
                r.owner == opp
                    && (r.source_origin.is_some()
                        || r.origin != r.origin.for_viewer(r.definition, None, false)
                        || (!r.derived && r.definition.is_token()))
            }) {
                for r in hist_mut(records).iter_mut().filter(|r| r.owner == opp) {
                    r.derived = r.origin.derived_for(r.definition, r.source_origin, r.derived, false);
                    source(r.definition, &mut r.origin, &mut r.source_origin);
                    r.token = r.definition.is_token();
                }
            }
        }};
    }
    redact!(w.core.pm(opp).graveyard);
    redact!(w.core.state.destroyed_followers);
    redact!(w.core.state.destroyed_amulets);
}
pub(super) fn install(
    w: &mut Env,
    slots: Slots,
    draws: &mut sample::Draws,
    copies: copies::Copies,
    belief: &PublicBelief<'_>,
    rng: &mut Rng,
) {
    let Slots {
        opp,
        class_id,
        hidden,
        linked_slots,
        private_copies,
        private_mats,
        hidden_mats,
        burns,
        generated_burns,
        mut banished,
        deck_at,
        materials_at,
        burns_at,
        banished_at,
        ..
    } = slots;
    let sample::Draws { pool, mods } = draws;
    banished.extend_from_slice(&pool[banished_at..]);
    let p = w.core.pm(opp);
    p.banished = banished.into();
    for (k, &i) in hidden.iter().enumerate() {
        redraw_unseen(&mut p.hand[i], pool[k]);
        if let Some(m) = mods.get_mut(k).and_then(Option::take) {
            // The deck changes preceded all known in-hand changes.
            p.hand[i].cost_modifiers.splice(..0, m.cost_modifiers);
            p.hand[i].stat_modifiers.splice(..0, m.stat_modifiers);
        }
    }
    for (i, source) in linked_slots {
        let card = match source {
            LinkedCard::Shown(card) => card,
            LinkedCard::Peer(j) => p.hand[j].definition,
        };
        let h = &mut p.hand[i];
        redraw_unseen(h, card);
        h.origin = origin_for_added_card(card);
        h.source_origin = Some(CardOrigin::Unknown);
    }
    debug_assert_eq!(private_copies.len(), copies.hand.len());
    for (&i, draw) in private_copies.iter().zip(copies.hand) {
        redraw_private_copy(&mut p.hand[i], draw.card, draw.runtime);
        p.hand[i].fused_material_ids = draw.materials;
    }
    debug_assert_eq!(private_mats.len(), copies.materials.len());
    if !private_mats.is_empty() || !hidden_mats.is_empty() {
        let fusion_materials = hist_mut(&mut p.fusion_materials);
        for (i, card) in private_mats.into_iter().zip(copies.materials) {
            let m = &mut fusion_materials[i];
            m.definition = card;
            // The original private generation/transform method is not
            // part of the opponent's material record.
            m.origin = origin_for_added_card(m.definition);
            m.source_origin = Some(CardOrigin::Unknown);
            m.inherited_material_ids.clear();
        }
        for (k, &i) in hidden_mats.iter().enumerate() {
            let m = &mut fusion_materials[i];
            m.definition = pool[materials_at + k];
            m.origin = CardOrigin::Deck;
            m.source_origin = None;
        }
    }
    for (j, d) in p.deck.iter_mut().enumerate() {
        d.card = pool[deck_at + j];
        d.mods = mods.get_mut(deck_at + j).and_then(Option::take);
    }
    for (k, &i) in burns.iter().enumerate() {
        let g = &mut hist_mut(&mut p.graveyard)[i];
        g.definition = pool[burns_at + k];
        g.token = g.definition.is_token();
        g.derived = false;
        g.origin = CardOrigin::Deck;
        g.source_origin = None;
    }
    for i in generated_burns {
        let g = &mut hist_mut(&mut p.graveyard)[i];
        g.definition = copies::sample_private(None, belief, class_id, rng);
        g.token = g.definition.is_token();
        g.derived = true;
        g.origin = origin_for_added_card(g.definition);
        g.source_origin = None;
    }
    for i in private_copies {
        let h = &w.core.p(opp).hand[i];
        let count = h.copy_source.as_ref().map_or(0, |s| s.public_boosts.min(h.spellboost_count));
        restore_boost_stats(w, opp, i, count);
    }
}
