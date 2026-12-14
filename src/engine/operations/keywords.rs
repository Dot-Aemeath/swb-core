//! Keyword and ability changes on existing cards.
use super::*;

fn rt_strict(name: &str) -> RuleResult<Rt> {
    Ok(match Rt::from_name_normalized(name) {
        Some(r) => r,
        None => {
            return Err(EngineError::invariant(format!(
                "ValueError: Keyword {name:?} is not a supported runtime unit keyword"
            )))
        }
    })
}

impl Engine {
    pub(super) fn execute_evolve_unit_op(&mut self, _fid: u64, target_id: Option<i64>, sup: bool) -> RuleResult {
        let tid = match target_id {
            Some(t) if self.try_find_board_entity(t).is_some() => t,
            _ => return Ok(()),
        };
        match self.find_board_entity(Some(tid))? {
            BoardCard::Unit(u) if !u.evolved => {}
            _ => return Ok(()),
        }
        let owner = self.entity_owner(tid)?;
        self.apply_evolution_state(tid, owner, sup, "effect", false)?;
        Ok(())
    }

    pub(super) fn execute_keyword_change(
        &mut self,
        effect: &OpRef,
        fid: u64,
        target_id: Option<i64>,
        add: bool,
    ) -> RuleResult {
        let kw = match &effect.keyword {
            None => return Err(EngineError::invariant(format!("{} requires a keyword", effect.kind.as_str()))),
            Some(k) => k.clone(),
        };
        let f = self.fr(fid)?;
        let hand_listener = f.hand_listener();
        let in_hand_listener = hand_listener.is_some();
        let resolved = if effect.target == TargetKind::SelfTarget {
            if in_hand_listener {
                hand_listener.map(|a| a.source.entity)
            } else {
                f.source_entity_id
            }
        } else {
            target_id
        };
        let controller = f.controller;
        let hand_required = matches!(
            effect.target,
            TargetKind::OwnHand
                | TargetKind::RandomOwnHand
                | TargetKind::RandomEnemyHand
                | TargetKind::AllOwnHand
                | TargetKind::AllEnemyHand
        ) || (effect.target == TargetKind::SelfTarget && in_hand_listener);
        let mut hand_target: Option<(i64, usize)> = None;
        if hand_required || effect.target == TargetKind::PreviousTarget {
            let found = resolved.and_then(|id| (0..2).find_map(|o| self.find_hand_card(o, id).map(|i| (o, i))));
            match found {
                Some(x) => hand_target = Some(x),
                None => {
                    if hand_required {
                        match resolved {
                            None => return Err(EngineError::invariant("A hand target is required")),
                            Some(id) => return Err(EngineError::invariant(format!("Hand entity {id} does not exist"))),
                        }
                    }
                }
            }
        }
        let lifetime = ModifierLifetime::for_effect(effect.duration, controller, self.state.active_player());
        let rt = rt_strict(&kw)?;
        if let Some((o, i)) = hand_target {
            let public = add && self.public_hand_grant(f, effect, o, i);
            let c = &mut self.pm(o).hand[i];
            if !c.definition.is_follower {
                return Err(EngineError::invariant("Keyword target must be a follower"));
            }
            if add {
                c.add_keyword(rt, lifetime);
                if public {
                    c.public_runtime_mut().abilities.added |= rt.bit();
                }
            } else {
                c.remove_keyword(rt, lifetime);
            }
            return Ok(());
        }
        let id = match resolved {
            None => return Err(EngineError::invariant("A board entity target is required")),
            Some(i) => i,
        };
        let u = match self.find_board_entity_mut(id)? {
            BoardCard::Unit(u) => u,
            _ => return Err(EngineError::invariant("Keyword target must be a follower")),
        };
        if add {
            let visible = !effect.conditions.is_empty() && !u.has_keyword(&kw);
            u.add_keyword(rt, lifetime);
            if visible && u.has_keyword(&kw) {
                self.note_unique_payoff(controller, effect);
            }
        } else {
            u.remove_keyword(rt, lifetime);
        }
        Ok(())
    }

    pub(super) fn execute_remove_all_abilities(&mut self, fid: u64, target_id: Option<i64>) -> RuleResult {
        let tid = self.find_board_entity(target_id)?.entity_id();
        let u = match self.find_board_entity_mut(tid)? {
            BoardCard::Unit(u) => u,
            _ => return Err(EngineError::invariant("remove_all_abilities target must be a follower")),
        };
        u.remove_all_abilities();
        let cid = u.definition.card_id;
        let f = self.fr(fid)?;
        let mut ev = GameEvent::new(EventType::FollowerAbilitiesRemoved, f.controller);
        ev.source_id = f.source_entity_id;
        ev.target_id = Some(tid);
        ev.metadata = dict! {"card_id" => cid};
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_remove_last_words(&mut self, fid: u64, target_id: Option<i64>) -> RuleResult {
        // A bound hand follower loses Last Words when it is played later.
        if let Some(t) = target_id {
            let hit = (0..2i64).find_map(|pi| self.find_hand_card(pi, t).map(|i| (pi, i)));
            if let Some((pi, i)) = hit {
                let frame = self.fr(fid)?;
                let public = frame
                    .operations
                    .iter()
                    .any(|op| op.kind == EffectKind::RemoveLastWords && self.public_hand_grant(frame, op, pi, i));
                let hc = &mut self.pm(pi).hand[i];
                if !hc.definition.is_follower {
                    return Err(EngineError::invariant("remove_last_words hand target must be a follower"));
                }
                hc.last_words_removed = true;
                if public {
                    hc.public_runtime_mut().abilities.last_words_removed = true;
                }
                return Ok(());
            }
        }
        let tid = self.find_board_entity(target_id)?.entity_id();
        let u = match self.find_board_entity_mut(tid)? {
            BoardCard::Unit(u) => u,
            _ => return Err(EngineError::invariant("remove_last_words target must be a follower")),
        };
        u.last_words_removed = true;
        let cid = u.definition.card_id;
        let f = self.fr(fid)?;
        let mut ev = GameEvent::new(EventType::FollowerLastWordsRemoved, f.controller);
        ev.source_id = f.source_entity_id;
        ev.target_id = Some(tid);
        ev.metadata = dict! {"card_id" => cid};
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_add_random_keywords(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        if effect.keywords.is_empty() || effect.amount > effect.keywords.len() as i64 {
            return Err(EngineError::invariant("add_random_keywords requires enough keyword candidates"));
        }
        let picked = self.rng.sample(&effect.keywords, effect.amount.max(0) as usize);
        for k in picked {
            let mut o = (**effect).clone();
            o.kind = EffectKind::AddKeyword;
            o.keyword = Some(k);
            o.keywords = vec![];
            self.execute_keyword_change(&OpRef::new(o), fid, target_id, true)?;
        }
        Ok(())
    }

    pub(super) fn execute_spellboost_hand(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let amount = effect.amount;
        if amount <= 0 {
            return Ok(());
        }
        let tid = match target_id {
            None => return Ok(()),
            Some(t) => t,
        };
        let f = self.fr(fid)?;
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let hi = self.find_hand_card_req(controller, Some(tid))?;
        let public = effect.target == TargetKind::AllOwnHand && effect.hand_filter.is_none();
        self.record_private_hand_change(controller, effect);
        self.spellboost_hand_card(controller, hi, amount, scid, seid, public)?;
        Ok(())
    }
}
