//! A turn number and its player change together. During mulligan the
//! active seat is the one exchanging cards. The first main turn starts
//! only after the second exchange has returned control to the first seat.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct TurnOrder {
    first: u8,
    active: u8,
    number: i64,
}

impl TurnOrder {
    fn checked(first: i64, active: i64, number: i64) -> Result<Self, &'static str> {
        if !matches!(first, 0 | 1) || !matches!(active, 0 | 1) {
            return Err("turn order requires seats 0 or 1");
        }
        if !(1..i64::MAX).contains(&number) {
            return Err("turn number must be positive and allow another turn");
        }
        Ok(Self { first: first as u8, active: active as u8, number })
    }

    pub(super) fn opening(first: i64) -> Self {
        Self::checked(first, first, 1).expect("validated starting player")
    }
}

impl GameState {
    #[inline]
    pub fn active_player(&self) -> i64 {
        i64::from(self.order.active)
    }

    #[inline]
    pub fn first_player(&self) -> i64 {
        i64::from(self.order.first)
    }

    #[inline]
    pub fn turn(&self) -> i64 {
        self.order.number
    }

    pub fn mulligan_completed(&self) -> [bool; 2] {
        if self.phase() != Phase::Mulligan {
            return [true, true];
        }
        let mut done = [false; 2];
        if self.order.active != self.order.first {
            done[self.order.first as usize] = true;
        }
        done
    }

    /// Fixtures and snapshot reconstruction only. This neither triggers
    /// events nor advances resources. Invalidate the environment's decision
    /// after finishing manual edits.
    pub fn set_scenario_order(&mut self, first: i64, active: i64, turn: i64) -> Result<(), &'static str> {
        self.order = TurnOrder::checked(first, active, turn)?;
        Ok(())
    }

    /// Consume exactly one outstanding exchange. True after both players.
    pub(crate) fn finish_mulligan_seat(&mut self) -> RuleResult<bool> {
        if self.phase() != Phase::Mulligan
            || self.pending_choice().is_none_or(|req| req.player_index != self.active_player())
        {
            return Err(EngineError::invariant("missing or inconsistent mulligan request"));
        }
        self.take_choice()?;
        self.order.active ^= 1;
        Ok(self.order.active == self.order.first)
    }

    /// The engine checks the settlement barrier before calling this.
    pub(crate) fn advance_turn(&mut self, owner: i64) -> RuleResult {
        if self.phase() != Phase::Main || self.active_player() != owner {
            return Err(EngineError::invariant("invalid turn owner or phase at handoff"));
        }
        self.order.number =
            self.order.number.checked_add(1).ok_or_else(|| EngineError::invariant("turn number overflow"))?;
        self.order.active ^= 1;
        Ok(())
    }
}
