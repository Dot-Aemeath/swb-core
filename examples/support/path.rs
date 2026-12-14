//! Identical seed and policy streams for differential and local checks.
//! Only the legal mask and external RNG can affect action selection.
#[path = "pool.rs"]
mod pool;
use pool::deck;
use swb_core::env::{Env, Mask, END_TURN};
use swb_core::search::rng::Rng;

pub fn position(seed: u64, rotation: bool) -> (Env, Rng) {
    let mut gen = Rng::new(seed ^ 0x83db_931a);
    let (a, b) = ((seed % 7 + 1) as i64, ((seed / 7) % 7 + 1) as i64);
    let copies = ((seed / 49) % 3 + 1) as usize;
    let mut e = Env::new(deck(a, rotation, copies, &mut gen), a, deck(b, rotation, copies, &mut gen), b, seed);
    e.reset(seed).unwrap();
    e.core.record_events = true;
    (e, gen)
}

pub fn action(seed: u64, step: usize, mask: &Mask, stop: bool, gen: &mut Rng) -> i64 {
    let mut legal: Vec<_> = mask.iter().enumerate().filter_map(|(a, &ok)| ok.then_some(a)).collect();
    if !stop && legal.len() > 1 && legal.first() == Some(&END_TURN) && gen.below(20) != 0 {
        legal.remove(0);
    }
    let act = if stop {
        -1
    } else {
        assert!(!legal.is_empty(), "seed={seed}, step={step}");
        legal[gen.below(legal.len())] as i64
    };
    act
}
