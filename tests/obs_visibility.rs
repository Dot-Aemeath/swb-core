#![cfg(feature = "search")]

//! Non-deciding perspective must not receive pending_choice metadata or candidate
//! card identities in obs / obs_v3 (mulligan, fusion, hand target choices).

use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::engine::{Engine, GameConfig};
use swb_core::obs::{
    self, OBS_SIZE, OBS_V3_SIZE, V3_BOARD_EXT_OFF, V3_CHOICE_EXT_OFF, V3_GLOBAL_EXT_OFF, V3_HAND_EXT_OFF,
    V3_OPP_KNOWN_HAND_OFF,
};
use swb_core::state::{
    BoardCard, CardOrigin, LeaderDamageModifier, TargetingRestriction, TargetingRestrictionModifier, Unit,
};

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
    e1.reset(Some(7)).unwrap();
    let mut e2 = Engine::new(deck_a2, deck_b, 3, 1, 7, cfg);
    e2.reset(Some(7)).unwrap();

    assert_eq!(e1.state.pending_choice().unwrap().player_index, 0);
    assert_eq!(e2.state.pending_choice().unwrap().player_index, 0);

    let mut p0_v2 = vec![0u8; OBS_SIZE];
    let mut p1_v2_a = vec![0u8; OBS_SIZE];
    let mut p1_v2_b = vec![0u8; OBS_SIZE];
    obs::encode(&e1, 0, &mut p0_v2).unwrap();
    obs::encode(&e1, 1, &mut p1_v2_a).unwrap();
    obs::encode(&e2, 1, &mut p1_v2_b).unwrap();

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
    obs::encode_v3(&e1, 0, &mut p0_v3).unwrap();
    obs::encode_v3(&e1, 1, &mut p1_v3_a).unwrap();
    obs::encode_v3(&e2, 1, &mut p1_v3_b).unwrap();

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
    e.reset(Some(13)).unwrap();
    e.pm(0).mana = 10;
    e.pm(0).max_mana = 10;

    // Put fuser + material in p0 hand and open fusion choice.
    let f_id = e.state.allocate_entity_id();
    let m_id = e.state.allocate_entity_id();
    let f_hc = Engine::make_hand_card(card(FUSER), f_id, CardOrigin::Deck, None, &[]);
    let m_hc = Engine::make_hand_card(card(MAT_A), m_id, CardOrigin::Deck, None, &[]);
    e.pm(0).hand.push(f_hc);
    e.pm(0).hand.push(m_hc);

    e.begin_fusion(f_id).unwrap();
    assert_eq!(e.state.pending_choice().unwrap().player_index, 0);

    let mut dec_v3 = vec![0u8; OBS_V3_SIZE];
    let mut opp_v3 = vec![0u8; OBS_V3_SIZE];
    obs::encode_v3(&e, 0, &mut dec_v3).unwrap();
    obs::encode_v3(&e, 1, &mut opp_v3).unwrap();

    assert_ne!(dec_v3[27], 0);
    assert!(dec_v3[224..288].iter().any(|&b| b != 0));
    assert!(dec_v3[976] != 0 || dec_v3[977] != 0, "decider sees fusion source card");
    assert_ne!(dec_v3[978], 0, "decider sees fusion choice flag");

    assert_eq!(&opp_v3[27..31], &[0, 0, 0, 0]);
    assert!(opp_v3[224..288].iter().all(|&b| b == 0));
    assert_eq!(&opp_v3[976..980], &[0, 0, 0, 0]);

    // Cancel fusion, then play a hand-discard amulet so effect_stack is non-empty during pending_choice.
    let req = e.state.pending_choice().cloned().unwrap();
    e.resolve_fusion_choice("fusion:cancel", req).unwrap();
    assert!(e.state.pending_choice().is_none());

    let am_id = e.state.allocate_entity_id();
    let am_hc = Engine::make_hand_card(card(DISCARD_AMULET), am_id, CardOrigin::Deck, None, &[]);
    e.pm(0).hand.push(am_hc);
    let hi = (e.p(0).hand.len() - 1) as i64;
    e.play_card(hi, "normal").unwrap();

    assert_eq!(e.state.pending_choice().unwrap().player_index, 0);
    assert!(!e.state.effect_stack().is_empty());

    obs::encode_v3(&e, 0, &mut dec_v3).unwrap();
    obs::encode_v3(&e, 1, &mut opp_v3).unwrap();
    assert!(dec_v3[979] > 0, "decider sees effect stack depth");
    assert_eq!(&opp_v3[27..31], &[0, 0, 0, 0]);
    assert!(opp_v3[224..288].iter().all(|&b| b == 0));
    assert_eq!(&opp_v3[976..980], &[0, 0, 0, 0], "non-decider must not see choice meta or stack depth");
    assert_eq!(&opp_v3[V3_CHOICE_EXT_OFF..V3_CHOICE_EXT_OFF + 2], &[0, 0], "non-decider must not see confirm/cancel slots");
}

#[test]
fn fusion_choice_and_public_known_hand_visibility_in_obs_v3() {
    load();
    let deck_a = vec![card(KEEP); 40];
    let deck_b = vec![card(MAMMOTH); 40];
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(deck_a, deck_b, 3, 1, 19, cfg);
    e.reset(Some(19)).unwrap();

    // Clear p0 hand and place [FUSER, MAT_A, KEEP] so indices are 0, 1, 2.
    e.pm(0).hand.clear();
    let f_id = e.state.allocate_entity_id();
    let m_id = e.state.allocate_entity_id();
    let k_id = e.state.allocate_entity_id();
    for (cid, eid) in [(FUSER, f_id), (MAT_A, m_id), (KEEP, k_id)] {
        let hc = Engine::make_hand_card(card(cid), eid, CardOrigin::Deck, None, &[]);
        e.pm(0).hand.push(hc);
    }

    let mut reversed = e.clone();
    reversed.pm(0).hand.swap(0, 2);

    // Begin fusion: options are [hand:m_id, hand:k_id, fusion:cancel].
    e.begin_fusion(f_id).unwrap();
    let mut dec = vec![0u8; OBS_V3_SIZE];
    let mut opp = vec![0u8; OBS_V3_SIZE];
    obs::encode_v3(&e, 0, &mut dec).unwrap();
    obs::encode_v3(&e, 1, &mut opp).unwrap();

    assert_eq!(dec[V3_CHOICE_EXT_OFF], 0, "no confirm before min_materials selected");
    assert_eq!(dec[V3_CHOICE_EXT_OFF + 1], 3, "cancel is 3rd option (1-based)");
    assert_eq!(dec[V3_HAND_EXT_OFF + 1] & 0x80, 0, "MAT_A not yet selected");
    assert_eq!(&opp[V3_CHOICE_EXT_OFF..V3_CHOICE_EXT_OFF + 2], &[0, 0], "opponent must not see fusion choice slots");
    assert!(opp[V3_OPP_KNOWN_HAND_OFF..V3_OPP_KNOWN_HAND_OFF + 18].iter().all(|&b| b == 0), "unfused hand is hidden");

    // Select MAT_A (slot 1): now options are [hand:k_id, fusion:confirm, fusion:cancel].
    let req = e.state.pending_choice().cloned().unwrap();
    e.resolve_fusion_choice(&format!("hand:{m_id}"), req).unwrap();
    obs::encode_v3(&e, 0, &mut dec).unwrap();
    obs::encode_v3(&e, 1, &mut opp).unwrap();

    assert_eq!(dec[V3_CHOICE_EXT_OFF], 2, "confirm is 2nd option (1-based)");
    assert_eq!(dec[V3_CHOICE_EXT_OFF + 1], 3, "cancel is 3rd option (1-based)");
    assert_ne!(dec[V3_HAND_EXT_OFF + 1] & 0x80, 0, "MAT_A hand slot marked selected");
    assert_eq!(dec[V3_HAND_EXT_OFF + 2] & 0x80, 0, "KEEP hand slot not selected");
    assert_eq!(&opp[V3_CHOICE_EXT_OFF..V3_CHOICE_EXT_OFF + 2], &[0, 0]);
    assert_eq!(opp[V3_HAND_EXT_OFF + 1] & 0x80, 0);

    // Confirm fusion: MAT_A consumed, FUSER stays at slot 0 with fusion_count=1, fusion_used_turn, public_known=true.
    let req = e.state.pending_choice().cloned().unwrap();
    e.resolve_fusion_choice("fusion:confirm", req).unwrap();
    assert!(e.state.pending_choice().is_none());

    obs::encode_v3(&e, 0, &mut dec).unwrap();
    obs::encode_v3(&e, 1, &mut opp).unwrap();

    let f_ext = dec[V3_HAND_EXT_OFF];
    assert_eq!(f_ext & 0x0F, 1, "decider sees fusion_count == 1");
    assert_ne!(f_ext & 0x10, 0, "decider sees fusion_used_this_turn");
    assert_ne!(f_ext & 0x20, 0, "decider sees own card is public_known");
    assert_eq!(dec[V3_HAND_EXT_OFF + 1] & 0x20, 0, "unfused KEEP remains private");

    let expected_fuser_u16 = (card(FUSER).index + 1) as u16;
    let opp_slot0 = u16::from_le_bytes([opp[V3_OPP_KNOWN_HAND_OFF], opp[V3_OPP_KNOWN_HAND_OFF + 1]]);
    let opp_slot1 = u16::from_le_bytes([opp[V3_OPP_KNOWN_HAND_OFF + 2], opp[V3_OPP_KNOWN_HAND_OFF + 3]]);
    // The public hand interval groups hidden cards first. Fusion tells
    // the opponent the subject's name but not its old physical position.
    assert_eq!(opp_slot0, 0, "opponent does not see hidden KEEP card");
    assert_eq!(opp_slot1, expected_fuser_u16, "opponent sees fused card in obs_v3");
    assert!(opp[V3_OPP_KNOWN_HAND_OFF + 4..V3_OPP_KNOWN_HAND_OFF + 18].iter().all(|&b| b == 0));
    reversed.begin_fusion(f_id).unwrap();
    let req = reversed.state.pending_choice().cloned().unwrap();
    reversed.resolve_fusion_choice(&format!("hand:{m_id}"), req).unwrap();
    let req = reversed.state.pending_choice().cloned().unwrap();
    reversed.resolve_fusion_choice("fusion:confirm", req).unwrap();
    assert_eq!(reversed.p(0).hand[1].entity_id, f_id);
    assert_eq!(e.p(0).hand[0].entity_id, f_id);
    let mut mirrored = vec![0u8; OBS_V3_SIZE];
    obs::encode_v3(&reversed, 1, &mut mirrored).unwrap();
    assert_eq!(opp, mirrored, "the original position of the subject is private");

    // Mutate p0's hidden card (slot 1, KEEP -> MAT_A): opponent obs_v3 must remain bit-identical.
    let mut e2 = e.clone();
    e2.pm(0).hand[1].definition = card(MAT_A);
    let mut opp2 = vec![0u8; OBS_V3_SIZE];
    obs::encode_v3(&e2, 1, &mut opp2).unwrap();
    assert_eq!(opp, opp2, "changing hidden opponent hand card must not change obs_v3");
}

#[test]
fn board_and_global_ext_flags_encoded_in_obs_v3() {
    load();
    let deck_a = vec![card(KEEP); 40];
    let deck_b = vec![card(MAMMOTH); 40];
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(deck_a, deck_b, 3, 1, 23, cfg);
    e.reset(Some(23)).unwrap();

    let turn = e.state.turn();
    let uid = e.state.allocate_entity_id();
    let mut u = Unit::summon(card(MAMMOTH), uid, CardOrigin::Deck, None);
    u.effect_destroy_immunity = true;
    u.last_words_removed = true;
    u.turn_end_destroy_timings = 1;
    u.targeting_restrictions.push(TargetingRestrictionModifier {
        restriction: TargetingRestriction::CannotBeTargetedByEnemyEffects,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    u.super_evolved_turn = Some(turn);
    u.fused_material_ids.push(999);
    e.pm(0).board.push(BoardCard::Unit(u));

    e.pm(0).hand[0].effect_destroy_immunity = true;
    e.pm(1).super_evolved_this_turn = true;
    e.pm(1).leader_damage_modifiers.push(LeaderDamageModifier {
        modifier_id: 1,
        amount: -1,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
        source_controller: Some(1),
        source_entity_id: None,
        source_card_id: None,
        mode: swb_core::types::LeaderDamageMode::Additive,
    });

    let mut v3 = vec![0u8; OBS_V3_SIZE];
    obs::encode_v3(&e, 0, &mut v3).unwrap();

    assert_ne!(v3[V3_HAND_EXT_OFF] & 0x40, 0, "hand effect_destroy_immunity bit");
    let b0 = v3[V3_BOARD_EXT_OFF];
    assert_ne!(b0 & 0x01, 0, "board effect_destroy_immunity");
    assert_ne!(b0 & 0x02, 0, "board last_words_removed");
    assert_ne!(b0 & 0x04, 0, "board turn_end_destroy_or_banish");
    assert_ne!(b0 & 0x08, 0, "board cannot_be_targeted");
    assert_eq!(b0 & 0x10, 0, "board forces_target not set");
    assert_ne!(b0 & 0x20, 0, "board super_evolved_this_turn");
    assert_ne!(b0 & 0x80, 0, "board has_fused_materials");

    let g = v3[V3_GLOBAL_EXT_OFF];
    assert_ne!(g & 0x01, 0, "op super_evolved_this_turn");
    assert_ne!(g & 0x10, 0, "op leader_damage_modifiers");
    assert_eq!(g & 0x08, 0, "me leader_damage_modifiers not set");
}

#[test]
fn oracle_top3_matches_actual_deck_draws() {
    load();
    let deck_a = vec![card(KEEP); 40];
    let deck_b = vec![card(MAMMOTH); 40];
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(deck_a, deck_b, 3, 1, 29, cfg);
    e.reset(Some(29)).unwrap();

    // Place 3 distinct cards at the TOP (back, drawn via `deck.pop()`) of both decks,
    // and different cards at the BOTTOM (index 0).
    let top_me = [card(FUSER), card(MAT_A), card(DISCARD_AMULET)];
    let top_op = [card(MAT_A), card(FUSER), card(KEEP)];
    e.pm(0).deck.clear();
    e.pm(0).deck.push(swb_core::state::DeckEntry::plain(card(MAMMOTH))); // bottom
    for &c in top_me.iter().rev() {
        e.pm(0).deck.push(swb_core::state::DeckEntry::plain(c));
    }
    e.pm(1).deck.clear();
    e.pm(1).deck.push(swb_core::state::DeckEntry::plain(card(MAMMOTH))); // bottom
    for &c in top_op.iter().rev() {
        e.pm(1).deck.push(swb_core::state::DeckEntry::plain(c));
    }

    let mut oracle = vec![0u8; swb_core::obs::ORACLE_OBS_SIZE];
    obs::encode_oracle(&e, 0, &mut oracle).unwrap();
    for (i, expected) in top_me.iter().enumerate() {
        let got = u16::from_le_bytes([oracle[152 + i * 2], oracle[153 + i * 2]]) as u32;
        assert_eq!(got, expected.index + 1, "own oracle top-{i} must match next draw");
    }
    for (i, expected) in top_op.iter().enumerate() {
        let got = u16::from_le_bytes([oracle[158 + i * 2], oracle[159 + i * 2]]) as u32;
        assert_eq!(got, expected.index + 1, "opp oracle top-{i} must match next draw");
    }

    // Confirm actual draw() pops in that exact order!
    e.pm(0).hand.clear();
    for expected in top_me {
        let drawn = e.draw(0).unwrap().expect("draw succeeds");
        assert_eq!(drawn.card_id, expected.card_id);
    }
}

#[test]
fn graveyard_pagination_encodes_active_page_options() {
    load();
    let deck_a = vec![card(KEEP); 40];
    let deck_b = vec![card(MAMMOTH); 40];
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(deck_a, deck_b, 3, 1, 31, cfg);
    e.reset(Some(31)).unwrap();

    // Populate 20 graveyard entries: first 16 are KEEP, last 4 are MAT_A.
    let mut opts = Vec::new();
    for i in 0..20 {
        let c = if i < 16 { card(KEEP) } else { card(MAT_A) };
        let eid = e.state.allocate_entity_id();
        swb_core::state::hist_mut(&mut e.pm(0).graveyard).push(swb_core::state::GraveyardCard::new(
            c,
            eid,
            0,
            i as i64 + 1,
            "test",
            false,
            CardOrigin::Deck,
            false,
            None,
        ));
        opts.push(swb_core::state::ChoiceOption {
            option_id: format!("gy:{eid}").into(),
            label: c.name.clone(),
            entity_id: Some(eid),
            leader_player_index: None,
        });
    }
    e.state
        .install_scenario_choice(swb_core::state::ChoiceRequest {
            player_index: 0,
            prompt: "graveyard".into(),
            options: opts,
            continuation_id: swb_core::state::ChoiceOrigin::Scenario("test"),
            choice_kind: swb_core::state::ChoiceKind::Graveyard,
            request_id: 1,
            target_count: 1,
            allow_duplicate_targets: false,
            selected_options: vec![],
        })
        .unwrap();

    let mut page0 = vec![0u8; OBS_V3_SIZE];
    let mut page1 = vec![0u8; OBS_V3_SIZE];
    obs::encode_v3_with_page(&e, 0, 0, &mut page0).unwrap();
    obs::encode_v3_with_page(&e, 0, 1, &mut page1).unwrap();

    let p0_slot0 = u16::from_le_bytes([page0[224 + 2], page0[224 + 3]]) as u32;
    let p1_slot0 = u16::from_le_bytes([page1[224 + 2], page1[224 + 3]]) as u32;
    let p1_slot4 = u16::from_le_bytes([page1[224 + 4 * 4 + 2], page1[224 + 4 * 4 + 3]]) as u32;
    assert_eq!(p0_slot0, card(KEEP).index + 1, "page 0 slot 0 must be KEEP");
    assert_eq!(p1_slot0, card(MAT_A).index + 1, "page 1 slot 0 must be MAT_A (option 16)");
    assert_eq!(p1_slot4, 0, "page 1 slot 4 must be empty (only 4 options on page 1)");
}

#[test]
fn live_roundtrip_preserves_stack_restrictions_last_words_and_faiths() {
    load();
    let spec_json = r#"{
        "seed": 7,
        "first": 0,
        "me": {
            "class_id": 3,
            "hp": 18,
            "max_hp": 20,
            "pp": 5,
            "max_pp": 5,
            "turns_started": 5,
            "leader_barrier_charges": 1,
            "followers_evolved_this_match": 2,
            "deck": [10031110, 10031110, 10031110, 10031110, 10031110],
            "board": [
                {"kind": "amulet", "card": 90031210, "stack": 4, "clue_count": 2},
                {"kind": "unit", "card": 10951120, "atk": 2, "hp": 1, "last_words_removed": true, "attack_restrictions": ["cannot_attack"], "granted_last_words_emblems": ["rezeal_goddess_of_nacreheim"]}
            ]
        },
        "opp": {
            "class_id": 4,
            "hp": 20,
            "pp": 4,
            "max_pp": 4,
            "turns_started": 4,
            "deck_count": 5
        }
    }"#;
    let spec: swb_core::search::live::LiveSpec = serde_json::from_str(spec_json).unwrap();
    let env = swb_core::search::live::build(&spec).unwrap();
    let view = swb_core::search::live::view(&env, 0, 7).unwrap();

    assert_eq!(view.me.leader_barrier_charges, 1);
    assert_eq!(view.me.followers_evolved_this_match, 2);
    match &view.me.board[0] {
        swb_core::search::live::LiveBoard::Amulet(a) => {
            assert_eq!(a.stack, 4);
            assert_eq!(a.clue_count, 2);
        }
        _ => panic!("expected amulet"),
    }
    match &view.me.board[1] {
        swb_core::search::live::LiveBoard::Unit(u) => {
            assert!(u.last_words_removed);
            assert_eq!(u.attack_restrictions, vec!["cannot_attack".to_string()]);
            assert_eq!(u.granted_last_words_emblems, vec!["rezeal_goddess_of_nacreheim".to_string()]);
        }
        _ => panic!("expected unit"),
    }
    // Verify 10951120's cannot_attack restriction actually blocks attacks in legal actions!
    let mut env2 = env.clone();
    assert!(
        swb_core::search::plan::legal(&mut env2).iter().all(|&a| !(10..40).contains(&a)),
        "unit with attack_restrictions=['cannot_attack'] must have 0 legal attacks"
    );
}

#[test]
fn invalid_observation_arguments_are_rejected_before_writing() {
    use swb_core::{engine::EngineError, obs_v4};
    load();
    let mut e = Engine::new(vec![card(KEEP); 40], vec![card(MAT_A); 40], 3, 3, 11, GameConfig::official());
    e.reset(None).unwrap();
    type Encoder = fn(&Engine, i64, &mut [u8]) -> Result<(), EngineError>;
    let encoders: [(usize, Encoder); 5] = [
        (OBS_SIZE, obs::encode),
        (OBS_V3_SIZE, obs::encode_v3),
        (obs::ORACLE_OBS_SIZE, obs::encode_oracle),
        (obs_v4::OBS_V4_SIZE, |e, p, out| obs_v4::encode_v4_from_engine(e, p, 0, &Default::default(), out)),
        (obs_v4::ORACLE_V4_SIZE, |e, p, out| obs_v4::encode_oracle_v4(e, p, false, out)),
    ];
    for (size, encode) in encoders {
        let mut out = vec![0xa5; size + 1];
        for seat in [-1, 2, i64::MAX] {
            assert!(matches!(encode(&e, seat, &mut out), Err(EngineError::Illegal(_))));
        }
        assert!(encode(&e, 0, &mut out[..size - 1]).is_err());
        assert!(out.iter().all(|&x| x == 0xa5));
        encode(&e, 0, &mut out).unwrap();
        assert_eq!(out[size], 0xa5);
    }
}
