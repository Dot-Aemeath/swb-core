//! Python bindings for the search teacher.
//!
//! ```python
//! t = swb_core.Teacher(worlds=6, beam=24, reply=True, threads=1, seed=0)
//! t.set_belief("pool", {class_id: [card ids with copies]})
//! t.set_belief("arch", {class_id: {"alpha": 0.05, "entries": [(ids, log_prior, filler_ids, filler_w), ...]}})
//! Each arch block can also specify allowed_ids for its constructed format.
//! a = t.act(game)                     # GIL released while searching
//! info = t.analyze(game)              # action, per-action values, stats
//! # GPU leaf evaluation: Rust writes up to B observations into obs_buf
//! # (uint8 [B*OBS_SIZE]), calls fn(n), then reads val_buf[:n] (float32).
//! t.set_evaluator(fn, obs_buf, val_buf, win_value=1.0)
//! # Cross-game batching (value + policy heads in one forward, see serve.rs):
//! srv = swb_core.NetServer(fn, obs_buf, val_buf, logits_buf, min_rows=256, max_wait_us=3000)
//! t.set_net(srv, alpha=1.0, prior_k=0)    # play_match / generate batch across games
//! ```

use numpy::PyArray1;
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyDict;
use std::collections::HashMap;
use std::sync::Arc;

use crate::bundle::{bundle, Card};
use crate::env::Env;
use crate::py::Game;
// Tuple layouts are part of the existing Python call surface.
type ArchTuple = (Vec<i64>, f64, Vec<i64>, Vec<f64>);
use super::server::Server;
use crate::search::arena::{Side, TurnMemory};
use crate::search::determinize::{ArchEntry, ArchPosterior, Belief};
use crate::search::eval::{Evaluator, Heuristic, Weights};
use crate::search::plan::PlanCfg;
use crate::search::serve::NetEval;
use crate::search::teacher::{analyze_with, make_pool, Analysis, LineCache, TeacherCfg};

/// Defaults to a public class/neutral pool. Privileged evaluation requires
/// an explicit set_belief("oracle") or set_belief("cheat").
#[pyclass(module = "swb_core")]
pub struct Teacher {
    pub(super) cfg: TeacherCfg,
    pub(super) belief: Arc<Belief>,
    ev: Arc<dyn Evaluator + Send + Sync>,
    seed: u64,
    calls: u64,
    memory: TurnMemory,
    lines: LineCache,
    reuse: bool,
    pub(super) server: Option<Arc<Server>>,
    /// Heuristic weights (beam ranking, and the heuristic half of a blend).
    w: Weights,
}

/// Shared batching server for value and policy evaluation.
/// The callback must overwrite the first n values and n * ACTION_SIZE
/// logits with finite numbers on every call. Buffers must be writable,
/// contiguous and disjoint. A failed chunk invalidates the request.
#[pyclass(module = "swb_core")]
pub struct NetServer {
    inner: Arc<Server>,
}

#[pymethods]
impl NetServer {
    #[new]
    #[pyo3(signature = (func, obs_buf, val_buf, logits_buf, min_rows=256, max_wait_us=3000, obs_size=896, *, mask_buf=None))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        py: Python<'_>,
        func: Py<PyAny>,
        obs_buf: Py<PyArray1<u8>>,
        val_buf: Py<PyArray1<f32>>,
        logits_buf: Py<PyArray1<f32>>,
        min_rows: usize,
        max_wait_us: u64,
        obs_size: usize,
        mask_buf: Option<Py<PyArray1<u8>>>,
    ) -> PyResult<Self> {
        let server =
            Server::with_buffers(py, func, obs_buf, val_buf, Some(logits_buf), min_rows, max_wait_us, obs_size, mask_buf)?;
        Ok(NetServer { inner: Arc::new(server) })
    }

    /// GPU calls, rows, requests and the largest batch so far.
    fn stats<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let s = self.inner.stats();
        let d = PyDict::new(py);
        d.set_item("calls", s.calls)?;
        d.set_item("rows", s.rows)?;
        d.set_item("requests", s.requests)?;
        d.set_item("max_rows", s.max_rows)?;
        Ok(d)
    }
}

fn card(id: i64) -> PyResult<Card> {
    bundle().card(id).ok_or_else(|| PyValueError::new_err(format!("unknown card id {id}")))
}

fn finite_params(params: &[(&str, f32)]) -> PyResult<()> {
    if let Some((name, _)) = params.iter().find(|(_, v)| !v.is_finite()) {
        return Err(PyValueError::new_err(format!("{name} must be finite")));
    }
    Ok(())
}

fn analysis_dict<'py>(py: Python<'py>, a: &Analysis) -> PyResult<Bound<'py, PyDict>> {
    let d = PyDict::new(py);
    d.set_item("action", a.action)?;
    d.set_item("q", a.q.clone())?;
    d.set_item("lethal_worlds", a.lethal_worlds)?;
    d.set_item("worlds", a.worlds)?;
    d.set_item("micros", a.micros)?;
    d.set_item("trivial", a.trivial)?;
    d.set_item("line", a.line.clone())?;
    d.set_item("all_lethal", a.all_lethal)?;
    let s = PyDict::new(py);
    s.set_item("expanded", a.stats.expanded)?;
    s.set_item("evaluated", a.stats.evaluated)?;
    s.set_item("eval_calls", a.stats.eval_calls)?;
    s.set_item("leaves", a.stats.leaves)?;
    s.set_item("errors", a.stats.errors)?;
    s.set_item("lethal_nodes", a.stats.lethal_nodes)?;
    s.set_item("lethal_skipped", a.stats.lethal_skipped)?;
    d.set_item("stats", s)?;
    Ok(d)
}

#[pymethods]
impl Teacher {
    #[new]
    #[pyo3(signature = (worlds=6, beam=24, per_root=2, max_depth=40, node_cap=20000, reply=true,
                        reply_beam=6, reply_depth=30, reply_node_cap=4000, reply_firsts=6,
                        reply_per_first=3, reply_cap=14, lethal_budget=3000, threads=1, seed=0))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        worlds: usize,
        beam: usize,
        per_root: usize,
        max_depth: usize,
        node_cap: usize,
        reply: bool,
        reply_beam: usize,
        reply_depth: usize,
        reply_node_cap: usize,
        reply_firsts: usize,
        reply_per_first: usize,
        reply_cap: usize,
        lethal_budget: usize,
        threads: usize,
        seed: u64,
    ) -> PyResult<Self> {
        if !crate::bundle::is_loaded() {
            return Err(PyRuntimeError::new_err("call swb_core.load_bundle(path) first"));
        }
        let cfg = TeacherCfg {
            worlds,
            plan: PlanCfg {
                beam,
                per_root,
                max_depth,
                node_cap,
                root_only: None,
                leaf_top: 0,
                leaf_by_first: true,
                step_prior_k: 0,
            },
            reply,
            reply_plan: PlanCfg {
                beam: reply_beam,
                per_root: 1,
                max_depth: reply_depth,
                node_cap: reply_node_cap,
                root_only: None,
                leaf_top: 0,
                leaf_by_first: false,
                step_prior_k: 0,
            },
            reply_firsts,
            reply_per_first,
            reply_cap,
            lethal_budget,
            threads,
            mulligan_keep_cost: 3,
            burst: None,
            pool: make_pool(threads),
            reuse_lines: true,
            prior_k: 0,
            reply_weight: 1.0,
        };
        Ok(Teacher {
            cfg,
            belief: Arc::new(Belief::Pool(HashMap::new())),
            ev: Arc::new(Heuristic { w: Weights::default() }),
            seed,
            calls: 0,
            memory: TurnMemory::default(),
            lines: LineCache::default(),
            reuse: true,
            server: None,
            w: Weights::default(),
        })
    }

    /// kind: "cheat" | "oracle" | "pool" | "arch" (see module docs for data).
    #[pyo3(signature = (kind, data=None))]
    fn set_belief(&mut self, kind: &str, data: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        self.belief = Arc::new(match kind {
            "cheat" => Belief::Cheat,
            "oracle" => Belief::Oracle,
            "pool" => {
                let d = data.ok_or_else(|| PyValueError::new_err("pool needs {class_id: [card ids]}"))?;
                let mut m = HashMap::new();
                for (k, v) in d.iter() {
                    let ids: Vec<i64> = v.extract()?;
                    m.insert(k.extract::<i64>()?, ids.into_iter().map(card).collect::<PyResult<Vec<_>>>()?);
                }
                Belief::Pool(m)
            }
            "arch" => {
                let d = data.ok_or_else(|| PyValueError::new_err("arch needs per-class entries"))?;
                let mut m = HashMap::new();
                for (k, v) in d.iter() {
                    let spec = v.downcast::<PyDict>()?;
                    let alpha: f64 = spec.get_item("alpha")?.map_or(Ok(0.05), |x| x.extract())?;
                    if !alpha.is_finite() || alpha < 0.0 {
                        return Err(PyValueError::new_err("arch alpha must be finite and non-negative"));
                    }
                    let raw: Vec<ArchTuple> =
                        spec.get_item("entries")?.ok_or_else(|| PyValueError::new_err("missing entries"))?.extract()?;
                    let mut entries = vec![];
                    for (ids, lp, fids, fw) in raw {
                        if !lp.is_finite() {
                            return Err(PyValueError::new_err("arch log_prior must be finite"));
                        }
                        if fids.len() != fw.len() || fw.iter().any(|&w| !w.is_finite() || w < 0.) {
                            return Err(PyValueError::new_err("arch needs a finite non-negative weight per filler card"));
                        }
                        let mut counts: HashMap<i64, u32> = HashMap::new();
                        for i in &ids {
                            *counts.entry(*i).or_default() += 1;
                        }
                        let mut cards: Vec<(Card, u32)> =
                            counts.iter().map(|(&i, &n)| Ok((card(i)?, n))).collect::<PyResult<_>>()?;
                        cards.sort_by_key(|(c, _)| c.card_id);
                        let filler =
                            fids.iter().zip(fw.iter()).map(|(&i, &w)| Ok((card(i)?, w))).collect::<PyResult<_>>()?;
                        entries.push(ArchEntry { counts, cards, log_prior: lp, filler });
                    }
                    let cls = k.extract::<i64>()?;
                    let mut prior = ArchPosterior::new(entries, alpha);
                    if let Some(obj) = spec.get_item("allowed_ids")? {
                        let ids: Vec<i64> = obj.extract()?;
                        let legal = ids.into_iter().map(card).collect::<PyResult<Vec<_>>>()?;
                        prior = prior.with_allowed_cards(cls, legal).map_err(PyValueError::new_err)?;
                    }
                    m.insert(cls, prior);
                }
                Belief::Arch(m)
            }
            other => return Err(PyValueError::new_err(format!("unknown belief {other}"))),
        });
        self.lines.invalidate();
        Ok(())
    }

    /// `alpha`: weight of the network on completed leaves (1 - alpha goes to
    /// the heuristic); beam levels inside a turn always use the heuristic.
    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (func, obs_buf, val_buf, win_value=1.0, alpha=1.0, *, obs_size=896))]
    fn set_evaluator(
        &mut self,
        func: Py<PyAny>,
        obs_buf: Py<PyArray1<u8>>,
        val_buf: Py<PyArray1<f32>>,
        win_value: f32,
        alpha: f32,
        obs_size: usize,
        py: Python<'_>,
    ) -> PyResult<()> {
        finite_params(&[("alpha", alpha), ("win_value", win_value)])?;
        if win_value <= 0. {
            return Err(PyValueError::new_err("win_value must be positive"));
        }
        let server = Arc::new(Server::value_only(py, func, obs_buf, val_buf, obs_size)?);
        self.clear_net_pruning();
        self.ev = Arc::new(NetEval::new(server.clone(), alpha, win_value, self.w.clone()));
        self.server = Some(server);
        Ok(())
    }

    /// Audit for lethal pruning: (lethal found without pruning, bound, enemy hp).
    #[pyo3(signature = (game, budget=20000))]
    fn lethal_check(&self, game: &Game, budget: usize) -> (bool, i64, i64) {
        let env = &game.env;
        let me = env.decision_player();
        let mut st = crate::search::plan::Stats::default();
        let found = crate::search::plan::find_lethal(env, me, budget, None, &mut st).is_some();
        let bound = self.cfg.burst.as_deref().map_or(i64::MAX, |b| crate::search::plan::lethal_bound(env, me, b));
        (found, bound, env.core.p(1 - me).health)
    }

    /// Network through a shared `NetServer`: completed leaves scored
    /// `alpha * net + (1 - alpha) * heuristic`; with `prior_k > 0` the root
    /// expands only the `prior_k` most likely first actions under the policy
    /// head. END_TURN stays eligible. The lethal search runs independently.
    /// `leaf_top` / `reply_leaf_top`: only the heuristic-best leaves per
    /// (world, first action) / per opponent-reply search go to the network
    /// (0 = all leaves).
    #[pyo3(signature = (server, alpha=1.0, prior_k=0, leaf_top=0, reply_leaf_top=0, win_value=1.0, step_prior_k=0, reply_prior_k=0, neural_beam=false))]
    #[allow(clippy::too_many_arguments)]
    fn set_net(
        &mut self,
        server: &NetServer,
        alpha: f32,
        prior_k: usize,
        leaf_top: usize,
        reply_leaf_top: usize,
        win_value: f32,
        step_prior_k: usize,
        reply_prior_k: usize,
        neural_beam: bool,
    ) -> PyResult<()> {
        finite_params(&[("alpha", alpha), ("win_value", win_value)])?;
        if win_value <= 0. {
            return Err(PyValueError::new_err("win_value must be positive"));
        }
        self.server = Some(server.inner.clone());
        self.ev =
            Arc::new(NetEval::new(server.inner.clone(), alpha, win_value, self.w.clone()).with_neural_beam(neural_beam));
        self.cfg.prior_k = prior_k;
        self.cfg.plan.leaf_top = leaf_top;
        self.cfg.reply_plan.leaf_top = reply_leaf_top;
        self.cfg.plan.step_prior_k = step_prior_k;
        self.cfg.reply_plan.step_prior_k = reply_prior_k;
        Ok(())
    }

    /// Weight of the opponent-reply value vs the own-turn leaf value (1.0 = original).
    #[getter]
    fn reply_weight(&self) -> f32 {
        self.cfg.reply_weight
    }
    #[setter]
    fn set_reply_weight(&mut self, w: f32) -> PyResult<()> {
        finite_params(&[("reply_weight", w)])?;
        self.cfg.reply_weight = w.clamp(0.0, 1.0);
        Ok(())
    }

    #[getter]
    fn prior_k(&self) -> usize {
        self.cfg.prior_k
    }
    #[setter]
    fn set_prior_k(&mut self, k: usize) {
        self.cfg.prior_k = k;
    }

    fn use_heuristic(&mut self) {
        self.server = None;
        self.clear_net_pruning();
        self.ev = Arc::new(Heuristic { w: self.w.clone() });
    }

    /// Heuristic tweaks (call before `set_net` / `set_evaluator`; resets the
    /// evaluator to the plain heuristic). `ephemeral`: body multiplier for
    /// units that destroy themselves at a turn end (1.0 = off); `hand_card` /
    /// `hand_power`: per-card hand value `hand_card + hand_power * power`
    /// (`hand_power` 0.0 = flat, the original).
    #[pyo3(signature = (ephemeral=None, hand_card=None, hand_power=None, hand_power_cap=None, evo_point=None, super_evo_point=None))]
    #[allow(clippy::too_many_arguments)]
    fn set_heuristic(
        &mut self,
        ephemeral: Option<f32>,
        hand_card: Option<f32>,
        hand_power: Option<f32>,
        hand_power_cap: Option<f32>,
        evo_point: Option<f32>,
        super_evo_point: Option<f32>,
    ) -> PyResult<()> {
        finite_params(&[
            ("ephemeral", ephemeral.unwrap_or_default()),
            ("hand_card", hand_card.unwrap_or_default()),
            ("hand_power", hand_power.unwrap_or_default()),
            ("hand_power_cap", hand_power_cap.unwrap_or_default()),
            ("evo_point", evo_point.unwrap_or_default()),
            ("super_evo_point", super_evo_point.unwrap_or_default()),
        ])?;
        if let Some(x) = evo_point {
            self.w.evo_point = x;
        }
        if let Some(x) = super_evo_point {
            self.w.super_evo_point = x;
        }
        if let Some(x) = ephemeral {
            self.w.ephemeral = x;
        }
        if let Some(x) = hand_card {
            self.w.hand_card = x;
        }
        if let Some(x) = hand_power {
            self.w.hand_power = x;
        }
        if let Some(x) = hand_power_cap {
            self.w.hand_power_cap = x;
        }
        self.use_heuristic();
        Ok(())
    }

    fn act(&mut self, game: &mut Game, py: Python<'_>) -> PyResult<u16> {
        if self.reuse {
            if let Some(a) = self.lines.take(&mut game.env) {
                self.memory.visit(&game.env);
                return Ok(a);
            }
        }
        let a = self.run(game, py)?;
        if self.reuse {
            // Only a line proven lethal in every world is replayed.
            let line: &[u16] = if a.all_lethal { &a.line } else { &[] };
            self.lines.store(&game.env, line, a.action);
        }
        Ok(a.action)
    }

    fn analyze<'py>(&mut self, game: &mut Game, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let a = self.run(game, py)?;
        analysis_dict(py, &a)
    }

    #[getter]
    fn threads(&self) -> usize {
        self.cfg.threads
    }
    #[setter]
    fn set_threads(&mut self, n: usize) {
        self.cfg.threads = n;
        self.cfg.pool = make_pool(n);
    }

    /// Card ids whose rules could add face damage; enables lethal pruning.
    fn set_burst_cards(&mut self, ids: Vec<i64>) {
        self.cfg.burst = Some(Arc::new(ids.into_iter().collect()));
    }

    /// Replay the chosen line while the game stays deterministic (default on).
    #[setter]
    fn set_reuse_lines(&mut self, on: bool) {
        if !on {
            self.lines.invalidate();
        }
        self.reuse = on;
        self.cfg.reuse_lines = on;
    }
    #[getter]
    fn reused(&self) -> u64 {
        self.lines.reused
    }
}

impl Teacher {
    fn clear_net_pruning(&mut self) {
        self.cfg.prior_k = 0;
        for plan in [&mut self.cfg.plan, &mut self.cfg.reply_plan] {
            plan.leaf_top = 0;
            plan.step_prior_k = 0;
        }
    }

    fn run(&mut self, game: &mut Game, py: Python<'_>) -> PyResult<Analysis> {
        let session = self.server.as_ref().map(|s| s.begin()).transpose()?;
        let seed = self.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ self.calls.wrapping_add(1);
        let cfg = &self.cfg;
        let belief = self.belief.clone();
        let ev = self.ev.clone();
        let env: &mut Env = &mut game.env;
        let visited = self.memory.visit(env);
        let out = py.allow_threads(|| analyze_with(env, cfg, &belief, ev.as_ref(), seed, &visited));
        if let Some(session) = session {
            session.finish()?;
        }
        if let Some(e) = out.error() {
            return Err(PyRuntimeError::new_err(e.to_string()));
        }
        self.calls = self.calls.wrapping_add(1);
        Ok(out)
    }
    pub(super) fn side(&self) -> Side {
        Side {
            cfg: TeacherCfg { threads: 1, pool: None, ..self.cfg.clone() },
            belief: self.belief.clone(),
            ev: self.ev.clone(),
        }
    }
}

/// A game batch can have one shared policy server as well as separate
/// value-only callbacks. Reserve each callback once, even for self-play.
pub(super) fn with_servers<R: Send>(
    py: Python<'_>,
    servers: &[Option<Arc<Server>>],
    work: impl FnOnce() -> R + Send,
) -> PyResult<R> {
    let mut shared = None;
    let mut direct = vec![];
    for (i, slot) in servers.iter().enumerate() {
        let Some(s) = slot else { continue };
        if servers[..i].iter().flatten().any(|prior| Arc::ptr_eq(prior, s)) {
            continue;
        }
        if !s.has_policy() {
            direct.push(s.begin()?);
        } else if shared.replace(s).is_some() {
            return Err(PyValueError::new_err("network teachers must share one NetServer"));
        }
    }
    let result = match shared {
        Some(s) => s.serve(py, work)?,
        None => py.allow_threads(work),
    };
    for session in direct {
        session.finish()?;
    }
    Ok(result)
}

pub(super) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Teacher>()?;
    m.add_class::<NetServer>()?;
    Ok(())
}
