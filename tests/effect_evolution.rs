#![cfg(feature = "search")]

//! A super evolution counts once as an evolution. The paid path has
//! two records, while an effect can report both facts on a single event.
//! Only spending points triggers printed Evolve and Super-Evolve abilities.

use serde_json::json;
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, CHOICE_OFFSET, EVOLVE_OFFSET, PLAY_OFFSET, SUPER_EVOLVE_OFFSET};
use swb_core::search::determinize::{determinize, Belief};
use swb_core::search::live::{build, view};
use swb_core::search::rng::Rng;

const FLOWERS: i64 = 10612310;
const AIDE: i64 = 10613110;
const FENCER: i64 = 10212120;
const OLIVIA: i64 = 10104110;
const BELL: i64 = 10001120;

fn game() -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let board = json!([
        {"kind":"unit","card":AIDE,"atk":5,"hp":5},
        {"kind":"unit","card":BELL,"atk":0,"hp":2},
        {"kind":"unit","card":OLIVIA,"atk":4,"hp":4}
    ]);
    let mut env = build(
        &serde_json::from_value(json!({
            "first":0,"turn":15,
            "me":{"class_id":1,"turns_started":8,"pp":3,"max_pp":8,"hp":10,"evo":1,"super_evo":1,
                "hand":[FLOWERS,FENCER],"hand_info":[{"public_known":true},{"public_known":true}],
                "deck":[10001110,10001110,10001110,10001110],"board":board},
            "opp":{"class_id":1,"turns_started":7,"hp":10,"deck_count":6,"board":board,"hand":[FLOWERS,FENCER]}
        }))
        .unwrap(),
    )
    .unwrap();
    env.core.record_events = true;
    env
}

fn listeners(e: &Env, who: i64) -> (i64, i64, i64, i64) {
    let p = e.core.p(who);
    assert_eq!(p.hand[0].card_id(), FLOWERS);
    (p.followers_evolved_this_match, p.health, p.hand[0].current_cost(), p.hand[1].current_cost())
}

#[test]
fn one_point_on_olivia_and_her_effect_produce_two_evolutions_and_unlock_the_draw_spell() {
    let mut e = game();
    assert!(!e.action_mask().unwrap()[PLAY_OFFSET]);
    e.step(SUPER_EVOLVE_OFFSET + 2).unwrap();
    assert!(e.core.state.pending_choice().is_some());
    e.step(CHOICE_OFFSET + 1).unwrap();
    let p = e.core.p(0);
    assert!(p.board[1].as_unit().unwrap().super_evolved);
    assert!(p.board[2].as_unit().unwrap().super_evolved);
    assert_eq!(p.super_evolution_points, 0);
    assert_eq!(p.evolution_points, 1);
    assert_eq!(p.deck.len(), 4, "an effect does not activate the Bell's printed Evolve");
    assert_eq!(listeners(&e, 1), (0, 10, 5, 2));
    assert_eq!(listeners(&e, 0), (2, 12, 3, 1));
    let events: Vec<_> = e
        .core
        .recorded_events
        .iter()
        .filter(|r| matches!(r.kind, "follower_evolved" | "follower_super_evolved"))
        .map(|r| (r.kind, r.card_id.unwrap(), r.cause.as_deref()))
        .collect();
    assert_eq!(
        events,
        [
            ("follower_evolved", OLIVIA, Some("sep")),
            ("follower_super_evolved", OLIVIA, Some("sep")),
            ("follower_super_evolved", BELL, Some("effect"))
        ]
    );
    let spec = view(&e, 1, 6).unwrap();
    let copy = build(&spec).unwrap();
    assert_eq!(listeners(&copy, 1), (2, 12, 3, 1));
    for seed in 0..3 {
        let w = determinize(&e, 1, &Belief::Pool(Default::default()), &mut Rng::new(seed)).unwrap();
        assert_eq!(listeners(&w, 0), (2, 12, 3, 1));
    }
    assert!(e.action_mask().unwrap()[PLAY_OFFSET]);
    e.step(PLAY_OFFSET).unwrap();
    assert_eq!(e.core.p(0).mana, 0);
    assert_eq!(e.core.p(0).deck.len(), 2);
}

#[test]
fn both_effect_evolutions_count_once_without_spending_points_or_granting_the_paid_draw() {
    for who in [0, 1] {
        for sup in [true, false] {
            let mut e = game();
            let unit = e.core.p(who).board[1].entity_id();
            let resources = |g: &Env| {
                let p = g.core.p(who);
                (p.evolution_points, p.super_evolution_points, p.evolved_this_turn, p.super_evolved_this_turn, p.deck.len())
            };
            let original = resources(&e);
            assert!(e.core.apply_evolution_state(unit, who, sup, "effect", false).unwrap());
            e.core.resolve_event_queue().unwrap();
            e.core.stabilize().unwrap();
            assert!(!e.core.apply_evolution_state(unit, who, sup, "effect", false).unwrap());
            assert_eq!(resources(&e), original);
            assert_eq!(listeners(&e, 1 - who), (0, 10, 5, 2));
            assert_eq!(listeners(&e, who), (1, 11, 4, if sup { 1 } else { 2 }), "side {who} super={sup}");
        }
    }
}

#[test]
fn ordinary_and_super_point_evolutions_each_apply_evolution_listeners_only_once() {
    for action in [EVOLVE_OFFSET, SUPER_EVOLVE_OFFSET] {
        let mut e = game();
        e.step(action + 1).unwrap();
        assert_eq!(e.core.p(0).deck.len(), 3);
        assert_eq!(listeners(&e, 0), (1, 11, 4, if action == SUPER_EVOLVE_OFFSET { 1 } else { 2 }));
        assert_eq!(listeners(&e, 1), (0, 10, 5, 2));
    }
}
