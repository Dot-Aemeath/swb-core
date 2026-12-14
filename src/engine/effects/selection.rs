//! Chosen and random targets. A chosen target resumes the original
//! instruction. No RNG is consumed while waiting for the answer.
use super::*;

impl Engine {
    pub(super) fn resolve_selection(&mut self, fid: u64, op: &OpRef) -> RuleResult<Boundary> {
        let frame = self.fr(fid)?;
        if is_choice_target(op.target) && frame.pending_target_id.is_none() && frame.pending_target_ids.is_empty() {
            let options = self.target_choice_options(op, fid)?;
            if options.is_empty() {
                return Ok(Boundary::Advance);
            }
            let (kind, prompt) = match op.target {
                TargetKind::OwnGraveyardCard => (ChoiceKind::Graveyard, format!("为 {} 从墓地选择目标", frame.source_name)),
                TargetKind::OwnHand => (ChoiceKind::Hand, format!("为 {} 选择目标", frame.source_name)),
                _ => (ChoiceKind::Board, format!("为 {} 选择目标", frame.source_name)),
            };
            if !self.request_target_choice(op, fid, options, kind, &prompt)? {
                return Ok(Boundary::Advance);
            }
            if self.state.pending_choice().is_some() {
                return Ok(Boundary::Choice);
            }
        }
        let frame = self.frm(fid)?;
        let snapshots = frame.take_target_snapshots();
        if !frame.pending_target_ids.is_empty() {
            let ids = std::mem::take(&mut frame.pending_target_ids);
            return self.resolve_selected_group(fid, op, ids, snapshots);
        }
        let id = frame.pending_target_id.take();
        self.resolve_single(fid, op, id, snapshots)
    }

    fn resolve_selected_group(
        &mut self,
        fid: u64,
        op: &OpRef,
        ids: Vec<i64>,
        snapshots: Option<Vec<BoundTargetSnapshot>>,
    ) -> RuleResult<Boundary> {
        let input_key = op.target_key.as_ref().filter(|_| !produces_output_binding(op));
        if let Some(key) = input_key {
            self.bind_targets(fid, key, &ids, op, snapshots.clone())?;
        }
        let mut legal_ids = Vec::new();
        let mut legal_snaps = Vec::new();
        self.in_group(fid, |game| {
            for (index, &id) in ids.iter().enumerate() {
                if !game.target_id_still_legal(op, fid, id)? {
                    continue;
                }
                if input_key.is_some() {
                    legal_ids.push(id);
                    if let Some(items) = &snapshots {
                        legal_snaps.push(items[index].clone());
                    }
                }
                game.checked_execute(op, fid, Some(id))?;
            }
            Ok(())
        })?;
        if let Some(key) = input_key {
            if legal_ids.len() != ids.len() {
                self.bind_targets(fid, key, &legal_ids, op, snapshots.map(|_| legal_snaps))?;
            }
        }
        Ok(Boundary::Group)
    }

    fn resolve_single(
        &mut self,
        fid: u64,
        op: &OpRef,
        id: Option<i64>,
        snapshots: Option<Vec<BoundTargetSnapshot>>,
    ) -> RuleResult<Boundary> {
        if let Some(key) = op.target_key.as_ref().filter(|_| !produces_output_binding(op)) {
            let Some(target) = id else {
                return Err(EngineError::invariant("target_key requires a resolved board or hand entity"));
            };
            if snapshots.is_none() && self.try_find_board_entity(target).is_none() {
                return Err(EngineError::invariant("target_key requires a resolved board or hand entity"));
            }
            self.bind_targets(fid, key, &[target], op, snapshots)?;
        }
        self.checked_execute(op, fid, id)?;
        Ok(Boundary::Single)
    }

    pub(super) fn resolve_random(&mut self, fid: u64, op: &OpRef, state: Partial) -> RuleResult<Boundary> {
        let frame = self.fr(fid)?;
        let controller = frame.controller;
        match op.target {
            TargetKind::RandomOwnGraveyardCard => {
                let candidates = graveyard_candidates(op, controller, &self.state.players);
                if candidates.is_empty() {
                    return Ok(Boundary::Advance);
                }
                let id = candidates[self.rng.choice_index(candidates.len())].entity_id;
                return self.resolve_single(fid, op, Some(id), None);
            }
            TargetKind::RandomOwnHand | TargetKind::RandomEnemyHand => {
                let (owner, idx) = hand_candidates(op, controller, &self.state.players, frame.source_entity_id);
                if idx.is_empty() {
                    return Ok(Boundary::Advance);
                }
                let pick = idx[self.rng.choice_index(idx.len())];
                let id = self.p(owner).hand[pick].entity_id;
                self.checked_execute(op, fid, Some(id))?;
                return Ok(Boundary::Events);
            }
            _ => {}
        }
        let mut ids = self.filtered_board_targets(fid, op, state)?;
        if op.exclude_attack_target {
            if let Some(id) = frame.attack_target_entity_id {
                ids.retain(|&e| e != id);
            }
        }
        if let Some(excluded) = op.exclude_target_key.as_deref().and_then(|key| frame.binding_snapshots(key)) {
            ids.retain(|e| !excluded.iter().any(|s| s.entity_id == *e));
        }
        if op.target == TargetKind::RandomAnyUnitOrLeader {
            ids.push(leader_target_id(controller));
        }
        if matches!(op.target, TargetKind::RandomAnyUnitOrLeader | TargetKind::RandomEnemyUnitOrLeader) {
            ids.push(leader_target_id(1 - controller));
        }
        let mut count = self.resolved_target_count(op, fid)?;
        if count <= 0 || ids.is_empty() {
            return Ok(Boundary::Advance);
        }
        if !op.allow_duplicate_targets {
            count = count.min(ids.len() as i64);
        }
        if count == 1 {
            let id = ids[self.rng.choice_index(ids.len())];
            return self.resolve_single(fid, op, Some(id), None);
        }
        let selected = if op.allow_duplicate_targets {
            (0..count).map(|_| ids[self.rng.choice_index(ids.len())]).collect()
        } else {
            self.rng.sample(&ids, count as usize)
        };
        if let Some(key) = &op.target_key {
            self.bind_targets(fid, key, &selected, op, None)?;
        }
        self.hit_board_or_leaders(fid, op, selected)
    }
}
