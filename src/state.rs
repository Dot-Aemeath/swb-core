//! Mutable match state. Each zone owns its data and local queries.
//! Rules for transferring cards and resolving effects live in the engine.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::bundle::Card;
use crate::error::{EngineError, RuleResult};
use crate::kw::{normalize_name, Rt, RtMask};
use crate::str_enum;
use crate::types::*;

/// Zone capacities for standard matches, also used by fixed-width policies.
pub const MAX_HAND: usize = 9;
pub const MAX_BOARD: usize = 5;

mod bindings;
pub(crate) mod value;
pub use bindings::{TargetBinding, TargetBindings};
mod order;
mod status;
pub use status::MatchStatus;
mod choices;
pub use choices::ChoiceOrigin;
use choices::FrameChoices;
mod copy_runtime;
pub use copy_runtime::CopyRuntime;

mod board;
mod commands;
mod copies;
mod deck;
mod draw_pile;
pub use draw_pile::DrawPile;
mod event;
mod frame;
mod hand;
mod history;
mod leader;
mod lifetime;
mod modifiers;
pub use lifetime::ModifierLifetime;
mod player;
mod plays;
pub use plays::{PlayHistory, PlayedCard};
mod records;
mod unit;

pub use board::*;
pub use commands::*;
pub use copies::*;
pub use deck::*;
pub use event::*;
pub use frame::*;
pub use hand::*;
pub use history::*;
pub use leader::*;
pub use modifiers::*;
pub use player::*;
pub use records::*;
pub use unit::*;

str_enum!(Phase { Mulligan = "mulligan", Main = "main", AwaitingChoice = "awaiting_choice", Finished = "finished" });

str_enum!(CardOrigin {
    Deck = "deck",
    Generated = "generated",
    PrivateGrant = "private_grant",
    SummonedCopy = "summoned_copy",
    Token = "token",
    Reanimated = "reanimated",
    Returned = "returned",
    Transformed = "transformed",
    PrivateTransform = "private_transform",
    Unknown = "unknown",
});

impl CardOrigin {
    /// A hand copy can become public as a card without revealing that it
    /// was the copy, rather than a draw of the same definition.
    pub fn concealed_copy(self, source: Option<CardOrigin>) -> bool {
        (self == Self::Generated && source.is_some()) || self == Self::PrivateTransform
    }

    pub fn visible_to(self, source: Option<CardOrigin>, own: bool) -> bool {
        own || (!self.concealed_copy(source) && self != Self::PrivateGrant)
    }

    /// A returned token can be drawn again. Its identity is public once
    /// played, but whether it came from a draw or a grant is not.
    pub fn for_viewer(self, def: Card, source: Option<CardOrigin>, own: bool) -> Self {
        if own {
            self
        } else if def.is_token() && (matches!(self, Self::Deck | Self::Unknown) || self.concealed_copy(source)) {
            Self::Token
        } else if !self.visible_to(source, false) {
            Self::Deck
        } else {
            self
        }
    }

    pub fn derived_for(self, def: Card, source: Option<CardOrigin>, derived: bool, own: bool) -> bool {
        (!own && def.is_token()) || (derived && self.visible_to(source, own))
    }

    pub fn is_derived(self) -> bool {
        self.is_generated_card() || matches!(self, Self::Transformed | Self::PrivateTransform)
    }
    pub fn is_generated_card(self) -> bool {
        matches!(self, Self::Generated | Self::PrivateGrant | Self::SummonedCopy | Self::Token | Self::Reanimated)
    }
}

pub fn is_token(def: Card, origin: Option<CardOrigin>) -> bool {
    def.is_token() || origin == Some(CardOrigin::Token)
}
pub fn origin_for_added_card(def: Card) -> CardOrigin {
    if def.is_token() {
        CardOrigin::Token
    } else {
        CardOrigin::Generated
    }
}
pub fn origin_for_summoned_card(def: Card) -> CardOrigin {
    origin_for_added_card(def)
}

/// A public summon can copy a private source. Both seats saw the summon,
/// even when only the owner knows the ancestry of the original card.
pub fn origin_for_summoned_copy(def: Card) -> CardOrigin {
    if def.is_token() {
        CardOrigin::Token
    } else {
        CardOrigin::SummonedCopy
    }
}

str_enum!(DeathCause {
    Combat = "combat",
    ZeroHealth = "zero_health",
    EffectDestroy = "effect_destroy",
    CountdownExpired = "countdown_expired",
    EarthSigilDepleted = "earth_sigil_depleted",
    Banish = "banish",
    ReturnToHand = "return_to_hand",
    ReturnToDeck = "return_to_deck",
    Transform = "transform",
});

str_enum!(AttackRestriction {
    CannotAttack = "cannot_attack",
    CannotAttackLeader = "cannot_attack_leader",
    CannotAttackUnits = "cannot_attack_units",
    CannotAttackUnlessOverflow = "cannot_attack_unless_overflow",
});

str_enum!(TargetingRestriction {
    CannotBeTargetedByEnemyEffects = "cannot_be_targeted_by_enemy_effects",
    ForcesEnemyAbilityTarget = "forces_enemy_ability_target",
});

str_enum!(ChoiceKind {
    Board = "board",
    Hand = "hand",
    Graveyard = "graveyard",
    Mode = "mode",
    Confirm = "confirm",
    Generic = "generic",
    Fusion = "fusion",
});

impl PartialEq for crate::bundle::CardDef {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

#[derive(Clone, Debug)]
pub struct GameState {
    pub players: [PlayerState; 2],
    order: order::TurnOrder,
    status: MatchStatus,
    pub(crate) event_queue: VecDeque<GameEvent>,
    pub(crate) effect_stack: Vec<EffectFrame>,
    pub death_queue: Hist<DeathBatch>,
    pub resolution_steps: i64,
    pub next_entity_id: i64,
    pub destroyed_followers: Hist<DestroyedFollowerRecord>,
    pub destroyed_amulets: Hist<DestroyedAmuletRecord>,
    pub follower_entries: Hist<FollowerEntryRecord>,
    pub entry_artifacts: [u16; 2],
    pub entry_subjects: [u8; 2],
    pub entry_drache: [u8; 2],
    pub entry_cached_len: usize,
    /// dict[(int,int,int), int] in insertion order.
    pub listener_activation_counts: Hist<((i64, i64, i64), i64)>,
    pub listener_once_per_turn_used: Hist<(i64, i64, i64)>,
    pub next_death_sequence: i64,
    pub next_follower_entry_sequence: i64,
}

impl GameState {
    /// Pending work is inspected in resolution order. Only the rule kernel
    /// may insert, advance or remove frames and events.
    pub fn effect_stack(&self) -> &[EffectFrame] {
        &self.effect_stack
    }

    pub fn event_queue(&self) -> &VecDeque<GameEvent> {
        &self.event_queue
    }

    pub fn empty() -> Self {
        Self::opening(0)
    }

    pub(crate) fn opening(first: i64) -> Self {
        GameState {
            players: [PlayerState::new(vec![], 0, "".into()), PlayerState::new(vec![], 0, "".into())],
            order: order::TurnOrder::opening(first),
            status: MatchStatus::Main,
            event_queue: VecDeque::new(),
            effect_stack: vec![],
            death_queue: Default::default(),
            resolution_steps: 0,
            next_entity_id: 1,
            destroyed_followers: Default::default(),
            destroyed_amulets: Default::default(),
            follower_entries: Default::default(),
            entry_artifacts: [0; 2],
            entry_subjects: [0; 2],
            entry_drache: [0; 2],
            entry_cached_len: 0,
            listener_activation_counts: Default::default(),
            listener_once_per_turn_used: Default::default(),
            next_death_sequence: 1,
            next_follower_entry_sequence: 1,
        }
    }
    pub fn allocate_entity_id(&mut self) -> i64 {
        let id = self.next_entity_id;
        self.next_entity_id += 1;
        id
    }
}
