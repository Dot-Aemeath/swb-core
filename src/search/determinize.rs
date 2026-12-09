//! Information-set determinization: redraw everything the viewer cannot see.
//!
//! * the opponent's hand cards that came from their deck unrevealed
//!   (`origin == Deck`, `source_origin == None`) and the opponent's deck are
//!   redrawn from a `Belief`;
//! * the viewer's own deck order is shuffled (unknown to the viewer);
//! * the engine RNG is reseeded.
//!
//! Public cards (tokens, returned, reanimated, transformed cards in hand) keep
//! their identity. A hand card that fused is public (the client names the
//! fusing card); its sacrificed materials are hidden unless they were public
//! themselves, so those are redrawn with the hand and deck. `Belief::Cheat` skips all of this and keeps the true state
//! including the true RNG — the information upper bound.

use std::collections::HashMap;
use std::sync::Arc;

use crate::bundle::Card;
use crate::env::Env;
use crate::state::*;

use super::rng::Rng;

pub const DECK_SIZE: f64 = 40.0;

#[derive(Clone)]
pub struct ArchEntry {
    pub counts: HashMap<i64, u32>,
    pub cards: Vec<(Card, u32)>,
    pub log_prior: f64,
    /// Archetype mean copies, used to top up when the entry runs short.
    pub filler: Vec<(Card, f64)>,
}

#[derive(Clone)]
pub struct ArchPosterior {
    pub entries: Vec<ArchEntry>,
    pub alpha: f64,
    pub vocab: usize,
    pub class_pool: Vec<(Card, f64)>,
}

impl ArchPosterior {
    pub fn new(entries: Vec<ArchEntry>, alpha: f64) -> Self {
        let mut pool: HashMap<i64, (Card, f64)> = HashMap::new();
        for e in &entries {
            for (c, n) in &e.cards {
                pool.entry(c.card_id).or_insert((*c, 0.0)).1 += *n as f64;
            }
        }
        let mut class_pool: Vec<(Card, f64)> = pool.into_values().collect();
        class_pool.sort_by_key(|(c, _)| c.card_id);
        ArchPosterior { vocab: class_pool.len(), entries, alpha, class_pool }
    }

    pub fn posterior(&self, revealed: &HashMap<i64, u32>) -> Vec<f64> {
        let denom = (DECK_SIZE + self.alpha * self.vocab as f64).ln();
        let logs: Vec<f64> = self
            .entries
            .iter()
            .map(|e| {
                let mut ll = e.log_prior;
                for (card, k) in revealed {
                    let n = *e.counts.get(card).unwrap_or(&0) as f64;
                    ll += *k as f64 * ((n + self.alpha).ln() - denom);
                }
                ll
            })
            .collect();
        let m = logs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let w: Vec<f64> = logs.iter().map(|x| (x - m).exp()).collect();
        let z: f64 = w.iter().sum();
        w.into_iter().map(|x| x / z).collect()
    }

    pub fn sample_remaining(&self, revealed: &HashMap<i64, u32>, count: usize, rng: &mut Rng) -> Vec<Card> {
        let w = self.posterior(revealed);
        let e = &self.entries[rng.weighted(&w)];
        let mut out = Vec::with_capacity(count + 8);
        for (c, n) in &e.cards {
            let k = n.saturating_sub(*revealed.get(&c.card_id).unwrap_or(&0));
            for _ in 0..k {
                out.push(*c);
            }
        }
        rng.shuffle(&mut out);
        out.truncate(count);
        let filler: &Vec<(Card, f64)> = if e.filler.is_empty() { &self.class_pool } else { &e.filler };
        let fw: Vec<f64> = filler.iter().map(|(_, x)| *x).collect();
        while out.len() < count && !filler.is_empty() {
            out.push(filler[rng.weighted(&fw)].0);
        }
        out
    }
}

pub enum Belief {
    /// True hidden state, true RNG (information upper bound).
    Cheat,
    /// True remaining multiset of the opponent, order and hand split resampled.
    Oracle,
    /// Class-only: uniform over the class + neutral pool (3 copies each).
    Pool(HashMap<i64, Vec<Card>>),
    /// Library posterior given the opponent's revealed cards.
    Arch(HashMap<i64, ArchPosterior>),
}

pub type SharedBelief = Arc<Belief>;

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

/// Identity of a private non-deck card in a determinized world: uniformly one of
/// the candidates the viewer knows; otherwise the class pool of `belief`.
/// `Oracle` keeps the true card (it knows true identities, only not the order).
fn sample_private(
    source: Option<&Arc<CopySource>>,
    truth: Card,
    belief: &Belief,
    class_id: i64,
    deck_list: &[Card],
    rng: &mut Rng,
) -> Card {
    if matches!(belief, Belief::Oracle | Belief::Cheat) {
        return truth;
    }
    if let Some(c) = source.map(|s| &s.candidates).filter(|c| !c.is_empty()) {
        return c[rng.below(c.len())];
    }
    let pooled = match belief {
        Belief::Pool(by_class) => by_class.get(&class_id).filter(|c| !c.is_empty()).map(|c| c[rng.below(c.len())]),
        Belief::Arch(by_class) => by_class.get(&class_id).filter(|p| !p.class_pool.is_empty()).map(|p| {
            let fw: Vec<f64> = p.class_pool.iter().map(|(_, x)| *x).collect();
            p.class_pool[rng.weighted(&fw)].0
        }),
        Belief::Oracle | Belief::Cheat => None,
    };
    pooled.unwrap_or_else(|| if deck_list.is_empty() { truth } else { deck_list[rng.below(deck_list.len())] })
}

/// Swaps the identity of an unseen hand card in place. Identity-derived fields
/// follow the new card; modifiers from public effects (cost changes, spellboost
/// count, hand-wide buffs) stay on the slot; follower-only runtime is dropped
/// when the new card is not a follower.
fn redraw_hand_card(hc: &mut HandCard, def: Card) {
    let fresh = crate::engine::Engine::make_hand_card(def, hc.entity_id, hc.origin, hc.source_origin, &[]);
    hc.definition = def;
    hc.spellboost_cost_reduction = fresh.spellboost_cost_reduction;
    hc.cannot_be_played = fresh.cannot_be_played;
    hc.printed_keyword_overrides = fresh.printed_keyword_overrides;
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

/// Rebuilds a private copy/transform as `def`, keeping only what the viewer saw
/// happen to the slot after it was created: modifiers allocated at or after
/// `CopySource::modifier_floor` and counter increments past the recorded bases.
/// Runtime inherited from the true source (its buffs, cost changes, keywords)
/// would reveal which candidate was copied, so it is dropped. Known loss:
/// keyword grants made after the copy carry no modifier id and are dropped too,
/// and a candidate's own runtime is not re-applied (candidates are definitions).
fn redraw_private_copy(hc: &mut HandCard, def: Card) {
    let Some(src) = hc.copy_source.clone() else {
        return redraw_hand_card(hc, def);
    };
    let mut fresh = crate::engine::Engine::make_hand_card(def, hc.entity_id, hc.origin, hc.source_origin, &[]);
    fresh.cost_modifiers = hc.cost_modifiers.iter().filter(|m| m.modifier_id >= src.modifier_floor).cloned().collect();
    if def.is_follower {
        fresh.stat_modifiers = hc.stat_modifiers.iter().filter(|m| m.modifier_id >= src.modifier_floor).cloned().collect();
    }
    fresh.spellboost_count = (hc.spellboost_count - src.spellboost_base).max(0);
    fresh.evolutions_while_in_hand = (hc.evolutions_while_in_hand - src.evolutions_base).max(0);
    fresh.public_known = false;
    fresh.copy_source = Some(src);
    *hc = fresh;
}

fn hidden_multiset(env: &Env, owner: i64) -> HashMap<i64, u32> {
    let mut m: HashMap<i64, u32> = HashMap::new();
    let p = env.core.p(owner);
    for d in &p.deck {
        *m.entry(d.card.card_id).or_default() += 1;
    }
    for i in hidden_hand_indices(env, owner) {
        *m.entry(p.hand[i].definition.card_id).or_default() += 1;
    }
    for i in hidden_material_indices(env, owner) {
        *m.entry(p.fusion_materials[i].definition.card_id).or_default() += 1;
    }
    m
}

/// Cards that left `owner`'s hidden zone: initial list minus hidden now.
pub fn revealed(env: &Env, owner: i64) -> HashMap<i64, u32> {
    let mut init: HashMap<i64, u32> = HashMap::new();
    for c in env.core.deck_lists[owner as usize].iter() {
        *init.entry(c.card_id).or_default() += 1;
    }
    let hidden = hidden_multiset(env, owner);
    init.into_iter()
        .filter_map(|(c, n)| {
            let k = n.saturating_sub(*hidden.get(&c).unwrap_or(&0));
            (k > 0).then_some((c, k))
        })
        .collect()
}

pub fn determinize(env: &Env, viewer: i64, belief: &Belief, rng: &mut Rng) -> Env {
    let mut w = env.clone();
    if matches!(belief, Belief::Cheat) {
        return w;
    }
    let opp = 1 - viewer;
    let hidden = hidden_hand_indices(&w, opp);
    let private_copies = private_non_deck_hand_indices(&w, opp);
    let hidden_mats = hidden_material_indices(&w, opp);
    let n_hand = hidden.len();
    let n_deck = w.core.p(opp).deck.len();
    let count = n_hand + n_deck + hidden_mats.len();
    let class_id = w.core.player_classes[opp as usize];
    let pool: Vec<Card> = match belief {
        Belief::Cheat => unreachable!(),
        Belief::Oracle => {
            let p = w.core.p(opp);
            let mut v: Vec<Card> = hidden.iter().map(|&i| p.hand[i].definition).collect();
            v.extend(p.deck.iter().map(|d| d.card));
            v.extend(hidden_mats.iter().map(|&i| p.fusion_materials[i].definition));
            rng.shuffle(&mut v);
            v
        }
        Belief::Pool(by_class) => match by_class.get(&class_id) {
            Some(cards) if !cards.is_empty() => {
                let mut v = cards.clone();
                rng.shuffle(&mut v);
                while v.len() < count {
                    v.push(cards[rng.below(cards.len())]);
                }
                v.truncate(count);
                v
            }
            _ => return oracle_fallback(env, viewer, rng),
        },
        Belief::Arch(by_class) => match by_class.get(&class_id) {
            Some(post) if !post.entries.is_empty() => post.sample_remaining(&revealed(&w, opp), count, rng),
            _ => return oracle_fallback(env, viewer, rng),
        },
    };
    if pool.len() < count {
        return oracle_fallback(env, viewer, rng);
    }
    let private_mats = private_non_deck_material_indices(&w, opp);
    let mut copy_samples: Vec<Card> = Vec::with_capacity(private_copies.len());
    let mut mat_samples: Vec<Card> = Vec::with_capacity(private_mats.len());
    {
        let p = w.core.p(opp);
        let dl = &w.core.deck_lists[opp as usize];
        for &i in &private_copies {
            let c = &p.hand[i];
            copy_samples.push(sample_private(c.copy_source.as_ref(), c.definition, belief, class_id, dl, rng));
        }
        for &i in &private_mats {
            let m = &p.fusion_materials[i];
            mat_samples.push(sample_private(m.copy_source.as_ref(), m.definition, belief, class_id, dl, rng));
        }
    }
    {
        let p = w.core.pm(opp);
        for (k, &i) in hidden.iter().enumerate() {
            redraw_hand_card(&mut p.hand[i], pool[k]);
        }
        let keep_truth = matches!(belief, Belief::Oracle);
        for (k, &i) in private_copies.iter().enumerate() {
            if keep_truth {
                continue;
            }
            redraw_private_copy(&mut p.hand[i], copy_samples[k]);
        }
        for (k, &i) in private_mats.iter().enumerate() {
            if keep_truth {
                continue;
            }
            let m = &mut p.fusion_materials[i];
            m.definition = mat_samples[k];
            m.inherited_material_ids.clear();
        }
        for (j, d) in p.deck.iter_mut().enumerate() {
            d.card = pool[n_hand + j];
        }
        for (k, &i) in hidden_mats.iter().enumerate() {
            p.fusion_materials[i].definition = pool[n_hand + n_deck + k];
        }
    }
    rng.shuffle(&mut w.core.pm(viewer).deck);
    w.core.rng.seed(rng.next_u64());
    // Hidden definitions were replaced without an engine command; force the
    // next entity pass to refresh rulebook-derived hand fields.
    w.core.entity_check_version = -1;
    w
}

fn oracle_fallback(env: &Env, viewer: i64, rng: &mut Rng) -> Env {
    determinize(env, viewer, &Belief::Oracle, rng)
}
