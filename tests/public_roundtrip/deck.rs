//! Check support, not just round trips: two draws can be identical and
//! still both contradict a publicly known rule.
use super::*;
use std::collections::HashMap;
use std::sync::OnceLock;
use swb_core::eval::{deck_filter_matches, deck_filter_matches_entry};
use swb_core::search::determinize::{ArchEntry, ArchPosterior};
use swb_core::state::{DeckChange, HandLink};

pub(super) fn prior() -> &'static Belief {
    static PRIOR: OnceLock<Belief> = OnceLock::new();
    PRIOR.get_or_init(|| {
        if !rotation_only() && std::env::var_os("SWB_AUDIT_LIBRARY").is_none() {
            return Belief::Pool(HashMap::new());
        }
        // This library is constructed independently of every tested game.
        let mut rng = Rng::new(21700201);
        Belief::Arch(
            (1..=7)
                .map(|cls| {
                    let entries = (0..3)
                        .map(|_| {
                            let mut counts = HashMap::new();
                            for c in constructed(cls, &mut rng) {
                                *counts.entry(c.card_id).or_default() += 1;
                            }
                            let mut cards: Vec<_> =
                                counts.iter().map(|(&id, &n)| (bundle().card(id).unwrap(), n)).collect();
                            cards.sort_by_key(|(c, _)| c.card_id);
                            ArchEntry { counts, cards, log_prior: 0., filler: vec![] }
                        })
                        .collect();
                    let mut post = ArchPosterior::new(entries, 0.05);
                    if rotation_only() {
                        let allowed = bundle()
                            .cards
                            .iter()
                            .filter(|&c| c.is_collectible && legal_set(c) && (c.class_id == 0 || c.class_id == cls))
                            .collect();
                        post = post.with_allowed_cards(cls, allowed).unwrap();
                    }
                    (cls, post)
                })
                .collect(),
        )
    })
}

pub(super) fn check(w: &Env, seat: i64, at: &str) {
    let p = w.core.p(seat);
    let last = p.deck_changes.iter().rev().find(|op| !matches!(op, DeckChange::Shown { .. }));
    match last {
        None => {
            let list = &w.core.deck_lists[seat as usize];
            if list.len() == 40 && p.revealed_cards.len() <= 40 {
                let mut seen = HashMap::new();
                for c in p.revealed_cards.iter() {
                    *seen.entry(c.name.as_str()).or_insert(0) += 1;
                }
                if seen.values().all(|&n| n <= 3) {
                    seen.clear();
                    for c in list.iter() {
                        let s = seen.entry(c.name.as_str()).or_insert(0);
                        *s += 1;
                        assert!(*s <= 3, "{at}: more than three copies of {}", c.name.as_str());
                    }
                }
            }
        }
        Some(DeckChange::Unique { .. }) => {
            let names: HashSet<_> = p.deck.iter().map(|d| d.card.name.as_str()).collect();
            assert_eq!(p.deck.len(), names.len(), "{at}: duplicate after Tablet");
        }
        Some(DeckChange::Exhausted { filter, except_names }) => {
            for d in &p.deck {
                assert!(
                    !deck_filter_matches_entry(filter, d)
                        || except_names.iter().any(|&id| bundle().card(id).unwrap().name == d.card.name),
                    "{at}: unexpected {} after a short search {filter:?}, except {except_names:?}",
                    d.card.card_id
                );
            }
        }
        Some(DeckChange::Banish { filter, .. }) => {
            for d in &p.deck {
                assert!(!deck_filter_matches_entry(filter, d), "{at}: {} survived {filter:?}", d.card.card_id);
            }
        }
        Some(DeckChange::Replace(ids)) => {
            let mut viable = ids.clone();
            for d in &p.deck {
                let i = viable
                    .iter()
                    .position(|&cid| cid == d.card.card_id)
                    .unwrap_or_else(|| panic!("{at}: extra {} in replacement deck", d.card.card_id));
                viable.swap_remove(i);
            }
        }
        Some(DeckChange::Transform { filter, card_id }) => {
            assert!(
                p.deck.iter().all(|d| d.card.card_id == *card_id || !deck_filter_matches_entry(filter, d)),
                "{at}: untransformed card"
            );
        }
        Some(DeckChange::Insert { before, candidates }) => {
            if !candidates.is_empty() && p.deck.len() == before + 1 {
                // A private return can also have consumed a face-down
                // draw. Check the whole hypothesis, including the
                // surviving known cards, rather than assuming that
                // a listed token must have been selected.
                let step = p.deck_changes.iter().rposition(|c| matches!(c, DeckChange::Insert { .. })).unwrap();
                let hidden: Vec<_> = p.hand.iter().filter(|h| !h.public_known).map(|h| h.card_id()).collect();
                let mut linked = false;
                let possible = p.hand_links.iter().any(|row| {
                    let Some(link) = row.iter().find_map(|entry| match entry {
                        HandLink::Returned(s, id) if *s == step => Some(*id),
                        _ => None,
                    }) else {
                        return false;
                    };
                    linked = true;
                    link.is_none_or(|id| p.deck.iter().any(|d| d.card.card_id == id))
                        && row.iter().enumerate().all(|(i, cell)| match cell {
                            HandLink::Shown(id) => hidden.get(i) == Some(id),
                            HandLink::Pair(_) => {
                                row[..i].iter().position(|x| x == cell).is_none_or(|j| hidden.get(i) == hidden.get(j))
                            }
                            _ => true,
                        })
                });
                assert!(
                    if linked { possible } else { p.deck.iter().any(|d| candidates.contains(&d.card.card_id)) },
                    "{at}: missing insertion from {candidates:?} (step {step}), hidden {hidden:?}, links {:?}",
                    p.hand_links
                );
            }
        }
        Some(DeckChange::Cost { filter, mode, amount }) => {
            for d in p.deck.iter().filter(|d| deck_filter_matches(filter, d.card)) {
                assert_eq!(
                    d.mods.as_ref().and_then(|m| m.cost_modifiers.last()).map(|m| (m.mode.as_str(), m.amount)),
                    Some((mode.as_str(), *amount)),
                    "{at}: cost"
                );
            }
        }
        Some(DeckChange::Buff { filter, attack, health }) => {
            for d in p.deck.iter().filter(|d| deck_filter_matches(filter, d.card)) {
                assert_eq!(
                    d.mods.as_ref().and_then(|m| m.stat_modifiers.last()).map(|m| (m.attack_delta, m.health_delta)),
                    Some((*attack, *health)),
                    "{at}: buff"
                );
            }
        }
        Some(DeckChange::Shown { .. }) => unreachable!(),
    }
}
