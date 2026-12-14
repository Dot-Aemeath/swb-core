//! Teacher trajectories for distillation.
//!
//! Games run in parallel (one per thread). At every non-trivial main-phase
//! decision the acting seat's teacher analyses the position and the sample
//! stores the public observation (`obs_v2`, decider's view), the legal mask,
//! the scored action mask, teacher values and the chosen action. Values
//! are in [-1, 1], with 0 for illegal and -1 for unscored legal actions.
//! Only q_mask entries are labels. Outcomes are filled in at game end. Each seat
//! picks one of the given teachers per game (e.g. 50% `arch`, 50% `oracle`).

use crate::env::{Env, ACTION_SIZE};
use crate::obs::{self, OBS_SIZE};
use crate::state::Phase;

use super::arena::{new_env, GameSpec, Side, TurnMemory};
use super::rng::Rng;
use super::teacher::{analyze_with, LineCache};

#[derive(Default)]
pub struct Batch {
    pub obs: Vec<u8>,
    pub mask: Vec<u8>,
    pub q_mask: Vec<u8>,
    pub q: Vec<f32>,
    pub action: Vec<u8>,
    pub outcome: Vec<i8>,
    pub value: Vec<f32>,
    pub turn: Vec<u8>,
    pub seat: Vec<u8>,
    pub game: Vec<u32>,
    pub teacher: Vec<u8>,
    /// Per game: winner (-1 none), truncated, turns, error.
    pub results: Vec<(i8, bool, i64, Option<String>)>,
}

impl Batch {
    fn extend(&mut self, o: Batch) {
        self.obs.extend(o.obs);
        self.mask.extend(o.mask);
        self.q_mask.extend(o.q_mask);
        self.q.extend(o.q);
        self.action.extend(o.action);
        self.outcome.extend(o.outcome);
        self.value.extend(o.value);
        self.turn.extend(o.turn);
        self.seat.extend(o.seat);
        self.game.extend(o.game);
        self.teacher.extend(o.teacher);
    }
    pub fn len(&self) -> usize {
        self.action.len()
    }

    pub fn is_empty(&self) -> bool {
        self.action.is_empty()
    }
}

type GameEnd = (i8, bool, i64, Option<String>);

fn play_one(gi: usize, spec: &GameSpec, sides: &[&Side], seed: u64) -> (Batch, GameEnd) {
    let mut b = Batch::default();
    let mut env: Env = match new_env(spec) {
        Ok(e) => e,
        Err(e) => return (b, (-1, false, 0, Some(e))),
    };
    let mut rng = Rng::new(seed ^ 0xD1B5_4A32_D192_ED03);
    let pick = [rng.below(sides.len()), rng.below(sides.len())];
    let mut memory = [TurnMemory::default(), TurnMemory::default()];
    let mut lines = [LineCache::default(), LineCache::default()];
    let mut obs_buf = vec![0u8; OBS_SIZE];
    let mut error = None;
    while !(env.core.terminated() || env.truncated) {
        if sides.iter().any(|side| side.ev.cancelled()) {
            error = Some("evaluation cancelled".into());
            break;
        }
        let seat = env.decision_player() as usize;
        let side = sides[pick[seat]];
        let visited = memory[seat].visit(&env);
        let k = rng.next_u64();
        let cached = if side.cfg.reuse_lines { lines[seat].take(&mut env) } else { None };
        let action = if let Some(a) = cached {
            a
        } else {
            let main = env.core.state.phase() != Phase::Mulligan;
            let mask = match env.action_mask() {
                Ok(m) => m,
                Err(e) => {
                    error = Some(format!("{e:?}"));
                    break;
                }
            };
            let an = analyze_with(&mut env, &side.cfg, &side.belief, side.ev.as_ref(), k, &visited);
            if side.ev.cancelled() {
                error = Some("evaluation cancelled".into());
                break;
            }
            if let Some(e) = an.error() {
                error = Some(e.to_string());
                break;
            }
            if main && !an.trivial && !an.q.is_empty() {
                // Unscored legal actions include pruned moves and returning
                // to an earlier position. Zero could outrank a losing move.
                let mut q = mask.map(|legal| if legal { -1.0 } else { 0.0 });
                let mut scored = [0u8; ACTION_SIZE];
                for &(a, v) in &an.q {
                    if !v.is_finite() || !mask[a as usize] {
                        return (
                            Batch::default(),
                            (-1, false, env.core.turn(), Some(format!("invalid score for action {a}"))),
                        );
                    }
                    q[a as usize] = v.clamp(-1.0, 1.0);
                    scored[a as usize] = 1;
                }
                if let Err(error) = obs::encode_with_page(&env.core, seat as i64, env.graveyard_page, &mut obs_buf) {
                    return (Batch::default(), (-1, false, env.core.turn(), Some(error.to_string())));
                }
                b.obs.extend_from_slice(&obs_buf);
                b.mask.extend(mask.iter().map(|&x| x as u8));
                b.q_mask.extend(scored);
                b.value.push(q[an.action as usize]);
                b.q.extend(q);
                b.action.push(an.action as u8);
                b.turn.push(env.core.turn().clamp(0, 255) as u8);
                b.seat.push(seat as u8);
                b.game.push(gi as u32);
                b.teacher.push(pick[seat] as u8);
            }
            if an.all_lethal {
                lines[seat].store(&env, &an.line, an.action);
            } else {
                lines[seat].store(&env, &[], an.action);
            }
            an.action
        };
        if let Err(e) = env.step(action as usize) {
            error = Some(format!("step {action}: {e:?}"));
            break;
        }
    }
    let winner = env.core.state.winner();
    for &s in &b.seat {
        b.outcome.push(match winner {
            Some(w) if w as u8 == s => 1,
            Some(_) => -1,
            None => 0,
        });
    }
    let res = (winner.map_or(-1, |w| w as i8), env.truncated, env.core.turn(), error);
    (b, res)
}

pub fn generate(specs: &[GameSpec], sides: &[&Side], threads: usize, seed: u64) -> Batch {
    if !(1..=usize::from(u8::MAX) + 1).contains(&sides.len()) {
        return Batch {
            results: vec![(-1, false, 0, Some("expected 1..=256 teachers".into())); specs.len()],
            ..Batch::default()
        };
    }
    let parts = super::arena::run_games(specs.len(), threads, |i| {
        let s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (i as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        crate::env::guard(|| play_one(i, &specs[i], sides, s))
            .unwrap_or_else(|e| (Batch::default(), (-1, false, 0, Some(format!("panic: {e:?}")))))
    });
    let mut all = Batch::default();
    for (b, r) in parts {
        if !r.1 && r.3.is_none() {
            all.extend(b);
        }
        all.results.push(r);
    }
    all
}
