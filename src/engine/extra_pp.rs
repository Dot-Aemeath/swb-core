//! Reserve, spend or release the second player's extra mana.
use super::*;
use crate::dict;

impl Engine {
    pub fn can_use_extra_pp(&self, pi: i64) -> bool {
        if pi != self.current_player() {
            return false;
        }
        let p = self.p(pi);
        self.state.phase() == Phase::Main
            && pi != self.state.first_player()
            && p.extra_pp_available
            && p.extra_pp_uses < 2
            && p.extra_pp_active_turn.is_none()
    }

    pub(super) fn perform_use_extra_pp(&mut self, pi: i64) -> RuleResult {
        if !self.can_use_extra_pp(pi) {
            return reject("Extra PP is not available");
        }
        let turn = self.turn();
        let p = self.pm(pi);
        let before = p.mana;
        p.extra_pp_available = false;
        p.extra_pp_active_turn = Some(turn);
        p.extra_pp_pending = true;
        p.mana += 1;
        let (after, maxm, uses) = (p.mana, p.max_mana, p.extra_pp_uses);
        let mut ev = GameEvent::new(EventType::ExtraPpActivated, pi);
        ev.amount = 1;
        ev.metadata = dict! {"before" => before, "after" => after, "max_mana" => maxm, "uses" => uses, "pending" => true};
        self.emit(ev);
        Ok(())
    }

    pub(in crate::engine) fn commit_extra_pp_for_cost(&mut self, pi: i64, cost: i64) {
        let p = self.pm(pi);
        if !p.extra_pp_pending {
            return;
        }
        let base_remaining = p.mana - 1;
        if cost <= base_remaining {
            return;
        }
        p.extra_pp_pending = false;
        p.extra_pp_uses += 1;
        let (mana, maxm, uses) = (p.mana, p.max_mana, p.extra_pp_uses);
        let mut ev = GameEvent::new(EventType::ExtraPpUsed, pi);
        ev.amount = 1;
        ev.metadata = dict! {"cost" => cost, "base_pp_remaining" => base_remaining, "mana_before_payment" => mana, "max_mana" => maxm, "uses" => uses};
        self.emit(ev);
    }

    pub fn can_cancel_extra_pp(&self, pi: i64) -> bool {
        if self.terminated()
            || self.state.phase() != Phase::Main
            || self.state.pending_choice().is_some()
            || pi != self.current_player()
            || pi == self.state.first_player()
        {
            return false;
        }
        let p = self.p(pi);
        p.extra_pp_pending && p.extra_pp_active_turn == Some(self.turn()) && p.mana > 0
    }

    /// A client may undo a reservation before spending it. This is a separate
    /// replay operation, never a second meaning for policy action 111.
    pub fn cancel_extra_pp(&mut self, pi: i64) -> Result<(), EngineError> {
        if !self.can_cancel_extra_pp(pi) {
            return Err(*EngineError::illegal_box("No Extra PP reservation to cancel"));
        }
        self.ensure_entity_ids()?;
        self.refund_pending_extra_pp(pi)?;
        self.finish_command().map_err(EngineError::settlement_error)?;
        Ok(())
    }

    pub fn refund_pending_extra_pp(&mut self, pi: i64) -> Result<(), EngineError> {
        if !matches!(pi, 0 | 1) {
            return Err(*EngineError::illegal_box("Invalid Extra PP owner"));
        }
        let p = self.pm(pi);
        if !p.extra_pp_pending {
            return Ok(());
        }
        if p.mana < 1 {
            return Err(EngineError::Internal("Pending Extra PP has no refundable mana remaining".into()));
        }
        let before = p.mana;
        p.mana -= 1;
        p.extra_pp_available = true;
        p.extra_pp_pending = false;
        p.extra_pp_active_turn = None;
        let (after, maxm, uses) = (p.mana, p.max_mana, p.extra_pp_uses);
        let mut ev = GameEvent::new(EventType::ExtraPpRefunded, pi);
        ev.amount = 1;
        ev.metadata = dict! {"before" => before, "after" => after, "max_mana" => maxm, "uses" => uses};
        self.emit(ev);
        Ok(())
    }

    pub fn effective_mana_cap(&self, pi: i64) -> i64 {
        let p = self.p(pi);
        p.max_mana + (p.extra_pp_active_turn == Some(self.turn())) as i64
    }
}
