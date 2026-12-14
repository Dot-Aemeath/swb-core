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
    e.reset(Some(seed)).unwrap();
    e.pm(0).mana = 10;
    e.pm(0).max_mana = 10;
    e.pm(1).mana = 10;
    e.pm(1).max_mana = 10;
    e
}

fn clear_hand(e: &mut Engine, pi: i64) {
    let p = e.pm(pi);
    p.hand.clear();
}

fn push_hand(e: &mut Engine, pi: i64, hc: HandCard) -> i64 {
    let eid = hc.entity_id;
    let p = e.pm(pi);
    p.hand.push(hc);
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
        fused_into_card_id: FUSER,
        origin: CardOrigin::Deck,
        source_origin: None,
        inherited_material_ids: vec![],
        public_known: false,
        copy_source: None,
    };
    swb_core::state::hist_mut(&mut e.pm(1).fusion_materials).push(mat_rec);

    let mut src = Engine::make_hand_card(card(FUSER), f_eid, CardOrigin::Deck, None, &[mat_eid]);
    src.cost_modifiers.push(CostModifier {
        modifier_id: e.allocate_modifier_id(),
        mode: swb_core::types::CostChangeMode::Subtract,
        amount: 2,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    src.stat_modifiers.push(StatModifier {
        modifier_id: e.allocate_modifier_id(),
        attack_delta: 3,
        health_delta: 4,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    src.spellboost_count = 5;
    src.fusion_used_turn = Some(e.turn());
    src.evolutions_while_in_hand = 2;
    src.union_burst_gauge_bonus = 1;
    src.add_keyword(Rt::Ward, swb_core::state::ModifierLifetime::PERMANENT);
    src.remove_keyword(Rt::Storm, swb_core::state::ModifierLifetime::PERMANENT);
    src.add_keyword(
        Rt::Storm,
        swb_core::state::ModifierLifetime::new(swb_core::types::ModifierDuration::UntilEndOfTurn, Some(1)).unwrap(),
    );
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
    e.play_card(0, "normal").unwrap();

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
    let recs = e.fusion_material_records(0, &cp.fused_material_ids).unwrap();
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].entity_id, mat_eid);
    e.play_card(0, "normal").unwrap();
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
    let uid = e.summon_follower_to_board(0, card(MAMMOTH), "effect_summon", CardOrigin::Deck).unwrap();
    let mid = e.allocate_modifier_id();
    e.find_unit_mut(uid).unwrap().add_stat_modifier(StatModifier {
        modifier_id: mid,
        attack_delta: 5,
        health_delta: 5,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });

    let spell_eid = e.state.allocate_entity_id();
    push_hand(&mut e, 0, Engine::make_hand_card(card(SKY_AXE), spell_eid, CardOrigin::Deck, None, &[]));
    e.play_card(0, "normal").unwrap();
    if let Some(req) = e.state.pending_choice().cloned() {
        let opt = req.options.iter().find(|o| o.entity_id == Some(uid)).unwrap().option_id.clone();
        e.choose(0, &opt).unwrap();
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
    hc.remove_keyword(Rt::Ward, swb_core::state::ModifierLifetime::PERMANENT);
    hc.add_keyword(
        Rt::Ward,
        swb_core::state::ModifierLifetime::new(swb_core::types::ModifierDuration::UntilEndOfTurn, Some(0)).unwrap(),
    );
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
    e.play_card(0, "normal").unwrap();
    let uid = e.p(0).board[0].entity_id();
    assert!(e.find_unit(uid).unwrap().has_rt(Rt::Ward));
    e.expire_modifiers(swb_core::types::ModifierDuration::UntilEndOfTurn, 0);
    assert!(
        !e.find_unit(uid).unwrap().has_rt(Rt::Ward),
        "permanently removed Ward must stay removed after temp grant expires"
    );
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
        mode: swb_core::types::CostChangeMode::Subtract,
        amount: 1,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    hc.stat_modifiers.push(StatModifier {
        modifier_id: e.allocate_modifier_id(),
        attack_delta: 2,
        health_delta: 3,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    e.pm(1).deck = vec![DeckEntry::from_hand_card(&hc)].into();

    // Invoke apply_deck_mods_to_hand indirectly via execute_copy_random_enemy_deck_to_hand.
    let mut op = swb_core::types::Op::new(
        swb_core::types::EffectKind::CopyRandomEnemyDeckToHand,
        swb_core::types::TargetKind::OwnLeader,
    );
    op.amount = 1;
    let ops = swb_core::types::Ops::from(vec![swb_core::types::OpRef::new(op)]);
    e.start_effects(card(KEEP), None, ops, 0, "test", swb_core::engine::play::StartOpts::default()).unwrap();

    assert_eq!(e.p(0).hand.len(), 1);
    let copied = &e.p(0).hand[0];
    assert_eq!(copied.card_id(), MAT_A);
    assert_eq!(copied.spellboost_count, 4);
    assert_eq!(copied.cost_modifiers.len(), 1);
    assert_eq!(copied.stat_modifiers.len(), 1);
    assert_eq!(copied.attack(), Some(card(MAT_A).attack.unwrap() + 2));
    assert_eq!(copied.life(), Some(card(MAT_A).life.unwrap() + 3));
}

#[test]
fn chloe_enhance8_playable_without_other_hand_followers_and_bounces_self() {
    // Official replay steps 91 & 99 (CV-02):
    // 10412110 美妆少女·克洛伊 at >=8 PP with 0 other followers in hand is playable
    // in enhance_8 mode, spends 8 PP, enters board (rally +1), skips summon_from_hand,
    // and returns herself to hand cleanly.
    const CHLOE: i64 = 10412110;
    const AMULET: i64 = 10002210; // 冒险者公会 (non-follower in hand)
    let mut e = make_engine(25);
    clear_hand(&mut e, 0);
    e.pm(0).max_mana = 8;
    e.pm(0).mana = 8;
    let chloe_id = e.state.allocate_entity_id();
    push_hand(&mut e, 0, Engine::make_hand_card(card(CHLOE), chloe_id, CardOrigin::Deck, None, &[]));
    let am_id = e.state.allocate_entity_id();
    push_hand(&mut e, 0, Engine::make_hand_card(card(AMULET), am_id, CardOrigin::Deck, None, &[]));

    let cmds = e.legal_commands().unwrap();
    let has_enhance = cmds.iter().any(|c| {
        matches!(
            c,
            Command::PlayCard { player_index: 0, hand_index: 0, mode_id } if mode_id.as_str() == "enhance_8"
        )
    });
    assert!(has_enhance, "Chloe Enhance 8 must be legal even with 0 other followers in hand");

    let rally_before = e.p(0).cooperation;
    e.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "enhance_8".into() }).unwrap();
    assert!(e.state.pending_choice().is_none(), "must not prompt for hand target when 0 other followers exist");
    assert_eq!(e.p(0).mana, 0, "must spend 8 PP for Enhance 8");
    assert_eq!(e.p(0).cooperation, rally_before + 1, "Chloe enters board before bouncing self");
    assert!(e.p(0).board.is_empty(), "Chloe must bounce herself off the board");
    assert!(e.p(0).hand.iter().any(|c| c.card_id() == CHLOE), "Chloe must be returned to hand");
}

#[test]
fn full_hp_leader_heal_still_fires_leader_healed_triggers() {
    // Official replay steps 34, 35, 61 (CV-07):
    // Executing a positive leader heal while already at max HP (20/20) must still
    // emit EventType::LeaderHealed and trigger listeners such as 10961110 条规成员
    // (auto-evolve) and 10563110 至圣威仪 (summon 纯洁白狐).
    const SACRED_MAJESTY: i64 = 10563110; // 至圣威仪
    const RULE_MEMBER: i64 = 10961110; // 条规成员
    const WHITE_FOX: i64 = 10061120; // 纯洁白狐
    const PALADIN_KNIGHT: i64 = 10361120; // 圣骑士团员
    let mut e = make_engine(26);
    clear_hand(&mut e, 0);
    e.pm(0).health = 20;
    e.pm(0).max_health = 20;
    e.pm(0).max_mana = 10;
    e.pm(0).mana = 10;
    e.pm(0).turns_started = 6;
    e.pm(0).evolution_points = 2;
    e.pm(0).super_evolution_points = 2;

    // Place 条规成员 on board and play 至圣威仪 at 20/20 full HP.
    let rm_hand = e.state.allocate_entity_id();
    push_hand(&mut e, 0, Engine::make_hand_card(card(RULE_MEMBER), rm_hand, CardOrigin::Deck, None, &[]));
    e.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "normal".into() }).unwrap();
    let rm_uid = e.p(0).board[0].entity_id();
    assert!(!e.find_unit(rm_uid).unwrap().evolved);

    let sm_hand = e.state.allocate_entity_id();
    push_hand(&mut e, 0, Engine::make_hand_card(card(SACRED_MAJESTY), sm_hand, CardOrigin::Deck, None, &[]));
    e.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "normal".into() }).unwrap();
    assert_eq!(e.p(0).health, 20);
    assert!(
        e.find_unit(rm_uid).unwrap().evolved,
        "条规成员 must auto-evolve on 20/20 full-HP leader heal from 至圣威仪 Fanfare"
    );
    assert!(
        e.p(0).board.iter().any(|b| b.definition().card_id == WHITE_FOX),
        "至圣威仪 must summon 纯洁白狐 on 20/20 full-HP leader heal"
    );

    // Also test 圣骑士团员 Super Evolve at 20/20 full HP triggering a second 条规成员.
    e.pm(0).board.clear();
    e.pm(0).mana = 10;
    e.pm(0).turns_started = 7;
    let rm2_hand = e.state.allocate_entity_id();
    push_hand(&mut e, 0, Engine::make_hand_card(card(RULE_MEMBER), rm2_hand, CardOrigin::Deck, None, &[]));
    e.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "normal".into() }).unwrap();
    let rm2_uid = e.p(0).board[0].entity_id();

    let pk_hand = e.state.allocate_entity_id();
    push_hand(&mut e, 0, Engine::make_hand_card(card(PALADIN_KNIGHT), pk_hand, CardOrigin::Deck, None, &[]));
    e.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "normal".into() }).unwrap();
    let pk_uid = e.p(0).board[1].entity_id();

    e.apply(&Command::SuperEvolve { player_index: 0, unit_id: pk_uid }).unwrap();
    assert!(e.find_unit(rm2_uid).unwrap().evolved, "圣骑士团员 SEvo full-HP heal must trigger 条规成员 auto-evolve");
}
