#![cfg(feature = "search")]

//! Compare two states with the same unspent faith but different permanent
//! abilities paid for earlier. Both players can see the difference.
use serde_json::json;
use swb_core::bundle::{bundle, load_bundle};
use swb_core::env::{Env, ATTACK_OFFSET, CHOICE_OFFSET, EVOLVE_OFFSET, MODE_PLAY_OFFSET, PLAY_OFFSET};
use swb_core::obs::{encode_v3, OBS_V3_SIZE};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE};
use swb_core::search::live::{build, view};
use swb_core::search::plan::legal;

const SPEAR: &str = "ancient_heavenspear";
const SWORD: &str = "ancient_eldsword";
const MODES: &str = "sham_nacha_entwining_faith";
fn scenario(kind: &str, stacks: usize) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let (class, hand, hp, ability) = match kind {
        SPEAR => (1, 10001110, 1, "sasanid_evolve_leader_damage"),
        SWORD => (2, 10421110, 4, "yidmetra_enhance_allied_buff"),
        MODES => (5, 10852310, 10, ""),
        _ => unreachable!(),
    };
    let mut faith = json!({"id":kind,"value":2});
    if kind == MODES {
        faith["mode_selection_bonus"] = json!(stacks);
    } else {
        faith["granted_abilities"] = json!(vec![ability; stacks]);
    }
    build(
        &serde_json::from_value(json!({
            "first":0,"turn":17,"me":{"pp":8,"max_pp":9,"turns_started":9,"class_id":class,
                "hand":[hand],"deck":[10001110],"evo":1,"faiths":[faith]},
            "opp":{"turns_started":8,"class_id":4,"hp":hp,"deck_count":12}
        }))
        .unwrap(),
    )
    .unwrap()
}
fn seen(e: &mut Env, pi: i64) -> (Vec<u8>, Vec<u8>) {
    let mut compact = vec![0; OBS_V3_SIZE];
    let mut full = vec![0; OBS_V4_SIZE];
    encode_v3(&e.core, pi, &mut compact).unwrap();
    encode_v4(e, pi, &mut full).unwrap();
    (compact, full)
}
fn compare(kind: &str, then: impl Fn(&mut Env, &mut Env)) {
    let mut a = scenario(kind, 0);
    let mut b = scenario(kind, 1);
    assert_eq!(legal(&mut a), legal(&mut b));
    let pairs = [0, 1].map(|pi| (seen(&mut a, pi), seen(&mut b, pi)));
    then(&mut a, &mut b);
    for (side, ((x, y), (u, v))) in pairs.into_iter().enumerate() {
        assert_ne!(y, v);
        assert!(x != u, "v3 loses the grant of {kind}, perspective {side}");
        assert_eq!(x[290 + side], 1);
        assert_eq!(u[290 + side], 1 | (1 << 3));
        assert_eq!(x[862..886], u[862..886]);
    }
}
#[test]
fn evolving_deals_one_damage_only_with_the_faith_grant() {
    compare(SPEAR, |a, b| {
        for g in [&mut *a, &mut *b] {
            g.step(MODE_PLAY_OFFSET).unwrap();
            g.step(EVOLVE_OFFSET).unwrap();
        }
        assert_eq!(a.core.p(1).health, 1);
        assert_eq!(b.core.state.winner(), Some(0));
    });
}
#[test]
fn an_enhanced_storm_follower_can_deal_three_or_four() {
    compare(SWORD, |a, b| {
        for g in [&mut *a, &mut *b] {
            g.step(MODE_PLAY_OFFSET).unwrap();
            g.step(ATTACK_OFFSET).unwrap();
        }
        assert_eq!(a.core.p(1).health, 1);
        assert_eq!(b.core.state.winner(), Some(0));
    });
}
#[test]
fn journey_can_pick_two_or_three_modes() {
    compare(MODES, |a, b| {
        for g in [&mut *a, &mut *b] {
            g.step(PLAY_OFFSET).unwrap();
            for _ in 0..2 {
                g.step(CHOICE_OFFSET).unwrap();
            }
        }
        assert!(a.core.state.pending_choice().is_none());
        assert!(b.core.state.pending_choice().is_some());
    });
}
#[test]
fn separate_grants_accumulate_and_reload_with_their_owner() {
    for kind in [SPEAR, SWORD, MODES] {
        let mut e = scenario(kind, 2);
        let mut copy = build(&view(&e, 0, 7).unwrap()).unwrap();
        for pi in [0, 1] {
            let pair = seen(&mut e, pi);
            assert_eq!(pair, seen(&mut copy, pi));
            let i = pi as usize;
            let slot = 512 + 24 * i;
            assert_eq!(pair.1[slot + 3] + pair.1[slot + 4], 2);
            assert_eq!(pair.0[290 + i], 1 | (2 << 3));
        }
    }
}
#[test]
fn current_constructed_classes_have_at_most_one_faith_each() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut classes = std::collections::BTreeMap::new();
    for d in bundle().faith_defs.values() {
        let class = bundle().card(d.source_card_id).unwrap().class_id;
        assert_ne!(class, 0, "neutral faith affects every class");
        let prior = classes.entry(class).or_insert(&d.faith_id);
        assert_eq!(*prior, &d.faith_id, "add a per-faith field for class {class}");
    }
    assert!(classes.len() <= 7);
}
