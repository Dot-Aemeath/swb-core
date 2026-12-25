#![cfg(feature = "search")]

//! A visible return to hand and public triggers still matter when the other side samples it.
use serde_json::json;
use std::collections::HashMap;
use swb_core::bundle::{bundle, load_bundle};
use swb_core::env::{Env, ATTACK_OFFSET, CHOICE_OFFSET, END_TURN, EVOLVE_OFFSET, PLAY_OFFSET, SUPER_EVOLVE_OFFSET};
use swb_core::search::determinize::{determinize, Belief};
use swb_core::search::hash::public_key;
use swb_core::search::live::{build, view};
use swb_core::search::rng::Rng;
use swb_core::state::HandCard;

fn game(spec: serde_json::Value) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    build(&serde_json::from_value(spec).unwrap()).unwrap()
}

fn sample(e: &Env, viewer: i64) -> Env {
    determinize(e, viewer, &Belief::Pool(Default::default()), &mut Rng::new(191)).unwrap()
}

fn check_card(h: &HandCard, cid: i64, attack: i64, health: i64, cost: i64) {
    assert_eq!((h.card_id(), h.attack(), h.life(), h.cost()), (cid, Some(attack), Some(health), cost));
}

fn check_views(e: &Env, owner: i64, check: impl Fn(&[HandCard])) {
    let viewer = 1 - owner;
    let projected = build(&view(e, viewer, 0).unwrap()).unwrap();
    check(&projected.core.p(1).hand);
    let from_owner = build(&view(e, owner, 7).unwrap()).unwrap();
    check(&sample(&from_owner, 1).core.p(0).hand);
    let world = sample(e, viewer);
    check(&world.core.p(owner).hand);
    check(&sample(&world, viewer).core.p(owner).hand);
}

#[test]
fn returning_no_life_then_activating_evidence_preserves_the_seven_damage_storm() {
    let mut e = game(json!({
        "first":0,"turn":21,
        "me":{"class_id":1,"hp":7,"turns_started":11,"pp":10,"max_pp":10,"super_evo":2,
              "deck":[10001110,10001110],"board":[{"kind":"unit","card":10012120,"atk":4,"hp":6}]},
        "opp":{"class_id":2,"turns_started":10,"max_pp":10,"deck_count":10,
              "board":[{"kind":"amulet","card":90001210},{"kind":"unit","card":11024110,"atk":5,"hp":6}]}
    }));
    for a in [SUPER_EVOLVE_OFFSET, CHOICE_OFFSET, END_TURN, EVOLVE_OFFSET] {
        e.step(a).unwrap();
    }
    assert!(e.core.p(1).hand[0].public_known);
    for mut env in [e.clone(), sample(&e, 0)] {
        check_card(&env.core.p(1).hand[0], 11024110, 7, 5, 9);
        env.step(PLAY_OFFSET).unwrap();
        env.step(ATTACK_OFFSET).unwrap();
        assert_eq!(env.core.state.winner(), Some(1));
    }
    check_views(&e, 1, |hand| check_card(&hand[0], 11024110, 7, 5, 9));
}

fn known(hand: &[i64], board: serde_json::Value) -> Env {
    game(json!({
        "turn":17,"first":0,"me":{"turns_started":9,"class_id":2,"pp":9,"max_pp":9,
            "evo":2,"super_evo":2,"board":board,"hand":hand,
            "hand_info":vec![json!({"public_known":true});hand.len()],"deck":vec![10001110;10]},
        "opp":{"class_id":1,"turns_started":8,"deck_count":10}
    }))
}

#[test]
fn a_board_health_threshold_is_public_for_a_known_dragon_follower() {
    for hp in [3, 4] {
        let mut e = known(&[10041110, 10001110], json!([{"kind":"unit","card":10343110,"atk":5,"hp":hp,"max_hp":7}]));
        e.core.pm(0).class_id = 4;
        e.step(END_TURN).unwrap();
        let expected = 2 + i64::from(hp <= 3);
        let check = |cards: &[HandCard]| {
            check_card(&cards[0], 10041110, expected, expected, 2);
            check_card(&cards[1], 10001110, 2, 2, 2);
        };
        check(&e.core.p(0).hand);
        check_views(&e, 0, check);
    }
}

#[test]
fn all_four_evidence_swaps_and_two_amulet_discounts_survive_public_reconstruction() {
    let mut e =
        known(&[11021110, 11022110, 11023110, 11024110, 10462210, 11032110], json!([{"kind":"amulet","card":90001210}]));
    e.step(EVOLVE_OFFSET).unwrap();
    let check = |hand: &[HandCard]| {
        for (h, (atk, hp)) in hand.iter().zip([(2, 2), (5, 1), (2, 5), (7, 5)]) {
            assert_eq!((h.attack(), h.life()), (Some(atk), Some(hp)), "{}", h.card_id());
        }
        assert_eq!((hand[4].cost(), hand[5].cost()), (3, 3));
    };
    check(&e.core.p(0).hand);
    check_views(&e, 0, check);
}

#[test]
fn a_hidden_hand_target_does_not_leak_through_a_later_public_swap() {
    let base = known(
        &[11024110, 11022110],
        json!([{"kind":"unit","card":10853110,"atk":3,"hp":3},{"kind":"amulet","card":90001210}]),
    );
    let mut a = base.clone();
    let mut b = base;
    for (e, slot) in [(&mut a, 0), (&mut b, 1)] {
        e.step(EVOLVE_OFFSET).unwrap();
        e.step(CHOICE_OFFSET + slot).unwrap();
        e.step(EVOLVE_OFFSET + 1).unwrap();
        check_views(e, 0, |hand| {
            check_card(&hand[0], 11024110, 7, 5, 9);
            assert_eq!((hand[1].attack(), hand[1].life()), (Some(5), Some(1)));
        });
    }
    assert_eq!(a.core.p(0).hand[0].life(), Some(8));
    assert_eq!(b.core.p(0).hand[0].life(), Some(5));
    assert_eq!(view(&a, 1, 0).unwrap().opp.known_runtime, view(&b, 1, 0).unwrap().opp.known_runtime);
    assert_eq!(public_key(&a, 1), public_key(&b, 1));
}

#[test]
fn two_public_boost_listeners_only_publish_the_automatic_spellboost() {
    let mut a = known(&[10131310, 10131110, 10434110], json!([]));
    let mut b = a.clone();
    for (e, slot) in [(&mut a, 0), (&mut b, 1)] {
        e.step(PLAY_OFFSET).unwrap();
        e.step(CHOICE_OFFSET + slot).unwrap();
        assert_eq!(e.core.p(0).hand[slot].spellboost_count, 2);
        check_views(e, 0, |hand| {
            check_card(&hand[0], 10131110, 2, 2, 5);
            check_card(&hand[1], 10434110, 1, 2, 3);
            assert_eq!((hand[0].spellboost_count, hand[1].spellboost_count), (1, 1));
        });
    }
    assert_eq!(a.core.p(0).hand[0].attack(), Some(3));
    assert_eq!(b.core.p(0).hand[0].attack(), Some(2));
    assert_eq!(public_key(&a, 1), public_key(&b, 1));
}

#[test]
fn cost_listeners_keep_duration_and_turn_end_thresholds() {
    let mut e = known(
        &[10441120, 10241110, 10212120, 10721110, 10862120, 90014320, 10954120],
        json!([{"kind":"unit","card":10721110,"atk":2,"hp":2}]),
    );
    e.core.pm(0).health = 12;
    e.step(SUPER_EVOLVE_OFFSET).unwrap();
    let costs = |h: &[HandCard]| h.iter().take(7).map(|c| c.cost()).collect::<Vec<_>>();
    let after = costs(&e.core.p(0).hand);
    assert_eq!(after, [0, 7, 1, 1, 3, 6, 8]);
    check_views(&e, 0, |h| assert_eq!(costs(h), after));
    e.step(END_TURN).unwrap();
    let expired = costs(&e.core.p(0).hand);
    assert_eq!(expired[0], 2);
    assert_eq!(&expired[5..], &[5, 7]);
    check_views(&e, 0, |h| assert_eq!(costs(h), expired));
}

#[test]
fn summons_departures_and_evolution_have_distinct_discount_scopes() {
    let mut e =
        known(&[10631110, 10704110, 10012310, 10634120, 10673310, 10612310, 10113130, 10914120, 10913310], json!([]));
    // Skirmisher, a 6-cost follower, evolve the former, then return it.
    for act in [PLAY_OFFSET, PLAY_OFFSET, EVOLVE_OFFSET, PLAY_OFFSET, CHOICE_OFFSET] {
        e.step(act).unwrap();
    }
    let costs = |h: &[HandCard]| h.iter().take(6).map(|c| c.cost()).collect::<Vec<_>>();
    let after = |h: &[HandCard]| assert_eq!(costs(h), [9, 2, 4, 7, 6, 4]);
    after(&e.core.p(0).hand);
    check_views(&e, 0, after);
    e.step(END_TURN).unwrap();
    let expired = |h: &[HandCard]| assert_eq!(costs(h), [9, 3, 4, 7, 9, 3]);
    expired(&e.core.p(0).hand);
    check_views(&e, 0, expired);
}

#[test]
fn public_earth_rite_preserves_one_discount_per_activation_not_per_sigil() {
    for n in 0..=2 {
        let mut e = known(&[10732310, 10732310, 10731310, 10733310], json!([{"kind":"amulet","card":90031210,"stack":4}]));
        for i in 0..2 {
            e.step(PLAY_OFFSET).unwrap();
            e.step(CHOICE_OFFSET + usize::from(i < n)).unwrap();
        }
        e.step(END_TURN).unwrap();
        let check = |h: &[HandCard]| assert_eq!([h[0].cost(), h[1].cost()], [4 - n, 4 - n]);
        check(&e.core.p(0).hand);
        check_views(&e, 0, check);
    }
}

#[test]
fn a_hidden_reaction_to_a_pending_super_evolution_belongs_to_the_sampled_hand() {
    // The choice interrupts the event while the opponent's Storm listener
    // may already be waiting for it in hand.
    let world = |actual: i64| {
        let mut e = game(json!({
            "first":0,"turn":21,
            "me":{"class_id":1,"hp":7,"turns_started":11,"pp":10,"max_pp":10,"super_evo":2,
                  "deck":[10001110,10001110],"board":[{"kind":"unit","card":10012120,"atk":4,"hp":6}]},
            "opp":{"class_id":2,"turns_started":10,"max_pp":10,"deck_count":10,"hand":[10302110],
                   "board":[{"kind":"unit","card":11024110,"atk":5,"hp":6},{"kind":"unit","card":11024110,"atk":5,"hp":6}]}
        }));
        let hidden = &mut e.core.pm(1).hand[0];
        hidden.definition = bundle().card(actual).unwrap();
        hidden.public_known = false;
        e.step(SUPER_EVOLVE_OFFSET).unwrap();
        assert!(e.core.state.pending_choice().is_some());
        let pool = HashMap::from([(2, vec![bundle().card(10302110).unwrap()])]);
        let mut w = determinize(&e, 0, &Belief::Pool(pool), &mut Rng::new(3)).unwrap();
        assert_eq!(w.core.p(1).hand[0].card_id(), 10302110);
        w.step(CHOICE_OFFSET).unwrap();
        w.core.p(1).hand[0].effective_keywords()
    };
    let expected = world(10302110);
    assert!(!expected.is_empty());
    assert_eq!(world(10001110), expected);
}
