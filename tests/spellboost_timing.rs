//! Spellboost timing for a played spell (feedback #3; verified live V22/V23/V24).
//!
//! Real-client verified order:
//! 1. Playing a spell applies its +1 play Spellboost to cards ALREADY in hand
//!    BEFORE the spell's own text resolves (so cards drawn by the spell do NOT
//!    receive the play +1).
//! 2. Returning a hand card to the deck preserves its Spellboost count (V24).
//! 3. Together, these satisfy the official Over Dimension (10134310) Q&A:
//!    cards in hand before Over Dimension get +1 before being shuffled into the
//!    deck (keeping their count), and if redrawn by the "draw 5" they then get
//!    the text's +5 (e.g. 4 + 1 + 5 = 10 -> cost 0); fresh cards that started
//!    in the deck receive only the text's +5 (not 1 + 5 = 6).
use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{CardOrigin, Command, DeckEntry};

const FILLER: i64 = 10001110; // 不屈的剑斗士, plain 2-cost follower
const OVER_DIMENSION: i64 = 10134310; // 超越次元
const BLAZE_DESTROYER: i64 = 10032120; // 魔焰毁灭者, cost 10, -1 per Spellboost
const STORM_BLAST: i64 = 10131320; // 暴风破, X = 2 + Spellboost count
const SLAVE_CALL: i64 = 10731310; // 召唤仆从, draw 2 + earth sigil
const TETRA_LATICA: i64 = 10834110; // 坦忒拉&拉缇卡, X = Spellboost count
const RUNEBLADE: i64 = 10131110;
const WAMDUS: i64 = 10434110;
const HOMEWORK: i64 = 10133310;
const GROWN: i64 = 90033310;

fn engine() -> Engine {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let filler = b.card(FILLER).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 3, 3, 11, cfg);
    e.reset(Some(11)).unwrap();
    let p = e.pm(0);
    p.hand.clear();
    p.max_mana = 10;
    p.mana = 10;
    e
}

fn put_hand(e: &mut Engine, card_id: i64, spellboost: i64) -> i64 {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let id = e.state.allocate_entity_id();
    let mut hc = Engine::make_hand_card(b.card(card_id).unwrap(), id, CardOrigin::Deck, None, &[]);
    hc.spellboost_count = spellboost;
    e.pm(0).hand.push(hc);
    id
}

/// Deck order is bottom..top; `deck.pop()` draws the last entry first.
fn set_deck(e: &mut Engine, ids: &[i64]) {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    e.pm(0).deck = ids.iter().map(|&c| DeckEntry::plain(b.card(c).unwrap())).collect();
}

fn play(e: &mut Engine, entity_id: i64) {
    let idx = e.find_hand_card(0, entity_id).unwrap();
    e.apply(&Command::PlayCard { player_index: 0, hand_index: idx as i64, mode_id: "normal".into() }).unwrap();
    assert!(e.state.pending_choice().is_none());
}

fn counts_of(e: &Engine, card_id: i64) -> Vec<i64> {
    e.p(0).hand.iter().filter(|c| c.card_id() == card_id).map(|c| c.spellboost_count).collect()
}

fn check_growth(e: &Engine, card_id: i64, count: i64) {
    let h = e.p(0).hand.iter().find(|h| h.card_id() == card_id).unwrap();
    assert_eq!(h.spellboost_count, count);
    assert_eq!(h.attack(), h.definition.attack.map(|x| x + count), "{card_id}: attack");
    assert_eq!(h.life(), h.definition.life.map(|x| x + count), "{card_id}: life");
}

#[test]
fn only_intrinsic_spellboost_cards_count_casts_and_explicit_boosts() {
    // 10832310 gives both the play boost and a second, explicit boost.
    // Rainbow Miracle and the Key Spirit only refer to another recipient.
    for (source, count) in [(10031310, 1), (10832310, 2), (10134120, 3)] {
        let mut e = engine();
        for cid in [FILLER, 10131310, 10931120, 90031310, BLAZE_DESTROYER, RUNEBLADE, STORM_BLAST] {
            put_hand(&mut e, cid, 0);
        }
        let spell = put_hand(&mut e, source, 0);
        e.pm(0).hand[0].public_known = true;
        play(&mut e, spell);
        for h in &e.p(0).hand[..4] {
            assert_eq!(h.spellboost_count, 0, "source={source}, recipient={}", h.card_id());
            assert_eq!(h.public_runtime.as_ref().map_or(0, |r| r.spellboost), 0);
        }
        check_growth(&e, RUNEBLADE, count);
        assert_eq!(e.p(0).hand[4].current_cost(), 10 - count);
        assert_eq!(counts_of(&e, STORM_BLAST), [count]);
    }
}

#[test]
fn a_transformed_homework_stops_taking_the_rest_of_the_boosts() {
    let mut e = engine();
    put_hand(&mut e, HOMEWORK, 4);
    put_hand(&mut e, RUNEBLADE, 0);
    let anne = put_hand(&mut e, 10134120, 0);
    play(&mut e, anne);
    assert_eq!(counts_of(&e, GROWN), [0]);
    check_growth(&e, RUNEBLADE, 3);
}

#[test]
fn nonrecipients_do_not_emit_spellboost_events_or_leave_fake_deck_mods() {
    let mut e = engine();
    put_hand(&mut e, FILLER, 0);
    put_hand(&mut e, 10131310, 0);
    let before = e.events_emitted;
    e.spellboost_hand(0, 1).unwrap();
    assert_eq!(e.events_emitted, before);
    for h in &e.p(0).hand {
        assert!(DeckEntry::from_hand_card(h).mods.is_none());
    }
}

#[test]
fn every_boost_of_a_fanfare_triggers_hand_growth() {
    let mut e = engine();
    for card in [RUNEBLADE, WAMDUS, BLAZE_DESTROYER] {
        put_hand(&mut e, card, 0);
    }
    put_hand(&mut e, HOMEWORK, 3);
    let anne = put_hand(&mut e, 10134120, 0);
    play(&mut e, anne);
    check_growth(&e, RUNEBLADE, 3);
    check_growth(&e, WAMDUS, 3);
    assert_eq!(e.p(0).hand[2].current_cost(), 7);
    assert_eq!(e.p(0).hand[3].card_id(), GROWN);
}

#[test]
fn four_targeted_boosts_only_grow_the_chosen_follower() {
    let mut e = engine();
    e.pm(0).turns_started = 8;
    put_hand(&mut e, RUNEBLADE, 0);
    put_hand(&mut e, WAMDUS, 0);
    let key = put_hand(&mut e, 10931120, 0);
    play(&mut e, key);
    let unit_id = e.p(0).board[0].entity_id();
    e.apply(&Command::Evolve { player_index: 0, unit_id }).unwrap();
    let options = e.legal_commands().unwrap();
    assert_eq!(options.len(), 2);
    e.apply(&options[0]).unwrap();
    check_growth(&e, RUNEBLADE, 4);
    check_growth(&e, WAMDUS, 0);
}

#[test]
fn turn_end_spellboost_uses_the_sources_current_attack() {
    for attack in [0, 1, 3, 6] {
        let mut e = engine();
        put_hand(&mut e, WAMDUS, 0);
        let tutor = put_hand(&mut e, 10431120, 0);
        play(&mut e, tutor);
        e.pm(0).board[0].as_unit_mut().unwrap().attack = attack;
        e.apply(&Command::EndTurn { player_index: 0 }).unwrap();
        check_growth(&e, WAMDUS, attack);
    }
}

#[test]
fn over_dimension_held_and_fresh_growth_differs_by_one() {
    let mut e = engine();
    set_deck(&mut e, &[FILLER, FILLER, FILLER, WAMDUS]);
    put_hand(&mut e, RUNEBLADE, 0);
    let od = put_hand(&mut e, OVER_DIMENSION, 18);
    play(&mut e, od);
    check_growth(&e, RUNEBLADE, 6);
    check_growth(&e, WAMDUS, 5);
}

#[test]
fn play_boost_transforms_homework_before_it_returns_to_the_deck() {
    let mut e = engine();
    set_deck(&mut e, &[FILLER; 30]);
    put_hand(&mut e, HOMEWORK, 4);
    let od = put_hand(&mut e, OVER_DIMENSION, 18);
    play(&mut e, od);
    assert!(!e.p(0).deck.iter().any(|d| d.card.card_id == HOMEWORK));
    assert!(e.p(0).deck.iter().any(|d| d.card.card_id == GROWN) || e.p(0).hand.iter().any(|h| h.card_id() == GROWN));
}

#[test]
fn draw_spell_does_not_spellboost_cards_it_drew() {
    // Verified live: casting 召唤仆从 boosts cards already in
    // hand (+1), while newly drawn cards remain at 0 Spellboost.
    let mut e = engine();
    set_deck(&mut e, &[FILLER, FILLER, FILLER, TETRA_LATICA, BLAZE_DESTROYER]);
    let held = put_hand(&mut e, BLAZE_DESTROYER, 0);
    let spell = put_hand(&mut e, SLAVE_CALL, 0);
    play(&mut e, spell);

    let hand = &e.p(0).hand;
    assert_eq!(hand.len(), 3);
    let held_card = hand.iter().find(|c| c.entity_id == held).unwrap();
    assert_eq!(held_card.spellboost_count, 1);
    assert_eq!(held_card.current_cost(), 9);
    let drawn_blaze = hand.iter().find(|c| c.card_id() == BLAZE_DESTROYER && c.entity_id != held).unwrap();
    assert_eq!(drawn_blaze.spellboost_count, 0);
    assert_eq!(drawn_blaze.current_cost(), 10);
    assert_eq!(counts_of(&e, TETRA_LATICA), vec![0]);
}

#[test]
fn over_dimension_fresh_deck_cards_get_text_five_only() {
    // Verified live (V23): fresh deck cards drawn by Over Dimension were not in
    // hand when the spell was played, so they receive only the text's +5.
    let mut e = engine();
    set_deck(&mut e, &[FILLER, FILLER, FILLER, STORM_BLAST, BLAZE_DESTROYER]);
    let od = put_hand(&mut e, OVER_DIMENSION, 18);
    assert_eq!(e.p(0).hand[0].current_cost(), 0);
    play(&mut e, od);

    assert_eq!(e.p(0).hand.len(), 5);
    assert!(e.p(0).deck.is_empty());
    assert_eq!(counts_of(&e, BLAZE_DESTROYER), vec![5]);
    let blaze = e.p(0).hand.iter().find(|c| c.card_id() == BLAZE_DESTROYER).unwrap();
    assert_eq!(blaze.current_cost(), 5);
    assert_eq!(counts_of(&e, STORM_BLAST), vec![5]); // X = 2 + 5 = 7
}

/// Official Q&A case verbatim (V23 + V24):
/// Blaze Destroyer (4 boosts, cost 6) -> +1 play = 5 -> shuffled keeping 5 ->
/// redrawn -> +5 text = 10 (cost 0).
/// Storm Blast (2 boosts, X 4) -> +1 play = 3 -> shuffled keeping 3 ->
/// redrawn -> +5 text = 8 (X 10).
#[test]
fn over_dimension_official_qa_returned_cards_keep_boosts() {
    let mut e = engine();
    set_deck(&mut e, &[FILLER, FILLER, FILLER]);
    let od = put_hand(&mut e, OVER_DIMENSION, 18);
    put_hand(&mut e, BLAZE_DESTROYER, 4); // cost 6
    put_hand(&mut e, STORM_BLAST, 2); // X 4
    play(&mut e, od);
    assert_eq!(e.p(0).hand.len(), 5);
    assert_eq!(counts_of(&e, BLAZE_DESTROYER), vec![10]);
    let blaze = e.p(0).hand.iter().find(|c| c.card_id() == BLAZE_DESTROYER).unwrap();
    assert_eq!(blaze.current_cost(), 0);
    assert_eq!(counts_of(&e, STORM_BLAST), vec![8]); // X = 2 + 8 = 10
}

/// Verified live: a card boosted in hand (e.g. cost 2 ->
/// +1 play -> cost 1) and returned to the deck keeps its Spellboost count even
/// if it stays in the deck and is redrawn later by another card.
#[test]
fn returned_hand_card_retains_spellboost_in_deck_until_later_draw() {
    let mut e = engine();
    // Large enough deck so Blaze Destroyer may stay in deck, or draw all remaining.
    set_deck(&mut e, &[FILLER; 10]);
    let od = put_hand(&mut e, OVER_DIMENSION, 18);
    put_hand(&mut e, BLAZE_DESTROYER, 8); // cost 2 -> +1 play -> 9 (cost 1) before shuffle
    play(&mut e, od);

    let in_hand = e.p(0).hand.iter().find(|c| c.card_id() == BLAZE_DESTROYER);
    if let Some(hc) = in_hand {
        // Redrawn immediately by Over Dimension: 8 + 1 (play) + 5 (text) = 14 (cost 0)
        assert_eq!(hc.spellboost_count, 14);
        assert_eq!(hc.current_cost(), 0);
    } else {
        // Still in deck: must preserve 9 Spellboosts (cost 1) until drawn later
        let de = e.p(0).deck.iter().find(|d| d.card.card_id == BLAZE_DESTROYER).unwrap();
        assert_eq!(de.mods.as_ref().unwrap().spellboost_count, 9);
        assert_eq!(de.cost(), 1);
        // Move to top and draw it
        let pos = e.p(0).deck.iter().position(|d| d.card.card_id == BLAZE_DESTROYER).unwrap();
        let entry = e.pm(0).deck.remove(pos);
        e.pm(0).deck.push(entry);
        e.draw(0).unwrap();
        let redrawn = e.p(0).hand.last().unwrap();
        assert_eq!(redrawn.card_id(), BLAZE_DESTROYER);
        assert_eq!(redrawn.spellboost_count, 9);
        assert_eq!(redrawn.current_cost(), 1);
    }
}
