#![cfg(feature = "search")]

//! Two printed 0-attack Wards, only one hit by the random -2/-0.
use serde_json::json;
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, ATTACK_OFFSET, END_TURN, EVOLVE_OFFSET, PLAY_OFFSET, TARGETS_PER_ATTACKER};
use swb_core::obs::{encode, encode_v3, OBS_SIZE, OBS_V3_SIZE};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE};
use swb_core::search::live::{build, view};
use swb_core::search::plan::{find_lethal, legal, Stats};

fn position(slot: usize) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut base = build(
        &serde_json::from_value(json!({
            "first":0,"turn":15,
            "me":{"pp":8,"max_pp":8,"turns_started":8,"class_id":6,"evo":1,"super_evo":1,
                  "hand":[10001120,10001120,10361110],"deck":[10061110,10002120,10001110]},
            "opp":{"turns_started":7,"class_id":2,"hp":2,"deck_count":8}
        }))
        .unwrap(),
    )
    .unwrap();
    for _ in 0..3 {
        base.step(PLAY_OFFSET).unwrap();
    }
    (0..64)
        .find_map(|seed| {
            let mut e = base.clone();
            e.core.rng.seed(seed);
            e.step(END_TURN).unwrap();
            e.step(END_TURN).unwrap();
            let u = e.core.p(0).board[slot].as_unit().unwrap();
            (u.stat_modifiers.iter().any(|m| m.attack_delta == -2)).then_some(e)
        })
        .expect("both followers can be picked by the emblem")
}

fn obs(e: &mut Env, pi: i64) -> (Vec<u8>, Vec<u8>) {
    let mut v2 = vec![0; OBS_SIZE];
    let mut v3 = vec![0; OBS_V3_SIZE];
    let mut v4 = vec![0; OBS_V4_SIZE];
    encode(&e.core, pi, &mut v2).unwrap();
    encode_v3(&e.core, pi, &mut v3).unwrap();
    encode_v4(e, pi, &mut v4).unwrap();
    assert_eq!(v2, v3[..OBS_SIZE]);
    (v3, v4)
}

#[test]
fn only_evolving_the_other_ward_deals_two() {
    let (mut a, mut b) = (position(0), position(1));
    assert_eq!(legal(&mut a), legal(&mut b));
    let winner = |mut e: Env| {
        e.step(EVOLVE_OFFSET).unwrap();
        e.step(ATTACK_OFFSET).unwrap();
        e.core.state.winner()
    };
    assert_eq!((winner(a.clone()), winner(b.clone())), (None, Some(0)));
    for pi in [0, 1] {
        let (v3, v4) = obs(&mut a, pi);
        let (w3, w4) = obs(&mut b, pi);
        let diffs = |a: &[u8], b: &[u8]| (0..a.len()).filter(|&i| a[i] != b[i]).collect::<Vec<_>>();
        assert_eq!(diffs(&v3, &w3), [827, 828]);
        let slot = 1652 + 5 * pi as usize;
        assert_eq!(diffs(&v4, &w4), [slot, slot + 1]);
        assert_eq!(v3[827] >> (4 + pi * 2), 2);
        assert_eq!(v4[slot], 2);
    }
}

#[test]
fn repeated_attack_reductions_keep_the_display_at_zero_and_survive_both_views() {
    let mut e = position(0);
    for seed in 0..64 {
        let mut fork = e.clone();
        fork.core.rng.seed(seed);
        fork.step(END_TURN).unwrap();
        fork.step(END_TURN).unwrap();
        let u = fork.core.p(0).board[0].as_unit().unwrap();
        if u.stat_modifiers.iter().map(|m| m.attack_delta).sum::<i64>() != -4 {
            continue;
        }
        assert_eq!(u.attack, 0);
        e = fork;
        break;
    }
    for pi in [0, 1] {
        let (v3, v4) = obs(&mut e, pi);
        assert_eq!((v3[827] >> (4 + 2 * pi)) & 3, 3);
        assert_eq!(v4[1652 + 5 * pi as usize], 4);
    }
    let mut copy = build(&view(&e, 0, 9).unwrap()).unwrap();
    for g in [&mut e, &mut copy] {
        g.step(swb_core::env::SUPER_EVOLVE_OFFSET).unwrap();
        assert_eq!(g.core.p(0).board[0].as_unit().unwrap().attack, 0);
        let (v3, v4) = obs(g, 0);
        assert_eq!(((v3[827] >> 4) & 3, v4[1652]), (1, 1));
    }
}

#[test]
fn two_node_search_skips_the_ineffective_evolution() {
    for slot in 0..=1 {
        let e = position(slot);
        let target = 1 - slot;
        for mut env in [e.clone(), build(&view(&e, 0, 15).unwrap()).unwrap()] {
            let line = find_lethal(&env, 0, 2, None, &mut Stats::default());
            assert_eq!(
                line,
                Some(vec![(EVOLVE_OFFSET + target) as u16, (ATTACK_OFFSET + target * TARGETS_PER_ATTACKER) as u16])
            );
            for action in line.unwrap() {
                env.step(action as usize).unwrap();
            }
            assert_eq!(env.core.state.winner(), Some(0));
        }
    }
}
