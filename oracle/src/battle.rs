use super::*;
use swb_core::state::PlayerState;
extern "C" {
    fn swb_battles(
        ids: *const i64,
        ni: usize,
        seeds: *const u64,
        ns: usize,
        results: *mut u64,
        nr: usize,
        trace: *mut u64,
        nt: usize,
    ) -> u32;
}

fn fold(h: u64, x: u64) -> u64 {
    (h ^ x).wrapping_mul(0x100000001b3)
}
fn fingerprint(p: &PlayerState) -> u64 {
    let mut h = p.health as u64;
    h = fold(
        h,
        (p.mana
            | (p.evolution_points << 8)
            | (p.super_evolution_points << 16)
            | (p.extra_pp_uses << 24)) as u64,
    );
    h = fold(
        h,
        (p.deck.len() | (p.hand.len() << 8) | (p.board.len() << 16)) as u64,
    );
    for c in &p.hand {
        h = fold(h, c.definition.card_id as u64);
    }
    for b in &p.board {
        match b {
            swb_core::state::BoardCard::Unit(u) => {
                let mut kw = u.effective_rt() as u64;
                if !u.ambush_active {
                    kw &= !16
                }
                if u.barrier_charges == 0 {
                    kw &= !64
                }
                h = fold(h, u.definition.card_id as u64);
                h = fold(h, (u.health as u64) | ((u.attack as u64) << 8) | (kw << 16));
            }
            swb_core::state::BoardCard::Amulet(a) => {
                h = fold(h, a.definition.card_id as u64);
                h = fold(h, 0);
            }
        }
    }
    h
}

fn rust_game(e: &mut Env, seed: u64, trace: &mut [u64]) -> [u64; 5] {
    let mut rng = Rng::new(seed ^ 0x09fd0ba4);
    e.reset(seed).unwrap();
    for _ in 0..2 {
        e.step(45 + rng.below(16)).unwrap();
    }
    let mut steps = 0;
    let mut h = 0xcbf29ce484222325;
    while !e.core.terminated() && steps < 2000 {
        assert!(!e.truncated);
        let mask = e.action_mask().unwrap();
        let mut parts = [0; 2];
        for (i, &v) in mask.iter().enumerate() {
            if v {
                parts[i / 64] |= 1u64 << (i % 64)
            }
        }
        let count = (parts[0].count_ones() + parts[1].count_ones()) as usize;
        let skip = usize::from(count > 1 && rng.below(20) != 0);
        let n = skip + rng.below(count - skip);
        let action = mask
            .iter()
            .enumerate()
            .filter(|(_, v)| **v)
            .nth(n)
            .unwrap()
            .0;
        if !trace.is_empty() {
            trace[steps * 5..steps * 5 + 5].copy_from_slice(&[
                parts[0],
                parts[1],
                fingerprint(e.core.p(0)),
                fingerprint(e.core.p(1)),
                action as u64,
            ]);
        }
        h = fold(fold(fold(h, parts[0]), parts[1]), action as u64);
        e.step(action).unwrap();
        steps += 1;
    }
    if !trace.is_empty() {
        trace[steps * 5 + 2] = fingerprint(e.core.p(0));
        trace[steps * 5 + 3] = fingerprint(e.core.p(1));
    }
    [
        steps as u64,
        e.core.state.winner().unwrap_or(2) as u64,
        h,
        e.core.p(0).health as u64,
        e.core.p(1).health as u64,
    ]
}

fn blood(ids: &[i64], seeds: &[u64], results: &mut [u64], trace: &mut [u64]) {
    unsafe {
        checked(swb_battles(
            ids.as_ptr(),
            ids.len(),
            seeds.as_ptr(),
            seeds.len(),
            results.as_mut_ptr(),
            results.len(),
            trace.as_mut_ptr(),
            trace.len(),
        ))
    }
}

pub fn compare() {
    let all: Vec<i64> = include_str!("../../printed.blood")
        .lines()
        .filter_map(|l| l.trim().split_once(" => ")?.0.parse().ok())
        .collect();
    assert_eq!(all.len(), 52);
    let mixed: Vec<i64> = include_str!("../../supported.json")
        .lines()
        .filter_map(|line| line.trim().strip_prefix("\"id\": ")?.trim_end_matches(',').parse::<i64>().ok())
        .collect();
    assert!(mixed.len() >= all.len());
    assert!(all.iter().all(|id| mixed.contains(id)));
    run(&all, "keyword", 0);
    run(&mixed, "constructed", 1);
    run(&mixed, "mixed", 2);
}

fn run(all: &[i64], kind: &str, suite: u64) {
    let mut steps = 0;
    let mut cases = 0;
    let mut seed_gen = Rng::new(9421);
    let mut t = vec![0; 5 * 2001];
    let mut u = vec![0; 5 * 2001];
    let mut layouts = vec![];
    for layout in 0..8 {
        let mut ids = vec![];
        let (a, b) = (1 + (layout % 2) as i64, 1 + (layout / 2 % 2) as i64);
        if suite == 1 {
            for class in [a, b] {
                let mut candidates: Vec<_> = all
                    .iter()
                    .copied()
                    .filter(|&id| {
                        let c = bundle().card(id).unwrap();
                        c.is_collectible && (c.class_id == 0 || c.class_id == class)
                    })
                    .collect();
                seed_gen.shuffle(&mut candidates);
                let deck: Vec<_> = candidates.iter().copied().cycle().take(40).collect();
                validate_constructed_deck(&deck, class).unwrap();
                ids.extend(deck);
            }
        } else {
            for _ in 0..80 {
                ids.push(all[seed_gen.below(all.len())]);
            }
        }
        let cards = swb_core::deck::deck_from_ids(&ids).unwrap();
        let mut env = Env::new(cards[..40].to_vec(), a, cards[40..].to_vec(), b, 0);
        env.max_game_turns = None;
        env.max_agent_steps = None;
        for i in 0..256 {
            let seed = suite * 10000 + layout * 256 + i;
            let mut result = [0; 5];
            t.fill(0);
            u.fill(0);
            blood(&ids, &[seed], &mut result, &mut t);
            let expected = rust_game(&mut env, seed, &mut u);
            for (n, (blood, rust)) in t
                .chunks_exact(5)
                .zip(u.chunks_exact(5))
                .enumerate()
                .take(expected[0] as usize + 1)
            {
                assert_eq!(
                    blood,
                    rust,
                    "seed {seed} step {n}, prev action {}",
                    u[(5 * n).saturating_sub(1)]
                );
            }
            assert_eq!(result, expected, "seed {seed}");
            steps += expected[0];
            cases += 1;
        }
        super::lethal::check(&mut env, suite != 0);
        layouts.push((ids, env));
    }
    println!("{kind} battles matched {cases} games and {steps} post-mulligan steps");
    let seeds: Vec<_> = (1_000_000..1_002_048).collect();
    let mut output = vec![0; 5 * seeds.len()];
    let mut oracle = vec![0; 5 * seeds.len()];
    for round in 0..8 {
        for which in 0..2 {
            let rust = (round + which) % 2 == 0;
            let now = Instant::now();
            for (i, (ids, env)) in layouts.iter_mut().enumerate() {
                let chunk = &seeds[i * 256..i * 256 + 256];
                let range = i * 1280..i * 1280 + 1280;
                if rust {
                    for (row, &seed) in oracle[range].chunks_exact_mut(5).zip(chunk) {
                        row.copy_from_slice(&rust_game(env, seed, &mut []));
                    }
                } else {
                    blood(ids, chunk, &mut output[range], &mut []);
                }
            }
            let seconds = now.elapsed().as_secs_f64();
            println!(
                "{kind}_games {round} {} {:.0}",
                if rust { "rust" } else { "blood" },
                seeds.len() as f64 / seconds
            );
        }
        for (index, (expected, actual)) in oracle.chunks_exact(5).zip(output.chunks_exact(5)).enumerate() {
            assert_eq!(expected, actual, "{kind} round={round} seed={}", seeds[index]);
        }
    }
}
