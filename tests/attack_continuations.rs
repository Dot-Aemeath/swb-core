#![cfg(feature = "search")]

//! An intervening choice cannot create an extra attack or redirect combat
//! onto a replacement object. Use a granted mode to force a suspension.
use serde_json::json;
use swb_core::bundle::{bundle, load_bundle};
use swb_core::env::{Env, ATTACK_OFFSET, CHOICE_OFFSET, PLAY_OFFSET, SUPER_EVOLVE_OFFSET, TARGETS_PER_ATTACKER};
use swb_core::search::live::build;
use swb_core::types::{EffectKind, EmblemDefinition, Op, OpRef, Ops, TargetKind, Trigger};

fn mode_on_attack() -> &'static EmblemDefinition {
    static DEF: std::sync::OnceLock<EmblemDefinition> = std::sync::OnceLock::new();
    DEF.get_or_init(|| {
        let mut d: EmblemDefinition = serde_json::from_value(json!({
            "emblem_id":"audit_attack_mode","source_card_id":10173120,
            "triggers":[{"trigger":"attack_declared","event_scope":"owner_event"}]
        }))
        .unwrap();
        d.triggers[0].operations = bundle().operations_for(10173120, Trigger::Fanfare).clone();
        d
    })
}

fn attack(attacker: i64, mode: bool) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "turn": 15, "first": 0,
        "me": {"class_id":5, "deck":[10001110, 10001110], "board":[
            {"kind":"unit", "card":attacker,"atk":5,"hp":5}
        ]},
        "opp": {"class_id":2,"hp":15,"deck_count":8,"board":[
            {"kind":"unit","card":10001110,"atk":2,"hp":1,"max_hp":2}
        ]}
    }))
    .unwrap();
    let mut e = build(&spec).unwrap();
    if mode {
        // Synthetic trigger using Sylvia's real choice operations.
        e.core.pm(0).health = 15;
        e.core.add_emblem_to_player(0, mode_on_attack(), bundle().card(10173120).unwrap()).unwrap();
    }
    e.step(ATTACK_OFFSET + 1).unwrap();
    if mode {
        assert_eq!(e.decision_player(), 0);
        assert_eq!(e.core.suspended_action(), Some("attack"));
        e.step(CHOICE_OFFSET + 1).unwrap();
        assert_eq!(e.core.p(0).health, 19);
    }
    assert!(e.core.p(1).board.is_empty());
    assert!(e.core.suspended_action().is_none());
    assert!(e.core.state.pending_choice().is_none());
    e
}

#[test]
fn sisters_grant_a_second_attack_when_rose_destroys_a_wounded_defender_on_declaration() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for hp in [1, 2] {
        let spec = serde_json::from_value(json!({
            "turn":17, "first":0,
            "me":{"class_id":6,"turns_started":9,"pp":5,"max_pp":9,"super_evo":1,"hand":[10802310],
                  "deck":[10001110,10001110],"emblems":[{"id":"verdilia_castelle_sisters"}]},
            "opp":{"class_id":2,"hp":15,"hand":[10223110],"deck_count":9,
                   "board":[{"kind":"unit","card":10001110,"atk":2,"hp":hp,"max_hp":2},
                            {"kind":"unit","card":10001110,"atk":2,"hp":2}]}
        }))
        .unwrap();
        let mut e = build(&spec).unwrap();
        e.step(PLAY_OFFSET).unwrap(); // Copy the sole card for 2 PP.
        assert_eq!(e.core.p(0).hand[0].card_id(), 10223110);
        e.step(PLAY_OFFSET).unwrap();
        e.step(SUPER_EVOLVE_OFFSET).unwrap();
        e.step(ATTACK_OFFSET + 1).unwrap();
        assert_eq!(e.core.p(1).board.len(), 1);
        let u = e.core.p(0).board[0].as_unit().unwrap();
        assert_eq!(u.attacks_remaining, 1, "defender started at {hp} HP");
        assert!(e.action_mask().unwrap()[ATTACK_OFFSET + 1]);
        assert!(!e.action_mask().unwrap()[ATTACK_OFFSET]);
        e.step(ATTACK_OFFSET + 1).unwrap();
        assert_eq!(e.core.p(0).board[0].as_unit().unwrap().attacks_remaining, 0);
    }
}

#[test]
fn lu_woh_only_reduces_storm_attack_when_medusa_really_attacks_a_leader() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "turn":19,"first":0,
        "me":{"class_id":5,"turns_started":10,"pp":10,"max_pp":10,"super_evo":1,"hand":[10154120,10253110],
              "deck":[10001110,10001110]},
        "opp":{"class_id":7,"hp":20,"deck_count":9,"emblems":[{"id":"lu_woh_light_personified","countdown":2}],
               "board":[{"kind":"unit","card":10001110,"atk":2,"hp":2}]}
    }))
    .unwrap();
    let mut e = build(&spec).unwrap();
    e.step(PLAY_OFFSET).unwrap();
    e.step(PLAY_OFFSET).unwrap();
    if e.core.state.pending_choice().is_some() {
        e.step(CHOICE_OFFSET).unwrap();
    }
    e.step(SUPER_EVOLVE_OFFSET + 1).unwrap(); // Laura grants Storm to Medusa.
    if e.core.state.pending_choice().is_some() {
        e.step(CHOICE_OFFSET).unwrap();
    }
    assert!(e.action_mask().unwrap()[ATTACK_OFFSET]);
    let attack = |e: &Env| e.core.p(0).board[0].as_unit().unwrap().attack;
    let before = attack(&e);
    e.step(ATTACK_OFFSET + 1).unwrap();
    assert!(e.core.p(1).board.is_empty());
    assert_eq!(attack(&e), before, "attacking a follower cannot trigger the leader-attack penalty");
    assert_eq!(e.core.p(1).health, 20);
    e.step(ATTACK_OFFSET).unwrap();
    let reduced = (before - 3).max(0);
    assert_eq!(attack(&e), reduced);
    assert_eq!(e.core.p(1).health, 20 - reduced);
}

#[test]
fn ambush_is_lost_even_when_medusa_destroys_the_target_before_combat() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "turn":17, "first":0,
        "me":{"class_id":7,"turns_started":9,"pp":9,"max_pp":9,"super_evo":1,"hand":[10802310],
              "deck":[10001110,10001110],"board":[{"kind":"unit","card":10871120,"atk":2,"hp":2}]},
        "opp":{"class_id":5,"hand":[10154120],"deck_count":9,
               "board":[{"kind":"unit","card":10001110,"atk":2,"hp":2}]}
    }))
    .unwrap();
    let mut e = build(&spec).unwrap();
    e.step(PLAY_OFFSET).unwrap(); // 救世的英姿 copies 7-cost Medusa for 6.
    assert_eq!(e.core.p(0).hand[0].card_id(), 10154120);
    e.step(PLAY_OFFSET).unwrap();
    e.step(SUPER_EVOLVE_OFFSET).unwrap(); // 莉欧娜 grants Ambush.
    if e.core.state.pending_choice().is_some() {
        e.step(CHOICE_OFFSET).unwrap();
    }
    assert!(e.core.p(0).board[1].as_unit().unwrap().ambush_active);
    e.step(ATTACK_OFFSET + TARGETS_PER_ATTACKER + 1).unwrap();
    assert!(e.core.p(1).board.is_empty());
    let u = e.core.p(0).board[1].as_unit().unwrap();
    assert_eq!(u.attacks_remaining, 2);
    assert!(!u.ambush_active, "the attack happened even without a combat damage step");
}

#[test]
fn two_combat_targets_cannot_share_a_cached_choice() {
    use swb_core::search::hash::{public_key, state_key};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "turn":15,"first":0,
        "me":{"class_id":7,"hp":15,"deck":[10001110,10001110],"board":[
            {"kind":"unit","card":10001110,"atk":2,"hp":3},
            {"kind":"unit","card":10001110,"atk":2,"hp":1}]},
        "opp":{"class_id":3,"deck_count":3,"board":[
            {"kind":"unit","card":10001110,"atk":1,"hp":1},
            {"kind":"unit","card":10001110,"atk":4,"hp":3}]}
    }))
    .unwrap();
    let mut root = build(&spec).unwrap();
    root.core.add_emblem_to_player(0, mode_on_attack(), bundle().card(10173120).unwrap()).unwrap();
    let branch = |at| {
        let mut e = root.clone();
        e.step(at).unwrap();
        assert_eq!(e.core.suspended_action(), Some("attack"));
        e
    };
    let mut first = branch(ATTACK_OFFSET + 1);
    let mut second = branch(ATTACK_OFFSET + 2);
    let mut other = branch(ATTACK_OFFSET + TARGETS_PER_ATTACKER + 1);
    let keys = |e: &Env| [state_key(e), public_key(e, 0), public_key(e, 1)];
    let base = keys(&first);
    let target = keys(&second);
    let attacker = keys(&other);
    assert_eq!(first.action_mask().unwrap(), second.action_mask().unwrap());
    assert_eq!(first.action_mask().unwrap(), other.action_mask().unwrap());
    for g in [&mut first, &mut second, &mut other] {
        g.step(CHOICE_OFFSET + 1).unwrap();
        assert!(g.core.suspended_action().is_none());
    }
    let boards = |g: &Env| [g.core.p(0).board.len(), g.core.p(1).board.len()];
    assert_eq!(boards(&first), [2, 1]);
    assert_eq!(boards(&second), [1, 2]);
    assert_eq!(boards(&other), [1, 1]);
    for i in 0..base.len() {
        assert_ne!(base[i], target[i], "defender for key {i}");
        assert_ne!(base[i], attacker[i], "attacker for key {i}");
    }
}

#[test]
fn suspended_combat_does_not_use_either_transformed_replacement() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    static DEFS: std::sync::OnceLock<[EmblemDefinition; 2]> = std::sync::OnceLock::new();
    let defs = DEFS.get_or_init(|| {
        [TargetKind::EventSource, TargetKind::AttackTarget].map(|target| {
            let mut d = mode_on_attack().clone();
            let mut op = Op::new(EffectKind::Transform, target);
            op.card_id = Some(90061130); // A fresh 4/4 Storm body with the same entity id.
            let mut ops = d.triggers[0].operations.to_vec();
            ops.push(OpRef::new(op));
            d.triggers[0].operations = Ops::from(ops);
            d
        })
    });
    for (replace_attacker, d) in [true, false].into_iter().zip(defs) {
        let spec = serde_json::from_value(json!({
            "turn":15,"me":{"class_id":3,"deck":[10001110,10001110],"board":[{"kind":"unit","card":10001110,"atk":2,"hp":3}]},
            "opp":{"class_id":3,"deck_count":3,"board":[{"kind":"unit","card":10001110,"atk":2,"hp":3}]}
        })).unwrap();
        let mut root = build(&spec).unwrap();
        root.core.add_emblem_to_player(0, d, bundle().card(10173120).unwrap()).unwrap();
        root.step(ATTACK_OFFSET + 1).unwrap();
        assert_eq!(root.core.suspended_action(), Some("attack"));
        root.step(CHOICE_OFFSET + 1).unwrap();
        let a = root.core.p(0).board[0].as_unit().unwrap();
        let b = root.core.p(1).board[0].as_unit().unwrap();
        assert_eq!((a.health, b.health), if replace_attacker { (4, 3) } else { (3, 4) });
        assert_eq!(a.attacks_remaining, i64::from(replace_attacker));
    }
}

#[test]
fn destroyed_target_with_a_choice_still_costs_one_attack() {
    for (cid, left) in [(10154120, 2), (10223110, 0), (10654110, 0)] {
        for mode in [false, true] {
            let mut e = attack(cid, mode);
            let u = e.core.p(0).board[0].as_unit().unwrap();
            assert_eq!(u.attacks_remaining, left, "card {cid} mode {mode}");
            assert_eq!(u.health, 5);
            assert_eq!(e.core.p(0).follower_attacks_this_turn, 1);
            assert_eq!(e.action_mask().unwrap()[ATTACK_OFFSET], left != 0);
        }
    }
}
