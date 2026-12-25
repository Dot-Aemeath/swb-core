//! Copy summon operations and their snapshots.
use super::*;

impl Engine {
    pub(super) fn summoned_event(&mut self, owner: i64, uid: i64, md: crate::val::Dict) {
        let mut ev = GameEvent::new(EventType::FollowerSummoned, owner);
        ev.source_id = Some(uid);
        ev.metadata = md;
        self.emit(ev);
    }

    pub(super) fn snap(&self, id: i64) -> RuleResult<Val> {
        Ok(Val::Board(ObjRef::of(self.find_board_entity(Some(id))?)))
    }

    pub(super) fn execute_summon_copy(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        // Both the self-copy and the banish-then-copy cards specify an exact
        // copy. Here target_key is an input binding, not a list of summons.
        self.execute_summon_exact_copy(effect, fid, target_id)?;
        Ok(())
    }

    pub(super) fn execute_summon_exact_copy(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let f = self.fr(fid)?;
        let (controller, scid) = (f.controller, f.source_card_id);
        if self.p(controller).board.len() >= self.cfg.max_board {
            return Ok(());
        }
        let (object, owner) = if effect.kind == EffectKind::SummonEventSourceCopy {
            let owner = self.listener_player(f);
            (f.event_source_object.as_ref().and_then(|o| self.resolve_object(o)), owner)
        } else if effect.kind == EffectKind::SummonCopy && effect.target == TargetKind::PreviousTarget {
            let Some(snap) = self.bound_snapshot_for_effect(effect, fid, target_id)? else { return Ok(()) };
            (snap.board_object.as_ref().and_then(|o| self.resolve_object(o)), Some(snap.controller))
        } else {
            (target_id.and_then(|t| self.try_find_board_entity(t)), target_id.and_then(|t| self.try_entity_owner(t)))
        };
        let src = match object {
            Some(BoardCard::Unit(u)) => u.clone(),
            Some(_) if effect.kind != EffectKind::SummonEventSourceCopy => {
                return Err(EngineError::invariant("Copy summon requires a follower"))
            }
            _ => return Ok(()),
        };
        // Keep the current stats and effects, but never import private card history.
        let via = if effect.kind == EffectKind::SummonCopy { "copy_summon" } else { "exact_copy_summon" };
        let so = if owner == Some(controller) { src.source_origin.unwrap_or(src.origin) } else { CardOrigin::Unknown };
        let uid = match self.summon_follower_to_board(
            controller,
            src.definition,
            via,
            FollowerEntry { source_origin: Some(so), ..FollowerEntry::from(origin_for_summoned_copy(src.definition)) },
        ) {
            None => return Ok(()),
            Some(u) => u,
        };
        let new_mods: Vec<StatModifier> = src
            .stat_modifiers
            .iter()
            .map(|m| {
                let mut m = m.clone();
                m.modifier_id = self.allocate_modifier_id();
                m
            })
            .collect();
        let u = self.find_unit_mut(uid)?;
        u.base_attack = src.base_attack;
        u.base_health = src.base_health;
        u.attack = src.attack;
        u.health = src.health;
        u.max_health = src.max_health;
        u.evolved = src.evolved;
        u.super_evolved = src.super_evolved;
        u.super_evolved_turn = src.super_evolved_turn;
        u.permanent_keywords = src.permanent_keywords;
        u.temporary_keywords = src.temporary_keywords.clone();
        u.removed_keywords = src.removed_keywords;
        u.restore_removed_keywords = src.restore_removed_keywords;
        u.temporary_keyword_removals = src.temporary_keyword_removals.clone();
        u.stat_modifiers = new_mods;
        u.attack_capacity_modifiers = src.attack_capacity_modifiers.clone();
        u.attack_restrictions = src.attack_restrictions.clone();
        u.targeting_restrictions = src.targeting_restrictions.clone();
        u.printed_abilities_removed = src.printed_abilities_removed;
        u.last_words_removed = src.last_words_removed;
        u.turn_end_destroy_timings = src.turn_end_destroy_timings;
        u.turn_end_banish_timings = src.turn_end_banish_timings;
        u.granted_turn_end_abilities = src.granted_turn_end_abilities.clone();
        u.granted_attack_abilities = src.granted_attack_abilities.clone();
        u.granted_last_words = src.granted_last_words.clone();
        u.random_choice_history = src.random_choice_history.clone();
        u.effect_destroy_immunity = src.effect_destroy_immunity;
        u.ignores_ward = src.ignores_ward;
        u.extra_tribes = src.extra_tribes;
        u.barrier_charges = src.barrier_charges;
        u.ambush_active = src.ambush_active;
        u.attacks_remaining = u.attacks_per_turn();
        u.summoned_this_turn = true;
        u.synchronize_keyword_state();
        u.can_attack = u.attacks_remaining > 0 && (u.has_rt(Rt::Storm) || u.has_rt(Rt::Rush));
        u.rush_only = u.can_attack && u.has_rt(Rt::Rush) && !u.has_rt(Rt::Storm);
        if effect.amount != 0 || effect.secondary_amount != 0 {
            let mid = self.allocate_modifier_id();
            let m = StatModifier {
                modifier_id: mid,
                attack_delta: effect.amount,
                health_delta: effect.secondary_amount,
                lifetime: ModifierLifetime::for_effect(effect.duration, controller, self.state.active_player()),
            };
            self.find_unit_mut(uid)?.add_stat_modifier(m);
        }
        if let Some(tk) = effect.target_key.as_ref().filter(|_| effect.kind != EffectKind::SummonCopy) {
            let mut ids = self.fr(fid)?.binding_ids(tk).unwrap_or_default();
            ids.push(uid);
            self.bind_targets(fid, tk, &ids, effect, None)?;
        }
        let (o, d) = {
            let u = self.find_unit(uid)?;
            (u.origin, u.definition)
        };
        let md = dict! {
            "source" => self.snap(uid)?,
            "card_id" => d.card_id,
            "origin" => o.as_str(),
            "derived" => true,
            "token" => d.is_token(),
            "via" => via,
            "copied_from_entity_id" => src.entity_id,
            "source_card_id" => scid,
        };
        self.summoned_event(controller, uid, md);
        Ok(())
    }

    pub(super) fn execute_summon_hand_copy(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let f = self.fr(fid)?;
        let (controller, scid) = (f.controller, f.source_card_id);
        let hc = match target_id.and_then(|t| self.find_hand_card(controller, t)) {
            None => return Ok(()),
            Some(i) => self.p(controller).hand[i].clone(),
        };
        if !hc.definition.is_follower {
            return Err(EngineError::invariant("SUMMON_HAND_COPY requires a follower in hand"));
        }
        if self.p(controller).board.len() >= self.cfg.max_board {
            return Ok(());
        }
        let origin = origin_for_summoned_copy(hc.definition);
        let so = hc.source_origin.unwrap_or(hc.origin);
        let uid = match self.summon_follower_to_board(
            controller,
            hc.definition,
            "hand_copy_summon",
            FollowerEntry { source_origin: Some(so), ..FollowerEntry::from(origin) },
        ) {
            None => return Ok(()),
            Some(u) => u,
        };
        for m in &hc.stat_modifiers {
            let mut m = m.clone();
            m.modifier_id = self.allocate_modifier_id();
            self.find_unit_mut(uid)?.add_stat_modifier(m);
        }
        self.apply_hand_card_runtime_to_unit(&hc, uid)?;
        if let Some(tk) = &effect.target_key {
            let mut ids = self.fr(fid)?.binding_ids(tk).unwrap_or_default();
            ids.push(uid);
            self.bind_targets(fid, tk, &ids, effect, None)?;
        }
        let o = self.find_unit(uid)?.origin;
        let md = dict! {
            "source" => self.snap(uid)?,
            "card_id" => hc.card_id(),
            "origin" => o.as_str(),
            "derived" => true,
            "token" => hc.definition.is_token(),
            "via" => "hand_copy_summon",
            "copied_from_entity_id" => hc.entity_id,
            "source_card_id" => scid,
        };
        self.summoned_event(controller, uid, md);
        Ok(())
    }
}
