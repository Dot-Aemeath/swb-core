//! What the opponent learns from a fusion.
//! Artifact fusion shows the materials and the resulting artifact; any other
//! fusion only names the card that fused, never the sacrificed cards.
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
    core.reset(Some(11));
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
    p.hand_entity_ids.push(eid);
    eid
}

fn fuse(env: &mut Env, fuser: i64, mats: &[i64]) {
    env.core.begin_fusion(fuser);
    let opts = mats.iter().map(|m| format!("hand:{m}")).chain(["fusion:confirm".to_string()]);
    for opt in opts {
        let req = env.core.state.pending_choice.clone().expect("fusion choice pending");
        env.core.resolve_fusion_choice(&opt, req);
    }
}

fn pool_belief() -> Belief {
    let pool: Vec<Card> =
        bundle().cards.iter().filter(|c| c.class_id == 3 && c.is_collectible).flat_map(|c| [c, c, c]).collect();
    Belief::Pool(HashMap::from([(3, pool)]))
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
        let w = determinize(&env, 1, &belief, &mut rng);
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
        let w = determinize(&env, 1, &belief, &mut rng);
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

    let view_me = live::view(&g, 0, 7);
    assert!(view_me.me.hand_info[fuser_slot].public_known);
    assert!(view_me.me.hand_info[fuser_slot].fusion_used);
    assert_eq!(view_me.me.known_hand, vec![live::LiveKnownHand { slot: fuser_slot, card: FUSER }]);

    let view_opp = live::view(&g, 1, 7);
    assert_eq!(view_opp.opp.hand, vec![FUSER]);
    assert_eq!(view_opp.opp.known_hand, vec![live::LiveKnownHand { slot: fuser_slot, card: FUSER }]);
    assert_eq!(view_opp.opp.hand_hidden, g.core.p(0).hand.len() - 1);
    assert!(view_opp.opp.revealed.contains(&FUSER));
    assert!(!view_opp.opp.revealed.contains(&MAT_A));
    assert!(!view_opp.opp.revealed.contains(&MAT_B));

    // Round-trip viewer=1 (opponent sees player 0's known_hand at exact slot).
    let rebuilt_opp = live::build(&view_opp).expect("live::build from opp view");
    let view_opp_rt = live::view(&rebuilt_opp, 0, 7);
    assert_eq!(view_opp_rt.opp.known_hand, view_opp.opp.known_hand);
    assert_eq!(view_opp_rt.opp.hand, view_opp.opp.hand);
    assert_eq!(view_opp_rt.opp.hand_hidden, view_opp.opp.hand_hidden);
    assert_eq!(view_opp_rt.opp.revealed, view_opp.opp.revealed);

    // Rebuilding when caller only supplies opp.known_hand (leaving opp.hand empty) also works.
    let mut known_only = view_opp.clone();
    known_only.opp.hand.clear();
    let rebuilt_ko = live::build(&known_only).expect("live::build from known_hand only");
    let view_ko = live::view(&rebuilt_ko, 0, 7);
    assert_eq!(view_ko.opp.known_hand, view_opp.opp.known_hand);
    assert_eq!(view_ko.opp.hand, vec![FUSER]);

    // Round-trip viewer=0 preserves me.hand_info.public_known and fusion_used.
    let rebuilt_me = live::build(&view_me).expect("live::build from me view");
    let view_me_rt = live::view(&rebuilt_me, 0, 7);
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
    let tf_me = live::view(&g2, 0, 9);
    assert!(tf_me.me.hand_info[tf_slot].public_known);
    assert!(!tf_me.me.hand_info[tf_slot].fusion_used, "transformed artifact can fuse again this turn");
    let tf_opp = live::view(&g2, 1, 9);
    assert_eq!(tf_opp.opp.known_hand, vec![live::LiveKnownHand { slot: tf_slot, card: ATTACK_ARTIFACT }]);
}
