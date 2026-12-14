#![cfg(feature = "search")]

//! A trade, a Last Words effect or even the opponent's next draw can end a game.
use serde_json::json;
use std::collections::HashSet;
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, ATTACK_OFFSET, END_TURN, PLAY_OFFSET, SUPER_EVOLVE_OFFSET};
use swb_core::search::live::build;
use swb_core::search::plan::{find_lethal, lethal_bound, Stats};

fn game(ally: i64, sep: i64, opponent: (i64, i64, i64), hp: i64, deck: usize) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "turn":15,"first":0,"me":{"class_id":2,"turns_started":8,"pp":2,"max_pp":8,
            "super_evo":sep,"deck":[10002120,10002120],"hand":[ally]},
        "opp":{"class_id":5,"turns_started":7,"hp":hp,"deck_count":deck,
            "board":[{"kind":"unit","card":opponent.0,"atk":opponent.1,"hp":opponent.2}]}
    }))
    .unwrap();
    let mut e = build(&spec).unwrap();
    e.step(PLAY_OFFSET).unwrap();
    e
}

fn verify(mut e: Env, expected: &[usize]) {
    let burst = HashSet::new();
    let unfiltered = find_lethal(&e, 0, 100, None, &mut Stats::default()).unwrap();
    let witness: Vec<_> = unfiltered.iter().map(|&a| a as usize).collect();
    assert_eq!(witness, expected);
    let before = lethal_bound(&e, 0, &burst);
    let hp = e.core.p(1).health;
    let filtered = find_lethal(&e, 0, 100, Some(&burst), &mut Stats::default());
    for a in witness {
        e.step(a).unwrap();
    }
    assert_eq!(e.core.state.winner(), Some(0));
    assert!(before >= hp, "a proven win was pruned by {before} < {hp}");
    assert_eq!(filtered, Some(unfiltered));
}

#[test]
fn lymaga_can_win_on_the_same_turn_even_when_neither_defender_can_be_killed() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "turn":15,"first":0,"me":{"class_id":1,"turns_started":8,"super_evo":1,"deck":[10001110,10001110,10001110],
             "board":[{"kind":"unit","card":10214120,"atk":7,"hp":7,"summoned_this_turn":true}]},
        "opp":{"class_id":7,"turns_started":7,"hp":2,"deck_count":18,
            "board":[{"kind":"unit","card":10002120,"atk":10,"hp":10},
                     {"kind":"unit","card":10002120,"atk":10,"hp":10}]}
    }))
    .unwrap();
    let mut e = build(&spec).unwrap();
    // From before the super-evolution the search must include the pass
    // that resolves the grant, even if no face attack was available.
    let route = find_lethal(&e, 0, 200, Some(&HashSet::new()), &mut Stats::default()).unwrap();
    assert_eq!(route.first().copied(), Some(SUPER_EVOLVE_OFFSET as u16));
    assert_eq!(route.last().copied(), Some(END_TURN as u16));
    let mut replay = e.clone();
    for action in route {
        replay.step(action as usize).unwrap();
    }
    assert_eq!(replay.core.state.winner(), Some(0));
    e.step(SUPER_EVOLVE_OFFSET).unwrap();
    for _ in 0..2 {
        if e.core.state.pending_choice().is_none() {
            break;
        }
        e.step(swb_core::env::CHOICE_OFFSET).unwrap();
    }
    assert!(e.core.state.pending_choice().is_none());
    let mut pass = e.clone();
    pass.step(END_TURN).unwrap();
    assert_eq!(pass.core.state.winner(), Some(0));
    verify(e, &[END_TURN]);
}

#[test]
fn newly_super_evolved_coachman_can_win_without_hitting_face() {
    let mut e = game(10022110, 1, (10021110, 1, 1), 1, 5);
    e.step(SUPER_EVOLVE_OFFSET).unwrap();
    assert!(!e.action_mask().unwrap()[ATTACK_OFFSET]);
    verify(e, &[ATTACK_OFFSET + 1]);
}

#[test]
fn rush_can_win_via_the_defenders_last_words() {
    for (defender, hp) in [((10651110, 2, 2), 1), ((11051120, 7, 7), 2)] {
        verify(game(10121150, 0, defender, hp, 5), &[ATTACK_OFFSET + 1]);
    }
}

#[test]
fn drawing_the_last_card_on_defense_can_lose_at_handoff() {
    verify(game(10121150, 0, (10001120, 0, 2), 20, 1), &[ATTACK_OFFSET + 1, END_TURN]);
}

#[test]
fn an_unaffordable_discard_trigger_can_buff_the_only_attacker() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "turn":5,"first":0,"me":{"class_id":4,"turns_started":3,"pp":1,"max_pp":3,
            "deck":[10002120,10002120],"hand":[10642310,10142110],
            "board":[{"kind":"unit","card":10041110,"atk":2,"hp":2}]},
        "opp":{"class_id":5,"turns_started":2,"hp":3,"deck_count":32,
            "board":[{"kind":"unit","card":10701110,"atk":2,"hp":2}]}
    }))
    .unwrap();
    let mut e = build(&spec).unwrap();
    let burst = HashSet::from([10142110]);
    let actual = find_lethal(&e, 0, 100, None, &mut Stats::default()).unwrap();
    let filtered = find_lethal(&e, 0, 100, Some(&burst), &mut Stats::default());
    assert!(!e.action_mask().unwrap()[PLAY_OFFSET + 1]);
    for &a in &actual {
        e.step(a as usize).unwrap();
    }
    assert_eq!(e.core.state.winner(), Some(0));
    assert_eq!(filtered, Some(actual));
}

#[test]
fn attacking_can_spellboost_a_lethal_card_into_range() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let onion = json!({"kind":"unit","card":90032110,"atk":1,"hp":1,"can_attack":true,
        "summoned_this_turn":true,"leader_attack":false});
    let spec = serde_json::from_value(json!({
        "turn":17,"first":0,"me":{"class_id":3,"turns_started":9,"pp":4,"max_pp":9,"super_evo":1,
            "deck":[10002120,10002120],"hand":[10534120],"hand_info":[{"spellboost":4,"cost":6}],
            "board":[{"kind":"unit","card":10232110,"atk":4,"hp":4,"summoned_this_turn":true,"can_attack":false},onion,onion]},
        "opp":{"class_id":4,"turns_started":8,"hp":5,"deck_count":24,
            "board":[{"kind":"unit","card":90041110,"atk":4,"hp":4},{"kind":"unit","card":10643110,"atk":9,"hp":4,"barrier":1}]}
    })).unwrap();
    let mut e = build(&spec).unwrap();
    let burst = HashSet::from([10534120]);
    let actual = find_lethal(&e, 0, 1000, None, &mut Stats::default()).unwrap();
    let filtered = find_lethal(&e, 0, 1000, Some(&burst), &mut Stats::default());
    assert_eq!(e.core.p(0).hand[0].current_cost(), 6);
    assert!(!e.action_mask().unwrap()[PLAY_OFFSET]);
    for &a in &actual {
        if a as usize == PLAY_OFFSET {
            assert_eq!(e.core.p(0).hand[0].current_cost(), 4);
        }
        e.step(a as usize).unwrap();
    }
    assert_eq!(e.core.state.winner(), Some(0));
    assert_eq!(filtered, Some(actual));
}

#[test]
fn ordinary_rush_trade_and_an_exhausted_attacker_do_not_deal_face_damage() {
    let e = game(10121150, 0, (10002120, 6, 7), 1, 5);
    assert_eq!(lethal_bound(&e, 0, &HashSet::new()), 0);
    assert!(find_lethal(&e, 0, 100, None, &mut Stats::default()).is_none());
    let mut e = game(10022110, 1, (10021110, 1, 1), 2, 5);
    e.step(SUPER_EVOLVE_OFFSET).unwrap();
    e.step(ATTACK_OFFSET + 1).unwrap();
    assert_eq!(e.core.p(1).health, 1);
    assert_eq!(lethal_bound(&e, 0, &HashSet::new()), 0);
    assert!(find_lethal(&e, 0, 100, None, &mut Stats::default()).is_none());
}
