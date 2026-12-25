//! Effect scheduler. Only this loop advances the instruction cursor on
//! normal execution. Target logic reports the required timing boundary.
//! An outstanding choice retains its frame and instruction across calls.
use super::*;
use crate::eval::*;
use crate::targeting::*;

mod bindings;
mod candidates;
mod evaluation;
mod groups;
mod linked;
mod selection;
mod spellboost;

pub use bindings::{expression_bindings_available, produces_output_binding, set_kv};
pub use evaluation::is_meta;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Boundary {
    /// A target is requested before consuming the operation.
    Choice,
    /// No eligible target, no operation, or settlement deferred by rule.
    Advance,
    /// Drain events before deaths, e.g. after a selected random hand card.
    Events,
    /// A simultaneous group may be continued by the following instruction.
    Group,
    /// Prior bindings can initialize a replacement over several instructions.
    Previous,
    /// Settle before and after dispatching listeners.
    Single,
}

impl Engine {
    /// The only program-counter write. Choices stay on their instruction
    /// until an answer has been validated, including the last target.
    #[inline]
    fn advance_operation(frame: &mut EffectFrame) -> RuleResult {
        #[cold]
        #[inline(never)]
        fn advanced_past(fid: u64, next_index: i64) -> Box<EngineError> {
            EngineError::invariant(format!("effect frame {fid} advanced past operation {next_index}"))
        }
        if frame.next_index as usize >= frame.operations.len() {
            return Err(advanced_past(frame.fid, frame.next_index));
        }
        frame.next_index += 1;
        Ok(())
    }

    pub(super) fn skip_invalid_selection(&mut self, fid: u64) -> RuleResult {
        let f = self.frm(fid)?;
        f.take_target_snapshots();
        f.pending_target_id = None;
        f.pending_target_ids.clear();
        Self::advance_operation(f)?;
        Ok(())
    }

    #[inline]
    pub(in crate::engine) fn step(&mut self) -> RuleResult {
        #[cold]
        #[inline(never)]
        fn limit_exceeded(turn: i64) -> Box<EngineError> {
            EngineError::loop_limit_box(format!("Resolution step limit exceeded at turn {turn}"))
        }
        self.state.resolution_steps = self.state.resolution_steps.saturating_add(1);
        if self.state.resolution_steps > MAX_RESOLUTION_STEPS {
            return Err(limit_exceeded(self.turn()));
        }
        Ok(())
    }

    pub fn continue_effects(&mut self) -> RuleResult {
        self.continue_effects_depth(None)?;
        Ok(())
    }

    pub(in crate::engine) fn continue_effects_depth(&mut self, stop_at_depth: Option<usize>) -> RuleResult {
        let stop = stop_at_depth.unwrap_or(0);
        while self.state.effect_stack.len() > stop && self.state.pending_choice().is_none() {
            self.step()?;
            let top = self.state.effect_stack.last().ok_or_else(|| EngineError::invariant("missing effect frame"))?;
            if top.defer_stabilize {
                break;
            }
            let fid = top.fid;
            let completed = top.next_index as usize >= top.operations.len();
            if completed && !top.deferred_discards.is_empty() && !self.terminated() {
                // Finish the full discarding text first, even on resume.
                // Run sibling triggers in discard order, not stack order.
                let controller = top.controller;
                let pending = self
                    .frm(fid)?
                    .deferred_discards
                    .pop_front()
                    .ok_or_else(|| EngineError::invariant("missing deferred discard"))?;
                self.queue_effects(
                    pending.card,
                    Some(pending.entity_id),
                    rb().operations_for(pending.card.card_id, Trigger::Discarded).clone(),
                    controller,
                    "被弃置",
                    StartOpts {
                        source_spellboost_count: pending.spellboost,
                        source_cost: Some(pending.cost),
                        ..Default::default()
                    },
                )?;
                continue;
            }
            if completed || self.terminated() {
                self.finish_frame(completed)?;
                continue;
            }
            let op: OpRef = top.operations[top.next_index as usize].clone();
            let boundary = self.resolve_operation(fid, &op)?;
            if boundary == Boundary::Choice {
                debug_assert!(self.state.pending_choice().is_some());
                return Ok(());
            }
            Self::advance_operation(self.frm(fid)?)?;
            self.settle_operation(fid, &op, boundary)?;
        }
        Ok(())
    }

    fn resolve_operation(&mut self, fid: u64, op: &OpRef) -> RuleResult<Boundary> {
        if let Some(key) = &op.target_key {
            if op.target != TargetKind::PreviousTarget
                && produces_output_binding(op)
                && self.fr(fid)?.target_bindings.get(key).is_none()
            {
                self.bind_targets(fid, key, &[], op, None)?;
            }
        }
        if !self.bound_expression_inputs_available(op, fid)? {
            return Ok(Boundary::Advance);
        }
        let state = if is_meta(op.kind) || op.conditions.is_empty() {
            Partial::True
        } else {
            evaluate_conditions_without_target(&op.conditions, &self.bctx(self.fr(fid)?, None))
        };
        if state == Partial::False {
            return Ok(Boundary::Advance);
        }
        self.prepare_hand_evidence(fid, op)?;
        use EffectKind::*;
        Ok(match op.kind {
            TargetExists => {
                self.checked_execute(op, fid, None)?;
                Boundary::Events
            }
            DistributeDamage
            | RandomChoice
            | RandomDistribute
            | SummonDestroyedAmulets
            | BanishDeckFiltered
            | RedrawHand => {
                self.checked_execute(op, fid, None)?;
                Boundary::Group
            }
            _ if op.target == TargetKind::PreviousTarget => self.resolve_previous(fid, op)?,
            _ if is_all_target(op.target) => self.resolve_all(fid, op, state)?,
            _ if is_random_target(op.target) && self.fr(fid)?.pending_target_id.is_none() => {
                self.resolve_random(fid, op, state)?
            }
            _ => self.resolve_selection(fid, op)?,
        })
    }

    fn settle_operation(&mut self, fid: u64, op: &Op, boundary: Boundary) -> RuleResult {
        match boundary {
            Boundary::Choice => return Err(EngineError::invariant("paused target selection advanced its cursor")),
            Boundary::Advance => {}
            Boundary::Events => {
                self.settle()?;
            }
            Boundary::Group => self.finish_target_group(op)?,
            Boundary::Previous => {
                if !self.initializing_replacement(fid, op)? {
                    self.finish_target_group(op)?;
                }
            }
            Boundary::Single => {
                if !op.simultaneous_with_next
                    && !(op.kind == EffectKind::Summon && self.initializing_replacement(fid, op)?)
                {
                    self.stabilize()?;
                    self.settle()?;
                }
            }
        }
        Ok(())
    }

    /// Resolve a completed group of simultaneous targets at the same leave-play
    /// boundary as a single target. In particular, queued listeners must not
    /// buff a follower that has already taken lethal damage back above zero.
    fn finish_target_group(&mut self, op: &Op) -> RuleResult {
        // Finish both parts of one combined hit, heal or destruction before
        // evaluating deaths or listeners. Separate sentences remain distinct.
        if op.simultaneous_with_next {
            return Ok(());
        }
        if self.state.players.iter().any(|p| p.board.iter().any(BoardCard::pending_death)) {
            self.stabilize()?;
            if self.state.pending_choice().is_some() {
                return Ok(());
            }
        }
        self.settle()?;
        Ok(())
    }

    /// A replacement summoned without Last Words is described by several
    /// consecutive operations on the same binding. Finish that initialization
    /// before on-entry listeners can kill it and re-run the original ability.
    fn initializing_replacement(&self, fid: u64, op: &Op) -> RuleResult<bool> {
        let Some(key) = &op.target_key else { return Ok(false) };
        let f = self.fr(fid)?;
        if !f.target_bindings.get(key).is_some_and(|b| !b.snapshots.is_empty() && b.operation.kind == EffectKind::Summon) {
            return Ok(false);
        }
        for next in &f.operations[f.next_index as usize..] {
            if next.target != TargetKind::PreviousTarget || next.target_key != op.target_key || !next.conditions.is_empty()
            {
                return Ok(false);
            }
            match next.kind {
                EffectKind::RemoveLastWords | EffectKind::AddTribe => return Ok(true),
                EffectKind::BuffUnit | EffectKind::AddKeyword => {}
                _ => return Ok(false),
            }
        }
        Ok(false)
    }
}
