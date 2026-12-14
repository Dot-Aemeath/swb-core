#![cfg(feature = "environment")]

//! Dynamic values derive from the stated zone and card types, even across seats.
use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::env::{Env, CHOICE_OFFSET, END_TURN, EVOLVE_OFFSET, PLAY_OFFSET, SUPER_EVOLVE_OFFSET};
use swb_core::state::{Amulet, BoardCard, CardOrigin, CostModifier, DeckEntry, StatModifier};

fn card(id: i64) -> Card {
    bundle().card(id).unwrap()
}

fn game(pi: i64, hand: &[i64]) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let deck = vec![card(10001110); 40];
    let class = hand.first().map_or(4, |&id| card(id).class_id.max(1));
    let mut e = Env::new(deck.clone(), if pi == 0 { class } else { 6 }, deck, if pi == 0 { 6 } else { class }, 23);
    e.core.cfg.enable_mulligan = false;
    e.core.cfg.starting_player = Some(pi);
    e.reset(23).unwrap();
    let p = e.core.pm(pi);
    p.hand.clear();
    p.mana = 10;
    p.max_mana = 10;
    for &id in hand {
        e.core.append_hand_card(pi, DeckEntry::plain(card(id)), CardOrigin::Deck, None);
    }
    e
}

fn follower(e: &mut Env, owner: i64, id: i64) -> i64 {
    let uid = e.core.summon_follower_to_board(owner, card(id), "effect_summon", CardOrigin::Deck).unwrap();
    e.core.resolve_event_queue().unwrap();
    e.core.stabilize().unwrap();
    uid
}

fn amulet(e: &mut Env, owner: i64, id: i64) {
    let uid = e.core.state.allocate_entity_id();
    let mut a = Amulet::new(card(id), uid, CardOrigin::Deck).with_oid(e.core.new_oid());
    if id == 10661110 {
        a.play_mode_id = Some("crystallize_2".into());
        a.countdown = Some(2);
    }
    if id == 90001210 {
        a.clue_count = 3;
    }
    if id == 90031210 {
        a.earth_sigil_count = 3;
    }
    e.core.pm(owner).board.push(BoardCard::Amulet(a));
}

#[test]
fn solar_roar_counts_only_followers_on_both_sides() {
    for me in [0, 1] {
        for my_amulet in [None, Some(10002210), Some(90001210)] {
            for enemy_amulet in [None, Some(10002210), Some(10661110)] {
                let mut e = game(me, &[10542310]);
                if let Some(cid) = my_amulet {
                    amulet(&mut e, me, cid);
                }
                let a = follower(&mut e, me, 10001130);
                let b = follower(&mut e, 1 - me, 10001130);
                if let Some(cid) = enemy_amulet {
                    amulet(&mut e, 1 - me, cid);
                }
                e.step(PLAY_OFFSET).unwrap();
                for id in [a, b] {
                    assert_eq!(
                        e.core.find_unit(id).unwrap().health,
                        3,
                        "seat {me}, amulets {my_amulet:?}, {enemy_amulet:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn an_amulet_cannot_turn_solar_roar_into_a_kill() {
    for me in [0, 1] {
        let mut e = game(me, &[10542310]);
        amulet(&mut e, me, 10002210);
        let id = follower(&mut e, 1 - me, 10001110);
        e.step(PLAY_OFFSET).unwrap();
        assert!(e.core.state.destroyed_followers.is_empty());
        assert_eq!(e.core.find_unit(id).unwrap().health, 1);
    }
}

#[test]
fn selecting_an_ally_and_destroying_it_are_distinct_conditions() {
    let mut errors = vec![];
    for me in [0, 1] {
        for (id, action) in [
            (10372110, PLAY_OFFSET),
            (10372110, EVOLVE_OFFSET),
            (10372210, PLAY_OFFSET),
            (10653110, PLAY_OFFSET),
            (10753110, SUPER_EVOLVE_OFFSET),
        ] {
            for state in ["empty", "normal", "immune", "super"] {
                if state == "super" && action != PLAY_OFFSET {
                    continue;
                }
                let mut e = game(me, &[id]);
                e.core.pm(me).turns_started = 9;
                let target = follower(&mut e, 1 - me, 10001130);
                let selected = state != "empty";
                let immune = if card(id).class_id == 5 { 10654110 } else { 10374110 };
                let ally = selected.then(|| follower(&mut e, me, if state == "immune" { immune } else { 10001110 }));
                if state == "super" {
                    e.step(SUPER_EVOLVE_OFFSET).unwrap();
                }
                if action == PLAY_OFFSET {
                    e.step(action).unwrap();
                } else {
                    follower(&mut e, me, id);
                    e.step(action + usize::from(selected)).unwrap();
                }
                if e.core.state.pending_choice().is_some() {
                    assert!(selected);
                    e.step(CHOICE_OFFSET).unwrap();
                }
                if let Some(uid) = ally {
                    assert_eq!(e.core.try_find_board_entity(uid).is_none(), state == "normal", "{id} {state}");
                }
                let followup = match id {
                    10372110 => e.core.find_unit(target).unwrap().health == 3,
                    10372210 => e.core.p(me).hand.len() == 2,
                    10653110 => {
                        let board = &e.core.p(me).board;
                        let evolved =
                            |cid| board.iter().any(|b| b.definition().card_id == cid && b.as_unit().unwrap().evolved);
                        assert_eq!(evolved(id), evolved(90051120));
                        evolved(id)
                    }
                    10753110 => e.core.try_find_board_entity(target).is_none(),
                    _ => unreachable!(),
                };
                if followup != selected {
                    errors.push((me, id, action, state));
                }
            }
        }
    }
    assert!(errors.is_empty(), "selection-gated follow-ups disagreed at {errors:?}");
}

#[test]
fn successful_destructions_exclude_a_protected_amulet() {
    // Cross-class control: one Earth Sigil occupying a slot is not one
    // successful destruction, nor three for the charges on it.
    for me in [0, 1] {
        for n in 0..=3 {
            let mut e = game(me, &[10163110]);
            amulet(&mut e, me, 90031210);
            for _ in 0..n {
                amulet(&mut e, me, 10002210);
            }
            let id = follower(&mut e, 1 - me, 10002120);
            e.step(PLAY_OFFSET).unwrap();
            assert_eq!(e.core.state.destroyed_amulets.len(), n as usize);
            assert_eq!(e.core.p(me).earth_sigils(), 3);
            assert_eq!(e.core.find_unit(id).unwrap().health, 10 - n);
            assert_eq!(e.core.p(1 - me).health, 20 - n);
        }
    }
}

#[test]
fn clues_are_counted_before_banishment_and_earth_sigils_stay_separate() {
    for me in [0, 1] {
        for clue in [false, true] {
            let mut e = game(me, &[11053310]);
            if clue {
                amulet(&mut e, me, 90001210);
            }
            amulet(&mut e, me, 90031210);
            let id = follower(&mut e, 1 - me, 10002120);
            e.step(PLAY_OFFSET).unwrap();
            assert_eq!(e.core.find_unit(id).unwrap().health, if clue { 7 } else { 10 });
            assert_eq!((e.core.p(me).clues(), e.core.p(me).earth_sigils()), (0, 3));
        }
    }
}

#[test]
fn the_selected_wards_health_is_read_after_its_buff() {
    for me in [0, 1] {
        for hp in 1..=3 {
            let mut e = game(me, &[10262310]);
            let ward = follower(&mut e, me, 90031120);
            e.core.find_unit_mut(ward).unwrap().health = hp;
            let enemy = follower(&mut e, 1 - me, 10002120);
            e.step(PLAY_OFFSET).unwrap();
            e.step(CHOICE_OFFSET).unwrap();
            assert_eq!(e.core.find_unit(ward).unwrap().health, hp + 1);
            assert_eq!(e.core.find_unit(enemy).unwrap().health, 10 - (hp + 1));
        }
    }
}

#[test]
fn a_discarded_cards_current_cost_is_available_even_after_it_leaves() {
    for me in [0, 1] {
        for cost in [0, 1, 3, 7] {
            let mut e = game(me, &[10144110, 10001110]);
            e.core.pm(me).hand[1].cost_modifiers.push(CostModifier {
                modifier_id: 1,
                mode: swb_core::types::CostChangeMode::Set,
                amount: cost,
                lifetime: swb_core::state::ModifierLifetime::PERMANENT,
            });
            let enemy = follower(&mut e, 1 - me, 10002120);
            e.step(PLAY_OFFSET).unwrap();
            e.step(CHOICE_OFFSET).unwrap();
            assert!(e.core.p(me).hand.is_empty());
            assert_eq!(e.core.find_unit(enemy).unwrap().health, 10 - cost);
        }
    }
}

#[test]
fn a_selected_artifact_uses_hand_attack_including_modifiers() {
    for me in [0, 1] {
        let mut e = game(me, &[10473110, 90072110]);
        e.core.pm(me).hand[1].add_stat_modifier(StatModifier {
            modifier_id: 1,
            attack_delta: 2,
            health_delta: 1,
            lifetime: swb_core::state::ModifierLifetime::PERMANENT,
        });
        let enemy = follower(&mut e, 1 - me, 10002120);
        e.step(PLAY_OFFSET).unwrap();
        e.step(CHOICE_OFFSET).unwrap();
        assert_eq!(e.core.p(me).hand.len(), 1);
        assert_eq!(e.core.find_unit(enemy).unwrap().health, 3);
    }
}

#[test]
fn counting_discards_excludes_deck_banishments_and_non_clue_cards() {
    for me in [0, 1] {
        for n in 0..=3 {
            let mut hand = vec![11044110, 10002210, 10001110];
            hand.extend(vec![90001210; n]);
            let mut e = game(me, &hand);
            let id = follower(&mut e, 1 - me, 10002120);
            let u = e.core.find_unit_mut(id).unwrap();
            u.max_health = 30;
            u.health = 30;
            e.step(PLAY_OFFSET).unwrap();
            assert!(e.core.p(me).deck.is_empty());
            assert_eq!(e.core.p(me).hand.len(), 2);
            assert_eq!(e.core.find_unit(id).unwrap().health, 30 - 8 * n as i64);
        }
    }
}

#[test]
fn actual_defense_restored_sets_the_leaders_healing_at_turn_end() {
    for me in [0, 1] {
        for missing in 0..=4 {
            let mut e = game(me, &[]);
            let id = follower(&mut e, me, 10342110);
            e.core.find_unit_mut(id).unwrap().health -= missing;
            e.core.pm(me).health = 10;
            e.step(END_TURN).unwrap();
            assert_eq!(e.core.find_unit(id).unwrap().health, 5);
            assert_eq!(e.core.p(me).health, 10 + missing);
        }
    }
}
