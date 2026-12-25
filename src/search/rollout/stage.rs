//! One candidate in one sampled world. Policy inference is batched in
//! stable slot order. The state machine distinguishes decisions waiting
//! for a score, actions to execute, and completed samples.
use super::*;

#[derive(Clone, Copy)]
enum State {
    NeedsPolicy,
    Step(u16),
    Scored(f32),
}
pub(super) struct RolloutSlot {
    pos_idx: usize,
    cand_idx: usize,
    world_idx: usize,
    root_turn: i64,
    root_evo_diff: i64,
    root_sevo_diff: i64,
    env: Env,
    rng: Rng,
    state: State,
    prev_val: Option<f32>,
    last_turn: i64,
    last_dp: i64,
    visited: Vec<(u64, u16)>,
}

/// The same handoff can be part of an explicit prefix or selected during
/// rollout. Terminal scores must use the same clock on both paths.
fn rollout_terminal(env: &Env, root_turn: i64) -> Option<f32> {
    terminal_value(&env.core, 0, 1.0).map(|value| {
        let dt = (env.core.turn() - root_turn).max(0) as i32;
        value * 0.995f32.powi(dt)
    })
}

pub(super) fn spawn_slot(pi: usize, ci: usize, wi: usize, cand: &CandSpec, root: &mut Root) -> Result<RolloutSlot, String> {
    let w_env = &mut root.worlds[wi];
    let (seed, root_turn) = (root.seed, root.root_turn);
    let winning_path = root.paths.get(&cand.root_action).map(|paths| paths[wi].as_slice());
    let root_evo_diff = w_env.core.p(0).evolution_points - w_env.core.p(1).evolution_points;
    let root_sevo_diff = w_env.core.p(0).super_evolution_points - w_env.core.p(1).super_evolution_points;
    // A per-world proof may rely on a private draw or random outcome.
    // Follow a single policy until an observable result allows a branch.
    // A proof's per-step slots may coincide with root indices while
    // referring to different entities after a draw, play or destruction.
    let proof = winning_path.filter(|seq| cand.slots == Slots::PerStep && seq.starts_with(&cand.prefix));
    let prefix = proof.unwrap_or(&cand.prefix);
    let (e, _) = sequencing::replay(w_env, prefix, cand.slots)
        .map_err(|err| format!("position {pi}, world {wi}, candidate {ci}: {err}"))?;
    let final_val = rollout_terminal(&e, root_turn);

    Ok(RolloutSlot {
        pos_idx: pi,
        cand_idx: ci,
        world_idx: wi,
        root_turn,
        root_evo_diff,
        root_sevo_diff,
        env: e,
        rng: Rng::new(
            seed.wrapping_add(1).wrapping_mul(0xBF58_476D_1CE4_E5B9) ^ (wi as u64).wrapping_mul(0x94D0_49BB_1331_11EB),
        ),
        state: final_val.map_or(State::NeedsPolicy, State::Scored),
        prev_val: None,
        last_turn: root_turn,
        last_dp: 0,
        visited: Vec::new(),
    })
}

/// Horizon blends the earlier estimate. At the step limit the current
/// evaluation stands alone. Neither boundary samples another action.
#[derive(Clone, Copy)]
enum Purpose {
    Horizon,
    Limit,
    Play { save: bool },
}
struct Row {
    slot: usize,
    actions: [u16; ACTION_SIZE],
    actions_len: u8,
    purpose: Purpose,
}

impl Row {
    #[inline]
    fn actions(&self) -> &[u16] {
        &self.actions[..self.actions_len as usize]
    }
}

impl RolloutSlot {
    fn value(&self, cfg: &M1Cfg, raw: f32) -> f32 {
        let sign = if self.env.decision_player() == 0 { 1.0 } else { -1.0 };
        apply_evo_potential((2.0 * raw).clamp(-1.0, 1.0) * sign, &self.env, self.root_evo_diff, self.root_sevo_diff, cfg)
    }

    fn ready(&mut self) -> bool {
        if matches!(self.state, State::Scored(_)) {
            return false;
        }
        if self.env.core.terminated() || self.env.truncated {
            self.state = State::Scored(rollout_terminal(&self.env, self.root_turn).unwrap_or(0.0));
            return false;
        }
        true
    }

    fn prepare(&mut self, slot: usize, cfg: &M1Cfg, limit: bool, policy: &Policy<'_>) -> Result<Row, String> {
        let depth = self.env.core.turn() - self.root_turn;
        let purpose = if limit {
            Purpose::Limit
        } else if depth >= cfg.horizon {
            Purpose::Horizon
        } else {
            Purpose::Play {
                save: cfg.horizon >= 3 && cfg.blend_prev > 0.0 && depth >= cfg.horizon - 1 && self.prev_val.is_none(),
            }
        };
        let mut actions = [0u16; ACTION_SIZE];
        let mut actions_len = 0u8;
        if matches!(purpose, Purpose::Play { .. }) || policy.masks {
            let turn = self.env.core.turn();
            let mask = self.env.action_mask_ref().map_err(|err| format!("M1 mask failed at turn {turn}: {err}"))?;
            for (i, &legal) in mask.iter().enumerate() {
                if legal {
                    actions[actions_len as usize] = i as u16;
                    actions_len += 1;
                }
            }
        } else if policy.layout == PolicyLayout::V4 {
            self.env.legal_commands_cached().map_err(|e| e.to_string())?;
        }
        Ok(Row { slot, actions, actions_len, purpose })
    }

    fn sample(&mut self, cfg: &M1Cfg, acts: &[u16], logits: &[f32]) -> u16 {
        let turn = self.env.core.turn();
        let dp = self.env.decision_player();
        if turn != self.last_turn || dp != self.last_dp {
            self.visited.clear();
            self.last_turn = turn;
            self.last_dp = dp;
        }
        if acts.len() == 1 {
            return acts[0];
        }
        let sk = public_key(&self.env, dp);
        let mut filtered = [0u16; ACTION_SIZE];
        let mut filtered_len = 0usize;
        if !self.visited.is_empty() {
            for &a in acts {
                if !self.visited.contains(&(sk, a)) {
                    filtered[filtered_len] = a;
                    filtered_len += 1;
                }
            }
        }
        let usable = if filtered_len == 0 { acts } else { &filtered[..filtered_len] };
        let temp = if self.world_idx == 0 { 0.0 } else { cfg.rollout_temp };
        let act = sample_action(logits, usable, temp, &mut self.rng);
        let entry = (sk, act);
        if !self.visited.contains(&entry) {
            self.visited.push(entry);
        }
        act
    }

    fn execute(&mut self) -> Result<(), String> {
        let State::Step(act) = self.state else { return Ok(()) };
        let turn = self.env.core.turn();
        self.env.step(act as usize).map_err(|err| {
            format!(
                "M1 step failed at position {}, world {}, turn {turn}, action {act}: {err}",
                self.pos_idx, self.world_idx
            )
        })?;
        self.state = rollout_terminal(&self.env, self.root_turn).map_or(State::NeedsPolicy, State::Scored);
        Ok(())
    }
}

pub(super) fn run_rollout_stage(
    mut slots: Vec<RolloutSlot>,
    policy: &Policy<'_>,
    cfg: &M1Cfg,
    pool: &rayon::ThreadPool,
    decisions: &mut [Decision],
) -> Result<(u64, u64), String> {
    let mut actions = 0;
    let mut evaluations = 0;
    let width = policy.layout.width();
    let parallel = pool.current_num_threads() > 1;
    for step in 0..=cfg.max_steps {
        let active: Vec<_> = slots.iter_mut().enumerate().filter_map(|(i, s)| s.ready().then_some((i, s))).collect();
        if active.is_empty() {
            break;
        }
        let n_active = active.len();

        // Keep stable row order, including value-only rows. Prepare and
        // encode together while each worker has its decision hot.
        let mut observations = vec![0u8; n_active * width];
        let rows: Vec<Row> = if parallel && n_active >= 24 {
            pool.install(|| {
                active
                    .into_par_iter()
                    .zip_eq(observations.par_chunks_exact_mut(width))
                    .map(|((slot, s), dst)| {
                        let row = s.prepare(slot, cfg, step == cfg.max_steps, policy)?;
                        policy.layout.encode(&s.env, dst)?;
                        Ok(row)
                    })
                    .collect::<Result<Vec<_>, String>>()
            })?
        } else {
            let mut rows = Vec::with_capacity(n_active);
            for ((slot, s), dst) in active.into_iter().zip(observations.chunks_exact_mut(width)) {
                let row = s.prepare(slot, cfg, step == cfg.max_steps, policy)?;
                policy.layout.encode(&s.env, dst)?;
                rows.push(row);
            }
            rows
        };
        let out = policy.predict(observations, rows.iter().map(Row::actions))?;
        evaluations += rows.len() as u64;
        let mut steps = 0;
        for (i, row) in rows.into_iter().enumerate() {
            let s = &mut slots[row.slot];
            let raw = out.values[i];
            s.state = match row.purpose {
                Purpose::Horizon => {
                    let value = s.value(cfg, raw);
                    let v = match s.prev_val {
                        Some(pv) if cfg.blend_prev > 0.0 => cfg.blend_prev * pv + (1.0 - cfg.blend_prev) * value,
                        _ => value,
                    };
                    State::Scored(v)
                }
                Purpose::Limit => State::Scored(s.value(cfg, raw)),
                Purpose::Play { save } => {
                    if row.actions_len == 0 {
                        return Err(format!("M1 position {} has no action", s.pos_idx));
                    }
                    if save {
                        s.prev_val = Some(s.value(cfg, raw));
                    }
                    let logits = &out.logits[i * ACTION_SIZE..(i + 1) * ACTION_SIZE];
                    steps += 1;
                    State::Step(s.sample(cfg, row.actions(), logits))
                }
            };
        }
        if steps == 0 {
            break;
        }
        actions += steps;
        if parallel && steps >= 24 {
            pool.install(|| slots.par_iter_mut().try_for_each(RolloutSlot::execute))?;
        } else {
            for s in &mut slots {
                s.execute()?;
            }
        }
    }
    for s in slots {
        let State::Scored(value) = s.state else { return Err("M1 stage has an unscored sample".into()) };
        let Decision::Search(root) = &mut decisions[s.pos_idx] else {
            return Err("received an M1 score for a completed root".into());
        };
        root.record(s.cand_idx, value);
    }
    Ok((actions, evaluations))
}
