//! The rule-only entry has no dependency on the environment or on
//! a machine-learning action index. Rejection cannot consume resources.
use swb_core::{
    bundle::load_bundle,
    engine::{Engine, EngineError, GameConfig},
    fingerprint::Fp,
    state::{CardOrigin, Command},
};

fn engine(first: i64, mulligan: bool) -> Engine {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let deck = vec![b.card(10001110).unwrap(); 40];
    let cfg = GameConfig { starting_player: Some(first), enable_mulligan: mulligan, ..GameConfig::official() };
    let mut engine = Engine::new(deck.clone(), deck, 2, 2, 11, cfg);
    engine.reset(Some(11)).unwrap();
    engine
}

fn reject_all(e: &mut Engine, commands: &[Command]) {
    let legal = e.legal_commands().unwrap();
    let start = Fp { e }.fingerprint();
    let rng = e.rng.state_words();
    let events = e.recorded_events.clone();
    let version = e.state_version();
    let count = e.events_emitted;
    let choice = e.state.pending_choice().cloned();
    for c in commands {
        assert!(!legal.contains(c));
        let result = e.try_apply(c);
        assert!(matches!(result, Err(EngineError::Illegal(_))), "{c:?} returned {result:?}");
        assert_eq!(e.state_version(), version);
        assert_eq!(e.events_emitted, count);
        assert_eq!(e.recorded_events, events);
        assert_eq!(e.rng.state_words(), rng);
        assert_eq!(e.state.pending_choice(), choice.as_ref());
        assert_eq!(e.legal_commands().unwrap(), legal);
        assert!(Fp { e }.fingerprint() == start, "position changed after {c:?}");
    }
}

#[test]
fn main_rejects_invalid_entities_modes_targets_and_seats_without_mutation() {
    for pi in [0, 1] {
        let mut e = engine(pi, false);
        let c = e.p(pi).hand[0].definition;
        let h = e.p(pi).hand[0].entity_id;
        let own = e.summon_follower_to_board(pi, c, "test", CardOrigin::Deck).unwrap();
        let theirs = e.summon_follower_to_board(1 - pi, c, "test", CardOrigin::Deck).unwrap();
        e.pm(pi).extra_pp_available = false;
        reject_all(
            &mut e,
            &[
                Command::EndTurn { player_index: 1 - pi },
                Command::EndTurn { player_index: i64::MAX },
                Command::PlayCard { player_index: pi, hand_index: -1, mode_id: "normal".into() },
                Command::PlayCard { player_index: pi, hand_index: 0, mode_id: "unavailable".into() },
                Command::Choose { player_index: pi, option_id: "optional:yes".into() },
                Command::Attack { player_index: pi, attacker_id: theirs, target_id: Some(own) },
                Command::Attack { player_index: pi, attacker_id: own, target_id: Some(own) },
                Command::Evolve { player_index: pi, unit_id: own },
                Command::SuperEvolve { player_index: pi, unit_id: theirs },
                Command::ActivateAmulet { player_index: pi, amulet_id: own },
                Command::UseExtraPP { player_index: pi },
                Command::BeginFusion { player_index: pi, fusion_entity_id: h },
                Command::BeginFusion { player_index: pi, fusion_entity_id: -5 },
            ],
        );
        e.try_apply(&Command::EndTurn { player_index: pi }).unwrap();
        assert_eq!(e.current_player(), 1 - pi);
        e.validate_boundary().unwrap();
    }
}

#[test]
fn bad_answers_preserve_the_exchange_and_replay_cannot_consume_the_next_request() {
    for first in [0, 1] {
        let mut e = engine(first, true);
        let pi = e.decision_player();
        let keep = Command::Choose { player_index: pi, option_id: "mulligan:0".into() };
        reject_all(
            &mut e,
            &[
                Command::EndTurn { player_index: pi },
                Command::Choose { player_index: 1 - pi, option_id: "mulligan:0".into() },
                Command::Choose { player_index: pi, option_id: "bogus:1".into() },
                Command::Choose { player_index: pi, option_id: "mulligan:99".into() },
            ],
        );
        e.try_apply(&keep).unwrap();
        reject_all(&mut e, &[keep]);
        e.try_apply(&Command::Choose { player_index: 1 - pi, option_id: "mulligan:0".into() }).unwrap();
        assert_eq!(e.current_player(), first);
        e.validate_boundary().unwrap();
    }
}

#[test]
fn invalid_comparison_and_malformed_negation_fail_during_deserialization() {
    use swb_core::types::{Condition, ValueExpression};
    let invalid = r#"{"type":"compare","operator":"=<"}"#;
    assert!(serde_json::from_str::<Condition>(invalid).is_err());
    for bad in [r#"{"type":"negate"}"#, r#"{"type":"add","values":[{"type":"negate","values":[]}]}"#] {
        assert!(serde_json::from_str::<ValueExpression>(bad).is_err(), "{bad}");
    }
}

#[test]
fn invalid_turn_and_selection_data_do_not_advance_the_clock() {
    use swb_core::state::ChoiceOrigin;
    let mut e = engine(0, true);
    let mut choice = e.state.pending_choice().unwrap().clone();
    choice.continuation_id = ChoiceOrigin::Scenario("damaged");
    choice.player_index = 3;
    let mut other = engine(1, false);
    let before = Fp { e: &other }.fingerprint();
    assert!(other.state.install_scenario_choice(choice).is_err());
    assert_eq!(Fp { e: &other }.fingerprint(), before);
    assert!(matches!(e.choose(1, "mulligan:0"), Err(EngineError::Illegal(_))));
    assert_eq!(e.current_player(), 0);
}
