#![cfg(feature = "search")]

//! A fusion shows the subject, number of materials and transform, but
//! the material IDs and the physical hand slots can be different.
use std::collections::{HashMap, HashSet};
use swb_core::bundle::{bundle, load_bundle};
use swb_core::env::{Env, PLAY_OFFSET};
use swb_core::obs::{encode_v3, OBS_V3_SIZE};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE};
use swb_core::search::determinize::{determinize, Belief};
use swb_core::search::hash::public_key;
use swb_core::search::live::{build, view};
use swb_core::search::rng::Rng;

const SEPH: i64 = 10934110;
const FUSER: i64 = 10933110;
const TRUTH: i64 = 10031320;
const MISSILE: i64 = 90031310;
const FILLER: i64 = 10001110;

fn position(ids: &[i64], known: &[usize]) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let info: Vec<_> = (0..ids.len()).map(|i| serde_json::json!({"public_known":known.contains(&i)})).collect();
    build(
        &serde_json::from_value(serde_json::json!({
            "turn":17,"first":0,
            "me":{"class_id":3,"pp":9,"max_pp":9,"turns_started":9,
                "hand":ids,"hand_info":info, "deck":vec![FILLER;12]},
            "opp":{"class_id":1,"turns_started":8,"deck_count":10}
        }))
        .unwrap(),
    )
    .unwrap()
}

fn fuse(e: &mut Env, f: usize, mats: &[usize]) {
    let p = e.core.p(0);
    let f = p.hand[f].entity_id;
    let opts: Vec<_> = mats.iter().map(|&i| format!("hand:{}", p.hand[i].entity_id)).collect();
    e.core.begin_fusion(f).unwrap();
    for action in opts.into_iter().chain(["fusion:confirm".to_string()]) {
        let req = e.core.state.pending_choice().cloned().unwrap();
        e.core.resolve_fusion_choice(&action, req).unwrap();
    }
    e.core.stabilize().unwrap();
}

fn observations(e: &mut Env) -> Vec<u8> {
    let mut buf = vec![0; OBS_V3_SIZE + OBS_V4_SIZE];
    encode_v3(&e.core, 1, &mut buf[..OBS_V3_SIZE]).unwrap();
    encode_v4(e, 1, &mut buf[OBS_V3_SIZE..]).unwrap();
    buf
}

fn sampled(e: &Env, viewer: i64, seed: u64) -> Env {
    let filler = bundle().card(FILLER).unwrap();
    let belief = Belief::Pool(HashMap::from([(3, vec![filler; 40])]));
    determinize(e, viewer, &belief, &mut Rng::new(seed)).unwrap()
}

fn compare(a: &Env, b: &Env) {
    let public = view(a, 1, 0).unwrap();
    assert_eq!(public.opp.known_hand, view(b, 1, 0).unwrap().opp.known_hand);
    assert_eq!(public.opp.fusions, view(b, 1, 0).unwrap().opp.fusions);
    assert_eq!(public, view(b, 1, 0).unwrap());
    assert_eq!(public_key(a, 1), public_key(b, 1));
    assert!(observations(&mut a.clone()) == observations(&mut b.clone()));
    let rebuilt = build(&public).unwrap();
    let own = build(&view(b, 0, 0).unwrap()).unwrap();
    for seed in 0..32 {
        let x = sampled(a, 1, seed);
        assert_eq!(public, view(&x, 1, 0).unwrap());
        let again = sampled(a, 1, !seed);
        for (e, who) in [(b, 1), (&own, 1), (&rebuilt, 0), (&again, 1)] {
            let y = sampled(e, who, seed);
            assert_eq!(view(&x, 0, 0).unwrap().me, view(&y, 1 - who, 0).unwrap().me, "seed {seed}");
        }
    }
}

#[test]
fn fusing_one_of_two_public_spells_cannot_identify_the_sacrifice() {
    for subject in [FUSER, SEPH] {
        let mut a = position(&[subject, TRUTH, MISSILE], &[1, 2]);
        let mut b = a.clone();
        fuse(&mut a, 0, &[1]);
        fuse(&mut b, 0, &[2]);
        assert_ne!(view(&a, 0, 0).unwrap().me.hand, view(&b, 0, 0).unwrap().me.hand);
        compare(&a, &b);
        let mut seen = HashSet::new();
        for seed in 0..64 {
            let w = sampled(&a, 1, seed);
            let p = w.core.p(0);
            let material = p.fusion_materials[0].definition.card_id;
            let mut names = vec![p.hand.iter().find(|h| h.card_id() != subject).unwrap().card_id(), material];
            names.sort_unstable();
            assert_eq!(names, [TRUTH, MISSILE]);
            seen.insert(material);
        }
        assert_eq!(seen.len(), 2);
    }
}

#[test]
fn public_generators_leave_lower_bounds_on_both_spell_counts() {
    let mut base = position(&[10931310, 10833110, SEPH], &[]);
    for _ in 0..2 {
        base.step(PLAY_OFFSET).unwrap();
    }
    assert_eq!(view(&base, 1, 0).unwrap().opp.hand, [TRUTH, TRUTH, TRUTH, MISSILE, MISSILE]);
    let mut a = base.clone();
    let mut b = base;
    fuse(&mut a, 0, &[1]);
    fuse(&mut b, 0, &[5]);
    compare(&a, &b);
    let mut known = view(&a, 1, 0).unwrap().opp.hand;
    known.sort_unstable();
    assert_eq!(known, [TRUTH, TRUTH, SEPH, MISSILE]);
    for seed in 0..48 {
        let w = sampled(&a, 1, seed);
        let p = w.core.p(0);
        let mut whole: Vec<_> =
            p.hand.iter().map(|h| h.card_id()).chain(p.fusion_materials.iter().map(|m| m.definition.card_id)).collect();
        whole.sort_unstable();
        assert_eq!(whole, [TRUTH, TRUTH, TRUTH, SEPH, MISSILE, MISSILE]);
    }
}

#[test]
fn spending_a_public_or_unidentified_card_does_not_locate_the_fuser() {
    let mut a = position(&[TRUTH, FUSER, FILLER], &[0]);
    let mut b = a.clone();
    fuse(&mut a, 1, &[0]);
    fuse(&mut b, 1, &[2]);
    compare(&a, &b);
    let mut seen = HashSet::new();
    for seed in 0..64 {
        let w = sampled(&a, 1, seed);
        let p = w.core.p(0);
        let material = p.fusion_materials[0].definition.card_id;
        assert_eq!(p.hand.iter().filter(|h| h.card_id() == TRUTH).count() + usize::from(material == TRUTH), 1);
        seen.insert(material);
    }
    assert_eq!(seen.len(), 2);
}

#[test]
fn a_visible_subject_is_not_a_hand_position() {
    let mut a = position(&[FILLER, FUSER, FILLER], &[]);
    let mut b = a.clone();
    fuse(&mut a, 1, &[0]);
    fuse(&mut b, 1, &[2]);
    compare(&a, &b);
    let mut positions = HashSet::new();
    for seed in 0..64 {
        let w = sampled(&a, 1, seed);
        let p = w.core.p(0);
        positions.insert(p.hand.iter().position(|h| h.card_id() == FUSER).unwrap());
    }
    assert_eq!(positions.len(), 2);
}

#[test]
fn every_fusion_preserves_the_union_of_shown_cards_across_material_choices() {
    use swb_core::engine::Engine;
    use swb_core::eval::deck_filter_matches;
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut subjects: Vec<_> = bundle().fusion_defs.keys().copied().collect();
    subjects.sort_unstable();
    assert!(subjects.len() >= 13);
    for subject in subjects {
        let form = bundle().fusion_for(subject).unwrap();
        let mut candidates: Vec<_> =
            bundle().cards.iter().filter(|c| deck_filter_matches(&form.material_filter, c)).map(|c| c.card_id).collect();
        candidates.sort_unstable();
        let first = candidates[0];
        let last = *candidates.last().unwrap();
        let original = position(&[subject, first, last, first], &[0, 1, 2, 3]);
        let mut expected = vec![first, last, first];
        expected.sort_unstable();
        let mut by_result = HashMap::new();
        for choices in [vec![1], vec![2], vec![3], vec![1, 2], vec![2, 1], vec![3, 1], vec![1, 3]] {
            let mut e = original.clone();
            fuse(&mut e, 0, &choices);
            let result = e.core.p(0).hand[0].card_id();
            let public = view(&e, 1, 0).unwrap();
            if let Some(other) = by_result.get(&(choices.len(), result)) {
                assert_eq!(&public, other, "{subject} {choices:?} -> {result}");
            } else {
                by_result.insert((choices.len(), result), public.clone());
            }
            let rebuilt = build(&public).unwrap();
            for seed in 0..8 {
                let w = sampled(&rebuilt, 0, seed);
                let p = w.core.p(1);
                let mut actual: Vec<_> =
                    p.hand.iter().filter(|h| h.fused_material_ids.is_empty()).map(|h| h.card_id()).collect();
                let used: Vec<_> = p.fusion_materials.iter().map(|m| m.definition).collect();
                actual.extend(used.iter().map(|c| c.card_id));
                actual.sort_unstable();
                assert_eq!(actual, expected, "{subject} {choices:?} seed {seed}");
                assert_eq!(Engine::fusion_transform_result(form, &used).map_or(subject, |r| r.card_id), result);
                assert_eq!(view(&w, 0, 0).unwrap(), public, "{subject} {choices:?} remapped after sampling");
            }
        }
    }
}

#[test]
fn a_second_sacrifice_must_not_reuse_a_previously_consumed_token() {
    let mut a = position(&[FUSER, SEPH, MISSILE, TRUTH, FILLER], &[0, 1, 2, 3, 4]);
    let mut b = a.clone();
    fuse(&mut a, 0, &[2]);
    fuse(&mut b, 0, &[3]);
    fuse(&mut a, 1, &[2]);
    fuse(&mut b, 1, &[2]);
    compare(&a, &b);
    let mut expected = vec![FUSER, SEPH, MISSILE, TRUTH, FILLER];
    expected.sort_unstable();
    for seed in 0..16 {
        let world = sampled(&a, 1, seed);
        let p = world.core.p(0);
        let mut all: Vec<_> =
            p.hand.iter().map(|h| h.card_id()).chain(p.fusion_materials.iter().map(|m| m.definition.card_id)).collect();
        all.sort_unstable();
        assert_eq!(all, expected, "seed {seed}");
    }
}

#[test]
fn the_known_and_drawn_versions_of_the_same_unfused_subject_are_indistinguishable() {
    let mut a = position(&[11074110, 90001210, 11074110], &[0, 1]);
    let mut b = a.clone();
    fuse(&mut a, 0, &[1]);
    fuse(&mut b, 2, &[1]);
    compare(&a, &b);
}

#[test]
fn a_non_eligible_public_follower_cannot_become_an_amulet_material() {
    let mut a = position(&[11072310, 90001210, FILLER, 10001210], &[1, 2, 3]);
    let mut b = a.clone();
    fuse(&mut a, 0, &[1]);
    fuse(&mut b, 0, &[3]);
    compare(&a, &b);
    for seed in 0..32 {
        let w = sampled(&a, 1, seed);
        let p = w.core.p(0);
        assert!(p.hand.iter().any(|h| h.card_id() == FILLER && h.public_known));
        let mut amulets: Vec<_> = p
            .hand
            .iter()
            .filter(|h| h.definition.is_amulet)
            .map(|h| h.card_id())
            .chain(p.fusion_materials.iter().map(|m| m.definition.card_id))
            .collect();
        amulets.sort_unstable();
        assert_eq!(amulets, [10001210, 90001210]);
    }
}
