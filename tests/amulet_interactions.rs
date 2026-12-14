#![cfg(feature = "search")]

//! A card moving from a bound slot must follow the same zone rules as a direct move.
use serde_json::json;
use swb_core::bundle::load_bundle;
use swb_core::env::Env;
use swb_core::search::live::{build, view};
use swb_core::state::Command;

fn position(hand: Vec<i64>, board: serde_json::Value) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "turn": 13, "first": 0,
        "me": {"class_id": 1, "hp": 12, "pp": 7, "max_pp": 7, "turns_started": 7,
               "hand": hand, "board": board, "deck": [10001110, 10001110]},
        "opp": {"class_id": 2, "hp": 20, "turns_started": 6, "deck_count": 10}
    }))
    .unwrap();
    let mut env = build(&spec).unwrap();
    env.core.record_events = true;
    env
}

#[test]
fn end_turn_scene_delivers_a_clue_even_without_a_follower_to_banish() {
    // Coach 210549-700028, steps 72, 74, 80, 82. The old capture
    // omits the end-turn packet. The new instance survives activation.
    let mut env = position(vec![], json!([{"kind":"amulet","card":11002210,"countdown":3}]));
    let mut previous = None;
    for turn in 0..3 {
        env.step(0).unwrap();
        let p = env.core.p(1);
        assert_eq!(p.clues(), if turn == 0 { 1 } else { 2 });
        assert_eq!(p.board.len(), 1);
        let id = p.board[0].entity_id();
        assert_eq!(p.board[0].definition().card_id, 90001210);
        assert_ne!(previous, Some(id));
        previous = Some(id);
        if turn > 0 {
            env.step(40).unwrap();
            assert_eq!(env.core.p(1).clues(), 1);
            assert_eq!(env.core.p(1).board[0].entity_id(), id);
        }
        assert_eq!(env.core.p(1).shadows, 0);
        if turn < 2 {
            env.step(0).unwrap();
        }
    }
}

fn activate_first(env: &mut Env, target: i64) {
    let e = &mut env.core;
    let cmd = Command::ActivateAmulet { player_index: 0, amulet_id: e.p(0).board[0].entity_id() };
    assert!(e.legal_commands().unwrap().contains(&cmd));
    e.apply(&cmd).unwrap();
    let req = e.state.pending_choice().unwrap();
    let option_id = req.options.iter().find(|x| x.entity_id == Some(target)).unwrap().option_id.clone();
    e.apply(&Command::Choose { player_index: 0, option_id }).unwrap();
    assert!(e.state.pending_choice().is_none());
    assert!(e.state.effect_stack().is_empty());
}

#[test]
fn a_visible_clue_without_an_exported_counter_is_still_consumable() {
    // The client shows a Clue with Earth
    // Sigil stack 0, but this capture format has no separate Clue field.
    for count in [None, Some(0), Some(1), Some(3)] {
        let mut clue = json!({"kind":"amulet", "card":90001210, "stack":0});
        if let Some(n) = count {
            clue["clue_count"] = json!(n);
        }
        let mut env = position(vec![], json!([clue]));
        let expected = count.unwrap_or(1).max(1);
        assert_eq!(env.core.p(0).clues(), expected);
        let cmd = Command::ActivateAmulet { player_index: 0, amulet_id: env.core.p(0).board[0].entity_id() };
        env.core.apply(&cmd).unwrap();
        let p = env.core.p(0);
        assert_eq!(p.mana, 6);
        assert_eq!(p.hand.len(), 1);
        assert_eq!(p.clues(), expected - 1);
        assert_eq!(p.board.is_empty(), expected == 1);
        assert_eq!(p.shadows, i64::from(expected == 1));
    }
}

#[test]
fn the_visible_amulet_itself_supplies_the_first_counter_of_its_own_kind() {
    let env = position(
        vec![],
        json!([
            {"kind":"amulet","card":11003210},
            {"kind":"amulet","card":90031210},
            {"kind":"amulet","card":10002210}
        ]),
    );
    let p = env.core.p(0);
    assert_eq!((p.clues(), p.earth_sigils()), (1, 1));
    let alt = position(vec![], json!([{"kind":"amulet","card":10031210,"stack":0}]));
    assert_eq!(alt.core.p(0).earth_sigils(), 1);
    let back = build(&view(&env, 0, 3).unwrap()).unwrap();
    assert_eq!((back.core.p(0).clues(), back.core.p(0).earth_sigils()), (1, 1));
}

#[test]
fn babelon_discards_the_selected_hand_card_and_resolves_its_trigger() {
    let mut env = position(vec![10001110, 90044330, 10001110], json!([{"kind":"amulet", "card":10703210}]));
    let id = env.core.p(0).hand[1].entity_id;
    activate_first(&mut env, id);
    let p = env.core.p(0);
    assert_eq!(p.board[0].as_amulet().unwrap().countdown, Some(2));
    assert_eq!(p.mana, 6);
    assert_eq!(p.hand.len(), 2);
    assert!(p.hand.iter().all(|h| h.card_id() == 10001110));
    assert_eq!(p.graveyard.len(), 1);
    assert_eq!(p.graveyard[0].entity_id, id);
    assert_eq!(p.graveyard[0].entry_cause, "discard");
    assert_eq!(p.shadows, 1);
    assert_eq!((p.health, env.core.p(1).health), (13, 19));
    assert_eq!(env.core.recorded_events.iter().filter(|ev| ev.kind == "card_discarded").count(), 1);
}

#[test]
fn babelon_cannot_activate_without_an_offered_card() {
    let env = position(vec![], json!([{"kind":"amulet","card":10703210}]));
    assert!(!env.core.can_activate_amulet(env.core.p(0).board[0].entity_id(), 0));
}

#[test]
fn interrogation_advances_even_if_the_first_random_hit_has_no_target() {
    use swb_core::bundle::bundle;
    use swb_core::env::{END_TURN, EVOLVE_OFFSET, PLAY_OFFSET};
    use swb_core::state::{CardOrigin, DeckEntry};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let card = |id| bundle().card(id).unwrap();
    let deck = vec![card(10001110); 40];
    // Replay 831a4204, steps 55/66/68. Keep the healing visible here
    // and use one repeatable activation across three turns.
    for pi in [0, 1] {
        for with_target in [false, true] {
            let mut env = Env::new(deck.clone(), 3, deck.clone(), 3, 17);
            env.core.cfg.enable_mulligan = false;
            env.core.cfg.starting_player = Some(pi);
            env.reset(17).unwrap();
            let p = env.core.pm(pi);
            p.hand.clear();
            p.mana = 8;
            p.max_mana = 8;
            p.health = 12;
            p.evolution_points = 1;
            for id in [11033310, 10031210] {
                env.core.append_hand_card(pi, DeckEntry::plain(card(id)), CardOrigin::Deck, None);
            }
            let target = with_target.then(|| {
                env.core.summon_follower_to_board(1 - pi, card(10002120), "effect_summon", CardOrigin::Deck).unwrap()
            });
            env.step(PLAY_OFFSET).unwrap();
            env.step(PLAY_OFFSET).unwrap();
            assert_eq!(env.core.p(pi).emblems.len(), 1);
            let before = target.map(|id| env.core.find_unit(id).unwrap().health);
            for i in 1..=3 {
                env.step(EVOLVE_OFFSET).unwrap();
                let p = env.core.p(pi);
                assert_eq!(p.health, if i >= 2 { 14 } else { 12 });
                assert_eq!(p.evolution_points, if i == 3 { 2 } else { 1 });
                if let (Some(uid), Some(hp)) = (target, before) {
                    assert_eq!(env.core.find_unit(uid).unwrap().health, hp - 3);
                }
                if i == 3 {
                    assert!(p.emblems.is_empty());
                } else {
                    assert_eq!(p.emblems[0].activation_count(0), i);
                    let reloaded = build(&view(&env, pi, 91).unwrap()).unwrap();
                    assert_eq!(reloaded.core.p(0).emblems[0].activation_count(0), i);
                    env.step(END_TURN).unwrap();
                    env.step(END_TURN).unwrap();
                }
            }
        }
    }
}

#[test]
fn omerio_reloads_at_the_next_step_even_without_an_activation_limit() {
    let original = position(
        vec![],
        json!([
            {"kind":"amulet","card":10112210}, {"kind":"amulet","card":10112210},
            {"kind":"amulet","card":10112210}, {"kind":"unit","card":10964120,"atk":4,"hp":5}
        ]),
    );
    for reload_after in [None, Some(1), Some(2)] {
        let mut env = original.clone();
        for step in 1..=3 {
            let id = env.core.p(0).board[4 - step].entity_id();
            activate_first(&mut env, id);
            assert_eq!(env.core.p(0).health, if step == 1 { 12 } else { 14 }, "reloaded at {reload_after:?}, step {step}");
            if reload_after == Some(step) {
                env = build(&view(&env, 0, 0).unwrap()).unwrap();
            }
        }
        assert_eq!(env.core.p(0).board[1].definition().card_id, 90061110);
    }
}

#[test]
fn omerio_keeps_cycling_after_ninety_destroyed_amulets() {
    use swb_core::bundle::bundle;
    use swb_core::state::CardOrigin;
    for count in [0, 3, 27, 30, 87, 90, 93, 300] {
        let mut env = position(
            vec![],
            json!([
                {"kind":"amulet","card":10112210}, {"kind":"amulet","card":10112210},
                {"kind":"amulet","card":10112210}, {"kind":"unit","card":10964120,"atk":4,"hp":5}
            ]),
        );
        let eid = env.core.p(0).board[3].entity_id();
        if count != 0 {
            swb_core::state::hist_mut(&mut env.core.state.listener_activation_counts).push(((eid, 10964120, 0), count));
        }
        env = build(&view(&env, 0, 17).unwrap()).unwrap();
        let target = env
            .core
            .summon_follower_to_board(1, bundle().card(10002120).unwrap(), "effect_summon", CardOrigin::Deck)
            .unwrap();
        let hp = env.core.find_unit(target).unwrap().health;
        for step in 1..=3 {
            let id = env.core.p(0).board[4 - step].entity_id();
            activate_first(&mut env, id);
            assert_eq!(env.core.find_unit(target).unwrap().health, hp - 3, "starting count {count}, step {step}");
            assert_eq!(env.core.p(0).health, if step == 1 { 12 } else { 14 });
        }
        assert_eq!(env.core.p(0).board[1].definition().card_id, 90061110);
        let key = (env.core.p(0).board[0].entity_id(), 10964120, 0);
        assert!(env.core.state.listener_activation_counts.contains(&(key, count + 3)));
    }
}

#[test]
fn almaelys_keeps_alternating_when_its_countdown_has_been_extended() {
    use swb_core::bundle::bundle;
    for count in [0, 1, 7, 8, 39, 40, 41, 200, 201] {
        let mut env = position(vec![], json!([]));
        let cid = 11024120;
        let def = bundle().emblem_def("almaelys_affluent_strategist").unwrap();
        env.core.add_emblem_to_player(0, def, bundle().card(cid).unwrap()).unwrap();
        env.core.pm(0).emblems[0].activation_counts = vec![(0, count)];
        env = build(&view(&env, 0, 11).unwrap()).unwrap();
        env.core.apply(&Command::EndTurn { player_index: 0 }).unwrap();
        let p = env.core.p(0);
        assert_eq!(p.hand.len(), 1, "starting count {count}");
        assert_eq!(p.hand[0].card_id(), if count % 2 == 0 { 90021310 } else { 90021320 });
        assert_eq!(p.hand[0].current_cost(), 0);
        assert_eq!(p.emblems[0].activation_count(0), count + 1);
    }
}

#[test]
fn babelon_keeps_its_sequence_across_turns_and_reload() {
    let mut env = position(vec![10001110; 3], json!([{"kind":"amulet","card":10703210}]));
    for activation in 1..=3 {
        if activation < 3 {
            let id = env.core.p(0).hand[0].entity_id;
            activate_first(&mut env, id);
        }
        env = build(&view(&env, 0, 17).unwrap()).unwrap();
        env.core.apply(&Command::EndTurn { player_index: 0 }).unwrap();
        assert_eq!(env.core.p(0).health, if activation == 1 { 12 } else { 14 });
        assert_eq!(env.core.p(1).health, if activation == 3 { 18 } else { 20 });
        assert_eq!(env.core.p(0).board.is_empty(), activation == 3);
        if activation < 3 {
            env.core.apply(&Command::EndTurn { player_index: 1 }).unwrap();
        }
    }
}

fn return_clue(n: usize) -> Env {
    let mut env = position(
        vec![10001110; n],
        json!([
            {"kind":"amulet", "card":10113210},
            {"kind":"amulet", "card":11003210, "clue_count":1},
            {"kind":"unit", "card":11053110, "atk":2, "hp":2}
        ]),
    );
    let target = env.core.p(0).board[1].entity_id();
    activate_first(&mut env, target);
    env
}

#[test]
fn full_hand_bounce_runs_both_banished_text_and_leave_listeners() {
    let env = return_clue(9);
    let p = env.core.p(0);
    assert_eq!(p.banished.len(), 1);
    assert_eq!(p.banished[0].card_id, 11003210);
    assert_eq!(p.hand.len(), 9);
    assert_eq!(p.health, 16, "2 from Nacreheim and 2 from the nurse");
    assert_eq!(env.core.recorded_events.iter().filter(|ev| ev.kind == "card_banished").count(), 1);
    assert!(env.core.recorded_events.iter().all(|ev| ev.kind != "card_returned_to_hand"));
}

#[test]
fn free_hand_slot_returns_the_clue_without_running_banish_effects() {
    let env = return_clue(8);
    let p = env.core.p(0);
    assert_eq!(p.health, 12);
    assert!(p.banished.is_empty());
    assert_eq!(p.hand.len(), 9);
    assert_eq!(p.hand.last().unwrap().card_id(), 11003210);
}
