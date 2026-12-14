#![cfg(feature = "search")]

//! Same remaining attacks, different limits. The first attack on a
//! follower grants two in total, so a used Dragon cannot attack a third time.
use serde_json::json;
use swb_core::bundle::load_bundle;
use swb_core::env::Env;
use swb_core::obs::{encode, encode_v3, OBS_SIZE, OBS_V3_SIZE};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE, V4_BOARD_OFF, V4_BOARD_STRIDE};
use swb_core::search::live::{build, view};
use swb_core::search::plan::legal;

fn twins(first: usize) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let dragon = json!({"kind":"unit","card":10843110,"atk":6,"hp":2, "barrier":1, "kw":["屏障"]});
    let mut e = build(
        &serde_json::from_value(json!({
            "first":0,"turn":15,
            "me":{"pp":0,"max_pp":8,"turns_started":8,"class_id":4,"deck":[10001110],
                  "board":[dragon,dragon]},
            "opp":{"turns_started":7,"class_id":6,"deck_count":8,
                   "board":[{"kind":"unit","card":10001110,"atk":2,"hp":14}]}
        }))
        .unwrap(),
    )
    .unwrap();
    e.step(first).unwrap();
    e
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
fn which_of_the_two_dragons_has_already_attacked() {
    let mut a = twins(11);
    let mut b = twins(17);
    assert_eq!(legal(&mut a), legal(&mut b));
    let mut later_a = build(&view(&a, 0, 19).unwrap()).unwrap();
    let mut later_b = build(&view(&b, 0, 19).unwrap()).unwrap();
    later_a.step(11).unwrap();
    later_b.step(11).unwrap();
    assert!(!legal(&mut later_a).contains(&10));
    assert!(legal(&mut later_b).contains(&10));
    for pi in [0, 1] {
        let (v3, v4) = obs(&mut a, pi);
        let (w3, w4) = obs(&mut b, pi);
        for (base, width, one, two) in [(104 + 9, 12, &v3, &w3), (V4_BOARD_OFF + 13, V4_BOARD_STRIDE, &v4, &w4)] {
            let diff: Vec<_> = (0..one.len()).filter(|&i| one[i] != two[i]).collect();
            let start = base + pi as usize * 5 * width;
            assert_eq!(diff, vec![start, start + width], "observation length {}", one.len());
        }
    }
}

fn deny_one(card: i64) -> Env {
    use swb_core::env::{EVOLVE_OFFSET, PLAY_OFFSET};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut e = build(
        &serde_json::from_value(json!({
            "turn":15,"first":0,
            "me":{"class_id":(card/10000)%10,"turns_started":8,"pp":8,"max_pp":8,"hp":4,"evo":1,
                  "hand":[card],"deck":[10001110,10001110,10001110]},
            "opp":{"class_id":3,"turns_started":7,"evo":0,"super_evo":0,"deck_count":10,
                  "board":[{"kind":"unit","card":10001110,"atk":1,"hp":1,"attacked":true},
                           {"kind":"unit","card":10001110,"atk":4,"hp":1,"attacked":true}]}
        }))
        .unwrap(),
    )
    .unwrap();
    e.step(PLAY_OFFSET).unwrap();
    if card == 10821120 {
        e.step(EVOLVE_OFFSET).unwrap();
    }
    assert_eq!(e.core.state.pending_choice().unwrap().options.len(), 2);
    e
}

fn check_bans(env: &mut Env, owner: i64, index: usize, unit: u8, leader: u8) {
    for pi in [0, 1] {
        let slot = 5 * ((pi ^ owner) as usize) + index;
        let (compact, full) = obs(env, pi);
        let bits = unit | (leader << 2);
        assert_eq!((compact[110 + slot * 12] >> 1) & 15, bits, "compact seat {pi} slot {slot}");
        assert_eq!(full[1665 + slot], bits, "full seat {pi} slot {slot}");
    }
}

#[test]
fn freezing_the_wrong_exhausted_follower_allows_lethal_next_turn() {
    use swb_core::env::{ATTACK_OFFSET, CHOICE_OFFSET, END_TURN, TARGETS_PER_ATTACKER};
    for card in [10552120, 10821120, 10132320] {
        let mut weak = deny_one(card);
        let mut strong = weak.clone();
        weak.step(CHOICE_OFFSET).unwrap();
        strong.step(CHOICE_OFFSET + 1).unwrap();
        assert_eq!(legal(&mut weak), legal(&mut strong));
        let a = obs(&mut weak, 0).0;
        let b = obs(&mut strong, 0).0;
        let mut loss = weak.clone();
        let mut safe = strong.clone();
        loss.step(END_TURN).unwrap();
        safe.step(END_TURN).unwrap();
        let lethal = (ATTACK_OFFSET + TARGETS_PER_ATTACKER) as u16;
        assert!(legal(&mut loss).contains(&lethal));
        assert!(!legal(&mut safe).contains(&lethal));
        loss.step(lethal as usize).unwrap();
        assert_eq!(loss.core.state.winner(), Some(1));
        let changed: Vec<_> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
        assert_eq!(changed, [170, 182], "card {card}");
        check_bans(&mut weak, 1, 0, 2, 2);
        check_bans(&mut strong, 1, 1, 2, 2);
        check_bans(&mut safe, 1, 1, 1, 1);
        let mut reverse = build(&view(&safe, 1, 77).unwrap()).unwrap();
        check_bans(&mut reverse, 0, 1, 1, 1);
        assert!(!legal(&mut reverse).contains(&lethal));
        safe.step(END_TURN).unwrap();
        check_bans(&mut safe, 1, 1, 0, 0);
    }
}

#[test]
fn restrictions_expire_independently_and_preserve_keyword_bits() {
    use swb_core::kw::Rt;
    use swb_core::state::AttackRestriction::*;
    let mut e = deny_one(10552120);
    e.step(swb_core::env::CHOICE_OFFSET).unwrap();
    let u = e.core.pm(1).board[1].as_unit_mut().unwrap();
    u.permanent_keywords |= Rt::Aura.bit() | Rt::Ward.bit();
    u.add_attack_restriction(CannotAttackLeader, swb_core::state::ModifierLifetime::PERMANENT);
    u.add_attack_restriction(
        CannotAttackUnits,
        swb_core::state::ModifierLifetime::new(swb_core::types::ModifierDuration::UntilEndOfTurn, Some(0)).unwrap(),
    );
    u.add_attack_restriction(
        CannotAttackLeader,
        swb_core::state::ModifierLifetime::new(swb_core::types::ModifierDuration::UntilEndOfOpponentTurn, Some(1)).unwrap(),
    );
    let rt = u.effective_rt();
    check_bans(&mut e, 1, 1, 1, 3);
    let (compact, full) = obs(&mut e, 0);
    let mask = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    assert_eq!(mask(&compact, 181) & 511, rt);
    assert_eq!(mask(&full, V4_BOARD_OFF + 6 * V4_BOARD_STRIDE + 5), rt);
    let mut next = build(&view(&e, 0, 6).unwrap()).unwrap();
    next.step(swb_core::env::END_TURN).unwrap();
    check_bans(&mut next, 1, 1, 0, 3);
}
