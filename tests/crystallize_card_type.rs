//! A follower played with Crystallize (结晶) is an amulet on the board, so
//! event filters on `card_type` must see "护符", not the printed "随从".
use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{Amulet, BoardCard, CardOrigin, Command, CostModifier, Unit};

const RESEARCH_FACILITY: i64 = 10332210; // 护符: 己方打出费用变动的随从时 抽1张, 倒数-1
const MIRACLE_BUNNY: i64 = 10962120; // 随从 3费, 结晶_1 (倒数3; 仅在法力不足原费用时可选)

/// Plays the bunny (cost modified 3 -> 2) in `mode_id` with the facility on
/// board and `mana` available; returns how many cards player 0 drew.
fn draws_after_play(mode_id: &'static str, mana: i64) -> usize {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let facility = b.card(RESEARCH_FACILITY).unwrap();
    let bunny = b.card(MIRACLE_BUNNY).unwrap();
    let filler = b.card(90021120).unwrap(); // 铁甲骑士
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 2, 2, 11, cfg);
    e.reset(Some(11)).unwrap();
    {
        let p = e.pm(0);
        p.mana = mana;
        p.max_mana = 10;
        p.turns_started = 10;
    }
    let fid = e.state.allocate_entity_id();
    let mut a = Amulet::new(facility, fid, CardOrigin::Deck).with_oid(fid as u64);
    a.countdown = Some(5);
    e.pm(0).board.push(BoardCard::Amulet(a));
    let id = e.state.allocate_entity_id();
    let mut hc = Engine::make_hand_card(bunny, id, CardOrigin::Deck, None, &[]);
    hc.cost_modifiers.push(CostModifier {
        modifier_id: 1,
        mode: swb_core::types::CostChangeMode::Subtract,
        amount: 1,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    e.pm(0).hand.push(hc);
    let deck_before = e.p(0).deck.len();
    let hand_index = e.p(0).hand.len() as i64 - 1;
    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: mode_id.into() }).unwrap();
    assert!(e.state.pending_choice().is_none());
    let expect = if mode_id == "normal" { "随从" } else { "护符" };
    assert_eq!(e.p(0).board.last().unwrap().effective_card_type(), expect);
    deck_before - e.p(0).deck.len()
}

#[test]
fn normal_play_is_a_follower_play() {
    assert_eq!(draws_after_play("normal", 10), 1, "control: a cost-changed follower play triggers the facility");
}

#[test]
fn crystallize_play_is_not_a_follower_play() {
    assert_eq!(draws_after_play("crystallize_1", 1), 0, "a crystallized follower enters as an amulet");
}

#[test]
fn crystallized_amulet_counts_as_amulet_not_follower_in_board_filters() {
    // Official ranked matches 234204-308830 (steps 61-62) & 224922-010460 (steps 44-45):
    // 10764120 崇拜经理人·伊尼西雅 requires >=3 allied amulets on board; crystallized
    // followers (e.g. 10661110 崇奉的懦者) must count as amulets, NOT followers.
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let statue = b.card(10062210).unwrap(); // 羽翼石像 (amulet)
    let water = b.card(10661210).unwrap(); // 污浊的圣水 (amulet)
    let coward = b.card(10661110).unwrap(); // 崇奉的懦者 (5-cost follower, crystallize_2)
    let initia = b.card(10764120).unwrap(); // 崇拜经理人·伊尼西雅 (7-cost)
    let slash = b.card(10723310).unwrap(); // 带来静寂的拔刀 (Rally 10 AoE = allied follower count)
    let knight = b.card(90021120).unwrap();
    let mammoth = b.card(10002120).unwrap(); // 10/10
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![knight; 40], vec![knight; 40], 6, 2, 17, cfg);
    e.reset(Some(17)).unwrap();
    {
        let p = e.pm(0);
        p.health = 13;
        p.mana = 2; // < 5 so crystallize_2 is playable
        p.max_mana = 10;
        p.turns_started = 10;
        p.cooperation = 15;
    }
    for card in [statue, water] {
        let id = e.state.allocate_entity_id();
        let mut a = Amulet::new(card, id, CardOrigin::Deck).with_oid(id as u64);
        a.countdown = Some(3);
        e.pm(0).board.push(BoardCard::Amulet(a));
    }
    // Play 10661110 as crystallize_2 -> 3rd amulet on board
    let cid = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(coward, cid, CardOrigin::Deck, None, &[]));
    let hi = e.p(0).hand.len() as i64 - 1;
    e.apply(&Command::PlayCard { player_index: 0, hand_index: hi, mode_id: "crystallize_2".into() }).unwrap();
    assert_eq!(e.p(0).board.len(), 3);
    assert_eq!(e.p(0).board[2].effective_card_type(), "护符");
    assert_eq!(e.p(0).board[2].effective_base_cost(), 2);

    // Put an enemy follower on board, give player 0 mana, and play 10764120 Initia
    let eid = e.state.allocate_entity_id();
    e.pm(1).board.push(BoardCard::Unit(Unit::summon(mammoth, eid, CardOrigin::Deck, None).with_oid(eid as u64)));
    e.pm(0).mana = 10;
    let iid = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(initia, iid, CardOrigin::Deck, None, &[]));
    let hi = e.p(0).hand.len() as i64 - 1;
    e.apply(&Command::PlayCard { player_index: 0, hand_index: hi, mode_id: "normal".into() }).unwrap();
    assert!(e.state.pending_choice().is_some());
    e.apply(&Command::Choose { player_index: 0, option_id: format!("entity:{eid}").into() }).unwrap();
    assert!(e.state.pending_choice().is_none());
    assert_eq!(e.p(0).health, 16, "Initia must heal +3 when 3rd amulet is a crystallized follower");

    // Now verify BoardFilter(card_type="随从") does NOT count the crystallized amulet:
    // Board has 1 follower (Initia) + 3 amulets (statue, water, crystallized coward).
    let m1 = e.state.allocate_entity_id();
    let m2 = e.state.allocate_entity_id();
    e.pm(1).board.push(BoardCard::Unit(Unit::summon(mammoth, m1, CardOrigin::Deck, None).with_oid(m1 as u64)));
    e.pm(1).board.push(BoardCard::Unit(Unit::summon(mammoth, m2, CardOrigin::Deck, None).with_oid(m2 as u64)));
    let sid = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(slash, sid, CardOrigin::Deck, None, &[]));
    let hi = e.p(0).hand.len() as i64 - 1;
    e.apply(&Command::PlayCard { player_index: 0, hand_index: hi, mode_id: "normal".into() }).unwrap();
    e.apply(&Command::Choose { player_index: 0, option_id: format!("entity:{m1}").into() }).unwrap();
    assert_eq!(
        e.find_board_entity(Some(m2)).unwrap().as_unit().unwrap().health,
        9,
        "AoE damage X must equal 1 (Initia only), NOT 2 (crystallized coward is an amulet)"
    );
}

#[test]
fn summon_destroyed_amulets_uses_crystallize_effective_cost() {
    // Official ranked match 234204-308830 step 59:
    // 10664110 崇高的憎恶·康蒂玛 summons destroyed amulets with base cost <= 2 and Last Words.
    // Destroyed crystallized 10661110 (printed follower cost 5, crystallize cost 2) must qualify.
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let coward = b.card(10661110).unwrap(); // 崇奉的懦者 (cost 5, crystallize_2 cost 2, Last Words)
    let tome = b.card(10663210).unwrap(); // 崇高的天书 (destroys 1 other card on board)
    let kandima = b.card(10664110).unwrap(); // 崇高的憎恶·康蒂玛 (Fanfare: summon destroyed <=2 LW amulets)
    let knight = b.card(90021120).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![knight; 40], vec![knight; 40], 6, 2, 23, cfg);
    e.reset(Some(23)).unwrap();
    {
        let p = e.pm(0);
        p.mana = 2; // < 5 so crystallize_2 is playable
        p.max_mana = 10;
        p.turns_started = 10;
    }
    // 1. Play 10661110 as crystallize_2
    let cid = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(coward, cid, CardOrigin::Deck, None, &[]));
    let hi = e.p(0).hand.len() as i64 - 1;
    e.apply(&Command::PlayCard { player_index: 0, hand_index: hi, mode_id: "crystallize_2".into() }).unwrap();
    let cryst_eid = e.p(0).board[0].entity_id();

    // 2. Destroy the crystallized amulet using 10663210 崇高的天书
    e.pm(0).mana = 10;
    let tid = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(tome, tid, CardOrigin::Deck, None, &[]));
    let hi = e.p(0).hand.len() as i64 - 1;
    e.apply(&Command::PlayCard { player_index: 0, hand_index: hi, mode_id: "normal".into() }).unwrap();
    e.apply(&Command::Choose { player_index: 0, option_id: format!("entity:{cryst_eid}").into() }).unwrap();
    assert!(e.state.pending_choice().is_none());
    assert!(
        e.state.destroyed_amulets.iter().any(|r| r.definition.card_id == 10661110 && r.effective_cost() == 2),
        "destroyed crystallized coward must be recorded with effective_cost == 2"
    );

    // 3. Play 10664110 崇高的憎恶·康蒂玛 -> must resurrect 10661110 as a crystallized amulet!
    let kid = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(kandima, kid, CardOrigin::Deck, None, &[]));
    let hi = e.p(0).hand.len() as i64 - 1;
    e.apply(&Command::PlayCard { player_index: 0, hand_index: hi, mode_id: "normal".into() }).unwrap();
    assert!(e.state.pending_choice().is_none());
    let resurrected =
        e.p(0).board.iter().find(|bc| bc.definition().card_id == 10661110 && bc.effective_card_type() == "护符");
    assert!(resurrected.is_some(), "Kandima must resurrect destroyed crystallized 10661110 (effective cost 2 <= 2)");
    assert_eq!(resurrected.unwrap().effective_base_cost(), 2);
}
