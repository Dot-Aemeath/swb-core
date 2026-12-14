//! Detect plays that can spend an ally's remaining attacks, then replay
//! the face-first alternative using the original attackers and hand card.
use crate::bundle::bundle;
use crate::env::{Env, ATTACK_OFFSET, MAX_SPECIAL_MODES, MODE_PLAY_OFFSET, PLAY_OFFSET, TARGETS_PER_ATTACKER};
use crate::state::{ChoiceKind, Command};
use crate::types::Ops;
use crate::types::{EffectKind, TargetKind, Trigger};

use super::{is_face_attack, play_hand_slot, Slots};
use crate::forms::PlayedForm;

fn can_hit_ally(target: TargetKind) -> bool {
    use TargetKind::*;
    matches!(
        target,
        AllUnits
            | AllBoard
            | AllOwnUnits
            | AllOwnBoard
            | OwnBoard
            | AnyBoard
            | OwnUnit
            | AnyUnit
            | OwnUnitOrLeader
            | AnyUnitOrLeader
            | RandomOwnUnit
            | RandomOwnBoard
            | RandomAnyUnit
            | RandomAnyUnitOrLeader
    )
}

fn can_cost_attacks(ops: &Ops) -> bool {
    use EffectKind::*;
    for op in ops.iter() {
        let harmful = matches!(
            op.kind,
            Destroy
                | Banish
                | DamageUnit
                | DistributeDamage
                | ReturnToHand
                | ReturnToDeck
                | Transform
                | TransformBoardFromRandomOwnDeck
        ) || (op.kind == BuffUnit && (op.amount < 0 || op.secondary_amount < 0));
        if harmful
            && (can_hit_ally(op.target)
                || (op.target == TargetKind::PreviousTarget
                    && op.target_key.is_some()
                    && ops.iter().any(|b| b.target_key == op.target_key && can_hit_ally(b.target))))
        {
            return true;
        }
        if can_cost_attacks(&op.then_operations)
            || can_cost_attacks(&op.else_operations)
            || can_cost_attacks(&op.optional_operations)
            || can_cost_attacks(&op.repeat_operations)
            || can_cost_attacks(&op.earth_rite_operations)
            || can_cost_attacks(&op.necromancy_operations)
            || op.choose_one_options.iter().any(|o| can_cost_attacks(&o.operations))
        {
            return true;
        }
    }
    false
}

/// Resolve one legal play without treating fusion as a printed mode.
pub(super) fn form_at(env: &mut Env, action: u16) -> Option<PlayedForm> {
    let slot = play_hand_slot(action)?;
    let card = env.core.p(0).hand.get(slot)?.definition;
    if let Some(rel) = (action as usize).checked_sub(MODE_PLAY_OFFSET) {
        let Command::PlayCard { mode_id, .. } = env.special_command_at(slot, rel % MAX_SPECIAL_MODES)? else { return None };
        PlayedForm::resolve(card, &mode_id)
    } else {
        PlayedForm::resolve(card, "normal")
    }
}

pub(super) fn play_risks_attacks(env: &mut Env, action: u16) -> bool {
    let Some(form) = form_at(env, action) else { return false };
    let b = bundle();
    let id = form.card().card_id;
    if let Some(m) = form.mode() {
        if can_cost_attacks(&m.operations) {
            return true;
        }
        if !m.is_enhance() || m.replace_base_operations {
            return false;
        }
    }
    can_cost_attacks(b.operations_for(id, Trigger::Fanfare)) || can_cost_attacks(b.operations_for(id, Trigger::Play))
}

/// Keep the single-hit line as well. A second attack may summon a token
/// into the last free slot or otherwise prevent the planned follow-up.
pub(super) fn all_swings(root: &Env, face: &[u16]) -> Result<Vec<u16>, String> {
    let mut seq = Vec::with_capacity(face.len());
    for &act in face {
        let slot = is_face_attack(act).ok_or("invalid face attack")?;
        let unit = root.core.p(0).board.get(slot).and_then(|x| x.as_unit()).ok_or("missing attacker")?;
        // Same-name attack cap; the legal mask below also accounts for
        // attacks already made, restrictions and intervening reactions.
        for _ in 0..unit.attacks_remaining.clamp(1, 20) {
            seq.push(act);
        }
    }
    Ok(seq)
}

fn relocate_play(root: &mut Env, current: &mut Env, action: u16, slot: usize) -> Option<u16> {
    let want = root.core.p(0).hand.get(slot)?;
    let now = current.core.p(0).hand.iter().position(|c| c.entity_id == want.entity_id && c.card_id() == want.card_id())?;
    let Some(rel) = (action as usize).checked_sub(MODE_PLAY_OFFSET) else { return Some((PLAY_OFFSET + now) as u16) };
    let Command::PlayCard { mode_id, .. } = root.special_command_at(slot, rel % MAX_SPECIAL_MODES)? else {
        return None;
    };
    let new_slot = (0..MAX_SPECIAL_MODES).find(|&s| {
        matches!(current.special_command_at(now,s),
        Some(Command::PlayCard{mode_id:ref id,..}) if id == &mode_id)
    })?;
    Some((MODE_PLAY_OFFSET + now * MAX_SPECIAL_MODES + new_slot) as u16)
}

/// All candidates start with a legal action in the same public position.
/// Reuse its prepared decision for every fork. Only the suffix may be
/// interrupted by a change in the sampled outcome.
pub(super) fn branch(root: &mut Env, action: u16) -> Result<Env, String> {
    root.fork_step(action as usize)
        .map(|(child, _)| child)
        .map_err(|err| format!("M1 root action {action} failed at turn {}: {err}", root.core.turn()))
}

pub(super) fn replay(root: &mut Env, prefix: &[u16], slots: Slots) -> Result<(Env, bool), String> {
    let (&first, tail) = prefix.split_first().ok_or("M1 candidate has no first action")?;
    let mut current = branch(root, first)?;
    for &original_action in tail {
        let mut act = original_action;
        if current.truncated || current.core.terminated() || current.decision_player() != 0 {
            return Ok((current, false));
        }
        if slots == Slots::AtRoot {
            if let Some(slot) = is_face_attack(act) {
                if current.core.state.pending_choice().is_some() {
                    return Ok((current, false));
                }
                let original = &root.core.p(0).board[slot];
                let Some(pos) = current
                    .core
                    .p(0)
                    .board
                    .iter()
                    .position(|b| b.oid() == original.oid() && b.entity_id() == original.entity_id())
                else {
                    continue;
                };
                act = (ATTACK_OFFSET + pos * TARGETS_PER_ATTACKER) as u16;
            } else if let Some(slot) = play_hand_slot(act) {
                if current.core.state.pending_choice().is_some() {
                    return Ok((current, false));
                }
                let Some(play) = relocate_play(root, &mut current, act, slot) else { return Ok((current, false)) };
                act = play;
            } else if !matches!(current.core.state.pending_choice(),Some(r) if r.choice_kind==ChoiceKind::Mode) {
                return Ok((current, false));
            }
        }
        let mask =
            current.action_mask().map_err(|err| format!("M1 prefix mask failed at turn {}: {err}", current.core.turn()))?;
        if !mask.get(act as usize).copied().unwrap_or(false) {
            if slots == Slots::AtRoot && is_face_attack(act).is_some() {
                continue;
            }
            return Ok((current, false));
        }

        let turn = current.core.turn();
        current.step(act as usize).map_err(|err| format!("M1 prefix action {act} failed at turn {turn}: {err}"))?;
    }
    Ok((current, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::{ACTION_SIZE, END_TURN};
    #[test]
    fn invalid_root_is_an_error_but_a_superseded_suffix_is_a_partial_line() {
        let bundle = crate::bundle::load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
        let deck = vec![bundle.card(10001110).unwrap(); 40];
        let mut root = Env::new(deck.clone(), 2, deck, 2, 1);
        root.core.cfg.enable_mulligan = false;
        root.reset(1).unwrap();
        if root.decision_player() != 0 {
            root.step(END_TURN).unwrap();
        }
        let turn = root.core.turn();
        assert!(replay(&mut root, &[], Slots::PerStep).is_err());
        assert!(replay(&mut root, &[ACTION_SIZE as u16], Slots::PerStep).is_err());
        let (child, completed) = replay(&mut root, &[END_TURN as u16, END_TURN as u16], Slots::PerStep).unwrap();
        assert!(!completed);
        assert_eq!(child.core.turn(), turn + 1);
        assert_eq!(child.decision_player(), 1);
        assert_eq!(root.core.turn(), turn);
    }
}
