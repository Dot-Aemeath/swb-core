#![cfg(feature = "search")]

//! Direct engine steps, search forks and edited positions must not reuse
//! an earlier set of legal commands in a batch or policy observation.
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, PLAY_OFFSET};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE};
use swb_core::search::live::{build, LiveSide, LiveSpec};
use swb_core::state::Command;

fn game() -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let me = LiveSide {
        class_id: 1,
        hp: 20,
        pp: 2,
        max_pp: 2,
        turns_started: 2,
        hand: vec![10001110],
        deck: vec![10001110; 10],
        ..Default::default()
    };
    let opp = LiveSide { class_id: 4, hp: 20, turns_started: 1, deck_count: 10, ..Default::default() };
    build(&LiveSpec { me, opp, seed: 17, ..Default::default() }).unwrap()
}

#[test]
fn direct_apply_invalidates_a_previously_encoded_decision() {
    let mut env = game();
    assert!(env.action_mask().unwrap()[PLAY_OFFSET]);
    let mut fork = env.clone();
    env.core.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "normal".into() }).unwrap();
    assert!(!env.action_mask().unwrap()[PLAY_OFFSET]);
    assert!(env.step(PLAY_OFFSET).is_err());
    assert!(fork.action_mask().unwrap()[PLAY_OFFSET]);
    fork.step(PLAY_OFFSET).unwrap();
    assert_eq!(fork.action_mask().unwrap(), env.action_mask().unwrap());
    let (mut a, mut b) = ([0; OBS_V4_SIZE], [0; OBS_V4_SIZE]);
    encode_v4(&mut env, 0, &mut a).unwrap();
    encode_v4(&mut fork, 0, &mut b).unwrap();
    assert_eq!(a, b);
}

#[test]
fn replaced_entities_are_rechecked_even_if_state_version_did_not_change() {
    let mut env = game();
    env.action_mask().unwrap();
    env.core.pm(0).hand[0].entity_id = 0;
    env.invalidate_decision();
    env.action_mask().unwrap();
    assert!(env.core.p(0).hand[0].entity_id > 0);
}

#[test]
fn explicit_edit_invalidation_and_truncation_refresh_the_mask() {
    let mut env = game();
    assert!(env.action_mask().unwrap()[PLAY_OFFSET]);
    env.core.pm(0).mana = 1;
    env.invalidate_decision();
    assert!(!env.action_mask().unwrap()[PLAY_OFFSET]);
    env.truncated = true;
    assert!(env.action_mask().unwrap().iter().all(|&b| !b));
    assert!(env.legal_commands_cached().unwrap().is_empty());
    env.truncated = false;
    assert!(env.action_mask().unwrap().iter().any(|&b| b));
}
