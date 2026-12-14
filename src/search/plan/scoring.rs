//! Scoring contract shared by beam levels, completed leaves and
//! cross-world replay. No incomplete row reaches selection or training.
use super::*;

pub(in crate::search) fn validate_policy(root: &Env, logits: &[f32], rows: usize) -> Result<(), SearchFailure> {
    if rows.checked_mul(ACTION_SIZE) != Some(logits.len()) {
        return Err(SearchFailure::at(root, SearchIssue::InvalidPolicyLength));
    }
    if logits.iter().any(|v| !v.is_finite()) {
        return Err(SearchFailure::at(root, SearchIssue::NonFiniteLogit));
    }
    Ok(())
}

pub(in crate::search) fn win_value(root: &Env, ev: &dyn Evaluator) -> Result<f32, SearchFailure> {
    if ev.cancelled() {
        return Err(SearchFailure::at(root, SearchIssue::Cancelled));
    }
    let win = ev.win_value();
    if !win.is_finite() || win <= 0. {
        return Err(SearchFailure::at(root, SearchIssue::InvalidWinValue));
    }
    Ok(win)
}

pub(super) fn score_pairs(
    nodes: &[(&Env, i64)],
    ev: &dyn Evaluator,
    out: &mut Vec<f32>,
    stats: &mut Stats,
) -> Result<(), SearchFailure> {
    score_pairs_with(nodes, ev, out, stats, false)
}

pub(in crate::search) fn score_pairs_with(
    nodes: &[(&Env, i64)],
    ev: &dyn Evaluator,
    out: &mut Vec<f32>,
    stats: &mut Stats,
    leaves: bool,
) -> Result<(), SearchFailure> {
    out.clear();
    out.resize(nodes.len(), 0.0);
    let Some(&(root, _)) = nodes.first() else { return Ok(()) };
    let win = win_value(root, ev)?;
    let mut items = Vec::with_capacity(nodes.len());
    let mut slots = Vec::with_capacity(nodes.len());
    for (i, (e, me)) in nodes.iter().enumerate() {
        match terminal_value(&e.core, *me, win) {
            Some(v) => out[i] = v,
            None => {
                items.push(EvalPosition::new(e, *me));
                slots.push(i);
            }
        }
    }
    if !items.is_empty() {
        let mut vals = vec![f32::NAN; items.len()];
        ev.eval_positions(&items, &mut vals, leaves);
        stats.evaluated += items.len() as u64;
        stats.eval_calls += 1;
        if ev.cancelled() {
            return Err(SearchFailure::at(root, SearchIssue::Cancelled));
        }
        for (v, i) in vals.into_iter().zip(slots) {
            if !v.is_finite() {
                return Err(SearchFailure::at(nodes[i].0, SearchIssue::MissingOrNonFiniteValue));
            }
            out[i] = v;
        }
    }
    Ok(())
}
