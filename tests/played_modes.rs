#![cfg(feature = "search")]

//! Played form versus original hand card and actual PP payment.
use swb_core::bundle::{load_bundle, Bundle};
use swb_core::env::Env;
use swb_core::search::live::{build, view, LiveAmulet, LiveBoard, LiveSide, LiveSpec};
use swb_core::state::Command;

const WORLD: i64 = 10503210; // 大游戏世界
const PRISON: i64 = 10903210;
const ZELLEL: i64 = 10904110;
const COWARD: i64 = 10661110;
const JAILER: i64 = 10901110;
const BUNNY: i64 = 10962120;
const INSIGHT: i64 = 10031310;
const COSTS: [i64; 8] = [10201110, 10001110, 10002110, 10001130, 10101310, 10404110, 10002120, 10504110];

fn bundle() -> &'static Bundle {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap()
}

fn amulet(card: i64) -> LiveBoard {
    LiveBoard::Amulet(LiveAmulet { card, countdown: bundle().countdown_for(card), ..Default::default() })
}

fn position(hand: Vec<i64>, board: Vec<LiveBoard>, played: Vec<i64>) -> Env {
    bundle();
    let me = LiveSide {
        class_id: 6,
        hp: 20,
        max_pp: 10,
        turns_started: 10,
        hand,
        board,
        played,
        deck: vec![ZELLEL, INSIGHT, INSIGHT],
        ..Default::default()
    };
    let opp = LiveSide { class_id: 4, hp: 20, turns_started: 9, deck_count: 10, ..Default::default() };
    build(&LiveSpec { me, opp, seed: 17, ..Default::default() }).unwrap()
}

fn play(e: &mut Env, mode: &'static str, pp: i64) {
    e.core.pm(0).mana = pp;
    let cmd = Command::PlayCard { player_index: 0, hand_index: 0, mode_id: mode.into() };
    assert!(e.core.legal_commands().unwrap().contains(&cmd));
    e.core.apply(&cmd).unwrap();
    assert!(e.core.state.pending_choice().is_none());
}

fn countdown(e: &Env) -> i64 {
    e.core.p(0).board[0].as_amulet().unwrap().countdown.unwrap()
}

#[test]
fn world_matches_the_played_modes_base_cost() {
    for (cid, mode) in [(JAILER, "accelerate_1"), (BUNNY, "crystallize_1")] {
        let mut env = position(vec![cid], vec![amulet(WORLD)], vec![]);
        play(&mut env, mode, 1);
        assert_eq!(countdown(&env), 4, "{mode}");
        assert_eq!(masks(&mut env, 0), [1, 0]);
    }
}

#[test]
fn world_compares_against_the_form_already_on_the_board() {
    // The 2 PP amulet matches the printed 2 PP follower even when enhanced to 4 PP.
    let mut env = position(vec![COWARD, 10001110], vec![amulet(WORLD)], vec![]);
    play(&mut env, "crystallize_2", 2);
    assert_eq!(countdown(&env), 5);
    play(&mut env, "enhance_4", 4);
    assert_eq!(countdown(&env), 4);
    assert_eq!(masks(&mut env, 0), [2, 0]);
    assert_eq!(masks(&mut env, 1), [0, 2]);
}

#[test]
fn cost_set_includes_the_used_form_and_excludes_the_unplayed_follower() {
    let b = bundle();
    for c in &b.cards {
        for m in b.modes_for(c.card_id).iter().filter(|m| m.is_accelerate() || m.is_crystallize()) {
            for missing in [m.cost, c.cost] {
                let history = COSTS.into_iter().filter(|&id| b.card(id).unwrap().cost != missing).collect();
                let mut env = position(vec![c.card_id], vec![amulet(PRISON)], history);
                play(&mut env, &m.mode_id, m.cost);
                let complete = missing == m.cost;
                assert_eq!(masks(&mut env, 0)[0], if complete { 255 } else { 255 ^ (1 << (missing - 1)) });
                env.core.apply(&Command::EndTurn { player_index: 0 }).unwrap();
                let has = |id| env.core.p(0).board.iter().any(|x| x.definition().card_id == id);
                assert_eq!(has(PRISON), !complete, "prison: {}, missing {missing}", c.card_id);
                assert_eq!(has(ZELLEL), complete, "invocation: {}, missing {missing}", c.card_id);
            }
        }
    }
}

#[test]
fn enhance_counts_its_original_cost_even_when_more_pp_are_paid() {
    for missing in [2, 4] {
        let history = COSTS.into_iter().filter(|&id| bundle().card(id).unwrap().cost != missing).collect();
        let mut env = position(vec![10001110], vec![amulet(PRISON)], history);
        play(&mut env, "enhance_4", 4);
        assert_eq!(env.core.p(0).mana, 0);
        env.core.apply(&Command::EndTurn { player_index: 0 }).unwrap();
        assert_eq!(env.core.p(0).board.iter().any(|b| b.definition().card_id == ZELLEL), missing == 2);
    }
}

fn masks(env: &mut Env, side: i64) -> [u8; 2] {
    let (v3, v4) = observations(env, side);
    let mut v2 = vec![0; swb_core::obs::OBS_SIZE];
    swb_core::obs::encode(&env.core, side, &mut v2).unwrap();
    let offset = swb_core::obs_v4::V4_PLAYED_COSTS_OFF;
    let masks: [u8; 2] = v4[offset..offset + 2].try_into().unwrap();
    for row in [&v2, &v3] {
        for (i, &mask) in masks.iter().enumerate() {
            assert_eq!(row[288 + i] & 7, env.core.p(side ^ i as i64).emblems.len() as u8);
            let seen = (row[288 + i] >> 3) | ((row[825 + i] & 192) >> 1) | (((row[895] >> (i + 3)) & 1) << 7);
            assert_eq!(seen, mask);
        }
    }
    masks
}

#[test]
fn both_seats_keep_the_entire_set_across_log_truncation() {
    let env = position(vec![], vec![], vec![]);
    let mut spec = view(&env, 0, 17).unwrap();
    for mask in 0..=u8::MAX {
        for (p, seen) in [(&mut spec.me, mask), (&mut spec.opp, !mask)] {
            p.played = (0..8).filter(|i| seen & (1 << i) != 0).map(|i| COSTS[i]).collect();
            p.played_card_base_costs = p.played.iter().map(|&id| bundle().card(id).unwrap().cost).collect();
            // Repeated out-of-range costs can push every useful play out of the log.
            p.played.extend([10461210, 10114120, 10032120].into_iter().cycle().take(45));
            p.played_card_base_costs.extend([0, 9, 10].into_iter().cycle().take(45));
            p.public_history = None;
        }
        let mut e = build(&spec).unwrap();
        assert_eq!(masks(&mut e, 0), [mask, !mask]);
        assert_eq!(masks(&mut e, 1), [!mask, mask]);
    }
}

fn observations(env: &mut Env, side: i64) -> (Vec<u8>, Vec<u8>) {
    use swb_core::obs::{encode_v3, OBS_V3_SIZE};
    use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE};
    let mut a = vec![0; OBS_V3_SIZE];
    let mut b = vec![0; OBS_V4_SIZE];
    encode_v3(&env.core, side, &mut a).unwrap();
    encode_v4(env, side, &mut b).unwrap();
    (a, b)
}

#[test]
fn same_played_ids_can_leave_a_missing_one_cost_at_end_of_turn() {
    // Same public card list, including a six-cost and the Prison itself.
    // The Jailer may have been used as a one-cost spell or a six-cost unit.
    let cards = vec![JAILER, 10001110, 10002110, 10001130, 10101310, 10404110, 10002120, PRISON];
    let mut main = position(vec![], vec![amulet(PRISON)], cards);
    let mut spec = view(&main, 0, 17).unwrap();
    assert_eq!(spec.me.played_card_base_costs, [6, 2, 3, 4, 5, 6, 7, 8]);
    spec.me.played_card_base_costs[0] = 1;
    let mut accel = build(&spec).unwrap();
    assert_eq!(main.action_mask().unwrap(), accel.action_mask().unwrap());
    let pairs = [0, 1].map(|seat| (observations(&mut main, seat), observations(&mut accel, seat)));
    for e in [&mut main, &mut accel] {
        e.step(swb_core::env::END_TURN).unwrap();
    }
    let board = |e: &Env| e.core.p(0).board.iter().map(|x| x.definition().card_id).collect::<Vec<_>>();
    assert_eq!(board(&main), [PRISON]);
    assert_eq!(board(&accel), [ZELLEL]);
    for ((a, b), (x, y)) in pairs {
        assert!(a != x, "v3 forgot the price of the used form");
        assert!(b != y, "v4 forgot the price of the used form");
    }
}

#[test]
fn played_form_survives_public_snapshot_reload() {
    let mut env = position(vec![COWARD], vec![amulet(PRISON)], COSTS.into_iter().filter(|id| *id != 10001110).collect());
    play(&mut env, "crystallize_2", 2);
    let mut copy = build(&view(&env, 0, 17).unwrap()).unwrap();
    copy.core.apply(&Command::EndTurn { player_index: 0 }).unwrap();
    assert!(copy.core.p(0).board.iter().any(|b| b.definition().card_id == ZELLEL));
    assert!(!copy.core.p(0).board.iter().any(|b| b.definition().card_id == PRISON));
}
