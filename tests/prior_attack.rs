#![cfg(feature = "search")]

//! Information available at the start of the acting player's turn.
//! The prior turn's attack can matter even after all damage is healed.
use swb_core::bundle::load_bundle;
use swb_core::env::{
    validate_constructed_deck, Env, ATTACK_OFFSET, CHOICE_OFFSET, END_TURN, EVOLVE_OFFSET, PLAY_OFFSET,
    TARGETS_PER_ATTACKER,
};
use swb_core::obs::{encode_v3, OBS_V3_SIZE, V3_GLOBAL_EXT_OFF};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE, V4_GLOBALS_OFF};
use swb_core::search::hash::public_key;
use swb_core::search::plan::legal;

const BANDITS: [i64; 5] = [10941110, 10942110, 10943110, 10943310, 10944110];
const FIGHTER: i64 = 10001110;
const HEALER: i64 = 10002110;

fn hand(e: &Env, id: i64) -> Option<usize> {
    e.core.p(e.decision_player()).hand.iter().position(|c| c.card_id() == id).map(|i| PLAY_OFFSET + i)
}

fn obs(e: &mut Env, pi: i64) -> (Vec<u8>, Vec<u8>) {
    let mut v3 = vec![0; OBS_V3_SIZE];
    let mut v4 = vec![0; OBS_V4_SIZE];
    encode_v3(&e.core, pi, &mut v3).unwrap();
    encode_v4(e, pi, &mut v4).unwrap();
    (v3, v4)
}

fn past_turn(e: &Env, pi: i64, hit: bool) -> Env {
    let mut g = e.clone();
    if hit {
        g.step(ATTACK_OFFSET).unwrap();
    }
    g.step(END_TURN).unwrap();
    let healer = hand(&g, HEALER).unwrap();
    g.step(healer).unwrap();
    g.step(EVOLVE_OFFSET).unwrap();
    assert_eq!(g.core.p(1 - pi).health, 20);
    g.step(END_TURN).unwrap();
    assert_eq!(g.decision_player(), pi);
    assert_eq!(g.core.p(pi).follower_leader_attacks_last_turn, i64::from(hit));
    g
}

fn demonstrate(mut e: Env, pi: i64, id: i64, hit: bool) {
    e.step(hand(&e, id).unwrap()).unwrap();
    let second = ATTACK_OFFSET + TARGETS_PER_ATTACKER;
    match id {
        10941110 | 10944110 => assert_eq!(legal(&mut e).contains(&(second as u16)), hit),
        10942110 => {
            e.step(second).unwrap();
            assert_eq!(e.core.p(1 - pi).health, if hit { 18 } else { 19 });
        }
        10943110 => assert_eq!(e.core.p(1 - pi).board.is_empty(), hit),
        10943310 => {
            let b = &e.core.p(1 - pi).board;
            if hit {
                assert!(b.is_empty());
            } else {
                assert_eq!(b[0].as_unit().unwrap().health, 2);
            }
        }
        _ => unreachable!(),
    }
}

#[test]
fn healed_attack_from_a_legal_opening_matters_for_all_five_dragon_cards() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut ids = vec![];
    for card in BANDITS.into_iter().chain([FIGHTER, HEALER, 10001120, 10001130, 10001210, 10002120, 10002210, 10502110]) {
        ids.extend([card; 3]);
    }
    ids.push(10504110);
    let deck = validate_constructed_deck(&ids, 4).unwrap();
    let mut found = [false; 2];
    for seed in [50, 951] {
        let mut e = Env::new(deck.clone(), 4, deck.clone(), 4, seed);
        e.reset(seed).unwrap();
        e.step(CHOICE_OFFSET).unwrap();
        e.step(CHOICE_OFFSET).unwrap();
        while e.core.turn() < 3 {
            e.step(END_TURN).unwrap();
        }
        let pi = e.decision_player();
        e.step(hand(&e, FIGHTER).unwrap()).unwrap();
        while e.core.turn() < 11 {
            e.step(END_TURN).unwrap();
        }
        let mut a = past_turn(&e, pi, false);
        let mut b = past_turn(&e, pi, true);
        found[pi as usize] = true;
        assert_eq!(legal(&mut a), legal(&mut b));
        assert_ne!(public_key(&a, pi), public_key(&b, pi));
        for id in BANDITS {
            demonstrate(a.clone(), pi, id, false);
            demonstrate(b.clone(), pi, id, true);
        }
        let (mut x, mut y) = obs(&mut a, pi);
        let (u, v) = obs(&mut b, pi);
        assert_eq!(x[V3_GLOBAL_EXT_OFF] ^ u[V3_GLOBAL_EXT_OFF], 0x80, "V3");
        assert_eq!(y[V4_GLOBALS_OFF + 31] ^ v[V4_GLOBALS_OFF + 31], 0x80, "V4");
        x[V3_GLOBAL_EXT_OFF] |= 0x80;
        y[V4_GLOBALS_OFF + 31] |= 0x80;
        assert_eq!(x, u);
        assert_eq!(y, v);
        let (no3, no4) = obs(&mut a, 1 - pi);
        let (yes3, yes4) = obs(&mut b, 1 - pi);
        assert_eq!(no3[V3_GLOBAL_EXT_OFF] ^ yes3[V3_GLOBAL_EXT_OFF], 0x40);
        assert_eq!(no4[V4_GLOBALS_OFF + 31] ^ yes4[V4_GLOBALS_OFF + 31], 0x40);
    }
    assert_eq!(found, [true, true]);
}
