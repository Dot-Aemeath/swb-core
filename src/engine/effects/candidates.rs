//! Eligibility, cardinality and prompts shared by play checks and resolution.
use super::*;

impl Engine {
    pub(in crate::engine) fn has_candidates(&self, op: &Op, source_entity_id: Option<i64>) -> bool {
        self.has_candidates_for(op, self.current_player(), source_entity_id, 0)
    }

    pub(in crate::engine) fn has_candidates_for(
        &self,
        op: &Op,
        controller: i64,
        sid: Option<i64>,
        fusion_count: i64,
    ) -> bool {
        if is_choice_target(op.target) && self.requested_target_count_for(op, controller, sid) <= 0 {
            return false;
        }
        let cs = {
            let mut c = self.ectx(controller);
            c.source_entity_id = sid;
            c.source_fusion_count = fusion_count;
            evaluate_conditions_without_target(&op.conditions, &c)
        };
        if cs == Partial::False {
            return true;
        }
        match op.target {
            TargetKind::OwnHand | TargetKind::RandomOwnHand | TargetKind::RandomEnemyHand => {
                let (_, idx) = hand_candidates(op, controller, &self.state.players, sid);
                return self.candidate_count_is_sufficient(op, controller, idx.len() as i64, sid);
            }
            TargetKind::AllOwnHand | TargetKind::AllEnemyHand => {
                return !op.requires_target || !hand_candidates(op, controller, &self.state.players, sid).1.is_empty();
            }
            TargetKind::AllLeaders => return !leader_target_ids(op, &self.state.players).is_empty(),
            TargetKind::AllEnemyUnitsAndLeader => return true,
            TargetKind::RandomEnemyUnitOrLeader | TargetKind::RandomAnyUnitOrLeader => return true,
            _ => {}
        }
        if is_graveyard_target(op.target) {
            let n = graveyard_candidates(op, controller, &self.state.players).len() as i64;
            return self.candidate_count_is_sufficient(op, controller, n, sid);
        }
        let mut cands = target_candidates(op, controller, &self.state.players, sid);
        if cs == Partial::DependsOnTarget {
            cands.retain(|&e| self.target_conditions_met(&op.conditions, e, controller, sid, fusion_count));
        }
        let leaders = if cs != Partial::DependsOnTarget {
            leader_choice_options(op.target, controller, Some(&self.state.players)).len()
        } else {
            0
        };
        self.candidate_count_is_sufficient(op, controller, (cands.len() + leaders) as i64, sid)
    }

    fn candidate_count_is_sufficient(&self, op: &Op, controller: i64, n: i64, sid: Option<i64>) -> bool {
        if n <= 0 {
            return false;
        }
        if !op.requires_full_target_count {
            return true;
        }
        n >= self.requested_target_count_for(op, controller, sid)
    }

    pub(in crate::engine) fn requested_target_count_for(&self, op: &Op, controller: i64, sid: Option<i64>) -> i64 {
        match &op.target_count_expr {
            None => op.target_count,
            Some(e) => {
                let mut c = self.ectx(controller);
                c.source_entity_id = sid;
                evaluate_expression(Some(e), Some(&c)).max(0)
            }
        }
    }

    pub(in crate::engine) fn operation_consumes_target(op: &Op) -> bool {
        if is_meta(op.kind) {
            return false;
        }
        is_choice_target(op.target)
    }

    pub(in crate::engine) fn target_exists_for(
        &self,
        op: &Op,
        controller: i64,
        sid: Option<i64>,
        fusion_count: i64,
    ) -> bool {
        let cs = {
            let mut c = self.ectx(controller);
            c.source_entity_id = sid;
            c.source_fusion_count = fusion_count;
            evaluate_conditions_without_target(&op.conditions, &c)
        };
        if cs == Partial::False {
            return false;
        }
        match op.target {
            TargetKind::OwnHand
            | TargetKind::RandomOwnHand
            | TargetKind::RandomEnemyHand
            | TargetKind::AllOwnHand
            | TargetKind::AllEnemyHand => {
                return !hand_candidates(op, controller, &self.state.players, sid).1.is_empty();
            }
            TargetKind::AllLeaders => return !leader_target_ids(op, &self.state.players).is_empty(),
            TargetKind::AllEnemyUnitsAndLeader => return true,
            _ => {}
        }
        if is_graveyard_target(op.target) {
            return !graveyard_candidates(op, controller, &self.state.players).is_empty();
        }
        let mut cands = target_candidates(op, controller, &self.state.players, sid);
        if cs == Partial::DependsOnTarget {
            cands.retain(|&e| self.target_conditions_met(&op.conditions, e, controller, sid, fusion_count));
        }
        !cands.is_empty()
            || (cs != Partial::DependsOnTarget
                && !leader_choice_options(op.target, controller, Some(&self.state.players)).is_empty())
    }

    pub fn target_options(&self, op: &Op, controller: i64, sid: Option<i64>) -> Vec<ChoiceOption> {
        if op.target == TargetKind::OwnHand {
            let (owner, idx) = hand_candidates(op, controller, &self.state.players, sid);
            let cards: Vec<&HandCard> = idx.iter().map(|&i| &self.p(owner).hand[i]).collect();
            return hand_choice_options(&cards);
        }
        if is_graveyard_target(op.target) {
            let gc = graveyard_candidates(op, controller, &self.state.players);
            return build_graveyard_choice_options(&gc);
        }
        let cands = target_candidates(op, controller, &self.state.players, sid);
        let mut options = build_choice_options(&self.state.players, &cands);
        options.extend(leader_choice_options(op.target, controller, Some(&self.state.players)));
        options
    }

    pub(in crate::engine) fn target_choice_options(&self, op: &Op, fid: u64) -> RuleResult<Vec<ChoiceOption>> {
        let f = self.fr(fid)?;
        let controller = f.controller;
        let sid = f.source_entity_id;
        if op.target == TargetKind::OwnHand {
            let (owner, idx) = hand_candidates(op, controller, &self.state.players, sid);
            let cards: Vec<&HandCard> = idx.iter().map(|&i| &self.p(owner).hand[i]).collect();
            return Ok(hand_choice_options(&cards));
        }
        if is_graveyard_target(op.target) {
            let gc = graveyard_candidates(op, controller, &self.state.players);
            return Ok(build_graveyard_choice_options(&gc));
        }
        let mut options = self.target_options(op, controller, sid);
        if !op.conditions.is_empty() {
            let mut cands = target_candidates(op, controller, &self.state.players, sid);
            let fc = f.fusion_materials.len() as i64;
            cands.retain(|&e| self.target_conditions_met(&op.conditions, e, controller, sid, fc));
            options = build_choice_options(&self.state.players, &cands);
            let cs = evaluate_conditions_without_target(&op.conditions, &self.bctx(f, None));
            if cs != Partial::DependsOnTarget {
                options.extend(leader_choice_options(op.target, controller, Some(&self.state.players)));
            }
        }
        Ok(options)
    }

    pub(in crate::engine) fn resolved_target_count(&self, op: &Op, fid: u64) -> RuleResult<i64> {
        let f = self.fr(fid)?;
        Ok(self.requested_target_count_for(op, f.controller, f.source_entity_id))
    }

    fn effective_target_count(&self, op: &Op, fid: u64, n_options: usize) -> RuleResult<i64> {
        let req = self.resolved_target_count(op, fid)?;
        if req <= 0 || n_options == 0 {
            return Ok(0);
        }
        if op.allow_duplicate_targets {
            return Ok(req);
        }
        if op.requires_full_target_count && (n_options as i64) < req {
            return Ok(0);
        }
        Ok(req.min(n_options as i64))
    }

    pub(in crate::engine) fn choice_option_target_id(o: &ChoiceOption) -> Option<i64> {
        match o.leader_player_index {
            Some(l) => Some(leader_target_id(l)),
            None => o.entity_id,
        }
    }

    pub(in crate::engine) fn target_id_still_legal(&self, op: &Op, fid: u64, tid: i64) -> RuleResult<bool> {
        Ok(self.target_choice_options(op, fid)?.iter().any(|o| Self::choice_option_target_id(o) == Some(tid)))
    }

    fn set_auto_selected_targets(&mut self, op: &Op, fid: u64, options: Vec<ChoiceOption>, tc: i64) -> RuleResult {
        let selected: Vec<ChoiceOption> = if tc == 1 {
            vec![options[self.rng.choice_index(options.len())].clone()]
        } else if op.allow_duplicate_targets {
            (0..tc).map(|_| options[self.rng.choice_index(options.len())].clone()).collect()
        } else {
            self.rng.sample(&options, tc as usize)
        };
        let ids = selected
            .iter()
            .map(Self::choice_option_target_id)
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| EngineError::invariant("Selected target option has no target identity"))?;
        if op.target_key.is_some() && !produces_output_binding(op) {
            let controller = self.fr(fid)?.controller;
            let snaps = if op.target == TargetKind::OwnHand {
                ids.iter()
                    .map(|tid| {
                        let hi = self.find_hand_card_req(controller, Some(*tid))?;
                        Ok(Self::bound_hand_snapshot(controller, &self.p(controller).hand[hi]))
                    })
                    .collect::<RuleResult<Vec<_>>>()?
            } else {
                ids.iter().map(|tid| self.bound_target_snapshot(*tid)).collect::<RuleResult<Vec<_>>>()?
            };
            self.frm(fid)?.choices_mut().snapshots = Some(snaps);
        }
        let f = self.frm(fid)?;
        if tc == 1 {
            f.pending_target_id = Some(ids[0]);
        } else {
            f.pending_target_ids = ids;
        }
        Ok(())
    }

    pub(in crate::engine) fn request_target_choice(
        &mut self,
        op: &Op,
        fid: u64,
        options: Vec<ChoiceOption>,
        kind: ChoiceKind,
        prompt: &str,
    ) -> RuleResult<bool> {
        let tc = self.effective_target_count(op, fid, options.len())?;
        if tc <= 0 {
            return Ok(false);
        }
        if self.fr(fid)?.auto_resolve_choices {
            self.set_auto_selected_targets(op, fid, options, tc)?;
            return Ok(true);
        }
        let f = self.fr(fid)?;
        let (controller, cont) = (f.controller, ChoiceOrigin::effect(f));
        let rid = self.allocate_choice_request_id();
        self.state.present_choice(ChoiceRequest {
            player_index: controller,
            prompt: Str::owned(prompt),
            options,
            continuation_id: cont,
            choice_kind: kind,
            request_id: rid,
            target_count: tc,
            allow_duplicate_targets: op.allow_duplicate_targets,
            selected_options: vec![],
        })?;
        Ok(true)
    }

    pub(in crate::engine) fn choice_option_still_legal(
        &self,
        fid: u64,
        req: &ChoiceRequest,
        o: &ChoiceOption,
    ) -> RuleResult<bool> {
        let f = self.fr(fid)?;
        if f.next_index as usize >= f.operations.len() {
            return Ok(false);
        }
        let op = f.operations[f.next_index as usize].clone();
        if o.leader_player_index.is_some() {
            return Ok(self.target_choice_options(&op, fid)?.iter().any(|c| c.option_id == o.option_id));
        }
        if o.entity_id.is_none() {
            return Ok(true);
        }
        if req.choice_kind == ChoiceKind::Graveyard
            || o.option_id.starts_with("hand:")
            || o.option_id.starts_with("entity:")
        {
            return Ok(self.target_choice_options(&op, fid)?.iter().any(|c| c.option_id == o.option_id));
        }
        Ok(true)
    }
}
