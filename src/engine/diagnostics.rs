//! Opt-in, read-only checks at a command boundary. These checks are also
//! usable by Rust test fixtures. They do not run in batch or search loops.
use super::*;
use std::{collections::HashSet, fmt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundaryFault {
    ActiveSeat,
    Winner,
    ChoicePhase,
    ChoiceOptions,
    ChoiceSource,
    EffectCursor,
    TurnOwner,
    PendingResolution,
    ZoneCapacity,
    Resource,
    UnitStats,
    AttackBudget,
    EntityIdentity,
    BoardIdentity,
    PublicHandSpan,
    DeathCount,
    PlayedCostMask,
}

/// For offline diagnosis only. Includes positions and queue lengths, never
/// the contents of private cards or the random state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundaryError {
    pub fault: BoundaryFault,
    pub turn: i64,
    pub active: i64,
    pub phase: Phase,
    pub request: Option<(i64, i64)>,
    pub action: Option<&'static str>,
    pub next: Option<&'static str>,
    pub effects: usize,
    pub frame: Option<(u64, i64)>,
    pub queued: usize,
    pub paused_events: usize,
    pub unfinished: Option<Work>,
    pub seat: Option<i64>,
    pub entity: Option<i64>,
}

impl fmt::Display for BoundaryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f,"{:?} turn={} active={} phase={} (seat,request)={:?} action={:?} next={:?} effects={} (frame,op)={:?} queued={} paused_events={} unfinished={:?} seat={:?} entity={:?}",
            self.fault,self.turn,self.active,self.phase.as_str(),self.request,self.action,self.next,
            self.effects,self.frame,self.queued,self.paused_events,self.unfinished,self.seat,self.entity)
    }
}
impl std::error::Error for BoundaryError {}

impl Engine {
    fn boundary_error(&self, fault: BoundaryFault, seat: Option<i64>, entity: Option<i64>) -> Box<BoundaryError> {
        let s = &self.state;
        Box::new(BoundaryError {
            fault,
            turn: s.turn(),
            active: s.active_player(),
            phase: s.phase(),
            request: s.pending_choice().map(|q| (q.player_index, q.request_id)),
            action: self.suspended_action(),
            next: self.suspended_phase(),
            effects: s.effect_stack.len(),
            frame: s.effect_stack.last().map(|f| (f.fid, f.next_index)),
            queued: s.event_queue.len(),
            paused_events: self.suspended_event_count(),
            unfinished: self.pending_work(),
            seat,
            entity,
        })
    }

    /// Inspect a fully initialized match after reset or a completed action,
    /// including an action that paused on a request. The caller chooses the
    /// sampling rate. Errors leave the original state untouched.
    pub fn validate_boundary(&self) -> Result<(), Box<BoundaryError>> {
        use BoundaryFault::*;
        let s = &self.state;
        let fail = |fault| self.boundary_error(fault, None, None);
        if !matches!(s.active_player(), 0 | 1) || !matches!(s.first_player(), 0 | 1) {
            return Err(fail(ActiveSeat));
        }
        if s.winner().is_some_and(|w| !matches!(w, 0 | 1)) {
            return Err(fail(Winner));
        }
        if let Some(Continuation::Turn(t)) = &self.resolution.continuation {
            if t.owner() != s.active_player() {
                return Err(fail(TurnOwner));
            }
        }
        for (i, f) in s.effect_stack.iter().enumerate() {
            if f.next_index < 0
                || f.next_index as usize > f.operations.len()
                || s.effect_stack[..i].iter().any(|p| p.fid == f.fid)
            {
                return Err(fail(EffectCursor));
            }
        }
        if let Some(req) = s.pending_choice() {
            if !matches!(req.player_index, 0 | 1) {
                return Err(fail(ChoicePhase));
            }
            if req.options.is_empty()
                || req.options.iter().enumerate().any(|(i, o)| req.options[..i].iter().any(|v| v.option_id == o.option_id))
            {
                return Err(fail(ChoiceOptions));
            }
            let valid = match req.continuation_id {
                ChoiceOrigin::Mulligan => self.mulligan_available(req.player_index, 0),
                ChoiceOrigin::Fusion { .. } => req.fusion_source_slot(&self.p(req.player_index).hand).is_some(),
                ChoiceOrigin::Effect { .. } => req.matches_frame(s.effect_stack.last()),
                ChoiceOrigin::Scenario(_) => true,
            };
            if !valid {
                return Err(fail(ChoiceSource));
            }
        } else if s.phase() == Phase::Main && self.pending_work().is_some() {
            return Err(fail(PendingResolution));
        }
        self.validate_zones()
    }

    fn validate_zones(&self) -> Result<(), Box<BoundaryError>> {
        use BoundaryFault::*;
        let mut ids = HashSet::new();
        let mut objects = HashSet::new();
        for (seat, p) in self.state.players.iter().enumerate() {
            let seat = seat as i64;
            let fail = |fault, id| self.boundary_error(fault, Some(seat), id);
            if p.hand.len() > self.cfg.max_hand
                || p.board.len() > self.cfg.max_board
                || p.emblems.len() + p.faiths.len() > self.cfg.leader_area_limit
            {
                return Err(fail(ZoneCapacity, None));
            }
            if p.health > p.max_health
                || p.mana < 0
                || p.mana > p.max_mana + 1
                || p.shadows < 0
                || p.evolution_points < 0
                || p.super_evolution_points < 0
            {
                return Err(fail(Resource, None));
            }
            if p.hand_span.is_some_and(|[lo, hi]| hi > p.hand.len() || hi.saturating_sub(lo) <= 1) {
                return Err(fail(PublicHandSpan, None));
            }
            let deaths = self
                .state
                .destroyed_followers
                .iter()
                .filter(|r| r.owner == seat && r.destroyed_turn == self.turn())
                .count();
            if p.followers_destroyed_this_turn != deaths as i64 {
                return Err(fail(DeathCount, None));
            }
            let mask = p.plays.base_costs().filter(|n| (1..=8).contains(n)).fold(0u8, |m, n| m | (1 << (n - 1)));
            if mask != p.plays.cost_mask() {
                return Err(fail(PlayedCostMask, None));
            }
            for id in p
                .hand
                .iter()
                .map(|h| h.entity_id)
                .chain(p.board.iter().map(BoardCard::entity_id))
                .chain(p.graveyard.iter().map(|g| g.entity_id))
                .chain(p.fusion_materials.iter().map(|m| m.entity_id))
                .chain(p.emblems.iter().map(|e| e.entity_id))
                .chain(p.faiths.iter().map(|f| f.entity_id))
            {
                if id <= 0 || id >= self.state.next_entity_id || !ids.insert(id) {
                    return Err(fail(EntityIdentity, Some(id)));
                }
            }
            for b in &p.board {
                if b.oid() == 0 || !objects.insert(b.oid()) {
                    return Err(fail(BoardIdentity, Some(b.entity_id())));
                }
                let Some(u) = b.as_unit() else {
                    continue;
                };
                let atk = u.base_attack + u.stat_modifiers.iter().map(|m| m.attack_delta).sum::<i64>();
                let hp = u.base_health + u.stat_modifiers.iter().map(|m| m.health_delta).sum::<i64>();
                if (u.attack, u.max_health) != (atk.max(0), hp.max(1))
                    || u.health > u.max_health
                    || (u.super_evolved && !u.evolved)
                {
                    return Err(fail(UnitStats, Some(u.entity_id)));
                }
                if !(0..=u.attacks_per_turn()).contains(&u.attacks_remaining) || (u.can_attack && u.attacks_remaining == 0)
                {
                    return Err(fail(AttackBudget, Some(u.entity_id)));
                }
            }
        }
        Ok(())
    }
}
