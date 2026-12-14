//! Faith consumption and granted abilities.
use super::*;

impl Engine {
    pub(super) fn execute_consume_faith(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let faith_id = match &effect.faith_id {
            None => return Err(EngineError::invariant("consume_faith requires faith_id")),
            Some(f) => f.clone(),
        };
        let f = self.fr(fid)?.clone();
        let cost = effect.amount;
        let idx = self.p(f.controller).faiths.iter().position(|x| *x.faith_id() == faith_id);
        let ok = idx.is_some_and(|i| self.p(f.controller).faiths[i].value >= cost);
        if !ok {
            let (eid, val) = match idx {
                None => (None, None),
                Some(i) => {
                    let x = &self.p(f.controller).faiths[i];
                    (Some(x.entity_id), Some(x.value))
                }
            };
            let mut ev = GameEvent::new(EventType::FaithConsumeFailed, f.controller);
            ev.source_id = f.source_entity_id;
            ev.amount = cost;
            ev.metadata = dict! {
                "faith_id" => Val::Str(faith_id),
                "faith_entity_id" => eid,
                "faith_value" => val,
                "source_card_id" => f.source_card_id,
                "reason" => if idx.is_none() { "missing" } else { "insufficient" },
            };
            self.emit(ev);
            return Ok(());
        }
        let x = &mut self.pm(f.controller).faiths[idx.unwrap()];
        let before = x.value;
        x.value -= cost;
        let (after, xeid, xfid) = (x.value, x.entity_id, x.faith_id().clone());
        let mut ev = GameEvent::new(EventType::FaithConsumed, f.controller);
        ev.source_id = f.source_entity_id;
        ev.target_id = Some(xeid);
        ev.amount = cost;
        ev.metadata = dict! {
            "faith_id" => Val::Str(xfid.clone()),
            "faith_value_before" => before,
            "faith_value_after" => after,
            "source_card_id" => f.source_card_id,
        };
        self.emit(ev);
        let mut ev = GameEvent::new(EventType::FaithValueChanged, f.controller);
        ev.source_id = Some(xeid);
        ev.amount = -cost;
        ev.metadata = dict! {
            "faith_id" => Val::Str(xfid),
            "faith_value_before" => before,
            "faith_value_after" => after,
            "change" => "spend",
            "source_card_id" => f.source_card_id,
        };
        self.emit(ev);
        self.queue_effects_from_frame(&f, effect.faith_operations.clone(), "信仰消费", None)?;
        Ok(())
    }

    pub(super) fn execute_grant_faith_mode_selection_bonus(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let faith_id = match &effect.faith_id {
            Some(f) if effect.amount > 0 => f.clone(),
            _ => return Err(EngineError::invariant("grant_faith_mode_selection_bonus payload is incomplete")),
        };
        let f = self.fr(fid)?.clone();
        let x = match self.pm(f.controller).faiths.iter_mut().find(|x| *x.faith_id() == faith_id) {
            None => return Ok(()),
            Some(x) => x,
        };
        let before = x.mode_selection_bonus;
        x.mode_selection_bonus += effect.amount;
        let (after, xeid, xfid) = (x.mode_selection_bonus, x.entity_id, x.faith_id().clone());
        let mut ev = GameEvent::new(EventType::FaithModeSelectionBonusGranted, f.controller);
        ev.source_id = f.source_entity_id;
        ev.target_id = Some(xeid);
        ev.amount = effect.amount;
        ev.metadata = dict! {
            "faith_id" => Val::Str(xfid),
            "source_card_id" => f.source_card_id,
            "before" => before,
            "after" => after,
        };
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_grant_faith_ability(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let (faith_id, aid, trig) = match (&effect.faith_id, &effect.faith_ability_id, &effect.faith_trigger) {
            (Some(a), Some(b), Some(c)) => (a.clone(), b.clone(), c.clone()),
            _ => return Err(EngineError::invariant("grant_faith_ability payload is incomplete")),
        };
        let trigger = match FaithTrigger::from_str_opt(&trig) {
            Some(t) => t,
            None => return Err(EngineError::invariant(format!("ValueError: unknown faith trigger {trig}"))),
        };
        let f = self.fr(fid)?.clone();
        let x = match self.pm(f.controller).faiths.iter_mut().find(|x| *x.faith_id() == faith_id) {
            None => return Ok(()),
            Some(x) => x,
        };
        let unique = &*effect.faith_stacking == "unique";
        if unique && x.granted_abilities.iter().any(|a| a.ability_id == aid) {
            return Ok(());
        }
        let gs = x.next_granted_ability_sequence;
        x.next_granted_ability_sequence += 1;
        x.granted_abilities.push(FaithGrantedAbility {
            ability_id: aid.clone(),
            trigger,
            operations: effect.faith_operations.clone(),
            granted_sequence: gs,
        });
        let (xeid, xfid) = (x.entity_id, x.faith_id().clone());
        let mut ev = GameEvent::new(EventType::FaithAbilityGranted, f.controller);
        ev.source_id = f.source_entity_id;
        ev.target_id = Some(xeid);
        ev.metadata = dict! {
            "faith_id" => Val::Str(xfid),
            "ability_id" => Val::Str(aid),
            "faith_trigger" => trigger.as_str(),
            "granted_sequence" => gs,
            "stacking" => if unique { "unique" } else { "allow" },
            "source_card_id" => f.source_card_id,
        };
        self.emit(ev);
        Ok(())
    }
}
