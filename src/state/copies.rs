//! Public evidence about copied cards, with no private selection included.
use super::*;

/// Relationships implied by an effect. IDs only join slots, never seed a
/// draw or encode which hidden definition the actual game selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopySelection {
    Independent,
    /// One execution sampled a set of physical cards without replacement.
    Group(i64),
    /// This exact copy was made from a publicly specified hand position.
    Slot(i64),
}

/// What the owner's opponent knows about a private copy or transform in hand.
#[derive(Clone, Debug, PartialEq)]
pub struct CopySource {
    pub selection: CopySelection,
    /// The card is uniformly one of these.
    pub candidates: Vec<Card>,
    /// Only the source player knew the hand or deck this list came from.
    /// None for candidates implied by public history or card text.
    pub candidate_owner: Option<i64>,
    /// Only the candidate owner sees this vector. Empty for an unmodified
    /// pool, otherwise aligned with candidates including duplicate names.
    pub candidate_runtime: Vec<CopyRuntime>,
    /// Possible source indices for each earlier ambiguous public exit
    /// from this group. Only the source owner can see these indices.
    pub candidate_exits: Vec<Vec<usize>>,
    /// A publicly announced discount already included in each candidate.
    /// Retain the opportunity even if the hand slot later becomes unknown.
    pub folded_discount: Option<i64>,
    /// A card was added face down. A public transformation of an
    /// existing hand slot leaves this flag clear. A later private transformation
    /// must not change which of those events the opponent observed.
    pub exact_enemy_copy: bool,
    /// A private hand target was chosen. The observer can infer a result
    /// from the effect but does not know which face-down slot changed.
    pub anonymous_slot: bool,
    /// Number of face-down slots at transformation time. An anonymous
    /// target cannot migrate to a card drawn afterwards.
    pub anonymous_width: Option<usize>,
    /// Identities known before a private choice. Positions count only
    /// the then-uncertain slots, never the actual transformed position.
    pub known_before: Vec<(usize, i64)>,
    /// The floor separates inherited modifiers from later ones. Only modifiers
    /// tracked by public_runtime and publicly caused changes are public.
    pub modifier_floor: i64,
    /// Unconditional boosts since creation, whether the hidden identity
    /// accepted them or not. Apply only if the sampled card has Spellboost.
    pub public_boosts: i64,
    pub evolutions_base: i64,
}
