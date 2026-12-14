#![cfg(feature = "search")]

//! The discard itself is immediate. Its triggered text waits for the
//! discarding ability, including chosen branches, to finish resolving.
use serde_json::json;
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, CHOICE_OFFSET, PLAY_OFFSET};
use swb_core::search::live::build;

const FLOWER: i64 = 10504110;
const CUTLASS: i64 = 10643310;
const GIFT: i64 = 10641310;
const ABYSS: i64 = 90044330;
const FILLER: i64 = 10001110;

fn game(hand: &[i64], count: usize, hp: i64) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut env = build(
        &serde_json::from_value(json!({
            "seed":313, "turn":16, "first":1,
            "me":{"class_id":4,"max_pp":10,"pp":10,"turns_started":8,"hand":hand,"hp":16,"deck":vec![FILLER;count]},
            "opp":{"class_id":2,"turns_started":8,"deck_count":12,"hp":hp,
                   "board":[{"kind":"unit","card":10002120,"atk":2,"hp":10}]}
        }))
        .unwrap(),
    )
    .unwrap();
    env.core.record_events = true;
    env
}

fn hand(env: &Env) -> Vec<(i64, i64)> {
    env.core.p(0).hand.iter().map(|c| (c.card_id(), c.current_cost())).collect()
}

fn first(env: &Env, kind: &str) -> usize {
    env.core.recorded_events.iter().position(|e| e.kind == kind).unwrap()
}

#[test]
fn mode_draws_and_discounts_before_the_discarded_card_returns() {
    // Recorded 233335 step 52, 104206 step 31 and 224320 step 34.
    for (cid, cost) in [(CUTLASS, 5), (GIFT, 2)] {
        let mut e = game(&[FLOWER, cid], 10, 15);
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.p(0).graveyard[0].entry_cause, "discard");
        assert!(hand(&e).is_empty());
        assert!(e.core.state.pending_choice().is_some());
        let mut other = e.clone();
        e.step(CHOICE_OFFSET + 1).unwrap();
        assert_eq!(hand(&e), [(FILLER, 0), (FILLER, 0), (cid, cost)]);
        assert!(first(&e, "card_discarded") < first(&e, "card_drawn"));
        assert!(first(&e, "card_drawn") < first(&e, "card_added_to_hand"));
        other.step(CHOICE_OFFSET).unwrap();
        assert_eq!(hand(&other)[..8], [(FILLER, 2); 8]);
        assert_eq!(hand(&other)[8], (cid, cost));
    }
}

#[test]
fn overdraw_burns_the_returned_copy_not_the_eighth_draw() {
    let mut e = game(&[FLOWER, CUTLASS, CUTLASS], 10, 15);
    e.step(PLAY_OFFSET).unwrap();
    e.step(CHOICE_OFFSET).unwrap();
    assert_eq!(hand(&e)[..8], [(FILLER, 2); 8]);
    assert_eq!(hand(&e)[8], (CUTLASS, 5));
    assert_eq!(e.core.p(0).deck.len(), 2);
    let events = &e.core.recorded_events;
    assert_eq!(events.iter().filter(|e| e.kind == "card_burned").count(), 1);
    assert_eq!(events[first(&e, "card_burned")].card_id, Some(CUTLASS));
}

#[test]
fn drawing_from_an_empty_deck_precedes_the_discarded_damage_trigger() {
    for count in [0, 1, 2] {
        let mut e = game(&[FLOWER, ABYSS], count, 1);
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.state.winner(), None);
        assert!(e.core.state.pending_choice().is_some());
        e.step(CHOICE_OFFSET + 1).unwrap();
        assert_eq!(e.core.state.winner(), Some(if count < 2 { 1 } else { 0 }));
        assert_eq!(e.core.p(1).health, i64::from(count < 2));
        assert!(e.core.state.pending_choice().is_none());
    }
}

#[test]
fn waiting_for_a_second_target_cannot_heal_the_caster_or_hit_the_opponent() {
    let mut e = game(&[10642310, ABYSS], 12, 8);
    e.step(PLAY_OFFSET).unwrap();
    e.step(CHOICE_OFFSET).unwrap();
    assert!(e.core.state.pending_choice().is_some());
    assert_eq!((e.core.p(0).health, e.core.p(1).health), (16, 8));
    e.step(CHOICE_OFFSET).unwrap();
    assert!(e.core.p(1).board.is_empty());
    assert_eq!((e.core.p(0).health, e.core.p(1).health), (17, 7));
    assert!(first(&e, "follower_destroyed") < first(&e, "leader_healed"));
}

#[test]
fn fanfare_uses_remaining_hand_space_before_discarded_text() {
    let mut e = game(&[10644110, GIFT, FILLER, FILLER, FILLER, FILLER, FILLER, FILLER, FILLER], 12, 8);
    e.step(PLAY_OFFSET).unwrap();
    e.step(CHOICE_OFFSET).unwrap();
    assert_eq!(hand(&e)[7..], [(10642310, 1), (10642310, 1)]);
    assert_eq!(e.core.recorded_events[first(&e, "card_burned")].card_id, Some(GIFT));
}

#[test]
fn paired_discards_keep_the_order_in_which_the_cards_left_the_hand() {
    // 234204-308830 step 33 distinguishes two print styles of the same
    // card. Use two different returns so that the base IDs show the order.
    for pair in [[GIFT, CUTLASS], [CUTLASS, GIFT]] {
        let mut e = game(&[10844120, pair[0], pair[1]], 12, 8);
        e.step(PLAY_OFFSET).unwrap();
        e.step(CHOICE_OFFSET).unwrap();
        e.step(CHOICE_OFFSET).unwrap();
        assert_eq!(hand(&e), pair.map(|cid| (cid, if cid == CUTLASS { 5 } else { 2 })));
        let events = &e.core.recorded_events;
        assert_eq!(events.iter().filter(|e| e.kind == "card_discarded").count(), 2);
        assert!(events.iter().rposition(|e| e.kind == "damage_applied").unwrap() < first(&e, "card_added_to_hand"));
    }
}

#[test]
fn discard_effects_do_not_run_after_the_discarding_ability_ends_the_game() {
    let mut e = game(&[10844120, GIFT, CUTLASS], 12, 4);
    e.step(PLAY_OFFSET).unwrap();
    e.step(CHOICE_OFFSET).unwrap();
    e.step(CHOICE_OFFSET).unwrap();
    assert_eq!(e.core.state.winner(), Some(0));
    assert!(hand(&e).is_empty());
    assert!(e.core.recorded_events.iter().all(|e| e.kind != "card_added_to_hand"));
}

#[test]
fn damage_and_discard_cost_are_preserved_across_the_trigger_delay() {
    for (cost, returned) in [(7, Some(5)), (5, Some(3)), (3, None)] {
        let mut e = game(&[10643110, CUTLASS], 12, 8);
        e.core.pm(0).hand[1].cost_modifiers.push(swb_core::state::CostModifier {
            modifier_id: 1,
            mode: swb_core::types::CostChangeMode::Set,
            amount: cost,
            lifetime: swb_core::state::ModifierLifetime::PERMANENT,
        });
        e.step(PLAY_OFFSET).unwrap();
        e.step(CHOICE_OFFSET).unwrap();
        assert_eq!(e.core.p(1).board[0].as_unit().unwrap().health, 4);
        assert_eq!(hand(&e), returned.map(|v| vec![(CUTLASS, v)]).unwrap_or_default());
        if returned.is_some() {
            assert!(first(&e, "damage_applied") < first(&e, "card_added_to_hand"));
        }
    }
}
