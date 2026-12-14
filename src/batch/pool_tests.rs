//! The old striped mapping is kept as a test oracle for partial slices.
#[inline]
fn striped_bounds(start: usize, end: usize, worker_id: usize, step: usize, len: usize) -> (usize, usize) {
    let lo = if start <= worker_id { 0 } else { (start - worker_id).div_ceil(step) };
    let hi = if end <= worker_id { 0 } else { (end - worker_id).div_ceil(step) }.min(len);
    (lo.min(hi), hi)
}

use super::*;
use crate::bundle::load_bundle;
use crate::env::deck_from_ids;

#[test]
fn striped_bounds_partitions_slices_across_all_workers() {
    for &n in &[1usize, 7, 16, 32, 64] {
        for &threads in &[1usize, 2, 3, 4, 8, 12] {
            let t = threads.min(n);
            let lens: Vec<usize> = (0..t).map(|w| (0..n).filter(|&gi| gi % t == w).count()).collect();
            for start in [0, n / 4, n / 2, n.saturating_sub(1), n] {
                for end in [start, (start + n / 2).min(n), n] {
                    let mut seen = Vec::new();
                    let mut active_workers = 0usize;
                    for (w, &len) in lens.iter().enumerate() {
                        let (lo, hi) = striped_bounds(start, end, w, t, len);
                        if lo < hi {
                            active_workers += 1;
                        }
                        for k in lo..hi {
                            seen.push(w + k * t);
                        }
                    }
                    seen.sort_unstable();
                    let expected: Vec<usize> = (start..end).collect();
                    // Compare actual writes against the complete set of
                    // row indices previously assigned to all workers.
                    let parts = super::pool::task_count(end - start, t);
                    let mut assigned = vec![];
                    fn visit(range: std::ops::Range<usize>, parts: usize, out: &mut Vec<usize>) {
                        if parts <= 1 {
                            out.extend(range);
                            return;
                        }
                        let (left, cut) = super::pool::partition(range.len(), parts);
                        assert!(cut >= left && range.len() - cut >= parts - left);
                        visit(range.start..range.start + cut, left, out);
                        visit(range.start + cut..range.end, parts - left, out);
                    }
                    visit(start..end, parts, &mut assigned);
                    assert_eq!(assigned, seen);
                    assert!(assigned.len() < t || parts >= t);
                    assert_eq!(seen, expected, "n={n} t={t} range={start}..{end}");
                    if end - start >= t {
                        assert_eq!(active_workers, t, "every worker must participate when slice >= threads");
                    }
                }
            }
        }
    }
}

#[test]
fn striped_half_step_matches_single_thread() {
    let data = concat!(env!("CARGO_MANIFEST_DIR"), "/data");
    load_bundle(&format!("{data}/bundle.json")).unwrap();
    let fixtures: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(format!("{data}/decks/fixtures.json")).unwrap()).unwrap();
    let d0 = &fixtures.as_array().unwrap()[0];
    let d1 = &fixtures.as_array().unwrap()[1];
    let ids0: Vec<i64> = d0["card_ids"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect();
    let ids1: Vec<i64> = d1["card_ids"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect();
    let cls0 = d0["class_id"].as_i64().unwrap();
    let cls1 = d1["class_id"].as_i64().unwrap();
    let deck0 = deck_from_ids(&ids0).unwrap();
    let deck1 = deck_from_ids(&ids1).unwrap();

    let make_pool = |threads: usize| {
        let slots: Vec<Slot> = (0..16)
            .map(|i| Slot::new(Env::new(deck0.clone(), cls0, deck1.clone(), cls1, 1000 + i as u64), 1000 + i as u64))
            .collect();
        Pool::new(slots, threads)
    };

    let run_halves = |pool: &Pool| {
        let mut all_obs = Vec::new();
        let mut all_rew = Vec::new();
        let mut all_done = Vec::new();
        let mut all_dp = Vec::new();
        let mut total_done = 0usize;
        for &(start, end) in &[(0usize, 8usize), (8usize, 16usize)] {
            let len = end - start;
            let mut obs = vec![0u8; len * OBS_V3_SIZE];
            let mut ora = vec![0u8; len * ORACLE_OBS_SIZE];
            let mut msk = vec![0u8; len * ACTION_SIZE];
            let mut rew = vec![0f32; len];
            let mut done = vec![0u8; len];
            let mut dp = vec![0u8; len];
            let mut acts = vec![0i64; len];
            let layout = Layout::V3;
            pool.reset(
                start..end,
                Bufs { layout, obs: &mut obs, oracle: Some(&mut ora), mask: &mut msk, players: Some(&mut dp) },
            )
            .unwrap();
            all_dp.extend_from_slice(&dp);
            for _ in 0..200 {
                for li in 0..len {
                    let row = &msk[li * ACTION_SIZE..(li + 1) * ACTION_SIZE];
                    acts[li] = row.iter().position(|&v| v != 0).unwrap_or(0) as i64;
                }
                pool.step(
                    start..end,
                    Bufs { layout, obs: &mut obs, oracle: Some(&mut ora), mask: &mut msk, players: Some(&mut dp) },
                    Step { actions: &acts, reward: &mut rew, done: &mut done },
                )
                .unwrap();
                total_done += done.iter().filter(|&&d| d != 0).count();
                all_rew.extend_from_slice(&rew);
                all_done.extend_from_slice(&done);
                all_dp.extend_from_slice(&dp);
            }
            all_obs.extend_from_slice(&obs);
            all_obs.extend_from_slice(&ora);
            all_obs.extend_from_slice(&msk);
        }
        let mut seeds = Vec::new();
        let mut episodes = Vec::new();
        let mut errors = Vec::new();
        pool.each_slot(|s| {
            seeds.push(s.seed);
            episodes.push(s.episodes);
            errors.push(s.error);
        })
        .unwrap();
        (all_obs, all_rew, all_done, all_dp, total_done, seeds, episodes, errors)
    };

    let p1 = make_pool(1);
    let p6 = make_pool(6);
    let (out1, rew1, done1, dp1, n_done1, seeds1, ep1, err1) = run_halves(&p1);
    let (out6, rew6, done6, dp6, n_done6, seeds6, ep6, err6) = run_halves(&p6);
    assert!(n_done1 > 0, "test must run long enough to hit episode completion and auto-reset");
    assert_eq!(n_done1, n_done6);
    assert_eq!(out1, out6);
    assert_eq!(rew1, rew6);
    assert_eq!(done1, done6);
    assert_eq!(dp1, dp6);
    assert_eq!(seeds1, seeds6);
    assert_eq!(ep1, ep6);
    assert_eq!(err1, err6);
    assert!(ep6.iter().sum::<u64>() > 0);
    for i in 0..16 {
        assert_eq!(p6.with_slot(i, |s| (s.seed, s.episodes)).unwrap(), Some((seeds6[i], ep6[i])));
    }
}
