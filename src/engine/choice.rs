//! A single validated answer either leaves a shorter request or resumes
//! the frame that made it. Never interpret an answer against a new frame.
use super::effects::produces_output_binding;
use super::*;

impl Engine {
    pub(super) fn perform_choose(&mut self, option_id: &str) -> RuleResult {
        let req = self.state.pending_choice().ok_or_else(|| EngineError::invariant("authorized choice is missing"))?;
        let Some(i) = req.options.iter().position(|o| o.option_id.as_str() == option_id) else {
            return reject("Choice option is invalid");
        };
        let fid = match req.continuation_id {
            ChoiceOrigin::Mulligan => return self.answer_mulligan(req.player_index, i),
            ChoiceOrigin::Fusion { .. } => return self.answer_fusion(i),
            ChoiceOrigin::Effect { frame, operation, .. } => {
                if !req.matches_frame(self.state.effect_stack.last()) {
                    return Err(EngineError::internal_box(format!(
                        "request {} lost effect frame {frame} at operation {operation}",
                        req.request_id
                    )));
                }
                Some(frame)
            }
            ChoiceOrigin::Scenario(_) => self.state.effect_stack.last().map(|f| f.fid),
        };
        let mut req = self.state.take_choice()?;
        let option = req.options[i].clone();
        if let Some(fid) = fid {
            match req.choice_kind {
                ChoiceKind::Mode => {
                    req.selected_options.push(option);
                    if (req.selected_options.len() as i64) < req.target_count {
                        self.continue_selection(req, i)?;
                        return Ok(());
                    }
                    let ids: Vec<_> = req.selected_options.into_iter().map(|s| s.option_id).collect();
                    self.resolve_choose_one_choice(fid, &ids)?;
                }
                ChoiceKind::Confirm => {
                    if option.option_id.as_str() == "optional:yes" {
                        self.frm(fid)?.choices_mut().accepted = true;
                        let parent = self.fr(fid)?.clone();
                        let ops = parent
                            .choices()
                            .optional
                            .clone()
                            .ok_or_else(|| EngineError::invariant("optional request has no operations"))?;
                        let label = format!("{}/optional", parent.label);
                        self.queue_effects_from_frame(&parent, ops, &label, None)?;
                    } else {
                        let all_optional = self.fr(fid)?.operations.iter().all(|op| op.kind == EffectKind::Optional);
                        self.frm(fid)?.choices_mut().declined = Some(all_optional);
                    }
                }
                _ => {
                    let multi = req.target_count > 1 || !req.selected_options.is_empty();
                    let target = Self::choice_option_target_id(&option);
                    if !self.choice_option_still_legal(fid, &req, &option)? {
                        // The last pick may have invalidated the group.
                        self.skip_invalid_selection(fid)?;
                    } else if multi {
                        let Some(id) = target else {
                            return Err(EngineError::internal_box("Multi-target choice option has no target identity"));
                        };
                        let snapshot = self.bound_choice_snapshot(fid, &req, id)?;
                        self.frm(fid)?.choices_mut().snapshots.get_or_insert_with(Vec::new).push(snapshot);
                        req.selected_options.push(option);
                        if (req.selected_options.len() as i64) < req.target_count {
                            self.continue_selection(req, i)?;
                            return Ok(());
                        }
                        self.frm(fid)?.pending_target_ids = req
                            .selected_options
                            .iter()
                            .map(|o| {
                                Self::choice_option_target_id(o)
                                    .ok_or_else(|| EngineError::invariant("Missing target identity"))
                            })
                            .collect::<RuleResult<Vec<_>>>()?;
                    } else {
                        self.frm(fid)?.pending_target_id = target;
                        let frame = self.fr(fid)?;
                        let op = frame
                            .operations
                            .get(frame.next_index as usize)
                            .ok_or_else(|| EngineError::invariant("choice operation is no longer active"))?;
                        if let Some(id) = target {
                            if op.target_key.is_some() && !produces_output_binding(op) {
                                let snap = self.bound_choice_snapshot(fid, &req, id)?;
                                self.frm(fid)?.choices_mut().snapshots = Some(vec![snap]);
                            }
                        }
                    }
                }
            }
        }
        if !self.state.effect_stack.is_empty() {
            self.continue_effects()?;
        }
        self.try_spellboost_hand()?;
        Ok(())
    }

    fn continue_selection(&mut self, mut req: ChoiceRequest, i: usize) -> RuleResult {
        if !req.allow_duplicate_targets {
            req.options.remove(i);
        }
        if req.options.is_empty() {
            return Err(EngineError::invariant("Multi-choice request has no remaining legal options"));
        }
        req.request_id = self.allocate_choice_request_id();
        self.state.present_choice(req)?;
        Ok(())
    }
}
