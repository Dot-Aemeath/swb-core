#![cfg(feature = "search")]

//! Reanimation adds the Undead tribe to a particular follower in play.
use serde_json::json;
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, CHOICE_OFFSET, PLAY_OFFSET};
use swb_core::eval::{board_filter_matches_card, board_filter_matches_entity};
use swb_core::kw::Rt;
use swb_core::search::live::{build, view};
use swb_core::state::{CardOrigin, Command};
use swb_core::types::BoardFilter;

const FIGHTER: i64 = 10001110;

fn position(listener: i64, target: i64, spell: i64) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "turn": 15, "first": 0,
        "me": {"class_id": 5, "turns_started": 8, "pp": 10, "max_pp": 10, "hand": [spell],
               "board": [{"kind":"unit","card":listener,"atk":2,"hp":3},
                         {"kind":"unit","card":target,"atk":1,"hp":1}], "deck": [FIGHTER, FIGHTER, FIGHTER]},
        "opp": {"class_id": 2, "turns_started": 7, "deck_count": 10}
    }))
    .unwrap();
    let mut env = build(&spec).unwrap();
    let id = env.core.p(0).board[1].entity_id();
    env.core.attempt_effect_destroy_unit(id, 1, None, None).unwrap();
    env.core.stabilize().unwrap();
    assert_eq!(env.core.state.destroyed_followers.len(), 1);
    if spell == FIGHTER {
        env.core.pm(0).mana = 2;
    }
    env.step(PLAY_OFFSET).unwrap();
    if spell == 10051310 {
        env.step(CHOICE_OFFSET + 1).unwrap();
    }
    assert!(env.core.state.pending_choice().is_none());
    env
}

#[test]
fn reanimated_follower_triggers_all_four_undead_entry_listeners() {
    let mut missing = vec![];
    for (listener, kw) in [(10153130, Rt::Bane), (10254120, Rt::Ward), (10753110, Rt::Storm), (10754120, Rt::Rush)] {
        let env = position(listener, FIGHTER, 10051310);
        let u = env.core.p(0).board[1].as_unit().unwrap();
        assert_eq!(u.origin, CardOrigin::Reanimated);
        assert!(u.has_tribe_name("亡者"));
        if !u.has_rt(kw) {
            missing.push(listener);
        } else if listener == 10754120 {
            assert_eq!(u.attack, u.definition.attack.unwrap() + 1);
            assert!(u.has_rt(Rt::Ward));
            assert_eq!(env.core.p(1).health, 19);
        }
    }
    assert!(missing.is_empty(), "missing entry triggers: {missing:?}");
}

#[test]
fn storm_is_available_on_all_three_reanimations_and_can_win() {
    let mut env = position(10753110, FIGHTER, 10954110);
    env.core.pm(1).health = 6;
    assert_eq!(env.core.p(0).board.len(), 5);
    for slot in 2..5 {
        let attacker_id = env.core.p(0).board[slot].entity_id();
        let cmd = Command::Attack { player_index: 0, attacker_id, target_id: None };
        assert!(env.core.legal_commands().unwrap().contains(&cmd));
        env.core.apply(&cmd).unwrap();
    }
    assert_eq!(env.core.state.winner(), Some(0));
}

#[test]
fn gravekeeper_can_buff_a_reanimated_follower_before_and_after_reload() {
    let mut env = position(11052110, FIGHTER, 10051310);
    let mut copy = build(&view(&env, 0, 1).unwrap()).unwrap();
    for e in [&mut env, &mut copy] {
        e.core
            .summon_follower_to_board(
                0,
                swb_core::bundle::bundle().card(90051130).unwrap(),
                "effect_summon",
                CardOrigin::Token,
            )
            .unwrap();
        e.step(swb_core::env::END_TURN).unwrap();
        assert_eq!(e.core.p(0).banished[0].card_id, 90051130);
        let u = e.core.p(0).board[1].as_unit().unwrap();
        assert_eq!((u.attack, u.health, u.has_rt(Rt::Rush)), (4, 4, true));
    }
}

#[test]
fn extra_tribe_is_additive_and_local_to_the_board_object() {
    let env = position(10753110, 90021110, 10051310);
    for spec in [view(&env, 0, 1).unwrap(), view(&env, 1, 1).unwrap()] {
        let copy = build(&spec).unwrap();
        let e = &copy.core.p(if spec.me.class_id == 5 { 0 } else { 1 }).board[1];
        let soldier = BoardFilter { tribe_id: Some(2), tribe_name: Some("士兵".into()), ..Default::default() };
        let undead = BoardFilter { tribe_id: Some(6), tribe_name: Some("亡者".into()), ..Default::default() };
        let exclude = BoardFilter { exclude_tribe_name: Some("亡者".into()), ..Default::default() };
        assert!(board_filter_matches_entity(&soldier, e));
        assert!(board_filter_matches_entity(&undead, e));
        assert!(!board_filter_matches_entity(&exclude, e));
        assert!(!board_filter_matches_card(&undead, e.definition()));
    }
}

#[test]
fn printed_undead_triggers_once_and_normal_play_keeps_its_printed_tribe() {
    let native = position(10754120, 90051110, 10051310);
    assert_eq!(native.core.p(1).health, 19);
    let regular = position(10753110, FIGHTER, FIGHTER);
    let fighter = regular.core.p(0).board[1].as_unit().unwrap();
    assert!(!fighter.has_rt(Rt::Storm));
    assert!(!fighter.has_tribe_id(6));
}
