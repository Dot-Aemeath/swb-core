#![cfg(feature = "search")]

//! Two legal histories with the same card names and stats can have different hand abilities.
use serde_json::json;
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, ATTACK_OFFSET, CHOICE_OFFSET, END_TURN, PLAY_OFFSET, SUPER_EVOLVE_OFFSET};
use swb_core::obs::{encode, encode_v3, OBS_SIZE, OBS_V3_SIZE};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE};
use swb_core::search::determinize::{determinize, Belief};
use swb_core::search::hash::public_key;
use swb_core::search::live::{build, view};
use swb_core::search::plan::legal;
use swb_core::search::rng::Rng;
use swb_core::state::HandCard;

fn game(hand: &[i64], seed: u64) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    build(
        &serde_json::from_value(json!({
            "first":0,"seed":seed,
            "me":{"pp":8,"max_pp":8,"turns_started":8,"class_id":7,"hand":hand,"deck":vec![10001110;8]},
            "opp":{"turns_started":7,"class_id":6,"super_evo":2,"deck_count":8,
                "board":[{"kind":"unit","card":10061130,"atk":2,"hp":4,"max_hp":4}]}
        }))
        .unwrap(),
    )
    .unwrap()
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

fn check(e: &mut Env, expected: &[u8]) {
    let (a, b) = obs(e, 0);
    let mut slots = [0; 9];
    slots[..expected.len()].copy_from_slice(expected);
    assert_eq!(a[886..895], slots, "public v3");
    assert_eq!(b[83..92], slots, "public v4");
    let mut copy = build(&view(e, 0, 17).unwrap()).unwrap();
    let (x, y) = obs(&mut copy, 0);
    assert_eq!(x[886..895], slots);
    assert_eq!(y[83..92], slots);
}

fn compare(a: &mut Env, b: &mut Env, expected: &[usize]) {
    assert_eq!(legal(a), legal(b));
    // No extra information from the opponent's hand in either encoder.
    assert_eq!(obs(a, 1), obs(b, 1));
    let (v3, v4) = obs(a, 0);
    let (w3, w4) = obs(b, 0);
    for (base, one, two) in [(886, &v3, &w3), (83, &v4, &w4)] {
        let diff: Vec<_> = (0..one.len()).filter(|&i| one[i] != two[i]).collect();
        assert_eq!(diff, expected.iter().map(|i| base + i).collect::<Vec<_>>());
    }
}

#[test]
fn same_puppet_with_ward_or_bane_changes_the_trade() {
    let make = |seed| {
        let mut e = game(&[11071310], seed);
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.p(0).hand[0].card_id(), 90071120);
        e
    };
    let (mut ward, mut bane) = (make(0), make(1));
    assert!(ward.core.p(0).hand[0].has_keyword("守护"));
    assert!(bane.core.p(0).hand[0].has_keyword("必杀"));
    for (mut env, left) in [(ward.clone(), 1), (bane.clone(), 0)] {
        env.step(PLAY_OFFSET).unwrap();
        env.step(ATTACK_OFFSET + 1).unwrap();
        assert_eq!(env.core.p(1).board.len(), left);
    }
    compare(&mut ward, &mut bane, &[0]);
    check(&mut ward, &[4]);
    check(&mut bane, &[8]);
}

#[test]
fn flight_chooses_one_of_two_equal_artifacts() {
    let mut a = game(&[10272310, 90071130, 90071130], 0);
    a.step(PLAY_OFFSET).unwrap();
    let mut b = a.clone();
    a.step(CHOICE_OFFSET).unwrap();
    b.step(CHOICE_OFFSET + 1).unwrap();
    for (mut env, can_rush) in [(a.clone(), true), (b.clone(), false)] {
        env.step(PLAY_OFFSET).unwrap();
        assert_eq!(legal(&mut env).contains(&((ATTACK_OFFSET + 1) as u16)), can_rush);
    }
    compare(&mut a, &mut b, &[0, 1]);
    check(&mut a, &[34, 0]);
    check(&mut b, &[0, 34]);
}

#[test]
fn repeated_grants_survive_slot_shifts() {
    let mut e = game(&[10272310, 10272310, 90071130, 90071130], 0);
    for a in [PLAY_OFFSET, CHOICE_OFFSET, PLAY_OFFSET, CHOICE_OFFSET] {
        e.step(a).unwrap();
    }
    check(&mut e, &[66, 0]);
    e.step(PLAY_OFFSET).unwrap();
    check(&mut e, &[0, 0]);
    e.step(ATTACK_OFFSET + 1).unwrap();
    assert_eq!(e.core.p(0).hand.len(), 4);
}

#[test]
fn grants_only_report_new_keywords_not_printed_ones() {
    let mut e = game(&[10302110, 10303110], 0);
    check(&mut e, &[0, 0]);
    e.step(END_TURN).unwrap();
    e.step(SUPER_EVOLVE_OFFSET).unwrap();
    e.step(END_TURN).unwrap();
    e.step(PLAY_OFFSET).unwrap();
    check(&mut e, &[1, 0]);
    e.step(PLAY_OFFSET).unwrap();
    assert!(legal(&mut e).contains(&((ATTACK_OFFSET + 6) as u16)));
}

#[test]
fn the_generated_bandit_has_no_last_words() {
    let mut e = game(&[10941110, 10941110], 0);
    e.step(PLAY_OFFSET).unwrap();
    e.step(END_TURN).unwrap();
    e.step(ATTACK_OFFSET + 1).unwrap();
    e.step(END_TURN).unwrap();
    assert_eq!(e.core.p(0).hand[1].card_id(), 10941110);
    assert!(e.core.p(0).hand[1].last_words_removed);
    check(&mut e, &[0, 16, 0]);
}

fn sample(e: &Env, viewer: i64, seed: u64) -> Env {
    determinize(e, viewer, &Belief::Pool(Default::default()), &mut Rng::new(seed)).unwrap()
}

fn compare_known(e: &Env, slot: usize, check: impl Fn(&HandCard)) {
    let me = build(&view(e, 0, 44).unwrap()).unwrap();
    let other = build(&view(e, 1, 44).unwrap()).unwrap();
    for (env, pi) in [(e, 0), (&me, 0), (&other, 1)] {
        check(&env.core.p(pi).hand[slot]);
        for seed in 0..4 {
            let w = sample(env, 1 - pi, seed);
            check(&w.core.p(pi).hand[slot]);
        }
    }
}

#[test]
fn known_generated_follower_keeps_its_guaranteed_grant() {
    for (card, rally, setup, kw) in
        [(10722310, 0, 0, "突进"), (10722310, 10, 0, "突进"), (10912110, 0, 3, "必杀"), (11013310, 0, 2, "疾驰")]
    {
        let mut hand = vec![90011110; setup];
        hand.push(card);
        let mut e = game(&hand, 0);
        e.core.pm(0).cooperation = rally;
        for _ in 0..=setup {
            e.step(PLAY_OFFSET).unwrap();
        }
        assert_eq!(e.core.p(0).hand.len(), if rally >= 10 { 2 } else { 1 });
        for i in 0..e.core.p(0).hand.len() {
            compare_known(&e, i, |h| assert!(h.public_known && h.has_keyword(kw), "{card} {kw}"));
        }
    }
}

#[test]
fn known_generated_follower_without_a_grant_stays_plain() {
    for (card, kw) in [(10912110, "必杀"), (11013310, "疾驰")] {
        let mut e = game(&[card], 0);
        e.step(PLAY_OFFSET).unwrap();
        compare_known(&e, 0, |h| assert!(h.public_known && !h.has_keyword(kw), "{card} {kw}"));
    }
}

#[test]
fn publicly_spent_last_words_do_not_reappear_in_a_world() {
    let mut e = game(&[10941110], 0);
    e.step(PLAY_OFFSET).unwrap();
    e.step(END_TURN).unwrap();
    e.step(ATTACK_OFFSET + 1).unwrap();
    compare_known(&e, 0, |h| assert!(h.public_known && h.last_words_removed));
}

#[test]
fn a_known_steelclad_can_trade_after_the_search_handoff() {
    let mut e = game(&[10722310], 0);
    e.step(PLAY_OFFSET).unwrap();
    e.step(END_TURN).unwrap();
    let v = build(&view(&e, 1, 17).unwrap()).unwrap();
    for mut w in [e.clone(), sample(&e, 1, 89), v.clone(), sample(&v, 0, 89)] {
        w.step(END_TURN).unwrap();
        w.step(PLAY_OFFSET).unwrap();
        assert!(legal(&mut w).contains(&((ATTACK_OFFSET + 1) as u16)));
    }
}

#[test]
fn two_unknown_random_results_generate_the_same_valid_worlds() {
    let make = |seed| {
        let mut e = game(&[11071310], seed);
        e.step(PLAY_OFFSET).unwrap();
        e
    };
    let (a, b) = (make(0), make(1));
    let outcome = |h: &HandCard| (h.has_keyword("守护"), h.has_keyword("必杀"));
    assert_ne!(outcome(&a.core.p(0).hand[0]), outcome(&b.core.p(0).hand[0]));
    assert_eq!(public_key(&a, 1), public_key(&b, 1));
    assert_eq!(view(&a, 1, 7).unwrap(), view(&b, 1, 7).unwrap());
    let mut seen = [false; 2];
    let restored = build(&view(&a, 1, 7).unwrap()).unwrap();
    for seed in 0..64 {
        let x = outcome(&sample(&a, 1, seed).core.p(0).hand[0]);
        assert_ne!(x.0, x.1, "exactly one of Ward and Bane");
        assert_eq!(x, outcome(&sample(&b, 1, seed).core.p(0).hand[0]));
        assert_eq!(x, outcome(&sample(&restored, 0, seed).core.p(1).hand[0]));
        seen[usize::from(x.0)] = true;
    }
    assert_eq!(seen, [true, true]);
    for owner in [&a, &b] {
        let me = build(&view(owner, 0, 7).unwrap()).unwrap();
        assert_eq!(outcome(&me.core.p(0).hand[0]), outcome(&owner.core.p(0).hand[0]));
    }
}

#[test]
fn private_targeting_of_known_cards_is_not_an_opponent_observation() {
    let mut a = game(&[10272310, 90071130, 90071130], 0);
    for h in &mut a.core.pm(0).hand[1..] {
        h.public_known = true;
    }
    a.step(PLAY_OFFSET).unwrap();
    let mut b = a.clone();
    a.step(CHOICE_OFFSET).unwrap();
    b.step(CHOICE_OFFSET + 1).unwrap();
    assert_eq!(view(&a, 1, 7).unwrap(), view(&b, 1, 7).unwrap());
    assert_eq!(public_key(&a, 1), public_key(&b, 1));
    for seed in 0..8 {
        let x = sample(&a, 1, seed);
        let y = sample(&b, 1, seed);
        assert_eq!(view(&x, 0, 7).unwrap(), view(&y, 0, 7).unwrap());
    }
}

#[test]
fn opponent_super_evolution_proves_the_grant_only_for_already_known_cards() {
    let mut e = game(&[10302110, 10303110, 10303110], 0);
    for h in &mut e.core.pm(0).hand[..2] {
        h.public_known = true;
    }
    e.step(END_TURN).unwrap();
    e.step(SUPER_EVOLVE_OFFSET).unwrap();
    compare_known(&e, 0, |h| assert!(h.has_keyword("必杀")));
    compare_known(&e, 1, |h| assert!(h.has_keyword("疾驰")));
    assert!(e.core.p(0).hand[2].has_keyword("疾驰"));
    assert!(e.core.p(0).hand[2].public_runtime.is_none());
    assert_eq!(view(&e, 1, 7).unwrap().opp.known_runtime.len(), 2);
}

#[test]
fn public_grant_affects_search_but_a_private_addition_does_not() {
    let mut e = game(&[10722310], 0);
    e.step(PLAY_OFFSET).unwrap();
    let key = public_key(&e, 1);
    let other = view(&e, 1, 2).unwrap();
    let mut untracked = e.clone();
    untracked.core.pm(0).hand[0].public_runtime = None;
    assert_ne!(key, public_key(&untracked, 1));
    assert_ne!(other, view(&untracked, 1, 2).unwrap());
    let mut bad = other.clone();
    bad.opp.known_runtime[0].one_of_kw = vec!["疾驰".into()];
    assert!(build(&bad).is_err());
    bad.opp.known_runtime[0].one_of_kw = vec!["必杀".into(), "毁灭".into()];
    assert!(build(&bad).is_err());
    e.core.pm(0).hand[0].add_keyword(swb_core::kw::Rt::Bane, swb_core::state::ModifierLifetime::PERMANENT);
    assert_eq!(key, public_key(&e, 1));
    assert_eq!(other, view(&e, 1, 2).unwrap());
    assert!(!sample(&e, 1, 33).core.p(0).hand[0].has_keyword("必杀"));
}
