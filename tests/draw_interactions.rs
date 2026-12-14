#![cfg(feature = "search")]

//! Deck → hand → board boundaries from the public-response differential.
//! Printed draw filters, on-draw modifiers and hand/board capacity matter at
//! resolution time. No drawn card is pre-attached to the resolving frame.
use serde_json::json;
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, EVOLVE_OFFSET, PLAY_OFFSET, SUPER_EVOLVE_OFFSET};
use swb_core::search::live::build;

const IMARI: i64 = 10574120;
const CHARGE: i64 = 10171320;
const AETHER: i64 = 10264110;
const CUTTHROAT: i64 = 10974110;
const BANE: i64 = 10071130;
const HYPHAE: i64 = 11014120;
const TRAPPER: i64 = 10711120;
const FILL: i64 = 10001110;

fn game(class: i64, hand: &[i64], deck: &[i64], prior: &[i64], mods: bool, seed: u64) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let board = prior.iter().map(|id| json!({"kind":"unit","card":id,"atk":2,"hp":2,"max_hp":2})).collect::<Vec<_>>();
    let info =
        deck.iter()
            .map(|_| {
                if mods {
                    json!({"stat_modifiers":[{"duration":"permanent","value":{"atk":3,"hp":3}}]})
                } else {
                    json!({})
                }
            })
            .collect::<Vec<_>>();
    let s = serde_json::from_value(json!({
        "turn":19,"first":0,"seed":seed,
        "me":{"class_id":class,"turns_started":10,"pp":10,"max_pp":10,"evo":2,"super_evo":2,
              "hand":hand,"board":board,"deck":deck,"deck_info":info},
        "opp":{"class_id":2,"turns_started":9,"deck_count":20}
    }))
    .unwrap();
    build(&s).unwrap()
}

fn hand(e: &Env) -> Vec<i64> {
    e.core.p(0).hand.iter().map(|h| h.card_id()).collect()
}

fn board(e: &Env) -> Vec<(i64, i64, i64)> {
    e.core
        .p(0)
        .board
        .iter()
        .map(|b| {
            let u = b.as_unit().unwrap();
            (u.definition.card_id, u.attack, u.health)
        })
        .collect()
}

#[test]
fn imari_without_a_second_card_can_still_search_for_a_spell() {
    for (deck, want) in [(vec![FILL, CHARGE, FILL], vec![CHARGE]), (vec![FILL], vec![]), (vec![], vec![])] {
        let mut e = game(7, &[IMARI], &deck, &[], false, 1);
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(hand(&e), want);
        assert_eq!(e.core.p(0).deck.len() + want.len(), deck.len());
        assert!(e.core.p(0).graveyard.is_empty());
        assert_eq!(board(&e), [(IMARI, 2, 2)]);
        assert!(e.core.state.winner().is_none());
    }
}

#[test]
fn cutthroat_checks_the_remaining_deck_even_if_no_follower_was_drawn() {
    for (deck, draws, crest) in [
        (vec![BANE, BANE, FILL], 1, true),
        (vec![BANE, FILL, FILL], 1, false),
        (vec![FILL, FILL], 0, false),
        (vec![FILL], 0, true),
        (vec![], 0, true),
        (vec![BANE, BANE, BANE], 1, false),
    ] {
        for initial in [0, 9] {
            let mut e = game(7, &vec![CHARGE; initial], &deck, &[CUTTHROAT], false, 2);
            e.step(EVOLVE_OFFSET).unwrap();
            let p = e.core.p(0);
            assert_eq!(p.deck.len(), deck.len() - draws);
            assert_eq!(p.hand.len(), (initial + draws).min(9));
            assert_eq!(p.graveyard.len(), (initial + draws).saturating_sub(9));
            assert_eq!(
                p.emblems.iter().any(|c| c.emblem_id.as_str() == "cutthroat_fluxblade_convict"),
                crest,
                "deck {deck:?}"
            );
            assert!(e.core.state.winner().is_none());
        }
    }
}

#[test]
fn aether_summons_distinct_names_up_to_the_space_left_after_play() {
    let valid = [10863110, 10962120, 10361120];
    let deck = [10863110, 10863110, 10361120, 10962120, CHARGE, 10871110];
    for filled in 0..=4 {
        for seed in 0..32 {
            let mut e = game(6, &[AETHER], &deck, &vec![FILL; filled], false, seed);
            e.step(PLAY_OFFSET).unwrap();
            let p = e.core.p(0);
            let count = (4 - filled).min(3);
            assert_eq!(p.board.len(), filled + 1 + count);
            assert_eq!(p.deck.len(), deck.len() - count);
            let mut summoned: Vec<_> = p.board[filled + 1..].iter().map(|b| b.definition().card_id).collect();
            assert!(summoned.iter().all(|x| valid.contains(x)));
            summoned.sort_unstable();
            summoned.dedup();
            assert_eq!(summoned.len(), count);
            assert!(p.hand.is_empty());
        }
    }
}

#[test]
fn two_draws_can_summon_two_buffed_followers_without_their_fanfares() {
    let mut e = game(1, &[HYPHAE], &[10911110, 10814110, 10514120, TRAPPER], &[], true, 3);
    e.step(PLAY_OFFSET).unwrap();
    assert_eq!(board(&e), [(HYPHAE, 6, 6), (TRAPPER, 4, 4), (10514120, 5, 5)]);
    assert!(hand(&e).is_empty());
    e.step(SUPER_EVOLVE_OFFSET).unwrap();
    assert_eq!(board(&e), [(HYPHAE, 9, 9), (TRAPPER, 4, 4), (10514120, 5, 5), (10814110, 7, 9), (10911110, 4, 4)]);
    assert!(hand(&e).is_empty());
    assert!(e.core.p(0).deck.is_empty());
    assert!(e.core.p(0).graveyard.is_empty());
}

#[test]
fn each_hyphae_iteration_can_only_summon_the_card_it_drew() {
    // Identical pre-existing followers are never legal substitutes for
    // a miss, a card lost to overdraw or a card stranded by a full board.
    for filled in 0..=4 {
        for first in [FILL, CHARGE, TRAPPER] {
            for second in [FILL, CHARGE, TRAPPER] {
                for held in [0, 8] {
                    let mut opening = vec![HYPHAE];
                    opening.extend(vec![TRAPPER; held]);
                    let mut e = game(1, &opening, &[second, first], &vec![FILL; filled], false, 1);
                    let original: Vec<_> = e.core.p(0).hand.iter().skip(1).map(|c| c.entity_id).collect();
                    e.step(PLAY_OFFSET).unwrap();
                    let mut expected = vec![TRAPPER; held];
                    let mut units = filled + 1;
                    let mut burned = vec![];
                    for cid in [first, second] {
                        if expected.len() == 9 {
                            burned.push(cid);
                        } else if cid == TRAPPER && units < 5 {
                            units += 1;
                        } else {
                            expected.push(cid);
                        }
                    }
                    let p = e.core.p(0);
                    assert_eq!(p.hand.iter().take(held).map(|c| c.entity_id).collect::<Vec<_>>(), original);
                    assert_eq!(hand(&e), expected);
                    assert_eq!(p.board.len(), units);
                    assert_eq!(p.graveyard.iter().map(|c| c.definition.card_id).collect::<Vec<_>>(), burned);
                    assert!(p.deck.is_empty());
                }
            }
        }
    }
}

#[test]
fn an_empty_opposing_hand_does_not_cancel_the_draw() {
    for initial in [0, 8] {
        let mut opening = vec![10802310];
        opening.extend(vec![TRAPPER; initial]);
        let mut e = game(7, &opening, &[FILL, CHARGE], &[], false, 0);
        e.step(PLAY_OFFSET).unwrap();
        let mut expected = vec![TRAPPER; initial];
        expected.push(CHARGE);
        assert_eq!(hand(&e), expected);
        assert_eq!(e.core.p(0).deck.len(), 1);
        assert!(e.core.p(1).hand.is_empty());
    }
}
