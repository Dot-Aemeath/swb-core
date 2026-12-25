//! Attack declaration, reaction windows and combat commit.
use super::*;
use crate::dict;
use crate::val::{ObjRef, Val};

use super::continuation::{AttackFrame, AttackPhase};
/// Shared by legal move enumeration and direct command validation.
/// The opponent's guard scan is shared by all ready attackers in a mask.
pub(super) struct AttackTargets {
    units: bool,
    leader: bool,
    guarded: bool,
}

fn visible_target(t: &Unit) -> Result<(), &'static str> {
    if t.ambush_active {
        return Err("Cannot attack an ambush follower");
    }
    if t.has_intimidate() {
        return Err("Cannot attack an intimidate follower");
    }
    Ok(())
}

impl AttackTargets {
    pub(super) fn leader(&self) -> bool {
        self.leader
    }
    pub(super) fn follower(&self, unit: &Unit) -> Result<(), &'static str> {
        if !self.units {
            return Err("Attacker cannot attack units");
        }
        visible_target(unit)?;
        if self.guarded && !unit.has_guard() {
            return Err("A guard follower must be attacked");
        }
        Ok(())
    }
}

impl Engine {
    pub(super) fn attack_targets(&self, attacker: &Unit, guard: bool) -> AttackTargets {
        let guarded = guard && !self.unit_ignores_ward(attacker);
        let max_mana = self.p(self.current_player()).max_mana;
        AttackTargets {
            units: attacker.can_attack_units_with_mana(max_mana),
            leader: !guarded && attacker.can_attack_leader_with_mana(max_mana),
            guarded,
        }
    }
    pub fn is_follower_attack_target(t: &Unit) -> bool {
        visible_target(t).is_ok()
    }

    pub fn unit_ignores_ward(&self, u: &Unit) -> bool {
        u.ignores_ward || (!u.printed_abilities_removed && u.definition.passive.ignores_ward)
    }

    fn unit_present(&self, pi: i64, id: i64, oid: u64) -> bool {
        self.p(pi).board.iter().any(|e| e.entity_id() == id && e.oid() == oid)
    }

    pub(super) fn can_declare_attack(p: &PlayerState, u: &Unit) -> bool {
        u.can_attack
            && u.attacks_remaining > 0
            && !u.blocked_by_overflow(p.max_mana)
            && !reached_name_limit(&p.attackers_this_turn, u.definition)
    }

    pub(super) fn has_available_guard(defender: &PlayerState) -> bool {
        defender.board.iter().filter_map(BoardCard::as_unit).any(|u| u.has_guard() && Self::is_follower_attack_target(u))
    }

    pub(super) fn perform_attack(&mut self, attacker_id: i64, target_id: Option<i64>) -> RuleResult {
        let cp = self.current_player();
        let a = match self.p(cp).board.iter().find(|e| e.entity_id() == attacker_id) {
            Some(BoardCard::Unit(u)) => u,
            _ => return reject(format!("Unit {attacker_id} is not on the expected board")),
        };
        if !Self::can_declare_attack(self.p(cp), a) {
            return reject("Attacker cannot attack");
        }
        let opponent = self.p(1 - cp);
        let targets = self.attack_targets(a, Self::has_available_guard(opponent));
        let target = match target_id {
            None if targets.leader() => None,
            None => return reject("Leader is not a legal target"),
            Some(t) => {
                let Some(tu) = opponent.board.iter().find(|e| e.entity_id() == t).and_then(BoardCard::as_unit) else {
                    return reject(format!("Unit {t} is not on the expected board"));
                };
                if let Err(reason) = targets.follower(tu) {
                    return reject(reason);
                }
                Some(ObjRef::of_unit(tu))
            }
        };
        let attacker = ObjRef::of_unit(a);
        self.resolution.active_super_evolution_attack = match target {
            Some(t) if a.super_evolved => Some(SuperEvolutionAttackContext {
                controller: cp,
                attacker_id: a.entity_id,
                target_id: t.eid,
                attacker_card_id: a.definition.card_id,
                attacker_name: a.definition.name.clone(),
                bonus_resolved: false,
            }),
            _ => None,
        };
        self.pm(cp).attackers_this_turn.push(attacker.card);
        self.pm(cp).follower_attacks_this_turn += 1;
        if target.is_none() {
            self.pm(cp).follower_leader_attacks_this_turn += 1;
        }
        let fat = self.p(cp).follower_attacks_this_turn;
        let mut ev = GameEvent::new(EventType::AttackDeclared, cp);
        ev.source_id = Some(attacker.eid);
        ev.target_id = target_id;
        ev.metadata = dict! {
            "source" => Val::Board(attacker),
            "target" => target.map_or(Val::None,Val::Board),
            "follower_attacks_this_turn" => fat,
        };
        self.emit(ev);
        // Ambush ends on attack even if the target leaves before damage.
        self.lose_ambush(attacker.eid)?;
        self.resolve_event_queue()?;
        self.continue_attack(attacker, target, AttackPhase::Declared)?;
        Ok(())
    }

    /// Both synchronous and resumed attacks enter here after AttackDeclared
    /// and again after CombatStarted. A transform keeps its entity id but
    /// replaces the object taking part in combat.
    pub(super) fn continue_attack(&mut self, attacker: ObjRef, target: Option<ObjRef>, phase: AttackPhase) -> RuleResult {
        if self.terminated() {
            return Ok(());
        }
        if self.state.pending_choice().is_some() {
            self.pause_action(Continuation::Attack(AttackFrame { attacker, target, phase }))?;
            return Ok(());
        }
        let declared = phase == AttackPhase::Declared;
        let cp = self.current_player();
        if !self.unit_present(cp, attacker.eid, attacker.oid) {
            return Ok(());
        }
        if declared {
            // Commit the attack once even if its ability removed the target.
            self.find_unit_mut(attacker.eid)?.consume_attack();
        }
        let Some(t) = target else {
            self.attack_leader(attacker.eid)?;
            return Ok(());
        };
        if !self.unit_present(1 - cp, t.eid, t.oid) {
            return Ok(());
        }
        if declared {
            self.emit_combat_started(attacker.eid, t.eid)?;
            self.resolve_event_queue()?;
            self.continue_attack(attacker, Some(t), AttackPhase::Combat)?;
        } else {
            self.finish_attack_combat(attacker.eid, t.eid)?;
        }
        Ok(())
    }

    fn attack_leader(&mut self, aid: i64) -> RuleResult {
        if self.terminated() {
            return Ok(());
        }
        let cp = self.current_player();
        let atk = self.find_unit(aid)?.attack;
        let r = self.apply_damage_full(Some(aid), None, atk, DamageType::Combat, cp, Some(aid), None)?;
        let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(aid))?));
        let mut ev = GameEvent::new(EventType::DamageDealt, cp);
        ev.source_id = Some(aid);
        ev.amount = r.actual_amount;
        ev.metadata = dict! {"source" => snap, "target_player" => 1 - cp};
        self.emit(ev);
        Ok(())
    }

    fn emit_combat_started(&mut self, aid: i64, tid: i64) -> RuleResult {
        let cp = self.current_player();
        let mut ev = GameEvent::new(EventType::CombatStarted, cp);
        ev.source_id = Some(aid);
        ev.target_id = Some(tid);
        ev.metadata = dict! {
            "source" => Val::Board(ObjRef::of(self.find_board_entity(Some(aid))?)),
            "target" => Val::Board(ObjRef::of(self.find_board_entity(Some(tid))?)),
        };
        self.emit(ev);
        Ok(())
    }

    fn finish_attack_combat(&mut self, aid: i64, tid: i64) -> RuleResult {
        if self.terminated() {
            return Ok(());
        }
        let cp = self.current_player();
        if !self.p(cp).board.iter().any(|e| e.entity_id() == aid)
            || !self.p(1 - cp).board.iter().any(|e| e.entity_id() == tid)
        {
            return Ok(());
        }
        let (rc, rt, after) = self.exchange_hits(aid, tid)?;
        let sa = Val::Board(ObjRef::of(self.find_board_entity(Some(aid))?));
        let st = Val::Board(ObjRef::of(self.find_board_entity(Some(tid))?));
        let mut ev = GameEvent::new(EventType::DamageDealt, cp);
        ev.source_id = Some(aid);
        ev.target_id = Some(tid);
        ev.amount = rt.actual_amount;
        ev.metadata = dict! {"source" => sa.clone(), "target" => st.clone()};
        self.emit(ev);
        let mut ev = GameEvent::new(EventType::DamageDealt, 1 - cp);
        ev.source_id = Some(tid);
        ev.target_id = Some(aid);
        ev.amount = rc.actual_amount;
        ev.metadata = dict! {"source" => st, "target" => sa};
        self.emit(ev);
        self.stabilize_after_combat(Some(after))?;
        Ok(())
    }
}
