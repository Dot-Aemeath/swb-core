//! Optional M1 proposals for visible combo thresholds. These are search
//! hints only. The engine validates every action in the sampled world.
use super::*;
use crate::bundle::bundle;
use crate::forms::PlayedForm;
use crate::types::{Condition, ConditionType, Ops, Trigger};

#[cfg(test)]
mod tests;

const MAX_SEQUENCES: usize = 4;

/// Inspect conditions attached to this play, excluding abilities
/// installed for later use. This is a proposal, not a legality check.
fn threshold(ops: &Ops) -> i64 {
    fn tests(xs: &[Condition]) -> i64 {
        xs.iter()
            .map(|c| {
                let current = if c.ctype == ConditionType::ControllerComboAtLeast { c.value } else { 0 };
                current.max(tests(&c.conditions))
            })
            .max()
            .unwrap_or_default()
    }
    let mut best = 0;
    for op in ops.iter() {
        best = best.max(tests(&op.conditions));
        for option in op.choose_one_options.iter().chain(&op.random_choice_options) {
            best = best.max(tests(&option.conditions));
        }
        for branch in op.immediate_branches() {
            best = best.max(threshold(branch));
        }
    }
    best
}

fn target(form: PlayedForm) -> i64 {
    let mut best = 0;
    if let Some(mode) = form.mode() {
        best = threshold(&mode.operations);
        if !mode.is_enhance() || mode.replace_base_operations {
            return best;
        }
    }
    let id = form.card().card_id;
    for trigger in [Trigger::Play, Trigger::Fanfare] {
        best = best.max(threshold(bundle().operations_for(id, trigger)));
    }
    best
}

#[derive(Clone, Copy)]
struct Play {
    slot: usize,
    action: u16,
    price: i64,
    threshold: i64,
    normal: bool,
}

fn play(root: &mut Env, action: u16) -> Option<Play> {
    let slot = play_hand_slot(action)?;
    let form = sequencing::form_at(root, action)?;
    let price = form.payment(root.core.p(0).hand[slot].current_cost());
    Some(Play { slot, action, price, threshold: target(form), normal: form.mode().is_none() })
}

/// Try cheap cards in stable hand order. An interrupted proposal is
/// discarded, and the original single-action candidate remains eligible.
fn prefix(root: &mut Env, plays: &[Play], goal: Play, needed: i64) -> Result<Option<Vec<u16>>, String> {
    let budget = root.core.p(0).mana.saturating_sub(goal.price);
    let eligible = |p: &Play| p.normal && p.slot != goal.slot && p.price <= budget;
    for (i, a) in plays.iter().enumerate().filter(|(_, a)| eligible(a)) {
        let mut trial = |seq: &[u16]| -> Result<bool, String> {
            let (_, complete) = sequencing::replay(root, seq, Slots::AtRoot)?;
            Ok(complete)
        };
        if needed == 1 {
            let seq = [a.action, goal.action];
            if trial(&seq)? {
                return Ok(Some(seq.to_vec()));
            }
            continue;
        }
        for b in plays[i + 1..].iter().filter(|b| eligible(b) && b.price <= budget - a.price) {
            let seq = [a.action, b.action, goal.action];
            if trial(&seq)? {
                return Ok(Some(seq.to_vec()));
            }
        }
    }
    Ok(None)
}

pub(super) fn propose(root: &mut Env, acts: &[u16], ranked: &[(u16, f32, f32)]) -> Result<Vec<CandSpec>, String> {
    if root.core.state.pending_choice().is_some() {
        return Ok(vec![]);
    }
    let count = root.core.p(0).cards_played_this_turn.saturating_add(1);
    let mut plays: Vec<_> = acts.iter().filter_map(|&a| play(root, a)).collect();
    let goals: Vec<_> = plays.iter().copied().filter(|p| matches!(p.threshold.saturating_sub(count), 1 | 2)).collect();
    if goals.is_empty() {
        return Ok(vec![]);
    }
    plays.sort_by_key(|p| (p.price, p.slot));
    let log_pi = |act| ranked.iter().find(|x| x.0 == act).map(|x| x.1).ok_or("missing play prior");
    let mut out = Vec::new();
    for goal in goals {
        let Some(prefix) = prefix(root, &plays, goal, goal.threshold - count)? else { continue };
        let first = *prefix.first().ok_or("empty combo sequence")?;
        let first_prior = log_pi(first)?;
        out.push(CandSpec {
            root_action: first,
            prefix,
            slots: Slots::AtRoot,
            log_pi: first_prior,
            priority: first_prior.max(log_pi(goal.action)?),
            vacuous: false,
        });
        if out.len() >= MAX_SEQUENCES {
            break;
        }
    }
    Ok(out)
}
