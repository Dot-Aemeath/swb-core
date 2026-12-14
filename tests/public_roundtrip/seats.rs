//! Relabel the seats *after* the shuffle. The same logical players
//! should act in the same order with identical cards and randomness,
//! including choices, reactions to both sides and the final reward.
use super::*;

fn swap_opening(env: &Env) -> Env {
    let mut reflected = env.clone();
    let g = &mut reflected.core;
    assert_eq!(g.state.phase(), Phase::Mulligan);
    g.player_classes.swap(0, 1);
    g.deck_lists.swap(0, 1);
    let s = &mut g.state;
    s.players.swap(0, 1);
    s.set_scenario_order(1 - s.first_player(), 1 - s.active_player(), s.turn()).unwrap();
    let request = s.pending_choice_mut().unwrap();
    request.player_index = 1 - request.player_index;
    for (side, p) in s.players.iter_mut().enumerate() {
        for f in &mut p.faiths {
            f.controller = side as i64;
        }
    }
    reflected
}

#[test]
fn swapping_labels_preserves_the_game() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let first = std::env::var("SWB_AUDIT_SEED").map_or(7582, |s| s.parse::<u64>().unwrap());
    let games = std::env::var("SWB_AUDIT_SEATS").map_or(14, |s| s.parse::<u64>().unwrap());
    let (mut steps, mut choices, mut wins, mut first_wins) = (0, 0, 0, 0);
    for seed in first..first + games {
        let mut rng = Rng::new(seed);
        let (x, y) = (1 + (seed % 7) as i64, 1 + ((seed / 7) % 7) as i64);
        let mut a = Env::new(constructed(x, &mut rng), x, constructed(y, &mut rng), y, seed);
        a.reset(seed).unwrap();
        let mut b = swap_opening(&a);
        let mut previous = None;
        loop {
            let step = a.agent_steps;
            assert_eq!(
                a.core.state.winner(),
                b.core.state.winner().map(|w| 1 - w),
                "seed {seed} step {step} after {previous:?}"
            );
            assert_eq!((a.truncated, a.core.terminated()), (b.truncated, b.core.terminated()), "seed {seed} step {step}");
            for side in 0..2 {
                let l = observation(&mut a, side);
                let r = observation(&mut b, 1 - side);
                if l != r {
                    let diff: Vec<_> = l
                        .iter()
                        .zip(&r)
                        .enumerate()
                        .filter(|(_, (x, y))| x != y)
                        .map(|(i, (&x, &y))| (i, x, y))
                        .take(12)
                        .collect();
                    panic!("seed {seed} step {step} after {previous:?} side {side} different bytes {diff:?}");
                }
            }
            if a.truncated || a.core.terminated() {
                break;
            }
            assert_eq!(a.decision_player(), 1 - b.decision_player(), "seed {seed} step {step}");
            let legal = actions(&mut a);
            assert_eq!(legal, actions(&mut b), "seed {seed} step {step} after {previous:?}");
            choices += usize::from(a.core.state.phase() == Phase::AwaitingChoice);
            let action = legal[rng.below(legal.len())];
            previous = Some(action);
            let l = a.step(action).unwrap();
            let r = b.step(action).unwrap();
            assert_eq!(l.reward, r.reward, "seed {seed} step {step} action {action}");
            steps += 1;
        }
        wins += usize::from(a.core.state.winner().is_some());
        first_wins += usize::from(a.core.state.winner() == Some(a.core.state.first_player()));
    }
    eprintln!("{games} pairs {steps} steps {choices} choices {wins} game results {first_wins} wins for first mover");
}
