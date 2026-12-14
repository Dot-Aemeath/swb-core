//! Diagnostic upper bound. Only this sampler can consult true origins
//! and identities while redistributing the remaining physical cards.
use super::*;

/// Opponent deck-origin hand cards the viewer has not seen (belongs to the
/// opponent's hidden deck+hand multiset). Public cards (bounced, fused,
/// public tokens) and private non-deck copies are excluded so `revealed()` and
/// opponent deck counts stay accurate.
pub fn hidden_hand_indices(env: &Env, owner: i64) -> Vec<usize> {
    env.core
        .p(owner)
        .hand
        .iter()
        .enumerate()
        .filter(|(_, c)| c.origin == CardOrigin::Deck && c.source_origin.is_none() && !c.public_known)
        .map(|(i, _)| i)
        .collect()
}

/// Private hand cards NOT originating directly from `owner`'s deck (copies and
/// transforms: 救世的英姿, 罗弗拉德, 星辉女神, 被侵略的世界, ...). Hidden from
/// `public_key` and redrawn from what the viewer knows about them
/// (`HandCard::copy_source`), never from `owner`'s deck multiset or `revealed()`.
pub fn private_non_deck_hand_indices(env: &Env, owner: i64) -> Vec<usize> {
    env.core
        .p(owner)
        .hand
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.public_known && !(c.origin == CardOrigin::Deck && c.source_origin.is_none()))
        .map(|(i, _)| i)
        .collect()
}

/// Fusion materials the opponent never saw: drawn from the deck unrevealed and
/// sacrificed. Artifact fusion materials are tokens and stay public.
pub fn hidden_material_indices(env: &Env, owner: i64) -> Vec<usize> {
    env.core
        .p(owner)
        .fusion_materials
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            m.origin == CardOrigin::Deck
                && m.source_origin.is_none()
                && !m.public_known
                && m.inherited_material_ids.is_empty()
        })
        .map(|(i, _)| i)
        .collect()
}

/// Sacrificed fusion materials that were private non-deck cards (see
/// `private_non_deck_hand_indices`).
pub fn private_non_deck_material_indices(env: &Env, owner: i64) -> Vec<usize> {
    env.core
        .p(owner)
        .fusion_materials
        .iter()
        .enumerate()
        .filter(|(_, m)| !m.public_known && !(m.origin == CardOrigin::Deck && m.source_origin.is_none()))
        .map(|(i, _)| i)
        .collect()
}
/// Oracle retains the true slot modifiers and swaps just the definition.
fn redraw_oracle_slot(hc: &mut HandCard, def: Card) {
    hc.definition = def;
    if !def.is_follower {
        hc.stat_modifiers.clear();
        hc.permanent_keywords = 0;
        hc.temporary_keywords.clear();
        hc.removed_keywords = 0;
        hc.restore_removed_keywords = 0;
        hc.temporary_keyword_removals.clear();
        hc.granted_last_words.clear();
        hc.last_words_removed = false;
        hc.effect_destroy_immunity = false;
    }
}
pub(super) fn resample(world: &mut Env, opp: i64, rng: &mut Rng) {
    let hidden = hidden_hand_indices(world, opp);
    let materials = hidden_material_indices(world, opp);
    let class_id = world.core.player_classes[opp as usize];
    let p = world.core.pm(opp);
    let mut pool: Vec<_> = hidden.iter().map(|&i| p.hand[i].definition).collect();
    pool.extend(p.deck.iter().map(|d| d.card));
    let offset = pool.len();
    pool.extend(materials.iter().map(|&i| p.fusion_materials[i].definition));
    rng.shuffle(&mut pool);
    if !materials.is_empty() {
        let needs = evidence::material_needs(p, &materials, offset);
        fit_evidence(&mut pool, &needs, class_id, None, None, rng);
    }
    for (&i, &card) in hidden.iter().zip(&pool) {
        redraw_oracle_slot(&mut p.hand[i], card);
    }
    for (entry, &card) in p.deck.iter_mut().zip(&pool[hidden.len()..]) {
        entry.card = card;
    }
    if !materials.is_empty() {
        let fusion_materials = hist_mut(&mut p.fusion_materials);
        for (&i, &card) in materials.iter().zip(&pool[offset..]) {
            fusion_materials[i].definition = card;
        }
    }
}
