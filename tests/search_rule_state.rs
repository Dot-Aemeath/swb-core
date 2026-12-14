#![cfg(feature = "search")]

//! Search must keep choices with different legal continuations apart.
use std::collections::HashSet;
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, ATTACK_OFFSET, CHOICE_OFFSET, END_TURN, MAX_SPECIAL_MODES, MODE_PLAY_OFFSET, PLAY_OFFSET};
use swb_core::search::hash::{public_key, state_key};
use swb_core::search::live;
use swb_core::search::plan::{find_lethal, legal, Stats};
use swb_core::search::scenario;
use swb_core::state::AttackRestriction;
use swb_core::state::StatModifier;

fn position(me: serde_json::Value, opp: serde_json::Value) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(serde_json::json!({"turn": 15, "me": me, "opp": opp})).unwrap();
    scenario::build(&spec).unwrap()
}

fn double_ward() -> Env {
    position(
        serde_json::json!({"class_id": 5, "pp": 8, "hand": [10351120]}),
        serde_json::json!({"class_id": 2, "hp": 4, "board": [
            {"card": 10002120, "atk": 10, "hp": 10},
            {"card": 10001130, "atk": 4, "hp": 5},
            {"card": 10001130, "atk": 4, "hp": 5}
        ]}),
    )
}

#[test]
fn same_treasure_options_with_different_fusion_sources_are_distinct() {
    let mut a = treasure_fusion();
    let mut b = a.clone();
    a.step(MODE_PLAY_OFFSET).unwrap();
    b.step(MODE_PLAY_OFFSET + MAX_SPECIAL_MODES).unwrap();
    for _ in 0..2 {
        assert_eq!(legal(&mut a), legal(&mut b));
        assert_ne!(state_key(&a), state_key(&b));
        assert_ne!(public_key(&a, 0), public_key(&b, 0));
        assert_eq!(public_key(&a, 1), public_key(&b, 1));
        a.step(CHOICE_OFFSET).unwrap();
        b.step(CHOICE_OFFSET).unwrap();
    }
}

fn treasure_fusion() -> Env {
    position(
        serde_json::json!({"class_id": 2, "pp": 6, "evo": 0, "super_evo": 0, "hand": [10323310, 10324110, 90021320, 90021330]}),
        serde_json::json!({"class_id": 5, "hp": 2}),
    )
}

#[test]
fn lethal_needs_the_second_fusion_source_not_the_first() {
    let root = treasure_fusion();
    let mut manual = root.clone();
    for a in [MODE_PLAY_OFFSET + MAX_SPECIAL_MODES, CHOICE_OFFSET, CHOICE_OFFSET, CHOICE_OFFSET, PLAY_OFFSET + 1] {
        manual.step(a).unwrap();
    }
    assert_eq!(manual.core.state.winner(), Some(0));
    let line = find_lethal(&root, 0, 1000, None, &mut Stats::default()).expect("two treasure types deal the last damage");
    let mut replay = root;
    for a in line {
        replay.step(a as usize).unwrap();
    }
    assert_eq!(replay.core.state.winner(), Some(0));
}

#[test]
fn public_target_keys_ignore_allocation_order_without_losing_the_first_pick() {
    let mut left = double_ward();
    let mut right = double_ward();
    for b in &mut right.core.pm(1).board {
        if let swb_core::state::BoardCard::Unit(u) = b {
            u.entity_id += 100;
        }
    }
    right.core.state.next_entity_id += 100;
    for action in [PLAY_OFFSET, CHOICE_OFFSET + 1] {
        left.step(action).unwrap();
        right.step(action).unwrap();
        assert_eq!(legal(&mut left), legal(&mut right));
        assert_eq!(public_key(&left, 0), public_key(&right, 0));
    }
}

#[test]
fn first_of_two_targets_matters_even_with_equal_option_counts() {
    let mut base = double_ward();
    base.step(PLAY_OFFSET).unwrap();
    let mut a = base.clone();
    let mut b = base;
    a.step(CHOICE_OFFSET).unwrap();
    b.step(CHOICE_OFFSET + 1).unwrap();
    assert_eq!(legal(&mut a), legal(&mut b));
    assert_ne!(state_key(&a), state_key(&b));
    assert_ne!(public_key(&a, 0), public_key(&b, 0));
}

#[test]
fn lethal_search_can_skip_the_first_follower_to_destroy_both_wards() {
    let root = double_ward();
    let mut manual = root.clone();
    for a in [PLAY_OFFSET, CHOICE_OFFSET + 1, CHOICE_OFFSET + 1, ATTACK_OFFSET] {
        manual.step(a).unwrap();
    }
    assert_eq!(manual.core.state.winner(), Some(0));
    let line = find_lethal(&root, 0, 1000, None, &mut Stats::default()).expect("4 Storm damage after clearing both Wards");
    let mut replay = root;
    for a in line {
        replay.step(a as usize).unwrap();
    }
    assert_eq!(replay.core.state.winner(), Some(0));
}

#[test]
fn use_rush_against_ward_before_spending_potential_face_damage() {
    let env = position(
        serde_json::json!({"class_id":7,"board":[
            {"card":10001110,"atk":2,"hp":2},
            {"card":90071110,"atk":1,"hp":1,"can_attack":false}
        ]}),
        serde_json::json!({"class_id":2,"hp":2,"board":[{"card":10001130,"atk":1,"hp":1}]}),
    );
    let mut stats = Stats::default();
    let line = find_lethal(&env, 0, 2, None, &mut stats).unwrap();
    assert!(stats.lethal_nodes <= 2);
    let mut replay = env;
    for a in line {
        replay.step(a as usize).unwrap();
    }
    assert_eq!(replay.core.state.winner(), Some(0));
}

#[test]
fn two_wards_and_a_full_board_do_not_hide_storm_lethal_after_one_trade() {
    // Fixture 410212 decisions 100 and 101, keeping the relevant observable fields.
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(serde_json::json!({
        "first":0, "turn":19,
        "me":{"class_id":7,"hp":16,"pp":10,"max_pp":10,"turns_started":10,
              "hand":[90071160,10674110,10574120,10471130],"deck":[10304120,10471130,10573310],
              "board":[
                {"kind":"unit","card":10673110,"atk":6,"hp":5,"max_hp":7,"attacked":true,"super_evolved":true},
                {"kind":"unit","card":10674110,"atk":6,"hp":6},
                {"kind":"unit","card":10671110,"atk":3,"hp":2,"max_hp":5,"evolved":true},
                {"kind":"unit","card":10672110,"atk":4,"hp":3,"evolved":true},
                {"kind":"unit","card":90071110,"atk":1,"hp":1,"summoned_this_turn":true}
              ]},
        "opp":{"class_id":2,"hp":6,"deck_count":23,"board":[
                {"kind":"unit","card":10724120,"atk":5,"hp":7},
                {"kind":"unit","card":90021120,"atk":3,"hp":5,"kw":["守护"]},
                {"kind":"unit","card":10722110,"atk":2,"hp":1}
              ]}
    }))
    .unwrap();
    let root = live::build(&spec).unwrap();
    let mut traded = root.clone();
    traded.step(ATTACK_OFFSET + swb_core::env::TARGETS_PER_ATTACKER + 1).unwrap();
    for mut env in [root, traded] {
        let mut stats = Stats::default();
        let line = find_lethal(&env, 0, 1000, None, &mut stats).expect("Storm after clearing both Wards");
        assert!(stats.lethal_nodes <= 1000);
        for a in line {
            env.step(a as usize).unwrap();
        }
        assert_eq!(env.core.state.winner(), Some(0));
    }
}

#[test]
fn a_pending_private_hand_selection_is_hidden_from_the_other_player() {
    let mut env = position(
        serde_json::json!({"class_id": 1, "pp": 10, "hand": [10711310, 10001110, 10002120, 10001130]}),
        serde_json::json!({"class_id": 4}),
    );
    env.step(PLAY_OFFSET).unwrap();
    let mut alt = env.clone();
    env.step(CHOICE_OFFSET).unwrap();
    alt.step(CHOICE_OFFSET + 1).unwrap();
    assert_ne!(state_key(&env), state_key(&alt));
    assert_ne!(public_key(&env, 0), public_key(&alt, 0));
    assert_eq!(public_key(&env, 1), public_key(&alt, 1));
}

#[test]
fn repeated_permanent_attack_bans_and_a_single_ban_have_the_same_public_effect() {
    let mut env = double_ward();
    let ban = |e: &mut Env, duration, expires| {
        e.core.pm(1).board[0].as_unit_mut().unwrap().add_attack_restriction(
            AttackRestriction::CannotAttack,
            swb_core::state::ModifierLifetime::new(
                swb_core::types::ModifierDuration::from_str_opt(duration).unwrap(),
                expires,
            )
            .unwrap(),
        );
    };
    ban(&mut env, "permanent", None);
    let mut temporary = double_ward();
    ban(&mut temporary, "until_end_of_opponent_turn", Some(1));
    let mut twice = env.clone();
    ban(&mut twice, "permanent", None);
    let mut mixed = temporary.clone();
    ban(&mut mixed, "permanent", None);
    for seat in [0, 1] {
        let key = public_key(&env, seat);
        assert_eq!(key, public_key(&twice, seat));
        assert_eq!(key, public_key(&mixed, seat));
        assert_ne!(key, public_key(&temporary, seat));
    }
}

#[test]
fn a_leader_attack_restriction_changes_the_search_key() {
    let mut env =
        position(serde_json::json!({"class_id": 2, "board": [{"atk": 2,"hp": 2}]}), serde_json::json!({"class_id": 4}));
    let mut alt = env.clone();
    alt.core.pm(0).board[0]
        .as_unit_mut()
        .unwrap()
        .add_attack_restriction(AttackRestriction::CannotAttackLeader, swb_core::state::ModifierLifetime::PERMANENT);
    assert_ne!(legal(&mut env), legal(&mut alt));
    assert_ne!(state_key(&env), state_key(&alt));
}

#[test]
fn damage_scaling_spellboost_is_visible_only_in_the_owners_hand() {
    let env = position(serde_json::json!({"class_id": 3, "hand": [10131320]}), serde_json::json!({"class_id": 4}));
    let mut alt = env.clone();
    alt.core.pm(0).hand[0].apply_spellboost(4);
    assert_eq!(env.core.p(0).hand[0].cost(), alt.core.p(0).hand[0].cost());
    assert_ne!(state_key(&env), state_key(&alt));
    assert_ne!(public_key(&env, 0), public_key(&alt, 0));
    assert_eq!(public_key(&env, 1), public_key(&alt, 1));
}

fn check_pruning(env: &Env, burst: &[i64]) {
    let burst: HashSet<_> = burst.iter().copied().collect();
    let mut stats = Stats::default();
    let unpruned = find_lethal(env, 0, 1000, None, &mut stats).unwrap();
    let mut replay = env.clone();
    for &act in &unpruned {
        replay.step(act as usize).unwrap();
    }
    assert_eq!(replay.core.state.winner(), Some(0));
    assert_eq!(find_lethal(env, 0, 1000, Some(&burst), &mut stats), Some(unpruned));
}

#[test]
fn a_spell_in_the_middle_of_mode_selection_can_still_win() {
    let mut env = position(
        serde_json::json!({"class_id": 5, "pp": 3, "hand": [10852310]}),
        serde_json::json!({"class_id": 4, "hp": 1}),
    );
    env.step(PLAY_OFFSET).unwrap();
    assert!(env.core.p(0).hand.is_empty());
    check_pruning(&env, &[10852310]);
}

#[test]
fn storm_uses_hand_buffs_and_granted_keywords() {
    let mut env = position(
        serde_json::json!({"class_id": 2, "pp": 1, "hand": [10021110]}),
        serde_json::json!({"class_id": 7, "hp": 2}),
    );
    env.core.pm(0).hand[0].add_stat_modifier(StatModifier {
        modifier_id: 1,
        attack_delta: 1,
        health_delta: 0,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    check_pruning(&env, &[]);
    let mut granted = position(
        serde_json::json!({"class_id": 2, "pp": 2, "hand": [10001110]}),
        serde_json::json!({"class_id": 7, "hp": 2}),
    );
    granted.core.pm(0).hand[0].add_keyword(swb_core::kw::Rt::Storm, swb_core::state::ModifierLifetime::PERMANENT);
    check_pruning(&granted, &[]);
}

#[test]
fn evolution_damage_scales_with_remaining_face_attacks() {
    let mut env = position(
        serde_json::json!({"class_id": 2, "super_evo": 1, "board": [{"atk": 4, "hp": 5}]}),
        serde_json::json!({"class_id": 7, "hp": 14}),
    );
    env.core.pm(0).board[0].as_unit_mut().unwrap().grant_attacks_per_turn(2, swb_core::state::ModifierLifetime::PERMANENT);
    check_pruning(&env, &[]);
}

fn live_position(me: serde_json::Value, hp: i64, count: i64) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(serde_json::json!({
        "turn": 15, "first": 0, "me": me,
        "opp": {"class_id": 7, "hp":hp, "turns_started":7, "deck_count":count}
    }))
    .unwrap();
    live::build(&spec).unwrap()
}

#[test]
fn already_paid_extra_pp_still_raises_the_refill_cap_for_this_turn() {
    let mut a = live_position(
        serde_json::json!({
            "class_id": 3, "turns_started": 7, "extra_pp_uses": 1,
            "max_pp": 7, "pp": 0, "extra_pp_available": false
        }),
        20,
        8,
    );
    a.core.state.set_scenario_order(1, a.core.state.active_player(), a.core.state.turn()).unwrap();
    let mut b = a.clone();
    b.core.pm(0).extra_pp_active_turn = Some(b.core.turn());
    assert_eq!(a.core.effective_mana_cap(0), 7);
    assert_eq!(b.core.effective_mana_cap(0), 8);
    assert_ne!(state_key(&a), state_key(&b));
    assert_ne!(public_key(&a, 1), public_key(&b, 1));
}

#[test]
fn public_board_trigger_progress_changes_the_next_damage() {
    let mut a = live_position(
        serde_json::json!({
            "class_id": 2, "pp": 4, "max_pp":4, "hand":[10031310], "deck":[10001110],
            "board": [{"kind":"unit","card":11021120,"atk":2,"hp":2}]
        }),
        20,
        8,
    );
    let mut b = a.clone();
    let key = (b.core.p(0).board[0].entity_id(), 11021120, 0);
    swb_core::state::hist_mut(&mut b.core.state.listener_once_per_turn_used).push(key);
    swb_core::state::hist_mut(&mut b.core.state.listener_activation_counts).push((key, 1));
    let before = (public_key(&a, 0), public_key(&b, 0), public_key(&a, 1), public_key(&b, 1));
    for e in [&mut a, &mut b] {
        e.step(PLAY_OFFSET).unwrap();
    }
    assert_eq!((a.core.p(1).health, b.core.p(1).health), (18, 20));
    assert_ne!(before.0, before.1);
    assert_ne!(before.2, before.3);
}

#[test]
fn public_key_tracks_which_hand_slot_is_known_but_not_the_other_identity() {
    let mut a = live_position(serde_json::json!({"class_id": 2, "hand":[10001110,10001110]}), 20, 8);
    a.core.pm(0).hand[0].public_known = true;
    let mut b = a.clone();
    b.core.pm(0).hand[0].public_known = false;
    b.core.pm(0).hand[1].public_known = true;
    let mut c = b.clone();
    c.core.pm(0).hand[0].definition = swb_core::bundle::bundle().card(10002120).unwrap();
    assert_ne!(live::view(&a, 1, 0).unwrap().opp.known_hand, live::view(&b, 1, 0).unwrap().opp.known_hand);
    assert_eq!(public_key(&b, 1), public_key(&c, 1));
    assert_ne!(public_key(&a, 1), public_key(&b, 1));
}

#[test]
fn turn_end_effects_and_an_empty_enemy_draw_can_be_the_winning_move() {
    for (me, hp, count, burst) in [
        (
            serde_json::json!({"class_id":6,"board":[{"kind":"amulet","card":90064210},
            {"kind":"amulet","card":10062210},{"kind":"amulet","card":10062210}]}),
            3,
            10,
            vec![90064210],
        ),
        (serde_json::json!({"class_id":5,"emblems":[{"id":"underground_bounty_hunter_balt"}]}), 1, 10, vec![10153140]),
        (serde_json::json!({"class_id":6}), 20, 0, vec![]),
    ] {
        let env = live_position(me, hp, count);
        let mut direct = env.clone();
        direct.step(END_TURN).unwrap();
        assert_eq!(direct.core.state.winner(), Some(0));
        check_pruning(&env, &burst);
    }
}

#[test]
fn an_emblem_can_give_a_vanilla_fairy_lethal_damage() {
    for (emblem, id) in [("gildaria_anathema_attunement", 10724110), ("aria_lady_of_the_woods", 10114110)] {
        let env = live_position(
            serde_json::json!({
                "class_id":1, "pp":1, "hand":[90011110], "emblems":[{"id":emblem}]
            }),
            1,
            10,
        );
        check_pruning(&env, &[id]);
    }
}

#[test]
fn sigil_damage_is_not_capped_by_a_flat_allowance() {
    let env = live_position(
        serde_json::json!({
            "class_id":3, "pp":8,"hand":[11034120],"board":[{"kind":"amulet","card":90031210,"stack":18}]
        }),
        18,
        10,
    );
    check_pruning(&env, &[11034120]);
}

#[test]
fn empty_draw_victory_is_lethal_but_the_opponents_turn_is_not_searchable() {
    let mut env = live_position(
        serde_json::json!({
            "class_id":2,"pp":1,"hand":[10031310],"empty_deck_outcome":"victory"
        }),
        20,
        10,
    );
    check_pruning(&env, &[10031310]);
    let before = state_key(&env);
    env.core.pm(0).empty_deck_outcome = swb_core::types::EmptyDeckOutcome::Defeat;
    assert_ne!(state_key(&env), before);
    assert!(find_lethal(&env, 0, 1000, None, &mut Stats::default()).is_none());
}

#[test]
fn enemy_countdown_draw_can_exhaust_their_deck_before_the_next_decision() {
    let mut env = live_position(serde_json::json!({"class_id": 1}), 20, 2);
    let mut spec = live::view(&env, 0, 1).unwrap();
    spec.opp
        .board
        .push(serde_json::from_value(serde_json::json!({"kind":"amulet","card":10503210,"countdown":1})).unwrap());
    env = live::build(&spec).unwrap();
    check_pruning(&env, &[]);
    spec.opp.deck_count = 3;
    assert!(find_lethal(&live::build(&spec).unwrap(), 0, 1000, None, &mut Stats::default()).is_none());
}

#[test]
fn cheap_direct_end_wins_are_checked_before_lengthy_play_sequences() {
    let env = live_position(
        serde_json::json!({
            "class_id": 1, "pp": 9, "hand": [10001110,10001110,10001110,10001110]
        }),
        20,
        0,
    );
    let mut stats = Stats::default();
    assert_eq!(find_lethal(&env, 0, 2, None, &mut stats), Some(vec![END_TURN as u16]));
    assert!(stats.lethal_nodes <= 2);
}

#[test]
fn an_indirect_turn_end_last_words_win_is_still_searchable() {
    // Liam grants a puppet a 2-damage Last Words. The puppet already
    // carries an effect destroying it at the end of its owner's turn.
    let env = live_position(
        serde_json::json!({
            "class_id":7, "turns_started":8, "evo":1, "board":[
                {"kind":"unit","card":10173130,"atk":5,"hp":5,"summoned_this_turn":true},
                {"kind":"unit","card":90071110,"atk":1,"hp":1,"summoned_this_turn":true,"turn_end_destroy":["owner_turn"]}
            ]
        }),
        2,
        10,
    );
    let mut stats = Stats::default();
    let line = find_lethal(&env, 0, 50, None, &mut stats).unwrap();
    assert_eq!(line.last(), Some(&(END_TURN as u16)));
    assert!(stats.lethal_nodes <= 50);
    let mut replay = env;
    for a in line {
        replay.step(a as usize).unwrap();
    }
    assert_eq!(replay.core.state.winner(), Some(0));
}

#[test]
fn observed_search_failure_and_empty_damage_do_not_share_an_exact_key() {
    let mut spell = live_position(
        serde_json::json!({"class_id":5,"pp":8,"max_pp":8,
        "turns_started":8,"hand":[10353310],"deck":[10001110,10002110]}),
        20,
        10,
    );
    spell.step(PLAY_OFFSET).unwrap();
    spell.step(CHOICE_OFFSET).unwrap(); // Restore PP in both branches.
    let mut miss = spell.clone();
    spell.step(CHOICE_OFFSET + 1).unwrap(); // No three-cost spell left.
    miss.step(CHOICE_OFFSET + 2).unwrap(); // No target.
    assert!(spell.core.state.pending_choice().is_none());
    assert_eq!(legal(&mut spell), legal(&mut miss));
    assert!(matches!(spell.core.p(0).deck_changes.last(), Some(swb_core::state::DeckChange::Exhausted { .. })));
    assert!(miss.core.p(0).deck_changes.is_empty());
    for pi in [0, 1] {
        assert_ne!(public_key(&spell, pi), public_key(&miss, pi));
    }
    assert_ne!(state_key(&spell), state_key(&miss));
}

#[test]
fn only_the_holder_can_distinguish_a_private_spell_from_its_drawn_twin() {
    let mut a = live_position(
        serde_json::json!({"class_id":1,"pp":8,"max_pp":8,"turns_started":8,
        "hand":[10712310,10712310],"hand_info":[{},{"origin":"private_grant"}]}),
        20,
        10,
    );
    let mut b = a.clone();
    a.step(PLAY_OFFSET).unwrap();
    b.step(PLAY_OFFSET + 1).unwrap();
    assert_eq!(legal(&mut a), legal(&mut b));
    let bytes = |e: &Env, who| {
        let mut obs = [0; swb_core::obs::OBS_V3_SIZE];
        swb_core::obs::encode_v3(&e.core, who, &mut obs).unwrap();
        obs
    };
    assert_ne!(bytes(&a, 0)[306], bytes(&b, 0)[306]);
    assert_eq!(bytes(&a, 1), bytes(&b, 1));
    assert_eq!(live::view(&a, 1, 0).unwrap(), live::view(&b, 1, 0).unwrap());
    assert_eq!(public_key(&a, 1), public_key(&b, 1));
    assert_ne!(public_key(&a, 0), public_key(&b, 0));
    assert_ne!(state_key(&a), state_key(&b));
}

#[test]
fn a_token_parent_is_visible_before_the_transformed_spell_finishes() {
    let a = live_position(
        serde_json::json!({"class_id":2,"hand":[10121310],
        "hand_info":[{"origin":"transformed","from_token":true}]}),
        20,
        10,
    );
    let mut spec = live::view(&a, 0, 1).unwrap();
    spec.me.hand_info[0].from_token = false;
    let b = live::build(&spec).unwrap();
    assert_ne!(live::view(&a, 0, 0).unwrap(), live::view(&b, 0, 0).unwrap());
    assert_eq!(public_key(&a, 1), public_key(&b, 1));
    assert_ne!(public_key(&a, 0), public_key(&b, 0));
}

#[test]
fn losing_a_public_or_a_private_copy_changes_what_the_other_seat_will_see() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(serde_json::json!({
        "turn":15, "first":0,
        "me":{"class_id":4,"turns_started":8,"deck_count":10,"board":[
            {"kind":"unit","card":10741110,"atk":2,"hp":1,"origin":"generated"},
            {"kind":"unit","card":10741110,"atk":2,"hp":1,"origin":"generated","private_copy":true}]},
        "opp":{"class_id":1,"turns_started":7,"deck_count":10,"board":[
            {"kind":"unit","card":90011110,"atk":1,"hp":1}]}
    }))
    .unwrap();
    let mut a = live::build(&spec).unwrap();
    let mut b = a.clone();
    a.step(ATTACK_OFFSET + 1).unwrap();
    b.step(ATTACK_OFFSET + 7).unwrap();
    assert_eq!(legal(&mut a), legal(&mut b));
    let keys = |e: &Env| [public_key(e, 0), public_key(e, 1), state_key(e)];
    let (x, y) = (keys(&a), keys(&b));
    for e in [&mut a, &mut b] {
        e.step(END_TURN).unwrap();
    }
    let flags = |e: &Env| {
        let mut v3 = [0; swb_core::obs::OBS_V3_SIZE];
        swb_core::obs::encode_v3(&e.core, 1, &mut v3).unwrap();
        v3[402]
    };
    assert_ne!(flags(&a), flags(&b));
    for (i, (lhs, rhs)) in x.into_iter().zip(y).enumerate() {
        assert_ne!(lhs, rhs, "key {i}");
    }
}

#[test]
fn bouncing_one_of_two_super_evolved_fairies_keeps_the_public_turn_flag() {
    let mut a = live_position(
        serde_json::json!({"class_id":1,"hp":20,"pp":8,"max_pp":8,
        "turns_started":8,"hand":[10112130],"deck":[10001110,10002110],"board":[
            {"kind":"unit","card":90011110,"origin":"token","atk":4,"hp":4,"evolved":true,"super_evolved":true},
            {"kind":"unit","card":90011110,"origin":"token","atk":4,"hp":4,"evolved":true,"super_evolved":true,
             "super_evolved_this_turn":true}]}),
        20,
        10,
    );
    a.step(PLAY_OFFSET).unwrap();
    let mut b = a.clone();
    a.step(CHOICE_OFFSET).unwrap();
    b.step(CHOICE_OFFSET + 1).unwrap();
    assert_eq!(legal(&mut a), legal(&mut b));
    let flag = |e: &Env, viewer: i64| {
        let mut data = [0; swb_core::obs::OBS_V3_SIZE];
        swb_core::obs::encode_v3(&e.core, viewer, &mut data).unwrap();
        data[swb_core::obs::V3_BOARD_EXT_OFF + 5 * viewer as usize] & 32
    };
    for side in 0..2 {
        assert_eq!((flag(&a, side), flag(&b, side)), (32, 0));
        assert_ne!(public_key(&a, side), public_key(&b, side));
    }
    assert_ne!(state_key(&a), state_key(&b));
    // Both were already super-evolved. After handoff neither was
    // super-evolved on the current turn, so do not key the old turn ID.
    for e in [&mut a, &mut b] {
        e.step(END_TURN).unwrap();
    }
    assert_eq!(state_key(&a), state_key(&b));
    for side in 0..2 {
        assert_eq!(public_key(&a, side), public_key(&b, side));
    }
}

#[test]
fn ghost_banish_retains_whether_clash_destroyed_or_damaged_it() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(serde_json::json!({
        "turn":15, "first":0,
        "me":{"class_id":5,"turns_started":8,"deck_count":10,"board":[
            {"kind":"unit","card":90051130,"atk":1,"hp":1}]},
        "opp":{"class_id":5,"turns_started":7,"deck_count":10,"board":[
            {"kind":"unit","card":10654110,"atk":12,"hp":10},
            {"kind":"unit","card":10854120,"atk":1,"hp":4}]}
    }))
    .unwrap();
    let mut destroy = live::build(&spec).unwrap();
    let mut damage = destroy.clone();
    destroy.step(ATTACK_OFFSET + 1).unwrap();
    damage.step(ATTACK_OFFSET + 2).unwrap();
    assert_eq!(legal(&mut destroy), legal(&mut damage));
    assert_eq!(destroy.core.public_banished[0].cause, 5);
    assert_eq!(damage.core.public_banished[0].cause, 7);
    for seat in [0, 1] {
        assert_ne!(live::view(&destroy, seat, 17).unwrap(), live::view(&damage, seat, 17).unwrap());
        assert_ne!(public_key(&destroy, seat), public_key(&damage, seat));
    }
    assert_ne!(state_key(&destroy), state_key(&damage));
}

#[test]
fn the_visible_graveyard_cause_alone_must_distinguish_replays() {
    let a = live_position(
        serde_json::json!({"class_id":1,"graveyard":[10001110],
        "graveyard_info":[{"slot":0,"cause":"combat"}]}),
        20,
        10,
    );
    let mut spec = live::view(&a, 0, 1).unwrap();
    spec.me.graveyard_info[0].cause = live::LiveGraveCause::Discard;
    let b = live::build(&spec).unwrap();
    for pi in [0, 1] {
        assert_ne!(public_key(&a, pi), public_key(&b, pi));
    }
    assert_ne!(state_key(&a), state_key(&b));
}

#[test]
fn a_world_keys_the_next_draw_and_rng_while_public_keys_ignore_private_order() {
    let env = live_position(serde_json::json!({"class_id":3, "deck":[10001110,10002120]}), 20, 10);
    let mut alt = env.clone();
    alt.core.pm(0).deck.reverse();
    for pi in [0, 1] {
        assert_eq!(public_key(&env, pi), public_key(&alt, pi));
    }
    assert_ne!(state_key(&env), state_key(&alt));
    let mut rng = env.clone();
    rng.core.rng.genrand_uint32();
    assert_eq!(public_key(&env, 0), public_key(&rng, 0));
    assert_ne!(state_key(&env), state_key(&rng));
    let mut discounted = env.clone();
    discounted.core.pm(0).deck[0].mods.get_or_insert_with(Default::default).spellboost_count = 3;
    assert_ne!(state_key(&env), state_key(&discounted));
    assert_ne!(public_key(&env, 0), public_key(&discounted, 0));
    assert_eq!(public_key(&env, 1), public_key(&discounted, 1));
}

#[test]
fn otherwise_identical_positions_keep_different_turn_end_damage_and_wheel_history() {
    let env =
        live_position(serde_json::json!({"class_id":7,"board":[{"kind":"unit","card":10574110,"atk":2,"hp":2}]}), 20, 10);
    let mut charged = env.clone();
    let effect = &swb_core::bundle::bundle().operations_for(10214120, swb_core::types::Trigger::SuperEvolve)[1];
    charged.core.pm(0).board[0].as_unit_mut().unwrap().granted_turn_end_abilities.push(
        swb_core::state::GrantedTurnEndAbility {
            timing: effect.turn_end_ability_timing.unwrap(),
            operations: effect.granted_operations.clone(),
        },
    );
    let mut wheel = env.clone();
    wheel.core.pm(0).board[0].as_unit_mut().unwrap().random_choice_history.push(("slaus_positive_wheel".into(), vec![0]));
    for other in [charged, wheel] {
        assert_ne!(state_key(&env), state_key(&other));
        assert_ne!(public_key(&env, 1), public_key(&other, 1));
    }
}

#[test]
fn the_twentieth_use_of_a_name_changes_the_mask_and_key() {
    let mut env = live_position(serde_json::json!({"class_id":3,"hand":[10001110],"pp":2}), 20, 10);
    let mut alt = env.clone();
    alt.core.pm(0).cards_used_this_turn = vec![env.core.p(0).hand[0].definition; 20];
    assert_ne!(legal(&mut env), legal(&mut alt));
    assert_ne!(state_key(&env), state_key(&alt));
    assert_ne!(public_key(&env, 1), public_key(&alt, 1));
}

#[test]
fn a_short_lethal_evolves_before_spending_the_only_face_attack() {
    let env = live_position(
        serde_json::json!({
            "class_id": 2, "turns_started": 8, "pp": 1, "evo": 1, "super_evo":1,
            "hand":[10021110], "board":[{"kind":"unit","card":10002120,"atk":2,"hp":4,"can_attack":true}]
        }),
        5,
        10,
    );
    let mut stats = Stats::default();
    let line = find_lethal(&env, 0, 2, None, &mut stats);
    assert_eq!(line, Some(vec![swb_core::env::SUPER_EVOLVE_OFFSET as u16, ATTACK_OFFSET as u16]));
    assert_eq!(stats.lethal_nodes, 2);
}

#[test]
fn equal_zero_attack_does_not_imply_equal_damage_after_evolution() {
    let make = |base| {
        let mut env = live_position(
            serde_json::json!({"class_id": 6, "turns_started": 8, "pp": 0, "evo": 1, "super_evo": 0,
                "board": [{"kind":"unit","card":11062110,"atk":base,"hp":3,"can_attack":true}]}),
            2,
            10,
        );
        let u = env.core.pm(0).board[0].as_unit_mut().unwrap();
        for modifier_id in 1..=2 {
            u.add_stat_modifier(StatModifier {
                modifier_id,
                attack_delta: -2,
                health_delta: 0,
                lifetime: swb_core::state::ModifierLifetime::PERMANENT,
            });
        }
        assert_eq!(u.attack, 0);
        env
    };
    let (a, b) = (make(3), make(4));
    let keys = |e: &Env| [state_key(e), public_key(e, 0), public_key(e, 1)];
    let outcome = |mut e: Env| {
        e.step(swb_core::env::EVOLVE_OFFSET).unwrap();
        e.step(ATTACK_OFFSET).unwrap();
        (e.core.p(1).health, e.core.state.winner())
    };
    assert_eq!(outcome(a.clone()), (1, None));
    assert_eq!(outcome(b.clone()), (0, Some(0)));
    for (x, y) in keys(&a).into_iter().zip(keys(&b)) {
        assert_ne!(x, y);
    }
}
