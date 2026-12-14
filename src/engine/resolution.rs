//! Transient work owned by a single match. The engine alone can mutate
//! this state. Reset replaces the entire value, even at a nested pause.
use super::*;

#[derive(Clone, Default)]
pub struct Resolution {
    pub stabilizing: bool,
    pub death_causes: Vec<(i64, DeathCause)>,
    pub suspended_batch: Option<death::DeathWindow>,
    pub defer_last_words: bool,
    pub deferred_death_batches: std::collections::VecDeque<death::DeathWindow>,
    /// (Last Words entity, event with the original eligible sources). Departure
    /// and its public log are immediate even when these reactions must wait.
    pub deferred_departures: Vec<(i64, GameEvent)>,
    /// A crest can occupy a slot before countdowns. Entry listeners see
    /// the board after the automatic countdown changes have finished.
    pub deferred_start_summons: Option<Vec<GameEvent>>,
    pub(super) continuation: Option<Continuation>,
    pub(crate) suspended_event_stack: Vec<events::PendingEvent>,
    pub active_super_evolution_attack: Option<SuperEvolutionAttackContext>,
    pub(crate) boost: Boost,
    pub emblem_batches: Batches<EmblemBatch>,
    pub listener_batches: Batches<ListenerBatch>,
    pub emblem_expiration_batches: Batches<Expiration>,
}

/// Spell and Accelerate use the same indivisible grant. The last source
/// after consumption is retained only for legacy replay fingerprints.
#[derive(Clone, Copy, Default)]
pub(crate) struct BoostSource {
    pub player: i64,
    pub card: i64,
    pub entity: Option<i64>,
}

#[derive(Clone, Copy, Default)]
pub(crate) enum Boost {
    #[default]
    Idle,
    Waiting {
        source: BoostSource,
        amount: i64,
    },
    Delivered(BoostSource),
}

impl Boost {
    pub(crate) fn source(&self) -> BoostSource {
        match *self {
            Self::Idle => BoostSource::default(),
            Self::Waiting { source, .. } | Self::Delivered(source) => source,
        }
    }
    fn take(&mut self) -> Option<(BoostSource, i64)> {
        let Self::Waiting { source, amount } = *self else {
            return None;
        };
        *self = Self::Delivered(source);
        Some((source, amount))
    }
}

impl Resolution {
    pub fn pending_boost(&self) -> Option<i64> {
        if let Boost::Waiting { amount, .. } = self.boost {
            Some(amount)
        } else {
            None
        }
    }

    pub(super) fn take_boost(&mut self) -> Option<(BoostSource, i64)> {
        self.boost.take()
    }
}

/// First unfinished part of a settlement. A choice may legitimately
/// leave work in more than one queue. The order is diagnostic only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Events,
    Effects,
    Action,
    Reactions,
    LastWords,
    DeathWindows,
    Departures,
    Deferral,
    Stabilization,
    StartSummons,
    Causes,
    Emblems,
    Expirations,
    Listeners,
    Spellboost,
    PendingDeath,
}

impl Engine {
    pub fn pending_work(&self) -> Option<Work> {
        let r = &self.resolution;
        if !self.state.event_queue.is_empty() {
            return Some(Work::Events);
        }
        if !self.state.effect_stack.is_empty() {
            return Some(Work::Effects);
        }
        if r.continuation.is_some() {
            return Some(Work::Action);
        }
        if !r.suspended_event_stack.is_empty() {
            return Some(Work::Reactions);
        }
        if r.suspended_batch.is_some() {
            return Some(Work::LastWords);
        }
        if !r.deferred_death_batches.is_empty() {
            return Some(Work::DeathWindows);
        }
        if !r.deferred_departures.is_empty() {
            return Some(Work::Departures);
        }
        if r.defer_last_words {
            return Some(Work::Deferral);
        }
        if r.stabilizing {
            return Some(Work::Stabilization);
        }
        if r.deferred_start_summons.is_some() {
            return Some(Work::StartSummons);
        }
        if !r.death_causes.is_empty() {
            return Some(Work::Causes);
        }
        if !r.emblem_batches.is_empty() {
            return Some(Work::Emblems);
        }
        if !r.emblem_expiration_batches.is_empty() {
            return Some(Work::Expirations);
        }
        if !r.listener_batches.is_empty() {
            return Some(Work::Listeners);
        }
        if r.pending_boost().is_some() {
            return Some(Work::Spellboost);
        }
        if self.state.players.iter().any(|p| p.board.iter().any(BoardCard::pending_death)) {
            return Some(Work::PendingDeath);
        }
        None
    }

    /// Read-only diagnostics for offline scenarios. Player features are
    /// computed from the public projections, never from this accessor.
    pub fn resolution(&self) -> &Resolution {
        &self.resolution
    }

    /// Scenario hook for an explicit hand boost without a printed spell.
    pub fn spellboost_hand(&mut self, player: i64, amount: i64) -> RuleResult {
        self.request_boost(player, amount, 0, None)?;
        Ok(())
    }

    pub(super) fn request_boost(&mut self, player: i64, amount: i64, card: i64, entity: Option<i64>) -> RuleResult {
        if !matches!(player, 0 | 1) || amount < 0 {
            return Err(EngineError::invariant("invalid spellboost request"));
        }
        if self.resolution.pending_boost().is_some() {
            return Err(EngineError::invariant("overlapping spellboost requests"));
        }
        self.resolution.boost = Boost::Waiting { source: BoostSource { player, card, entity }, amount };
        self.try_spellboost_hand()?;
        Ok(())
    }
}
