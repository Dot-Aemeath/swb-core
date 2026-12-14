//! Manual and effect-driven evolution share one state change.
use super::*;
use crate::dict;
use crate::val::{ObjRef, Val};

impl Engine {
    pub fn evolution_unlock_turn(&self, pi: i64) -> i64 {
        if pi == self.state.first_player() {
            self.cfg.evolution_unlock_turn
        } else {
            self.cfg.second_player_evolution_unlock_turn
        }
    }
    pub fn super_evolution_unlock_turn(&self, pi: i64) -> i64 {
        if pi == self.state.first_player() {
            self.cfg.first_player_super_evolution_unlock_turn
        } else {
            self.cfg.second_player_super_evolution_unlock_turn
        }
    }
    pub(in crate::engine) fn super_evolution_is_unlocked(&self, pi: i64) -> bool {
        self.p(pi).turns_started >= self.super_evolution_unlock_turn(pi)
    }

    /// Requirements shared by every manual evolution on this turn.
    /// Effects that evolve a follower directly never pay EP or SEP.
    pub(super) fn evolution_payment(&self, cp: i64, sup: bool) -> Result<(), &'static str> {
        let p = self.p(cp);
        if p.evolved_this_turn {
            return Err("Evolution is not available");
        }
        if sup {
            if p.super_evolution_points <= 0 {
                return Err("No super evolution points");
            }
            if !self.super_evolution_is_unlocked(cp) {
                return Err("Super evolution is not unlocked");
            }
            if p.super_evolved_this_turn {
                return Err("Super evolution is already used this turn");
            }
        } else {
            if p.evolution_points <= 0 {
                return Err("No evolution points");
            }
            if p.turns_started < self.evolution_unlock_turn(cp) {
                return Err("Evolution is not unlocked");
            }
        }
        Ok(())
    }

    pub fn evolve_unit(&mut self, unit_id: i64, sup: bool) -> RuleResult {
        self.evolve_cmd(unit_id, sup)?;
        Ok(())
    }

    pub(super) fn perform_evolve_cmd(&mut self, unit_id: i64, sup: bool) -> RuleResult {
        let cp = self.current_player();
        let Some(u) = self.p(cp).board.iter().find(|e| e.entity_id() == unit_id).and_then(BoardCard::as_unit) else {
            return reject(format!("Unit {unit_id} is not on the expected board"));
        };
        if u.evolved {
            return reject("Evolution is not available");
        }
        if let Err(reason) = self.evolution_payment(cp, sup) {
            return reject(reason);
        }
        let p = self.pm(cp);
        if sup {
            p.super_evolution_points -= 1;
            p.super_evolved_this_turn = true;
        } else {
            p.evolution_points -= 1;
        }
        p.evolved_this_turn = true;
        self.apply_evolution_state(unit_id, cp, sup, if sup { "sep" } else { "ep" }, true)?;
        self.resolve_event_queue()?;
        if self.state.pending_choice().is_some() {
            self.pause_action(Continuation::Evolved { unit_id, super_evolved: sup })?;
        }
        Ok(())
    }

    pub fn apply_evolution_state(
        &mut self,
        uid: i64,
        owner: i64,
        sup: bool,
        cause: &'static str,
        trigger_abilities: bool,
    ) -> RuleResult<bool> {
        let turn = self.turn();
        let u = self.find_unit_mut(uid)?;
        if u.evolved {
            return Ok(false);
        }
        // Temporary attack bans still apply independently. Do not turn one
        // into a new Rush-only condition that lasts past its expiration.
        let could = u.can_attack && !u.rush_only;
        let bonus = if sup { 3 } else { 2 };
        u.evolved = true;
        u.super_evolved = sup;
        u.super_evolved_turn = if sup { Some(turn) } else { None };
        let prev_max = u.max_health;
        u.base_attack += bonus;
        u.base_health += bonus;
        u.recompute_attack();
        u.recompute_max();
        u.health += u.max_health - prev_max;
        if u.attacks_remaining > 0 {
            u.can_attack = true;
            u.rush_only = !could;
        }
        let p = self.pm(owner);
        p.followers_evolved_this_match += 1;
        for c in p.hand.iter_mut() {
            c.evolutions_while_in_hand += 1;
            if c.public_known {
                c.public_runtime_mut().evolutions += 1;
            }
        }
        let evo = p.followers_evolved_this_match;
        let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(uid))?));
        let evolved_card_id = self.find_board_entity(Some(uid))?.definition().card_id;
        let base = dict! {
            "source" => snap.clone(),
            "cause" => cause,
            "trigger_abilities" => trigger_abilities,
            "evolutions_this_match" => evo,
            "super_evolution" => sup,
        };
        if sup && trigger_abilities {
            let mut ev = GameEvent::new(EventType::FollowerEvolved, owner);
            ev.source_id = Some(uid);
            ev.metadata = base.clone().with("counts_as_evolution", true);
            self.emit(ev);
            let mut ev = GameEvent::new(EventType::FollowerSuperEvolved, owner);
            ev.source_id = Some(uid);
            ev.metadata = base.with("counts_as_evolution", false);
            self.emit(ev);
        } else {
            let et = if sup { EventType::FollowerSuperEvolved } else { EventType::FollowerEvolved };
            let mut ev = GameEvent::new(et, owner);
            ev.source_id = Some(uid);
            ev.metadata = base.with("counts_as_evolution", true);
            self.emit(ev);
        }
        // Proven on official live matches 184058 Step 24 & Step 41 (10812110 太古的妖精·露芙蕾):
        // Evolving / super-evolving increases a follower's stats and triggers
        // `follower_stats_increased` listeners (10812110, 10814120, 10361120).
        if bonus > 0 {
            let mut inc = GameEvent::new(EventType::FollowerStatsIncreased, owner);
            inc.source_id = Some(uid);
            inc.amount = bonus;
            inc.metadata = dict! {
                "source" => snap,
                "card_id" => evolved_card_id,
                "attack_delta" => bonus,
                "health_delta" => bonus,
                "cause" => cause,
            };
            self.emit(inc);
        }
        Ok(true)
    }
}
