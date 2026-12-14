#![cfg(feature = "search")]

//! A public snapshot must preserve the next rule outcome for observable inputs.
use serde_json::json;
use swb_core::bundle::{bundle, load_bundle};
use swb_core::engine::DamageType;
use swb_core::env::Env;
use swb_core::kw::Rt;
use swb_core::search::live::{build, view, LiveEmblem};
use swb_core::state::{CardOrigin, Command, DeathCause, StatModifier};

fn position(hand: &[i64]) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "first": 1, "turn": 16,
        "me": {"class_id": 7, "hp": 20, "pp": 10, "max_pp": 10, "turns_started": 8,
               "hand": hand, "deck": [10001110,10001110], "extra_pp_available": true},
        "opp": {"class_id": 4, "hp": 20, "turns_started": 8, "deck_count": 20, "hand_hidden": 4}
    }))
    .unwrap();
    build(&spec).unwrap()
}

fn reload(env: &Env) -> Env {
    let spec = view(env, 0, 29).unwrap();
    let json = serde_json::to_string(&spec).unwrap();
    build(&serde_json::from_str(&json).unwrap()).unwrap()
}

#[test]
fn reloading_between_dragon_attacks_cannot_grant_a_third_hit() {
    // Reduced from a recorded match. After play 2, only reusing
    // attacker 1 twice more would let attacker 0 go through both Wards.
    use swb_core::search::plan::{find_lethal, legal, Stats};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "first": 0, "turn": 17,
        "me": {"class_id": 4, "hp": 11, "pp": 2, "max_pp": 9, "turns_started": 9,
               "hand": [10844110,10741110], "deck": [10001110],
               "board": [{"kind":"unit", "card":10844120, "atk":9, "hp":9, "super_evolved":true, "evolved":true},
                         {"kind":"unit", "card":10843110, "atk":6, "hp":2, "summoned_this_turn":true}]},
        "opp": {"class_id": 1, "hp": 4, "turns_started": 8, "deck_count": 5,
                "board": [{"kind":"unit", "card":10614110, "atk":7, "hp":7},
                          {"kind":"unit", "card":90011120, "atk":3, "hp":3, "evolved":true},
                          {"kind":"unit", "card":90011120, "atk":3, "hp":3, "evolved":true},
                          {"kind":"unit", "card":90011120, "atk":3, "hp":3, "evolved":true}]}
    }))
    .unwrap();
    let mut root = build(&spec).unwrap();
    root.step(18).unwrap();
    for mut env in [root.clone(), reload(&root)] {
        let u = env.core.p(0).board[1].as_unit().unwrap();
        assert_eq!((u.attacks_per_turn(), u.attacks_remaining), (2, 1));
        env.step(2).unwrap();
        assert!(find_lethal(&env, 0, 500, None, &mut Stats::default()).is_none());
        env.step(18).unwrap();
        assert_eq!(legal(&mut env), [0, 12, 24]);
        env.step(24).unwrap();
        env.step(12).unwrap();
        assert_eq!(env.core.p(1).health, 3);
    }
}

fn play(env: &mut Env) {
    env.core.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "normal".into() }).unwrap();
    assert!(env.core.state.pending_choice().is_none());
}

fn end(env: &mut Env) {
    env.core.apply(&Command::EndTurn { player_index: env.core.current_player() }).unwrap();
}

#[test]
fn separate_hand_buffs_keep_their_expiry_and_totals_across_play() {
    let mut e = position(&[10001110]);
    e.core.pm(0).mana = 2;
    for (id, duration, expires) in [(1, "permanent", None), (2, "until_end_of_turn", Some(0))] {
        e.core.pm(0).hand[0].add_stat_modifier(StatModifier {
            modifier_id: id,
            attack_delta: 1,
            health_delta: 1,
            lifetime: swb_core::state::ModifierLifetime::new(
                swb_core::types::ModifierDuration::from_str_opt(duration).unwrap(),
                expires,
            )
            .unwrap(),
        });
    }
    let mut copy = reload(&e);
    for env in [&mut e, &mut copy] {
        play(env);
        let u = env.core.p(0).board[0].as_unit().unwrap();
        assert_eq!((u.attack, u.health, u.stat_modifiers.len()), (4, 4, 2));
        end(env);
        let u = env.core.p(0).board[0].as_unit().unwrap();
        assert_eq!((u.attack, u.health), (3, 3));
    }
}

#[test]
fn second_player_refresh_marker_survives_either_viewer() {
    let mut env = position(&[]);
    env.core.pm(0).turns_started = 5;
    env.core.pm(0).extra_pp_refresh_done = false;
    end(&mut env);
    end(&mut env);
    assert!(env.core.p(0).extra_pp_refresh_done);
    assert!(reload(&env).core.p(0).extra_pp_refresh_done);
    end(&mut env);
    let from_first = build(&view(&env, 1, 42).unwrap()).unwrap();
    assert!(from_first.core.p(1).extra_pp_refresh_done);
    assert!(!from_first.core.p(0).extra_pp_refresh_done);
}

fn unit(env: &mut Env, card: i64) -> i64 {
    env.core.summon_follower_to_board(0, bundle().card(card).unwrap(), "effect_summon", CardOrigin::Deck).unwrap()
}

#[test]
fn aether_counts_distinct_deck_names_and_free_spaces_not_copies() {
    let triple = [10863110, 10962120, 10361120];
    for (deck, already, count) in [
        (triple.repeat(3), 0, 3),
        (vec![10001110; 9], 0, 1),
        (triple.repeat(3), 2, 2),
        (triple.repeat(3), 4, 0),
        (vec![10031310, 10002120], 0, 0),
    ] {
        let mut spec = view(&position(&[10264110]), 0, 12).unwrap();
        spec.me.class_id = 6;
        spec.me.deck = deck.clone();
        let mut env = build(&spec).unwrap();
        for _ in 0..already {
            unit(&mut env, 10001110);
        }
        let mut restored = reload(&env);
        for e in [&mut env, &mut restored] {
            play(e);
            let p = e.core.p(0);
            let summoned = &p.board[already + 1..];
            assert_eq!(summoned.len(), count);
            assert_eq!(p.deck.len(), deck.len() - count);
            let mut ids: Vec<_> = summoned.iter().map(|b| b.definition().card_id).collect();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), count);
            for id in ids {
                let n = deck.iter().filter(|&&c| c == id).count();
                assert_eq!(p.deck.iter().filter(|d| d.card.card_id == id).count() + 1, n);
            }
            assert_eq!(p.cooperation, (already + 1 + count) as i64);
            assert_eq!(view(e, 1, 12).unwrap().opp.revealed.len(), count + 1);
        }
    }
}

#[test]
fn exhausted_fresh_puppet_cannot_go_face_with_a_second_attack_after_reload() {
    let mut original = position(&[90034350]);
    original.core.pm(0).super_evolution_points = 1;
    let puppet = unit(&mut original, 90071110);
    original.core.apply(&Command::SuperEvolve { player_index: 0, unit_id: puppet }).unwrap();
    let mut targets = vec![];
    for _ in 0..2 {
        targets.push(
            original
                .core
                .summon_follower_to_board(1, bundle().card(10001110).unwrap(), "effect_summon", CardOrigin::Deck)
                .unwrap(),
        );
    }
    original.core.apply(&Command::Attack { player_index: 0, attacker_id: puppet, target_id: Some(targets[0]) }).unwrap();
    let mut rebuilt = reload(&original);
    for env in [&mut original, &mut rebuilt] {
        let id = env.core.p(0).board[0].entity_id();
        assert_eq!(env.core.find_unit(id).unwrap().attacks_remaining, 0);
        env.core.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "normal".into() }).unwrap();
        if let Some(req) = env.core.state.pending_choice() {
            let option_id = req.options.iter().find(|o| o.entity_id == Some(id)).unwrap().option_id.clone();
            env.core.apply(&Command::Choose { player_index: 0, option_id }).unwrap();
        }
        let enemy = env.core.p(1).board[0].entity_id();
        let moves = env.core.legal_commands().unwrap();
        assert!(moves.contains(&Command::Attack { player_index: 0, attacker_id: id, target_id: Some(enemy) }));
        assert!(!moves.contains(&Command::Attack { player_index: 0, attacker_id: id, target_id: None }));
    }
}

#[test]
fn griffon_gaining_storm_after_combat_clears_rush_but_does_not_refresh() {
    let mut spec = view(&position(&[10062120]), 0, 17).unwrap();
    spec.me.class_id = 6;
    spec.me.evo = 1;
    spec.me.board.push(serde_json::from_value(json!({"kind":"amulet", "card":10963210})).unwrap());
    let mut e = build(&spec).unwrap();
    let amulet_id = e.core.p(0).board[0].entity_id();
    let target =
        e.core.summon_follower_to_board(1, bundle().card(10001110).unwrap(), "effect_summon", CardOrigin::Deck).unwrap();
    play(&mut e);
    let id = e.core.p(0).board[1].entity_id();
    e.core.apply(&Command::Evolve { player_index: 0, unit_id: id }).unwrap();
    e.core.apply(&Command::Attack { player_index: 0, attacker_id: id, target_id: Some(target) }).unwrap();
    assert!(e.core.find_unit(id).unwrap().rush_only);
    e.core.apply(&Command::ActivateAmulet { player_index: 0, amulet_id }).unwrap();
    let mut copy = reload(&e);
    for env in [&mut e, &mut copy] {
        let id = env.core.p(0).board[0].entity_id();
        let u = env.core.find_unit(id).unwrap();
        assert!(u.has_rt(Rt::Storm));
        assert!(!u.rush_only);
        assert!(!u.can_attack && u.attacks_remaining == 0);
        env.core.find_unit_mut(id).unwrap().grant_attacks_per_turn(2, swb_core::state::ModifierLifetime::PERMANENT);
        assert!(env.core.find_unit(id).unwrap().can_attack_leader());
    }
}

#[test]
fn runecraft_rush_only_survives_mid_turn_reload_before_a_generated_second_attack() {
    let mut spec = view(&position(&[10834110, 10931110]), 0, 0).unwrap();
    spec.me.class_id = 3;
    spec.me.hand_info[0].spellboost = 20;
    let mut env = build(&spec).unwrap();
    play(&mut env);
    play(&mut env);
    assert_eq!(env.core.p(0).hand[1].card_id(), 90034350);
    let ward =
        env.core.summon_follower_to_board(1, bundle().card(10001120).unwrap(), "effect_summon", CardOrigin::Deck).unwrap();
    let rush = env.core.p(0).board[1].entity_id();
    env.core.apply(&Command::Attack { player_index: 0, attacker_id: rush, target_id: Some(ward) }).unwrap();
    let mut rebuilt = reload(&env);
    for e in [&mut env, &mut rebuilt] {
        let rush = e.core.p(0).board[1].entity_id();
        e.core.apply(&Command::PlayCard { player_index: 0, hand_index: 1, mode_id: "normal".into() }).unwrap();
        let req = e.core.state.pending_choice().unwrap();
        let option_id = req.options.iter().find(|o| o.entity_id == Some(rush)).unwrap().option_id.clone();
        e.core.apply(&Command::Choose { player_index: 0, option_id }).unwrap();
        let u = e.core.find_unit(rush).unwrap();
        assert_eq!(u.attacks_remaining, 1);
        assert!(u.can_attack_units());
        assert!(!u.can_attack_leader());
        assert!(!e.core.legal_commands().unwrap().contains(&Command::Attack {
            player_index: 0,
            attacker_id: rush,
            target_id: None
        }));
    }
}

#[test]
fn evolving_a_veteran_does_not_extend_a_temporary_attack_restriction() {
    let mut env = position(&[]);
    env.core.pm(0).super_evolution_points = 1;
    let id = unit(&mut env, 10072110);
    end(&mut env);
    end(&mut env);
    env.core.find_unit_mut(id).unwrap().add_attack_restriction(
        swb_core::state::AttackRestriction::CannotAttack,
        swb_core::state::ModifierLifetime::new(swb_core::types::ModifierDuration::UntilEndOfOpponentTurn, Some(0)).unwrap(),
    );
    env.core.apply(&Command::SuperEvolve { player_index: 0, unit_id: id }).unwrap();
    assert!(!env.core.find_unit(id).unwrap().can_attack_leader());
    let mut copy = reload(&env);
    for e in [&mut env, &mut copy] {
        end(e);
        let u = e.core.p(0).board[0].as_unit().unwrap();
        assert!(u.attack_restrictions.is_empty());
        assert!(u.can_attack_leader());
        end(e);
        let id = e.core.p(0).board[0].entity_id();
        assert!(e.core.legal_commands().unwrap().contains(&Command::Attack {
            player_index: 0,
            attacker_id: id,
            target_id: None
        }));
    }
}

#[test]
fn destroyed_artifact_history_drives_gilks_fanfare_after_reload() {
    let mut e = position(&[10871130]);
    let id = unit(&mut e, 90071130);
    e.core.attempt_effect_destroy_unit(id, 1, None, None).unwrap();
    e.core.stabilize().unwrap();
    assert_eq!(e.core.state.destroyed_followers.len(), 1);
    let mut copy = reload(&e);
    for env in [&mut e, &mut copy] {
        play(env);
        assert_eq!(env.core.p(0).hand.iter().map(|c| c.card_id()).collect::<Vec<_>>(), vec![90071130]);
        assert!(view(env, 1, 0).unwrap().opp.hand.is_empty());
        assert_eq!(env.core.p(0).followers_destroyed_this_turn, 1);
    }
}

#[test]
fn destroyed_crystal_is_restored_as_an_amulet_without_becoming_a_follower_death() {
    let mut e = position(&[10664110]);
    let card = bundle().card(10661110).unwrap();
    let mode = bundle().modes_for(card.card_id).iter().find(|m| m.is_crystallize()).unwrap();
    e.core.record_destroyed_amulet(
        0,
        card,
        DeathCause::CountdownExpired,
        false,
        false,
        CardOrigin::Deck,
        None,
        Some(mode.mode_id.clone()),
        mode.countdown,
    );
    let mut copy = reload(&e);
    for env in [&mut e, &mut copy] {
        assert!(env.core.state.destroyed_followers.is_empty());
        play(env);
        assert_eq!(env.core.p(0).board.len(), 2);
        let crystal = env.core.p(0).board[1].as_amulet().unwrap();
        assert_eq!(crystal.play_mode_id.as_ref(), Some(&mode.mode_id));
        assert_eq!(crystal.countdown, mode.countdown);
    }
}

#[test]
fn hand_and_board_retain_granted_immunity_during_mass_destruction() {
    let mut e = position(&[90072110, 10371110]);
    let h = &mut e.core.pm(0).hand[0];
    h.effect_destroy_immunity = true;
    h.add_keyword(Rt::Ward, swb_core::state::ModifierLifetime::PERMANENT);
    let mut copy = reload(&e);
    for env in [&mut e, &mut copy] {
        play(env);
        assert!(env.core.p(0).board[0].as_unit().unwrap().has_rt(Rt::Ward));
        let mut after_play = reload(env);
        for test in [env, &mut after_play] {
            play(test);
            assert_eq!(test.core.p(0).board.len(), 2);
            assert_eq!(test.core.p(0).board[0].definition().card_id, 90072110);
        }
    }
}

#[test]
fn displayed_hand_stats_and_keywords_survive_the_next_play() {
    let mut env = position(&[10131110]);
    let h = &mut env.core.pm(0).hand[0];
    h.apply_spellboost(3);
    h.add_stat_modifier(StatModifier {
        modifier_id: 1,
        attack_delta: 3,
        health_delta: 3,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    h.add_keyword(Rt::Storm, swb_core::state::ModifierLifetime::PERMANENT);
    let mut copy = reload(&env);
    for e in [&mut env, &mut copy] {
        assert_eq!(e.core.p(0).hand[0].spellboost_count, 3);
        assert!(view(e, 1, 0).unwrap().opp.hand_info.is_empty());
        play(e);
        let u = e.core.p(0).board[0].as_unit().unwrap();
        assert_eq!((u.attack, u.health), (4, 4));
        assert!(u.can_attack_leader());
    }
}

#[test]
fn silenced_puppet_does_not_recover_its_end_listener_on_reload() {
    let mut env = position(&[]);
    let id = unit(&mut env, 90071110);
    env.core.find_unit_mut(id).unwrap().remove_all_abilities();
    let mut copy = reload(&env);
    for e in [&mut env, &mut copy] {
        end(e);
        end(e);
        assert_eq!(e.core.p(0).board.len(), 1);
    }
}

#[test]
fn unused_extra_pp_is_refundable_after_reload() {
    let mut env = position(&[]);
    env.core.apply(&Command::UseExtraPP { player_index: 0 }).unwrap();
    let mut copy = reload(&env);
    for e in [&mut env, &mut copy] {
        assert_eq!(e.core.effective_mana_cap(0), 11);
        end(e);
        assert!(e.core.p(0).extra_pp_available);
        assert_eq!(e.core.p(0).extra_pp_uses, 0);
    }
}

#[test]
fn leader_attack_before_reload_is_still_seen_next_turn() {
    let mut env = position(&[10021110]);
    play(&mut env);
    let id = env.core.p(0).board[0].entity_id();
    env.core.apply(&Command::Attack { player_index: 0, attacker_id: id, target_id: None }).unwrap();
    let mut copy = reload(&env);
    for e in [&mut env, &mut copy] {
        assert_eq!(e.core.p(0).follower_attacks_this_turn, 1);
        end(e);
        end(e);
        assert_eq!(e.core.p(0).follower_leader_attacks_last_turn, 1);
    }
}

#[test]
fn once_per_turn_is_bound_to_each_listener_across_reloads() {
    let mut env = position(&[10031310, 10031310]);
    unit(&mut env, 11021120);
    play(&mut env);
    assert_eq!(env.core.p(1).health, 18);
    unit(&mut env, 11021120);
    let mut copy = reload(&env);
    for e in [&mut env, &mut copy] {
        play(e);
        assert_eq!(e.core.p(1).health, 16, "only the second copy is unused");
    }
}

#[test]
fn emblem_listener_does_not_evolve_the_second_follower_after_reload() {
    let mut spec = view(&position(&[10021110, 10021110]), 0, 1).unwrap();
    spec.me.emblems.push(LiveEmblem { id: "yuel_societte_dancing_duo".into(), ..Default::default() });
    let mut env = build(&spec).unwrap();
    play(&mut env);
    assert!(env.core.p(0).board[0].as_unit().unwrap().evolved);
    let mut copy = reload(&env);
    for e in [&mut env, &mut copy] {
        play(e);
        assert!(!e.core.p(0).board[1].as_unit().unwrap().evolved);
    }
}

fn hit_leader(env: &mut Env, player: i64) -> i64 {
    env.core.apply_damage(None, None, 1, DamageType::Effect, 1 - player, Some(player)).unwrap().actual_amount
}

fn check_leader_damage_observations(env: &Env, target: i64, delta: i64, protected: bool) {
    use swb_core::obs::{encode_v3, OBS_V3_SIZE};
    use swb_core::obs_v4::{encode_v4_from_engine, OBS_V4_SIZE};
    for viewer in [0, 1] {
        let side = (target != viewer) as usize;
        let mut compact = [0; OBS_V3_SIZE];
        let mut full = [0; OBS_V4_SIZE];
        encode_v3(&env.core, viewer, &mut compact).unwrap();
        encode_v4_from_engine(&env.core, viewer, 0, &Default::default(), &mut full).unwrap();
        let offset = 49 + side * 2;
        assert_eq!(full[offset..offset + 2], [(-delta).max(0) as u8, if protected { 0 } else { 255 }], "viewer {viewer}");
        assert_eq!(full[1663 + side], delta.max(0) as u8);
        let exists = (delta != 0 || protected) as u8;
        assert_eq!((compact[1023] >> (3 + side)) & 1, exists);
        assert_eq!((full[31] >> (3 + side)) & 1, exists);
        let bits = (delta.clamp(-4, 3) as u8 & 7) | ((protected as u8) << 3);
        assert_eq!((compact[303] >> (4 * side)) & 15, bits);
    }
}

#[test]
fn leader_damage_summaries_include_only_active_sources_and_have_the_correct_sign() {
    let mut env = position(&[]);
    let id = unit(&mut env, 10001110);
    env.core.pm(1).leader_damage_modifiers.push(swb_core::state::LeaderDamageModifier {
        modifier_id: 42,
        amount: -1,
        lifetime: swb_core::state::ModifierLifetime::new(swb_core::types::ModifierDuration::WhileSourceInPlay, None)
            .unwrap(),
        source_controller: Some(0),
        source_entity_id: Some(id),
        source_card_id: Some(10001110),
        mode: swb_core::types::LeaderDamageMode::Additive,
    });
    assert_eq!(hit_leader(&mut env, 1), 0);
    check_leader_damage_observations(&env, 1, -1, false);
    env.core.pm(0).board.clear();
    assert_eq!(hit_leader(&mut env, 1), 1);
    check_leader_damage_observations(&env, 1, 0, false);
}

#[test]
fn damage_bound_to_one_of_two_identical_followers_keeps_its_source_across_both_views() {
    use swb_core::search::hash::{public_key, state_key};
    let mut env = position(&[]);
    let first = unit(&mut env, 10001110);
    let second = unit(&mut env, 10001110);
    env.core.pm(1).leader_damage_modifiers.push(swb_core::state::LeaderDamageModifier {
        modifier_id: 42,
        amount: 1,
        lifetime: swb_core::state::ModifierLifetime::new(swb_core::types::ModifierDuration::WhileSourceInPlay, Some(0))
            .unwrap(),
        source_controller: Some(0),
        source_entity_id: Some(second),
        source_card_id: Some(10001110),
        mode: swb_core::types::LeaderDamageMode::Additive,
    });
    let mut other = env.clone();
    other.core.pm(1).leader_damage_modifiers[0].source_entity_id = Some(first);
    for viewer in [0, 1] {
        if viewer == 1 {
            end(&mut env);
            end(&mut other);
        }
        let spec = view(&env, viewer, 79).unwrap();
        let mut copy = build(&serde_json::from_str(&serde_json::to_string(&spec).unwrap()).unwrap()).unwrap();
        assert_eq!(hit_leader(&mut copy, 1 - viewer), 2);
        assert_ne!(public_key(&env, viewer), public_key(&other, viewer));
        assert_ne!(state_key(&env), state_key(&other));
        let mut remove_source = copy.clone();
        remove_source.core.pm(viewer).board.remove(1);
        assert_eq!(hit_leader(&mut remove_source, 1 - viewer), 1);
        assert!(view(&remove_source, viewer, 42).unwrap().opp.leader_damage_modifiers.is_empty());
        copy.core.pm(viewer).board.remove(0);
        assert_eq!(hit_leader(&mut copy, 1 - viewer), 2);
        copy.core.pm(viewer).board.remove(0);
        assert_eq!(hit_leader(&mut copy, 1 - viewer), 1);
    }
}

#[test]
fn damage_summary_keeps_bonus_under_a_temporary_zero_replacement() {
    let mut e = position(&[10474120, 10474120]);
    play(&mut e);
    end(&mut e);
    end(&mut e);
    play(&mut e);
    assert_eq!(hit_leader(&mut e, 1), 3);
    check_leader_damage_observations(&e, 1, 2, false);
    end(&mut e);
    let mut opponent = view(&e, 1, 42).unwrap();
    opponent.me.hand = serde_json::from_value(json!([10444120])).unwrap();
    opponent.me.pp = 10;
    opponent.me.max_pp = 10;
    let mut opp = build(&opponent).unwrap();
    opp.core.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "enhance_10".into() }).unwrap();
    for mut env in [reload(&opp), opp] {
        check_leader_damage_observations(&env, 0, 2, true);
        assert_eq!(hit_leader(&mut env, 0), 0);
        end(&mut env);
        check_leader_damage_observations(&env, 0, 2, true);
        end(&mut env);
        check_leader_damage_observations(&env, 0, 2, false);
    }
}

#[test]
fn successive_michelles_report_only_the_old_pair_with_an_extra_barrier() {
    use swb_core::obs::{encode_v3, OBS_V3_SIZE};
    let mut e = position(&[10813110, 10813110]);
    play(&mut e);
    end(&mut e);
    end(&mut e);
    play(&mut e);
    for env in [reload(&e), e] {
        for viewer in [0, 1] {
            let mut bytes = [0; OBS_V3_SIZE];
            encode_v3(&env.core, viewer, &mut bytes).unwrap();
            let start = 104 + viewer as usize * 60;
            let slots: Vec<_> = bytes[start..start + 60]
                .as_chunks::<12>()
                .0
                .iter()
                .map(|row| (row[7] & 16 != 0, row[10], row[11]))
                .collect();
            assert_eq!(slots, [(true, 0, 1), (true, 0, 1), (true, 0, 0), (true, 0, 0), (false, 0, 0)]);
        }
    }
}

#[test]
fn an_additional_barrier_changes_the_two_fang_lethal() {
    use swb_core::obs::{encode_v3, OBS_V3_SIZE};
    use swb_core::search::plan::{find_lethal, legal, Stats};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut seen = Vec::new();
    for charges in [1, 2] {
        let spec = serde_json::from_value(json!({
            "first":1,"turn":16,
            "me":{"turns_started":8, "class_id":4, "hp":18,"pp":0,"max_pp":10,
                "evo":0, "super_evo":0, "extra_pp_available":false, "hand":[90044320,90044320],
                "deck":[10001110], "board":[{"kind":"unit","card":10001130,"atk":4,"hp":5}]},
            "opp":{"turns_started":8, "class_id":6, "hp":4, "deck_count":20,
                "board":[{"kind":"unit","card":10161120,"atk":2,"hp":1,"max_hp":3,"barrier":charges}]}
        }))
        .unwrap();
        let mut env = build(&spec).unwrap();
        assert_eq!(legal(&mut env), [0, 1, 2, 11]);
        let mut pair = [[0u8; OBS_V3_SIZE]; 2];
        for viewer in 0..2 {
            encode_v3(&env.core, viewer, &mut pair[viewer as usize]).unwrap();
        }
        seen.push(pair);
        for mut e in [reload(&env), env] {
            assert_eq!(find_lethal(&e, 0, 1000, None, &mut Stats::default()).is_some(), charges == 1);
            e.step(1).unwrap();
            e.step(1).unwrap();
            if charges == 1 {
                assert_eq!(legal(&mut e), [0, 10]);
                e.step(10).unwrap();
                assert_eq!(e.core.p(1).health, 0);
            } else {
                assert_eq!(legal(&mut e), [0, 11]);
                assert_eq!(e.core.p(1).board[0].as_unit().unwrap().barrier_charges, 0);
            }
        }
    }
    for (viewer, offset) in [(0, 175), (1, 115)] {
        let changed: Vec<_> = seen[0][viewer]
            .iter()
            .zip(&seen[1][viewer])
            .enumerate()
            .filter_map(|(i, (a, b))| (a != b).then_some(i))
            .collect();
        assert_eq!(changed, [offset]);
        assert_eq!(seen[1][viewer][offset], 1);
    }
}

#[test]
fn zooey_protection_expires_at_the_same_boundary_from_both_seats() {
    let mut env = position(&[10444120]);
    env.core.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "enhance_10".into() }).unwrap();
    assert_eq!(env.core.p(0).health, 1);
    let mut copy = reload(&env);
    for e in [&mut env, &mut copy] {
        assert_eq!(hit_leader(e, 0), 0);
        end(e);
        let mut opponent = build(&view(e, 1, 42).unwrap()).unwrap();
        for (test, protected) in [(e, 0), (&mut opponent, 1)] {
            check_leader_damage_observations(test, protected, 0, true);
            assert_eq!(hit_leader(test, protected), 0);
            end(test);
            check_leader_damage_observations(test, protected, 0, false);
            assert_eq!(hit_leader(test, protected), 1);
        }
    }
}

#[test]
fn beelzebub_damage_bonus_persists_through_both_turns() {
    let mut env = position(&[10474120]);
    play(&mut env);
    let mut copy = reload(&env);
    for e in [&mut env, &mut copy] {
        for _ in 0..2 {
            check_leader_damage_observations(e, 1, 1, false);
            assert_eq!(hit_leader(e, 1), 2);
            end(e);
        }
        assert_eq!(hit_leader(e, 1), 2);
    }
}

#[test]
fn temporary_hand_discount_and_attack_gain_expire_together() {
    let mut env = position(&[90021110, 10914120]);
    unit(&mut env, 10122110);
    play(&mut env);
    let base = bundle().card(10122110).unwrap().attack.unwrap();
    let mut copy = reload(&env);
    for e in [&mut env, &mut copy] {
        assert_eq!(e.core.p(0).hand[0].current_cost(), 8);
        assert_eq!(e.core.p(0).board[0].as_unit().unwrap().attack, base + 1);
        end(e);
        assert_eq!(e.core.p(0).hand[0].current_cost(), 9);
        assert_eq!(e.core.p(0).board[0].as_unit().unwrap().attack, base);
    }
}

#[test]
fn compact_snapshot_keeps_a_granted_ambush_until_the_follower_attacks() {
    // 10871120 super-evolved next to Castle Artifact. The recording
    // exposes the active status without an extra keyword delta.
    let e = position(&[]);
    let mut spec = serde_json::to_value(view(&e, 0, 0).unwrap()).unwrap();
    spec["me"]["board"] = json!([{"card":90072120,"kind":"unit","atk":1,"hp":5,"ambush":true}]);
    spec["opp"]["board"] = json!([{"card":10001110,"kind":"unit","atk":2,"hp":2}]);
    let mut env = build(&serde_json::from_value(spec).unwrap()).unwrap();
    end(&mut env);
    let u = env.core.p(0).board[0].as_unit().unwrap();
    assert!(u.ambush_active && u.has_rt(Rt::Ambush));
    assert!(!swb_core::engine::Engine::is_follower_attack_target(u));
    end(&mut env);
    let mut copy = reload(&env);
    for e in [&mut env, &mut copy] {
        assert!(e.core.p(0).board[0].as_unit().unwrap().ambush_active);
        let id = e.core.p(0).board[0].entity_id();
        e.core.attack(id, None).unwrap();
        assert!(!e.core.p(0).board[0].as_unit().unwrap().ambush_active);
        end(e);
        assert!(!e.core.p(0).board[0].as_unit().unwrap().ambush_active);
    }
}

#[test]
fn compact_snapshot_keeps_each_granted_barrier_charge_and_spends_it_once() {
    let e = position(&[]);
    for count in [0, 1, 2] {
        let mut spec = serde_json::to_value(view(&e, 0, 0).unwrap()).unwrap();
        spec["me"]["board"] = json!([{"card":10001110,"kind":"unit","atk":2,"hp":3,"barrier":count}]);
        let mut env = build(&serde_json::from_value(spec).unwrap()).unwrap();
        end(&mut env);
        let u = env.core.p(0).board[0].as_unit().unwrap();
        assert_eq!(u.barrier_charges, count);
        assert_eq!(u.has_rt(Rt::Barrier), count > 0);
        let id = u.entity_id;
        for i in 0..=count {
            let hit = env.core.apply_damage(None, Some(id), 1, DamageType::Effect, 1, None).unwrap();
            assert_eq!(hit.actual_amount, i64::from(i == count));
        }
    }
}

#[test]
fn a_permanent_grant_over_the_spys_temporary_ambush_survives_expiry() {
    use swb_core::search::hash::{public_key, state_key};
    let mut env = position(&[10962110]);
    play(&mut env);
    let mut alt = env.clone();
    alt.core.pm(0).board[0].as_unit_mut().unwrap().add_keyword(Rt::Ambush, swb_core::state::ModifierLifetime::PERMANENT);
    let keys = |e: &Env| [state_key(e), public_key(e, 0), public_key(e, 1)];
    let active = |mut e: Env| {
        end(&mut e);
        end(&mut e);
        e.core.p(0).board[0].as_unit().unwrap().ambush_active
    };
    assert!(!active(env.clone()) && active(alt.clone()) && active(reload(&alt)));
    for (x, y) in keys(&env).into_iter().zip(keys(&alt)) {
        assert_ne!(x, y);
    }
    assert_eq!(public_key(&alt, 0), public_key(&reload(&alt), 0));
}

#[test]
fn spy_loses_temporary_ambush_after_the_opponents_turn() {
    let mut env = position(&[10962110]);
    play(&mut env);
    let mut copy = reload(&env);
    for e in [&mut env, &mut copy] {
        end(e);
        assert!(e.core.p(0).board[0].as_unit().unwrap().ambush_active);
        end(e);
        let spy = e.core.p(0).board[0].as_unit().unwrap();
        assert!(!spy.ambush_active && !spy.has_rt(Rt::Ambush));
    }
}

#[test]
fn knight_recovers_both_attacks_next_turn_after_spending_one() {
    let mut env = position(&[10021110, 10423310]);
    play(&mut env);
    env.step(swb_core::env::PLAY_OFFSET).unwrap();
    env.step(swb_core::env::CHOICE_OFFSET).unwrap();
    let attacker_id = env.core.p(0).board[0].entity_id();
    env.core.apply(&Command::Attack { player_index: 0, attacker_id, target_id: None }).unwrap();
    let mut copy = reload(&env);
    for e in [&mut env, &mut copy] {
        assert_eq!(e.core.p(0).board[0].as_unit().unwrap().attacks_remaining, 1);
        end(e);
        end(e);
        assert_eq!(e.core.p(0).board[0].as_unit().unwrap().attacks_remaining, 2);
    }
}

fn target_enemy(spell: i64) -> Env {
    let mut spec = view(&position(&[spell]), 0, 1).unwrap();
    spec.opp.board = serde_json::from_value(json!([{"kind":"unit","card":10002120,"atk":10,"hp":10}])).unwrap();
    let mut env = build(&spec).unwrap();
    env.step(swb_core::env::PLAY_OFFSET).unwrap();
    if env.core.state.pending_choice().is_some() {
        env.step(swb_core::env::CHOICE_OFFSET).unwrap();
    }
    env
}

#[test]
fn destroy_and_banish_grants_trigger_on_the_affected_players_end() {
    let destroy = target_enemy(10261120);
    let mut spec = view(&position(&[]), 0, 1).unwrap();
    spec.me.board =
        serde_json::from_value(json!([{"kind":"unit","card":10704110,"atk":6,"hp":6,"can_attack":true}])).unwrap();
    spec.opp.board = serde_json::from_value(json!([{"kind":"unit","card":10002120,"atk":10,"hp":10}])).unwrap();
    let mut banish = build(&spec).unwrap();
    banish.step(swb_core::env::ATTACK_OFFSET + 1).unwrap();
    for (original, exile) in [(destroy, false), (banish, true)] {
        let restored = reload(&original);
        for mut e in [original, restored] {
            end(&mut e);
            assert_eq!(e.core.p(1).board.len(), 1);
            end(&mut e);
            assert!(e.core.p(1).board.is_empty(), "banish={exile}");
            assert_eq!(e.core.p(1).banished.len(), exile as usize);
            assert_eq!(e.core.state.destroyed_followers.len(), (!exile) as usize);
        }
    }
}

#[test]
fn lymaga_granted_damage_remains_on_each_target_across_a_seat_swap() {
    let mut spec = view(&position(&[]), 0, 1).unwrap();
    spec.opp.board = serde_json::from_value(json!([{"kind":"unit","card":10002120,"atk":10,"hp":10},
        {"kind":"unit","card":10002120,"atk":10,"hp":10}]))
    .unwrap();
    let mut e = build(&spec).unwrap();
    let id = unit(&mut e, 10214120);
    e.core.pm(0).super_evolution_points = 1;
    e.core.apply(&Command::SuperEvolve { player_index: 0, unit_id: id }).unwrap();
    for _ in 0..2 {
        if e.core.state.pending_choice().is_some() {
            e.step(swb_core::env::CHOICE_OFFSET).unwrap();
        }
    }
    let mut from_grant = reload(&e);
    for g in [&mut e, &mut from_grant] {
        end(g);
        assert_eq!(g.core.p(1).health, 18, "end of the granting player's turn");
        assert!(g.core.p(1).board.iter().all(|u| u.as_unit().unwrap().health == 8));
    }
    let copy = build(&view(&e, 1, 2).unwrap()).unwrap();
    for (mut g, pi) in [(e, 1), (copy, 0)] {
        end(&mut g);
        assert_eq!(g.core.p(pi).health, 16, "end of the affected player's turn");
        for u in &g.core.p(pi).board {
            assert_eq!(u.as_unit().unwrap().health, 6);
        }
    }
}

#[test]
fn three_puppets_keep_their_granted_last_words_through_the_opponents_turn() {
    let mut e = position(&[10173130]);
    play(&mut e);
    let id = e.core.p(0).board[0].entity_id();
    e.core.pm(0).evolution_points = 1;
    e.core.apply(&Command::Evolve { player_index: 0, unit_id: id }).unwrap();
    let copy = reload(&e);
    for mut g in [e, copy] {
        end(&mut g);
        end(&mut g);
        assert_eq!(g.core.p(0).board.len(), 1);
        assert_eq!(g.core.p(1).health, 14);
    }
}

#[test]
fn artifact_draw_granted_in_hand_survives_reloading_hand_or_board() {
    let mut original = position(&[10272310, 90071140]);
    original.step(swb_core::env::PLAY_OFFSET).unwrap();
    if original.core.state.pending_choice().is_some() {
        original.step(swb_core::env::CHOICE_OFFSET).unwrap();
    }
    assert_eq!(original.core.p(0).hand[0].granted_last_words.len(), 1);
    let hand = reload(&original);
    play(&mut original);
    let board = reload(&original);
    for mut e in [original, hand, board] {
        if e.core.p(0).board.is_empty() {
            play(&mut e);
        }
        let id = e.core.p(0).board[0].entity_id();
        e.core.attempt_effect_destroy_unit(id, 1, None, None).unwrap();
        e.core.stabilize().unwrap();
        assert_eq!(e.core.p(0).hand.len(), 1);
    }
}

#[test]
fn wheel_of_fortune_does_not_repeat_used_options_after_reload() {
    let mut spec = view(&position(&[10574110]), 0, 1).unwrap();
    spec.me.deck = vec![10001110; 10];
    spec.opp.emblems.push(LiveEmblem { id: "slaus_negative_wheel".into(), countdown: Some(3), ..Default::default() });
    let mut e = build(&spec).unwrap();
    play(&mut e);
    for n in 1..=3 {
        end(&mut e);
        end(&mut e);
        let copy = reload(&e);
        for g in [&e, &copy] {
            let p = g.core.p(0);
            let u = p.board[0].as_unit().unwrap();
            let other = g.core.p(1);
            if n == 3 {
                assert!(other.emblems.is_empty());
                assert_eq!(other.health, 17);
            } else {
                assert_eq!(other.emblems[0].random_choice_history[0].1.len(), n);
            }
            let h = &u.random_choice_history;
            assert_eq!(h.len(), 1);
            assert_eq!(h[0].1.len(), n);
            assert_eq!(h[0].1.iter().collect::<std::collections::HashSet<_>>().len(), n);
        }
        e = copy;
    }
}

fn faith_position(id: &str, hand: &[i64]) -> Env {
    let mut spec = view(&position(hand), 0, 1).unwrap();
    spec.me.faiths = serde_json::from_value(json!([{"id":id,"value":10}])).unwrap();
    let mut e = build(&spec).unwrap();
    play(&mut e);
    e
}

#[test]
fn a_faith_keeps_its_granted_evolution_damage() {
    let original = faith_position("ancient_heavenspear", &[10614120]);
    let copy = reload(&original);
    for mut e in [original, copy] {
        e.core.pm(0).evolution_points = 1;
        let id = e.core.p(0).board[0].entity_id();
        e.core.apply(&Command::Evolve { player_index: 0, unit_id: id }).unwrap();
        assert_eq!(e.core.p(1).health, 19);
    }
}

#[test]
fn a_faith_keeps_its_additional_mode_selection() {
    let original = faith_position("sham_nacha_entwining_faith", &[10354110, 10852310]);
    let copy = reload(&original);
    for mut e in [original, copy] {
        e.step(swb_core::env::PLAY_OFFSET).unwrap();
        for _ in 0..2 {
            e.step(swb_core::env::CHOICE_OFFSET).unwrap();
        }
        assert!(e.core.state.pending_choice().is_some());
        e.step(swb_core::env::CHOICE_OFFSET).unwrap();
        assert!(e.core.state.pending_choice().is_none());
    }
}

#[test]
fn unrelated_rule_operations_cannot_be_attached_as_grants() {
    let mut spec = view(&position(&[10002120]), 0, 1).unwrap();
    spec.me.hand_info[0].granted_last_words = serde_json::from_value(json!([
        {"card":10272310,"trigger":"play","index":0}
    ]))
    .unwrap();
    assert!(build(&spec).is_err());
    spec.me.hand_info[0].granted_last_words.clear();
    spec.me.faiths = serde_json::from_value(json!([{"id":"ancient_eldsword",
        "granted_abilities":["sasanid_evolve_leader_damage"]}]))
    .unwrap();
    assert!(build(&spec).is_err());
}

#[test]
fn destroying_a_summoned_copy_after_reload_keeps_its_public_derived_flag() {
    let mut original = position(&[10673110]);
    play(&mut original);
    assert_eq!(original.core.p(0).board.len(), 3);
    let copy = reload(&original);
    for mut e in [original, copy] {
        let ids = e.core.p(0).board.iter().map(|b| b.entity_id()).collect::<Vec<_>>();
        for eid in ids {
            e.core.attempt_effect_destroy_unit(eid, 1, None, None).unwrap();
            e.core.stabilize().unwrap();
        }
        assert_eq!(view(&e, 0, 0).unwrap().me.destroyed.iter().map(|r| r.derived).collect::<Vec<_>>(), [false, true, true]);
    }
}

#[test]
fn a_new_turn_resets_the_listener_limit_but_not_the_activation_history() {
    let mut e = position(&[10031310, 10031310]);
    e.core.pm(0).deck = vec![swb_core::state::DeckEntry::plain(bundle().card(10001110).unwrap()); 10].into();
    unit(&mut e, 11021120);
    play(&mut e);
    end(&mut e);
    end(&mut e);
    let mut copy = reload(&e);
    for g in [&mut e, &mut copy] {
        play(g);
        assert_eq!(g.core.p(1).health, 16);
    }
    assert_eq!(view(&e, 0, 2).unwrap().me.board, view(&copy, 0, 2).unwrap().me.board);
}

#[test]
fn snowman_does_not_permanently_disable_attack() {
    let mut env = target_enemy(10132320);
    end(&mut env);
    let mut flipped = build(&view(&env, 1, 3).unwrap()).unwrap();
    for (e, pi) in [(&mut env, 1), (&mut flipped, 0)] {
        assert!(!e.core.p(pi).board[0].as_unit().unwrap().can_attack_leader());
        end(e);
        end(e);
        let u = e.core.p(pi).board[0].as_unit().unwrap();
        assert!(u.can_attack_leader() && u.can_attack_units());
    }
}

#[test]
fn hand_discount_expires_even_when_the_card_spends_the_boundary_in_the_deck() {
    let mut spec = view(&position(&[90011110, 10711120, 10914120]), 0, 7).unwrap();
    spec.me.class_id = 1;
    spec.me.deck.clear();
    let mut e = build(&spec).unwrap();
    play(&mut e);
    assert_eq!(e.core.p(0).hand[1].current_cost(), 8);
    e.step(swb_core::env::PLAY_OFFSET).unwrap();
    if e.core.state.pending_choice().is_some() {
        e.step(swb_core::env::CHOICE_OFFSET).unwrap();
    }
    assert_eq!(e.core.p(0).deck[0].cost(), 8);
    let mut restored = reload(&e);
    for env in [&mut e, &mut restored] {
        assert_eq!(env.core.p(0).deck[0].cost(), 8);
        end(env);
        end(env);
        let drawn = env.core.p(0).hand.last().unwrap();
        assert_eq!(drawn.card_id(), 10914120);
        assert_eq!(drawn.current_cost(), 9);
    }
}

#[test]
fn deck_discount_applies_to_the_next_draw_after_reload() {
    let mut env = position(&[10334120]);
    play(&mut env);
    let mut restored = reload(&env);
    for e in [&mut env, &mut restored] {
        e.core.draw(0).unwrap();
        assert_eq!(e.core.p(0).hand[0].current_cost(), 0);
        assert!(view(e, 1, 5).unwrap().opp.deck.is_empty());
    }
}

#[test]
fn mjerrabaine_empty_draw_victory_is_preserved_for_both_seats() {
    let mut env = position(&[10304110]);
    env.core.pm(0).evolution_points = 1;
    play(&mut env);
    let unit_id = env.core.p(0).board[0].entity_id();
    env.core.apply(&Command::Evolve { player_index: 0, unit_id }).unwrap();
    assert_eq!(env.core.p(0).deck.len(), 76);
    env.core.pm(0).deck.clear();
    let mut copy = reload(&env);
    let mut other = build(&view(&env, 1, 10).unwrap()).unwrap();
    for (e, pi) in [(&mut env, 0), (&mut copy, 0), (&mut other, 1)] {
        e.core.draw(pi).unwrap();
        assert_eq!(e.core.state.winner(), Some(pi));
    }
}
