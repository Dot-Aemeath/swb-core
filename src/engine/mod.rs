//! Deterministic game simulation. Each command enters through commands,
//! settlement owns pauses, and diagnostics observe the result.
//!
//! The engine has no dependency on observations, policies or search.
use crate::bundle::{bundle, Bundle, Card};
use crate::mt::Mt19937;
use crate::state::*;
use crate::types::*;
use crate::val::Dict;
use serde::Serialize;

// Match lifecycle, command validation and decisions.
mod activation;
mod attack;
mod choice;
pub mod combat;
mod commands;
pub mod core;
pub(crate) mod decisions;
mod evolution;
mod extra_pp;
mod fusion;
mod mulligan;
mod offers;
pub mod play;

// Resumable timing windows and effect execution.
mod continuation;
pub mod death;
pub mod duration;
pub mod effects;
mod emblems;
pub mod events;
mod faith;
mod frames;
mod listeners;
mod operations;
mod pending;
mod resolution;
pub mod triggers;
pub mod turns;

// Card identity, zone changes and player-visible history.
mod draw;
mod entry;
mod identity;
mod zone_history;
pub mod zones;
pub use entry::FollowerEntry;
mod copy_boosts;
mod copy_hand;
mod copy_pairs;
mod diagnostics;
mod fusion_visibility;
mod hand;
mod hand_abilities;
mod hand_transform;
mod recording;
mod tutors;
mod visibility;

pub use combat::DamageType;
use continuation::Continuation;
pub use diagnostics::{BoundaryError, BoundaryFault};
pub use frames::StartOpts;
use pending::{Batches, EmblemBatch, Expiration, ListenerBatch};
pub use resolution::{Resolution, Work};

mod errors;
pub use crate::error::{EngineError, RuleResult};
pub use errors::guard;
use errors::reject;

pub const MAX_RESOLUTION_STEPS: i64 = 20_000;
pub const EARTH_SIGIL_TOKEN_CARD_ID: i64 = 90031210;

pub fn leader_target_id(player_index: i64) -> i64 {
    -1 - player_index
}
pub fn is_leader_target_id(t: Option<i64>) -> bool {
    matches!(t, Some(x) if x < 0)
}
pub fn leader_index_from_target_id(t: i64) -> i64 {
    -1 - t
}

pub const CLASS_NAMES: [&str; 8] = ["中立", "精灵", "皇家护卫", "巫师", "龙族", "梦魇", "主教", "超越者"];

#[derive(Clone, Debug, serde::Serialize)]
pub struct GameConfig {
    pub max_hand: usize,
    pub max_board: usize,
    pub max_mana: i64,
    pub starting_hand: usize,
    pub starting_evolution_points: i64,
    pub evolution_unlock_turn: i64,
    pub second_player_evolution_unlock_turn: i64,
    pub starting_super_evolution_points: i64,
    pub first_player_super_evolution_unlock_turn: i64,
    pub second_player_super_evolution_unlock_turn: i64,
    pub starting_health: i64,
    pub starting_player: Option<i64>,
    pub enable_mulligan: bool,
    pub extra_pp_refresh_turn: i64,
    pub leader_area_limit: usize,
}

impl GameConfig {
    /// `ShadowverseEnv(match_setup="official")` configuration.
    pub fn official() -> Self {
        GameConfig {
            max_hand: MAX_HAND,
            max_board: MAX_BOARD,
            max_mana: 10,
            starting_hand: 4,
            starting_evolution_points: 2,
            evolution_unlock_turn: 5,
            second_player_evolution_unlock_turn: 4,
            starting_super_evolution_points: 2,
            first_player_super_evolution_unlock_turn: 7,
            second_player_super_evolution_unlock_turn: 6,
            starting_health: 20,
            starting_player: None,
            enable_mulligan: true,
            extra_pp_refresh_turn: 6,
            leader_area_limit: 5,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SuperEvolutionAttackContext {
    pub controller: i64,
    pub attacker_id: i64,
    pub target_id: i64,
    pub attacker_card_id: i64,
    pub attacker_name: Str,
    pub bonus_resolved: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RecordedEvent {
    pub seq: u64,
    pub turn: i64,
    pub kind: &'static str,
    pub seat: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_id: Option<i64>,
    pub card_public: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result_card_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_seat: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_zone: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_card_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<i64>,
    /// Resource effects before the cap, for independent checks of overfill.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested_amount: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
}

#[derive(Clone)]
pub struct Engine {
    pub cfg: GameConfig,
    pub deck_lists: [std::sync::Arc<[Card]>; 2],
    pub player_classes: [i64; 2],
    pub rng: Mt19937,
    pub state: GameState,
    state_version: i64,
    resolution: Resolution,
    pub next_modifier_id: i64,
    pub(crate) next_choice_request_id: i64,
    /// Number of events emitted (proxy for upstream event_history length).
    pub events_emitted: u64,
    next_fid: u64,
    /// `_ensure_entity_ids` repairs performed (should stay 0).
    pub ensure_fixes: u64,
    /// `state_version` covered by the latest successful entity-id pass.
    entity_check_version: i64,
    /// Final state of board objects that left play, by object id (Python
    /// references in event metadata keep observing these objects).
    departed: Vec<BoardCard>,
    /// Python object identity counter for board objects (per engine).
    next_oid: u64,
    /// Public card history for observations (see [`PubCard`]).
    pub public_log: Hist<PubCard>,
    /// Public tutor constraints included in the environment replay check.
    pub public_tutors: Hist<PublicTutorConstraint>,
    /// Public banished card records with cause, also checked at replay.
    pub public_banished: Hist<PubBanish>,
    /// `_turn_end_invocation_turn` (pack 9/10 turn-end Invocation guard).
    pub turn_end_invocation_turn: Option<i64>,
    /// Opt-in structured event recording for protocol / replay consumers.
    /// Off by default so RL training pays zero allocation overhead.
    pub record_events: bool,
    pub next_event_seq: u64,
    pub recorded_events: Vec<RecordedEvent>,
}

#[inline]
pub fn rb() -> &'static Bundle {
    bundle()
}

impl Engine {
    pub fn new(deck_a: Vec<Card>, deck_b: Vec<Card>, class_a: i64, class_b: i64, seed: u64, cfg: GameConfig) -> Self {
        Engine {
            cfg,
            deck_lists: [deck_a.into(), deck_b.into()],
            player_classes: [class_a, class_b],
            rng: Mt19937::new(seed),
            state: GameState::empty(),
            state_version: 0,
            resolution: Resolution::default(),
            next_modifier_id: 1,
            next_choice_request_id: 1,
            events_emitted: 0,
            next_fid: 1,
            ensure_fixes: 0,
            entity_check_version: -1,
            departed: vec![],
            next_oid: 1,
            public_log: Default::default(),
            public_tutors: Default::default(),
            public_banished: Default::default(),
            turn_end_invocation_turn: None,
            record_events: false,
            next_event_seq: 0,
            recorded_events: vec![],
        }
    }

    #[inline]
    pub fn current_player(&self) -> i64 {
        self.state.active_player()
    }
    #[inline]
    pub fn decision_player(&self) -> i64 {
        self.state.pending_choice().map_or(self.current_player(), |r| r.player_index)
    }
    #[inline]
    pub fn turn(&self) -> i64 {
        self.state.turn()
    }
    #[inline]
    pub fn terminated(&self) -> bool {
        self.state.terminated()
    }
    #[inline]
    pub fn p(&self, i: i64) -> &PlayerState {
        &self.state.players[i as usize]
    }
    #[inline]
    pub fn pm(&mut self, i: i64) -> &mut PlayerState {
        &mut self.state.players[i as usize]
    }

    fn allocate_choice_request_id(&mut self) -> i64 {
        let id = self.next_choice_request_id;
        self.next_choice_request_id += 1;
        id
    }
    #[inline]
    pub fn new_oid(&mut self) -> u64 {
        let o = self.next_oid;
        self.next_oid += 1;
        o
    }
    pub fn allocate_modifier_id(&mut self) -> i64 {
        let id = self.next_modifier_id;
        self.next_modifier_id += 1;
        id
    }

    #[cold]
    #[inline(never)]
    fn missing_frame(fid: u64) -> Box<EngineError> {
        EngineError::invariant(format!("effect frame {fid} is no longer active"))
    }
    #[inline]
    fn fr(&self, fid: u64) -> RuleResult<&EffectFrame> {
        self.state.effect_stack.iter().rev().find(|f| f.fid == fid).ok_or_else(|| Self::missing_frame(fid))
    }
    #[inline]
    fn frm(&mut self, fid: u64) -> RuleResult<&mut EffectFrame> {
        self.state.effect_stack.iter_mut().rev().find(|f| f.fid == fid).ok_or_else(|| Self::missing_frame(fid))
    }
    pub fn state_version(&self) -> i64 {
        self.state_version
    }

    pub fn entity_check_version(&self) -> i64 {
        self.entity_check_version
    }

    #[cfg(feature = "environment")]
    pub(crate) fn invalidate_entity_ids(&mut self) {
        self.entity_check_version = -1;
    }
}
