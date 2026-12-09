//! Non-deciding perspective must not receive pending_choice metadata or candidate
//! card identities in obs / obs_v3 (mulligan, fusion, hand target choices).

use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::engine::{Engine, GameConfig};
use swb_core::obs::{self, OBS_SIZE, OBS_V3_SIZE};
use swb_core::state::CardOrigin;

const FUSER: i64 = 10933110; // 陶醉的才女: fuses any card
const MAT_A: i64 = 10032120; // 魔焰毁灭者
const KEEP: i64 = 10031110; // 闪光魔法剑士
const MAMMOTH: i64 = 10002120;
const DISCARD_AMULET: i64 = 10312210; // 不弑之乡: fanfare discard own hand, draw

fn card(id: i64) -> Card {
    bundle().card(id).unwrap()
}

fn load() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
}

#[test]
fn mulligan_choice_hidden_from_non_decider() {
    load();
    let deck_a1 = vec![card(KEEP); 40];
    let deck_a2 = vec![card(MAT_A); 40];
    let deck_b = vec![card(MAMMOTH); 40];
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: true, ..GameConfig::official() };

    let mut e1 = Engine::new(deck_a1, deck_b.clone(), 3, 1, 7, cfg.clone());
    e1.reset(Some(7));
    let mut e2 = Engine::new(deck_a2, deck_b, 3, 1, 7, cfg);
    e2.reset(Some(7));

    assert_eq!(e1.state.pending_choice.as_ref().unwrap().player_index, 0);
    assert_eq!(e2.state.pending_choice.as_ref().unwrap().player_index, 0);

    let mut p0_v2 = vec![0u8; OBS_SIZE];
    let mut p1_v2_a = vec![0u8; OBS_SIZE];
    let mut p1_v2_b = vec![0u8; OBS_SIZE];
    obs::encode(&e1, 0, &mut p0_v2);
    obs::encode(&e1, 1, &mut p1_v2_a);
    obs::encode(&e2, 1, &mut p1_v2_b);

    // Decider (p0) sees pending choice header and options.
    assert_ne!(p0_v2[27], 0);
    assert!(p0_v2[30] > 0);
    assert!(p0_v2[224..288].iter().any(|&b| b != 0));

    // Non-decider (p1) sees zero pending choice header/options and is invariant to p0's hand.
    assert_eq!(&p1_v2_a[27..31], &[0, 0, 0, 0]);
    assert!(p1_v2_a[224..288].iter().all(|&b| b == 0));
    assert_eq!(p1_v2_a, p1_v2_b);

    let mut p0_v3 = vec![0u8; OBS_V3_SIZE];
    let mut p1_v3_a = vec![0u8; OBS_V3_SIZE];
    let mut p1_v3_b = vec![0u8; OBS_V3_SIZE];
    obs::encode_v3(&e1, 0, &mut p0_v3);
    obs::encode_v3(&e1, 1, &mut p1_v3_a);
    obs::encode_v3(&e2, 1, &mut p1_v3_b);

    assert_ne!(p0_v3[978], 0, "decider should see mulligan cflags");
    assert_eq!(&p1_v3_a[976..980], &[0, 0, 0, 0], "non-decider must not see choice meta");
    assert_eq!(p1_v3_a, p1_v3_b);
}

#[test]
fn fusion_and_hand_choice_hidden_from_opponent() {
    load();
    let deck_a = vec![card(KEEP); 40];
    let deck_b = vec![card(MAMMOTH); 40];
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(deck_a, deck_b, 3, 1, 13, cfg);
    e.reset(Some(13));
    e.pm(0).mana = 10;
    e.pm(0).max_mana = 10;

    // Put fuser + material in p0 hand and open fusion choice.
    let f_id = e.state.allocate_entity_id();
    let m_id = e.state.allocate_entity_id();
    let f_hc = Engine::make_hand_card(card(FUSER), f_id, CardOrigin::Deck, None, &[]);
    let m_hc = Engine::make_hand_card(card(MAT_A), m_id, CardOrigin::Deck, None, &[]);
    e.pm(0).hand.push(f_hc);
    e.pm(0).hand_entity_ids.push(f_id);
    e.pm(0).hand.push(m_hc);
    e.pm(0).hand_entity_ids.push(m_id);

    e.begin_fusion(f_id);
    assert_eq!(e.state.pending_choice.as_ref().unwrap().player_index, 0);

    let mut dec_v3 = vec![0u8; OBS_V3_SIZE];
    let mut opp_v3 = vec![0u8; OBS_V3_SIZE];
    obs::encode_v3(&e, 0, &mut dec_v3);
    obs::encode_v3(&e, 1, &mut opp_v3);

    assert_ne!(dec_v3[27], 0);
    assert!(dec_v3[224..288].iter().any(|&b| b != 0));
    assert!(dec_v3[976] != 0 || dec_v3[977] != 0, "decider sees fusion source card");
    assert_ne!(dec_v3[978], 0, "decider sees fusion choice flag");

    assert_eq!(&opp_v3[27..31], &[0, 0, 0, 0]);
    assert!(opp_v3[224..288].iter().all(|&b| b == 0));
    assert_eq!(&opp_v3[976..980], &[0, 0, 0, 0]);

    // Cancel fusion, then play a hand-discard amulet so effect_stack is non-empty during pending_choice.
    let req = e.state.pending_choice.clone().unwrap();
    e.resolve_fusion_choice("fusion:cancel", req);
    assert!(e.state.pending_choice.is_none());

    let am_id = e.state.allocate_entity_id();
    let am_hc = Engine::make_hand_card(card(DISCARD_AMULET), am_id, CardOrigin::Deck, None, &[]);
    e.pm(0).hand.push(am_hc);
    e.pm(0).hand_entity_ids.push(am_id);
    let hi = (e.p(0).hand.len() - 1) as i64;
    e.play_card(hi, "normal");

    assert_eq!(e.state.pending_choice.as_ref().unwrap().player_index, 0);
    assert!(!e.state.effect_stack.is_empty());

    obs::encode_v3(&e, 0, &mut dec_v3);
    obs::encode_v3(&e, 1, &mut opp_v3);
    assert!(dec_v3[979] > 0, "decider sees effect stack depth");
    assert_eq!(&opp_v3[27..31], &[0, 0, 0, 0]);
    assert!(opp_v3[224..288].iter().all(|&b| b == 0));
    assert_eq!(&opp_v3[976..980], &[0, 0, 0, 0], "non-decider must not see choice meta or stack depth");
}
