//! Amulet ability availability and activation.
use super::*;
use crate::dict;
use crate::val::{ObjRef, Val};

impl Engine {
    pub fn can_activate_amulet(&self, amulet_id: i64, pi: i64) -> bool {
        if pi != self.current_player() {
            return false;
        }
        let a = match self.p(pi).board.iter().find(|e| e.entity_id() == amulet_id).and_then(|e| e.as_amulet()) {
            Some(a) => a,
            None => return false,
        };
        self.amulet_available(a, pi)
    }

    pub(super) fn amulet_available(&self, a: &Amulet, pi: i64) -> bool {
        if !a.definition.flags.activation {
            return false;
        }
        let amulet_id = a.entity_id;
        let def = match rb().activation_for(a.definition.card_id) {
            Some(d) => d,
            None => return false,
        };
        if a.activated_turn == Some(self.turn())
            || reached_name_limit(&self.p(pi).amulets_activated_this_turn, a.definition)
        {
            return false;
        }
        if self.p(pi).mana < def.cost {
            return false;
        }
        let ops = rb().operations_for(a.definition.card_id, Trigger::Activate);
        if ops.is_empty() {
            return false;
        }
        let fused = a.fused_material_ids.len() as i64;
        // Proven on official server across 10271210 (replay c94bf9e9f5 Step 27),
        // 10112210, 10002210, and 10113210 (live matches 184058 & 185408):
        // self-destruct amulets (`destroy self` first) remain activatable even when
        // downstream target ops have 0 legal targets.
        let has_self_destruct =
            ops.iter().any(|o| o.kind == EffectKind::Destroy && o.target == TargetKind::SelfTarget && !o.requires_target);
        if !has_self_destruct
            && ops.iter().any(|op| op.requires_target && !self.has_candidates_for(op, pi, Some(amulet_id), fused))
        {
            return false;
        }
        let all_consume = ops.iter().all(|op| Self::operation_consumes_target(op));
        if all_consume && ops.iter().all(|op| !self.has_candidates_for(op, pi, Some(amulet_id), fused)) {
            return false;
        }
        true
    }

    pub(super) fn perform_activate_amulet(&mut self, amulet_id: i64) -> RuleResult {
        let cp = self.current_player();
        let exists = self.p(cp).board.iter().any(|e| !e.is_unit() && e.entity_id() == amulet_id);
        if !exists {
            return reject("Amulet is not controlled by the active player");
        }
        if !self.can_activate_amulet(amulet_id, cp) {
            return reject("Amulet activation is not currently available");
        }
        let def_card = self.find_board_entity(Some(amulet_id))?.definition();
        let def = match rb().activation_for(def_card.card_id) {
            Some(d) => d,
            None => return reject("Amulet activation definition is unavailable"),
        };
        let ops = rb().operations_for(def_card.card_id, Trigger::Activate).clone();
        self.commit_extra_pp_for_cost(cp, def.cost);
        self.pm(cp).mana -= def.cost;
        let turn = self.turn();
        let snapshot = {
            let e = self.find_board_entity_mut(amulet_id)?;
            e.as_amulet_mut().ok_or_else(|| EngineError::invariant("activation requires an amulet"))?.activated_turn =
                Some(turn);
            e.clone()
        };
        self.pm(cp).amulets_activated_this_turn.push(snapshot.definition());
        let mut ev = GameEvent::new(EventType::AmuletActivated, cp);
        ev.source_id = Some(amulet_id);
        ev.metadata =
            dict! {"source" => Val::Board(ObjRef::of(&snapshot)), "card_id" => def_card.card_id, "cost" => def.cost};
        self.emit(ev);
        let frame = self.queue_effects(def_card, Some(amulet_id), ops, cp, "策动", StartOpts::default())?;
        self.state.effect_stack[frame].amulet_activation = true;
        self.continue_effects()?;
        Ok(())
    }
}
