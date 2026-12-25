use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use numpy::PyArray1;
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyDict;
type M1Tuple = (u16, Vec<(u16, f32, f32, f32)>, usize, usize, bool, u64, u64);
use super::{require_bundle, with_servers, Game, GameTuple, Teacher};
use crate::search::arena::{GameSpec, Side};
fn check_m1(cfg: &crate::search::rollout::M1Cfg) -> PyResult<()> {
    cfg.validate().map_err(PyValueError::new_err)
}

/// Teacher trajectories (see `search::datagen`). Each seat of each game uses
/// one of `teachers`, chosen uniformly per game. Returns flat numpy arrays.
#[pyfunction]
fn generate<'py>(
    py: Python<'py>,
    specs: Vec<GameTuple>,
    teachers: Vec<PyRef<'py, Teacher>>,
    threads: usize,
    seed: u64,
) -> PyResult<Bound<'py, PyDict>> {
    require_bundle()?;
    let specs: Vec<GameSpec> = specs
        .into_iter()
        .map(|(deck_a, class_a, deck_b, class_b, seed, first)| GameSpec { deck_a, class_a, deck_b, class_b, seed, first })
        .collect();
    let sides: Vec<Side> = teachers.iter().map(|t| t.side()).collect();
    let refs: Vec<&Side> = sides.iter().collect();
    if teachers.is_empty() || teachers.len() > usize::from(u8::MAX) + 1 {
        return Err(PyValueError::new_err("expected 1..=256 teachers"));
    }
    let servers: Vec<_> = teachers.iter().map(|t| t.server.clone()).collect();
    let b = with_servers(py, &servers, || crate::search::datagen::generate(&specs, &refs, threads, seed))?;
    let d = PyDict::new(py);
    let n = b.len();
    d.set_item("n", n)?;
    d.set_item("obs", PyArray1::from_vec(py, b.obs))?;
    d.set_item("mask", PyArray1::from_vec(py, b.mask))?;
    d.set_item("q_mask", PyArray1::from_vec(py, b.q_mask))?;
    d.set_item("q", PyArray1::from_vec(py, b.q))?;
    d.set_item("action", PyArray1::from_vec(py, b.action))?;
    d.set_item("outcome", PyArray1::from_vec(py, b.outcome))?;
    d.set_item("value", PyArray1::from_vec(py, b.value))?;
    d.set_item("turn", PyArray1::from_vec(py, b.turn))?;
    d.set_item("seat", PyArray1::from_vec(py, b.seat))?;
    d.set_item("game", PyArray1::from_vec(py, b.game))?;
    d.set_item("teacher", PyArray1::from_vec(py, b.teacher))?;
    let res: Vec<(i8, bool, i64, Option<String>)> = b.results;
    d.set_item("results", res)?;
    Ok(d)
}

/// Cached global Rayon pools by thread count (avoids OS thread spawn/teardown per turn).
fn cached_pool(threads: usize) -> PyResult<Arc<rayon::ThreadPool>> {
    static POOLS: std::sync::OnceLock<Mutex<HashMap<usize, Arc<rayon::ThreadPool>>>> = std::sync::OnceLock::new();
    let n = threads.max(1);
    let map = POOLS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = guard.get(&n) {
        return Ok(p.clone());
    }
    let p = Arc::new(
        rayon::ThreadPoolBuilder::new().num_threads(n).build().map_err(|e| PyRuntimeError::new_err(e.to_string()))?,
    );
    guard.insert(n, p.clone());
    Ok(p)
}

/// M1-v2 multi-turn Gumbel-PIMC rollout search with adaptive 2-stage Sequential Halving,
/// automatic self-wipe sequencing composite branches, and non-terminal Evo option valuation.
#[pyfunction]
#[pyo3(signature = (teacher, positions, threads=12, worlds=8, top_k=5, horizon=3, prior_coef=0.10, skip_prob=0.97, rollout_temp=0.15, lethal_budget=1000, blend_prev=0.25, min_cand_prob=0.01, stage1_worlds=3, stage2_keep=2, close_margin=0.08, early_margin=0.0, evo_val=0.18, sevo_val=0.22, finalists_only=false, combo_prefixes=false))]
#[allow(clippy::too_many_arguments)]
fn m1_search_batch(
    py: Python<'_>,
    teacher: &Teacher,
    positions: Vec<(String, u64)>,
    threads: usize,
    worlds: usize,
    top_k: usize,
    horizon: i64,
    prior_coef: f32,
    skip_prob: f32,
    rollout_temp: f32,
    lethal_budget: usize,
    blend_prev: f32,
    min_cand_prob: f32,
    stage1_worlds: usize,
    stage2_keep: usize,
    close_margin: f32,
    early_margin: f32,
    evo_val: f32,
    sevo_val: f32,
    finalists_only: bool,
    combo_prefixes: bool,
) -> PyResult<Vec<M1Tuple>> {
    require_bundle()?;
    if !teacher.belief.is_public() {
        return Err(PyValueError::new_err("public belief required (arch or pool)"));
    }
    let server = teacher
        .server
        .as_ref()
        .filter(|s| s.has_policy())
        .ok_or_else(|| PyValueError::new_err("value server required (call set_net first)"))?
        .clone();
    let belief = teacher.belief.clone();
    let burst = teacher.cfg.burst.clone();
    let cfg = crate::search::rollout::M1Cfg {
        worlds,
        top_k,
        horizon,
        max_steps: 56,
        prior_coef,
        skip_prob,
        rollout_temp,
        lethal_budget,
        blend_prev,
        min_cand_prob,
        stage1_worlds,
        stage2_keep,
        close_margin,
        early_margin,
        evo_val,
        sevo_val,
        finalists_only,
        combo_prefixes,
    };
    check_m1(&cfg)?;
    let pool = cached_pool(threads)?;
    let work = || -> Result<Vec<_>, String> {
        let mut envs_and_seeds = Vec::with_capacity(positions.len());
        for (text, seed) in positions {
            let spec: crate::search::live::LiveSpec = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let env = crate::search::live::build(&spec)?;
            envs_and_seeds.push((env, seed));
        }
        let out = crate::search::rollout::m1_search_batch(
            envs_and_seeds,
            &belief,
            burst.as_deref(),
            server.as_ref(),
            &cfg,
            &pool,
        )?;
        Ok(out
            .into_iter()
            .map(|r| (r.action, r.candidates, r.lethal_worlds, r.worlds, r.skipped, r.rollout_steps, r.gpu_rows))
            .collect())
    };
    server.serve_direct(py, work)?.map_err(PyRuntimeError::new_err)
}

/// M1-v2 search directly on a single Game (for synthetic probes/scenarios; uses teacher's belief).
#[pyfunction]
#[pyo3(signature = (teacher, game, seed=7, threads=8, worlds=8, top_k=6, horizon=3, prior_coef=0.10, skip_prob=0.999, rollout_temp=0.15, lethal_budget=1500, blend_prev=0.25, min_cand_prob=0.005, stage1_worlds=3, stage2_keep=2, close_margin=0.08, early_margin=0.0, evo_val=0.18, sevo_val=0.22, finalists_only=false, combo_prefixes=false))]
#[allow(clippy::too_many_arguments)]
fn m1_search_game(
    py: Python<'_>,
    teacher: &Teacher,
    game: &Game,
    seed: u64,
    threads: usize,
    worlds: usize,
    top_k: usize,
    horizon: i64,
    prior_coef: f32,
    skip_prob: f32,
    rollout_temp: f32,
    lethal_budget: usize,
    blend_prev: f32,
    min_cand_prob: f32,
    stage1_worlds: usize,
    stage2_keep: usize,
    close_margin: f32,
    early_margin: f32,
    evo_val: f32,
    sevo_val: f32,
    finalists_only: bool,
    combo_prefixes: bool,
) -> PyResult<M1Tuple> {
    require_bundle()?;
    if game.env.decision_player() != 0 {
        return Err(PyValueError::new_err(format!(
            "m1_search_game requires seat 0 as decision_player, got {}",
            game.env.decision_player()
        )));
    }
    let server = teacher
        .server
        .as_ref()
        .filter(|s| s.has_policy())
        .ok_or_else(|| PyValueError::new_err("value server required (call set_net first)"))?
        .clone();
    let belief = teacher.belief.clone();
    let burst = teacher.cfg.burst.clone();
    let env_clone = game.env.clone();
    let cfg = crate::search::rollout::M1Cfg {
        worlds,
        top_k,
        horizon,
        max_steps: 56,
        prior_coef,
        skip_prob,
        rollout_temp,
        lethal_budget,
        blend_prev,
        min_cand_prob,
        stage1_worlds,
        stage2_keep,
        close_margin,
        early_margin,
        evo_val,
        sevo_val,
        finalists_only,
        combo_prefixes,
    };
    check_m1(&cfg)?;
    let pool = cached_pool(threads)?;
    let work = || {
        crate::search::rollout::search_scenarios(
            vec![(env_clone, seed)],
            &belief,
            burst.as_deref(),
            server.as_ref(),
            &cfg,
            &pool,
        )
    };
    let r = server
        .serve_direct(py, work)?
        .map_err(PyRuntimeError::new_err)?
        .pop()
        .ok_or_else(|| PyRuntimeError::new_err("search returned no result"))?;
    Ok((r.action, r.candidates, r.lethal_worlds, r.worlds, r.skipped, r.rollout_steps, r.gpu_rows))
}

pub(super) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("M1_FINALIST_VERSION", 1)?;
    m.add_function(wrap_pyfunction!(generate, m)?)?;
    m.add_function(wrap_pyfunction!(m1_search_batch, m)?)?;
    m.add_function(wrap_pyfunction!(m1_search_game, m)?)?;
    Ok(())
}
