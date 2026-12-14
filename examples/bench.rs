//! Single-thread throughput / clone benchmark on the QR fixture decks.
//! cargo run --release --offline --example bench -- data/bundle.json data/decks/fixtures.json [games]
use std::time::Instant;

#[cfg(windows)]
fn thread_cpu_secs() -> Option<f64> {
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct FileTime {
        lo: u32,
        hi: u32,
    }
    extern "system" {
        fn GetCurrentThread() -> isize;
        fn GetThreadTimes(h: isize, c: *mut FileTime, e: *mut FileTime, k: *mut FileTime, u: *mut FileTime) -> i32;
    }
    let (mut c, mut e, mut k, mut u) = (FileTime::default(), FileTime::default(), FileTime::default(), FileTime::default());
    // SAFETY: all four outputs point to separate writable FILETIMEs.
    if unsafe { GetThreadTimes(GetCurrentThread(), &mut c, &mut e, &mut k, &mut u) } == 0 {
        return None;
    }
    let t = |f: FileTime| ((f.hi as u64) << 32 | f.lo as u64) as f64 * 1e-7;
    Some(t(k) + t(u))
}

#[cfg(target_os = "linux")]
fn thread_cpu_secs() -> Option<f64> {
    let mut time = std::mem::MaybeUninit::uninit();
    // SAFETY: libc defines timespec for the target ABI. Only read a successful call.
    let value = unsafe {
        if libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, time.as_mut_ptr()) != 0 {
            return None;
        }
        time.assume_init()
    };
    Some(value.tv_sec as f64 + value.tv_nsec as f64 * 1e-9)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn thread_cpu_secs() -> Option<f64> {
    None
}

fn elapsed_cpu(begin: Option<f64>) -> Option<f64> {
    let dt = thread_cpu_secs()? - begin?;
    (dt.is_finite() && dt > 0.0).then_some(dt)
}

fn metric(value: Option<f64>) -> String {
    value.filter(|v| v.is_finite() && *v > 0.).map_or_else(|| "null".into(), |v| format!("{v:.9}"))
}

use swb_core::bundle::load_bundle;
use swb_core::env::{self, Env, ACTION_SIZE};
use swb_core::mt::Mt19937;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bundle = args.get(1).expect("bundle path");
    let decks_path = args.get(2).expect("decks path");
    let games: usize = args.get(3).map(|s| s.parse().unwrap()).unwrap_or(2000);
    assert!(games > 0, "games must be positive");
    env::install_quiet_panic_hook();
    load_bundle(bundle).unwrap();
    let decks: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(decks_path).unwrap()).unwrap();
    let decks: Vec<(i64, Vec<i64>)> = decks
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["class_id"].as_i64().unwrap(),
                d["card_ids"].as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect(),
            )
        })
        .collect();
    let mut policy = Mt19937::new(12345);
    let mut steps: u64 = 0;
    let mut errors = 0;
    let mut sample_ns: u128 = 0;
    let mut clones: u64 = 0;
    let mut fp_bytes = 0usize;
    let mut mask_ns: u128 = 0;
    let t0 = Instant::now();
    let cpu0 = thread_cpu_secs();
    for g in 0..games {
        let a = &decks[g % decks.len()];
        let b = &decks[(g / decks.len() + g + 1) % decks.len()];
        let mut e = Env::new(env::deck_from_ids(&a.1).unwrap(), a.0, env::deck_from_ids(&b.1).unwrap(), b.0, g as u64);
        if e.reset(g as u64).is_err() {
            errors += 1;
            continue;
        }
        loop {
            if e.core.terminated() || e.truncated {
                break;
            }
            let tm = Instant::now();
            let m = e.action_mask().unwrap();
            mask_ns += tm.elapsed().as_nanos();
            let legal: Vec<usize> = (0..ACTION_SIZE).filter(|&i| m[i]).collect();
            if legal.is_empty() {
                break;
            }
            let act = legal[policy.choice_index(legal.len())];
            if steps.is_multiple_of(64) {
                let c0 = Instant::now();
                let c = std::hint::black_box(e.clone());
                sample_ns += c0.elapsed().as_nanos();
                clones += 1;
                drop(c);
            }
            match e.step(act) {
                Ok(_) => steps += 1,
                Err(err) => {
                    errors += 1;
                    if errors < 5 {
                        eprintln!("game {g}: {err}");
                    }
                    break;
                }
            }
        }
        if g == 0 {
            fp_bytes = swb_core::fingerprint::Fp { e: &e.core }.fingerprint().to_string().len();
        }
    }
    let dt = t0.elapsed().as_secs_f64();
    let cpu = elapsed_cpu(cpu0);
    assert!(steps > 0 && dt > 0., "no steps measured");
    // Use the same warmed-up clone-and-drop loop for both clocks. Sample
    // multiple points so a single terminal or choice position cannot dominate.
    let mut positions = Vec::new();
    for (i, a) in decks.iter().take(4).enumerate() {
        let b = &decks[(i + 1) % decks.len()];
        let seed = 99 + i as u64;
        let mut e = Env::new(env::deck_from_ids(&a.1).unwrap(), a.0, env::deck_from_ids(&b.1).unwrap(), b.0, seed);
        e.reset(seed).unwrap();
        for tick in 0..=60 {
            if e.core.terminated() || e.truncated {
                break;
            }
            if matches!(tick, 0 | 20 | 40 | 60) {
                positions.push(e.clone());
            }
            let legal = e.action_mask().unwrap();
            let actions: Vec<_> = (0..ACTION_SIZE).filter(|&a| legal[a]).collect();
            if actions.is_empty() {
                break;
            }
            e.step(actions[policy.choice_index(actions.len())]).unwrap();
        }
    }
    assert!(!positions.is_empty());
    let clone_many = |count: usize| {
        for position in positions.iter().cycle().take(count) {
            std::hint::black_box(position.clone());
        }
    };
    clone_many(10_000);
    let reps = 2_000_000;
    let c0 = thread_cpu_secs();
    let wall = Instant::now();
    clone_many(reps);
    let clone_wall_us = wall.elapsed().as_secs_f64() * 1e6 / reps as f64;
    let clone_cpu_us = metric(elapsed_cpu(c0).map(|secs| secs * 1e6 / reps as f64));
    println!(
        "games={games} steps={steps} errors={errors} wall_secs={dt:.9} cpu_secs={} steps_per_wall_sec={:.0} steps_per_cpu_sec={} cpu_us_per_step={} clone_wall_us={clone_wall_us:.6} (n={clones}) clone_cpu_us={clone_cpu_us} clone_reps={reps} clone_positions={} sample_clone_wall_us={:.6} fp_bytes={fp_bytes}",
        metric(cpu),
        steps as f64 / dt,
        metric(cpu.map(|s| steps as f64 / s)),
        metric(cpu.map(|s| s * 1e6 / steps as f64)),
        positions.len(),
        sample_ns as f64 / clones.max(1) as f64 / 1000.0,
    );
    println!("mask_us_per_step={:.6}", mask_ns as f64 / steps as f64 / 1000.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unavailable_clock_never_reports_zero_or_infinity() {
        for n in [None, Some(0.0), Some(f64::NAN), Some(f64::INFINITY)] {
            assert_eq!(metric(n), "null");
        }
    }

    #[test]
    #[cfg(any(windows, target_os = "linux"))]
    fn current_thread_cpu_time_advances() {
        let begin = thread_cpu_secs();
        let wall = Instant::now();
        while wall.elapsed().as_millis() < 2500 {
            for i in 0..8192 {
                std::hint::black_box(i);
            }
            if elapsed_cpu(begin).is_some() {
                return;
            }
        }
        panic!("thread CPU clock unavailable or stalled");
    }
}
