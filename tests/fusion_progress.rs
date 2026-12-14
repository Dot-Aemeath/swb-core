#![cfg(feature = "search")]

//! Check distinct-name effects and staged Artifact fusion without using
//! the opponent's private material identities.
use serde_json::json;
use swb_core::bundle::{bundle, load_bundle};
use swb_core::engine::Engine;
use swb_core::env::{Env, END_TURN, PLAY_OFFSET, SUPER_EVOLVE_OFFSET};
use swb_core::obs::{encode_v3, OBS_V3_SIZE};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE};
use swb_core::search::live::{build, view};
use swb_core::search::plan::legal;
use swb_core::state::CardOrigin;

const TREASURE: i64 = 10324110;
const DAGGER: i64 = 90021310;
const CUP: i64 = 90021320;
const ALPHA: i64 = 90073110;
const BETA: i64 = 90073120;
const GAMMA: i64 = 90073130;
const OMEGA: i64 = 90074110;

#[test]
fn the_bundle_fits_the_material_fields() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for (&id, f) in &bundle().fusion_defs {
        if f.transform_results.iter().any(|r| r.min_distinct_material_cards.is_some()) {
            assert!((1..=3).contains(&f.material_filter.card_ids.len()), "uncounted IDs for {id}");
        }
    }
    let tribe = bundle().fusion_for(TREASURE).unwrap().material_filter.tribe_id.unwrap();
    let names =
        bundle().cards.iter().filter(|d| d.tribe_id == tribe).map(|d| &*d.name).collect::<std::collections::BTreeSet<_>>();
    assert!((2..=7).contains(&names.len()), "Treasure name count exceeds compact field");
}

fn obs(e: &mut Env, seat: i64) -> (Vec<u8>, Vec<u8>) {
    let mut a = vec![0; OBS_V3_SIZE];
    let mut b = vec![0; OBS_V4_SIZE];
    encode_v3(&e.core, seat, &mut a).unwrap();
    encode_v4(e, seat, &mut b).unwrap();
    (a, b)
}

fn add(e: &mut Env, cid: i64, public: bool) -> i64 {
    let eid = e.core.state.allocate_entity_id();
    let mut h = Engine::make_hand_card(bundle().card(cid).unwrap(), eid, CardOrigin::Token, None, &[]);
    h.public_known = public;
    let p = e.core.pm(0);
    p.hand.push(h);
    eid
}

fn pick(e: &mut Env, option: &str) {
    e.core.choose(0, option).unwrap();
}

fn use_one(e: &mut Env, mat: i64) {
    pick(e, &format!("hand:{mat}"));
    pick(e, "fusion:confirm");
    e.core.stabilize().unwrap();
}

fn position(source: i64, materials: &[i64], known: bool) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut e = build(
        &serde_json::from_value(json!({
            "turn":15,"first":0,
            "me":{"class_id":if source==TREASURE{2}else{7},"pp":8,"max_pp":8,"turns_started":8,
                "hand":[source],"super_evo":1,"deck":[10001110,10001110,10001110]},
            "opp":{"class_id":2,"hp":2,"deck_count":15,"turns_started":7}
        }))
        .unwrap(),
    )
    .unwrap();
    let f = e.core.p(0).hand[0].entity_id;
    let ids = materials.iter().map(|&m| add(&mut e, m, known)).collect::<Vec<_>>();
    e.core.begin_fusion(f).unwrap();
    for id in ids {
        pick(&mut e, &format!("hand:{id}"));
    }
    pick(&mut e, "fusion:confirm");
    e.core.stabilize().unwrap();
    e
}

fn mark(e: &mut Env, expected: u8) {
    let (a, b) = obs(e, 0);
    assert_eq!(a[37] >> 5, expected, "compact hand");
    assert_eq!(b[1677], expected, "full hand");
}

#[test]
fn two_treasures_do_not_always_deal_two_damage() {
    let mut same = position(TREASURE, &[DAGGER, DAGGER], true);
    let mut diff = position(TREASURE, &[DAGGER, CUP], true);
    assert_eq!(legal(&mut same), legal(&mut diff));
    let (a, b) = obs(&mut same, 0);
    let (x, y) = obs(&mut diff, 0);
    let mut hit1 = same.clone();
    let mut hit2 = diff.clone();
    hit1.step(PLAY_OFFSET).unwrap();
    hit2.step(PLAY_OFFSET).unwrap();
    assert_eq!(hit1.core.p(1).health, 1);
    assert_eq!(hit2.core.state.winner(), Some(0));
    assert!(a != x, "v3 ignores how many names were fused");
    assert!(b != y, "v4 ignores how many names were fused");
    mark(&mut same, 1);
    mark(&mut diff, 2);
    for mut source in [same, diff] {
        let names = obs(&mut source, 0).0[37] >> 5;
        source.core.pm(1).health = 10;
        source.step(PLAY_OFFSET).unwrap();
        for player in [0, 1] {
            let (a, b) = obs(&mut source, player);
            let slot = 5 * player as usize;
            // The opposing view can still have anonymous material
            // references, even though the owner knows both names.
            let visible = if player == 0 {
                names
            } else {
                view(&source, 1, 0).unwrap().opp.fusions[0]
                    .materials
                    .iter()
                    .filter_map(|m| m.card)
                    .collect::<std::collections::HashSet<_>>()
                    .len() as u8
            };
            assert_eq!(a[110 + slot * 12] >> 5, visible, "seat {player}");
            assert_eq!(b[1686 + slot], visible);
        }
        let mut after = build(&view(&source, 0, 3).unwrap()).unwrap();
        after.step(SUPER_EVOLVE_OFFSET).unwrap();
        assert_eq!(after.core.p(1).health, 10 - 2 * i64::from(names));
    }
}

#[test]
fn the_same_beta_can_complete_omega_or_leave_alpha_unchanged() {
    let mut beta = position(ALPHA, &[BETA], true);
    let mut gamma = position(ALPHA, &[GAMMA], true);
    for e in [&mut beta, &mut gamma] {
        e.step(END_TURN).unwrap();
        e.step(END_TURN).unwrap();
    }
    let (a, b) = obs(&mut beta, 0);
    let (x, y) = obs(&mut gamma, 0);
    for (mut e, end) in [(beta.clone(), ALPHA), (gamma.clone(), OMEGA)] {
        let mat = add(&mut e, BETA, true);
        e.core.begin_fusion(e.core.p(0).hand[0].entity_id).unwrap();
        use_one(&mut e, mat);
        assert_eq!(e.core.p(0).hand[0].card_id(), end);
    }
    assert!(a != x && b != y, "the previous material changes the next transformation");
    mark(&mut beta, 1);
    mark(&mut gamma, 2);
}

#[test]
fn a_prior_treasure_and_a_selected_treasure_both_count_as_duplicates() {
    for (old, first, other) in [(CUP, 1, 0), (DAGGER, 0, 1)] {
        let mut e = position(TREASURE, &[old], true);
        e.step(END_TURN).unwrap();
        e.step(END_TURN).unwrap();
        let dagger = add(&mut e, DAGGER, true);
        add(&mut e, DAGGER, true);
        add(&mut e, CUP, true);
        let start = e.core.p(0).hand.len() - 3;
        let f = e.core.p(0).hand[0].entity_id;
        e.core.begin_fusion(f).unwrap();
        for (j, want) in [(0, first), (1, 0)] {
            if j == 1 {
                pick(&mut e, &format!("hand:{dagger}"));
            }
            let (a, b) = obs(&mut e, 0);
            for (i, value) in [(start + 1, want), (start + 2, other)] {
                assert_eq!(a[37 + 8 * i] >> 5, value);
                assert_eq!(b[1677 + i], value);
            }
        }
    }
}

#[test]
fn a_single_public_treasure_is_visible_on_both_sides() {
    let mut e = position(TREASURE, &[DAGGER], true);
    e.step(PLAY_OFFSET).unwrap();
    assert_eq!(view(&e, 1, 3).unwrap().opp.fusions[0].materials[0].card, Some(DAGGER));
    let (a, b) = obs(&mut e, 1);
    assert_eq!(a[110 + 5 * 12] >> 5, 1);
    assert_eq!(b[1686 + 5], 1);
}

#[test]
fn a_copied_subject_does_not_disclose_an_opposing_hidden_material() {
    let mut a = position(TREASURE, &[DAGGER, DAGGER], false);
    let mut b = position(TREASURE, &[DAGGER, CUP], false);
    for e in [&mut a, &mut b] {
        assert!(view(e, 1, 12).unwrap().opp.fusions[0].materials.iter().all(|m| m.card.is_none()));
        let ids = e.core.p(0).hand[0].fused_material_ids.clone();
        e.core
            .summon_follower_to_board(
                1,
                bundle().card(TREASURE).unwrap(),
                "effect_summon",
                swb_core::engine::FollowerEntry {
                    fused_material_ids: &ids,
                    ..swb_core::engine::FollowerEntry::from(CardOrigin::SummonedCopy)
                },
            )
            .unwrap();
        e.core.stabilize().unwrap();
    }
    assert!(obs(&mut a, 1) == obs(&mut b, 1));
    let (a, b) = obs(&mut b, 1);
    assert_eq!(a[110] >> 5, 0);
    assert_eq!(b[1686], 0);
}
