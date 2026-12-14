#![cfg(feature = "search")]

//! What the opponent learns from a fusion.
//! The resulting artifact is visible. Public tokens stay known and a
//! face-down copy must fit the result without disclosing its identity.
//! The fusing card is public from then on; hidden materials are redrawn by
//! determinization and do not count as revealed.

use std::collections::HashMap;

use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::engine::{Engine, GameConfig};
use swb_core::env::Env;
use swb_core::search::determinize::{determinize, revealed, Belief};
use swb_core::search::live;
use swb_core::search::rng::Rng;
use swb_core::state::CardOrigin;

#[test]
fn broken_visible_material_is_reported_without_unwinding() {
    use swb_core::engine::EngineError;
    let mut e = env();
    let subject = to_hand(&mut e, FUTURE_CORE, CardOrigin::Token);
    let mat = to_hand(&mut e, PAST_CORE, CardOrigin::Token);
    fuse(&mut e, subject, &[mat]);
    let bad = -777;
    e.core.pm(0).hand.iter_mut().find(|h| h.entity_id == subject).unwrap().fused_material_ids.push(bad);

    for public in [false, true] {
        swb_core::state::hist_mut(&mut e.core.pm(0).fusion_materials)[0].public_known = public;
        for viewer in [0, 1] {
            assert!(matches!(live::view(&e, viewer, 1), Err(EngineError::Internal(s)) if s.contains("-777")));
            for belief in [Belief::Pool(HashMap::new()), Belief::Oracle, Belief::Cheat] {
                let result = determinize(&e, viewer, &belief, &mut Rng::new(9));
                assert!(matches!(result, Err(EngineError::Internal(s)) if s.contains("-777")));
            }
        }
    }
    assert!(matches!(e.core.fusion_material_records(9, &[bad]), Err(EngineError::Illegal(_))));
    assert!(matches!(live::view(&e, i64::MIN, 1), Err(EngineError::Illegal(_))));
    assert!(matches!(determinize(&e, i64::MIN, &Belief::Cheat, &mut Rng::new(9)), Err(EngineError::Illegal(_))));
}

#[test]
fn a_hidden_subject_cannot_reveal_a_private_material_reference() {
    let mut clean = env();
    let subject = to_hand(&mut clean, FUTURE_CORE, CardOrigin::Token);
    clean.core.pm(0).hand.iter_mut().find(|h| h.entity_id == subject).unwrap().public_known = false;
    let mut dirty = clean.clone();
    dirty.core.pm(0).hand.iter_mut().find(|h| h.entity_id == subject).unwrap().fused_material_ids.push(-777);
    let projected = |e: &Env| serde_json::to_value(live::view(e, 1, 1).unwrap()).unwrap();
    let sample = |e: &Env| determinize(e, 1, &Belief::Pool(HashMap::new()), &mut Rng::new(9)).unwrap();
    assert_eq!(projected(&clean), projected(&dirty));
    assert_eq!(projected(&sample(&clean)), projected(&sample(&dirty)));
    assert!(live::view(&dirty, 0, 1).is_err());
}

const FUSER: i64 = 10933110; // 陶醉的才女: fuses any card
const MAT_A: i64 = 10032120; // 魔焰毁灭者
const MAT_B: i64 = 10032310; // 魔爆
const KEEP: i64 = 10031110; // 闪光魔法剑士 (deck filler)
const FUTURE_CORE: i64 = 90071210; // 未来核心: fuses artifact amulets, becomes 攻击创造物
const PAST_CORE: i64 = 90071220; // 过往核心
const ATTACK_ARTIFACT: i64 = 90072110; // 攻击创造物
const MAMMOTH: i64 = 10002120;

fn card(id: i64) -> Card {
    bundle().card(id).unwrap()
}

fn env() -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut deck_a = vec![card(FUSER), card(MAT_A), card(MAT_B)];
    deck_a.resize(40, card(KEEP));
    let deck_b = vec![card(MAMMOTH); 40];
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut core = Engine::new(deck_a.clone(), deck_b.clone(), 3, 0, 11, cfg);
    core.reset(Some(11)).unwrap();
    let mut env = Env::new(deck_a, 3, deck_b, 0, 11);
    env.core = core;
    env
}

/// Entity id of `card_id` in player 0's hand, drawing it from the deck if needed.
fn to_hand(env: &mut Env, card_id: i64, origin: CardOrigin) -> i64 {
    if origin == CardOrigin::Deck {
        if let Some(h) = env.core.p(0).hand.iter().find(|h| h.definition.card_id == card_id) {
            return h.entity_id;
        }
        let p = env.core.pm(0);
        let di = p.deck.iter().position(|d| d.card.card_id == card_id).expect("card in deck");
        p.deck.remove(di);
    }
    let eid = env.core.state.allocate_entity_id();
    let mut h = Engine::make_hand_card(card(card_id), eid, origin, None, &[]);
    // Tokens enter hand through ADD_CARD, which shows them to the opponent.
    h.public_known = origin != CardOrigin::Deck;
    let p = env.core.pm(0);
    p.hand.push(h);
    eid
}

fn fuse(env: &mut Env, fuser: i64, mats: &[i64]) {
    env.core.begin_fusion(fuser).unwrap();
    let opts = mats.iter().map(|m| format!("hand:{m}")).chain(["fusion:confirm".to_string()]);
    for opt in opts {
        let req = env.core.state.pending_choice().cloned().expect("fusion choice pending");
        env.core.resolve_fusion_choice(&opt, req).unwrap();
    }
}

#[test]
fn a_stale_fusion_request_cannot_undo_a_later_selection() {
    let mut e = env();
    let fuser = to_hand(&mut e, 10324110, CardOrigin::Generated);
    let material = to_hand(&mut e, 90021310, CardOrigin::Token);
    e.core.begin_fusion(fuser).unwrap();
    let old = e.core.state.pending_choice().cloned().unwrap();
    e.core.choose(0, &format!("hand:{material}")).unwrap();
    let current = e.core.state.pending_choice().cloned().unwrap();
    assert_ne!(old.request_id, current.request_id);
    assert!(e.core.resolve_fusion_choice("fusion:cancel", old).is_err());
    assert_eq!(e.core.state.pending_choice(), Some(&current));
    e.core.choose(0, "fusion:cancel").unwrap();
    assert!(e.core.state.pending_choice().is_none());
    assert!(e.core.p(0).hand.iter().any(|h| h.entity_id == material));
}

#[test]
fn fusion_revalidates_all_materials_before_consuming_the_first() {
    let mut e = env();
    let fuser = to_hand(&mut e, 10324110, CardOrigin::Generated);
    let first = to_hand(&mut e, 90021310, CardOrigin::Token);
    let second = to_hand(&mut e, 90021320, CardOrigin::Token);
    e.core.begin_fusion(fuser).unwrap();
    for id in [first, second] {
        e.core.choose(0, &format!("hand:{id}")).unwrap();
    }
    // Simulate an interrupted editor that invalidated the last selected ID.
    let p = e.core.pm(0);
    let idx = p.hand.iter().position(|h| h.entity_id == second).unwrap();
    p.hand.remove(idx);
    let before = swb_core::fingerprint::replay_fingerprint(&e);
    assert!(e.core.choose(0, "fusion:confirm").is_err());
    assert_eq!(before, swb_core::fingerprint::replay_fingerprint(&e));
    assert!(e.core.p(0).hand.iter().any(|h| h.entity_id == first));
}

fn pool_belief() -> Belief {
    let pool: Vec<Card> =
        bundle().cards.iter().filter(|c| c.class_id == 3 && c.is_collectible).flat_map(|c| [c, c, c]).collect();
    Belief::Pool(HashMap::from([(3, pool)]))
}

fn reload(e: &Env) -> Env {
    let data = serde_json::to_string(&live::view(e, 0, 11).unwrap()).unwrap();
    live::build(&serde_json::from_str(&data).unwrap()).unwrap()
}

fn play_fused(e: &mut Env, cid: i64) {
    let idx = e.core.p(0).hand.iter().position(|h| h.card_id() == cid).unwrap();
    e.core.pm(0).mana = 10;
    e.core
        .apply(&swb_core::state::Command::PlayCard { player_index: 0, hand_index: idx as i64, mode_id: "normal".into() })
        .unwrap();
}

#[test]
fn a_fused_garden_guidance_still_draws_two_after_reload() {
    let mut e = env();
    let garden = to_hand(&mut e, 10213310, CardOrigin::Generated);
    let fairy = to_hand(&mut e, 90011110, CardOrigin::Token);
    fuse(&mut e, garden, &[fairy]);
    let copy = reload(&e);
    for mut g in [e, copy] {
        let before = g.core.p(0).deck.len();
        play_fused(&mut g, 10213310);
        assert_eq!(g.core.p(0).deck.len(), before - 2);
    }
}

#[test]
fn treasure_names_survive_reloading_before_play_and_before_super_evolution() {
    let mut e = env();
    let fuser = to_hand(&mut e, 10324110, CardOrigin::Generated);
    let mats = [90021310, 90021320, 90021310].map(|cid| to_hand(&mut e, cid, CardOrigin::Token));
    fuse(&mut e, fuser, &mats);
    e.core.pm(0).turns_started = 8;
    e.core.pm(0).super_evolution_points = 1;
    let mut hand = reload(&e);
    for g in [&mut e, &mut hand] {
        play_fused(g, 10324110);
        assert_eq!(g.core.p(1).health, 18);
    }
    let board = reload(&e);
    for mut g in [e, hand, board] {
        let id = g.core.p(0).board[0].entity_id();
        g.core.apply(&swb_core::state::Command::SuperEvolve { player_index: 0, unit_id: id }).unwrap();
        assert_eq!(g.core.p(1).health, 16);
    }
}

#[test]
fn only_the_confirmed_amount_survives_in_the_opponents_view_of_a_secret_fusion() {
    let mut e = env();
    let f = to_hand(&mut e, FUSER, CardOrigin::Deck);
    let m = to_hand(&mut e, MAT_A, CardOrigin::Deck);
    fuse(&mut e, f, &[m]);
    let mut alt = e.clone();
    swb_core::state::hist_mut(&mut alt.core.pm(0).fusion_materials)[0].definition = card(MAT_B);
    assert_eq!(live::view(&e, 1, 17).unwrap(), live::view(&alt, 1, 17).unwrap());
    assert_eq!(swb_core::search::hash::public_key(&e, 1), swb_core::search::hash::public_key(&alt, 1));
    assert_ne!(swb_core::search::hash::public_key(&e, 0), swb_core::search::hash::public_key(&alt, 0));
    let opp = live::view(&e, 1, 17).unwrap();
    let restored = live::build(&opp).unwrap();
    let card = restored.core.p(1).hand.iter().find(|h| h.card_id() == FUSER).unwrap();
    assert_eq!(card.fused_material_ids.len(), 1);
    assert_eq!(card.fusion_used_turn, Some(restored.core.turn()));
    assert_eq!(live::view(&restored, 0, 17).unwrap().opp.known_hand, opp.opp.known_hand);
}

#[test]
fn a_departed_fusion_subject_still_consumes_exactly_one_compatible_material() {
    let mut e = env();
    let garden = to_hand(&mut e, 10213310, CardOrigin::Generated);
    let elf = to_hand(&mut e, 10111110, CardOrigin::Generated);
    let idx = e.core.find_hand_card(0, elf).unwrap();
    e.core.pm(0).hand[idx].origin = CardOrigin::Deck;
    e.core.pm(0).hand[idx].public_known = false;
    fuse(&mut e, garden, &[elf]);
    play_fused(&mut e, 10213310);
    e.core.stabilize().unwrap();
    let spec = live::view(&e, 1, 11).unwrap();
    assert!(spec.opp.fusions.is_empty());
    let other = live::build(&spec).unwrap();
    assert_eq!(other.core.p(1).fusion_materials.len(), 1);
    assert_eq!(spec, live::view(&other, 0, 11).unwrap());
    let mut alt = e.clone();
    swb_core::state::hist_mut(&mut alt.core.pm(0).fusion_materials)[0].definition = card(10011130);
    assert_eq!(live::view(&alt, 1, 11).unwrap(), spec);
    let belief = pool_belief();
    for seed in 0..8 {
        let x = determinize(&e, 1, &belief, &mut Rng::new(seed)).unwrap();
        let y = determinize(&other, 0, &belief, &mut Rng::new(seed)).unwrap();
        let (a, b) = (live::view(&x, 0, 0).unwrap().me, live::view(&y, 1, 0).unwrap().me);
        assert_eq!((a.hand, a.deck), (b.hand, b.deck));
        assert_eq!(x.core.p(0).fusion_materials[0].definition, y.core.p(1).fusion_materials[0].definition);
    }
}

#[test]
fn copied_fusion_does_not_turn_the_other_players_secret_material_into_a_known_card() {
    let mut e = env();
    let f = to_hand(&mut e, FUSER, CardOrigin::Deck);
    let m = to_hand(&mut e, MAT_A, CardOrigin::Deck);
    fuse(&mut e, f, &[m]);
    e.core.pm(0).hand.retain(|h| h.entity_id == f);
    e.core.apply(&swb_core::state::Command::EndTurn { player_index: 0 }).unwrap();
    let p = e.core.pm(1);
    p.hand[0] = Engine::make_hand_card(card(10802310), p.hand[0].entity_id, CardOrigin::Deck, None, &[]);
    p.max_mana = 10;
    p.mana = 10;
    e.core.play_card(0, "normal").unwrap();
    e.core.stabilize().unwrap();
    for played in [false, true] {
        if played {
            let slot = e.core.p(1).hand.iter().position(|h| h.card_id() == FUSER).unwrap();
            e.core.play_card(slot as i64, "normal").unwrap();
            e.core.stabilize().unwrap();
        }
        let v = live::view(&e, 1, 10).unwrap();
        assert_eq!(v.me.fusions[0].materials[0].card, None);
        let copy = live::build(&v).unwrap();
        assert_eq!(v.me.fusions, live::view(&copy, 0, 10).unwrap().me.fusions);
        assert_eq!(copy.core.p(1).fusion_materials.len(), 1, "the copy references the original sacrifice");
        assert!(copy.core.p(0).fusion_materials.is_empty());
        if played {
            let other = live::view(&e, 0, 11).unwrap();
            assert_eq!(other.opp.fusions[0].materials[0].card, Some(MAT_A));
            assert_eq!(other.opp.fusions, live::view(&live::build(&other).unwrap(), 0, 11).unwrap().opp.fusions);
        }
    }
}

#[test]
fn a_forced_face_down_copy_of_a_fused_garden_draws_two_in_search_too() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut e = live::build(
        &serde_json::from_value(serde_json::json!({
            "turn":11,"first":0,
            "me":{"class_id":1,"turns_started":6,"hand":[10213310,10111110],"deck":[KEEP,KEEP]},
            "opp":{"class_id":1,"turns_started":5,"hand":[10912120],"max_pp":5,"deck_count":30}
        }))
        .unwrap(),
    )
    .unwrap();
    let (garden, elf) = (e.core.p(0).hand[0].entity_id, e.core.p(0).hand[1].entity_id);
    fuse(&mut e, garden, &[elf]);
    e.core.apply(&swb_core::state::Command::EndTurn { player_index: 0 }).unwrap();
    e.core.play_card(0, "normal").unwrap();
    e.core.stabilize().unwrap();
    assert_eq!(e.core.p(1).hand.last().unwrap().card_id(), 10213310);
    let belief = Belief::Pool(HashMap::from([(1, vec![card(MAMMOTH); 40])]));
    let sample = |g: &Env| determinize(g, 0, &belief, &mut Rng::new(9)).unwrap();
    let mut bad = live::view(&e, 0, 11).unwrap();
    assert_eq!(bad.opp.copy_constraints[0].candidate_runtime[0].fusion_used_turn, None);
    let refs = &mut bad.opp.copy_constraints[0].candidate_runtime[0].material_refs;
    assert_eq!(*refs, vec![(false, 1)]);
    refs.push((false, 1));
    assert!(live::build(&bad).is_err());
    bad.opp.copy_constraints[0].candidate_runtime[0].material_refs = vec![(false, 2)];
    assert!(live::build(&bad).is_err());
    let world = sample(&e);
    for mut g in [e.clone(), world.clone(), sample(&reload(&e)), sample(&world)] {
        let p = g.core.p(1);
        let slot = p.hand.len() - 1;
        let h = &p.hand[slot];
        assert_eq!(h.card_id(), 10213310);
        let refs = h.fused_material_ids.clone();
        assert_eq!(g.core.p(0).fusion_materials.len(), 1);
        assert!(p.fusion_materials.is_empty());
        let before = p.deck.len();
        if g.core.state.active_player() == 0 {
            g.core.apply(&swb_core::state::Command::EndTurn { player_index: 0 }).unwrap();
            assert_eq!(g.core.p(1).deck.len(), before - 1);
        }
        let before = g.core.p(1).deck.len();
        g.core.pm(1).mana = 10;
        g.core.play_card(slot as i64, "normal").unwrap();
        g.core.stabilize().unwrap();
        assert_eq!(g.core.p(1).deck.len(), before - 2);
        assert_eq!(refs, g.core.p(0).hand[0].fused_material_ids);
    }
}

fn hidden_material(owner_class: i64, subject: i64) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(serde_json::json!({
        "turn":9, "me":{"class_id":3,"deck":[KEEP, KEEP]},
        "opp":{"class_id":owner_class, "deck_count":2, "hand":[subject],
               "fusions":[{"zone":"hand","slot":0,"materials":[{"into_card":subject}]}]}
    }))
    .unwrap();
    live::build(&spec).unwrap()
}

#[test]
fn confirmed_fusion_constrains_a_sample_even_if_the_prior_has_no_amulets() {
    let subject = 11074110; // 人灭三恶·兰佩吉 only accepts amulets.
    let e = hidden_material(7, subject);
    let belief = Belief::Pool(HashMap::from([(7, vec![card(MAMMOTH); 40])]));
    let sample = determinize(&e, 0, &belief, &mut Rng::new(3)).unwrap();
    assert!(sample.core.p(1).fusion_materials[0].definition.is_amulet);
    assert!(e.core.p(1).fusion_materials[0].definition.is_amulet);
    assert_eq!(live::view(&sample, 0, 10).unwrap(), live::view(&e, 0, 10).unwrap());
}

#[test]
fn a_class_restricted_fusion_reserves_a_matching_card_in_the_drawn_multiset() {
    let e = hidden_material(1, 10213310);
    let elf = 10111110;
    let belief = Belief::Pool(HashMap::from([(1, vec![card(elf), card(MAMMOTH), card(MAMMOTH)])]));
    for seed in 0..16 {
        let sample = determinize(&e, 0, &belief, &mut Rng::new(seed)).unwrap();
        assert_eq!(sample.core.p(1).fusion_materials[0].definition.card_id, elf, "seed {seed}");
        assert!(sample.core.p(1).deck.iter().all(|e| e.card.card_id == MAMMOTH));
    }
}

#[test]
fn secret_sacrifice_does_not_reveal_whether_it_used_an_original_or_a_copy() {
    let mut original = env();
    let f = to_hand(&mut original, FUSER, CardOrigin::Deck);
    let pos = original.core.find_hand_card(0, f).unwrap();
    original.core.pm(0).hand.swap(0, pos);
    let a = to_hand(&mut original, MAT_A, CardOrigin::Deck);
    let b = to_hand(&mut original, MAT_A, CardOrigin::Generated);
    let idx = original.core.p(0).hand.len() - 1;
    original.core.mark_private_copy(0, idx, vec![card(MAT_A)]);
    let mut copied = original.clone();
    fuse(&mut original, f, &[a]);
    fuse(&mut copied, f, &[b]);
    assert_eq!(live::view(&original, 1, 10).unwrap(), live::view(&copied, 1, 10).unwrap());
    let belief = Belief::Pool(HashMap::from([(3, vec![card(MAT_B); 40])]));
    let x = determinize(&original, 1, &belief, &mut Rng::new(7)).unwrap();
    let y = determinize(&copied, 1, &belief, &mut Rng::new(7)).unwrap();
    assert_eq!(live::view(&x, 0, 10).unwrap().me.hand, live::view(&y, 0, 10).unwrap().me.hand);
    assert_eq!(live::view(&x, 0, 10).unwrap().me.fusions, live::view(&y, 0, 10).unwrap().me.fusions);
    assert_eq!(x.core.deck_lists[0], y.core.deck_lists[0]);
}

#[test]
fn copied_treasure_is_redrawn_only_from_compatible_candidates() {
    let mut g = env();
    let f = to_hand(&mut g, 10324110, CardOrigin::Generated);
    let m = to_hand(&mut g, 90021310, CardOrigin::Token);
    let slot = g.core.p(0).hand.len() - 1;
    g.core.mark_private_copy(0, slot, vec![card(MAMMOTH), card(90021310)]);
    fuse(&mut g, f, &[m]);
    for seed in 0..16 {
        let sample = determinize(&g, 1, &pool_belief(), &mut Rng::new(seed)).unwrap();
        assert_eq!(sample.core.p(0).fusion_materials[0].definition.card_id, 90021310, "seed {seed}");
        assert_eq!(live::view(&sample, 1, 18).unwrap().opp.fusions[0].materials[0].card, None);
    }
}

#[test]
fn artifact_samples_have_to_reproduce_every_visible_form() {
    let (alpha, beta, gamma, omega) = (90073110, 90073120, 90073130, 90074110);
    for (into, result, first, count) in [
        (ATTACK_ARTIFACT, alpha, None, 1),
        (ATTACK_ARTIFACT, beta, None, 2),
        (90072120, gamma, None, 1),
        (alpha, alpha, Some(beta), 1),
        (alpha, omega, Some(gamma), 1),
        (alpha, alpha, None, 2),
        (alpha, omega, None, 2),
    ] {
        let mut g = env();
        let f = to_hand(&mut g, into, CardOrigin::Token);
        let mut mats = vec![];
        if let Some(id) = first {
            mats.push(to_hand(&mut g, id, CardOrigin::Token));
        }
        for j in 0..count {
            let (id, domain) = if into == alpha {
                let id = if result == omega && first.is_none() && j == 1 { gamma } else { beta };
                (id, vec![beta, gamma])
            } else {
                (if result == gamma { 90071150 } else { 90071130 }, vec![90071130, 90071150])
            };
            mats.push(to_hand(&mut g, id, CardOrigin::Token));
            let slot = g.core.p(0).hand.len() - 1;
            g.core.mark_private_copy(0, slot, domain.into_iter().map(card).collect());
        }
        fuse(&mut g, f, &mats);
        assert!(g.core.p(0).hand.iter().any(|h| h.card_id() == result));
        let spec = live::view(&g, 1, 5).unwrap();
        let rebuilt = live::build(&spec).unwrap();
        let belief = pool_belief();
        for seed in 0..32 {
            for (env, seat) in [(&g, 1), (&rebuilt, 0)] {
                let w = determinize(env, seat, &belief, &mut Rng::new(seed)).unwrap();
                let sampled: Vec<_> = w.core.p(1 - seat).fusion_materials.iter().map(|m| m.definition).collect();
                let form = Engine::fusion_transform_result(bundle().fusion_for(into).unwrap(), &sampled);
                assert_eq!(form.map_or(into, |r| r.card_id), result, "seed {seed}, {into} => {result}");
                assert_eq!(live::view(&w, seat, 5).unwrap(), spec);
            }
        }
    }
}

#[test]
fn last_hidden_copy_used_in_a_fusion_keeps_the_same_distribution_on_reload() {
    use swb_core::types::{Ops, Trigger};
    let mut g = env();
    g.core.pm(0).hand.clear();
    // 10572310 copies two different names. The first is revealed as the
    // fuser, the second becomes the only possible sacrifice. Seed 10908400.
    for id in [ATTACK_ARTIFACT, 90071130] {
        let eid = g.core.summon_follower_to_board(0, card(id), "play", CardOrigin::Token).unwrap();
        g.core.attempt_effect_destroy_unit(eid, 1, None, None).unwrap();
        g.core.stabilize().unwrap();
    }
    let copy = bundle().operations_for(10572310, Trigger::Play)[1].clone();
    g.core.start_effects(card(10572310), None, Ops::from(vec![copy]), 0, "test", Default::default()).unwrap();
    let id = |cid| g.core.p(0).hand.iter().find(|h| h.card_id() == cid).unwrap().entity_id;
    let (f, m) = (id(ATTACK_ARTIFACT), id(90071130));
    fuse(&mut g, f, &[m]);
    let own = reload(&g);
    let spec = live::view(&g, 1, 18).unwrap();
    let opp = live::build(&spec).unwrap();
    assert_eq!(spec.opp.fusions[0].materials[0].copy_candidates, Some(vec![90071130]));
    for seed in 0..12 {
        let world = |e, seat| determinize(e, seat, &pool_belief(), &mut Rng::new(seed)).unwrap();
        let mut a = world(&g, 1);
        let mut b = world(&opp, 0);
        assert_eq!(a.core.rng.randint(0, i32::MAX as i64), b.core.rng.randint(0, i32::MAX as i64));
    }
    assert_eq!(live::view(&own, 1, 18).unwrap().opp.fusions, spec.opp.fusions);
}

#[test]
fn spending_a_whole_batch_still_uses_each_copied_name_only_once() {
    use swb_core::types::{Ops, Trigger};
    let mut g = env();
    g.core.pm(0).hand.clear();
    let f = to_hand(&mut g, ATTACK_ARTIFACT, CardOrigin::Token);
    for id in [90071130, 90071140] {
        let eid = g.core.summon_follower_to_board(0, card(id), "play", CardOrigin::Token).unwrap();
        g.core.attempt_effect_destroy_unit(eid, 1, None, None).unwrap();
        g.core.stabilize().unwrap();
    }
    let copy = bundle().operations_for(10572310, Trigger::Play)[1].clone();
    g.core.start_effects(card(10572310), None, Ops::from(vec![copy]), 0, "test", Default::default()).unwrap();
    let ids = g.core.p(0).hand[1..].iter().map(|h| h.entity_id).collect::<Vec<_>>();
    fuse(&mut g, f, &ids);
    let spec = live::view(&g, 1, 33).unwrap();
    let proof = &spec.opp.fusions[0].materials;
    assert!(proof.iter().all(|m| m.card.is_none() && m.copy_group == Some(1)));
    let rebuilt = live::build(&spec).unwrap();
    for seed in 0..32 {
        let mut previous = None;
        for (env, seat) in [(&g, 1), (&rebuilt, 0)] {
            let sample = determinize(env, seat, &pool_belief(), &mut Rng::new(seed)).unwrap();
            let mut ids: Vec<_> = sample.core.p(1 - seat).fusion_materials.iter().map(|m| m.definition.card_id).collect();
            if let Some(first) = previous.replace(ids.clone()) {
                assert_eq!(first, ids, "seed {seed}");
            }
            ids.sort_unstable();
            assert_eq!(ids, [90071130, 90071140]);
        }
    }
    let mut invalid = spec;
    invalid.opp.fusions[0].materials[1].copy_candidates = Some(vec![90071130]);
    assert!(live::build(&invalid).is_err());
}

#[test]
fn artifact_fusion_after_reload_counts_only_materials_from_the_current_form() {
    let mut e = env();
    let a = to_hand(&mut e, FUTURE_CORE, CardOrigin::Token);
    for mat in [PAST_CORE, FUTURE_CORE, 90073120] {
        let id = to_hand(&mut e, mat, CardOrigin::Token);
        fuse(&mut e, a, &[id]);
    }
    let mut g = reload(&e);
    let alpha = g.core.p(0).hand.iter().find(|h| h.card_id() == 90073110).unwrap().entity_id;
    g.core
        .state
        .set_scenario_order(g.core.state.first_player(), g.core.state.active_player(), g.core.state.turn() + 2)
        .unwrap();
    let gamma = to_hand(&mut g, 90073130, CardOrigin::Token);
    fuse(&mut g, alpha, &[gamma]);
    assert!(g.core.p(0).hand.iter().any(|h| h.card_id() == 90074110));
}

#[test]
fn fusion_names_the_fuser_but_hides_sacrifices() {
    let mut env = env();
    let f = to_hand(&mut env, FUSER, CardOrigin::Deck);
    let a = to_hand(&mut env, MAT_A, CardOrigin::Deck);
    let b = to_hand(&mut env, MAT_B, CardOrigin::Deck);
    fuse(&mut env, f, &[a, b]);

    let p = env.core.p(0);
    let fc = p.hand.iter().find(|h| h.entity_id == f).unwrap();
    assert!(fc.public_known, "the fusing card is shown to the opponent");
    assert_eq!(p.fusion_materials.len(), 2);

    let rev = revealed(&env, 0);
    assert_eq!(rev.get(&FUSER), Some(&1), "the fusing card counts as revealed");
    assert_eq!(rev.get(&MAT_A), None, "sacrificed cards are not revealed");
    assert_eq!(rev.get(&MAT_B), None, "sacrificed cards are not revealed");

    let belief = pool_belief();
    let mut rng = Rng::new(5);
    let mut leaked = 0;
    for _ in 0..30 {
        let w = determinize(&env, 1, &belief, &mut rng).unwrap();
        let wp = w.core.p(0);
        let wf = wp.hand.iter().find(|h| h.entity_id == f).unwrap();
        assert_eq!(wf.definition.card_id, FUSER, "public fusing card keeps its identity");
        let mats: Vec<i64> = wp.fusion_materials.iter().map(|m| m.definition.card_id).collect();
        assert_eq!(mats.len(), 2);
        if mats == [MAT_A, MAT_B] {
            leaked += 1;
        }
    }
    assert!(leaked < 3, "hidden materials must be redrawn, kept true identity {leaked}/30 times");
}

#[test]
fn artifact_fusion_shows_result_and_materials() {
    let mut env = env();
    let f = to_hand(&mut env, FUTURE_CORE, CardOrigin::Token);
    let m = to_hand(&mut env, PAST_CORE, CardOrigin::Token);
    fuse(&mut env, f, &[m]);

    let fc = env.core.p(0).hand.iter().find(|h| h.entity_id == f).unwrap();
    assert_eq!(fc.definition.card_id, ATTACK_ARTIFACT);
    assert!(fc.public_known, "the resulting artifact is shown to the opponent");

    let belief = pool_belief();
    let mut rng = Rng::new(9);
    for _ in 0..10 {
        let w = determinize(&env, 1, &belief, &mut rng).unwrap();
        let wp = w.core.p(0);
        assert_eq!(wp.hand.iter().find(|h| h.entity_id == f).unwrap().definition.card_id, ATTACK_ARTIFACT);
        assert_eq!(wp.fusion_materials[0].definition.card_id, PAST_CORE, "artifact materials stay public");
    }
}

#[test]
fn fusion_recorded_event_and_live_roundtrip_alignment() {
    // 1) Normal fusion: card_fused exposes fuser card_id + amount, no result_card_id;
    //    live::view -> live::build -> live::view preserves known_hand slot, public_known, fusion_used.
    let mut g = env();
    g.core.record_events = true;
    g.core.recorded_events.clear();
    let f = to_hand(&mut g, FUSER, CardOrigin::Deck);
    let a = to_hand(&mut g, MAT_A, CardOrigin::Deck);
    let b = to_hand(&mut g, MAT_B, CardOrigin::Deck);
    fuse(&mut g, f, &[a, b]);

    let fused_ev = g.core.recorded_events.iter().find(|e| e.kind == "card_fused").expect("card_fused recorded");
    assert_eq!(fused_ev.card_id, Some(FUSER));
    assert_eq!(fused_ev.result_card_id, None, "non-transform fusion omits result_card_id");
    assert!(fused_ev.card_public);
    assert_eq!(fused_ev.amount, Some(2));

    let fuser_slot = g.core.p(0).hand.iter().position(|h| h.entity_id == f).unwrap();
    assert!(fuser_slot > 0, "hidden cards precede the fused card to test slot preservation");

    let view_me = live::view(&g, 0, 7).unwrap();
    assert!(view_me.me.hand_info[fuser_slot].public_known);
    assert!(view_me.me.hand_info[fuser_slot].fusion_used);
    assert_eq!(view_me.me.known_hand, vec![live::LiveKnownHand { slot: fuser_slot, card: FUSER }]);

    let view_opp = live::view(&g, 1, 7).unwrap();
    assert_eq!(view_opp.opp.hand, vec![FUSER]);
    assert_eq!(view_opp.opp.known_hand, vec![live::LiveKnownHand { slot: fuser_slot, card: FUSER }]);
    assert_eq!(view_opp.opp.hand_hidden, g.core.p(0).hand.len() - 1);
    assert!(view_opp.opp.revealed.contains(&FUSER));
    assert!(!view_opp.opp.revealed.contains(&MAT_A));
    assert!(!view_opp.opp.revealed.contains(&MAT_B));

    // Round-trip viewer=1 (opponent sees player 0's known_hand at exact slot).
    let rebuilt_opp = live::build(&view_opp).expect("live::build from opp view");
    let view_opp_rt = live::view(&rebuilt_opp, 0, 7).unwrap();
    assert_eq!(view_opp_rt.opp.known_hand, view_opp.opp.known_hand);
    assert_eq!(view_opp_rt.opp.hand, view_opp.opp.hand);
    assert_eq!(view_opp_rt.opp.hand_hidden, view_opp.opp.hand_hidden);
    assert_eq!(view_opp_rt.opp.revealed, view_opp.opp.revealed);

    // Rebuilding when caller only supplies opp.known_hand (leaving opp.hand empty) also works.
    let mut known_only = view_opp.clone();
    known_only.opp.hand.clear();
    let rebuilt_ko = live::build(&known_only).expect("live::build from known_hand only");
    let view_ko = live::view(&rebuilt_ko, 0, 7).unwrap();
    assert_eq!(view_ko.opp.known_hand, view_opp.opp.known_hand);
    assert_eq!(view_ko.opp.hand, vec![FUSER]);

    // Round-trip viewer=0 preserves me.hand_info.public_known and fusion_used.
    let rebuilt_me = live::build(&view_me).expect("live::build from me view");
    let view_me_rt = live::view(&rebuilt_me, 0, 7).unwrap();
    assert!(view_me_rt.me.hand_info[fuser_slot].public_known);
    assert!(view_me_rt.me.hand_info[fuser_slot].fusion_used);
    assert_eq!(view_me_rt.me.known_hand, view_me.me.known_hand);

    // 2) Artifact transform fusion: card_fused carries both card_id (before) and result_card_id (after),
    //    and known_hand tracks the transformed card with fusion_used reset to false.
    let mut g2 = env();
    g2.core.record_events = true;
    g2.core.recorded_events.clear();
    let fc = to_hand(&mut g2, FUTURE_CORE, CardOrigin::Token);
    let mc = to_hand(&mut g2, PAST_CORE, CardOrigin::Token);
    fuse(&mut g2, fc, &[mc]);

    let tf_ev = g2.core.recorded_events.iter().find(|e| e.kind == "card_fused").expect("transform card_fused");
    assert_eq!(tf_ev.card_id, Some(FUTURE_CORE));
    assert_eq!(tf_ev.result_card_id, Some(ATTACK_ARTIFACT));
    assert!(tf_ev.card_public);
    assert_eq!(tf_ev.amount, Some(1));

    let tf_slot = g2.core.p(0).hand.iter().position(|h| h.entity_id == fc).unwrap();
    let tf_me = live::view(&g2, 0, 9).unwrap();
    assert!(tf_me.me.hand_info[tf_slot].public_known);
    assert!(!tf_me.me.hand_info[tf_slot].fusion_used, "transformed artifact can fuse again this turn");
    let tf_opp = live::view(&g2, 1, 9).unwrap();
    assert_eq!(tf_opp.opp.known_hand, vec![live::LiveKnownHand { slot: tf_slot, card: ATTACK_ARTIFACT }]);
}

#[test]
fn artifact_stage2_and_stage3_fusion_cost_no_double_count() {
    // Reproduces an official replay
    // Step 63 -> Step 94:
    //   Stage 1: 未来核心(90071210) fuses 过往核心(90071220, cost 1) -> 攻击创造物(90072110)
    //   Stage 2: 攻击创造物(90072110) fuses 未来核心(1) + 过往核心(1) [total cost 2]
    //            -> MUST become 毁灭创造物β(90073120), NOT γ(90073130)!
    const DESTROY_ALPHA: i64 = 90073110;
    const DESTROY_BETA: i64 = 90073120;
    const DESTROY_GAMMA: i64 = 90073130;
    const DESTROY_OMEGA: i64 = 90074110;

    let mut g = env();
    let f = to_hand(&mut g, FUTURE_CORE, CardOrigin::Token);
    let m1 = to_hand(&mut g, PAST_CORE, CardOrigin::Token);
    fuse(&mut g, f, &[m1]);
    assert_eq!(g.core.p(0).hand.iter().find(|h| h.entity_id == f).unwrap().definition.card_id, ATTACK_ARTIFACT);

    // Stage 2: fuse 2 x 1-cost cores into 攻击创造物 -> cost 2 -> β (90073120)
    let m2 = to_hand(&mut g, FUTURE_CORE, CardOrigin::Token);
    let m3 = to_hand(&mut g, PAST_CORE, CardOrigin::Token);
    fuse(&mut g, f, &[m2, m3]);
    assert_eq!(
        g.core.p(0).hand.iter().find(|h| h.entity_id == f).unwrap().definition.card_id,
        DESTROY_BETA,
        "Stage 2 fusion of 2x1-cost cores must not double-count Stage 1 material"
    );

    // Stage 2 -> Stage 3: 未来核心 -> 攻击创造物 -> fuse 1x1-cost core -> α(90073110),
    // then α fuses β alone (must STAY α, not falsely count Stage 1/2 cores as 2 distinct!),
    // then next turn α fuses γ -> Ω(90074110).
    let mut g3 = env();
    let a = to_hand(&mut g3, FUTURE_CORE, CardOrigin::Token);
    let s1 = to_hand(&mut g3, PAST_CORE, CardOrigin::Token);
    fuse(&mut g3, a, &[s1]);
    let s2 = to_hand(&mut g3, FUTURE_CORE, CardOrigin::Token);
    fuse(&mut g3, a, &[s2]);
    assert_eq!(g3.core.p(0).hand.iter().find(|h| h.entity_id == a).unwrap().definition.card_id, DESTROY_ALPHA);

    let beta = to_hand(&mut g3, DESTROY_BETA, CardOrigin::Token);
    fuse(&mut g3, a, &[beta]);
    assert_eq!(
        g3.core.p(0).hand.iter().find(|h| h.entity_id == a).unwrap().definition.card_id,
        DESTROY_ALPHA,
        "α fusing β alone must stay α until γ is also fused"
    );

    // Advance turn so α can fuse again, then fuse γ -> Ω
    g3.core
        .state
        .set_scenario_order(g3.core.state.first_player(), g3.core.state.active_player(), g3.core.state.turn() + 2)
        .unwrap();
    let gamma = to_hand(&mut g3, DESTROY_GAMMA, CardOrigin::Token);
    fuse(&mut g3, a, &[gamma]);
    assert_eq!(
        g3.core.p(0).hand.iter().find(|h| h.entity_id == a).unwrap().definition.card_id,
        DESTROY_OMEGA,
        "α after fusing both β and γ must transform into Ω"
    );
}

#[test]
fn catapult_amulet_can_activate_without_hand_target() {
    // Reproduces an official replay Step 27:
    // 10271210 (创造物弹射器) is activatable even when hand has 0 Artifact followers
    // (it destroys itself and skips summon_hand_copy).
    const CATAPULT: i64 = 10271210;
    let mut g = env();
    g.core.pm(0).hand.clear();
    let _ = to_hand(&mut g, FUTURE_CORE, CardOrigin::Token); // amulet, not follower
    let aid = g.core.state.allocate_entity_id();
    let oid = g.core.new_oid();
    let am = swb_core::state::Amulet::new(card(CATAPULT), aid, CardOrigin::Deck).with_oid(oid);
    g.core.pm(0).board.push(swb_core::state::BoardCard::Amulet(am));
    g.core.pm(0).mana = 5;

    assert!(g.core.can_activate_amulet(aid, 0), "10271210 must be activatable even with 0 Artifact followers in hand");
    g.core.activate_amulet(aid).unwrap();
    assert!(
        !g.core.p(0).board.iter().any(|b| b.entity_id() == aid),
        "10271210 destroys itself cleanly when activated without targets"
    );
}

#[test]
fn self_destruct_amulets_can_activate_on_empty_board_and_evolve_triggers_stat_gain() {
    // 1) CV-03 proven by live matches 184058 & 185408: 10112210 (磷光辉岩) and
    //    10113210 (圣树法杖) are activatable with 0 friendly followers on board.
    const PHOSPHOR: i64 = 10112210;
    const ANCIENT_FAIRY: i64 = 10812110; // 太古的妖精·露芙蕾
    const FAIRY_TOKEN: i64 = 90011110;

    let mut g = env();
    g.core.pm(0).board.clear();
    g.core.pm(0).mana = 5;
    let aid = g.core.state.allocate_entity_id();
    let oid = g.core.new_oid();
    let am = swb_core::state::Amulet::new(card(PHOSPHOR), aid, CardOrigin::Deck).with_oid(oid);
    g.core.pm(0).board.push(swb_core::state::BoardCard::Amulet(am));
    assert!(g.core.can_activate_amulet(aid, 0), "10112210 must be activatable on empty follower board");
    g.core.activate_amulet(aid).unwrap();
    assert!(!g.core.p(0).board.iter().any(|b| b.entity_id() == aid));

    // 2) CV-04 proven by live match 184058 Steps 24 & 41: evolving 10812110
    //    increases its stats (+2/+2) and triggers its follower_stats_increased
    //    listener to summon a 1/1 Fairy (90011110).
    let uid = g.core.state.allocate_entity_id();
    let uoid = g.core.new_oid();
    let u = swb_core::state::Unit::summon(card(ANCIENT_FAIRY), uid, CardOrigin::Deck, None).with_oid(uoid);
    g.core.pm(0).board.push(swb_core::state::BoardCard::Unit(u));
    g.core.pm(0).turns_started = 5;
    g.core.pm(0).evolution_points = 2;
    g.core.pm(0).evolved_this_turn = false;
    g.core.evolve_unit(uid, false).unwrap();
    assert!(
        g.core.p(0).board.iter().any(|b| b.definition().card_id == FAIRY_TOKEN),
        "evolving 10812110 must emit FollowerStatsIncreased and summon a Fairy"
    );
}
