//! Emblem ownership, countdown and expiration.
use super::*;

impl Engine {
    // ------------------------------------------------------------ emblems

    pub(super) fn execute_gain_emblem(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let id = match &effect.emblem_id {
            Some(i) if !i.is_empty() => i.clone(),
            _ => return Err(EngineError::invariant("GAIN_EMBLEM requires emblem_id")),
        };
        let def = match rb().emblem_def(&id) {
            None => return Ok(()),
            Some(d) => *d,
        };
        let f = self.fr(fid)?;
        let pi = if effect.target == TargetKind::EnemyLeader { 1 - f.controller } else { f.controller };
        let src = f.source_card;
        let owner = f.controller;
        let before = self.p(pi).emblems.len();
        self.add_emblem_to_player(pi, def, src)?;
        if self.p(pi).emblems.len() > before {
            self.note_unique_payoff(owner, effect);
        }
        Ok(())
    }

    pub fn add_emblem_to_player(&mut self, pi: i64, def: &'static EmblemDefinition, source_card: Card) -> RuleResult {
        let source_card_id = source_card.card_id;
        let existing = self.p(pi).emblems.iter().any(|e| e.emblem_id == def.emblem_id);
        if def.stacking == EmblemStacking::Replace {
            let ids: Vec<i64> =
                self.p(pi).emblems.iter().filter(|e| e.emblem_id == def.emblem_id).map(|e| e.entity_id).collect();
            for id in ids {
                self.remove_emblem_instance(pi, id, "replace");
            }
        } else if existing {
            return Ok(());
        }
        if !self.leader_area_has_capacity(pi) {
            return Ok(());
        }
        let seq = self.p(pi).next_emblem_sequence;
        self.pm(pi).next_emblem_sequence += 1;
        let eid = self.state.allocate_entity_id();
        let inst = EmblemInstance {
            emblem_id: def.emblem_id.clone(),
            definition: def,
            entity_id: eid,
            controller: pi,
            created_sequence: seq,
            countdown: def.countdown,
            countdown_before: def.countdown,
            activation_counts: vec![],
            random_choice_history: vec![],
            once_per_turn_used: vec![],
        };
        self.pm(pi).emblems.push(inst);
        let mut ev = GameEvent::new(EventType::EmblemGained, pi);
        ev.source_id = Some(eid);
        ev.metadata = dict! {
            "emblem_id" => Val::Str(def.emblem_id.clone()),
            "entity_id" => eid,
            "source_card_id" => source_card_id,
            "controller" => pi,
            "countdown" => def.countdown,
            "stacking" => def.stacking.as_str(),
        };
        self.emit(ev);
        if !def.on_gain.is_empty() {
            self.queue_effects(source_card, Some(eid), def.on_gain.clone(), pi, "纹章 获得时", StartOpts::default())?;
        }
        Ok(())
    }

    pub(in crate::engine) fn emblem_effect_source_card(&self, def: &EmblemDefinition) -> RuleResult<Card> {
        Ok(match rb().card(def.source_card_id) {
            Some(c) => c,
            None => {
                return Err(Box::new(EngineError::Unsupported(format!(
                    "emblem source card {} missing",
                    def.source_card_id
                ))))
            }
        })
    }

    pub(super) fn execute_remove_emblem(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let id = match &effect.emblem_id {
            Some(i) if !i.is_empty() => i.clone(),
            _ => return Err(EngineError::invariant("REMOVE_EMBLEM requires emblem_id")),
        };
        let f = self.fr(fid)?;
        let pi = if effect.target == TargetKind::EnemyLeader { 1 - f.controller } else { f.controller };
        let removed: Vec<EmblemInstance> = self.p(pi).emblems.iter().filter(|e| e.emblem_id == id).cloned().collect();
        if removed.is_empty() {
            return Ok(());
        }
        let targets: Vec<EmblemInstance> =
            if &*effect.emblem_remove_mode == "all" { removed } else { removed[..1].to_vec() };
        for t in &targets {
            self.remove_emblem_instance(pi, t.entity_id, "effect");
        }
        for t in targets.iter().rev() {
            if !t.definition.last_words.is_empty() {
                let sc = self.emblem_effect_source_card(t.definition)?;
                self.queue_effects(
                    sc,
                    Some(t.entity_id),
                    t.definition.last_words.clone(),
                    pi,
                    "纹章 谢幕曲",
                    StartOpts::default(),
                )?;
            }
        }
        Ok(())
    }

    /// 「使所有纹章消失」: banish is not destruction, so emblem 谢幕曲 never fire here
    /// (only countdown expiry and explicit 破坏 via `execute_remove_emblem` do).
    pub(super) fn execute_remove_all_emblems(&mut self, _fid: u64, target_id: Option<i64>) -> RuleResult {
        let Some(id @ -2..=-1) = target_id else {
            return Err(EngineError::invariant("REMOVE_ALL_EMBLEMS requires a leader target"));
        };
        let pi = leader_index_from_target_id(id);
        let targets: Vec<i64> = self.p(pi).emblems.iter().map(|e| e.entity_id).collect();
        for eid in targets {
            self.remove_emblem_instance(pi, eid, "effect");
        }
        Ok(())
    }

    pub(in crate::engine) fn remove_emblem_instance(&mut self, pi: i64, eid: i64, cause: &'static str) {
        let i = match self.p(pi).emblems.iter().position(|e| e.entity_id == eid) {
            None => return,
            Some(i) => i,
        };
        let t = self.pm(pi).emblems.remove(i);
        let mut ev = GameEvent::new(EventType::EmblemRemoved, pi);
        ev.source_id = Some(eid);
        ev.metadata = dict! {
            "emblem_id" => Val::Str(t.emblem_id.clone()),
            "emblem_entity_id" => eid,
            "owner" => pi,
            "cause" => cause,
            "countdown_before" => t.countdown_before,
            "countdown_after" => t.countdown,
            "entity_id" => eid,
            "source_card_id" => t.definition.source_card_id,
            "controller" => pi,
            "removal_cause" => cause,
        };
        self.emit(ev);
    }
}
