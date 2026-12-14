use super::{require_bundle, with_servers, Game, GameTuple, Teacher};
use crate::search::arena::{new_env, play_many, GameSpec};
use crate::search::scenario::{build, ScenarioSpec};
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyDict;

/// New game with an explicit first player (`ShadowverseEnv(starting_player=...)`).
/// Decks must be legal constructed decks; positions with arbitrary cards go
/// through `scenario` / `live_position`.
#[pyfunction]
fn new_game(deck_a: Vec<i64>, class_a: i64, deck_b: Vec<i64>, class_b: i64, seed: u64, first: i64) -> PyResult<Game> {
    require_bundle()?;
    let spec = GameSpec { deck_a, class_a, deck_b, class_b, seed, first };
    Ok(Game { env: new_env(&spec).map_err(PyValueError::new_err)? })
}

/// Probe position from a JSON spec (see `search::scenario`).
#[pyfunction]
fn scenario(spec_json: &str) -> PyResult<Game> {
    require_bundle()?;
    let spec: ScenarioSpec = serde_json::from_str(spec_json).map_err(|e| PyValueError::new_err(e.to_string()))?;
    Ok(Game { env: build(&spec).map_err(PyValueError::new_err)? })
}

/// Live position from a JSON `LiveSpec` (see `search::live`).
#[pyfunction]
fn live_position(spec_json: &str) -> PyResult<Game> {
    require_bundle()?;
    let spec: crate::search::live::LiveSpec =
        serde_json::from_str(spec_json).map_err(|e| PyValueError::new_err(e.to_string()))?;
    Ok(Game { env: crate::search::live::build(&spec).map_err(PyValueError::new_err)? })
}

/// What `viewer` sees of `game`, as `LiveSpec` JSON (simulation checks).
#[pyfunction]
#[pyo3(signature = (game, viewer, seed=0))]
fn live_view(game: &Game, viewer: i64, seed: u64) -> PyResult<String> {
    if viewer != 0 && viewer != 1 {
        return Err(PyValueError::new_err(format!("viewer must be 0 or 1, got {viewer}")));
    }
    let spec = crate::search::live::view(&game.env, viewer, seed).map_err(|e| PyRuntimeError::new_err(e.to_string()))?;
    serde_json::to_string(&spec).map_err(|e| PyRuntimeError::new_err(e.to_string()))
}

/// JSON description of `action` for the acting player of `game`.
#[pyfunction]
fn describe_action(game: &mut Game, action: usize) -> String {
    crate::search::live::describe(&mut game.env, action).to_string()
}

/// Paired games between two teachers, seat 0 = `a`. Each spec is
/// (deck_a, class_a, deck_b, class_b, seed, first). Runs on `threads` OS
/// threads, one game per thread, GIL released.
#[pyfunction]
fn play_match<'py>(
    py: Python<'py>,
    specs: Vec<GameTuple>,
    a: &Teacher,
    b: &Teacher,
    threads: usize,
) -> PyResult<Vec<Bound<'py, PyDict>>> {
    require_bundle()?;
    let specs: Vec<GameSpec> = specs
        .into_iter()
        .map(|(deck_a, class_a, deck_b, class_b, seed, first)| GameSpec { deck_a, class_a, deck_b, class_b, seed, first })
        .collect();
    let (sa, sb) = (a.side(), b.side());
    let results = with_servers(py, &[a.server.clone(), b.server.clone()], || play_many(&specs, [&sa, &sb], threads))?;
    results
        .iter()
        .map(|r| {
            let d = PyDict::new(py);
            d.set_item("winner", r.winner)?;
            d.set_item("truncated", r.truncated)?;
            d.set_item("turns", r.turns)?;
            d.set_item("decisions", r.decisions.to_vec())?;
            d.set_item("think_us", r.think_us.to_vec())?;
            d.set_item("lethal_worlds", r.lethal_worlds.to_vec())?;
            d.set_item("reused", r.reused.to_vec())?;
            d.set_item("error", r.error.clone())?;
            Ok(d)
        })
        .collect()
}

/// Readable position summary (for probes and debugging, not for training).
#[pyfunction]
fn summary<'py>(py: Python<'py>, game: &Game) -> PyResult<Bound<'py, PyDict>> {
    use crate::state::BoardCard;
    let e = &game.env.core;
    let st = &e.state;
    let d = PyDict::new(py);
    d.set_item("turn", st.turn())?;
    d.set_item("active", st.active_player())?;
    d.set_item("decision_player", game.env.decision_player())?;
    d.set_item("winner", st.winner())?;
    d.set_item("terminated", e.terminated())?;
    let mut players = vec![];
    for p in &st.players {
        let pd = PyDict::new(py);
        pd.set_item("hp", p.health)?;
        pd.set_item("pp", p.mana)?;
        pd.set_item("max_pp", p.max_mana)?;
        pd.set_item("evo", p.evolution_points)?;
        pd.set_item("super_evo", p.super_evolution_points)?;
        pd.set_item("deck", p.deck.len())?;
        pd.set_item("hand", p.hand.iter().map(|c| c.definition.card_id).collect::<Vec<_>>())?;
        let mut board = vec![];
        for b in &p.board {
            let bd = PyDict::new(py);
            match b {
                BoardCard::Unit(u) => {
                    bd.set_item("kind", "unit")?;
                    bd.set_item("card", u.definition.card_id)?;
                    bd.set_item("atk", u.attack)?;
                    bd.set_item("hp", u.health)?;
                    bd.set_item("kw", u.effective_keywords())?;
                    bd.set_item("evolved", u.evolved)?;
                    bd.set_item("super_evolved", u.super_evolved)?;
                    bd.set_item("barrier", u.barrier_charges)?;
                }
                BoardCard::Amulet(a) => {
                    bd.set_item("kind", "amulet")?;
                    bd.set_item("card", a.definition.card_id)?;
                }
            }
            board.push(bd);
        }
        pd.set_item("board", board)?;
        players.push(pd);
    }
    d.set_item("players", players)?;
    Ok(d)
}

pub(super) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(new_game, m)?)?;
    m.add_function(wrap_pyfunction!(scenario, m)?)?;
    m.add_function(wrap_pyfunction!(live_position, m)?)?;
    m.add_function(wrap_pyfunction!(live_view, m)?)?;
    m.add_function(wrap_pyfunction!(describe_action, m)?)?;
    m.add_function(wrap_pyfunction!(play_match, m)?)?;
    m.add_function(wrap_pyfunction!(summary, m)?)?;
    Ok(())
}
