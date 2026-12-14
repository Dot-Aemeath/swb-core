//! Reproducible class-matched synthetic decks for core diagnostics.
use std::collections::HashSet;
use swb_core::bundle::{bundle, Card};
use swb_core::env::validate_constructed_deck;
use swb_core::search::rng::Rng;

pub fn deck(class: i64, rotation: bool, copies: usize, gen: &mut Rng) -> Vec<Card> {
    let mut ids = vec![];
    for (cls, n) in [(class, 34), (0, 6)] {
        let mut candidates: Vec<_> = bundle()
            .cards
            .iter()
            .filter(|c| {
                c.is_collectible && c.class_id == cls && (!rotation || matches!(c.card_set_id, 10000 | 10005..=10010))
            })
            .map(|c| c.card_id)
            .collect();
        gen.shuffle(&mut candidates);
        let mut names = HashSet::new();
        candidates.retain(|&id| names.insert(&*bundle().card(id).unwrap().name));
        ids.extend(candidates.into_iter().flat_map(|id| std::iter::repeat_n(id, copies)).take(n));
    }
    validate_constructed_deck(&ids, class).unwrap()
}
