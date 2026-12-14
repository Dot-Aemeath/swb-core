//! Branches, repeated operations and suspended choices.
use super::*;

const MAX_REPEAT_COUNT: i64 = 100;

impl Engine {
    pub(super) fn execute_conditional(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let f = self.fr(fid)?.clone();
        let mut target_snapshot: Option<BoundTargetSnapshot> = None;
        if let Some(k) = &effect.condition_target_key {
            let snaps = f.binding_snapshots(k).cloned().unwrap_or_default();
            if snaps.is_empty() {
                return Ok(());
            }
            if snaps.len() != 1 {
                return Err(EngineError::invariant("condition_target_key requires exactly one bound target snapshot"));
            }
            target_snapshot = Some(snaps[0].clone());
        }
        let matches = {
            let mut c = self.ectx(f.controller);
            c.source_entity_id = f.source_entity_id;
            c.source_card_id = Some(f.source_card_id);
            c.source_fusion_count = f.fusion_materials.len() as i64;
            c.source_spellboost_count = f.source_spellboost_count;
            c.source_cost = f.source_cost;
            c.distributed_value = f.distributed_value;
            c.listener_activation_count = f.listener_activation_count;
            c.event_source_entity_id = f.event_source_entity_id;
            c.event_source_base_cost = f.event_source_base_cost;
            c.source_snapshot = f.source_snapshot.as_ref();
            c.attack_target_entity_id = f.attack_target_entity_id;
            c.target_snapshot = target_snapshot.as_ref();
            c.bound_targets = Some(&f.target_bindings);
            c.rally_override = f.rally_override;
            if target_snapshot.is_none() {
                evaluate_conditions_without_target(&effect.conditions, &c) == Partial::True
            } else {
                effect.conditions.iter().all(|x| evaluate_condition(x, Some(&c)))
            }
        };
        let branch = if matches { &effect.then_operations } else { &effect.else_operations };
        if !branch.is_empty() {
            let label = format!("{}/conditional", f.label);
            self.queue_effects_from_frame(&f, branch.clone(), &label, None)?;
        }
        Ok(())
    }

    pub(super) fn execute_repeat(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let n = effect.amount.max(0);
        if n == 0 || effect.repeat_operations.is_empty() {
            return Ok(());
        }
        if n > MAX_REPEAT_COUNT {
            return Err(Box::new(EngineError::Loop(format!("Repeat count {n} exceeds maximum"))));
        }
        let mut ops: Vec<OpRef> = Vec::with_capacity(effect.repeat_operations.len() * n as usize);
        for _ in 0..n {
            ops.extend(effect.repeat_operations.iter().cloned());
        }
        let f = self.fr(fid)?.clone();
        let label = format!("{}/repeat×{}", f.label, n);
        self.queue_effects_from_frame(&f, Ops::from(ops), &label, None)?;
        Ok(())
    }

    pub(super) fn execute_target_exists(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let f = self.fr(fid)?.clone();
        let exists = self.target_exists_for(effect, f.controller, f.source_entity_id, f.fusion_materials.len() as i64);
        let branch = if exists { &effect.then_operations } else { &effect.else_operations };
        if !branch.is_empty() {
            let label = format!("{}/target_exists", f.label);
            self.queue_effects_from_frame(&f, branch.clone(), &label, None)?;
        }
        Ok(())
    }

    pub(super) fn execute_choose_one(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        if effect.choose_count < 1 || effect.choose_count > effect.choose_one_options.len() as i64 {
            return Err(EngineError::invariant("choose_count must be positive and cannot exceed the number of modes"));
        }
        let f = self.fr(fid)?.clone();
        let mut legal: Vec<ChooseOneOption> = vec![];
        for o in &effect.choose_one_options {
            if !o.conditions.is_empty() {
                let mut c = self.ectx(f.controller);
                c.source_entity_id = f.source_entity_id;
                c.source_fusion_count = f.fusion_materials.len() as i64;
                c.rally_override = f.rally_override;
                if evaluate_conditions_without_target(&o.conditions, &c) != Partial::True {
                    continue;
                }
            }
            legal.push(o.clone());
        }
        let bonus: i64 = self.p(f.controller).faiths.iter().map(|x| x.mode_selection_bonus).sum();
        let eff = (legal.len() as i64).min(effect.choose_count + bonus);
        if eff < 1 {
            return Ok(());
        }
        if f.auto_resolve_choices {
            let sampled = self.rng.sample_indices(legal.len(), eff as usize);
            let chosen: Vec<&ChooseOneOption> =
                legal.iter().enumerate().filter(|(i, _)| sampled.contains(i)).map(|(_, o)| o).collect();
            let mut ev = GameEvent::new(EventType::ModeSelected, f.controller);
            ev.source_id = f.source_entity_id;
            ev.amount = chosen.len() as i64;
            ev.metadata = dict! {
                "source_card_id" => f.source_card_id,
                "option_ids" => Val::List(chosen.iter().map(|o| Val::Str(o.option_id.clone())).collect()),
            };
            self.emit(ev);
            let ops: Vec<OpRef> = chosen.iter().flat_map(|o| o.operations.iter().cloned()).collect();
            let labels: Vec<&str> = chosen.iter().map(|o| &*o.label).collect();
            let label = format!("{}/choose/{}", f.label, labels.join("+"));
            self.queue_effects_from_frame(&f, Ops::from(ops), &label, None)?;
            return Ok(());
        }
        let rid = self.allocate_choice_request_id();
        let opts: Vec<ChoiceOption> =
            legal.iter().map(|o| ChoiceOption::simple(format!("choose_one:{}", o.option_id), o.label.clone())).collect();
        self.frm(fid)?.choices_mut().modes = Some(legal.into());
        self.state.present_choice(ChoiceRequest {
            player_index: f.controller,
            prompt: format!("{} 选择 {} 项", f.source_name, eff).into(),
            options: opts,
            continuation_id: ChoiceOrigin::effect(&f),
            choice_kind: ChoiceKind::Mode,
            request_id: rid,
            target_count: eff,
            allow_duplicate_targets: false,
            selected_options: vec![],
        })?;
        Ok(())
    }

    pub(in crate::engine) fn resolve_choose_one_choice(&mut self, fid: u64, option_ids: &[Str]) -> RuleResult {
        let f = self.fr(fid)?.clone();
        let stored = f.choices().modes.as_deref().unwrap_or(&[]);
        let selected: Vec<_> = stored
            .iter()
            .filter(|o| option_ids.iter().any(|s| s.strip_prefix("choose_one:") == Some(o.option_id.as_str())))
            .collect();
        if selected.len() != option_ids.len() {
            return Err(EngineError::invariant("Selected mode option is invalid"));
        }
        let mut ev = GameEvent::new(EventType::ModeSelected, f.controller);
        ev.source_id = f.source_entity_id;
        ev.amount = selected.len() as i64;
        ev.metadata = dict! {
            "source_card_id" => f.source_card_id,
            "option_ids" => Val::List(selected.iter().map(|o| Val::Str(o.option_id.clone())).collect()),
        };
        self.emit(ev);
        let ops: Vec<OpRef> = selected.iter().flat_map(|o| o.operations.iter().cloned()).collect();
        if !ops.is_empty() {
            let labels: Vec<&str> = selected.iter().map(|o| &*o.label).collect();
            let label = format!("{}/choose/{}", f.label, labels.join("+"));
            self.queue_effects_from_frame(&f, Ops::from(ops), &label, None)?;
        }
        Ok(())
    }

    pub(super) fn execute_optional(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let ops = effect.optional_operations.clone();
        if ops.is_empty() {
            return Ok(());
        }
        let f = self.fr(fid)?.clone();
        let fc = f.fusion_materials.len() as i64;
        if ops.iter().any(|op| op.requires_target && !self.has_candidates_for(op, f.controller, f.source_entity_id, fc)) {
            return Ok(());
        }
        let all_need = ops.iter().all(|op| Self::operation_consumes_target(op));
        if all_need && ops.iter().all(|op| !self.has_candidates_for(op, f.controller, f.source_entity_id, fc)) {
            return Ok(());
        }
        if f.auto_resolve_choices {
            let label = format!("{}/optional", f.label);
            self.queue_effects_from_frame(&f, ops, &label, None)?;
            return Ok(());
        }
        let rid = self.allocate_choice_request_id();
        let prompt: Str = effect.optional_prompt.clone().unwrap_or_else(|| "是否发动？".into());
        self.frm(fid)?.choices_mut().optional = Some(ops);
        self.state.present_choice(ChoiceRequest {
            player_index: f.controller,
            prompt,
            options: vec![ChoiceOption::simple("optional:yes", "发动"), ChoiceOption::simple("optional:no", "不发动")],
            continuation_id: ChoiceOrigin::effect(&f),
            choice_kind: ChoiceKind::Confirm,
            request_id: rid,
            target_count: 1,
            allow_duplicate_targets: false,
            selected_options: vec![],
        })?;
        Ok(())
    }
}
