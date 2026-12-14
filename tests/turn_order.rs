//! Opening order and rejected low-level calls must not advance the clock.
use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, EngineError, GameConfig};
use swb_core::state::{GameState, Phase};

fn order(s: &GameState) -> (i64, i64, i64) {
    (s.first_player(), s.active_player(), s.turn())
}

fn rejected(e: &mut Engine, op: impl FnOnce(&mut Engine) -> Result<(), EngineError>) {
    let key = |e: &Engine| {
        (
            order(&e.state),
            e.state.phase(),
            e.state.pending_choice().cloned(),
            e.state_version(),
            e.rng.digest(),
            e.suspended_action(),
            e.state.next_entity_id,
        )
    };
    let before = key(e);
    assert!(matches!(op(e), Err(EngineError::Illegal(_))));
    assert_eq!(key(e), before);
    e.validate_boundary().unwrap();
}

#[test]
fn both_openings_complete_exactly_once_before_turn_one() {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let card = b.card(10002120).unwrap();
    for first in 0..=1 {
        let cfg = GameConfig { starting_player: Some(first), ..GameConfig::official() };
        let mut e = Engine::new(vec![card; 40], vec![card; 40], 2, 2, 33, cfg);
        e.reset(Some(33)).unwrap();
        let mut done = [false; 2];
        for who in [first, 1 - first] {
            assert_eq!(e.state.phase(), Phase::Mulligan);
            assert_eq!(order(&e.state), (first, who, 1));
            assert_eq!(e.state.mulligan_completed(), done);
            assert_eq!(e.decision_player(), who);
            assert_eq!(e.p(0).turns_started + e.p(1).turns_started, 0);
            rejected(&mut e, |e| e.try_apply(&swb_core::state::Command::EndTurn { player_index: who }));
            rejected(&mut e, |e| e.start_scenario_turn(who));
            e.resolve_mulligan_choice(who, "mulligan:0").unwrap();
            done[who as usize] = true;
        }
        assert_eq!(e.state.phase(), Phase::Main);
        assert_eq!(e.state.mulligan_completed(), [true; 2]);
        assert_eq!(order(&e.state), (first, first, 1));
        assert_eq!((e.p(first).turns_started, e.p(1 - first).turns_started), (1, 0));
        rejected(&mut e, |e| e.start_scenario_turn(1 - first));
        e.end_turn().unwrap();
        e.validate_boundary().unwrap();
        assert_eq!(order(&e.state), (first, 1 - first, 2));
        assert_eq!((e.p(first).turns_started, e.p(1 - first).turns_started), (1, 1));
    }
}

#[test]
fn invalid_scenario_order_is_rejected_without_partial_updates() {
    let mut s = GameState::empty();
    s.set_scenario_order(1, 0, 12).unwrap();
    for (first, active, number) in [(2, 0, 1), (0, -1, 1), (0, 1, 0), (1, 1, i64::MAX)] {
        assert!(s.set_scenario_order(first, active, number).is_err());
        assert_eq!(order(&s), (1, 0, 12));
    }
}
