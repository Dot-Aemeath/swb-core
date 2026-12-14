#![cfg(feature = "search")]

//! Same end-of-turn window for printed abilities, listeners and later grants.
use serde_json::json;
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, END_TURN, PLAY_OFFSET};
use swb_core::search::live::{build, view};

#[test]
fn colonel_last_words_cannot_cancel_an_eligible_hand_discount() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for (hp, cost, expected) in [(11, 6, 5), (11, 7, 6), (12, 6, 5), (13, 6, 6), (10, 6, 5)] {
        let mut e = build(
            &serde_json::from_value(json!({
                "first":1,"turn":20,
                "me":{"class_id":5,"turns_started":10,"hp":hp,"deck":[10001110],
                      "hand":[10954120],"hand_info":[{"cost":cost}],
                      "emblems":[{"id":"istyndet_vs_mitilykket"}],
                      "board":[{"kind":"unit","card":10952110,"atk":4,"hp":6}]},
                "opp":{"class_id":1,"turns_started":10,"deck_count":5,
                       "board":[{"kind":"unit","card":10001110,"atk":2,"hp":2}]}
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(e.core.p(0).hand[0].cost(), cost);
        e.step(END_TURN).unwrap();
        assert!(e.core.p(0).board.is_empty());
        assert_eq!(e.core.p(0).health, hp + 2);
        assert_eq!(e.core.p(0).hand[0].cost(), expected, "hp={hp}, cost={cost}");
    }
}

#[test]
fn a_card_drawn_after_an_end_heal_does_not_inherit_earlier_health() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut e = build(
        &serde_json::from_value(json!({
            "first":0,"turn":15,
            "me":{"class_id":5,"turns_started":8,"hp":11,"hand":[10954120],"deck":[10954120],
                  "board":[{"kind":"unit","card":10153110,"atk":1,"hp":1},
                           {"kind":"unit","card":10704120,"atk":1,"hp":3}]},
            "opp":{"class_id":2,"turns_started":7,"deck_count":5}
        }))
        .unwrap(),
    )
    .unwrap();
    e.step(END_TURN).unwrap();
    let p = e.core.p(0);
    assert_eq!(p.health, 13);
    assert_eq!((p.hand[0].cost(), p.hand[1].cost()), (7, 8));
}

#[test]
fn a_hand_listener_survives_an_end_draw_without_triggering_twice() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for cid in [10954120, 10913310] {
        let mut e = build(
            &serde_json::from_value(json!({
                "first":0,"turn":15,
                "me":{"class_id":1,"turns_started":8,"hp":10,"cards_played_this_turn":3,
                      "hand":[cid],"deck":[cid],"board":[{"kind":"unit","card":10704120,"atk":1,"hp":3}]},
                "opp":{"class_id":2,"turns_started":7,"deck_count":5}
            }))
            .unwrap(),
        )
        .unwrap();
        let base = e.core.p(0).hand[0].cost();
        e.step(END_TURN).unwrap();
        let hand = &e.core.p(0).hand;
        assert_eq!((hand[0].card_id(), hand[0].cost()), (cid, base - 1));
        assert_eq!(hand[1].card_id(), cid);
        // CV-07 is unresolved for a card drawn in this very window.
        assert!((base - 1..=base).contains(&hand[1].cost()));
    }
}

#[test]
fn both_printed_and_listener_end_heals_survive_a_simultaneous_board_clear() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for (cid, heal) in [(10962110, 1), (10153110, 2), (10402110, 1)] {
        for reverse in [false, true] {
            let mut board = vec![
                json!({"kind":"amulet","card":10603210,"countdown":2}),
                json!({"kind":"unit","card":cid,"atk":1,"hp":1}),
            ];
            if reverse {
                board.reverse();
            }
            let mut e = build(
                &serde_json::from_value(json!({
                    "first":0,"turn":15,"me":{"class_id":6,"turns_started":8,"hp":10,"deck":[10001110],"board":board},
                    "opp":{"class_id":4,"turns_started":7,"deck_count":3}
                }))
                .unwrap(),
            )
            .unwrap();
            e.step(END_TURN).unwrap();
            assert_eq!(e.core.p(0).health, 10 + heal, "card {cid}, reverse {reverse}");
        }
    }
}

// Minimal public boards from two recorded matches. Reverse only the two
// end sources, keeping the other cards fixed.
fn end_board(moon: bool, reverse: bool, lethal: bool) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut board = if moon {
        vec![
            json!({"kind":"amulet","card":10662210,"countdown":1}),
            json!({"kind":"amulet","card":10663210,"countdown":1}),
            json!({"kind":"unit","card":10764110,"atk":5,"hp":5}),
            json!({"kind":"amulet","card":90064210,"countdown":1}),
            json!({"kind":"amulet","card":10863210,"countdown":2}),
        ]
    } else {
        vec![
            json!({"kind":"amulet","card":10703210,"countdown":1,
                    "listeners":[{"definition_index":0,"activations":1}]}),
            json!({"kind":"amulet","card":10072210,"countdown":2}),
        ]
    };
    let last = board.len() - 1;
    if reverse {
        board.swap(last - 1, last);
    }
    let foes = if moon {
        vec![
            json!({"kind":"unit","card":10811130,"atk":2,"hp":2}),
            json!({"kind":"unit","card":10512120,"atk":3,"hp":7}),
            json!({"kind":"unit","card":10912110,"atk":3,"hp":3}),
        ]
    } else {
        vec![]
    };
    let deck = if lethal { vec![] } else { vec![10001110] };
    let mut e = build(
        &serde_json::from_value(json!({
            "turn":15,"first":0,
            "me":{"class_id":6,"turns_started":8,"hp":if moon{11}else{20},"board":board,"deck":deck},
            "opp":{"class_id":1,"turns_started":7,"hp":if lethal{3}else{13},"board":foes,"deck_count":8}
        }))
        .unwrap(),
    )
    .unwrap();
    e.core.record_events = true;
    if lethal {
        assert!(e.core.p(0).deck.is_empty());
    }
    e.step(END_TURN).unwrap();
    e
}

#[test]
fn printed_and_listener_cards_follow_the_same_board_order() {
    for reverse in [false, true] {
        for moon in [false, true] {
            let e = end_board(moon, reverse, false);
            let (first, second) =
                if moon { ("damage_applied", "card_drawn") } else { ("leader_healed", "card_added_to_hand") };
            let events: Vec<_> =
                e.core.recorded_events.iter().map(|v| v.kind).take_while(|k| *k != "turn_started").collect();
            let index = |what: &str| events.iter().position(|k| *k == what).unwrap();
            assert_eq!(index(first) > index(second), reverse, "{events:?}");
            assert_eq!(events.iter().filter(|k| **k == second).count(), 1);
            assert_eq!(events.iter().filter(|k| **k == first).count(), if moon { 4 } else { 1 });
            assert_eq!(e.core.p(0).hand.len(), 1);
            assert_eq!(e.core.p(1).health, if moon { 10 } else { 13 });
            assert!(e.core.state.event_queue().is_empty());
        }
    }
}

#[test]
fn reversing_the_last_two_amulets_decides_lethal_or_drawing_from_an_empty_deck() {
    for reverse in [false, true] {
        let e = end_board(true, reverse, true);
        assert_eq!(e.core.state.winner(), Some(i64::from(reverse)));
        assert_eq!(e.core.p(1).health, if reverse { 3 } else { 0 });
        assert!(!e.core.recorded_events.iter().any(|v| v.kind == "turn_started"));
    }
}

#[test]
fn the_generals_own_slot_is_still_occupied_before_the_later_grant() {
    let mut e = setup(10523110);
    let filler = swb_core::bundle::bundle().card(10001110).unwrap();
    for _ in 0..4 {
        e.core.summon_follower_to_board(1, filler, "effect_summon", swb_core::state::CardOrigin::Deck).unwrap();
    }
    e.step(END_TURN).unwrap();
    assert_eq!(e.core.p(1).board.len(), 4);
    assert!(e.core.p(1).board.iter().all(|c| c.definition().card_id == 10001110));
}

fn setup(card: i64) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut e = build(
        &serde_json::from_value(json!({
            "first":0,"turn":15,
            "me":{"class_id":6,"turns_started":8,"pp":8,"max_pp":8,"hand":[10261120],"deck":[10001110,10001110]},
            "opp":{"class_id":4,"turns_started":7,"max_pp":7,"hp":10,"deck_count":10,
                   "board":[{"kind":"unit","card":card,"atk":2,"hp":4}]}
        }))
        .unwrap(),
    )
    .unwrap();
    let target = e.core.p(1).board[0].entity_id();
    e.step(PLAY_OFFSET).unwrap();
    if let Some(p) = e.core.state.pending_choice() {
        let choice = p.options.iter().find(|o| o.entity_id == Some(target)).unwrap().option_id.clone();
        e.core.choose(0, &choice).unwrap();
        e.core.stabilize().unwrap();
    }
    assert_ne!(e.core.find_unit(target).unwrap().turn_end_destroy_timings, 0);
    e.step(END_TURN).unwrap();
    assert_eq!(e.core.current_player(), 1);
    assert_eq!(e.core.p(1).health, 10);
    e
}

fn with_damus(card: i64, check: impl Fn(&Env, i64)) {
    let mut e = setup(card);
    let mut roundtrip = build(&view(&e, 1, 27).unwrap()).unwrap();
    for (game, owner) in [(&mut e, 1), (&mut roundtrip, 0)] {
        game.step(END_TURN).unwrap();
        assert!(game.core.p(owner).board.iter().all(|b| b.definition().card_id != card));
        check(game, owner);
    }
}

#[test]
fn damus_does_not_cancel_an_artifacts_printed_heal() {
    with_damus(90073110, |e, pi| assert_eq!(e.core.p(pi).health, 13));
}

#[test]
fn damus_does_not_cancel_ceres_printed_heal() {
    with_damus(10153110, |e, pi| assert_eq!(e.core.p(pi).health, 12));
}

#[test]
fn damus_does_not_cancel_the_generals_summon() {
    with_damus(10523110, |e, pi| {
        assert_eq!(e.core.p(pi).board.iter().map(|b| b.definition().card_id).collect::<Vec<_>>(), vec![90021120])
    });
}

#[test]
fn damus_does_not_cancel_the_sirens_hand_addition() {
    with_damus(10842110, |e, pi| assert_eq!(e.core.p(pi).hand.iter().filter(|h| h.card_id() == 90041130).count(), 1));
}
