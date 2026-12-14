//! Run as a standalone host with CARGO_PROFILE_DEV_PANIC=abort.
//! Rust's test harness normally forces unwinding, even with that setting.
use swb_core::{
    bundle::load_bundle,
    engine::{Engine, EngineError, GameConfig, StartOpts, MAX_RESOLUTION_STEPS},
    state::Command,
    types::{EffectKind, Op, OpRef, TargetKind},
};

fn main() {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    #[cfg(feature = "environment")]
    check_action_limits();
    let card = b.card(10001110).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut game = Engine::new(vec![card; 40], vec![card; 40], 2, 2, 11, cfg);
    game.reset(Some(11)).unwrap();
    let version = game.state_version();
    assert!(matches!(game.apply(&Command::EndTurn { player_index: 1 }), Err(EngineError::Illegal(_))));
    assert_eq!(game.state_version(), version);
    assert!(matches!(game.fusion_material_records(0, &[99]), Err(EngineError::Internal(_))));
    let draw = OpRef::new(Op::new(EffectKind::Draw, TargetKind::OwnLeader));
    let err = game.clone().execute_effect(&draw, u64::MAX, None).unwrap_err();
    assert!(matches!(*err, EngineError::Internal(_)));
    let mut repeat = Op::new(EffectKind::Repeat, TargetKind::OwnLeader);
    repeat.repeat_operations = vec![draw.clone()].into();
    repeat.amount = 101;
    let err = game.clone().execute_effect(&OpRef::new(repeat), 1, None).unwrap_err();
    assert!(matches!(*err, EngineError::Loop(_)));
    let mut exhausted = game.clone();
    exhausted.state.resolution_steps = MAX_RESOLUTION_STEPS;
    let err = exhausted.start_effects(card, None, vec![draw].into(), 0, "budget", StartOpts::default()).unwrap_err();
    assert!(matches!(*err, EngineError::Loop(_)));
    game.end_turn().unwrap();
    assert_eq!(game.current_player(), 1);
    println!("checked host passed (abort={})", cfg!(panic = "abort"));
}

#[cfg(feature = "environment")]
fn check_action_limits() {
    use swb_core::{bundle::bundle, env::Env};
    let deck = vec![bundle().card(10624110).unwrap(); 40];
    for n in [10, 12] {
        let mut env = Env::new(deck.clone(), 2, deck.clone(), 2, 7);
        env.core.cfg.enable_mulligan = false;
        env.core.cfg.max_hand = n;
        env.core.cfg.starting_hand = n;
        assert!(env.reset(7).is_err());
        env.core.reset(Some(7)).unwrap();
        let pi = env.decision_player();
        env.core.pm(pi).mana = 10;
        assert!(env.action_mask().is_err());
    }
}
