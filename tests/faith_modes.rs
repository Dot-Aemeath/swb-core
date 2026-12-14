#![cfg(feature = "search")]

//! One completed Choose One request advances Sham-Nacha's faith once,
//! including multi-mode spells and the extra mode granted by the faith.
use swb_core::bundle::{bundle, load_bundle};
use swb_core::env::{validate_constructed_deck, Env, CHOICE_OFFSET, END_TURN, EVOLVE_OFFSET, PLAY_OFFSET};
use swb_core::search::live::{build, view};
use swb_core::state::{CardOrigin, ChoiceKind, DeckEntry};

#[test]
fn crystal_depths_distributes_previous_progress_then_counts_the_new_entry() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut observed = false;
    for initial in [0, 1, 6, 21] {
        for seed in 0..256 {
            let mut e = build(
                &serde_json::from_value(serde_json::json!({
                    "turn":19,"first":0,"seed":seed,
                    "me":{"class_id":3,"pp":10,"max_pp":10,"turns_started":10,"hp":1,"max_hp":40,
                          "hand":[90034330],"deck":[10001110],
                          "faiths":[{"id":"eld_crystals","value":initial}]},
                    "opp":{"class_id":4,"turns_started":9,"hp":40,"max_hp":40,"deck_count":8}
                }))
                .unwrap(),
            )
            .unwrap();
            e.step(PLAY_OFFSET).unwrap();
            let p = e.core.p(0);
            let summoned = p.board[0].as_unit().unwrap();
            assert_eq!(summoned.definition.card_id, 10631110);
            assert_eq!(summoned.attack, summoned.health);
            let (buff, healing, damage) = (summoned.attack - 1, p.health - 1, 40 - e.core.p(1).health);
            assert_eq!(buff + healing + damage, initial, "seed {seed}");
            assert_eq!(p.faiths[0].value, initial + 1);
            observed |= (buff, healing, damage) == (8, 2, 11);
        }
    }
    assert!(observed, "the allocation from 5b7d6 step 133 is reachable");
}

#[test]
fn crystal_depths_keeps_the_leader_allocations_when_the_unit_cannot_stay() {
    use serde_json::json;
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for seed in 0..32 {
        let mut hits = None;
        for (full, trap) in [(false, false), (true, false), (false, true)] {
            let own = vec![json!({"kind":"unit","card":10001110,"atk":2,"hp":2}); if full { 5 } else { 0 }];
            let opposing = vec![json!({"kind":"amulet","card":10911210}); usize::from(trap)];
            let mut e = build(
                &serde_json::from_value(json!({
                    "turn":19,"first":0,"seed":seed,
                    "me":{"class_id":3,"pp":10,"max_pp":10,"turns_started":10,"hp":1,
                          "hand":[90034330,10634120],"deck":[10001110],"board":own,
                          "faiths":[{"id":"eld_crystals","value":9}]},
                    "opp":{"class_id":1,"turns_started":9,"hp":20,"deck_count":8,"board":opposing}
                }))
                .unwrap(),
            )
            .unwrap();
            let price = e.core.p(0).hand[1].current_cost();
            e.step(PLAY_OFFSET).unwrap();
            let p = e.core.p(0);
            let changes = (p.health - 1, 20 - e.core.p(1).health);
            assert_eq!(*hits.get_or_insert(changes), changes);
            let entered = i64::from(!full);
            assert_eq!(p.faiths[0].value, 9 + entered);
            assert_eq!(p.hand[0].current_cost(), price - entered);
            assert_eq!(p.board.len(), if full { 5 } else { usize::from(!trap) });
            assert!(e.core.p(1).board.is_empty());
            assert!(e.core.state.event_queue().is_empty());
        }
    }
}

const SHAM: i64 = 10354110;
const CASTLE: i64 = 10352210;
const DOUBLE: i64 = 10353310;
const JOURNEY: i64 = 10852310;

#[test]
fn double_mode_from_a_constructed_opening_without_state_edits() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut ids = vec![SHAM];
    for cid in [
        DOUBLE, JOURNEY, CASTLE, 10051310, 10254110, 10351110, 10352110, 10353110, 10354120, 10403110, 10452130, 10653310,
        10803310,
    ] {
        ids.extend([cid; 3]);
    }
    let deck = validate_constructed_deck(&ids, 5).unwrap();
    for pi in [0, 1] {
        let (mut e, index) = (0..64)
            .find_map(|seed| {
                let mut e = Env::new(deck.clone(), 5, deck.clone(), 5, seed);
                e.reset(seed).unwrap();
                e.step(CHOICE_OFFSET).unwrap();
                e.step(CHOICE_OFFSET).unwrap();
                while e.core.turn() < 5 || e.decision_player() != pi {
                    e.step(END_TURN).unwrap();
                }
                let slot = e.core.p(pi).hand.iter().position(|c| c.card_id() == DOUBLE)?;
                Some((e, slot))
            })
            .unwrap();
        assert_eq!(e.core.p(pi).faiths[0].value, 0);
        e.step(PLAY_OFFSET + index).unwrap();
        choose(&mut e, pi, 2);
        assert_eq!(e.core.p(pi).faiths[0].value, 1);
        assert_eq!(build(&view(&e, pi, 7).unwrap()).unwrap().core.p(0).faiths[0].value, 1);
    }
}

fn game(pi: i64, hand: &[i64], value: i64, bonus: i64) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut deck = vec![bundle().card(10001110).unwrap(); 40];
    deck[0] = bundle().card(SHAM).unwrap();
    let mut e = Env::new(deck.clone(), 5, deck, 5, 23);
    e.core.cfg.enable_mulligan = false;
    e.core.cfg.starting_player = Some(pi);
    e.reset(23).unwrap();
    let p = e.core.pm(pi);
    p.hand.clear();
    p.max_mana = 10;
    p.mana = 10;
    p.faiths[0].value = value;
    p.faiths[0].mode_selection_bonus = bonus;
    for &id in hand {
        e.core.append_hand_card(pi, DeckEntry::plain(bundle().card(id).unwrap()), CardOrigin::Deck, None);
    }
    e
}

fn choose(e: &mut Env, pi: i64, count: i64) {
    let before = e.core.p(pi).faiths[0].value;
    for step in 0..count {
        let req = e.core.state.pending_choice().unwrap();
        assert_eq!(req.choice_kind, ChoiceKind::Mode);
        assert_eq!(req.player_index, pi);
        assert_eq!(req.target_count, count);
        assert_eq!(req.selected_options.len(), step as usize);
        assert_eq!(e.core.p(pi).faiths[0].value, before);
        e.step(CHOICE_OFFSET).unwrap();
    }
    assert!(e.core.state.pending_choice().is_none());
    assert_eq!(e.core.p(1 - pi).faiths[0].value, 0);
}

#[test]
fn every_abyss_and_neutral_mode_play_counts_one_selection() {
    let mut wrong = vec![];
    for pi in [0, 1] {
        for cid in [
            10051310, 10254110, 10351110, 10352110, CASTLE, 10353110, DOUBLE, 10354120, 10403110, 10452130, 10504110,
            10653310, 10803310, 10804110, JOURNEY, 10854110, 10954120,
        ] {
            for bonus in [0, 1] {
                let mut e = game(pi, &[cid], 0, bonus);
                e.step(PLAY_OFFSET).unwrap_or_else(|err| panic!("{cid}: {err:?}"));
                let base = if matches!(cid, DOUBLE | JOURNEY) { 2 } else { 1 };
                choose(&mut e, pi, base + bonus);
                let value = e.core.p(pi).faiths[0].value;
                if value != 1 {
                    wrong.push((pi, cid, bonus, value));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "seat, card, bonus, value: {wrong:?}");
}

#[test]
fn double_mode_does_not_unlock_a_ten_point_fanfare_at_eight() {
    for pi in [0, 1] {
        for start in [8, 9] {
            let mut e = game(pi, &[DOUBLE, SHAM], start, 0);
            e.step(PLAY_OFFSET).unwrap();
            choose(&mut e, pi, 2);
            assert_eq!(e.core.p(pi).mana, 8);
            assert_eq!(e.core.p(pi).hand.len(), 2);
            e.step(PLAY_OFFSET).unwrap();
            let f = &e.core.p(pi).faiths[0];
            assert_eq!((f.value, f.mode_selection_bonus), if start == 8 { (9, 0) } else { (0, 1) });
        }
    }
}

#[test]
fn castle_play_and_activation_count_separately_even_with_the_bonus() {
    for pi in [0, 1] {
        let mut e = game(pi, &[SHAM, CASTLE], 10, 0);
        e.step(PLAY_OFFSET).unwrap();
        e.step(PLAY_OFFSET).unwrap();
        choose(&mut e, pi, 2);
        let p = e.core.p(pi);
        assert_eq!(p.board[0].as_unit().unwrap().attack, 3);
        assert_eq!(p.faiths[0].value, 1);
        let clone = build(&view(&e, pi, 17).unwrap()).unwrap();
        for (mut game, owner) in [(e, pi), (clone, 0)] {
            game.step(EVOLVE_OFFSET + 1).unwrap();
            choose(&mut game, owner, 2);
            let p = game.core.p(owner);
            assert_eq!(p.hand.len(), 2);
            assert_eq!(p.board.len(), 1);
            assert_eq!(p.board[0].as_unit().unwrap().attack, 4);
            assert_eq!((p.faiths[0].value, p.faiths[0].mode_selection_bonus), (2, 1));
        }
    }
}
