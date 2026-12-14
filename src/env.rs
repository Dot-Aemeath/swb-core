//! `ShadowverseEnv` action layer: `action-112-v2` encoding, masks, page turns,
//! truncation. Observation encoding lives in `obs.rs`.

pub use crate::engine::guard;
#[cfg(feature = "search")]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use crate::bundle::Card;
use crate::engine::{Engine, EngineError, GameConfig};
use crate::state::*;

mod decision;
pub(crate) mod overlay;

pub use crate::state::{MAX_BOARD, MAX_HAND};
pub const END_TURN: usize = 0;
pub const PLAY_OFFSET: usize = 1;
pub const ATTACK_OFFSET: usize = PLAY_OFFSET + MAX_HAND;
pub const TARGETS_PER_ATTACKER: usize = 1 + MAX_BOARD;
pub const EVOLVE_OFFSET: usize = ATTACK_OFFSET + MAX_BOARD * TARGETS_PER_ATTACKER;
pub const CHOICE_OFFSET: usize = EVOLVE_OFFSET + MAX_BOARD;
pub const MAX_CHOICE_OPTIONS: usize = 16;
pub const GRAVEYARD_PAGE_SIZE: usize = 16;
pub const GRAVEYARD_CHOICE_OFFSET: usize = CHOICE_OFFSET + MAX_CHOICE_OPTIONS;
pub const GRAVEYARD_PREV_PAGE: usize = GRAVEYARD_CHOICE_OFFSET;
pub const GRAVEYARD_NEXT_PAGE: usize = GRAVEYARD_CHOICE_OFFSET + 1;
pub const GRAVEYARD_SLOT_OFFSET: usize = GRAVEYARD_CHOICE_OFFSET + 2;
pub const MAX_SPECIAL_MODES: usize = 3;
pub const MODE_PLAY_OFFSET: usize = GRAVEYARD_SLOT_OFFSET + GRAVEYARD_PAGE_SIZE;
pub const SUPER_EVOLVE_OFFSET: usize = MODE_PLAY_OFFSET + MAX_HAND * MAX_SPECIAL_MODES;
pub const USE_EXTRA_PP: usize = SUPER_EVOLVE_OFFSET + MAX_BOARD;
pub const ACTION_SIZE: usize = USE_EXTRA_PP + 1;

pub type Mask = [bool; ACTION_SIZE];

pub struct Env {
    pub core: Engine,
    pub graveyard_page: usize,
    pub last_choice_key: Option<(ChoiceOrigin, i64)>,
    pub truncated: bool,
    pub agent_steps: i64,
    pub max_game_turns: Option<i64>,
    pub max_agent_steps: Option<i64>,
    pub v4_unknown: Option<overlay::ObsV4Unknown>,
    decision: decision::Decision,
    // Local cache continuity only. A decision is stamped lazily by the
    // teacher. Search nodes that are never visited incur no ID allocation.
    // Neither stamp is part of the game, its observation or state keys.
    decision_id: OnceLock<u64>,
    pub(crate) previous_decision: Option<(u64, u16)>,
}

impl Clone for Env {
    /// Search-friendly clone: the derived mask cache is not copied.
    fn clone(&self) -> Self {
        Env {
            core: self.core.clone(),
            graveyard_page: self.graveyard_page,
            last_choice_key: self.last_choice_key,
            truncated: self.truncated,
            agent_steps: self.agent_steps,
            max_game_turns: self.max_game_turns,
            max_agent_steps: self.max_agent_steps,
            v4_unknown: self.v4_unknown.clone(),
            decision: decision::Decision::new(),
            decision_id: self.decision_id.clone(),
            previous_decision: self.previous_decision,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StepOut {
    pub reward: f32,
    pub terminated: bool,
    pub truncated: bool,
}

/// Silence the default panic printer for engine-raised errors.
pub fn install_quiet_panic_hook() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if info.payload().downcast_ref::<EngineError>().is_some() {
                return;
            }
            prev(info);
        }));
    });
}

pub use crate::deck::{deck_from_ids, validate_constructed_deck, CONSTRUCTED_DECK_SIZE, MAX_COPIES_PER_NAME};

impl Env {
    pub fn new(deck_a: Vec<Card>, class_a: i64, deck_b: Vec<Card>, class_b: i64, seed: u64) -> Self {
        let core = Engine::new(deck_a, deck_b, class_a, class_b, seed, GameConfig::official());
        Env {
            core,
            graveyard_page: 0,
            last_choice_key: None,
            truncated: false,
            agent_steps: 0,
            max_game_turns: Some(200),
            max_agent_steps: Some(2000),
            v4_unknown: None,
            decision: decision::Decision::new(),
            decision_id: OnceLock::new(),
            previous_decision: None,
        }
    }

    pub fn reset(&mut self, seed: u64) -> Result<(), EngineError> {
        Self::validate_config(&self.core.cfg)?;
        if self.core.cfg.enable_mulligan && self.core.cfg.starting_hand > MAX_CHOICE_OPTIONS.ilog2() as usize {
            return Err(EngineError::Illegal("mulligan exceeds the action space".into()));
        }
        self.core.try_reset(Some(seed))?;
        self.graveyard_page = 0;
        self.last_choice_key = None;
        self.truncated = false;
        self.agent_steps = 0;
        self.decision.invalidate();
        self.decision_id.take();
        self.previous_decision = None;
        self.sync_choice_page();
        Ok(())
    }

    pub fn decision_player(&self) -> i64 {
        self.core.decision_player()
    }

    #[cfg(feature = "search")]
    pub(crate) fn decision_id(&self) -> u64 {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        *self.decision_id.get_or_init(|| NEXT.fetch_add(1, Ordering::Relaxed))
    }

    fn record_step(&mut self, action: Option<usize>) {
        self.previous_decision = self.decision_id.take().zip(action.map(|a| a as u16));
        self.agent_steps += 1;
        self.update_truncation();
    }

    fn sync_choice_page(&mut self) {
        let key = self.core.state.pending_choice().map(|r| (r.continuation_id, r.request_id));
        if key != self.last_choice_key {
            self.graveyard_page = 0;
            self.last_choice_key = key;
            self.decision.invalidate();
        }
    }

    fn update_truncation(&mut self) {
        if self.core.terminated() {
            self.truncated = false;
            return;
        }
        let tl = self.max_game_turns.is_some_and(|m| self.core.turn() > m);
        let sl = self.max_agent_steps.is_some_and(|m| self.agent_steps >= m);
        self.truncated = tl || sl;
    }

    pub fn can_cancel_extra_pp(&self) -> bool {
        !self.truncated && self.core.can_cancel_extra_pp(self.core.current_player())
    }

    /// Explicit replay/UI operation. Do not introduce a reserve/cancel
    /// cycle into the policy mask or reuse an old search subtree.
    pub fn cancel_extra_pp(&mut self) -> Result<(), EngineError> {
        if !self.can_cancel_extra_pp() {
            return Err(EngineError::Illegal("No Extra PP reservation to cancel".into()));
        }
        self.decision.invalidate();
        let pi = self.core.current_player();
        self.core.cancel_extra_pp(pi)?;
        self.record_step(None);
        self.sync_choice_page();
        Ok(())
    }

    pub fn step(&mut self, action: usize) -> Result<StepOut, EngineError> {
        let selection = self.select_action(action)?;
        self.apply_selection(action, selection)
    }

    /// Branch from one validated parent decision. Siblings reuse its mask,
    /// entity IDs and command mapping. Page navigation affects the child only.
    pub fn fork_step(&mut self, action: usize) -> Result<(Self, StepOut), EngineError> {
        let selection = self.select_action(action)?;
        let mut child = self.clone();
        let outcome = child.apply_selection(action, selection)?;
        Ok((child, outcome))
    }

    fn apply_selection(&mut self, action: usize, selection: decision::Selection) -> Result<StepOut, EngineError> {
        let acting = self.decision_player();
        self.decision.invalidate();
        let cmd = match selection {
            decision::Selection::Page(page) => {
                self.graveyard_page = page;
                self.record_step(Some(action));
                return Ok(StepOut { reward: 0.0, terminated: false, truncated: self.truncated });
            }
            decision::Selection::Execute(c) => c,
        };
        self.core.try_apply(&cmd)?;
        self.record_step(Some(action));
        self.sync_choice_page();
        let reward = match self.core.state.winner() {
            None => 0.0,
            Some(w) if w == acting => 1.0,
            Some(_) => -1.0,
        };
        Ok(StepOut { reward, terminated: self.core.terminated(), truncated: self.truncated })
    }
}
