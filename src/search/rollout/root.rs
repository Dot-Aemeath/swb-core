//! Prepare independent public-information roots. Sampling and lethal
//! witnesses use the same world order in both rollout stages.
use super::*;

pub(super) struct Root {
    pub acts: Vec<u16>,
    pub face_acts: Vec<u16>,
    pub worlds: Vec<Env>,
    pub paths: BTreeMap<u16, Vec<Vec<u16>>>,
    pub support: Vec<(u16, usize)>,
    pub shared_win: Option<u16>,
    pub root_turn: i64,
    root_obs: Vec<u8>,
    pub seed: u64,
}

pub(super) fn prepare(
    envs_and_seeds: Vec<(Env, u64)>,
    belief: &Belief,
    burst: Option<&HashSet<i64>>,
    policy: &Policy<'_>,
    cfg: &M1Cfg,
    pool: &rayon::ThreadPool,
) -> Result<(Vec<Decision>, u64), String> {
    let n_worlds = if matches!(belief, Belief::Cheat) { 1 } else { cfg.worlds.max(1) };
    let osz = policy.layout.width();
    let mut roots: Vec<Root> = pool.install(|| {
        envs_and_seeds
            .into_par_iter()
            .map(|(mut env, seed)| {
                if env.decision_player() != 0 {
                    return Err("M1 requires seat 0 as decision_player".to_owned());
                }
                let acts = decision_actions(&mut env)?;
                let root_turn = env.core.turn();
                let face_acts = sorted_face_attacks(&env, &acts);
                if acts.len() <= 1 {
                    return Ok(Root {
                        acts,
                        root_turn,
                        seed,
                        face_acts,
                        worlds: vec![],
                        paths: BTreeMap::new(),
                        support: vec![],
                        shared_win: None,
                        root_obs: vec![],
                    });
                }
                let mut seeder = Rng::new(seed);
                let mut worlds = Vec::with_capacity(n_worlds);
                let mut lines = Vec::with_capacity(n_worlds);
                for _ in 0..n_worlds {
                    let ws = seeder.next_u64();
                    let w = determinize(&env, 0, belief, &mut Rng::new(ws)).map_err(|e| e.to_string())?;
                    let mut st = Stats::default();
                    lines.push(find_lethal(&w, 0, cfg.lethal_budget, burst, &mut st));
                    if let Some(e) = st.first_error {
                        return Err(e.to_string());
                    }
                    worlds.push(w);
                }
                let witnesses = lethal_support(&worlds, 0, &lines);
                let support: Vec<_> = witnesses.iter().map(|&(seq, n)| (seq[0], n)).collect();
                let shared_win = support.iter().find(|(_, n)| *n == n_worlds).map(|&(a, _)| a);
                let paths = if shared_win.is_some() {
                    BTreeMap::new()
                } else {
                    winning_paths(&worlds, 0, witnesses.iter().map(|&(seq, _)| seq))
                };
                let root_obs = if shared_win.is_none() {
                    let mut bytes = vec![0u8; osz];
                    policy.layout.encode(&env, &mut bytes)?;
                    bytes
                } else {
                    vec![]
                };
                Ok(Root { acts, root_turn, seed, face_acts, worlds, paths, support, shared_win, root_obs })
            })
            .collect::<Result<Vec<_>, String>>()
    })?;

    let need: Vec<_> = roots.iter().enumerate().filter_map(|(i, p)| (!p.root_obs.is_empty()).then_some(i)).collect();
    let mut logits = vec![];
    if !need.is_empty() {
        let mut observations = Vec::with_capacity(need.len() * osz);
        for &i in &need {
            observations.append(&mut roots[i].root_obs);
        }
        logits = policy.predict(observations, need.iter().map(|&i| roots[i].acts.as_slice()))?.logits;
    }
    let mut rows = logits.as_chunks::<ACTION_SIZE>().0.iter();
    let mut decisions = Vec::with_capacity(roots.len());
    for p in roots {
        let scores: &[f32] =
            if p.acts.len() > 1 && p.shared_win.is_none() { rows.next().ok_or("missing root policy row")? } else { &[] };
        decisions.push(candidates::select(p, scores, cfg)?);
    }
    Ok((decisions, need.len() as u64))
}
