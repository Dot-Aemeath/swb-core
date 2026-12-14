//! Export seat-normalized public positions for repeatable evaluator tests.
//! Generate once and feed the same JSON lines to each implementation.
#[path = "support/path.rs"]
mod path;

use swb_core::{bundle::load_bundle, search::live::view, state::Phase};

fn main() {
    let args: Vec<_> = std::env::args().collect();
    assert_eq!(args.len(), 4, "m1_positions BUNDLE FIRST_SEED GAMES");
    load_bundle(&args[1]).unwrap();
    let first = args[2].parse::<u64>().unwrap();
    let games = args[3].parse::<u64>().unwrap();
    for seed in first..first.checked_add(games).unwrap() {
        let (mut env, mut rng) = path::position(seed, seed % 2 == 0);
        let start = 7 + (seed % 10) as i64;
        for step in 0.. {
            if env.core.terminated() || env.truncated {
                break;
            }
            let mask = env.action_mask().unwrap();
            if env.core.turn() >= start
                && env.core.state.phase() == Phase::Main
                && mask.into_iter().filter(|ok| *ok).count() >= 3
            {
                let spec = view(&env, env.decision_player(), seed).expect("valid simulation view");
                println!("{}", serde_json::to_string(&spec).unwrap());
                break;
            }
            env.core.recorded_events.clear();
            env.step(path::action(seed, step, &mask, false, &mut rng) as usize).unwrap();
        }
    }
}
