//! Malformed fixtures must be diagnosable *before* the next command.
use swb_core::bundle::load_bundle;
use swb_core::engine::{BoundaryFault, Engine, GameConfig};
use swb_core::state::CardOrigin;

fn game(mulligan: bool) -> Engine {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let filler = b.card(10002120).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: mulligan, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 2, 2, 41, cfg);
    e.reset(Some(41)).unwrap();
    e.validate_boundary().unwrap();
    e
}

#[test]
fn identifies_the_second_zone_without_repairing_the_input() {
    let mut e = game(false);
    let duplicate = e.p(0).hand[0].entity_id;
    e.pm(1).hand[0].entity_id = duplicate;
    let err = e.validate_boundary().unwrap_err();
    assert_eq!(err.fault, BoundaryFault::EntityIdentity);
    assert_eq!((err.seat, err.entity), (Some(1), Some(duplicate)));
    assert_eq!(e.validate_boundary().unwrap_err(), err);
    assert_eq!(e.p(1).hand[0].entity_id, duplicate);
    assert_eq!(e.ensure_fixes, 0);
    let report = err.to_string();
    assert!(report.contains("EntityIdentity"));
    assert!(!report.contains("10002120"));
}

#[test]
fn distinguishes_source_from_wrong_seat_or_ambiguous_requests() {
    let mut e = game(true);
    let req = e.state.pending_choice_mut().unwrap();
    let who = req.player_index;
    req.player_index = 2;
    assert_eq!(e.validate_boundary().unwrap_err().fault, BoundaryFault::ChoicePhase);
    let req = e.state.pending_choice_mut().unwrap();
    req.player_index = who;
    let first = req.options[0].clone();
    req.options.push(first);
    assert_eq!(e.validate_boundary().unwrap_err().fault, BoundaryFault::ChoiceOptions);
    e.state.pending_choice_mut().unwrap().options.pop();
    e.state.pending_choice_mut().unwrap().player_index = 1 - who;
    assert_eq!(e.validate_boundary().unwrap_err().fault, BoundaryFault::ChoiceSource);
}

#[test]
fn separates_impossible_stats_from_bad_attack_budgets() {
    let mut e = game(false);
    let filler = e.p(0).hand[0].definition;
    let id = e.summon_follower_to_board(0, filler, "effect_summon", CardOrigin::Token).unwrap();
    let err = e.validate_boundary().unwrap_err();
    assert_eq!(err.fault, BoundaryFault::PendingResolution);
    assert_eq!(err.queued, 1);
    assert_eq!(err.unfinished, Some(swb_core::engine::Work::Events));
    e.settle().unwrap();
    e.validate_boundary().unwrap();
    e.find_unit_mut(id).unwrap().attack += 1;
    assert_eq!(e.validate_boundary().unwrap_err().fault, BoundaryFault::UnitStats);
    let unit = e.find_unit_mut(id).unwrap();
    unit.attack -= 1;
    unit.attacks_remaining = 0;
    unit.can_attack = true;
    assert_eq!(e.validate_boundary().unwrap_err().fault, BoundaryFault::AttackBudget);
}
