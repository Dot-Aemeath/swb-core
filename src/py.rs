//! Python entry point and stable module-level exports.
mod batch;
mod game;
mod live;
mod m1;
mod server;
mod teacher;

use crate::bundle;
use crate::engine::EngineError;
use crate::env::{self, ACTION_SIZE};
use crate::obs::{self, OBS_SIZE, OBS_V3_SIZE, ORACLE_OBS_SIZE};
use crate::obs_v4::{self, OBS_V4_SIZE, ORACLE_V4_SIZE, V4_VOCAB_MAX_ROWS};
use batch::BatchEnv;
use game::{Game, PyObsV4Unknown};
use pyo3::exceptions::{PyNotImplementedError, PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use teacher::{with_servers, Teacher};

type GameTuple = (Vec<i64>, i64, Vec<i64>, i64, u64, i64);
fn require_bundle() -> PyResult<()> {
    if crate::bundle::is_loaded() {
        Ok(())
    } else {
        Err(PyRuntimeError::new_err("call swb_core.load_bundle(path) first"))
    }
}
fn to_py(e: EngineError) -> PyErr {
    match e {
        EngineError::Illegal(s) => PyValueError::new_err(format!("IllegalCommand: {s}")),
        EngineError::Unsupported(s) => PyNotImplementedError::new_err(format!("Unsupported: {s}")),
        EngineError::Loop(s) => PyRuntimeError::new_err(format!("ResolutionLoopError: {s}")),
        EngineError::Internal(s) => PyRuntimeError::new_err(format!("Internal: {s}")),
    }
}

#[pyfunction]
fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Observation layout version (see `src/obs.rs`).
#[pyfunction]
fn obs_version() -> u8 {
    obs::OBS_VERSION
}

#[pyfunction]
fn load_bundle(path: &str) -> PyResult<(usize, usize, String)> {
    env::install_quiet_panic_hook();
    let b = bundle::load_bundle(path).map_err(PyValueError::new_err)?;
    Ok((b.cards.len(), b.rules.len(), b.rules_sha256.clone()))
}

#[pyfunction]
fn loaded_bundle_sha256() -> PyResult<String> {
    require_bundle()?;
    Ok(bundle::bundle().source_sha256.clone())
}

#[pyfunction]
fn action_size() -> usize {
    ACTION_SIZE
}

/// Canonical JSON schema describing `obs_v4` (1792 B) and `oracle_v4` (256 B).
#[pyfunction]
fn obs_v4_schema_json() -> String {
    obs_v4::obs_v4_schema_json()
}

/// FIPS 180-4 SHA-256 hex digest of `obs_v4_schema_json()`.
#[pyfunction]
fn obs_v4_schema_sha256() -> String {
    obs_v4::obs_v4_schema_sha256()
}

/// Prefix-compatible append-only `obs_v4` vocabulary table (`token -> card_id`) JSON.
#[pyfunction]
fn obs_v4_vocab_json() -> PyResult<String> {
    require_bundle()?;
    obs_v4::obs_v4_vocab_json().map_err(to_py)
}

#[pymodule]
fn swb_core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(version, m)?)?;
    m.add_function(wrap_pyfunction!(obs_version, m)?)?;
    m.add_function(wrap_pyfunction!(load_bundle, m)?)?;
    m.add_function(wrap_pyfunction!(loaded_bundle_sha256, m)?)?;
    m.add_function(wrap_pyfunction!(action_size, m)?)?;
    m.add_function(wrap_pyfunction!(obs_v4_schema_json, m)?)?;
    m.add_function(wrap_pyfunction!(obs_v4_schema_sha256, m)?)?;
    m.add_function(wrap_pyfunction!(obs_v4_vocab_json, m)?)?;
    m.add_class::<Game>()?;
    m.add_class::<BatchEnv>()?;
    m.add_class::<PyObsV4Unknown>()?;
    m.add("OBS_SIZE", OBS_SIZE)?;
    m.add("OBS_V3_SIZE", OBS_V3_SIZE)?;
    m.add("ORACLE_OBS_SIZE", ORACLE_OBS_SIZE)?;
    m.add("OBS_V4_SIZE", OBS_V4_SIZE)?;
    m.add("ORACLE_V4_SIZE", ORACLE_V4_SIZE)?;
    m.add("V4_VOCAB_MAX_ROWS", V4_VOCAB_MAX_ROWS)?;
    m.add("OBS_VERSION", obs::OBS_VERSION)?;
    m.add("OBS_V3_VERSION", obs::OBS_V3_VERSION)?;
    m.add("OBS_V4_VERSION", obs_v4::OBS_V4_VERSION)?;
    // Consumers of legacy snapshots must filter inferred reveals and concealed burns.
    m.add("PUBLIC_LIVE_VERSION", 1)?;
    m.add("SPELLBOOST_RECIPIENT_VERSION", 1)?;
    m.add("ATTACK_LIMIT_VERSION", 1)?;
    m.add("EXTRA_PP_FLAGS_VERSION", 1)?;
    m.add("PLAYED_COSTS_VERSION", 1)?;
    m.add("ENTRY_PROGRESS_VERSION", 1)?;
    m.add("ARCH_FORMAT_VERSION", 1)?;
    m.add("ACTION_SIZE", ACTION_SIZE)?;
    teacher::register(m)?;
    live::register(m)?;
    m1::register(m)?;
    Ok(())
}
