#![cfg(feature = "environment")]

//! Combat removes the casualties, awards the super-evolution blow, and
//! then resolves Drain before Last Words. Listeners use the surviving board.
use swb_core::bundle::{bundle, load_bundle};
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{BoardCard, CardOrigin, Command, Unit};

const GILNELISE: i64 = 10304120;
const OFFICER: i64 = 10963110;
const MAJESTY: i64 = 10563110;
const FOX: i64 = 10061120;
const FILLER: i64 = 10001110;

#[test]
fn two_bellringers_leave_and_draw_from_legal_haven_openings() {
    use swb_core::env::{
        validate_constructed_deck, Env, ATTACK_OFFSET, CHOICE_OFFSET, END_TURN, EVOLVE_OFFSET, MAX_SPECIAL_MODES,
        MODE_PLAY_OFFSET, PLAY_OFFSET,
    };
    fn play(e: &mut Env, id: i64) {
        let seat = e.decision_player();
        let index = e.core.p(seat).hand.iter().position(|h| h.card_id() == id).unwrap();
        let action = if id == FILLER { MODE_PLAY_OFFSET + index * MAX_SPECIAL_MODES } else { PLAY_OFFSET + index };
        e.step(action).unwrap();
    }
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for (hit, seeds) in [
        (false, [(20, 6, 1), (23, 6, 0), (25, 5, 1), (274, 5, 0)]),
        (true, [(61, 6, 0), (376, 5, 1), (417, 5, 0), (889, 6, 1)]),
    ] {
        let mut ids = vec![];
        for cid in [
            GILNELISE,
            OFFICER,
            10001120,
            if hit { FILLER } else { 10502110 },
            10503310,
            10504110,
            10562110,
            10562120,
            10563110,
            10564120,
            10601120,
            10603110,
            10604110,
        ] {
            ids.extend([cid; 3]);
        }
        ids.push(10663110);
        let deck = validate_constructed_deck(&ids, 6).unwrap();
        for (seed, turn, pi) in seeds {
            let mut e = Env::new(deck.clone(), 6, deck.clone(), 6, seed);
            e.reset(seed).unwrap();
            e.step(CHOICE_OFFSET).unwrap();
            e.step(CHOICE_OFFSET).unwrap();
            while e.core.turn() < turn {
                e.step(END_TURN).unwrap();
            }
            assert_eq!(e.decision_player(), pi);
            play(&mut e, GILNELISE);
            for _ in 0..4 {
                e.step(END_TURN).unwrap();
            }
            e.step(EVOLVE_OFFSET).unwrap();
            e.step(CHOICE_OFFSET).unwrap();
            e.step(END_TURN).unwrap();
            if hit {
                play(&mut e, FILLER);
            }
            e.step(END_TURN).unwrap();
            e.step(END_TURN).unwrap();
            if hit {
                e.step(ATTACK_OFFSET).unwrap();
            }
            e.step(END_TURN).unwrap();
            play(&mut e, OFFICER);
            e.step(END_TURN).unwrap();
            assert!(e.core.p(1 - pi).board.is_empty());
            play(&mut e, 10001120);
            play(&mut e, 10001120);
            e.step(END_TURN).unwrap();
            assert_eq!(e.core.p(pi).health, if hit { 17 } else { 20 });
            assert_eq!(e.core.p(1 - pi).board.len(), 2);
            let before = e.core.p(1 - pi).deck.len();
            e.step(ATTACK_OFFSET + 1).unwrap();
            assert_eq!(e.core.p(pi).health, 20);
            assert!(e.core.p(1 - pi).board.is_empty(), "seed {seed}");
            assert_eq!(e.core.p(1 - pi).deck.len(), before - 2);
        }
    }
}

#[test]
fn victorias_attack_is_spent_and_super_blow_paid_even_if_combat_is_cancelled() {
    // 210500 steps 44 and 54. The damage ability removes the target
    // before combat. The super-evolution bonus is still a single point.
    for pi in [0, 1] {
        for promoted in [false, true] {
            let mut e = game(pi, 44);
            let id = e
                .summon_follower_to_board(pi, bundle().card(90074130).unwrap(), "effect_summon", CardOrigin::Token)
                .unwrap();
            let target = put(&mut e, 1 - pi, if promoted { 10874110 } else { 10973110 });
            if promoted {
                let u = e.find_unit_mut(id).unwrap();
                u.evolved = true;
                u.super_evolved = true;
                u.attack = 9;
                u.health = 4;
                u.max_health = 4;
            }
            let t = e.find_unit_mut(target).unwrap();
            t.evolved = true;
            t.super_evolved = !promoted;
            t.health = if promoted { 7 } else { 6 };
            t.max_health = t.health;
            let life = e.find_unit(id).unwrap().health;
            let hp = e.p(1 - pi).health;
            attack(&mut e, pi, id, target);
            assert!(e.p(1 - pi).board.is_empty());
            assert_eq!(e.p(1 - pi).health, hp - i64::from(promoted));
            assert_eq!(e.p(1 - pi).shadows, 1);
            assert_eq!(e.find_unit(id).unwrap().health, life);
            assert_eq!(e.find_unit(id).unwrap().attacks_remaining, 0);
            assert_eq!(e.p(pi).follower_attacks_this_turn, 1);
            assert_eq!(e.p(pi).follower_leader_attacks_this_turn, 0);
            assert_eq!(e.p(pi).attackers_this_turn[0].card_id, 90074130);
            assert!(!e
                .legal_commands()
                .unwrap()
                .iter()
                .any(|c| matches!(c,Command::Attack{attacker_id,..} if *attacker_id==id)));
        }
    }
}

fn game(pi: i64, seed: u64) -> Engine {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let deck = vec![bundle().card(FILLER).unwrap(); 40];
    let cfg = GameConfig { starting_player: Some(pi), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(deck.clone(), deck, if pi == 0 { 6 } else { 2 }, if pi == 1 { 6 } else { 2 }, seed, cfg);
    e.reset(Some(seed)).unwrap();
    e.pm(pi).health = 10;
    e.record_events = true;
    e
}

fn put(e: &mut Engine, pi: i64, id: i64) -> i64 {
    let eid = e.state.allocate_entity_id();
    let mut u = Unit::summon(bundle().card(id).unwrap(), eid, CardOrigin::Deck, None).with_oid(e.new_oid());
    u.can_attack = true;
    u.rush_only = false;
    u.summoned_this_turn = false;
    u.attacks_remaining = 1;
    e.pm(pi).board.push(BoardCard::Unit(u));
    eid
}

fn attacker(e: &mut Engine, pi: i64, super_: bool) -> i64 {
    let eid = put(e, pi, GILNELISE);
    let u = e.find_unit_mut(eid).unwrap();
    let delta = 2 + i64::from(super_);
    u.attack += delta;
    u.health += delta;
    u.max_health += delta;
    u.evolved = true;
    u.super_evolved = super_;
    eid
}

fn attack(e: &mut Engine, pi: i64, a: i64, b: i64) {
    let cmd = Command::Attack { player_index: pi, attacker_id: a, target_id: Some(b) };
    assert!(e.legal_commands().unwrap().contains(&cmd));
    e.apply(&cmd).unwrap();
    assert!(e.state.pending_choice().is_none() && e.suspended_action().is_none());
    assert!(e.state.effect_stack().is_empty() && e.state.event_queue().is_empty());
    assert!(e.resolution().suspended_batch.is_none() && e.resolution().deferred_death_batches.is_empty());
}

#[test]
fn the_officer_cannot_waste_its_random_destroy_on_the_combat_casualty() {
    for pi in [0, 1] {
        for sup in [false, true] {
            for seed in 0..50 {
                let mut e = game(pi, seed);
                let a = attacker(&mut e, pi, sup);
                put(&mut e, pi, OFFICER);
                let b = put(&mut e, 1 - pi, FILLER);
                put(&mut e, 1 - pi, FILLER);
                attack(&mut e, pi, a, b);
                assert!(e.p(1 - pi).board.is_empty(), "seat {pi}, super {sup}, seed {seed}");
                assert_eq!(e.p(1 - pi).followers_destroyed_this_turn, 2);
                assert_eq!(e.p(pi).health, 12 + i64::from(sup));
                assert_eq!(e.p(1 - pi).health, 20 - i64::from(sup));
            }
        }
    }
}

#[test]
fn a_fallen_attacker_still_drains_and_frees_a_slot_for_the_fox() {
    for pi in [0, 1] {
        for sup in [false, true] {
            let mut e = game(pi, 7);
            let a = attacker(&mut e, pi, sup);
            put(&mut e, pi, MAJESTY);
            for _ in 0..3 {
                put(&mut e, pi, FILLER);
            }
            let b = put(&mut e, 1 - pi, 10422120); // 5/4
            attack(&mut e, pi, a, b);
            assert_eq!(e.p(pi).health, 12 + i64::from(sup));
            assert_eq!(e.p(pi).board.len(), 5);
            assert_eq!(e.p(pi).board.iter().any(|u| u.definition().card_id == FOX), !sup);
            assert_eq!(e.p(pi).board.iter().any(|u| u.entity_id() == a), sup);
        }
    }
}

#[test]
fn prevented_leader_damage_cannot_report_a_drain() {
    for pi in [0, 1] {
        for full in [false, true] {
            for protection in ["barrier", "set_zero_if_positive", "additive", "none"] {
                let mut e = game(pi, 173);
                let id = attacker(&mut e, pi, false);
                if full {
                    e.pm(pi).health = 20;
                }
                let before = e.p(pi).health;
                put(&mut e, pi, OFFICER);
                put(&mut e, 1 - pi, FILLER);
                if protection == "barrier" {
                    e.pm(1 - pi).leader_barrier_charges = 1;
                } else if protection != "none" {
                    e.pm(1 - pi).leader_damage_modifiers.push(swb_core::state::LeaderDamageModifier {
                        modifier_id: 1,
                        amount: if protection == "additive" { -1 } else { 0 },
                        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
                        source_controller: Some(1 - pi),
                        source_entity_id: None,
                        source_card_id: None,
                        mode: swb_core::types::LeaderDamageMode::from_str_opt(protection).unwrap(),
                    });
                }
                let cmd = Command::Attack { player_index: pi, attacker_id: id, target_id: None };
                assert!(e.legal_commands().unwrap().contains(&cmd));
                e.apply(&cmd).unwrap();
                let damage = match protection {
                    "none" => 2,
                    "additive" => 1,
                    _ => 0,
                };
                assert_eq!(e.p(1 - pi).health, 20 - damage);
                assert_eq!(e.p(pi).health, (before + damage).min(20));
                assert_eq!(e.p(1 - pi).board.len(), usize::from(damage == 0));
                for kind in ["drain_healed", "leader_healed"] {
                    let heals = e.recorded_events.iter().filter(|x| x.kind == kind).collect::<Vec<_>>();
                    assert_eq!(heals.len(), usize::from(damage > 0), "{protection}, {kind}, full={full}");
                    if damage > 0 {
                        assert_eq!(heals[0].requested_amount, Some(damage));
                        assert_eq!(heals[0].amount, Some((20 - before).min(damage)));
                    }
                }
            }
        }
    }
}

#[test]
fn super_blow_follows_the_removal_and_precedes_drain() {
    // fe846d1 step 49 and 5b7d6ce step 65.
    for pi in [0, 1] {
        let mut e = game(pi, 7);
        let a = attacker(&mut e, pi, true);
        let b = put(&mut e, 1 - pi, FILLER);
        attack(&mut e, pi, a, b);
        let kinds = e.recorded_events.iter().map(|r| r.kind).collect::<Vec<_>>();
        let removed = kinds.iter().position(|k| *k == "follower_destroyed").unwrap();
        let blow = kinds.iter().rposition(|k| *k == "damage_applied").unwrap();
        let heal = kinds.iter().position(|k| *k == "drain_healed").unwrap();
        assert!(removed < blow && blow < heal, "{kinds:?}");
        assert_eq!(e.p(1 - pi).health, 19);
        assert_eq!(e.p(pi).health, 13);
    }
}

#[test]
fn lethal_super_blow_cannot_leave_time_for_a_healing_trigger() {
    for pi in [0, 1] {
        let mut e = game(pi, 3);
        e.pm(1 - pi).health = 1;
        let a = attacker(&mut e, pi, true);
        put(&mut e, pi, OFFICER);
        let b = put(&mut e, 1 - pi, FILLER);
        let other = put(&mut e, 1 - pi, FILLER);
        attack(&mut e, pi, a, b);
        assert_eq!(e.state.winner(), Some(pi));
        assert_eq!(e.p(1 - pi).board.iter().map(BoardCard::entity_id).collect::<Vec<_>>(), [other]);
        assert!(!e.recorded_events.iter().any(|r| r.kind == "leader_healed"));
    }
}

#[test]
fn drain_before_last_words_saves_a_leader_at_one() {
    for pi in [0, 1] {
        let mut e = game(pi, 3);
        e.pm(pi).health = 1;
        let a = attacker(&mut e, pi, false);
        let b = put(&mut e, 1 - pi, 10601110); // 2/1, Last Words: 1 to the enemy leader.
        attack(&mut e, pi, a, b);
        assert!(!e.terminated());
        assert_eq!(e.p(pi).health, 2);
        let kinds = e.recorded_events.iter().map(|r| r.kind).collect::<Vec<_>>();
        let removed = kinds.iter().position(|k| *k == "follower_destroyed").unwrap();
        let heal = kinds.iter().position(|k| *k == "drain_healed").unwrap();
        let last = kinds.iter().rposition(|k| *k == "damage_applied").unwrap();
        assert!(removed < heal && heal < last, "{kinds:?}");
    }
}
