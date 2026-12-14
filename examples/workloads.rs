//! Fixed workload probes. Compile this source against each candidate with
//! identical flags. Timings inside the play loop are diagnostic only.
#[path = "support/pool.rs"]
mod pool;
#[path = "support/status.rs"]
mod status;
use serde_json::json;
use std::collections::{hash_map::DefaultHasher, HashMap};
use std::hash::{Hash, Hasher};
use std::hint::black_box;
use std::time::Instant;
use swb_core::bundle::load_bundle;
use swb_core::env::{validate_constructed_deck, Env, END_TURN};
use swb_core::obs::{encode_oracle, encode_v3_with_page, OBS_V3_SIZE, ORACLE_OBS_SIZE};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE};
use swb_core::search::determinize::Belief;
use swb_core::search::eval::Heuristic;
use swb_core::search::hash::public_key;
use swb_core::search::plan::{PlanCfg, Stats};
use swb_core::search::rng::Rng;
use swb_core::search::teacher::{analyze, TeacherCfg};

fn position(i: u64, rotation: bool) -> (Env, Rng) {
    let seed = 42_000_127 + i;
    let (a, b) = ((i % 7 + 1) as i64, ((i / 7) % 7 + 1) as i64);
    let mut rng = Rng::new(seed ^ 0x09fd_0ba4);
    let mut e = Env::new(pool::deck(a, rotation, 3, &mut rng), a, pool::deck(b, rotation, 3, &mut rng), b, seed);
    e.reset(seed).unwrap();
    (e, rng)
}

fn action(mask: &[bool], rng: &mut Rng) -> (usize, usize) {
    let count = mask.iter().filter(|&&v| v).count();
    assert!(count > 0);
    let skip = usize::from(count > 1 && mask[END_TURN] && rng.below(20) != 0);
    let index = skip + rng.below(count - skip);
    let action = mask.iter().enumerate().filter(|(_, v)| **v).nth(index).unwrap().0;
    (action, count)
}

fn rotation(games: u64) {
    let mut elapsed = [0u128; 5];
    let (mut steps, mut clones, mut events, mut truncated) = (0u64, 0u64, 0u64, 0u64);
    let mut policy = DefaultHasher::new();
    let mut obs = [0u8; OBS_V3_SIZE];
    let mut oracle = [0u8; ORACLE_OBS_SIZE];
    let mut v4 = [0u8; OBS_V4_SIZE];
    let now = Instant::now();
    for i in 0..games {
        let (mut env, mut rng) = position(i, true);
        while !env.core.terminated() && !env.truncated {
            let tick = Instant::now();
            let mask = env.action_mask().unwrap();
            elapsed[0] += tick.elapsed().as_nanos();
            let (a, _) = action(&mask, &mut rng);
            let seat = env.decision_player();
            let tick = Instant::now();
            encode_v3_with_page(&env.core, seat, env.graveyard_page, black_box(&mut obs)).unwrap();
            encode_oracle(&env.core, seat, black_box(&mut oracle)).unwrap();
            elapsed[1] += tick.elapsed().as_nanos();
            let tick = Instant::now();
            encode_v4(&mut env, seat, black_box(&mut v4)).unwrap();
            elapsed[2] += tick.elapsed().as_nanos();
            if steps % 16 == 0 {
                let tick = Instant::now();
                drop(black_box(env.clone()));
                elapsed[3] += tick.elapsed().as_nanos();
                clones += 1;
            }
            (seat, a).hash(&mut policy);
            let tick = Instant::now();
            env.step(a).unwrap();
            elapsed[4] += tick.elapsed().as_nanos();
            steps += 1;
        }
        truncated += env.truncated as u64;
        events += env.core.events_emitted;
        status::winner(&env.core.state).hash(&mut policy);
    }
    let seconds = now.elapsed().as_secs_f64();
    let ns = |k: usize| elapsed[k] as f64 / (if k == 3 { clones } else { steps }) as f64;
    println!(
        "{}",
        json!({"kind":"rotation","games":games,"steps":steps,"truncated":truncated,"events":events,
        "digest":format!("{:016x}",policy.finish()),"seconds":seconds,"per_sec":steps as f64/seconds,
        "mask_ns":ns(0),"obs3_oracle_ns":ns(1),"obs4_ns":ns(2),"clone_drop_ns":ns(3),"apply_ns":ns(4)})
    );
}

fn search(samples: u64) {
    // A position is selected by turn and legal mask only. Analyze must
    // sample private information from the public class pool.
    let mut positions = Vec::new();
    for i in 0..samples * 5 {
        let (mut env, mut rng) = position(i, i % 2 == 0);
        while !env.core.terminated() && !env.truncated {
            let (a, n) = action(&env.action_mask().unwrap(), &mut rng);
            if env.core.turn() >= 6 + (i % 10) as i64 && n >= 3 && !status::waiting(&env.core.state) {
                positions.push(env);
                break;
            }
            env.step(a).unwrap();
        }
        if positions.len() as u64 == samples {
            break;
        }
    }
    assert_eq!(positions.len() as u64, samples);
    let cfg = TeacherCfg {
        worlds: 2,
        plan: PlanCfg { beam: 6, max_depth: 8, node_cap: 140, ..Default::default() },
        reply: true,
        reply_plan: PlanCfg { beam: 4, per_root: 1, max_depth: 6, node_cap: 75, ..Default::default() },
        reply_cap: 3,
        reply_firsts: 3,
        reply_per_first: 1,
        lethal_budget: 120,
        threads: 1,
        ..Default::default()
    };
    let belief = Belief::Pool(HashMap::new());
    let eval = Heuristic { w: Default::default() };
    let mut stats = Stats::default();
    let mut hash = DefaultHasher::new();
    let now = Instant::now();
    for (i, env) in positions.iter_mut().enumerate() {
        let mut result = analyze(env, &cfg, &belief, &eval, 5150 + i as u64);
        assert!(env.action_mask().unwrap()[result.action as usize]);
        result.q.sort_by_key(|x| x.0);
        let values: Vec<_> = result.q.iter().map(|(a, q)| (*a, q.to_bits())).collect();
        stats.add(&result.stats);
        (public_key(env, env.decision_player()), result.action, values, result.line, result.lethal_worlds).hash(&mut hash);
    }
    let seconds = now.elapsed().as_secs_f64();
    assert_eq!(stats.errors, 0);
    println!(
        "{}",
        json!({"kind":"search","positions":samples,"expanded":stats.expanded,"evaluated":stats.evaluated,
        "leaves":stats.leaves,"lethal_nodes":stats.lethal_nodes,"errors":stats.errors,
        "digest":format!("{:016x}",hash.finish()),"seconds":seconds,"per_sec":samples as f64/seconds})
    );
}

fn deck_validation(rounds: u64) {
    let mut rng = Rng::new(99213);
    let decks: Vec<_> = (0..98)
        .map(|i| {
            let class = i % 7 + 1;
            let ids: Vec<i64> =
                pool::deck(class, i % 2 == 0, (i % 3 + 1) as usize, &mut rng).iter().map(|c| c.card_id).collect();
            (class, ids)
        })
        .collect();
    let now = Instant::now();
    let mut hash = DefaultHasher::new();
    for i in 0..rounds {
        let (class, ids) = &decks[i as usize % decks.len()];
        let validated = validate_constructed_deck(black_box(ids), *class).unwrap();
        black_box(&validated)[i as usize % 40].card_id.hash(&mut hash);
    }
    let seconds = now.elapsed().as_secs_f64();
    println!(
        "{}",
        json!({"kind":"decks","rounds":rounds,"digest":format!("{:016x}",hash.finish()),
        "seconds":seconds,"per_sec":rounds as f64/seconds})
    );
}

fn main() {
    let mut args = std::env::args().skip(1);
    load_bundle(&args.next().expect("bundle path")).unwrap();
    let size = args.next().as_deref().unwrap_or("1").parse::<u64>().unwrap();
    assert!(size > 0);
    rotation(490 * size);
    search(98 * size);
    deck_validation(250_000 * size);
}
