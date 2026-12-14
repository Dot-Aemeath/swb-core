use super::{Game, PyObsV4Unknown};
use crate::batch::{Bufs, DeckPair, Layout, Pool, Slot, Step};
use crate::bundle;
use crate::env::{self, Env, ACTION_SIZE};
use crate::obs::{OBS_SIZE, OBS_V3_SIZE, ORACLE_OBS_SIZE};
use crate::obs_v4::{ObsV4Unknown, OBS_V4_SIZE, ORACLE_V4_SIZE};
use numpy::{PyArray1, PyArrayMethods, PyReadonlyArray1, PyReadwriteArray1};
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;

/// N independent games on a persistent worker pool (GIL released while
/// stepping). Finished games auto-reset with `seed += N`.
#[pyclass(module = "swb_core")]
pub struct BatchEnv {
    pool: Pool,
}

type ResetOutputs<'py> = (Bound<'py, PyArray1<u8>>, Bound<'py, PyArray1<u8>>);
type StepOutputs<'py> = (
    Bound<'py, PyArray1<u8>>,
    Bound<'py, PyArray1<u8>>,
    Bound<'py, PyArray1<f32>>,
    Bound<'py, PyArray1<u8>>,
    Bound<'py, PyArray1<u8>>,
);

fn v4_overlay(unknown: Option<PyObsV4Unknown>, format_id: u8) -> Option<ObsV4Unknown> {
    unknown.map(|mut u| {
        if u.inner.format_id == 0 {
            u.inner.format_id = format_id;
        }
        u.inner
    })
}

fn batch_error(e: String) -> PyErr {
    if e == Pool::POISONED {
        PyRuntimeError::new_err(e)
    } else {
        PyValueError::new_err(e)
    }
}

#[pymethods]
impl BatchEnv {
    #[new]
    #[pyo3(signature = (pairs, seeds, threads=8))]
    fn new(pairs: Vec<DeckPair>, seeds: Vec<u64>, threads: usize) -> PyResult<Self> {
        if !bundle::is_loaded() {
            return Err(PyRuntimeError::new_err("call swb_core.load_bundle(path) first"));
        }
        if pairs.len() != seeds.len() {
            return Err(PyValueError::new_err("pairs and seeds must have equal length"));
        }
        let mut slots = Vec::with_capacity(pairs.len());
        for ((a, ca, b, cb), seed) in pairs.into_iter().zip(seeds) {
            let da = env::validate_constructed_deck(&a, ca).map_err(batch_error)?;
            let db = env::validate_constructed_deck(&b, cb).map_err(batch_error)?;
            slots.push(Slot::new(Env::new(da, ca, db, cb, seed), seed));
        }
        Ok(BatchEnv { pool: Pool::try_new(slots, threads).map_err(PyRuntimeError::new_err)? })
    }

    fn __len__(&self) -> usize {
        self.pool.len()
    }

    #[getter]
    fn threads(&self) -> usize {
        self.pool.threads()
    }

    #[getter]
    fn obs_size(&self) -> usize {
        OBS_SIZE
    }

    #[getter]
    fn obs_v3_size(&self) -> usize {
        OBS_V3_SIZE
    }

    #[getter]
    fn oracle_obs_size(&self) -> usize {
        ORACLE_OBS_SIZE
    }

    #[getter]
    fn obs_v4_size(&self) -> usize {
        OBS_V4_SIZE
    }

    #[getter]
    fn oracle_v4_size(&self) -> usize {
        ORACLE_V4_SIZE
    }

    /// Reset every game into caller buffers (obs uint8 [N*OBS], mask uint8 [N*112]).
    fn reset_into(
        &self,
        py: Python<'_>,
        mut obs: PyReadwriteArray1<'_, u8>,
        mut mask: PyReadwriteArray1<'_, u8>,
    ) -> PyResult<()> {
        let n = self.pool.len();
        let o = obs.as_slice_mut()?;
        let m = mask.as_slice_mut()?;
        let b = Bufs { layout: Layout::V2, obs: o, oracle: None, mask: m, players: None };
        py.allow_threads(|| self.pool.reset(0..n, b)).map_err(batch_error)
    }

    /// Reset slice `[start..end)` into caller buffers with obs_v3 (1024 B),
    /// oracle_obs (256 B), mask (112 B), and decision_player (1 B).
    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (obs_v3, oracle, mask, decision_player, start=0, end=None, anti_loop=true))]
    fn reset_rl_into(
        &self,
        py: Python<'_>,
        mut obs_v3: PyReadwriteArray1<'_, u8>,
        mut oracle: PyReadwriteArray1<'_, u8>,
        mut mask: PyReadwriteArray1<'_, u8>,
        mut decision_player: PyReadwriteArray1<'_, u8>,
        start: usize,
        end: Option<usize>,
        anti_loop: bool,
    ) -> PyResult<()> {
        let end = end.unwrap_or(self.pool.len());
        let o = obs_v3.as_slice_mut()?;
        let or = oracle.as_slice_mut()?;
        let m = mask.as_slice_mut()?;
        let p = decision_player.as_slice_mut()?;
        let b = Bufs { layout: Layout { anti_loop, ..Layout::V3 }, obs: o, oracle: Some(or), mask: m, players: Some(p) };
        py.allow_threads(|| self.pool.reset(start..end, b)).map_err(batch_error)
    }

    /// Reset slice `[start..end)` into caller buffers with `obs_v4` (1792 B),
    /// `oracle_v4` (256 B, `top_deck` disabled), `mask` (112 B), and `decision_player` (1 B).
    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (obs_v4, oracle_v4, mask, decision_player, start=0, end=None, anti_loop=true, format_id=0, unknown=None))]
    fn reset_rl_v4_into(
        &self,
        py: Python<'_>,
        mut obs_v4: PyReadwriteArray1<'_, u8>,
        mut oracle_v4: PyReadwriteArray1<'_, u8>,
        mut mask: PyReadwriteArray1<'_, u8>,
        mut decision_player: PyReadwriteArray1<'_, u8>,
        start: usize,
        end: Option<usize>,
        anti_loop: bool,
        format_id: u8,
        unknown: Option<PyObsV4Unknown>,
    ) -> PyResult<()> {
        let end = end.unwrap_or(self.pool.len());
        let o = obs_v4.as_slice_mut()?;
        let or = oracle_v4.as_slice_mut()?;
        let m = mask.as_slice_mut()?;
        let p = decision_player.as_slice_mut()?;
        let overlay = v4_overlay(unknown, format_id);
        let b = Bufs {
            layout: Layout { anti_loop, v4_unknown: overlay.as_ref(), format_id, ..Layout::V4 },
            obs: o,
            oracle: Some(or),
            mask: m,
            players: Some(p),
        };
        py.allow_threads(|| self.pool.reset(start..end, b)).map_err(batch_error)
    }

    /// Allocating convenience wrapper: returns (obs, mask).
    fn reset<'py>(&self, py: Python<'py>) -> PyResult<ResetOutputs<'py>> {
        let n = self.pool.len();
        let obs = PyArray1::<u8>::zeros(py, n * OBS_SIZE, false);
        let mask = PyArray1::<u8>::zeros(py, n * ACTION_SIZE, false);
        self.reset_into(py, obs.readwrite(), mask.readwrite())?;
        Ok((obs, mask))
    }

    /// Zero-allocation step: reads `actions` (int64 [N]) and writes obs
    /// (uint8 [N*OBS]), mask (uint8 [N*112]), reward (f32 [N]), done (u8 [N])
    /// and decision player (u8 [N]) in place.
    #[allow(clippy::too_many_arguments)]
    fn step_into(
        &self,
        py: Python<'_>,
        actions: PyReadonlyArray1<'_, i64>,
        mut obs: PyReadwriteArray1<'_, u8>,
        mut mask: PyReadwriteArray1<'_, u8>,
        mut reward: PyReadwriteArray1<'_, f32>,
        mut done: PyReadwriteArray1<'_, u8>,
        mut decision_player: PyReadwriteArray1<'_, u8>,
    ) -> PyResult<()> {
        let n = self.pool.len();
        let a = actions.as_slice()?;
        let o = obs.as_slice_mut()?;
        let m = mask.as_slice_mut()?;
        let r = reward.as_slice_mut()?;
        let d = done.as_slice_mut()?;
        let p = decision_player.as_slice_mut()?;
        let b = Bufs { layout: Layout::V2, obs: o, oracle: None, mask: m, players: Some(p) };
        py.allow_threads(|| self.pool.step(0..n, b, Step { actions: a, reward: r, done: d })).map_err(batch_error)
    }

    /// High-throughput RL step over slice `[start..end)`: writes obs_v3 (1024 B),
    /// oracle_obs (256 B), anti-loop mask (112 B), reward, done, and decision_player.
    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (actions, obs_v3, oracle, mask, reward, done, decision_player, start=0, end=None, anti_loop=true))]
    fn step_rl_into(
        &self,
        py: Python<'_>,
        actions: PyReadonlyArray1<'_, i64>,
        mut obs_v3: PyReadwriteArray1<'_, u8>,
        mut oracle: PyReadwriteArray1<'_, u8>,
        mut mask: PyReadwriteArray1<'_, u8>,
        mut reward: PyReadwriteArray1<'_, f32>,
        mut done: PyReadwriteArray1<'_, u8>,
        mut decision_player: PyReadwriteArray1<'_, u8>,
        start: usize,
        end: Option<usize>,
        anti_loop: bool,
    ) -> PyResult<()> {
        let end = end.unwrap_or(self.pool.len());
        let a = actions.as_slice()?;
        let o = obs_v3.as_slice_mut()?;
        let or = oracle.as_slice_mut()?;
        let m = mask.as_slice_mut()?;
        let r = reward.as_slice_mut()?;
        let d = done.as_slice_mut()?;
        let p = decision_player.as_slice_mut()?;
        let b = Bufs { layout: Layout { anti_loop, ..Layout::V3 }, obs: o, oracle: Some(or), mask: m, players: Some(p) };
        py.allow_threads(|| self.pool.step(start..end, b, Step { actions: a, reward: r, done: d })).map_err(batch_error)
    }

    /// High-throughput RL step over slice `[start..end)`: writes `obs_v4` (1792 B),
    /// `oracle_v4` (256 B, `top_deck` disabled), anti-loop `mask` (112 B),
    /// `reward`, `done`, and `decision_player`.
    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (actions, obs_v4, oracle_v4, mask, reward, done, decision_player, start=0, end=None, anti_loop=true, format_id=0, unknown=None))]
    fn step_rl_v4_into(
        &self,
        py: Python<'_>,
        actions: PyReadonlyArray1<'_, i64>,
        mut obs_v4: PyReadwriteArray1<'_, u8>,
        mut oracle_v4: PyReadwriteArray1<'_, u8>,
        mut mask: PyReadwriteArray1<'_, u8>,
        mut reward: PyReadwriteArray1<'_, f32>,
        mut done: PyReadwriteArray1<'_, u8>,
        mut decision_player: PyReadwriteArray1<'_, u8>,
        start: usize,
        end: Option<usize>,
        anti_loop: bool,
        format_id: u8,
        unknown: Option<PyObsV4Unknown>,
    ) -> PyResult<()> {
        let end = end.unwrap_or(self.pool.len());
        let a = actions.as_slice()?;
        let o = obs_v4.as_slice_mut()?;
        let or = oracle_v4.as_slice_mut()?;
        let m = mask.as_slice_mut()?;
        let r = reward.as_slice_mut()?;
        let d = done.as_slice_mut()?;
        let p = decision_player.as_slice_mut()?;
        let overlay = v4_overlay(unknown, format_id);
        let b = Bufs {
            layout: Layout { anti_loop, v4_unknown: overlay.as_ref(), format_id, ..Layout::V4 },
            obs: o,
            oracle: Some(or),
            mask: m,
            players: Some(p),
        };
        py.allow_threads(|| self.pool.step(start..end, b, Step { actions: a, reward: r, done: d })).map_err(batch_error)
    }

    /// Hot-swap decks and seeds for selected slots without recreating the worker pool.
    /// Validates the entire batch (indices, duplicates, constructed decks) before mutating any slot.
    fn reconfigure_slots(&self, indices: Vec<usize>, pairs: Vec<DeckPair>, seeds: Vec<u64>) -> PyResult<()> {
        self.pool.reconfigure_slots(&indices, &pairs, &seeds).map_err(batch_error)
    }

    /// Allocating convenience wrapper over `step_into`.
    fn step<'py>(&self, py: Python<'py>, actions: PyReadonlyArray1<'py, i64>) -> PyResult<StepOutputs<'py>> {
        let n = self.pool.len();
        let obs = PyArray1::<u8>::zeros(py, n * OBS_SIZE, false);
        let mask = PyArray1::<u8>::zeros(py, n * ACTION_SIZE, false);
        let rew = PyArray1::<f32>::zeros(py, n, false);
        let done = PyArray1::<u8>::zeros(py, n, false);
        let dp = PyArray1::<u8>::zeros(py, n, false);
        self.step_into(py, actions, obs.readwrite(), mask.readwrite(), rew.readwrite(), done.readwrite(), dp.readwrite())?;
        Ok((obs, mask, rew, done, dp))
    }

    /// Per-game error code of the last call (0 ok, 1 illegal, 2 unsupported, 3 other).
    fn errors(&self) -> PyResult<Vec<u8>> {
        let mut v = Vec::with_capacity(self.pool.len());
        self.pool.each_slot(|s| v.push(s.error)).map_err(PyRuntimeError::new_err)?;
        Ok(v)
    }

    /// Per-slot truncation flag for the last step, before auto-reset.
    fn truncations(&self) -> PyResult<Vec<bool>> {
        let mut v = Vec::with_capacity(self.pool.len());
        self.pool.each_slot(|s| v.push(s.last_truncated)).map_err(PyRuntimeError::new_err)?;
        Ok(v)
    }

    /// Turn reached by the last terminal step of each slot. Automatic
    /// reset has already started a new game when the caller reads obs.
    /// Nonterminal steps, truncation and illegal commands return None.
    fn terminal_turns(&self) -> PyResult<Vec<Option<i64>>> {
        let mut v = Vec::with_capacity(self.pool.len());
        self.pool.each_slot(|s| v.push(s.terminal_turn)).map_err(PyRuntimeError::new_err)?;
        Ok(v)
    }

    fn episodes(&self) -> PyResult<Vec<u64>> {
        let mut v = Vec::with_capacity(self.pool.len());
        self.pool.each_slot(|s| v.push(s.episodes)).map_err(PyRuntimeError::new_err)?;
        Ok(v)
    }

    /// Copy of game `i` (memcpy-level clone) for search or inspection.
    fn game(&self, i: usize) -> PyResult<Game> {
        let slot = self
            .pool
            .with_slot(i, |s| (!s.is_quarantined()).then(|| Game { env: s.env.clone() }))
            .map_err(PyRuntimeError::new_err)?
            .ok_or_else(|| PyValueError::new_err("index out of range"))?;
        slot.ok_or_else(|| PyRuntimeError::new_err("Batch row requires reset"))
    }
}
