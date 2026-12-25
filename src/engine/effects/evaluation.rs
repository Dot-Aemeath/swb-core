//! Validate source lifetime and conditions before executing an operation.
use super::*;

pub fn is_meta(kind: EffectKind) -> bool {
    matches!(kind, EffectKind::Conditional | EffectKind::ChooseOne | EffectKind::Optional | EffectKind::TargetExists)
}
fn source_required_self_target(kind: EffectKind) -> bool {
    use EffectKind::*;
    matches!(
        kind,
        DamageUnit
            | HealUnit
            | HealUnitAndLeader
            | BuffUnit
            | Destroy
            | Banish
            | ReturnToHand
            | ReturnToDeck
            | ReduceCountdown
            | IncreaseCountdown
            | AddKeyword
            | AddRandomKeywords
            | RemoveKeyword
            | RemoveAllAbilities
            | RemoveLastWords
            | GrantAttacksPerTurn
            | GrantTurnEndAbility
            | GrantAttackAbility
            | GrantIgnoresWard
            | AddTribe
            | GrantTurnEndBanish
            | SummonExactCopy
            | Transform
            | SetStats
            | AddAttackRestriction
            | RemoveAttackRestriction
            | AddTargetingRestriction
            | RemoveTargetingRestriction
            | ReplaySourceFanfare
    )
}

fn event_source_board_effect(kind: EffectKind) -> bool {
    source_required_self_target(kind) || matches!(kind, EffectKind::EvolveUnit | EffectKind::SuperEvolveUnit)
}

fn condition_depends_on_source(c: &Condition) -> bool {
    matches!(c.ctype, ConditionType::SourceEvolved | ConditionType::SourceHasKeyword | ConditionType::SourceCardTypeIs)
        || c.conditions.iter().any(condition_depends_on_source)
}

fn expression_depends_on_source(e: Option<&ValueExpression>) -> bool {
    match e {
        None => false,
        Some(e) => {
            matches!(e.etype, ExprType::SourceAttack | ExprType::SourceHealth | ExprType::SourceMissingHealth)
                || e.values.iter().any(|v| expression_depends_on_source(Some(v)))
        }
    }
}
/// Outer Option expresses ineligibility. A valid operation may have no
/// explicit entity, e.g. a draw or a batch of summons.
struct ResolvedTarget(Option<i64>);

impl Engine {
    /// `_eval_context(controller)` with the engine-supplied fields filled in.
    pub(in crate::engine) fn ectx(&self, controller: i64) -> EvalContext<'_> {
        let mut c = EvalContext::new(controller, &self.state.players);
        c.controller_super_evolution_unlocked = self.super_evolution_is_unlocked(controller);
        c.opponent_super_evolution_unlocked = self.super_evolution_is_unlocked(1 - controller);
        c.turn = self.turn();
        c.destroyed_followers = &self.state.destroyed_followers;
        c.follower_entries = &self.state.follower_entries;
        c
    }

    pub(in crate::engine) fn target_conditions_met(
        &self,
        conditions: &[Condition],
        entity_id: i64,
        controller: i64,
        source_entity_id: Option<i64>,
        source_fusion_count: i64,
    ) -> bool {
        let mut c = self.ectx(controller);
        c.source_entity_id = source_entity_id;
        c.target_entity_id = Some(entity_id);
        c.source_fusion_count = source_fusion_count;
        conditions.iter().all(|x| evaluate_condition(x, Some(&c)))
    }

    pub(in crate::engine) fn bctx<'a>(&'a self, f: &'a EffectFrame, target: Option<i64>) -> EvalContext<'a> {
        let mut c = self.ectx(f.controller);
        c.source_entity_id = f.source_entity_id;
        c.target_entity_id = target;
        c.source_card_id = Some(f.source_card_id);
        c.source_fusion_count = f.fusion_materials.len() as i64;
        let mut names: Vec<&str> = f.fusion_materials.iter().map(|m| &*m.definition.name).collect();
        names.sort();
        names.dedup();
        c.source_fusion_distinct_name_count = names.len() as i64;
        c.source_spellboost_count = f.source_spellboost_count;
        c.source_cost = f.source_cost;
        let emblem_eid = f.emblem_activation_entity_id.or(f.expiring_emblem_entity_id).or(f.source_entity_id);
        c.source_emblem_countdown = emblem_eid
            .and_then(|eid| self.p(f.controller).emblems.iter().find(|e| e.entity_id == eid))
            .and_then(|e| e.countdown)
            .unwrap_or(0);
        c.distributed_value = f.distributed_value;
        c.listener_activation_count = f.listener_activation_count;
        c.event_source_entity_id = f.event_source_entity_id;
        c.event_source_base_cost = f.event_source_base_cost;
        c.source_snapshot = f.source_snapshot.as_ref();
        c.attack_target_entity_id = f.attack_target_entity_id;
        c.bound_targets = Some(&f.target_bindings);
        c.rally_override = f.rally_override;
        c
    }
    pub fn source_entity_in_play(&self, fid: u64) -> RuleResult<bool> {
        let f = self.fr(fid)?;
        if let Some(activation) = f.listener {
            return Ok(self.listener_still_live(activation.source));
        }
        let sid = match f.source_entity_id {
            None => return Ok(false),
            Some(s) => s,
        };
        if self.state.players.iter().any(|p| p.board.iter().any(|e| e.entity_id() == sid)) {
            return Ok(true);
        }
        Ok(self.state.players.iter().any(|p| {
            p.emblems.iter().any(|e| e.entity_id == sid && e.source_card_id() == f.source_card_id)
                || p.faiths.iter().any(|e| e.entity_id == sid && e.source_card_id() == f.source_card_id)
        }))
    }

    fn op_requires_source_state(op: &Op) -> bool {
        expression_depends_on_source(op.amount_expr.as_ref())
            || expression_depends_on_source(op.secondary_expr.as_ref())
            || expression_depends_on_source(op.deck_filter_cost_expr.as_ref())
            || expression_depends_on_source(op.target_count_expr.as_ref())
            || op.conditions.iter().any(condition_depends_on_source)
    }

    fn resolve_live_target(&self, op: &Op, fid: u64, selected: Option<i64>) -> RuleResult<Option<ResolvedTarget>> {
        let f = self.fr(fid)?;
        let requires_live_object = op.target == TargetKind::SelfTarget && source_required_self_target(op.kind);
        let needs_source_value = f.source_snapshot.is_none() && Self::op_requires_source_state(op);
        if (requires_live_object || needs_source_value) && !self.source_entity_in_play(fid)? {
            return Ok(None);
        }
        let id = match op.target {
            TargetKind::EmblemSelf => match f.emblem_activation_entity_id {
                Some(id) => Some(id),
                None => return Ok(None),
            },
            TargetKind::SelfTarget => f.source_entity_id,
            TargetKind::EventSource => {
                let Some(id) = f.event_source_entity_id else { return Ok(None) };
                if event_source_board_effect(op.kind) {
                    let hand = op.kind == EffectKind::Transform && self.find_hand_card(f.controller, id).is_some();
                    if !hand && self.try_find_board_entity(id).is_none() {
                        return Ok(None);
                    }
                }
                Some(id)
            }
            TargetKind::AttackTarget => {
                let Some(id) = f.attack_target_entity_id else { return Ok(None) };
                if self.try_find_board_entity(id).is_none() {
                    return Ok(None);
                }
                Some(id)
            }
            _ => selected,
        };
        if let (Some(filter), Some(id)) = (&op.board_filter, id) {
            if !self.try_find_board_entity(id).is_some_and(|e| board_filter_matches_entity(filter, e)) {
                return Ok(None);
            }
        }
        Ok(Some(ResolvedTarget(id)))
    }

    pub(in crate::engine) fn checked_execute(&mut self, op: &OpRef, fid: u64, selected: Option<i64>) -> RuleResult {
        let Some(ResolvedTarget(id)) = self.resolve_live_target(op, fid, selected)? else {
            return Ok(());
        };
        let heal = matches!(op.kind, EffectKind::HealLeader | EffectKind::HealUnit | EffectKind::HealUnitAndLeader);
        let constant = op.amount_expr.is_none()
            && op.secondary_expr.is_none()
            && op.deck_filter_cost_expr.is_none()
            && (!heal || op.amount >= 0);
        let check_conditions = !op.conditions.is_empty() && !is_meta(op.kind);
        if !check_conditions && constant {
            self.execute_effect(op, fid, id)?;
            return Ok(());
        }
        let ctx = self.bctx(self.fr(fid)?, id);
        if check_conditions && !op.conditions.iter().all(|c| evaluate_condition(c, Some(&ctx))) {
            return Ok(());
        }
        if constant {
            self.execute_effect(op, fid, id)?;
            return Ok(());
        }
        // The immutable rule is shared. Only materialize a private operation
        // when it has a runtime value, and evaluate it once per target.
        let mut resolved = (**op).clone();
        if let Some(e) = resolved.amount_expr.take() {
            resolved.amount = evaluate_expression(Some(&e), Some(&ctx));
        }
        if let Some(e) = resolved.secondary_expr.take() {
            resolved.secondary_amount = evaluate_expression(Some(&e), Some(&ctx));
        }
        if let Some(e) = resolved.deck_filter_cost_expr.take() {
            let cost = evaluate_expression(Some(&e), Some(&ctx)).max(0);
            let df = resolved.deck_filter.get_or_insert_with(Default::default);
            df.cost_min = Some(cost);
            df.cost_max = Some(cost);
        }
        if heal {
            resolved.amount = resolved.amount.max(0);
        }
        self.execute_effect(&OpRef::new(resolved), fid, id)?;
        Ok(())
    }
}
