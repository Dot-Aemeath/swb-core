//! Identity of a card as played. Payment, the printed definition and the
//! base cost of the chosen form answer three different rules questions.
use crate::bundle::Card;
use crate::types::{PlayModeDefinition, PlayModeKind, Str};

pub type Mode = &'static PlayModeDefinition;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayedAs {
    Follower,
    Spell,
    Amulet,
}

/// A validated pairing of a definition with one of its declared modes.
#[derive(Clone, Copy, Debug)]
pub struct PlayedForm {
    pub(crate) card: Card,
    pub(crate) mode: Option<Mode>,
}

impl PlayedForm {
    pub fn resolve(card: Card, id: &str) -> Option<Self> {
        let mode = match id {
            "" | "normal" => None,
            _ => Some(card.modes().iter().find(|m| m.mode_id.as_str() == id)?),
        };
        Some(Self { card, mode })
    }

    pub fn card(self) -> Card {
        self.card
    }
    pub fn mode(self) -> Option<Mode> {
        self.mode
    }

    pub fn mode_id(self) -> Str {
        self.mode.map_or_else(|| "normal".into(), |m| m.mode_id.clone())
    }

    pub fn kind(self) -> Option<PlayModeKind> {
        self.mode.map(|m| m.mode_type)
    }

    pub fn played_as(self) -> PlayedAs {
        match self.kind() {
            Some(PlayModeKind::Accelerate) => PlayedAs::Spell,
            Some(PlayModeKind::Crystallize) => PlayedAs::Amulet,
            None | Some(PlayModeKind::Enhance) => {
                if self.card.is_follower {
                    PlayedAs::Follower
                } else if self.card.is_spell {
                    PlayedAs::Spell
                } else {
                    PlayedAs::Amulet
                }
            }
        }
    }

    /// Base cost used by play history, filters and permanent board identity.
    /// Enhance buys extra text without changing this cost.
    #[inline]
    pub fn base_cost(self) -> i64 {
        match self.mode {
            Some(m) if m.is_accelerate() || m.is_crystallize() => m.cost,
            _ => self.card.cost,
        }
    }

    /// The PP charged by this play. Only a normal play pays the hand price.
    #[inline]
    pub fn payment(self, hand_cost: i64) -> i64 {
        self.mode.map_or(hand_cost, |m| m.cost)
    }

    #[inline]
    pub fn is_alternate(self) -> bool {
        matches!(self.kind(), Some(PlayModeKind::Crystallize | PlayModeKind::Accelerate))
    }
}
