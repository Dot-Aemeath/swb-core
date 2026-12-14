use super::to_py;
use crate::bundle;
use crate::env::{self, Env, ACTION_SIZE};
use crate::fingerprint::replay_fingerprint;
use crate::obs::{self, OBS_SIZE, OBS_V3_SIZE, ORACLE_OBS_SIZE};
use crate::obs_v4::{self, ObsV4Unknown, OBS_V4_SIZE, ORACLE_V4_SIZE};
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyBytes;

fn check_seat(seat: i64, name: &str) -> PyResult<i64> {
    if seat == 0 || seat == 1 {
        Ok(seat)
    } else {
        Err(PyValueError::new_err(format!("{name} must be 0 or 1, got {seat}")))
    }
}

/// Python-facing Sim-to-Real `obs_v4` uncertainty mask & format overlay.
#[pyclass(name = "ObsV4Unknown", module = "swb_core")]
#[derive(Clone, Default)]
pub struct PyObsV4Unknown {
    pub(crate) inner: ObsV4Unknown,
}

#[pymethods]
impl PyObsV4Unknown {
    #[new]
    #[pyo3(signature = (format_id=0, global_unknown=0))]
    fn new(format_id: u8, global_unknown: u8) -> Self {
        PyObsV4Unknown { inner: ObsV4Unknown { format_id, global_unknown, ..Default::default() } }
    }

    #[getter]
    fn format_id(&self) -> u8 {
        self.inner.format_id
    }
    #[setter]
    fn set_format_id(&mut self, v: u8) {
        self.inner.format_id = v;
    }

    #[getter]
    fn global_unknown(&self) -> u8 {
        self.inner.global_unknown
    }
    #[setter]
    fn set_global_unknown(&mut self, v: u8) {
        self.inner.global_unknown = v;
    }

    #[getter]
    fn hand_unknown(&self) -> Vec<u8> {
        self.inner.hand_unknown.to_vec()
    }
    #[setter]
    fn set_hand_unknown(&mut self, v: Vec<u8>) -> PyResult<()> {
        if v.len() != obs_v4::V4_HAND_SLOTS {
            return Err(PyValueError::new_err(format!("hand_unknown must have length {}", obs_v4::V4_HAND_SLOTS)));
        }
        self.inner.hand_unknown.copy_from_slice(&v);
        Ok(())
    }

    #[getter]
    fn board_unknown(&self) -> Vec<u8> {
        self.inner.board_unknown.to_vec()
    }
    #[setter]
    fn set_board_unknown(&mut self, v: Vec<u8>) -> PyResult<()> {
        if v.len() != obs_v4::V4_BOARD_SLOTS {
            return Err(PyValueError::new_err(format!("board_unknown must have length {}", obs_v4::V4_BOARD_SLOTS)));
        }
        self.inner.board_unknown.copy_from_slice(&v);
        Ok(())
    }

    #[getter]
    fn action_unknown(&self) -> Vec<u8> {
        self.inner.action_unknown.to_vec()
    }
    #[setter]
    fn set_action_unknown(&mut self, v: Vec<u8>) -> PyResult<()> {
        if v.len() != obs_v4::V4_ACTIONS_SLOTS {
            return Err(PyValueError::new_err(format!("action_unknown must have length {}", obs_v4::V4_ACTIONS_SLOTS)));
        }
        self.inner.action_unknown.copy_from_slice(&v);
        Ok(())
    }

    #[getter]
    fn emblem_unknown(&self) -> Vec<u8> {
        self.inner.emblem_unknown.to_vec()
    }
    #[setter]
    fn set_emblem_unknown(&mut self, v: Vec<u8>) -> PyResult<()> {
        if v.len() != obs_v4::V4_EMBLEM_SLOTS {
            return Err(PyValueError::new_err(format!("emblem_unknown must have length {}", obs_v4::V4_EMBLEM_SLOTS)));
        }
        self.inner.emblem_unknown.copy_from_slice(&v);
        Ok(())
    }

    #[getter]
    fn faith_unknown(&self) -> Vec<u8> {
        self.inner.faith_unknown.to_vec()
    }
    #[setter]
    fn set_faith_unknown(&mut self, v: Vec<u8>) -> PyResult<()> {
        if v.len() != obs_v4::V4_FAITH_SLOTS {
            return Err(PyValueError::new_err(format!("faith_unknown must have length {}", obs_v4::V4_FAITH_SLOTS)));
        }
        self.inner.faith_unknown.copy_from_slice(&v);
        Ok(())
    }
}

#[pyclass(module = "swb_core")]
#[derive(Clone)]
pub struct Game {
    pub(crate) env: Env,
}

#[pymethods]
impl Game {
    #[new]
    fn new(deck_a: Vec<i64>, class_a: i64, deck_b: Vec<i64>, class_b: i64, seed: u64) -> PyResult<Self> {
        if !bundle::is_loaded() {
            return Err(PyRuntimeError::new_err("call swb_core.load_bundle(path) first"));
        }
        let a = env::validate_constructed_deck(&deck_a, class_a).map_err(PyValueError::new_err)?;
        let b = env::validate_constructed_deck(&deck_b, class_b).map_err(PyValueError::new_err)?;
        Ok(Game { env: Env::new(a, class_a, b, class_b, seed) })
    }

    /// Construct a Game with arbitrary card lists (bypasses constructed deck rules;
    /// intended for local scenario tests and debugging).
    #[staticmethod]
    fn from_custom_decks(deck_a: Vec<i64>, class_a: i64, deck_b: Vec<i64>, class_b: i64, seed: u64) -> PyResult<Self> {
        if !bundle::is_loaded() {
            return Err(PyRuntimeError::new_err("call swb_core.load_bundle(path) first"));
        }
        let a = env::deck_from_ids(&deck_a).map_err(PyValueError::new_err)?;
        let b = env::deck_from_ids(&deck_b).map_err(PyValueError::new_err)?;
        Ok(Game { env: Env::new(a, class_a, b, class_b, seed) })
    }

    fn reset(&mut self, seed: u64) -> PyResult<()> {
        self.env.reset(seed).map_err(to_py)
    }

    /// Returns (reward, terminated, truncated).
    fn step(&mut self, action: usize) -> PyResult<(f32, bool, bool)> {
        let r = self.env.step(action).map_err(to_py)?;
        Ok((r.reward, r.terminated, r.truncated))
    }

    /// True if the acting player has reserved but not paid Extra PP.
    fn can_cancel_extra_pp(&self) -> bool {
        self.env.can_cancel_extra_pp()
    }

    /// Undo a reservation for replay. This is outside action-112-v2.
    fn cancel_extra_pp(&mut self) -> PyResult<()> {
        self.env.cancel_extra_pp().map_err(to_py)
    }

    fn mask<'py>(&mut self, py: Python<'py>) -> PyResult<Bound<'py, PyBytes>> {
        let m = self.env.action_mask().map_err(to_py)?;
        let bytes: Vec<u8> = m.iter().map(|&b| b as u8).collect();
        Ok(PyBytes::new(py, &bytes))
    }

    fn legal_actions(&mut self) -> PyResult<Vec<usize>> {
        let m = self.env.action_mask().map_err(to_py)?;
        Ok((0..ACTION_SIZE).filter(|&i| m[i]).collect())
    }

    /// Privileged deterministic replay check. Includes both players' private zones.
    fn fingerprint(&self) -> String {
        replay_fingerprint(&self.env).to_string()
    }

    fn clone_game(&self) -> Game {
        self.clone()
    }

    #[getter]
    fn turn(&self) -> i64 {
        self.env.core.turn()
    }
    #[getter]
    fn terminated(&self) -> bool {
        self.env.core.terminated()
    }
    #[getter]
    fn truncated(&self) -> bool {
        self.env.truncated
    }
    #[getter]
    fn winner(&self) -> Option<i64> {
        self.env.core.state.winner()
    }
    #[getter]
    fn decision_player(&self) -> i64 {
        self.env.decision_player()
    }
    #[getter]
    fn agent_steps(&self) -> i64 {
        self.env.agent_steps
    }
    #[getter]
    fn ensure_fixes(&self) -> u64 {
        self.env.core.ensure_fixes
    }

    /// Enable or disable structured event recording on this Game (off by default).
    fn set_record_events(&mut self, enabled: bool) {
        self.env.core.record_events = enabled;
        if !enabled {
            self.env.core.recorded_events.clear();
        }
    }

    /// Drain recorded events since the last drain as a JSON array string.
    fn drain_events(&mut self) -> PyResult<String> {
        let events = &mut self.env.core.recorded_events;
        let json = serde_json::to_string(&events).map_err(|e| PyRuntimeError::new_err(e.to_string()))?;
        events.clear();
        Ok(json)
    }

    /// uint8 observation from `perspective` (default: decision player).
    #[pyo3(signature = (perspective=None))]
    fn observation<'py>(&self, py: Python<'py>, perspective: Option<i64>) -> PyResult<Bound<'py, PyBytes>> {
        let p = check_seat(perspective.unwrap_or(self.env.decision_player()), "perspective")?;
        let mut buf = vec![0u8; OBS_SIZE];
        obs::encode_with_page(&self.env.core, p, self.env.graveyard_page, &mut buf).map_err(to_py)?;
        Ok(PyBytes::new(py, &buf))
    }

    /// uint8 obs_v3 (1024 B) from `perspective` (default: decision player).
    #[pyo3(signature = (perspective=None))]
    fn observation_v3<'py>(&self, py: Python<'py>, perspective: Option<i64>) -> PyResult<Bound<'py, PyBytes>> {
        let p = check_seat(perspective.unwrap_or(self.env.decision_player()), "perspective")?;
        let mut buf = vec![0u8; OBS_V3_SIZE];
        obs::encode_v3_with_page(&self.env.core, p, self.env.graveyard_page, &mut buf).map_err(to_py)?;
        Ok(PyBytes::new(py, &buf))
    }

    /// uint8 privileged training-only oracle observation (256 B).
    #[pyo3(signature = (perspective=None))]
    fn observation_oracle<'py>(&self, py: Python<'py>, perspective: Option<i64>) -> PyResult<Bound<'py, PyBytes>> {
        let p = check_seat(perspective.unwrap_or(self.env.decision_player()), "perspective")?;
        let mut buf = vec![0u8; ORACLE_OBS_SIZE];
        obs::encode_oracle(&self.env.core, p, &mut buf).map_err(to_py)?;
        Ok(PyBytes::new(py, &buf))
    }

    /// Attach or clear a Sim-to-Real `ObsV4Unknown` mask on this `Game`.
    #[pyo3(signature = (unknown=None))]
    fn set_obs_v4_unknown(&mut self, unknown: Option<PyObsV4Unknown>) {
        self.env.v4_unknown = unknown.map(|u| u.inner);
    }

    /// uint8 contract-checked `obs_v4` (1792 B) from `perspective` (default: decision player).
    #[pyo3(signature = (perspective=None, unknown=None))]
    fn observation_v4<'py>(
        &mut self,
        py: Python<'py>,
        perspective: Option<i64>,
        unknown: Option<PyObsV4Unknown>,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let p = check_seat(perspective.unwrap_or(self.env.decision_player()), "perspective")?;
        let mut buf = vec![0u8; OBS_V4_SIZE];
        let unk = unknown.map(|u| u.inner).or_else(|| self.env.v4_unknown.clone()).unwrap_or_default();
        obs_v4::encode_v4_with_unknown(&mut self.env, p, &unk, &mut buf).map_err(to_py)?;
        Ok(PyBytes::new(py, &buf))
    }

    /// uint8 privileged training-only `oracle_v4` (256 B). `include_top_deck` is disabled by default.
    #[pyo3(signature = (perspective=None, include_top_deck=false))]
    fn observation_oracle_v4<'py>(
        &self,
        py: Python<'py>,
        perspective: Option<i64>,
        include_top_deck: bool,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let p = check_seat(perspective.unwrap_or(self.env.decision_player()), "perspective")?;
        let mut buf = vec![0u8; ORACLE_V4_SIZE];
        obs_v4::encode_oracle_v4(&self.env.core, p, include_top_deck, &mut buf).map_err(to_py)?;
        Ok(PyBytes::new(py, &buf))
    }
}
