//! Rust-only paired matches between two teacher configurations.

use std::sync::Arc;
use std::time::Instant;

use crate::env::{validate_constructed_deck, Env};

use super::determinize::Belief;
use super::eval::Evaluator;
use super::hash::public_key;
use super::teacher::{analyze_with, LineCache, TeacherCfg};

pub struct Side {
    pub cfg: TeacherCfg,
    pub belief: Arc<Belief>,
    pub ev: Arc<dyn Evaluator + Send + Sync>,
}

#[derive(Clone, Debug)]
pub struct GameSpec {
    pub deck_a: Vec<i64>,
    pub class_a: i64,
    pub deck_b: Vec<i64>,
    pub class_b: i64,
    pub seed: u64,
    pub first: i64,
}

#[derive(Clone, Debug, Default)]
pub struct GameResult {
    pub winner: Option<i64>,
    pub truncated: bool,
    pub turns: i64,
    pub decisions: [u64; 2],
    pub think_us: [u64; 2],
    pub lethal_worlds: [u64; 2],
    pub reused: [u64; 2],
    pub error: Option<String>,
}

/// Public positions a player has passed through during the current turn.
#[derive(Default, Clone)]
pub struct TurnMemory {
    turn: (i64, i64),
    current: Option<(u64, u64)>,
    keys: std::collections::HashSet<u64>,
}

impl TurnMemory {
    /// Records the current position; returns the earlier ones of this turn.
    pub fn visit(&mut self, env: &Env) -> std::collections::HashSet<u64> {
        let me = env.decision_player();
        let turn = (env.core.turn(), env.core.state.active_player());
        let id = env.decision_id();
        if let Some((prior, key)) = self.current {
            if id == prior && turn == self.turn {
                return self.keys.clone();
            }
            if turn == self.turn && env.previous_decision.map(|x| x.0) == Some(prior) {
                self.keys.insert(key);
            } else {
                // Same turn number in a different game or search branch.
                self.keys.clear();
            }
        }
        self.turn = turn;
        self.current = Some((id, public_key(env, me)));
        self.keys.clone()
    }
}

pub fn new_env(spec: &GameSpec) -> Result<Env, String> {
    if spec.first != 0 && spec.first != 1 {
        return Err(format!("first must be 0 or 1, got {}", spec.first));
    }
    let a = validate_constructed_deck(&spec.deck_a, spec.class_a)?;
    let b = validate_constructed_deck(&spec.deck_b, spec.class_b)?;
    let mut env = Env::new(a, spec.class_a, b, spec.class_b, spec.seed);
    env.core.cfg.starting_player = Some(spec.first);
    env.reset(spec.seed).map_err(|e| format!("{e:?}"))?;
    Ok(env)
}

pub fn play(spec: &GameSpec, sides: [&Side; 2]) -> GameResult {
    let mut r = GameResult::default();
    let mut env = match new_env(spec) {
        Ok(e) => e,
        Err(e) => {
            r.error = Some(e);
            return r;
        }
    };
    let mut k: u64 = spec.seed.wrapping_mul(0x2545_F491_4F6C_DD1D);
    let mut memory = [TurnMemory::default(), TurnMemory::default()];
    let mut lines = [LineCache::default(), LineCache::default()];
    while !(env.core.terminated() || env.truncated) {
        if sides.iter().any(|side| side.ev.cancelled()) {
            r.error = Some("evaluation cancelled".into());
            break;
        }
        let seat = env.decision_player() as usize;
        let side = sides[seat];
        let visited = memory[seat].visit(&env);
        k = k.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let t = Instant::now();
        let cached = if side.cfg.reuse_lines { lines[seat].take(&mut env) } else { None };
        let action = match cached {
            Some(a) => {
                r.reused[seat] += 1;
                a
            }
            None => {
                let an = analyze_with(&mut env, &side.cfg, &side.belief, side.ev.as_ref(), k ^ seat as u64, &visited);
                if side.ev.cancelled() {
                    r.error = Some("evaluation cancelled".into());
                    break;
                }
                if let Some(e) = an.error() {
                    r.error = Some(e.to_string());
                    break;
                }
                r.lethal_worlds[seat] += an.lethal_worlds as u64;
                if an.all_lethal {
                    lines[seat].store(&env, &an.line, an.action);
                } else {
                    lines[seat].store(&env, &[], an.action);
                }
                an.action
            }
        };
        r.think_us[seat] += t.elapsed().as_micros() as u64;
        r.decisions[seat] += 1;
        if let Err(e) = env.step(action as usize) {
            r.error = Some(format!("seat {seat} action {action}: {e:?}"));
            break;
        }
    }
    r.winner = env.core.state.winner();
    r.truncated = env.truncated;
    r.turns = env.core.turn();
    r
}

/// A game has one writer. Ordered, single-assignment slots avoid a mutex,
/// sorting large results, or coupling a failed game to the rest of the job.
/// The calling thread also participates, even when no worker can be spawned.
pub(super) fn run_games<T: Send + Sync>(n: usize, threads: usize, play: impl Fn(usize) -> T + Sync) -> Vec<T> {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        OnceLock,
    };

    let threads = threads.min(n);
    if threads <= 1 {
        return (0..n).map(play).collect();
    }
    let next = AtomicUsize::new(0);
    let slots: Vec<OnceLock<T>> = (0..n).map(|_| OnceLock::new()).collect();
    let worker = || loop {
        let i = next.fetch_add(1, Ordering::Relaxed);
        let Some(slot) = slots.get(i) else { break };
        slot.get_or_init(|| play(i));
    };
    std::thread::scope(|scope| {
        for _ in 1..threads {
            if std::thread::Builder::new().spawn_scoped(scope, worker).is_err() {
                break;
            }
        }
        worker();
    });
    slots.into_iter().enumerate().map(|(i, s)| s.into_inner().unwrap_or_else(|| play(i))).collect()
}

pub fn play_many(specs: &[GameSpec], sides: [&Side; 2], threads: usize) -> Vec<GameResult> {
    run_games(specs.len(), threads, |i| {
        crate::env::guard(|| play(&specs[i], sides))
            .unwrap_or_else(|e| GameResult { error: Some(format!("panic: {e:?}")), ..Default::default() })
    })
}
