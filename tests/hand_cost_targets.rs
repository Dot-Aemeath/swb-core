#![cfg(feature = "search")]

//! Effects specifying cost in hand must use the selected instance's current
//! cost. The copy enters the field without playing its Fanfare.
use serde_json::json;
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, CHOICE_OFFSET, END_TURN, EVOLVE_OFFSET, PLAY_OFFSET, SUPER_EVOLVE_OFFSET};
use swb_core::search::live::{build, view};

const OMEGA: i64 = 90074110;
const BETA: i64 = 90073120;
const FILLER: i64 = 10001110;
const REBOOT: i64 = 10172320;
const LAUNCHER: i64 = 10271210;

fn position(source: i64, omega: i64, beta: i64, board: usize) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "first":0,"turn":15,
        "me":{"class_id":7,"turns_started":8,"pp":10,"max_pp":10,"hp":13,"evo":2,"super_evo":2,
            "hand":[source,OMEGA,BETA,BETA,FILLER],
            "hand_info":[{},{"cost":omega},{"cost":beta},{},{}],
            "board":vec![json!({"kind":"unit","card":FILLER,"atk":1,"hp":1});board],
            "deck":[FILLER,FILLER,FILLER]},
        "opp":{"class_id":4,"turns_started":7,"deck_count":18,"hp":19}
    }))
    .unwrap();
    build(&spec).unwrap()
}

fn board(e: &Env) -> Vec<i64> {
    e.core.p(0).board.iter().map(|b| b.definition().card_id).collect()
}

fn choose(e: &mut Env, expected: &[usize], select: usize) {
    let p = e.core.p(0);
    let req = e.core.state.pending_choice().unwrap();
    let slots = req
        .options
        .iter()
        .map(|o| p.hand.iter().position(|h| Some(h.entity_id) == o.entity_id).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(slots, expected);
    e.step(CHOICE_OFFSET + slots.iter().position(|s| *s == select).unwrap()).unwrap();
}

#[test]
fn all_six_artifact_copy_sources_use_current_cost_and_do_not_spend_the_original() {
    for cid in [REBOOT, 10173140, 10174130, LAUNCHER, 10274120, 10572110] {
        let root = position(cid, 5, 6, 0);
        for mut e in [root.clone(), build(&view(&root, 0, 21).unwrap()).unwrap()] {
            e.step(PLAY_OFFSET).unwrap();
            if matches!(cid, 10173140 | LAUNCHER | 10572110) {
                e.step(if cid == 10572110 { SUPER_EVOLVE_OFFSET } else { EVOLVE_OFFSET }).unwrap();
            }
            // The Geographer adds another eligible Beta. Slot 1 has the
            // same name as slot 2, but its cost is 6.
            let mut expected = vec![0, 2];
            if cid == 10572110 {
                expected.push(4);
            }
            choose(&mut e, &expected, 0);
            if matches!(cid, REBOOT | 10174130) {
                choose(&mut e, &[2], 2);
            }
            assert!(e.core.state.pending_choice().is_none());
            let copies = if matches!(cid, REBOOT | 10174130) { vec![OMEGA, BETA] } else { vec![OMEGA] };
            let leaves = matches!(cid, REBOOT | LAUNCHER);
            let mut result = if leaves { vec![] } else { vec![cid] };
            result.extend(copies);
            assert_eq!(board(&e), result, "source {cid}");
            let p = e.core.p(0);
            assert_eq!(p.health, 13, "the exact copy must not trigger Omega's heal");
            assert_eq!(
                p.hand[..3].iter().map(|h| (h.card_id(), h.current_cost())).collect::<Vec<_>>(),
                [(OMEGA, 5), (BETA, 6), (BETA, 5)]
            );
            if leaves {
                e.step(SUPER_EVOLVE_OFFSET).unwrap();
            }
            e.step(END_TURN).unwrap();
            assert_eq!(board(&e), result);
            assert_eq!(e.core.p(1).health, if result.contains(&BETA) { 16 } else { 19 });
            e.step(END_TURN).unwrap();
            assert_eq!(board(&e), if leaves { vec![] } else { result });
            assert!(!e.core.terminated());
        }
    }
}

#[test]
fn two_distinct_eligible_slots_are_required_for_reboot() {
    for available in 0..=4 {
        for omega in [4, 5, 6] {
            for beta in [4, 5, 6] {
                let mut e = position(REBOOT, omega, beta, 4 - available);
                assert_eq!(e.action_mask().unwrap()[PLAY_OFFSET], omega <= 5 || beta <= 5);
            }
        }
    }
}

#[test]
fn four_entry_and_evolution_listeners_use_printed_cost_not_mana_spent() {
    // Isolate each threshold from the cost paid. These simultaneous
    // listeners are a synthetic combination of class effects.
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for (cid, printed) in [(90041130, 2), (10422120, 3), (10002120, 7)] {
        for paid in [0, 2, 3, 4, 5, 7] {
            let spec = serde_json::from_value(json!({
                "first":0,"turn":15,
                "me":{"class_id":7,"turns_started":8,"pp":10,"max_pp":10,"super_evo":1,
                    "deck":[FILLER,FILLER,FILLER],"hand":[cid,10673310,10441120],
                    "hand_info":[{"cost":paid},{},{}],
                    "board":[{"kind":"unit","card":10674110,"atk":6,"hp":5},
                             {"kind":"unit","card":10443110,"atk":2,"hp":2}]},
                "opp":{"class_id":4,"turns_started":7,"deck_count":18}
            }))
            .unwrap();
            let mut e = build(&spec).unwrap();
            e.step(PLAY_OFFSET).unwrap();
            let p = e.core.p(0);
            assert_eq!(p.mana, 10 - paid);
            assert_eq!(p.board[1].as_unit().unwrap().has_guard(), printed == 2);
            assert_eq!(p.board[2].as_unit().unwrap().evolved, printed >= 5);
            assert_eq!(p.hand[0].current_cost(), if printed >= 5 { 2 } else { 3 });
            if printed < 5 {
                e.step(SUPER_EVOLVE_OFFSET + 2).unwrap();
            }
            assert_eq!(e.core.p(0).hand[1].current_cost(), if printed == 3 { 0 } else { 2 });
            e.step(END_TURN).unwrap();
            assert_eq!(e.core.p(0).hand[0].current_cost(), 3);
            assert_eq!(e.core.p(0).hand[1].current_cost(), 2);
        }
    }
}

#[test]
fn kukishiro_uses_the_deck_entry_cost_even_if_the_card_later_changes_its_own_cost() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for cid in [10002120, 10522110] {
        for price in 0..=7 {
            let spec = serde_json::from_value(json!({
                "first":0,"turn":15,
                "me":{"class_id":6,"turns_started":8,"pp":10,"max_pp":10,"hand":[10571310],
                    "deck":[cid],"emblems":[{"id":"kukishiro_mistbloom"}],
                    "deck_info":[{"cost_modifiers":[{"duration":"permanent","value":{"mode":"set","amount":price}}]}]},
                "opp":{"class_id":4,"turns_started":7,"deck_count":18}
            }))
            .unwrap();
            let root = build(&spec).unwrap();
            for mut e in [root.clone(), build(&view(&root, 0, 31).unwrap()).unwrap()] {
                e.step(PLAY_OFFSET).unwrap();
                let p = e.core.p(0);
                assert_eq!(p.hand[0].current_cost(), if cid == 10522110 { 3 } else { price });
                assert_eq!(p.board.len(), usize::from(matches!(price, 1 | 3 | 5)));
                assert_eq!(e.core.p(1).board.len(), usize::from(matches!(price, 2 | 4 | 6)));
                assert!(p
                    .board
                    .iter()
                    .chain(&e.core.p(1).board)
                    .all(|u| matches!(u.definition().card_id, 10061120 | 90061110)));
            }
        }
    }
}

#[test]
fn a_single_remaining_space_belongs_to_the_first_selected_copy() {
    for first in [0, 2] {
        let mut e = position(REBOOT, 5, 6, 4);
        e.step(PLAY_OFFSET).unwrap();
        choose(&mut e, &[0, 2], first);
        choose(&mut e, &[2 - first], 2 - first);
        let summoned = if first == 0 { OMEGA } else { BETA };
        assert_eq!(board(&e), [FILLER, FILLER, FILLER, FILLER, summoned]);
        e.step(END_TURN).unwrap();
        assert_eq!(e.core.p(1).health, if first == 0 { 19 } else { 16 });
        e.step(END_TURN).unwrap();
        assert_eq!(board(&e), [FILLER; 4]);
    }
}
