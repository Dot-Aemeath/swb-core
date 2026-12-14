//! A binding preserves the identities and the values captured at selection.
use super::*;

pub fn produces_output_binding(op: &Op) -> bool {
    use EffectKind::*;
    matches!(
        op.kind,
        Summon
            | SummonExactCopy
            | SummonHandCopy
            | SummonFromDeck
            | SummonDestroyedAmulets
            | Draw
            | DrawFiltered
            | Reanimate
            | AddCard
            | CopyRandomEnemyDeckToHand
    ) || (op.kind == Destroy && op.bind_successful_targets)
}
pub fn expression_bindings_available(e: Option<&ValueExpression>, b: &TargetBindings) -> bool {
    let e = match e {
        None => return true,
        Some(e) => e,
    };
    let get = |k: &Option<Str>| -> Option<&Vec<BoundTargetSnapshot>> {
        let key: &str = k.as_deref().unwrap_or("");
        b.get(key).map(|item| &item.snapshots)
    };
    match e.etype {
        ExprType::BoundTargetCount => {
            // `binding_key not in bindings` (None key never present)
            let present = match &e.binding_key {
                None => false,
                Some(k) => b.get(k).is_some(),
            };
            if !present {
                return false;
            }
        }
        ExprType::BoundCardCost | ExprType::BoundTargetHealth if get(&e.binding_key).map_or(0, |v| v.len()) != 1 => {
            return false;
        }
        _ => {}
    }
    e.values.iter().all(|v| expression_bindings_available(Some(v), b))
}
impl Engine {
    pub(in crate::engine) fn previous_target_still_legal(
        &self,
        fid: u64,
        key: &str,
        tid: i64,
        consuming: &Op,
    ) -> RuleResult<bool> {
        let f = self.fr(fid)?;
        let binding = f.target_bindings.get(key);
        let bop = binding.map(|b| &b.operation);
        let snap = binding.and_then(|b| b.snapshots.iter().find(|s| s.entity_id == tid));
        if let Some(b) = &bop {
            if matches!(
                b.kind,
                EffectKind::Draw | EffectKind::DrawFiltered | EffectKind::AddCard | EffectKind::CopyRandomEnemyDeckToHand
            ) {
                return Ok(match &snap {
                    Some(s) if &*s.zone == "hand" => self.p(s.controller).hand.iter().any(|c| c.entity_id == tid),
                    _ => false,
                });
            }
        }
        if let Some(s) = &snap {
            if &*s.zone == "hand"
                && (consuming.kind != EffectKind::ReturnToDeck || s.controller == f.controller)
                && matches!(
                    consuming.kind,
                    EffectKind::AddKeyword
                        | EffectKind::BuffHandCard
                        | EffectKind::RemoveLastWords
                        | EffectKind::ChangeCost
                        | EffectKind::GrantLastWords
                        | EffectKind::GrantEffectDestroyImmunity
                        | EffectKind::SummonFromHand
                        | EffectKind::Discard
                        | EffectKind::ReturnToDeck
                )
            {
                return Ok(self.p(s.controller).hand.iter().any(|c| c.entity_id == tid));
            }
        }
        if matches!(
            consuming.kind,
            EffectKind::BanishSameName | EffectKind::DestroySameName | EffectKind::CopyToHand | EffectKind::SummonCopy
        ) {
            return Ok(snap.is_some());
        }
        let Some(current) = self.try_find_board_entity(tid) else { return Ok(false) };
        // A follow-up on the same object is not another target selection.
        // In particular, silencing Lloyd must not let a second Lloyd cancel
        // the damage. Keep the existing replacement checks after a transform.
        if snap.as_ref().and_then(|s| s.board_object.as_ref()).is_some_and(|o| o.oid == current.oid()) {
            return Ok(true);
        }
        let b = match bop {
            None => return Ok(true),
            Some(b) => b,
        };
        if matches!(
            b.kind,
            EffectKind::Summon
                | EffectKind::SummonExactCopy
                | EffectKind::SummonHandCopy
                | EffectKind::SummonFromDeck
                | EffectKind::SummonDestroyedAmulets
                | EffectKind::Reanimate
                | EffectKind::EvolveUnit
                | EffectKind::SuperEvolveUnit
        ) {
            return Ok(true);
        }
        let want = format!("entity:{tid}");
        Ok(self.target_choice_options(b, fid)?.iter().any(|o| *o.option_id == *want))
    }

    pub(in crate::engine) fn bind_targets(
        &mut self,
        fid: u64,
        key: &Str,
        ids: &[i64],
        op: &OpRef,
        snapshots: Option<Vec<BoundTargetSnapshot>>,
    ) -> RuleResult {
        let snaps = match snapshots {
            Some(s) => s,
            None => ids.iter().map(|&t| self.bound_target_snapshot(t)).collect::<RuleResult<Vec<_>>>()?,
        };
        if !snaps.iter().map(|s| s.entity_id).eq(ids.iter().copied()) {
            return Err(EngineError::invariant("Bound target snapshots do not match target IDs"));
        }
        self.frm(fid)?.target_bindings.bind(key.clone(), op.clone(), snaps);
        Ok(())
    }

    pub(in crate::engine) fn bound_target_snapshot(&self, tid: i64) -> RuleResult<BoundTargetSnapshot> {
        let e = self.find_board_entity(Some(tid))?;
        let d = e.definition();
        Ok(BoundTargetSnapshot {
            entity_id: tid,
            board_object: Some(crate::val::ObjRef::of(e)),
            controller: self.entity_owner(tid)?,
            zone: "board".into(),
            card_id: d.card_id,
            card_type: e.effective_card_type().into(),
            card_name: d.name.clone(),
            cost: e.effective_base_cost(),
            definition: d,
            attack: e.as_unit().map(|u| u.attack),
        })
    }

    pub(in crate::engine) fn bound_choice_snapshot(
        &self,
        fid: u64,
        req: &ChoiceRequest,
        tid: i64,
    ) -> RuleResult<BoundTargetSnapshot> {
        let controller = self.fr(fid)?.controller;
        Ok(match req.choice_kind {
            ChoiceKind::Hand => match self.p(controller).hand.iter().find(|c| c.entity_id == tid) {
                None => return Err(EngineError::invariant("Selected hand target is no longer present")),
                Some(c) => Self::bound_hand_snapshot(controller, c),
            },
            ChoiceKind::Graveyard => match self.p(controller).graveyard.iter().find(|c| c.entity_id == tid) {
                None => return Err(EngineError::invariant("Selected graveyard target is no longer present")),
                Some(g) => Self::bound_graveyard_snapshot(g, None),
            },
            _ => self.bound_target_snapshot(tid)?,
        })
    }

    pub(in crate::engine) fn bound_hand_snapshot(controller: i64, c: &HandCard) -> BoundTargetSnapshot {
        BoundTargetSnapshot {
            entity_id: c.entity_id,
            board_object: None,
            controller,
            zone: "hand".into(),
            card_id: c.card_id(),
            card_type: c.definition.card_type.clone(),
            card_name: c.definition.name.clone(),
            cost: c.current_cost(),
            definition: c.definition,
            attack: c.attack(),
        }
    }

    pub(in crate::engine) fn bound_graveyard_snapshot(g: &GraveyardCard, cost: Option<i64>) -> BoundTargetSnapshot {
        BoundTargetSnapshot {
            entity_id: g.entity_id,
            board_object: None,
            controller: g.owner,
            zone: "graveyard".into(),
            card_id: g.definition.card_id,
            card_type: g.definition.card_type.clone(),
            card_name: g.definition.name.clone(),
            cost: cost.unwrap_or(g.definition.cost),
            definition: g.definition,
            attack: g.definition.attack,
        }
    }

    pub(in crate::engine) fn bound_expression_inputs_available(&self, op: &Op, fid: u64) -> RuleResult<bool> {
        let b = &self.fr(fid)?.target_bindings;
        Ok(expression_bindings_available(op.amount_expr.as_ref(), b)
            && expression_bindings_available(op.secondary_expr.as_ref(), b))
    }
}

pub fn set_kv<V>(v: &mut Vec<(Str, V)>, key: &Str, val: V) {
    if let Some(slot) = v.iter_mut().find(|(k, _)| k == key) {
        slot.1 = val;
    } else {
        v.push((key.clone(), val));
    }
}
