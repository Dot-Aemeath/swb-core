//! Fusion eligibility, material selection and result resolution.
use super::*;
use crate::dict;
use crate::eval::deck_filter_matches;
use crate::val::Val;

/// Validation and form selection are read-only. No hand slots move before
/// every selected entity has been checked against the same definition.
struct FusionPlan {
    selected: Vec<i64>,
    materials: Vec<Card>,
    replacement: Option<(Card, bool)>,
}

impl Engine {
    pub fn fusion_material_candidates(&self, pi: i64, fusion_entity_id: i64) -> Vec<usize> {
        let p = self.p(pi);
        let Some(card) = p.hand.iter().find(|c| c.entity_id == fusion_entity_id) else {
            return vec![];
        };
        let def = match rb().fusion_for(card.card_id()) {
            None => return vec![],
            Some(d) => d,
        };
        Self::material_positions(&p.hand, fusion_entity_id, def).collect()
    }

    fn material_positions<'a>(
        hand: &'a [HandCard],
        subject: i64,
        def: &'a FusionDefinition,
    ) -> impl Iterator<Item = usize> + 'a {
        hand.iter()
            .enumerate()
            .filter(move |(_, c)| c.entity_id != subject && deck_filter_matches(&def.material_filter, c.definition))
            .map(|(i, _)| i)
    }

    fn fusion_definition(&self, card: &HandCard) -> Result<&'static FusionDefinition, &'static str> {
        if !card.definition.flags.fusion {
            return Err("Card has no structured fusion definition");
        }
        if card.fusion_used_turn == Some(self.turn()) {
            return Err("This card has already fused this turn");
        }
        rb().fusion_for(card.card_id()).ok_or("Card has no structured fusion definition")
    }

    pub fn fusion_transform_result<'a>(def: &'a FusionDefinition, mats: &[Card]) -> Option<&'a FusionTransformResult> {
        let total = mats.len() as i64;
        let cost: i64 = mats.iter().map(|c| c.cost).sum();
        let mut ids: Vec<i64> = mats.iter().map(|c| c.card_id).collect();
        ids.sort();
        ids.dedup();
        let distinct = ids.len() as i64;
        for r in &def.transform_results {
            if r.min_total_materials.is_some_and(|m| total < m) {
                continue;
            }
            if r.max_total_materials.is_some_and(|m| total > m) {
                continue;
            }
            if r.min_total_material_cost.is_some_and(|m| cost < m) {
                continue;
            }
            if r.max_total_material_cost.is_some_and(|m| cost > m) {
                continue;
            }
            if r.min_distinct_material_cards.is_some_and(|m| distinct < m) {
                continue;
            }
            if let Some(f) = &r.material_filter {
                match r.material_match.as_str() {
                    "all" if !mats.iter().all(|&c| deck_filter_matches(f, c)) => continue,
                    "any" if !mats.iter().any(|&c| deck_filter_matches(f, c)) => continue,
                    _ => {}
                }
            }
            return Some(r);
        }
        None
    }

    pub fn can_begin_fusion(&self, pi: i64, hand_index: usize) -> bool {
        let Some(p) = self.state.players.get(pi as usize) else { return false };
        let Some(card) = p.hand.get(hand_index) else { return false };
        let Ok(def) = self.fusion_definition(card) else { return false };
        let needed = def.min_materials.max(0) as usize;
        Self::material_positions(&p.hand, card.entity_id, def).take(needed).count() == needed
    }

    fn fusion_material_option(card: &HandCard) -> ChoiceOption {
        ChoiceOption {
            option_id: format!("hand:{}", card.entity_id).into(),
            label: card.definition.name.clone(),
            entity_id: Some(card.entity_id),
            leader_player_index: None,
        }
    }

    pub(super) fn perform_begin_fusion(&mut self, fusion_entity_id: i64) -> RuleResult {
        let cp = self.current_player();
        let idx = match self.p(cp).hand.iter().position(|c| c.entity_id == fusion_entity_id) {
            Some(i) => i,
            None => return reject("Fusion card is not in hand"),
        };
        let card = &self.p(cp).hand[idx];
        let def = self.fusion_definition(card).map_err(EngineError::illegal_box)?;
        let cands: Vec<_> = Self::material_positions(&self.p(cp).hand, fusion_entity_id, def).collect();
        if (cands.len() as i64) < def.min_materials {
            return reject("Not enough legal fusion materials");
        }
        let maximum = (cands.len() as i64).min(def.max_materials.unwrap_or(cands.len() as i64));
        let mut options: Vec<ChoiceOption> =
            cands.iter().map(|&i| Self::fusion_material_option(&self.p(cp).hand[i])).collect();
        options.push(ChoiceOption::simple("fusion:cancel", "取消融合"));
        let name = card.definition.name.clone();
        let rid = self.allocate_choice_request_id();
        self.state.present_choice(ChoiceRequest {
            player_index: cp,
            prompt: format!("为 {name} 选择融合材料").into(),
            options,
            continuation_id: ChoiceOrigin::Fusion { card_in_hand: fusion_entity_id },
            choice_kind: ChoiceKind::Fusion,
            request_id: rid,
            target_count: maximum,
            allow_duplicate_targets: false,
            selected_options: vec![],
        })?;
        Ok(())
    }

    fn material_record(&self, pi: i64, id: i64) -> RuleResult<&FusionMaterial> {
        // The owner of a copied card may differ from the material owner.
        for player in [pi, 1 - pi] {
            if let Some(m) = self.p(player).fusion_materials.iter().rev().find(|m| m.entity_id == id) {
                if m.owner != player {
                    return Err(EngineError::internal_box(format!("Fusion material {id} has an invalid owner")));
                }
                return Ok(m);
            }
        }
        Err(EngineError::internal_box(format!("Fusion material record {id} is missing")))
    }

    /// Direct Rust callers must supply the current request. The policy
    /// pathway already resolved the index against the live request.
    pub fn resolve_fusion_choice(&mut self, option_id: &str, req: ChoiceRequest) -> Result<(), EngineError> {
        if self.state.pending_choice() != Some(&req) || req.choice_kind != ChoiceKind::Fusion {
            return Err(*EngineError::illegal_box("Stale fusion request"));
        }
        self.choose(req.player_index, option_id)?;
        Ok(())
    }

    pub(super) fn answer_fusion(&mut self, i: usize) -> RuleResult {
        let req = self.state.pending_choice().ok_or_else(|| EngineError::invariant("missing fusion selection"))?;
        let pi = req.player_index;
        let Some(fidx) = req.fusion_source_slot(&self.p(pi).hand) else {
            return reject("Fusion request has no matching card in hand");
        };
        let fusion_eid = self.p(pi).hand[fidx].entity_id;
        let def = self.fusion_definition(&self.p(pi).hand[fidx]).map_err(EngineError::illegal_box)?;
        let option = &req.options[i];
        match option.option_id.as_str() {
            "fusion:cancel" => {
                self.state.take_choice()?;
            }
            "fusion:confirm" => {
                let plan = self.plan_fusion(req, fidx, def)?;
                self.commit_fusion(pi, fidx, def, plan)?;
            }
            _ => {
                let Some(id) = option.entity_id else {
                    return reject("Missing fusion material");
                };
                self.select_fusion_material(pi, fusion_eid, def, id)?;
            }
        }
        Ok(())
    }

    fn select_fusion_material(&mut self, pi: i64, subject: i64, def: &FusionDefinition, id: i64) -> RuleResult {
        let req = self.state.pending_choice().ok_or_else(|| EngineError::invariant("missing fusion request"))?;
        let Some(material) = self
            .p(pi)
            .hand
            .iter()
            .find(|m| m.entity_id == id && id != subject && deck_filter_matches(&def.material_filter, m.definition))
        else {
            return reject("Fusion material is no longer legal");
        };
        if req.selected_options.iter().any(|o| o.entity_id == Some(id))
            || req.selected_options.len() as i64 >= req.target_count
        {
            return reject("Fusion material was already selected or the limit was reached");
        }
        let chosen = Self::fusion_material_option(material);
        let mut options = Vec::new();
        let count = req.selected_options.len() as i64 + 1;
        if count < req.target_count {
            for index in self.fusion_material_candidates(pi, subject) {
                let c = &self.p(pi).hand[index];
                if c.entity_id != id && !req.selected_options.iter().any(|o| o.entity_id == Some(c.entity_id)) {
                    options.push(Self::fusion_material_option(c));
                }
            }
        }
        if count >= def.min_materials {
            options.push(ChoiceOption::simple("fusion:confirm", "确认融合"));
        }
        options.push(ChoiceOption::simple("fusion:cancel", "取消融合"));
        let rid = self.allocate_choice_request_id();
        let req = self.state.pending_choice_mut().ok_or_else(|| EngineError::invariant("missing fusion request"))?;
        req.options = options;
        req.request_id = rid;
        req.selected_options.push(chosen);
        Ok(())
    }

    fn plan_fusion(&self, req: &ChoiceRequest, fidx: usize, def: &FusionDefinition) -> RuleResult<FusionPlan> {
        let pi = req.player_index;
        let hand = &self.p(pi).hand;
        let subject = &hand[fidx];
        let Some(selected) = req.selected_options.iter().map(|o| o.entity_id).collect::<Option<Vec<_>>>() else {
            return reject("Missing fusion material");
        };
        if (selected.len() as i64) < def.min_materials {
            return reject("Fusion requires more selected materials");
        }
        if def.max_materials.is_some_and(|m| selected.len() as i64 > m) {
            return reject("Fusion selected too many materials");
        }
        let mut materials = Vec::with_capacity(selected.len());
        for (index, &id) in selected.iter().enumerate() {
            let Some(material) = hand.iter().find(|c| {
                c.entity_id == id && id != subject.entity_id && deck_filter_matches(&def.material_filter, c.definition)
            }) else {
                return reject("Selected fusion material is no longer legal");
            };
            if selected[..index].contains(&id) {
                return reject("Fusion material was already selected");
            }
            materials.push(material.definition);
        }
        let current_card_id = subject.card_id();
        // Multi-stage transforms count only materials fused into this form.
        let mut prospective = Vec::with_capacity(subject.fused_material_ids.len() + materials.len());
        for &id in &subject.fused_material_ids {
            let r = self.material_record(pi, id)?;
            if r.fused_into_card_id == current_card_id || r.fused_into_card_id == 0 {
                prospective.push(r.definition);
            }
        }
        prospective.extend_from_slice(&materials);
        let replacement = match Self::fusion_transform_result(def, &prospective) {
            Some(rule) => {
                let Some(card) = rb().card(rule.card_id) else {
                    return Err(EngineError::unsupported_box(format!("Fusion transform card {} not found", rule.card_id)));
                };
                Some((card, rule.preserve_fused_materials))
            }
            None => None,
        };
        Ok(FusionPlan { selected, materials, replacement })
    }

    fn consume_materials(&mut self, pi: i64, fusion_eid: i64, current_card_id: i64, selected: &[i64]) -> RuleResult {
        let p = self.pm(pi);
        for &id in selected {
            let index = p
                .hand
                .iter()
                .position(|c| c.entity_id == id)
                .ok_or_else(|| EngineError::invariant("fusion material left hand before consumption"))?;
            let m = p.hand.remove(index);
            let rec = FusionMaterial {
                definition: m.definition,
                entity_id: m.entity_id,
                owner: pi,
                consumed_sequence: p.next_fusion_sequence,
                fused_into_entity_id: fusion_eid,
                fused_into_card_id: current_card_id,
                origin: m.origin,
                source_origin: m.source_origin,
                inherited_material_ids: m.fused_material_ids,
                public_known: m.public_known,
                copy_source: m.copy_source.map(CopySource::as_material),
            };
            p.next_fusion_sequence += 1;
            hist_mut(&mut p.fusion_materials).push(rec);
        }
        let subject = p
            .hand
            .iter_mut()
            .find(|c| c.entity_id == fusion_eid)
            .ok_or_else(|| EngineError::invariant("fusion subject left hand during consumption"))?;
        subject.fused_material_ids.extend_from_slice(selected);
        Ok(())
    }

    fn commit_fusion(&mut self, pi: i64, fidx: usize, def: &FusionDefinition, plan: FusionPlan) -> RuleResult {
        let FusionPlan { selected, materials, replacement } = plan;
        let subject = &self.p(pi).hand[fidx];
        let fusion_eid = subject.entity_id;
        let current_card_id = subject.card_id();
        let result = replacement.map_or(current_card_id, |(card, _)| card.card_id);
        let view = self.prepare_fusion_view(pi, fidx, def, result, &selected);
        self.consume_materials(pi, fusion_eid, current_card_id, &selected)?;
        let turn = self.turn();
        let fidx = self.find_hand_card_req(pi, Some(fusion_eid))?;
        let fc = &mut self.pm(pi).hand[fidx];
        fc.fusion_used_turn = Some(turn);
        let fused_from_definition = fc.definition;
        let fused_from_card_id = fc.card_id();
        let fusion_count = fc.fused_material_ids.len() as i64;
        let transform_event = replacement.map(|(card, preserve)| self.transform_hand_card(pi, fidx, card, preserve));
        view.finish(self.pm(pi), fidx);
        self.state.take_choice()?;
        let result_card_id = self.p(pi).hand[fidx].card_id();
        let mut ev = GameEvent::new(EventType::CardFused, pi);
        ev.source_id = Some(fusion_eid);
        ev.amount = materials.len() as i64;
        ev.metadata = dict! {
            "source" => Val::Card(fused_from_definition),
            "fusion_card_id" => fused_from_card_id,
            "result_card_id" => result_card_id,
            "material_entity_ids" => Val::ints(&selected),
            "material_card_ids" => Val::List(materials.iter().map(|m| Val::Int(m.card_id)).collect()),
            "material_definitions" => Val::List(materials.iter().map(|m| Val::Card(m)).collect()),
            "fusion_count" => fusion_count,
        };
        self.emit(ev);
        if let Some(te) = transform_event {
            self.emit(te);
        }
        Ok(())
    }

    /// Resolve a subject's references, including materials owned by the other seat.
    /// A dangling reference is a corrupt state, never an empty set of materials.
    pub fn fusion_material_records(&self, pi: i64, ids: &[i64]) -> Result<Vec<FusionMaterial>, EngineError> {
        if !matches!(pi, 0 | 1) {
            return Err(*EngineError::illegal_box("Invalid fusion subject owner"));
        }
        ids.iter().map(|&id| self.material_record(pi, id).cloned().map_err(|e| *e)).collect()
    }
}
