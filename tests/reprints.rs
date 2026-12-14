#![cfg(feature = "search")]

//! A reprint has its own presentation ID, but shares a name and the
//! card master base ID with the original. Both forms remain collectible.
use std::collections::HashMap;
use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::env::{validate_constructed_deck, Env, PLAY_OFFSET};
use swb_core::search::determinize::{determinize, ArchEntry, ArchPosterior, Belief};
use swb_core::search::hash::public_key;
use swb_core::search::rng::Rng;
use swb_core::state::{hist_mut, CardOrigin, DeckEntry};

const ORIGINAL: i64 = 10131320;
const REPRINT: i64 = 10831310;
const OTHER: i64 = 10031310;

fn card(id: i64) -> Card {
    bundle().card(id).unwrap()
}

fn setup(pi: i64, spell: i64, rest: &[i64]) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    assert_eq!(card(ORIGINAL).name, card(REPRINT).name);
    let deck = vec![card(10001110); 40];
    let mut e = Env::new(deck.clone(), 3, deck, 3, 18);
    e.core.cfg.enable_mulligan = false;
    e.core.cfg.starting_player = Some(pi);
    e.reset(18).unwrap();
    let p = e.core.pm(pi);
    p.hand.clear();
    p.max_mana = 7;
    p.mana = 7;
    p.deck = rest.iter().map(|&id| DeckEntry::plain(card(id))).collect();
    e.core.append_hand_card(pi, DeckEntry::plain(card(spell)), CardOrigin::Deck, None);
    e
}

#[test]
fn the_refund_looks_at_duplicate_names_only_after_drawing_three() {
    for me in [0, 1] {
        for (second, expected_pp) in [(ORIGINAL, 3), (REPRINT, 3), (OTHER, 6)] {
            let mut e = setup(me, 10301310, &[ORIGINAL, second, 10001110, 10001110, 10001110]);
            e.step(PLAY_OFFSET).unwrap();
            assert_eq!(e.core.p(me).hand.len(), 3);
            assert_eq!(e.core.p(me).deck.len(), 2);
            assert_eq!(e.core.p(me).mana, expected_pp, "second card {second}, seat {me}");
        }
    }
}

#[test]
fn tablet_banishes_extra_prints_and_keeps_the_survivors_actual_id() {
    for me in [0, 1] {
        for (first, second) in [(ORIGINAL, REPRINT), (REPRINT, ORIGINAL)] {
            let mut e = setup(me, 10303210, &[first, OTHER, second, second]);
            e.step(PLAY_OFFSET).unwrap();
            let p = e.core.p(me);
            assert_eq!(p.deck.iter().map(|d| d.card.card_id).collect::<Vec<_>>(), [first, OTHER]);
            assert_eq!(p.banished.iter().map(|c| c.card_id).collect::<Vec<_>>(), [second, second]);
        }
    }
}

fn public_three(pi: i64, seen: [i64; 3]) -> Env {
    let mut e = setup(pi, 10001110, &[]);
    let rest: Vec<_> = bundle()
        .cards
        .iter()
        .filter(|c| c.is_collectible && c.class_id == 3 && c.name != card(ORIGINAL).name && c.card_id != OTHER)
        .take(36)
        .collect();
    e.core.pm(pi).deck = rest.iter().map(|c| DeckEntry::plain(c)).collect();
    hist_mut(&mut e.core.pm(pi).revealed_cards).extend(seen.map(card));
    let mut ids = rest.iter().map(|c| c.card_id).chain(seen).chain([10001110]).collect::<Vec<_>>();
    ids.sort_unstable();
    e.core.deck_lists[pi as usize] = validate_constructed_deck(&ids, 3).unwrap().into();
    e
}

fn library() -> ArchPosterior {
    let mut cards: Vec<_> = bundle()
        .cards
        .iter()
        .filter(|c| c.is_collectible && c.class_id == 3 && c.name != card(ORIGINAL).name)
        .take(37)
        .map(|c| (c, 1))
        .collect();
    cards.push((card(ORIGINAL), 3));
    let counts = cards.iter().map(|(c, n)| (c.card_id, *n)).collect();
    let ids = cards.iter().flat_map(|(c, n)| vec![c.card_id; *n as usize]).collect::<Vec<_>>();
    validate_constructed_deck(&ids, 3).unwrap();
    ArchPosterior::new(vec![ArchEntry { counts, cards, log_prior: 0., filler: vec![] }], 0.05)
}

fn check_decks(e: &Env, pi: i64, prior: &Belief) {
    let mut bad = 0;
    for seed in 0..128 {
        let sampled = determinize(e, 1 - pi, prior, &mut Rng::new(seed)).unwrap();
        assert_eq!(public_key(e, 1 - pi), public_key(&sampled, 1 - pi));
        let ids = sampled.core.deck_lists[pi as usize].iter().map(|c| c.card_id).collect::<Vec<_>>();
        assert_eq!(ids.len(), 40);
        if validate_constructed_deck(&ids, 3).is_err() {
            bad += 1;
        }
    }
    assert_eq!(bad, 0, "{bad} of 128 sampled deck lists have a fourth copy");
}

#[test]
fn public_class_prior_charges_seen_cards_by_name() {
    for pi in [0, 1] {
        let e = public_three(pi, [ORIGINAL, REPRINT, REPRINT]);
        check_decks(&e, pi, &Belief::Pool(HashMap::new()));
        let cards = bundle().cards.iter().filter(|c| c.is_collectible && c.class_id == 3).flat_map(|c| [c; 3]).collect();
        check_decks(&e, pi, &Belief::Pool(HashMap::from([(3, cards)])));
        check_decks(&public_three(pi, [OTHER; 3]), pi, &Belief::Arch(HashMap::new()));
    }
}

#[test]
fn public_library_cannot_reissue_the_three_spent_copies_under_another_id() {
    for pi in [0, 1] {
        let e = public_three(pi, [ORIGINAL, REPRINT, REPRINT]);
        check_decks(&e, pi, &Belief::Arch(HashMap::from([(3, library())])));
    }
}
