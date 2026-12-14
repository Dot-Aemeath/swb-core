//! Snapshot membership before the first hit. Recheck that each object
//! is still in its required zone before applying the next hit.
use super::*;

impl Engine {
    /// Nested processing must stop at this frame until all targets in
    /// the group have been visited.
    #[inline]
    pub(super) fn in_group(&mut self, fid: u64, apply: impl FnOnce(&mut Self) -> RuleResult) -> RuleResult {
        if self.fr(fid)?.defer_stabilize {
            return Err(EngineError::invariant("target group already active on this frame"));
        }
        self.frm(fid)?.defer_stabilize = true;
        let result = apply(self);
        self.frm(fid)?.defer_stabilize = false;
        result
    }

    pub(super) fn resolve_previous(&mut self, fid: u64, op: &OpRef) -> RuleResult<Boundary> {
        let Some(key) = &op.target_key else {
            return Err(EngineError::invariant("PREVIOUS_TARGET requires a bound target_key"));
        };
        let f = self.fr(fid)?;
        let Some(targets) = f.binding_ids(key).filter(|ids| !ids.is_empty()) else {
            // An empty second half still closes paired destruction (10954110).
            let paired = f.next_index > 0 && f.operations[f.next_index as usize - 1].simultaneous_with_next;
            return Ok(if paired { Boundary::Group } else { Boundary::Advance });
        };
        self.in_group(fid, |game| {
            for id in targets {
                if game.previous_target_still_legal(fid, key, id, op)? {
                    game.checked_execute(op, fid, Some(id))?;
                }
            }
            Ok(())
        })?;
        Ok(Boundary::Previous)
    }

    pub(super) fn filtered_board_targets(&self, fid: u64, op: &Op, state: Partial) -> RuleResult<Vec<i64>> {
        let f = self.fr(fid)?;
        let mut ids = target_candidates(op, f.controller, &self.state.players, f.source_entity_id);
        if state == Partial::DependsOnTarget {
            let count = f.fusion_materials.len() as i64;
            ids.retain(|&id| self.target_conditions_met(&op.conditions, id, f.controller, f.source_entity_id, count));
        }
        Ok(ids)
    }

    pub(super) fn hit_board_or_leaders(&mut self, fid: u64, op: &OpRef, ids: Vec<i64>) -> RuleResult<Boundary> {
        self.in_group(fid, |game| {
            for id in ids {
                if is_leader_target_id(Some(id)) || game.try_find_board_entity(id).is_some() {
                    game.checked_execute(op, fid, Some(id))?;
                }
            }
            Ok(())
        })?;
        Ok(Boundary::Group)
    }

    pub(super) fn resolve_all(&mut self, fid: u64, op: &OpRef, state: Partial) -> RuleResult<Boundary> {
        let owner = self.fr(fid)?.controller;
        use TargetKind::*;
        Ok(match op.target {
            AllOwnGraveyardCards => self.all_graveyard(fid, op, owner)?,
            AllOwnEmblems => self.all_emblems(fid, op, owner)?,
            AllOwnHand | AllEnemyHand => self.all_hand(fid, op, owner, state)?,
            AllLeaders => {
                let ids = leader_target_ids(op, &self.state.players);
                self.in_group(fid, |game| {
                    for id in ids {
                        game.checked_execute(op, fid, Some(id))?;
                    }
                    Ok(())
                })?;
                Boundary::Group
            }
            AllEnemyUnitsAndLeader => {
                let enemy = 1 - owner;
                let mut ids: Vec<_> = self.p(enemy).board.iter().filter(|e| e.is_unit()).map(|e| e.entity_id()).collect();
                ids.push(leader_target_id(enemy));
                self.in_group(fid, |game| {
                    for id in ids {
                        if id < 0 || game.p(enemy).board.iter().any(|e| e.entity_id() == id) {
                            game.checked_execute(op, fid, Some(id))?;
                        }
                    }
                    Ok(())
                })?;
                Boundary::Group
            }
            _ => {
                let ids = self.filtered_board_targets(fid, op, state)?;
                if ids.is_empty() {
                    Boundary::Advance
                } else {
                    self.hit_board_or_leaders(fid, op, ids)?
                }
            }
        })
    }

    fn all_graveyard(&mut self, fid: u64, op: &OpRef, owner: i64) -> RuleResult<Boundary> {
        let ids: Vec<_> = graveyard_candidates(op, owner, &self.state.players).iter().map(|g| g.entity_id).collect();
        if ids.is_empty() {
            return Ok(Boundary::Advance);
        }
        self.in_group(fid, |game| {
            for id in ids {
                if game.p(owner).graveyard.iter().any(|g| g.entity_id == id) {
                    game.checked_execute(op, fid, Some(id))?;
                }
            }
            // Unlike board targets, this window is drained with the
            // graveyard iteration frame still protected.
            game.settle()?;
            Ok(())
        })?;
        Ok(Boundary::Advance)
    }

    fn all_emblems(&mut self, fid: u64, op: &OpRef, owner: i64) -> RuleResult<Boundary> {
        let ids: Vec<_> = self
            .p(owner)
            .emblems
            .iter()
            .filter(|e| e.countdown.is_some() && op.emblem_id.as_ref().is_none_or(|id| *id == e.emblem_id))
            .map(|e| e.entity_id)
            .collect();
        if ids.is_empty() {
            return Ok(Boundary::Advance);
        }
        self.in_group(fid, |game| {
            for id in ids {
                if game.p(owner).emblems.iter().any(|e| e.entity_id == id) {
                    game.checked_execute(op, fid, Some(id))?;
                }
            }
            Ok(())
        })?;
        Ok(Boundary::Events)
    }

    fn all_hand(&mut self, fid: u64, op: &OpRef, controller: i64, state: Partial) -> RuleResult<Boundary> {
        if op.hand_filter.is_some() && state == Partial::True {
            let owner = if op.target == TargetKind::AllOwnHand { controller } else { 1 - controller };
            self.record_copy_filter(owner, controller, op, fid)?;
        }
        let sid = self.fr(fid)?.source_entity_id;
        let (owner, indices) = hand_candidates(op, controller, &self.state.players, sid);
        if indices.is_empty() {
            return Ok(Boundary::Advance);
        }
        let hand = &self.p(owner).hand;
        let ids: Vec<_> = indices.iter().map(|&i| hand[i].entity_id).collect();
        if let Some(key) = &op.target_key {
            if matches!(op.kind, EffectKind::Discard | EffectKind::ReturnToDeck) && op.target == TargetKind::AllOwnHand {
                let snapshots = indices.iter().map(|&i| Self::bound_hand_snapshot(owner, &hand[i])).collect();
                self.bind_targets(fid, key, &ids, op, Some(snapshots))?;
            }
        }
        self.in_group(fid, |game| {
            for id in ids {
                game.checked_execute(op, fid, Some(id))?;
            }
            Ok(())
        })?;
        Ok(Boundary::Advance)
    }
}
