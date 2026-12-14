#![cfg(feature = "environment")]

//! Comprehensive P0 tests for `obs_v4` (1792 B) and `oracle_v4` (256 B):
//! - P0.1: Explicit `ObsFormat` / `OracleFormat` validation (zero length-sniffing)
//! - P0.2: Field-level JSON schema, full enums, and golden SHA-256 contract
//! - P0.3: Full `ObsV4Unknown` overlay (global/hand/board/action/emblem/4-bit faith + BatchEnv)
//! - P0.4: Multi-predicate `opp_tutor_constraints` + discharge cost semantics + no hand-empty gate
//! - P0.5: `history_masks` (`valid_mask` + `current_turn_mask`)
//! - P0.6: Core match records (`destroyed_followers`, `destroyed_amulets`, `follower_entries`, `banished` causes, 4-bit `gy_cause`)
//! - P0.7: Strict `actions` encoding (legal-only, active-only, non-truncated, choice phase, `Result` error propagation)
//! - P0.8: `4097`-row vocab cap & checked token overflow error
//! - P0.9: Rule-side cleanup (`is_subframe` fingerprint, merge idempotency, unified `initialize_clue`, `clue_merge` banish cause)

use std::path::PathBuf;
use std::sync::Once;

use swb_core::batch::{Bufs, Layout, OracleFormat, Pool, Slot, Step};
use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::env::{Env, ACTION_SIZE, EVOLVE_OFFSET, MODE_PLAY_OFFSET, PLAY_OFFSET};
use swb_core::fingerprint::Fp;
use swb_core::obs::{self, OBS_SIZE, OBS_V3_SIZE, ORACLE_OBS_SIZE};
use swb_core::obs_v4::*;
use swb_core::state::{CardOrigin, Command, CostModifier, DeckEntry, HandCard, Phase};
use swb_core::types::{DeckFilter, EffectKind, Op, OpRef, Ops, TargetKind};

static INIT: Once = Once::new();

fn ensure_bundle() {
    INIT.call_once(|| {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/bundle.json");
        load_bundle(p.to_str().unwrap()).expect("load bundle.json");
    });
}

fn card(id: i64) -> Card {
    bundle().card(id).unwrap_or_else(|| panic!("card {id} not in bundle"))
}

const GOLIATH: i64 = 10001130;
const MAMMOTH: i64 = 10002120;
const CLUE: i64 = 90001210;
const SWORD_KING: i64 = 10624110; // enhance_7 / enhance_8
const JAILER: i64 = 10901110; // accelerate_1 (cost 1)
const UNICORN: i64 = 10962120; // crystallize_1 (cost 1)
const GARDEN: i64 = 10213310; // fusion card
const GUILD: i64 = 10002210; // play: draw_filtered 随从
const SIGIL_TOKEN: i64 = 90031210;

fn make_env(seed: u64) -> Env {
    ensure_bundle();
    let deck = vec![card(GOLIATH); 40];
    let mut env = Env::new(deck.clone(), 2, deck, 2, seed);
    env.reset(seed).unwrap();
    let mut guard = 0;
    while env.core.state.phase() == Phase::Mulligan && guard < 10 {
        let mask = env.action_mask().unwrap();
        let a = mask.iter().position(|&b| b).unwrap();
        env.step(a).unwrap();
        guard += 1;
    }
    env
}

fn push_hand(env: &mut Env, pi: i64, cid: i64, public_known: bool) -> usize {
    let eid = env.core.state.allocate_entity_id();
    let mut hc = HandCard::new(card(cid), eid);
    hc.public_known = public_known;
    let p = env.core.pm(pi);
    p.hand.push(hc);
    p.hand.len() - 1
}

fn read_u16(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}

fn read_u64(buf: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(buf[off..off + 8].try_into().unwrap())
}

// ---------------------------------------------------------------- P0.1

#[test]
fn bufs_explicit_version_validation_rejects_mismatches() {
    let mut obs4 = [0u8; OBS_V4_SIZE];
    let mut or4 = [0u8; ORACLE_V4_SIZE];
    let mut mask = [0u8; ACTION_SIZE];

    let mut good_v4 = Bufs { obs: &mut obs4, oracle: Some(&mut or4), mask: &mut mask, players: None, layout: Layout::V4 };
    assert!(good_v4.validate(1).is_ok());

    // Wrong observation width for V4.
    assert!(Bufs {
        layout: Layout::V4,
        obs: &mut [0; OBS_V3_SIZE],
        oracle: Some(&mut [0; ORACLE_V4_SIZE]),
        mask: &mut [0; ACTION_SIZE],
        players: None
    }
    .validate(1)
    .is_err());

    // Even a correctly sized oracle must have a matching format.
    good_v4.layout.oracle_format = OracleFormat::V3;
    assert!(good_v4.validate(1).is_err());
    let bad_v3_or4 =
        Bufs { layout: Layout { oracle_format: OracleFormat::V4, ..Layout::V3 }, obs: &mut [0; OBS_V3_SIZE], ..good_v4 };
    assert!(bad_v3_or4.validate(1).is_err());

    let unk = ObsV4Unknown::default();
    let bad_v3_unk = Bufs {
        layout: Layout { v4_unknown: Some(&unk), ..Layout::V3 },
        obs: &mut [0; OBS_V3_SIZE],
        oracle: Some(&mut [0; ORACLE_OBS_SIZE]),
        ..bad_v3_or4
    };
    assert!(bad_v3_unk.validate(1).is_err());
    let bad_v2_or =
        Bufs { layout: Layout { oracle_format: OracleFormat::V3, ..Layout::V2 }, obs: &mut [0; OBS_SIZE], ..bad_v3_unk };
    assert!(bad_v2_or.validate(1).is_err());
}

// ---------------------------------------------------------------- P0.2 + P0.8

#[test]
fn schema_field_level_enums_golden_hash_and_vocab_bounds() {
    ensure_bundle();
    let schema = obs_v4_schema_json();
    let sha = obs_v4_schema_sha256();
    assert_eq!(sha.len(), 64);
    assert_eq!(sha, sha256_hex(schema.as_bytes()));

    let v: serde_json::Value = serde_json::from_str(&schema).unwrap();
    assert_eq!(v["version"], 4);
    assert_eq!(v["obs_size"], OBS_V4_SIZE);
    assert_eq!(v["oracle_size"], ORACLE_V4_SIZE);
    assert_eq!(v["vocab"]["pad"], V4_VOCAB_PAD);
    assert_eq!(v["vocab"]["unk"], V4_VOCAB_UNK);
    assert_eq!(v["vocab"]["max_rows"], V4_VOCAB_MAX_ROWS);
    assert_eq!(v["history_window"]["stored_per_side"], 32);
    assert_eq!(v["history_window"]["actor_default_read_per_side"], 12);
    assert!(v["vocab"]["v3_to_v4_warm_start"]["card_rows"].as_str().unwrap().contains("+1"));
    assert!(v["action_space"]["choice_phase_semantics"].as_str().unwrap().contains("AwaitingChoice"));

    // Verify all required enums are present with exact counts.
    let enums = &v["enums"];
    assert_eq!(enums["choice_kind"].as_object().unwrap().len(), 8); // 0=none + 7 ChoiceKind variants
    assert_eq!(enums["choice_option_kind"].as_object().unwrap().len(), 6); // 0=empty + 5 types
    assert!(enums["gy_cause"].as_object().unwrap().len() >= 11);
    assert!(enums["banish_cause"].as_object().unwrap().len() >= 12);
    assert_eq!(enums["history_kind"].as_object().unwrap().len(), 6);
    assert_eq!(enums["runtime_card_type"].as_object().unwrap().len(), 6);
    assert_eq!(enums["format_id"].as_object().unwrap().len(), 3);
    assert_eq!(enums["death_cause"].as_object().unwrap().len(), 10);
    assert_eq!(enums["entry_cause"].as_object().unwrap().len(), 10);
    assert_eq!(v["unknown_masks"]["emblem"].as_object().unwrap().len(), 4);
    assert_eq!(v["unknown_masks"]["faith"].as_object().unwrap().len(), 4);

    // Every non-reserved obs_block and oracle_block must carry field-level definitions.
    for b in v["obs_blocks"].as_array().unwrap() {
        if b["name"] != "reserved" {
            assert!(!b["fields"].as_array().unwrap().is_empty(), "missing fields for {}", b["name"]);
        }
    }
    for b in v["oracle_blocks"].as_array().unwrap() {
        if b["name"] != "reserved" {
            assert!(!b["fields"].as_array().unwrap().is_empty(), "missing oracle fields for {}", b["name"]);
        }
    }

    let fusion = v["obs_blocks"].as_array().unwrap().iter().find(|b| b["name"] == "fusion_progress").unwrap();
    assert_eq!(fusion["offset"], 1677);
    assert_eq!(fusion["slots"], 19);
    assert_eq!(fusion["order"], serde_json::json!(["hand", "board"]));

    let costs = v["obs_blocks"].as_array().unwrap().iter().find(|b| b["name"] == "opponent_hand_cost_changes").unwrap();
    assert_eq!(costs["offset"], 1675);
    assert_eq!(costs["fields"][1]["name"], "public_subtract_amount");

    let bans = v["obs_blocks"].as_array().unwrap().iter().find(|b| b["name"] == "attack_bans").unwrap();
    assert_eq!(bans["offset"], 1665);
    assert_eq!(bans["slots"], V4_BOARD_SLOTS);
    assert_eq!(bans["values"][2], "through_next_turn");
    assert_eq!(bans["fields"][0]["bits"][1]["bit"], 2);

    let damage = v["obs_blocks"].as_array().unwrap().iter().find(|b| b["name"] == "leader_damage").unwrap();
    assert_eq!(damage["offset"], 1663);
    assert_eq!(damage["fields"][0]["name"], "leader_dmg_bonus");
    assert_eq!(damage["order"], serde_json::json!(["own_leader", "enemy_leader"]));

    // The final bit of global_ext_flags now carries the acting side's
    // own previous attack, independent of both current attacks and damage.
    let flags = v["obs_blocks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|block| block["fields"].as_array().into_iter().flatten())
        .find(|f| f["name"] == "global_ext_flags")
        .unwrap();
    assert_eq!(flags["offset"], 31);
    assert!(flags["bits"]
        .as_array()
        .unwrap()
        .iter()
        .any(|bit| bit["name"] == "own_follower_leader_atk_last_turn" && bit["bit"] == 7 && bit["width"] == 1));
    let flags = v["obs_blocks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|block| block["fields"].as_array().into_iter().flatten())
        .find(|f| f["name"] == "act_cost_and_flags")
        .unwrap();
    assert_eq!(flags["offset"], 13);
    for (name, kind, bit, width) in [
        ("activation_cost", "amulet", 0, 5),
        ("permanent_attack_limit_minus_one", "unit", 0, 2),
        ("temporary_attack_limit_minus_one", "unit", 2, 2),
    ] {
        assert!(flags["bits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == name && f["applies_to"] == kind && f["bit"] == bit && f["width"] == width));
    }
    let deficit = v["obs_blocks"].as_array().unwrap().iter().find(|block| block["name"] == "attack_deficit").unwrap();
    assert_eq!(deficit["offset"], 1652);
    assert_eq!(deficit["slots"], 10);
    let pp = v["obs_blocks"].as_array().unwrap().iter().find(|b| b["name"] == "extra_pp").unwrap();
    assert_eq!(pp["offset"], 1662);
    assert_eq!(pp["fields"][0]["bits"].as_array().unwrap().len(), 3);
    let costs = v["obs_blocks"].as_array().unwrap().iter().find(|b| b["name"] == "played_base_costs").unwrap();
    assert_eq!(costs["offset"], 1716);
    assert_eq!(costs["slots"], 2);
    let entries = v["obs_blocks"].as_array().unwrap().iter().find(|b| b["name"] == "entry_progress").unwrap();
    assert_eq!(entries["offset"], 1718);
    assert_eq!(entries["stride"], 4);
    assert_eq!(entries["artifact_names"].as_array().unwrap().len(), 11);
    // Golden SHA-256 lock (update only on intentional schema bump).
    const OBS_V4_SCHEMA_GOLDEN_SHA256: &str = "c74703ac918726e033aedc9d4b076bd6f1e9c878a0943e0e503f189f58738dd0";
    assert_eq!(sha, OBS_V4_SCHEMA_GOLDEN_SHA256, "obs_v4 schema changed! Update golden SHA-256 only intentionally");

    // Vocab JSON & 4097-row bound checks.
    let vocab_str = obs_v4_vocab_json().unwrap();
    let vv: serde_json::Value = serde_json::from_str(&vocab_str).unwrap();
    assert_eq!(vv["count"].as_u64().unwrap() as usize, bundle().cards.len());
    assert_eq!(vv["max_rows"].as_u64().unwrap() as usize, V4_VOCAB_MAX_ROWS);
    assert_eq!(vv["entries"][0][0].as_u64().unwrap(), V4_VOCAB_CARD_OFFSET as u64);

    // Overflow check on `card_token_v4_from_index`: token 4096 ok, token 4097 -> Err!
    assert_eq!(card_token_v4_from_index(GOLIATH, 4094).unwrap(), 4096);
    assert!(card_token_v4_from_index(GOLIATH, 4095).is_err(), "token 4097 must error");
    assert_eq!(card_token_v4_checked(card(GOLIATH)).unwrap(), card(GOLIATH).index as u16 + 2);
}

// ---------------------------------------------------------------- Zero leakage + slot-independent opp_known_hand

#[test]
fn counterfactual_hidden_info_tampering_has_zero_byte_leakage() {
    let mut env = make_env(101);
    let me = env.decision_player();
    let op = 1 - me;

    env.core.pm(op).hand.clear();
    push_hand(&mut env, op, GOLIATH, false);
    push_hand(&mut env, op, CLUE, true);
    push_hand(&mut env, op, MAMMOTH, false);
    push_hand(&mut env, op, JAILER, true);

    let mut base = [0u8; OBS_V4_SIZE];
    encode_v4(&mut env, me, &mut base).unwrap();

    let mut tampered = env.clone();
    for hc in &mut tampered.core.pm(op).hand {
        if !hc.public_known {
            hc.definition = card(UNICORN);
            hc.spellboost_count = 7;
        }
    }
    tampered.core.pm(me).deck.reverse();
    tampered.core.pm(op).deck.reverse();
    for d in &mut tampered.core.pm(op).deck {
        d.card = card(MAMMOTH);
    }
    tampered.core.pm(op).hand.reverse();

    let mut after = [0u8; OBS_V4_SIZE];
    encode_v4(&mut tampered, me, &mut after).unwrap();
    assert_eq!(base, after, "obs_v4 must have zero hidden-information or opp-slot-order leakage");

    let mut expected = [card_token_v4_checked(card(CLUE)).unwrap(), card_token_v4_checked(card(JAILER)).unwrap()];
    expected.sort_unstable();
    assert_eq!(read_u16(&base, V4_OPP_KNOWN_HAND_OFF), expected[0]);
    assert_eq!(read_u16(&base, V4_OPP_KNOWN_HAND_OFF + 2), expected[1]);
    assert_eq!(read_u16(&base, V4_OPP_KNOWN_HAND_OFF + 4), 0);
}

// ---------------------------------------------------------------- P0.7: Strict actions + Result

#[test]
fn actions_block_is_strictly_legal_active_only_and_propagates_errors() {
    let mut env = make_env(202);
    let cp = env.core.current_player();
    let op = 1 - cp;
    env.core.pm(cp).hand.clear();
    env.core.pm(cp).mana = 7;
    env.core.pm(cp).max_mana = 7;

    // Slot 0: Sword King (enhance_7 at 7 PP -> legal)
    push_hand(&mut env, cp, SWORD_KING, false);
    // Slot 1: Mammoth (cost 7 -> legal at 7 PP, illegal at 2 PP!)
    let h_mam = push_hand(&mut env, cp, MAMMOTH, false);
    let h_jail = push_hand(&mut env, cp, JAILER, false);
    let h_uni = push_hand(&mut env, cp, UNICORN, false);

    // Put a Clue amulet on board slot 0.
    let h_clue = push_hand(&mut env, cp, CLUE, false);
    env.core.apply(&Command::PlayCard { player_index: cp, hand_index: h_clue as i64, mode_id: "normal".into() }).unwrap();
    env.core.pm(cp).mana = 7;

    let mut obs7 = [0u8; OBS_V4_SIZE];
    let mask7 = env.action_mask().unwrap();
    encode_v4(&mut env, cp, &mut obs7).unwrap();

    // Legal enhance_7 in MODE_PLAY_OFFSET + 0
    assert!(mask7[MODE_PLAY_OFFSET]);
    assert_eq!(obs7[V4_ACTIONS_OFF + MODE_PLAY_OFFSET * 2], 7);
    assert_ne!(obs7[V4_ACTIONS_OFF + MODE_PLAY_OFFSET * 2 + 1] & ACT_FLAG_ENHANCE, 0);

    // Legal Mammoth play at 7 PP
    assert!(mask7[PLAY_OFFSET + h_mam]);
    assert_eq!(obs7[V4_ACTIONS_OFF + (PLAY_OFFSET + h_mam) * 2], 7);

    // Legal ActivateAmulet at EVOLVE_OFFSET
    assert!(mask7[EVOLVE_OFFSET]);
    assert_eq!(obs7[V4_ACTIONS_OFF + EVOLVE_OFFSET * 2], 1);
    assert_ne!(obs7[V4_ACTIONS_OFF + EVOLVE_OFFSET * 2 + 1] & ACT_FLAG_ACTIVATE, 0);

    // Non-decision perspective (opponent) MUST have ALL-ZERO actions!
    let mut obs_op = [0u8; OBS_V4_SIZE];
    encode_v4(&mut env, op, &mut obs_op).unwrap();
    assert!(
        obs_op[V4_ACTIONS_OFF..V4_ACTIONS_OFF + V4_ACTIONS_SLOTS * 2].iter().all(|&b| b == 0),
        "non-decision perspective must not populate actions metadata"
    );

    // Truncated env MUST have ALL-ZERO actions!
    let mut env_trunc = env.clone();
    env_trunc.truncated = true;
    let mut obs_trunc = [0u8; OBS_V4_SIZE];
    encode_v4(&mut env_trunc, cp, &mut obs_trunc).unwrap();
    assert!(
        obs_trunc[V4_ACTIONS_OFF..V4_ACTIONS_OFF + V4_ACTIONS_SLOTS * 2].iter().all(|&b| b == 0),
        "truncated env must not populate actions metadata"
    );

    // At 2 PP: Mammoth (cost 7) is ILLEGAL -> its PLAY_OFFSET slot MUST be (0, 0), NOT stale 7!
    let mut env2 = env.clone();
    env2.core.pm(cp).mana = 2;
    env2.core.pm(cp).max_mana = 2;
    let mask2 = env2.action_mask().unwrap();
    let mut obs2 = [0u8; OBS_V4_SIZE];
    encode_v4(&mut env2, cp, &mut obs2).unwrap();
    assert!(!mask2[PLAY_OFFSET + h_mam]);
    assert_eq!(obs2[V4_ACTIONS_OFF + (PLAY_OFFSET + h_mam) * 2], 0, "illegal play slot must be 0");
    assert_eq!(obs2[V4_ACTIONS_OFF + (PLAY_OFFSET + h_mam) * 2 + 1], 0);
    // Accelerate & Crystallize are legal at 2 PP
    assert!(mask2[MODE_PLAY_OFFSET + h_jail * 3]);
    assert_eq!(obs2[V4_ACTIONS_OFF + (MODE_PLAY_OFFSET + h_jail * 3) * 2], 1);
    assert_ne!(obs2[V4_ACTIONS_OFF + (MODE_PLAY_OFFSET + h_jail * 3) * 2 + 1] & ACT_FLAG_ACCELERATE, 0);
    assert!(mask2[MODE_PLAY_OFFSET + h_uni * 3]);
    assert_eq!(obs2[V4_ACTIONS_OFF + (MODE_PLAY_OFFSET + h_uni * 3) * 2], 1);
    assert_ne!(obs2[V4_ACTIONS_OFF + (MODE_PLAY_OFFSET + h_uni * 3) * 2 + 1] & ACT_FLAG_CRYSTALLIZE, 0);

    // At 8 PP: Sword King slot 0 shifts to enhance_8 (cost 8).
    let mut env8 = env.clone();
    env8.core.pm(cp).mana = 8;
    env8.core.pm(cp).max_mana = 8;
    let mut obs8 = [0u8; OBS_V4_SIZE];
    encode_v4(&mut env8, cp, &mut obs8).unwrap();
    assert_eq!(obs8[V4_ACTIONS_OFF + MODE_PLAY_OFFSET * 2], 8);
    assert_ne!(obs8[V4_ACTIONS_OFF + MODE_PLAY_OFFSET * 2 + 1] & ACT_FLAG_ENHANCE, 0);

    // Fusion action flag.
    let mut env_f = make_env(203);
    let fcp = env_f.core.current_player();
    env_f.core.pm(fcp).hand.clear();
    let hg = push_hand(&mut env_f, fcp, GARDEN, false);
    push_hand(&mut env_f, fcp, 10011110, false);
    let mut obs_f = [0u8; OBS_V4_SIZE];
    encode_v4(&mut env_f, fcp, &mut obs_f).unwrap();
    assert_ne!(obs_f[V4_ACTIONS_OFF + (MODE_PLAY_OFFSET + hg * 3) * 2 + 1] & ACT_FLAG_FUSION, 0);

    // Too-small buffer returns Err instead of silently panicking/truncating.
    let mut tiny = [0u8; 64];
    assert!(encode_v4(&mut env, cp, &mut tiny).is_err());
}

// ---------------------------------------------------------------- P0.4: Full tutor predicates + discharge semantics + no hand-empty gate

#[test]
fn opp_tutor_multi_predicate_discharge_and_no_hand_empty_gate() {
    let mut env = make_env(303);
    let op = env.core.current_player();
    let viewer = 1 - op;

    // 1. Real tutor via 10002210 冒险者公会 (play: draw_filtered 随从).
    env.core.pm(op).mana = 10;
    env.core.pm(op).max_mana = 10;
    env.core.pm(op).deck = vec![DeckEntry::plain(card(GOLIATH)); 10].into();
    let hg = push_hand(&mut env, op, GUILD, false);
    env.core.apply(&Command::PlayCard { player_index: op, hand_index: hg as i64, mode_id: "normal".into() }).unwrap();
    let mut obs1 = [0u8; OBS_V4_SIZE];
    encode_v4(&mut env, viewer, &mut obs1).unwrap();
    assert_eq!(read_u16(&obs1, V4_OPP_TUTOR_OFF), card_token_v4_checked(card(GUILD)).unwrap());
    assert_eq!(obs1[V4_OPP_TUTOR_OFF + 4], 0x01); // follower mask

    // 2. Remove hand-empty gate verification: even if op.hand is emptied synthetically,
    // obs_v4 still reflects `public_tutors` directly without hiding it behind an encoder gate.
    let mut empty_hand_env = env.clone();
    empty_hand_env.core.pm(op).hand.clear();
    let mut obs_empty = [0u8; OBS_V4_SIZE];
    encode_v4(&mut empty_hand_env, viewer, &mut obs_empty).unwrap();
    assert_eq!(read_u16(&obs_empty, V4_OPP_TUTOR_OFF), card_token_v4_checked(card(GUILD)).unwrap());

    // 3. Multi-predicate tutor: class_id=0, exact_card=GOLIATH, life 4..=6, cost 4..=4, keyword="守护", base_cost=true.
    let df = DeckFilter {
        card_type: Some("随从".into()),
        class_id: Some(0),
        card_id: Some(GOLIATH),
        card_ids: vec![GOLIATH, MAMMOTH],
        card_name: Some(card(GOLIATH).name.clone()),
        cost_min: Some(4),
        cost_max: Some(4),
        costs: vec![4],
        life_min: Some(4),
        life_max: Some(6),
        keyword: Some("守护".into()),
        base_cost: true,
        ..Default::default()
    };
    env.core.record_public_tutor(op, &df);

    let mut obs_mp = [0u8; OBS_V4_SIZE];
    encode_v4(&mut env, viewer, &mut obs_mp).unwrap();
    // Newest constraint sits in slot 0 of opp_tutor_constraints!
    assert_eq!(read_u16(&obs_mp, V4_OPP_TUTOR_OFF + 2), card_token_v4_checked(card(GOLIATH)).unwrap());
    assert_eq!(obs_mp[V4_OPP_TUTOR_OFF + 4], 0x01); // follower
    assert_eq!(obs_mp[V4_OPP_TUTOR_OFF + 5], 0); // class_id = 0
    assert_eq!(obs_mp[V4_OPP_TUTOR_OFF + 6], 4); // cost_min = 4
    assert_eq!(obs_mp[V4_OPP_TUTOR_OFF + 7], 4); // cost_max = 4
    assert_eq!(obs_mp[V4_OPP_TUTOR_OFF + 8], 4); // life_min = 4
    assert_eq!(obs_mp[V4_OPP_TUTOR_OFF + 9], 6); // life_max = 6
    let fl = obs_mp[V4_OPP_TUTOR_OFF + 11];
    assert_ne!(fl & (1 << 0), 0); // active
    assert_ne!(fl & (1 << 2), 0); // has_keyword
    assert_ne!(fl & (1 << 3), 0); // has_exact_card
    assert_ne!(fl & (1 << 4), 0); // has_card_ids_or_name
    assert_ne!(fl & (1 << 5), 0); // base_cost_only
    assert_ne!(fl & (1 << 6), 0); // has_costs_list
    assert_ne!(fl & (1 << 7), 0); // has_life_filter

    // Playing MAMMOTH (cost 7, no Ward) must NOT discharge the GOLIATH multi-predicate constraint!
    let hm = push_hand(&mut env, op, MAMMOTH, false);
    env.core.apply(&Command::PlayCard { player_index: op, hand_index: hm as i64, mode_id: "normal".into() }).unwrap();
    // It discharged the older generic follower constraint (GUILD), leaving the multi-predicate GOLIATH constraint!
    assert_eq!(env.core.public_tutors.len(), 1);
    assert_eq!(env.core.public_tutors[0].exact_card, card_token_v4_checked(card(GOLIATH)).unwrap());

    // Playing a cost-reduced GOLIATH (cost modified 4 -> 2, base_cost=4) MUST discharge the base_cost=true constraint!
    let hg2 = push_hand(&mut env, op, GOLIATH, false);
    let mut printed = env.clone();
    printed.core.pm(op).mana = 10;
    printed.core.apply(&Command::PlayCard { player_index: op, hand_index: hg2 as i64, mode_id: "normal".into() }).unwrap();
    assert!(printed.core.public_tutors.is_empty());
    assert_eq!(printed.core.p(op).mana, 6);

    env.core.pm(op).hand[hg2].cost_modifiers.push(CostModifier {
        modifier_id: 9999,
        mode: swb_core::types::CostChangeMode::Subtract,
        amount: 2,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    env.core.pm(op).mana = 10;
    assert_eq!(env.core.p(op).hand[hg2].definition.cost, 4);
    assert_eq!(env.core.p(op).hand[hg2].current_cost(), 2);
    env.core.apply(&Command::PlayCard { player_index: op, hand_index: hg2 as i64, mode_id: "normal".into() }).unwrap();
    assert_eq!(env.core.p(op).mana, 8);
    assert!(env.core.public_tutors.is_empty(), "cost-reduced GOLIATH must satisfy base_cost=4 predicate and discharge");
}

// ---------------------------------------------------------------- P0.5 + P0.6: History masks + Core match records

#[test]
fn history_masks_and_core_match_records_are_encoded() {
    let mut env = make_env(350);
    let p0 = env.core.current_player();
    let p1 = 1 - p0;
    env.core.pm(p0).mana = 10;
    env.core.pm(p0).max_mana = 10;

    // 1. Play GOLIATH from hand (records follower_entries play + history event on turn 1).
    let hg = push_hand(&mut env, p0, GOLIATH, false);
    env.core.apply(&Command::PlayCard { player_index: p0, hand_index: hg as i64, mode_id: "normal".into() }).unwrap();
    let u_id = env.core.p(p0).board[0].entity_id();

    // 2. Play 10962120 Unicorn via crystallize_1 (cost 1 -> amulet with play_mode_id = crystallize_1) and destroy it.
    env.core.pm(p0).mana = 1; // < base cost so crystallize_1 is playable
    let hu = push_hand(&mut env, p0, UNICORN, false);
    env.core
        .apply(&Command::PlayCard { player_index: p0, hand_index: hu as i64, mode_id: "crystallize_1".into() })
        .unwrap();
    let am_id = env.core.p(p0).board.iter().find(|e| !e.is_unit()).unwrap().entity_id();
    env.core.find_board_entity_mut(am_id).unwrap().as_amulet_mut().unwrap().pending_destroy = true;
    env.core.find_unit_mut(u_id).unwrap().health = 0;
    env.core.stabilize().unwrap();

    // 3. Play two Clue amulets -> clue_merge banish cause!
    env.core.pm(p0).mana = 10;
    let hc1 = push_hand(&mut env, p0, CLUE, false);
    env.core.apply(&Command::PlayCard { player_index: p0, hand_index: hc1 as i64, mode_id: "normal".into() }).unwrap();
    let hc2 = push_hand(&mut env, p0, CLUE, false);
    env.core.apply(&Command::PlayCard { player_index: p0, hand_index: hc2 as i64, mode_id: "normal".into() }).unwrap();

    // 4. Play two Earth Sigils -> earth_sigil_merge banish cause!
    let hs1 = push_hand(&mut env, p0, SIGIL_TOKEN, false);
    env.core.apply(&Command::PlayCard { player_index: p0, hand_index: hs1 as i64, mode_id: "normal".into() }).unwrap();
    let hs2 = push_hand(&mut env, p0, SIGIL_TOKEN, false);
    env.core.apply(&Command::PlayCard { player_index: p0, hand_index: hs2 as i64, mode_id: "normal".into() }).unwrap();

    let mut obs_t1 = [0u8; OBS_V4_SIZE];
    encode_v4(&mut env, p0, &mut obs_t1).unwrap();

    // P0.5: history_masks on current turn -> valid_mask == current_turn_mask != 0!
    let valid1 = read_u64(&obs_t1, V4_HISTORY_MASKS_OFF);
    let cur1 = read_u64(&obs_t1, V4_HISTORY_MASKS_OFF + 8);
    assert_ne!(valid1, 0);
    assert_eq!(valid1, cur1, "all turn-1 events must be marked in both valid_mask and current_turn_mask");

    // Advance turn -> previous-turn events stay in valid_mask, drop from current_turn_mask!
    env.core.apply(&Command::EndTurn { player_index: p0 }).unwrap();
    let mut obs_t2 = [0u8; OBS_V4_SIZE];
    encode_v4(&mut env, p1, &mut obs_t2).unwrap();
    let valid2 = read_u64(&obs_t2, V4_HISTORY_MASKS_OFF);
    let cur2 = read_u64(&obs_t2, V4_HISTORY_MASKS_OFF + 8);
    assert_ne!(valid2, 0);
    assert_eq!(cur2, 0, "no events on new turn yet -> current_turn_mask must be 0");

    // P0.6: Check destroyed_followers, destroyed_amulets (crystallized!), follower_entries (incl. crystallize re-entry!), banished causes!
    assert_eq!(obs_t1[V4_GLOBALS_OFF + 77], 1, "own_destroyed_followers_total");
    assert_eq!(obs_t1[V4_GLOBALS_OFF + 79], 1, "own_destroyed_amulets_total");
    assert_eq!(obs_t1[V4_GLOBALS_OFF + 81], 2, "own_follower_entries_total (Goliath play + Unicorn crystallize re-entry)");

    assert_eq!(read_u16(&obs_t1, V4_DESTROYED_FOLLOWERS_OFF), card_token_v4_checked(card(GOLIATH)).unwrap());
    assert_eq!(obs_t1[V4_DESTROYED_FOLLOWERS_OFF + 2] & 0x0F, 2); // DeathCause::ZeroHealth = 2

    assert_eq!(read_u16(&obs_t1, V4_DESTROYED_AMULETS_OFF), card_token_v4_checked(card(UNICORN)).unwrap());
    assert_ne!(obs_t1[V4_DESTROYED_AMULETS_OFF + 2] & (1 << 4), 0, "crystallized bit must be set");

    // follower_entries newest-first: slot 0 = UNICORN (effect_summon via crystallize LW), slot 1 = GOLIATH (play)
    assert_eq!(read_u16(&obs_t1, V4_FOLLOWER_ENTRIES_OFF), card_token_v4_checked(card(UNICORN)).unwrap());
    assert_eq!(obs_t1[V4_FOLLOWER_ENTRIES_OFF + 2] & 0x0F, 2); // entry_cause = effect_summon (2)
    assert_eq!(obs_t1[V4_FOLLOWER_ENTRIES_OFF + 2] & (1 << 5), 0); // not from_hand_play
    assert_eq!(
        read_u16(&obs_t1, V4_FOLLOWER_ENTRIES_OFF + V4_FOLLOWER_ENTRIES_STRIDE),
        card_token_v4_checked(card(GOLIATH)).unwrap()
    );
    assert_eq!(obs_t1[V4_FOLLOWER_ENTRIES_OFF + V4_FOLLOWER_ENTRIES_STRIDE + 2] & 0x0F, 1); // entry_cause = play (1)
    assert_ne!(obs_t1[V4_FOLLOWER_ENTRIES_OFF + V4_FOLLOWER_ENTRIES_STRIDE + 2] & (1 << 5), 0); // from_hand_play

    // Banished newest-first: slot 0 = earth_sigil_merge (cause 2), slot 1 = clue_merge (cause 1)!
    assert_eq!(read_u16(&obs_t1, V4_BANISHED_OFF), card_token_v4_checked(card(SIGIL_TOKEN)).unwrap());
    assert_eq!(obs_t1[V4_BANISHED_OFF + 2] & 0x0F, 2, "earth_sigil_merge banish cause");
    assert_eq!(read_u16(&obs_t1, V4_BANISHED_OFF + V4_BANISHED_STRIDE), card_token_v4_checked(card(CLUE)).unwrap());
    assert_eq!(obs_t1[V4_BANISHED_OFF + V4_BANISHED_STRIDE + 2] & 0x0F, 1, "clue_merge banish cause");
}

// ---------------------------------------------------------------- P0.3: Full ObsV4Unknown + Oracle v4

#[test]
fn full_unknown_masks_including_emblem_and_4bit_faith_and_oracle_v4() {
    let mut env = make_env(404);
    let me = env.decision_player();
    let op = 1 - me;

    env.core.summon_follower_to_board(me, card(GOLIATH), "effect_summon", CardOrigin::Token).unwrap();

    let mut unk = ObsV4Unknown {
        format_id: 2, // TakeTwo
        global_unknown: UNK_GLOBAL_HISTORY | UNK_GLOBAL_GRAVEYARD,
        ..Default::default()
    };
    unk.hand_unknown[0] = UNK_HAND_COST | UNK_HAND_SPELLBOOST;
    unk.board_unknown[0] = UNK_BOARD_WARD | UNK_BOARD_PROTECTION;
    unk.action_unknown[PLAY_OFFSET] = UNK_ACTION_UNVERIFIED | UNK_ACTION_COST;
    unk.emblem_unknown[0] = UNK_EMBLEM_COUNTDOWN | UNK_EMBLEM_REMAINING;
    // Set two distinct faith unknown bits on slot 0 (must NOT collapse to 1 bool!).
    unk.faith_unknown[0] = UNK_FAITH_VALUE | UNK_FAITH_GRANTED;
    unk.faith_unknown[1] = UNK_FAITH_MODE_BONUS | UNK_FAITH_PRESENCE;

    let mut buf = [0u8; OBS_V4_SIZE];
    encode_v4_with_unknown(&mut env, me, &unk, &mut buf).unwrap();

    assert_eq!(buf[V4_GLOBALS_OFF], OBS_V4_VERSION);
    assert_eq!(buf[V4_GLOBALS_OFF + 1], 2);
    assert_eq!(buf[V4_GLOBALS_OFF + 74], UNK_GLOBAL_HISTORY | UNK_GLOBAL_GRAVEYARD);
    assert_eq!(buf[V4_HAND_OFF + 9], UNK_HAND_COST | UNK_HAND_SPELLBOOST);
    assert_eq!(buf[V4_BOARD_OFF + 15], UNK_BOARD_WARD | UNK_BOARD_PROTECTION);
    assert_eq!(buf[V4_ACTIONS_OFF + PLAY_OFFSET * 2], 255);
    assert_eq!(
        buf[V4_ACTIONS_OFF + PLAY_OFFSET * 2 + 1] & (ACT_FLAG_UNVERIFIED | ACT_FLAG_COST_UNKNOWN),
        ACT_FLAG_UNVERIFIED | ACT_FLAG_COST_UNKNOWN
    );
    // Faith slot 0 & 1 preserve exact 4-bit unknown nibble in bits 4..8!
    assert_eq!(buf[V4_FAITH_OFF + 5] >> 4, UNK_FAITH_VALUE | UNK_FAITH_GRANTED);
    assert_eq!(buf[V4_FAITH_OFF + V4_FAITH_STRIDE + 5] >> 4, UNK_FAITH_MODE_BONUS | UNK_FAITH_PRESENCE);

    // Oracle v4: default include_top_deck=false MUST zero OV4_TOP_DECK_OFF..+12.
    let mut or_default = [0u8; ORACLE_V4_SIZE];
    encode_oracle_v4(&env.core, me, false, &mut or_default).unwrap();
    assert!(or_default[OV4_TOP_DECK_OFF..OV4_TOP_DECK_OFF + 12].iter().all(|&b| b == 0));
    assert_eq!(or_default[OV4_THREAT_OFF + 11], 0);
    assert_eq!(read_u16(&or_default, OV4_OPP_HAND_OFF), card_token_v4_checked(env.core.p(op).hand[0].definition).unwrap());

    let mut or_top = [0u8; ORACLE_V4_SIZE];
    encode_oracle_v4(&env.core, me, true, &mut or_top).unwrap();
    assert_eq!(or_top[OV4_THREAT_OFF + 11], 1);
    assert_ne!(read_u16(&or_top, OV4_TOP_DECK_OFF), 0);
}

// ---------------------------------------------------------------- BatchEnv v4 with format_id & unknown + v3 invariance

#[test]
fn batch_env_v4_explicit_format_unknown_and_v3_invariance() {
    ensure_bundle();
    let deck = vec![card(GOLIATH); 40];
    let n = 4usize;
    let slots: Vec<Slot> =
        (0..n).map(|i| Slot::new(Env::new(deck.clone(), 2, deck.clone(), 2, 500 + i as u64), 500 + i as u64)).collect();
    let pool = Pool::new(slots, 2);

    let unk = ObsV4Unknown { format_id: 2, global_unknown: UNK_GLOBAL_DECK, ..Default::default() };

    let mut obs4 = vec![0u8; n * OBS_V4_SIZE];
    let mut or4 = vec![0u8; n * ORACLE_V4_SIZE];
    let mut mask = vec![0u8; n * ACTION_SIZE];
    let mut dp = vec![0u8; n];
    let layout = Layout { v4_unknown: Some(&unk), format_id: 2, ..Layout::V4 };
    pool.reset(0..n, Bufs { layout, obs: &mut obs4, oracle: Some(&mut or4), mask: &mut mask, players: Some(&mut dp) })
        .unwrap();

    let mut single = Env::new(deck.clone(), 2, deck.clone(), 2, 500);
    single.reset(500).unwrap();
    let mut ref_obs4 = [0u8; OBS_V4_SIZE];
    let mut ref_or4 = [0u8; ORACLE_V4_SIZE];
    let sdp = single.decision_player();
    encode_v4_with_unknown(&mut single, sdp, &unk, &mut ref_obs4).unwrap();
    encode_oracle_v4(&single.core, sdp, false, &mut ref_or4).unwrap();
    assert_eq!(&obs4[..OBS_V4_SIZE], &ref_obs4[..]);
    assert_eq!(&or4[..ORACLE_V4_SIZE], &ref_or4[..]);
    assert_eq!(obs4[V4_GLOBALS_OFF + 1], 2);
    assert_eq!(obs4[V4_GLOBALS_OFF + 74], UNK_GLOBAL_DECK);
    assert_eq!(dp[0], sdp as u8);

    // Step 1 valid action per lane.
    let acts: Vec<i64> =
        (0..n).map(|i| mask[i * ACTION_SIZE..(i + 1) * ACTION_SIZE].iter().position(|&v| v != 0).unwrap() as i64).collect();
    let mut rew = vec![0f32; n];
    let mut done = vec![0u8; n];
    pool.step(
        0..n,
        Bufs { layout, obs: &mut obs4, oracle: Some(&mut or4), mask: &mut mask, players: Some(&mut dp) },
        Step { actions: &acts, reward: &mut rew, done: &mut done },
    )
    .unwrap();
    assert_eq!(obs4[V4_GLOBALS_OFF], OBS_V4_VERSION);

    // Verify v3 path via BatchEnv remains untouched.
    let mut obs3 = vec![0u8; n * OBS_V3_SIZE];
    let mut or3 = vec![0u8; n * ORACLE_OBS_SIZE];
    pool.reset(
        0..n,
        Bufs { layout: Layout::V3, obs: &mut obs3, oracle: Some(&mut or3), mask: &mut mask, players: Some(&mut dp) },
    )
    .unwrap();
    assert_eq!(obs3[296], obs::OBS_VERSION);
}

// ---------------------------------------------------------------- P0.9: Rule-side cleanup tests

#[test]
fn rule_cleanup_is_subframe_fingerprint_merge_idempotency_and_unified_initialize_clue() {
    let mut env = make_env(606);
    let cp = env.core.current_player();
    let op = 1 - cp;

    // 1. merge_stacking_amulet / merge_clue idempotency.
    env.core.pm(cp).mana = 10;
    let h1 = push_hand(&mut env, cp, CLUE, false);
    env.core.apply(&Command::PlayCard { player_index: cp, hand_index: h1 as i64, mode_id: "normal".into() }).unwrap();
    let h2 = push_hand(&mut env, cp, CLUE, false);
    env.core.apply(&Command::PlayCard { player_index: cp, hand_index: h2 as i64, mode_id: "normal".into() }).unwrap();
    let surviving_id = env.core.p(cp).board[0].entity_id();
    let ev_before = env.core.events_emitted;
    let fp_before = Fp { e: &env.core }.fingerprint();
    env.core.merge_stacking_amulet(surviving_id, cp).unwrap();
    env.core.merge_clue(surviving_id, cp).unwrap();
    assert_eq!(env.core.events_emitted, ev_before, "repeated merge must be a pure no-op");
    assert_eq!(Fp { e: &env.core }.fingerprint(), fp_before);

    // 2. is_subframe appears in fingerprint when a subframe is paused on effect_stack.
    let _enemy = env.core.summon_follower_to_board(op, card(GOLIATH), "effect_summon", CardOrigin::Token).unwrap();
    let op_dmg = Op::new(EffectKind::DamageUnit, TargetKind::EnemyUnit);
    let mut op_cond = Op::new(EffectKind::Conditional, TargetKind::OwnLeader);
    op_cond.then_operations = Ops::from(vec![OpRef::new(op_dmg)]);
    env.core
        .start_effects(card(CLUE), None, Ops::from(vec![OpRef::new(op_cond)]), cp, "outer", Default::default())
        .unwrap();
    assert!(env.core.state.pending_choice().is_some());
    let fp = Fp { e: &env.core }.fingerprint();
    let frames = fp["state"]["effect_stack"].as_array().unwrap();
    assert_eq!(frames.len(), 2);
    assert!(frames[0].get("is_subframe").is_none(), "outer frame must omit is_subframe");
    assert_eq!(frames[1]["is_subframe"], true, "subframe must serialize is_subframe=true in fingerprint");

    // 3. Unified initialize_clue defers merge onto outer frame (not subframe) while active.
    let eid = env.core.state.allocate_entity_id();
    let am = swb_core::state::Amulet::new(card(CLUE), eid, CardOrigin::Token);
    env.core.pm(cp).board.push(swb_core::state::BoardCard::Amulet(am));
    let board_before = env.core.p(cp).board.len();
    env.core.initialize_clue(eid, cp).unwrap();
    assert_eq!(env.core.p(cp).board.len(), board_before, "initialize_clue inside active frame must defer merge");
    assert!(
        env.core.state.effect_stack()[0].deferred_merges.contains(&(eid, cp)),
        "initialize_clue must register deferred merge on outer (non-subframe) frame"
    );
}

#[test]
fn action_partitions_reject_unrepresentable_positions_before_enumeration() {
    use swb_core::state::{Amulet, BoardCard};
    ensure_bundle();
    let deck = vec![card(SWORD_KING); 40];
    let mut env = Env::new(deck.clone(), 2, deck, 2, 7);
    env.core.cfg.enable_mulligan = false;
    env.core.cfg.starting_hand = 9;
    env.reset(7).unwrap();
    let pi = env.decision_player();
    env.core.pm(pi).mana = 10;
    let mask = env.action_mask().unwrap();
    assert!(mask[MODE_PLAY_OFFSET + 8 * 3]);
    assert!(!mask[swb_core::env::SUPER_EVOLVE_OFFSET]);
    for n in [10, 12] {
        let mut bad = env.clone();
        bad.core.cfg.max_hand = n;
        bad.core.cfg.starting_hand = n;
        assert!(bad.reset(7).is_err());
        assert!(bad.action_mask().is_err());
        // A custom kernel can still deal this hand. The fixed ABI must reject it.
        bad.core.reset(Some(7)).unwrap();
        bad.core.pm(pi).mana = 10;
        bad.core.cfg.max_hand = 9;
        assert_unrepresentable(&mut bad);
    }
    env.core.cfg.max_board = 6;
    assert!(env.reset(7).is_err());
    env.core.cfg.max_board = 5;
    for owner in [0, 1] {
        let mut bad = env.clone();
        bad.action_mask().unwrap();
        for _ in 0..6 {
            let id = bad.core.state.allocate_entity_id();
            bad.core.pm(owner).board.push(BoardCard::Amulet(Amulet::new(card(CLUE), id, CardOrigin::Deck)));
        }
        assert_unrepresentable(&mut bad);
    }
}

fn assert_unrepresentable(env: &mut Env) {
    assert!(env.action_mask().is_err());
    assert!(env.legal_commands_cached().is_err());
    assert!(env.step(0).is_err());
    for pi in [0, 1] {
        let mut out = [0; OBS_V4_SIZE];
        assert!(encode_v4(env, pi, &mut out).is_err());
        assert!(encode_v4_from_engine(&env.core, pi, 0, &ObsV4Unknown::default(), &mut out).is_err());
    }
}

#[test]
fn same_length_history_edits_follow_owners_in_both_views_and_leave_siblings_untouched() {
    use swb_core::state::{hist_mut, DeathCause, PubCard};
    let mut original = make_env(7);
    let e = &mut original.core;
    e.public_log = Default::default();
    for _ in 0..40 {
        hist_mut(&mut e.public_log).push(PubCard { owner: 0, kind: 1, turn: 1, card: 1 });
        e.record_destroyed_follower(0, card(GOLIATH), DeathCause::ZeroHealth, false, false, CardOrigin::Deck, None);
        e.record_destroyed_amulet(
            0,
            card(CLUE),
            DeathCause::EffectDestroy,
            false,
            false,
            CardOrigin::Deck,
            None,
            None,
            None,
        );
        e.record_follower_entry(0, card(GOLIATH), "play");
    }
    let mut edited = original.clone();
    let e = &mut edited.core;
    hist_mut(&mut e.public_log)[0].owner = 1;
    hist_mut(&mut e.state.destroyed_followers)[0].owner = 1;
    hist_mut(&mut e.state.destroyed_amulets)[0].owner = 1;
    hist_mut(&mut e.state.follower_entries)[0].owner = 1;
    for (env, totals) in [(&mut edited, [39, 1]), (&mut original, [40, 0])] {
        for pi in [0, 1] {
            let mut raw = [0; OBS_V4_SIZE];
            encode_v4_from_engine(&env.core, pi, 0, &ObsV4Unknown::default(), &mut raw).unwrap();
            env.invalidate_decision();
            let mut out = [0; OBS_V4_SIZE];
            encode_v4(env, pi, &mut out).unwrap();
            assert_eq!(raw, out);
            let expected = if pi == 0 { totals } else { [totals[1], totals[0]] };
            for off in [75, 77, 79, 81] {
                assert_eq!(out[off..off + 2], expected);
            }
        }
    }
}
