//! Field-level verification of exact hand/deck copy runtime preservation,
//! cross-player fusion material lookup, transform reset, restore_removed_keywords
//! transfer to board, and fingerprint completeness.
//!
//! Rule status: that "复制卡牌" keeps the source's runtime (cost/stat modifiers,
//! spellboost count, keywords) is inferred from card text ("exact copy"), not
//! live-verified. These tests lock the mechanism (every field carried, modifier ids
//! reallocated), not a verified client rule.

use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::engine::{Engine, GameConfig};
use swb_core::fingerprint::Fp;
use swb_core::kw::Rt;
use swb_core::state::*;

const SAVIOR_SPELL: i64 = 10802310; // 救世的英姿: CopyToHand(RandomEnemyHand)
const SKY_AXE: i64 = 90074320; // 天斧深渊: CopyToHand(OwnUnit)
const FUSER: i64 = 10933110; // 陶醉的才女: fuses any card
const MAT_A: i64 = 10032120; // 魔焰毁灭者 (Spellboost cost reduction)
const KEEP: i64 = 10031110; // 闪光魔法剑士
const MAMMOTH: i64 = 10002120;
const WARD_FOLLOWER: i64 = 10001120; // 圣盾骑士 / Ward follower or fallback checked below

fn card(id: i64) -> Card {
    bundle().card(id).unwrap()
}

fn load() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
}

fn make_engine(seed: u64) -> Engine {
    load();
    let deck_a = vec![card(KEEP); 40];
    let deck_b = vec![card(MAMMOTH); 40];
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(deck_a, deck_b, 3, 3, seed, cfg);
    e.reset(Some(seed));
    e.pm(0).mana = 10;
    e.pm(0).max_mana = 10;
    e.pm(1).mana = 10;
    e.pm(1).max_mana = 10;
    e
}

fn clear_hand(e: &mut Engine, pi: i64) {
    let p = e.pm(pi);
    p.hand.clear();
    p.hand_entity_ids.clear();
}

fn push_hand(e: &mut Engine, pi: i64, hc: HandCard) -> i64 {
    let eid = hc.entity_id;
    let p = e.pm(pi);
    p.hand.push(hc);
    p.hand_entity_ids.push(eid);
    eid
}

#[test]
fn copy_enemy_hand_preserves_runtime_and_cross_player_fusion_works() {
    let mut e = make_engine(21);
    clear_hand(&mut e, 0);
    clear_hand(&mut e, 1);

    // Build a richly modified fused card in player 1's hand.
    let f_eid = e.state.allocate_entity_id();
    let mat_eid = e.state.allocate_entity_id();
    let mat_rec = FusionMaterial {
        definition: card(MAT_A),
        entity_id: mat_eid,
        owner: 1,
        consumed_sequence: 1,
        fused_into_entity_id: f_eid,
        origin: CardOrigin::Deck,
        source_origin: None,
        inherited_material_ids: vec![],
        public_known: false,
        copy_source: None,
    };
    e.pm(1).fusion_materials.push(mat_rec);

    let mut src = Engine::make_hand_card(card(FUSER), f_eid, CardOrigin::Deck, None, &[mat_eid]);
    src.cost_modifiers.push(CostModifier {
        modifier_id: e.allocate_modifier_id(),
        mode: "subtract",
        amount: 2,
        duration: "permanent",
        expires_for_player: None,
    });
    src.stat_modifiers.push(StatModifier {
        modifier_id: e.allocate_modifier_id(),
        attack_delta: 3,
        health_delta: 4,
        duration: "permanent",
        expires_for_player: None,
    });
    src.spellboost_count = 5;
    src.fusion_used_turn = Some(e.turn());
    src.evolutions_while_in_hand = 2;
    src.union_burst_gauge_bonus = 1;
    src.add_keyword(Rt::Ward, "permanent", None);
    src.remove_keyword(Rt::Storm, "permanent", None);
    src.add_keyword(Rt::Storm, "until_end_of_turn", Some(1));
    assert_ne!(src.restore_removed_keywords & Rt::Storm.bit(), 0);
    src.effect_destroy_immunity = true;
    src.last_words_removed = true;
    src.public_known = true;
    let src_cost_mod_id = src.cost_modifiers[0].modifier_id;
    let src_stat_mod_id = src.stat_modifiers[0].modifier_id;
    push_hand(&mut e, 1, src.clone());

    // Player 0 plays 救世的英姿 (CopyToHand(RandomEnemyHand)).
    let spell_eid = e.state.allocate_entity_id();
    let spell_hc = Engine::make_hand_card(card(SAVIOR_SPELL), spell_eid, CardOrigin::Deck, None, &[]);
    push_hand(&mut e, 0, spell_hc);
    e.play_card(0, "normal");

    // 10802310 救世的英姿: copy random enemy hand (with -1 cost) + draw 1.
    assert_eq!(e.p(0).hand.len(), 2);
    let cp = &e.p(0).hand[0];
    assert_eq!(cp.card_id(), FUSER);
    assert_ne!(cp.entity_id, f_eid);
    assert_eq!(cp.cost_modifiers.len(), 2);
    assert_ne!(cp.cost_modifiers[0].modifier_id, src_cost_mod_id, "modifier_id must be reallocated");
    assert_eq!(cp.current_cost(), (src.current_cost() - 1).max(0));
    assert_eq!(cp.stat_modifiers.len(), 1);
    assert_ne!(cp.stat_modifiers[0].modifier_id, src_stat_mod_id);
    assert_eq!(cp.attack(), src.attack());
    assert_eq!(cp.life(), src.life());
    assert_eq!(cp.spellboost_count, 5);
    assert_eq!(cp.fused_material_ids, vec![mat_eid]);
    // Kept as is; a cross-player copy can never see its source's fusion turn again.
    assert_eq!(cp.fusion_used_turn, src.fusion_used_turn);
    assert_eq!(cp.evolutions_while_in_hand, 2);
    assert_eq!(cp.union_burst_gauge_bonus, 1);
    assert!(cp.has_keyword("守护"));
    assert_eq!(cp.restore_removed_keywords, src.restore_removed_keywords);
    assert!(cp.effect_destroy_immunity);
    assert!(cp.last_words_removed);
    // Card text: "以非公开形式". The source owner (player 1) knows it was one of its own cards.
    assert!(!cp.public_known, "random enemy hand copy stays private");
    let cands: Vec<i64> = cp.copy_source.as_ref().unwrap().candidates.iter().map(|c| c.card_id).collect();
    assert_eq!(cands, vec![FUSER], "candidates are player 1's hand at copy time");

    // Playing the copied card must resolve opponent-owned fusion material record without panicking.
    let recs = e.fusion_material_records(0, &cp.fused_material_ids);
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].entity_id, mat_eid);
    e.play_card(0, "normal");
    assert!(!e.p(0).board.is_empty());
    let u = e.p(0).board[0].as_unit().unwrap();
    assert_eq!(u.definition.card_id, FUSER);
    assert_eq!(u.attack, card(FUSER).attack.unwrap() + 3);
    assert_eq!(u.health, card(FUSER).life.unwrap() + 4);
    assert!(u.effect_destroy_immunity);
    assert!(u.last_words_removed);
    assert_eq!(u.restore_removed_keywords, src.restore_removed_keywords);
}

#[test]
fn copy_from_board_creates_base_copy_with_inferable_identity() {
    let mut e = make_engine(22);
    clear_hand(&mut e, 0);

    // Summon a buffed 5+ cost follower on p0's board (90074320 requires cost_min=5).
    let uid = e.summon_follower_to_board(0, card(MAMMOTH), "effect_summon", None, CardOrigin::Deck, None, &[]).unwrap();
    let mid = e.allocate_modifier_id();
    e.find_unit_mut(uid).add_stat_modifier(StatModifier {
        modifier_id: mid,
        attack_delta: 5,
        health_delta: 5,
        duration: "permanent",
        expires_for_player: None,
    });

    let spell_eid = e.state.allocate_entity_id();
    push_hand(&mut e, 0, Engine::make_hand_card(card(SKY_AXE), spell_eid, CardOrigin::Deck, None, &[]));
    e.play_card(0, "normal");
    if let Some(req) = e.state.pending_choice.clone() {
        let opt = req.options.iter().find(|o| o.entity_id == Some(uid)).unwrap().option_id.clone();
        e.choose(0, &opt);
    }

    assert_eq!(e.p(0).hand.len(), 1);
    let copied = &e.p(0).hand[0];
    assert_eq!(copied.card_id(), MAMMOTH);
    assert!(copied.stat_modifiers.is_empty(), "board copy is a base copy");
    // 天斧深渊's text puts the copy in hand face down, so it stays out of the public
    // view; its identity follows from the publicly chosen target.
    assert!(!copied.public_known, "天斧深渊 copy is face down");
    let cands: Vec<i64> = copied.copy_source.as_ref().unwrap().candidates.iter().map(|c| c.card_id).collect();
    assert_eq!(cands, vec![MAMMOTH]);
}

#[test]
fn transform_hand_card_resets_restore_and_last_words_removed_and_unit_transfers_restore() {
    let mut e = make_engine(23);
    clear_hand(&mut e, 0);

    // Find a follower with printed Ward.
    let ward_def = bundle()
        .cards
        .iter()
        .find(|c| c.is_follower && (c.orig_rt & Rt::Ward.bit() != 0))
        .unwrap_or_else(|| card(WARD_FOLLOWER));

    let eid = e.state.allocate_entity_id();
    let mut hc = Engine::make_hand_card(ward_def, eid, CardOrigin::Deck, None, &[]);
    hc.remove_keyword(Rt::Ward, "permanent", None);
    hc.add_keyword(Rt::Ward, "until_end_of_turn", Some(0));
    hc.last_words_removed = true;
    assert_ne!(hc.restore_removed_keywords & Rt::Ward.bit(), 0);
    push_hand(&mut e, 0, hc.clone());

    // Fingerprint distinguishes restore_removed_keywords.
    let fp_with = Fp { e: &e }.fingerprint().to_string();
    assert!(fp_with.contains("restore_removed_keywords"));

    // Clone via transform_hand_card on a copy in slot 1: must clear both flags.
    let eid2 = e.state.allocate_entity_id();
    let mut hc2 = hc.clone();
    hc2.entity_id = eid2;
    push_hand(&mut e, 0, hc2);
    e.transform_hand_card(0, 1, card(KEEP), false);
    assert_eq!(e.p(0).hand[1].restore_removed_keywords, 0);
    assert!(!e.p(0).hand[1].last_words_removed);

    // Play slot 0 onto board, then expire until_end_of_turn for player 0:
    // Ward must return to removed_keywords (not resurrect permanently!).
    e.play_card(0, "normal");
    let uid = e.p(0).board[0].entity_id();
    assert!(e.find_unit(uid).has_rt(Rt::Ward));
    e.expire_modifiers(swb_core::types::ModifierDuration::UntilEndOfTurn, 0);
    assert!(!e.find_unit(uid).has_rt(Rt::Ward), "permanently removed Ward must stay removed after temp grant expires");
}

#[test]
fn deck_mods_preserved_on_enemy_deck_copy_and_transform() {
    let mut e = make_engine(24);
    clear_hand(&mut e, 0);

    // Put a single modified Spellboost follower in enemy deck.
    let mut hc = Engine::make_hand_card(card(MAT_A), e.state.allocate_entity_id(), CardOrigin::Deck, None, &[]);
    hc.spellboost_count = 4;
    hc.cost_modifiers.push(CostModifier {
        modifier_id: e.allocate_modifier_id(),
        mode: "subtract",
        amount: 1,
        duration: "permanent",
        expires_for_player: None,
    });
    hc.stat_modifiers.push(StatModifier {
        modifier_id: e.allocate_modifier_id(),
        attack_delta: 2,
        health_delta: 3,
        duration: "permanent",
        expires_for_player: None,
    });
    e.pm(1).deck = vec![DeckEntry::from_hand_card(&hc)];

    // Invoke apply_deck_mods_to_hand indirectly via execute_copy_random_enemy_deck_to_hand.
    let mut op = swb_core::types::Op::new(
        swb_core::types::EffectKind::CopyRandomEnemyDeckToHand,
        swb_core::types::TargetKind::OwnLeader,
    );
    op.amount = 1;
    let ops = swb_core::types::Ops::from(vec![swb_core::types::OpRef::new(op)]);
    e.start_effects(card(KEEP), None, ops, 0, "test", swb_core::engine::play::StartOpts::default());

    assert_eq!(e.p(0).hand.len(), 1);
    let copied = &e.p(0).hand[0];
    assert_eq!(copied.card_id(), MAT_A);
    assert_eq!(copied.spellboost_count, 4);
    assert_eq!(copied.cost_modifiers.len(), 1);
    assert_eq!(copied.stat_modifiers.len(), 1);
    assert_eq!(copied.attack(), Some(card(MAT_A).attack.unwrap() + 2));
    assert_eq!(copied.life(), Some(card(MAT_A).life.unwrap() + 3));
}
