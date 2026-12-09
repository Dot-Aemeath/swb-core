//! Ported per-kind executors (batch 6): copy summons, hand summons,
//! random-deck transforms.

use super::exec::expires_for_player;
use super::*;
use crate::val::ObjRef;
use crate::dict;
use crate::eval::deck_filter_matches_entry;
use crate::kw::Rt;
use crate::val::Val;
use crate::illegal;

impl Engine {
    fn summoned_event(&mut self, owner: i64, uid: i64, md: crate::val::Dict) {
        let mut ev = GameEvent::new(EventType::FollowerSummoned, owner);
        ev.source_id = Some(uid);
        ev.metadata = md;
        self.emit(ev);
    }

    fn snap(&self, id: i64) -> Val {
        Val::Board(ObjRef::of(self.find_board_entity(Some(id))))
    }

    pub fn execute_summon_copy(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let target_def = target_id.and_then(|t| self.try_find_board_entity(t)).map(|e| e.definition());
        let snap = self.bound_snapshot_for_effect(effect, fid, target_id);
        let def = match (target_def, snap) {
            (Some(d), _) => d,
            (None, Some(s)) => s.definition,
            _ => return,
        };
        if !def.is_follower {
            illegal!("SUMMON_COPY requires a follower definition");
        }
        let f = self.fr(fid);
        let (controller, scid) = (f.controller, f.source_card_id);
        if self.p(controller).board.len() >= self.cfg.max_board {
            return;
        }
        let origin = origin_for_summoned_card(def);
        let uid = match self.summon_follower_to_board(controller, def, "copy_summon", None, origin, None, &[]) {
            None => return,
            Some(u) => u,
        };
        let o = self.find_unit(uid).origin;
        let md = dict! {
            "source" => self.snap(uid),
            "card_id" => def.card_id,
            "origin" => o.as_str(),
            "derived" => true,
            "token" => def.is_token(),
            "via" => "copy_summon",
            "copied_from_entity_id" => target_id,
            "source_card_id" => scid,
        };
        self.summoned_event(controller, uid, md);
    }

    pub fn execute_summon_exact_copy(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let src = if effect.kind == EffectKind::SummonEventSourceCopy {
            // The listener event's source object, even after it left play.
            match self.fr(fid).event_source_object.as_ref().and_then(|o| self.resolve_object(o)) {
                Some(BoardCard::Unit(u)) => u.clone(),
                _ => return,
            }
        } else {
            match target_id.and_then(|t| self.try_find_board_entity(t)) {
                None => return,
                Some(BoardCard::Unit(u)) => u.clone(),
                Some(_) => illegal!("SUMMON_EXACT_COPY requires a live follower target"),
            }
        };
        let f = self.fr(fid);
        let (controller, scid) = (f.controller, f.source_card_id);
        if self.p(controller).board.len() >= self.cfg.max_board {
            return;
        }
        let so = src.source_origin.unwrap_or(src.origin);
        let uid = match self.summon_follower_to_board(
            controller,
            src.definition,
            "exact_copy_summon",
            None,
            origin_for_summoned_card(src.definition),
            Some(so),
            &[],
        ) {
            None => return,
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
        let u = self.find_unit_mut(uid);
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
        u.granted_last_words = src.granted_last_words.clone();
        u.random_choice_history = src.random_choice_history.clone();
        u.effect_destroy_immunity = src.effect_destroy_immunity;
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
                duration: effect.duration.as_str().into(),
                expires_for_player: expires_for_player(effect.duration, controller, Some(self.state.active_player)),
            };
            self.find_unit_mut(uid).add_stat_modifier(m);
        }
        if let Some(tk) = &effect.target_key {
            let mut ids = self.fr(fid).binding_ids(tk).cloned().unwrap_or_default();
            ids.push(uid);
            self.bind_targets(fid, tk, &ids, effect, None);
        }
        let (o, d) = {
            let u = self.find_unit(uid);
            (u.origin, u.definition)
        };
        let md = dict! {
            "source" => self.snap(uid),
            "card_id" => d.card_id,
            "origin" => o.as_str(),
            "derived" => true,
            "token" => d.is_token(),
            "via" => "exact_copy_summon",
            "copied_from_entity_id" => src.entity_id,
            "source_card_id" => scid,
        };
        self.summoned_event(controller, uid, md);
    }

    pub fn execute_summon_hand_copy(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let f = self.fr(fid);
        let (controller, scid) = (f.controller, f.source_card_id);
        let hc = match target_id.and_then(|t| self.find_hand_card(controller, t)) {
            None => return,
            Some(i) => self.p(controller).hand[i].clone(),
        };
        if !hc.definition.is_follower {
            illegal!("SUMMON_HAND_COPY requires a follower in hand");
        }
        if self.p(controller).board.len() >= self.cfg.max_board {
            return;
        }
        let origin = origin_for_summoned_card(hc.definition);
        let so = hc.source_origin.unwrap_or(hc.origin);
        let uid = match self.summon_follower_to_board(controller, hc.definition, "hand_copy_summon", None, origin, Some(so), &[]) {
            None => return,
            Some(u) => u,
        };
        for m in &hc.stat_modifiers {
            let mut m = m.clone();
            m.modifier_id = self.allocate_modifier_id();
            self.find_unit_mut(uid).add_stat_modifier(m);
        }
        self.apply_hand_card_runtime_to_unit(&hc, uid);
        if let Some(tk) = &effect.target_key {
            let mut ids = self.fr(fid).binding_ids(tk).cloned().unwrap_or_default();
            ids.push(uid);
            self.bind_targets(fid, tk, &ids, effect, None);
        }
        let o = self.find_unit(uid).origin;
        let md = dict! {
            "source" => self.snap(uid),
            "card_id" => hc.card_id(),
            "origin" => o.as_str(),
            "derived" => true,
            "token" => hc.definition.is_token(),
            "via" => "hand_copy_summon",
            "copied_from_entity_id" => hc.entity_id,
            "source_card_id" => scid,
        };
        self.summoned_event(controller, uid, md);
    }

    pub fn execute_summon_from_hand(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let f = self.fr(fid);
        let (controller, scid) = (f.controller, f.source_card_id);
        let hi = match target_id.and_then(|t| self.find_hand_card(controller, t)) {
            None => return,
            Some(i) => i,
        };
        let hc = self.p(controller).hand[hi].clone();
        // A bound hand card (e.g. one just drawn) that is not a matching
        // follower is skipped.
        if effect.target == TargetKind::PreviousTarget
            && (!hc.definition.is_follower
                || effect.hand_filter.as_ref().map_or(false, |hf| !crate::eval::hand_filter_matches_hand(hf, &hc)))
        {
            return;
        }
        if !hc.definition.is_follower {
            illegal!("SUMMON_FROM_HAND requires a follower in hand");
        }
        if self.p(controller).board.len() >= self.cfg.max_board {
            return;
        }
        let p = self.pm(controller);
        p.hand.remove(hi);
        p.hand_entity_ids.remove(hi);
        let uid = match self.summon_follower_to_board(
            controller,
            hc.definition,
            "summon_from_hand",
            Some(hc.entity_id),
            hc.origin,
            hc.source_origin,
            &hc.fused_material_ids,
        ) {
            None => {
                let p = self.pm(controller);
                p.hand.insert(hi, hc.clone());
                p.hand_entity_ids.insert(hi, hc.entity_id);
                return;
            }
            Some(u) => u,
        };
        for m in &hc.stat_modifiers {
            self.find_unit_mut(uid).add_stat_modifier(m.clone());
        }
        self.apply_hand_card_runtime_to_unit(&hc, uid);
        let (o, d) = {
            let u = self.find_unit(uid);
            (u.origin, u.definition)
        };
        let mut ev = GameEvent::new(EventType::HandCardSummoned, controller);
        ev.source_id = Some(uid);
        ev.metadata = dict! {
            "card_id" => d.card_id,
            "entity_id" => uid,
            "source_card_id" => scid,
            "from_zone" => "hand",
            "to_zone" => "board",
        };
        self.emit(ev);
        let md = dict! {
            "source" => self.snap(uid),
            "card_id" => d.card_id,
            "via" => "summon_from_hand",
            "origin" => o.as_str(),
            "derived" => o.is_derived(),
            "token" => d.is_token() || o == CardOrigin::Token,
            "source_card_id" => scid,
        };
        self.summoned_event(controller, uid, md);
    }

    pub fn execute_transform_hand_from_random_enemy_deck(&mut self, _effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let f = self.fr(fid);
        let (controller, scid) = (f.controller, f.source_card_id);
        let hi = match target_id.and_then(|t| self.find_hand_card(controller, t)) {
            None => return,
            Some(i) => i,
        };
        if self.p(1 - controller).deck.is_empty() {
            return;
        }
        let n = self.p(1 - controller).deck.len();
        let pick = self.rng.choice_index(n);
        let sel = self.p(1 - controller).deck[pick].clone();
        let candidates: Vec<Card> = self.p(1 - controller).deck.iter().map(|e| e.card).collect();
        let mut ev = self.transform_hand_card(controller, hi, sel.card, false);
        if let Some(m) = &sel.mods {
            self.apply_deck_mods_to_hand(controller, hi, m);
        }
        // Random result: the deck owner knows only its deck contents.
        self.mark_private_copy(controller, hi, candidates);
        let ca = self.p(controller).hand[hi].current_cost();
        ev.metadata.set("source_card_id", scid);
        ev.metadata.set("copied_from_zone", "enemy_deck");
        ev.metadata.set("copied_card_id", sel.card.card_id);
        ev.metadata.set("cost_after", ca);
        self.emit(ev);
    }

    pub fn execute_transform_board_from_random_own_deck(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let df = match &effect.deck_filter {
            None => illegal!("TRANSFORM_BOARD_FROM_RANDOM_OWN_DECK requires a deck filter"),
            Some(d) => d.clone(),
        };
        let controller = self.fr(fid).controller;
        let cands: Vec<DeckEntry> = self.p(controller).deck.iter().filter(|e| deck_filter_matches_entry(&df, e)).cloned().collect();
        if cands.is_empty() {
            return;
        }
        let tid = match target_id.and_then(|t| self.try_find_board_entity(t)) {
            None => return,
            Some(BoardCard::Unit(u)) => u.entity_id,
            Some(_) => illegal!("TRANSFORM_BOARD_FROM_RANDOM_OWN_DECK target must be a follower"),
        };
        let sel = cands[self.rng.choice_index(cands.len())].clone();
        let mut o = (**effect).clone();
        o.kind = EffectKind::Transform;
        o.card_id = Some(sel.card.card_id);
        self.execute_transform_to(&OpRef::new(o), fid, Some(tid), sel.card);
        if !self.find_board_entity(Some(tid)).is_unit() {
            illegal!("TRANSFORM_BOARD_FROM_RANDOM_OWN_DECK replacement must be a follower");
        }
        if let Some(m) = &sel.mods {
            for sm in &m.stat_modifiers {
                let mut sm = sm.clone();
                sm.modifier_id = self.allocate_modifier_id();
                self.find_unit_mut(tid).add_stat_modifier(sm);
            }
        }
        for ev in self.state.event_queue.iter_mut().rev() {
            if ev.etype == EventType::BoardCardTransformed && ev.source_id == Some(tid) {
                ev.metadata.set("copied_from_zone", "own_deck");
                ev.metadata.set("copied_card_id", sel.card.card_id);
                ev.metadata.set("exact_copy", true);
                ev.metadata.set("with_replacement", true);
                break;
            }
        }
    }

    pub fn execute_transform_deck_cards(&mut self, effect: &OpRef, fid: u64) {
        let cid = match effect.card_id {
            None => illegal!("TRANSFORM_DECK_CARDS requires a card_id"),
            Some(c) => c,
        };
        let df = match &effect.deck_filter {
            None => illegal!("TRANSFORM_DECK_CARDS requires a deck filter"),
            Some(d) => d.clone(),
        };
        let rep = match rb().card(cid) {
            None => illegal!("Card {cid} not found for TRANSFORM_DECK_CARDS"),
            Some(c) => c,
        };
        let f = self.fr(fid);
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let n = self.p(controller).deck.len();
        for i in 0..n {
            if !deck_filter_matches_entry(&df, &self.p(controller).deck[i]) {
                continue;
            }
            let old = self.p(controller).deck[i].card;
            self.pm(controller).deck[i] = DeckEntry::plain(rep);
            let mut ev = GameEvent::new(EventType::DeckCardTransformed, controller);
            ev.source_id = seid;
            ev.metadata = dict! {
                "source_card_id" => scid,
                "old_card_id" => old.card_id,
                "new_card_id" => rep.card_id,
                "old_definition" => Val::Card(old),
                "new_definition" => Val::Card(rep),
                "deck_index" => i as i64,
            };
            self.emit(ev);
        }
    }
}
