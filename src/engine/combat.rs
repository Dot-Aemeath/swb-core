//! Damage, combat exchange, effect destruction and damage replacement.

use super::*;
use crate::dict;
use crate::kw::Rt;
use crate::val::ObjRef;
use crate::val::Val;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DamageType {
    Combat,
    Effect,
    Leader,
    Ability,
}

impl DamageType {
    pub fn as_str(self) -> &'static str {
        match self {
            DamageType::Combat => "combat",
            DamageType::Effect => "effect",
            DamageType::Leader => "leader",
            DamageType::Ability => "ability",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DamageResult {
    pub requested_amount: i64,
    pub prevented_amount: i64,
    pub actual_amount: i64,
    pub target_health_before: i64,
    pub target_health_after: i64,
    pub barrier_consumed: bool,
    pub lethal: bool,
}

/// The origin of a damage event can be a spell, a departed card or
/// a crest. Only a combat attacker is eligible for Bane or Drain.
#[derive(Clone, Copy)]
pub(super) struct DamageSource {
    pub entity_id: Option<i64>,
    pub card_id: Option<i64>,
}

impl DamageSource {
    pub(super) fn effect(f: &EffectFrame) -> Self {
        // On a crest trigger, source_entity_id belongs to the event
        // being reacted to. The crest is the actual dealer.
        let entity_id = f
            .emblem_activation_entity_id
            .or(f.expiring_emblem_entity_id)
            .or(f.source_entity_id)
            .or(f.hand_source_entity_id);
        Self { entity_id, card_id: Some(f.source_card_id) }
    }

    fn emit(self, e: &mut Engine, mut event: GameEvent) {
        event.source_id = self.entity_id;
        event.metadata.set("damage_source_card_id", self.card_id);
        e.emit(event);
    }
}

/// Damage adjustments apply before a replacement, which can expire independently.
#[derive(Default)]
pub(crate) struct LeaderDamageSummary {
    pub active: bool,
    pub additive: i64,
    pub replacements: Vec<i64>,
}

/// Keep the source even when counter-damage removes the attacker.
pub(super) struct Drain {
    owner: i64,
    attacker: i64,
    card_id: i64,
    amount: i64,
}

pub(super) struct AfterCombat {
    pub target: i64,
    pub drain: Option<Drain>,
}

pub fn death_cause_set(v: &mut Vec<(i64, DeathCause)>, id: i64, c: DeathCause) {
    if let Some(slot) = v.iter_mut().find(|(k, _)| *k == id) {
        slot.1 = c;
    } else {
        v.push((id, c));
    }
}
pub fn death_cause_setdefault(v: &mut Vec<(i64, DeathCause)>, id: i64, c: DeathCause) {
    if !v.iter().any(|(k, _)| *k == id) {
        v.push((id, c));
    }
}
pub fn death_cause_get(v: &[(i64, DeathCause)], id: i64) -> Option<DeathCause> {
    v.iter().find(|(k, _)| *k == id).map(|(_, c)| *c)
}

impl Engine {
    /// `apply_damage(source, target, amount, type, controller, attacker=, target_player_index=)`.
    /// For a direct hit, resolve the source card from its board entity ID.
    /// Only an omitted target defaults to the opposing leader. An explicit
    /// target is a follower entity or a leader sentinel from `leader_target_id`.
    pub fn apply_damage(
        &mut self,
        source_unit: Option<i64>,
        target: Option<i64>,
        amount: i64,
        dt: DamageType,
        controller: i64,
        target_player_index: Option<i64>,
    ) -> RuleResult<DamageResult> {
        self.apply_damage_full(source_unit, target, amount, dt, controller, None, target_player_index)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn apply_damage_full(
        &mut self,
        source_unit: Option<i64>,
        target: Option<i64>,
        amount: i64,
        dt: DamageType,
        controller: i64,
        attacker: Option<i64>,
        target_player_index: Option<i64>,
    ) -> RuleResult<DamageResult> {
        let source = self.board_damage_source(source_unit);
        self.apply_damage_from(source, target, amount, dt, controller, attacker, target_player_index)
    }

    fn board_damage_source(&self, entity_id: Option<i64>) -> DamageSource {
        let card_id = entity_id.and_then(|id| self.try_find_board_entity(id)).map(|obj| obj.definition().card_id);
        DamageSource { entity_id, card_id }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_damage_from(
        &mut self,
        source: DamageSource,
        target: Option<i64>,
        amount: i64,
        dt: DamageType,
        controller: i64,
        attacker: Option<i64>,
        target_player_index: Option<i64>,
    ) -> RuleResult<DamageResult> {
        // Nothing is damaged or healed (drain) once a leader has died.
        if self.terminated() {
            return Ok(DamageResult::default());
        }
        let (target_unit, target_player_index) = match target {
            Some(t @ -2..=-1) => (None, Some(leader_index_from_target_id(t))),
            Some(t) if t > 0 && self.try_find_board_entity(t).is_some_and(|e| e.is_unit()) => (Some(t), None),
            None if matches!(target_player_index, None | Some(0 | 1)) => (None, target_player_index),
            // A stale board reference never redirects damage to a leader.
            _ => return Ok(DamageResult { requested_amount: amount, ..Default::default() }),
        };
        let zero_combat_contact = amount == 0 && target_unit.is_some() && dt == DamageType::Combat && attacker.is_some();
        let zero_barrier_contact = amount == 0
            && match target_unit {
                Some(t) => self.find_unit(t)?.barrier_charges > 0,
                None => self.p(target_player_index.unwrap_or(1 - controller)).leader_barrier_charges > 0,
            };
        if amount < 0 || (amount == 0 && !zero_combat_contact && !zero_barrier_contact) {
            return Ok(DamageResult { requested_amount: amount, ..Default::default() });
        }
        if let Some(t) = target_unit {
            let (result, drain) = self.apply_damage_to_unit(source, t, amount, dt, controller, attacker)?;
            if let Some(drain) = drain {
                self.resolve_drain(drain);
            }
            return Ok(result);
        }
        let pi = target_player_index.unwrap_or(1 - controller);
        self.apply_damage_to_leader(source, pi, amount, dt, controller)
    }

    fn super_evolution_protection_active(&self, t: &Unit) -> RuleResult<bool> {
        Ok(t.super_evolved && self.entity_owner(t.entity_id)? == self.state.active_player())
    }

    pub(in crate::engine) fn effect_destroy_immunity_active(&self, t: &Unit) -> bool {
        // remove_all_abilities() clears the granted flag, so a set flag means it was granted after any
        // silence (same model as granted_last_words in death.rs); only the printed passive is gated.
        t.effect_destroy_immunity || (!t.printed_abilities_removed && t.definition.passive.destroy_immune)
    }

    pub fn attempt_effect_destroy_unit(
        &mut self,
        tid: i64,
        controller: i64,
        source_entity_id: Option<i64>,
        source_card_id: Option<i64>,
    ) -> RuleResult<bool> {
        self.attempt_effect_destroy_unit_ab(tid, controller, source_entity_id, source_card_id, None)
    }

    pub(in crate::engine) fn attempt_effect_destroy_unit_ab(
        &mut self,
        tid: i64,
        controller: i64,
        source_entity_id: Option<i64>,
        source_card_id: Option<i64>,
        ability: Option<&'static str>,
    ) -> RuleResult<bool> {
        let t = self.find_unit(tid)?;
        if self.effect_destroy_immunity_active(t) {
            let printed = !t.printed_abilities_removed && t.definition.passive.destroy_immune;
            let mut md = dict! {
                "source_card_id" => source_card_id,
                "protected_card_id" => t.definition.card_id,
                "printed_ability" => printed,
                "granted_ability" => t.effect_destroy_immunity,
            };
            if let Some(a) = ability {
                md.set("ability", a);
            }
            let mut ev = GameEvent::new(EventType::EffectDestroyPrevented, controller);
            ev.source_id = source_entity_id;
            ev.target_id = Some(tid);
            ev.metadata = md;
            self.emit(ev);
            return Ok(false);
        }
        if self.super_evolution_protection_active(t)? {
            return Ok(false);
        }
        death_cause_set(&mut self.resolution.death_causes, tid, DeathCause::EffectDestroy);
        self.find_unit_mut(tid)?.health = 0;
        Ok(true)
    }

    /// Both hits form one combat. Its casualties must leave their slots
    /// before Drain notifies listeners, including on a mutual trade.
    pub(super) fn exchange_hits(&mut self, aid: i64, tid: i64) -> RuleResult<(DamageResult, DamageResult, AfterCombat)> {
        let cp = self.current_player();
        let ad = self.find_unit(aid)?.attack;
        let cd = self.find_unit(tid)?.attack;
        let (counter, _) =
            self.apply_damage_to_unit(self.board_damage_source(Some(tid)), aid, cd, DamageType::Combat, 1 - cp, Some(tid))?;
        let (hit, drain) =
            self.apply_damage_to_unit(self.board_damage_source(Some(aid)), tid, ad, DamageType::Combat, cp, Some(aid))?;
        Ok((counter, hit, AfterCombat { target: tid, drain }))
    }

    /// Use damage after prevention, before clamping to remaining health.
    /// A prevented hit never drains. A heal at full health still triggers.
    fn combat_drain(&self, dt: DamageType, attacker: Option<i64>, amount: i64) -> RuleResult<Option<Drain>> {
        if dt != DamageType::Combat || amount <= 0 {
            return Ok(None);
        }
        let Some(attacker) = attacker else { return Ok(None) };
        let Some(unit) = self.try_find_board_entity(attacker).and_then(BoardCard::as_unit) else { return Ok(None) };
        let owner = self.state.active_player();
        Ok((unit.has_rt(Rt::Drain) && self.entity_owner(attacker)? == owner).then_some(Drain {
            owner,
            attacker,
            card_id: unit.definition.card_id,
            amount,
        }))
    }

    pub(super) fn resolve_drain(&mut self, drain: Drain) {
        if self.terminated() {
            return;
        }
        let p = self.pm(drain.owner);
        let before = p.health;
        p.health = (before + drain.amount).min(p.max_health);
        let actual = p.health - before;
        for kind in [EventType::DrainHealed, EventType::LeaderHealed] {
            let mut ev = GameEvent::new(kind, drain.owner);
            ev.source_id = Some(drain.attacker);
            ev.amount = actual;
            ev.metadata = dict! {"card_id" => drain.card_id, "requested_amount" => drain.amount};
            self.emit(ev);
        }
    }

    fn apply_damage_to_unit(
        &mut self,
        source: DamageSource,
        tid: i64,
        mut amount: i64,
        dt: DamageType,
        controller: i64,
        attacker: Option<i64>,
    ) -> RuleResult<(DamageResult, Option<Drain>)> {
        let requested = amount;
        if amount < 0 {
            return Ok((DamageResult { requested_amount: amount, ..Default::default() }, None));
        }
        let t = self.find_unit(tid)?;
        let health_before = t.health;
        let tcard = t.definition;
        let mut prevented = 0;
        let mut barrier_consumed = false;
        if amount > 0 && self.super_evolution_protection_active(t)? {
            prevented += amount;
            let mut ev = GameEvent::new(EventType::DamagePrevented, controller);
            ev.target_id = Some(tid);
            ev.amount = amount;
            ev.metadata = dict! {"super_evolved" => true, "damage_type" => dt.as_str()};
            source.emit(self, ev);
            amount = 0;
        }
        let t = self.find_unit(tid)?;
        let replacement = if t.printed_abilities_removed { None } else { tcard.passive.replacement };
        if let Some((threshold, rep)) = replacement {
            if amount >= threshold {
                let pr = amount - rep;
                amount = rep;
                prevented += pr;
                let mut ev = GameEvent::new(EventType::DamagePrevented, controller);
                ev.target_id = Some(tid);
                ev.amount = pr;
                ev.metadata = dict! {
                    "incoming_damage_replacement" => true,
                    "damage_type" => dt.as_str(),
                    "threshold" => threshold,
                    "requested_amount" => requested,
                    "replacement_amount" => rep,
                    "card_id" => tcard.card_id,
                };
                source.emit(self, ev);
            }
        }
        if amount >= 0 && self.find_unit(tid)?.barrier_charges > 0 {
            self.find_unit_mut(tid)?.barrier_charges -= 1;
            prevented += amount;
            barrier_consumed = true;
            let mut ev = GameEvent::new(EventType::DamagePrevented, controller);
            ev.target_id = Some(tid);
            ev.amount = amount;
            ev.metadata = dict! {"barrier" => true};
            source.emit(self, ev);
            let mut ev = GameEvent::new(EventType::BarrierConsumed, controller);
            ev.target_id = Some(tid);
            ev.metadata = dict! {"card_id" => tcard.card_id};
            self.emit(ev);
        }
        let actual = if barrier_consumed { 0 } else { amount.min(health_before) };
        self.find_unit_mut(tid)?.health -= actual;
        let mut health_after = self.find_unit(tid)?.health;
        let mut lethal = health_after <= 0;
        if actual > 0 {
            let mut ev = GameEvent::new(EventType::DamageApplied, controller);
            ev.target_id = Some(tid);
            ev.amount = actual;
            ev.metadata = dict! {"damage_type" => dt.as_str()};
            source.emit(self, ev);
        }
        match dt {
            DamageType::Combat => {
                if lethal {
                    death_cause_set(&mut self.resolution.death_causes, tid, DeathCause::Combat);
                }
            }
            DamageType::Effect if lethal => {
                death_cause_setdefault(&mut self.resolution.death_causes, tid, DeathCause::ZeroHealth);
            }
            _ => {}
        }
        if dt == DamageType::Combat {
            if let Some(a) = attacker {
                if self.find_unit(a)?.has_rt(Rt::Bane) {
                    let acard = self.find_unit(a)?.definition.card_id;
                    let mut ev = GameEvent::new(EventType::BaneTriggered, controller);
                    ev.source_id = Some(a);
                    ev.target_id = Some(tid);
                    ev.metadata = dict! {"card_id" => acard};
                    self.emit(ev);
                    if self.attempt_effect_destroy_unit_ab(tid, controller, Some(a), Some(acard), Some("必杀"))? {
                        health_after = 0;
                        lethal = true;
                    }
                }
            }
        }
        let drain = self.combat_drain(dt, attacker, if barrier_consumed { 0 } else { amount })?;
        if actual > 0 && self.find_unit(tid)?.health > 0 {
            let owner = self.entity_owner(tid)?;
            let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(tid))?));
            let hnow = self.find_unit(tid)?.health;
            let mut ev = GameEvent::new(EventType::FollowerDamagedSurvived, owner);
            ev.source_id = Some(tid);
            ev.amount = actual;
            ev.metadata = dict! {
                "source" => snap,
                "card_id" => tcard.card_id,
                "damage_type" => dt.as_str(),
                "damage_source_card_id" => source.card_id,
                "damage_source_entity_id" => source.entity_id,
                "health_before" => health_before,
                "health_after" => hnow,
            };
            self.emit(ev);
        }
        Ok((
            DamageResult {
                requested_amount: requested,
                prevented_amount: prevented,
                actual_amount: actual,
                target_health_before: health_before,
                target_health_after: health_after,
                barrier_consumed,
                lethal,
            },
            drain,
        ))
    }

    /// Ambush is lost when the follower attacks (turns.rs) or deals damage with its own
    /// ability. The dealer ID must identify the follower itself. A spell,
    /// crest, amulet or departed unit never matches a follower on board.
    pub(in crate::engine) fn ability_damage_breaks_ambush(
        &mut self,
        source_entity_id: Option<i64>,
        amount: i64,
    ) -> RuleResult {
        let sid = match source_entity_id {
            Some(s) if amount > 0 => s,
            _ => return Ok(()),
        };
        self.lose_ambush(sid)?;
        Ok(())
    }

    pub(super) fn lose_ambush(&mut self, sid: i64) -> RuleResult {
        if !self.try_find_board_entity(sid).and_then(|e| e.as_unit()).is_some_and(|u| u.ambush_active) {
            return Ok(());
        }
        let owner = self.entity_owner(sid)?;
        self.find_unit_mut(sid)?.ambush_active = false;
        let mut ev = GameEvent::new(EventType::AmbushLost, owner);
        ev.source_id = Some(sid);
        self.emit(ev);
        Ok(())
    }

    /// Resolve a source by identity first. A different copy in the same
    /// slot, or a transformation retaining the entity ID, cannot replace it.
    pub(crate) fn leader_damage_source_slot(&self, m: &LeaderDamageModifier) -> Option<(i64, usize)> {
        let sc = m.source_controller.filter(|&p| p == 0 || p == 1)?;
        let (id, card) = (m.source_entity_id?, m.source_card_id?);
        let slot = self.p(sc).board.iter().position(|e| e.entity_id() == id && e.definition().card_id == card)?;
        Some((sc, slot))
    }

    pub(crate) fn leader_damage_modifier_active(&self, m: &LeaderDamageModifier) -> bool {
        m.lifetime.duration() != ModifierDuration::WhileSourceInPlay || self.leader_damage_source_slot(m).is_some()
    }

    pub(crate) fn leader_damage_summary(&self, pi: i64) -> LeaderDamageSummary {
        let mut result = LeaderDamageSummary::default();
        for m in &self.p(pi).leader_damage_modifiers {
            if self.leader_damage_modifier_active(m) {
                result.active = true;
                match m.mode {
                    LeaderDamageMode::Additive => result.additive += m.amount,
                    LeaderDamageMode::SetZeroIfPositive => result.replacements.push(m.modifier_id),
                }
            }
        }
        result
    }

    fn apply_damage_to_leader(
        &mut self,
        source: DamageSource,
        pi: i64,
        amount: i64,
        dt: DamageType,
        controller: i64,
    ) -> RuleResult<DamageResult> {
        let health_before = self.p(pi).health;
        let LeaderDamageSummary { additive: modifier_amount, replacements: rep_ids, .. } = self.leader_damage_summary(pi);
        let mut modified = 0.max(amount + modifier_amount);
        let mut prevented = 0;
        let mut barrier_consumed = false;
        if modified > 0 && !rep_ids.is_empty() {
            prevented = modified;
            modified = 0;
            let mut ev = GameEvent::new(EventType::DamagePrevented, controller);
            ev.amount = prevented;
            ev.metadata = dict! {
                "target_player" => pi,
                "leader_damage_replacement" => true,
                "damage_type" => dt.as_str(),
                "requested_amount" => amount,
                "modifier_ids" => Val::ints(&rep_ids),
            };
            source.emit(self, ev);
        } else if modified >= 0 && self.p(pi).leader_barrier_charges > 0 {
            self.pm(pi).leader_barrier_charges -= 1;
            prevented = modified;
            modified = 0;
            barrier_consumed = true;
            let mut ev = GameEvent::new(EventType::DamagePrevented, controller);
            ev.amount = prevented;
            ev.metadata = dict! {"target_player" => pi, "barrier" => true, "damage_type" => dt.as_str()};
            source.emit(self, ev);
            let mut ev = GameEvent::new(EventType::BarrierConsumed, controller);
            ev.metadata = dict! {"target_player" => pi, "leader_barrier" => true};
            self.emit(ev);
        }
        let actual = modified.min(health_before);
        self.pm(pi).health -= actual;
        if actual > 0 {
            self.pm(pi).leader_damaged_this_turn = true;
        }
        let mut ev = GameEvent::new(EventType::DamageApplied, controller);
        ev.amount = actual;
        ev.metadata = dict! {
            "target_player" => pi,
            "damage_type" => dt.as_str(),
            "base_amount" => amount,
            "modifier_amount" => modifier_amount,
            "replacement_modifier_ids" => Val::ints(&rep_ids),
            "barrier_consumed" => barrier_consumed,
        };
        source.emit(self, ev);
        if actual > 0
            && (rb().has_listener_event(EventType::LeaderDamaged)
                || self.state.players.iter().any(|p| {
                    p.emblems.iter().any(|e| e.definition.triggers.iter().any(|t| &*t.trigger == "leader_damaged"))
                }))
        {
            let mut ldev = GameEvent::new(EventType::LeaderDamaged, pi);
            ldev.source_id = Some(leader_target_id(pi));
            ldev.amount = actual;
            self.emit(ldev);
        }
        if let Some(drain) = self.combat_drain(dt, source.entity_id, modified)? {
            self.resolve_drain(drain);
        }
        let after = self.p(pi).health;
        Ok(DamageResult {
            requested_amount: amount,
            prevented_amount: prevented,
            actual_amount: actual,
            target_health_before: health_before,
            target_health_after: after,
            barrier_consumed,
            lethal: after <= 0,
        })
    }
}
