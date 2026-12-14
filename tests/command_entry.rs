#![cfg(feature = "search")]

//! Exercise the direct Rust surface and the command interface from the
//! same cached decision. Both have to leave the same resumable state.
#[path = "../examples/support/path.rs"]
mod path;

use swb_core::{bundle::load_bundle, engine::Engine, fingerprint::replay_fingerprint, state::Command};

fn via_method(e: &mut Engine, command: &Command) {
    match command {
        Command::PlayCard { hand_index, mode_id, .. } => e.play_card(*hand_index, mode_id).unwrap(),
        Command::ActivateAmulet { amulet_id, .. } => e.activate_amulet(*amulet_id).unwrap(),
        Command::BeginFusion { fusion_entity_id, .. } => e.begin_fusion(*fusion_entity_id).unwrap(),
        Command::UseExtraPP { player_index } => e.use_extra_pp(*player_index).unwrap(),
        Command::Choose { player_index, option_id } => e.choose(*player_index, option_id).unwrap(),
        Command::Attack { attacker_id, target_id, .. } => e.attack(*attacker_id, *target_id).unwrap(),
        Command::Evolve { unit_id, .. } => e.evolve_cmd(*unit_id, false).unwrap(),
        Command::SuperEvolve { unit_id, .. } => e.evolve_cmd(*unit_id, true).unwrap(),
        Command::EndTurn { .. } => e.end_turn().unwrap(),
    }
}

#[test]
fn direct_calls_authorize_settle_and_invalidate_like_commands_for_both_players() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut counts = std::collections::HashMap::new();
    for seed in 304072..304366 {
        let (mut env, mut rng) = path::position(seed, false);
        for step in 0.. {
            if env.truncated || env.core.terminated() {
                break;
            }
            env.core.recorded_events.clear();
            let mask = env.action_mask().unwrap();
            for cmd in env.legal_commands_cached().unwrap().to_vec() {
                let key = (std::mem::discriminant(&cmd), cmd.player_index());
                let n = counts.entry(key).or_insert(0);
                if *n >= 4 {
                    continue;
                }
                let mut direct = env.clone();
                let mut control = env.clone();
                assert_eq!(direct.action_mask().unwrap(), mask);
                via_method(&mut direct.core, &cmd);
                control.core.try_apply(&cmd).unwrap();
                let mut alias = env.clone();
                match &cmd {
                    Command::Evolve { unit_id, .. } => alias.core.evolve_unit(*unit_id, false).unwrap(),
                    Command::SuperEvolve { unit_id, .. } => alias.core.evolve_unit(*unit_id, true).unwrap(),
                    Command::Choose { option_id, .. }
                        if alias.core.state.pending_choice().unwrap().choice_kind
                            == swb_core::state::ChoiceKind::Fusion =>
                    {
                        let req = alias.core.state.pending_choice().cloned().unwrap();
                        alias.core.resolve_fusion_choice(option_id, req).unwrap();
                    }
                    _ => alias.core.apply(&cmd).unwrap(),
                }
                assert_eq!(alias.core.state_version(), control.core.state_version());
                assert_eq!(alias.core.recorded_events, control.core.recorded_events);
                assert!(replay_fingerprint(&alias) == replay_fingerprint(&control));
                direct.core.validate_boundary().unwrap_or_else(|err| panic!("seed={seed} step={step} {cmd:?} {err}"));
                assert_eq!(direct.core.state_version(), env.core.state_version() + 1);
                assert_eq!(control.core.state_version(), direct.core.state_version());
                assert_eq!(direct.core.recorded_events, control.core.recorded_events);
                assert_eq!(direct.action_mask().unwrap(), control.action_mask().unwrap());
                assert!(replay_fingerprint(&direct) == replay_fingerprint(&control), "seed={seed} step={step} {cmd:?}");
                assert_eq!(env.action_mask().unwrap(), mask);
                *n += 1;
            }
            if counts.len() == 2 * 9 && counts.values().all(|n| *n >= 4) {
                return;
            }
            let action = path::action(seed, step, &mask, false, &mut rng);
            env.step(action as usize).unwrap();
        }
    }
    panic!("did not exercise all command types from both seats: {counts:?}");
}
