//! Hand cost modifiers and the evidence made public by a modifier.
use super::*;

impl Engine {
    pub(super) fn cost_modifier(&mut self, effect: &Op, controller: i64, mode: CostChangeMode) -> CostModifier {
        let mid = self.allocate_modifier_id();
        CostModifier {
            modifier_id: mid,
            mode,
            amount: effect.amount,
            lifetime: ModifierLifetime::for_effect(effect.duration, controller, self.state.active_player()),
        }
    }

    pub(in crate::engine) fn public_hand_condition(&self, effect: &Op, fid: u64) -> RuleResult<bool> {
        let frame = self.fr(fid)?;
        Ok(effect.amount_expr.is_none()
            && effect.secondary_expr.is_none()
            && effect.conditions.iter().all(|c| match c.ctype {
                ConditionType::SourceSuperEvolved | ConditionType::ControllerSuperEvolutionUnlocked => true,
                ConditionType::SourceHealthAtMost => {
                    frame.source_entity_id.is_some_and(|id| self.try_find_board_entity(id).is_some())
                }
                _ => false,
            }))
    }

    /// Only unambiguous public recipients can carry a modifier into
    /// search. A selected hand target is private even if its name is known.
    pub(super) fn public_hand_effect(&self, effect: &OpRef, fid: u64, owner: i64, hi: usize) -> RuleResult<bool> {
        // These predicates are resolved from public turn and evolution
        // state. A condition on the selected card would expose its identity.
        if !self.public_hand_condition(effect, fid)? {
            return Ok(false);
        }
        Ok(match effect.target {
            TargetKind::SelfTarget => self.public_self_listener(self.fr(fid)?, &self.p(owner).hand[hi]),
            TargetKind::AllOwnHand | TargetKind::AllEnemyHand => {
                effect.hand_filter.is_none() || self.p(owner).hand[hi].public_known
            }
            TargetKind::PreviousTarget => {
                let frame = self.fr(fid)?;
                effect.target_key.as_deref().and_then(|key| frame.target_bindings.get(key)).is_some_and(|b| {
                    matches!(
                        b.operation.kind,
                        EffectKind::AddCard
                            | EffectKind::Draw
                            | EffectKind::DrawFiltered
                            | EffectKind::CopyRandomEnemyDeckToHand
                    )
                })
            }
            _ => false,
        })
    }

    pub(super) fn execute_change_cost(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let mode = effect.mode.ok_or_else(|| EngineError::invariant("CHANGE_COST requires a mode"))?;
        let controller = self.fr(fid)?.controller;
        let owner = if effect.target == TargetKind::AllEnemyHand { 1 - controller } else { controller };
        let hi = self.find_hand_card_req(owner, target_id)?;
        let m = self.cost_modifier(effect, controller, mode);
        self.record_private_hand_change(owner, effect);
        if self.public_hand_effect(effect, fid, owner, hi)? {
            // A public draw identifies the newly appended positions even
            // though no one else sees their names. Avoid recording gaps
            // that could pinpoint an anonymous transform.
            let f = self.fr(fid)?;
            let tutor = effect.target == TargetKind::PreviousTarget
                && effect
                    .target_key
                    .as_deref()
                    .and_then(|key| f.target_bindings.get(key))
                    .is_some_and(|b| b.operation.kind == EffectKind::DrawFiltered);
            let source = f.source_card_id;
            let p = self.pm(owner);
            if p.hand[hi].public_known
                || p.hand[hi].copy_source.is_some()
                || !p.hand.iter().any(|h| h.copy_source.as_ref().is_some_and(|s| s.anonymous_slot))
            {
                let runtime = p.hand[hi].public_runtime_mut();
                runtime.modifier_ids.push(m.modifier_id);
                if tutor {
                    runtime.tutor_source = Some(source);
                }
            }
        }
        self.pm(owner).hand[hi].cost_modifiers.push(m);
        Ok(())
    }
}
