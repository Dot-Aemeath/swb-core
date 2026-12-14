//! Cards, deaths and consumed materials recorded during a match.
use super::*;

fn derived_flag(derived: bool, origin: CardOrigin, source_origin: Option<CardOrigin>) -> bool {
    derived || origin.is_derived() || source_origin.is_some_and(|o| o.is_derived())
}
fn token_flag(token: bool, def: Card, origin: CardOrigin, source_origin: Option<CardOrigin>) -> bool {
    token || is_token(def, Some(origin)) || source_origin == Some(CardOrigin::Token)
}

#[derive(Clone, Debug, PartialEq)]
pub struct GraveyardCard {
    pub definition: Card,
    pub entity_id: i64,
    pub owner: i64,
    pub entered_sequence: i64,
    pub entry_cause: &'static str,
    pub derived: bool,
    pub origin: CardOrigin,
    pub token: bool,
    pub source_origin: Option<CardOrigin>,
}

impl GraveyardCard {
    /// Burns report their cause to the opponent, but not the card identity.
    pub fn identity_public(&self) -> bool {
        !matches!(self.entry_cause, "overdraw" | "hand_full")
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        definition: Card,
        entity_id: i64,
        owner: i64,
        entered_sequence: i64,
        entry_cause: &'static str,
        derived: bool,
        origin: CardOrigin,
        token: bool,
        source_origin: Option<CardOrigin>,
    ) -> Self {
        GraveyardCard {
            definition,
            entity_id,
            owner,
            entered_sequence,
            entry_cause,
            derived: derived_flag(derived, origin, source_origin),
            token: token_flag(token, definition, origin, source_origin),
            origin,
            source_origin,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FusionMaterial {
    pub definition: Card,
    pub entity_id: i64,
    pub owner: i64,
    pub consumed_sequence: i64,
    pub fused_into_entity_id: i64,
    /// Card ID of the fusing card at the moment this material was consumed
    /// (distinguishes materials fused into earlier forms of a multi-stage
    /// Artifact transform from materials fused into the current form).
    pub fused_into_card_id: i64,
    pub origin: CardOrigin,
    pub source_origin: Option<CardOrigin>,
    pub inherited_material_ids: Vec<i64>,
    pub public_known: bool,
    /// Carried from the consumed hand card; see `HandCard::copy_source`.
    pub copy_source: Option<Arc<CopySource>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DeathRecord {
    pub owner: i64,
    pub entity_id: i64,
    pub card_id: i64,
    pub card_name: Str,
    pub card_type: Str,
    pub definition: Card,
    pub cause: DeathCause,
    pub source_player: Option<i64>,
    pub source_entity_id: Option<i64>,
    pub board_position: i64,
    pub allows_last_words: bool,
    pub allows_printed_last_words: bool,
    /// frozenset of keyword strings (sorted).
    pub effective_keywords: Vec<Str>,
    pub attack: Option<i64>,
    pub health: Option<i64>,
    pub evolved: bool,
    pub super_evolved: bool,
    pub granted_last_words: Vec<Ops>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DestroyedFollowerRecord {
    pub definition: Card,
    pub owner: i64,
    pub death_sequence: i64,
    pub cause: DeathCause,
    pub derived: bool,
    pub token: bool,
    pub origin: CardOrigin,
    pub source_origin: Option<CardOrigin>,
    pub destroyed_turn: i64,
}

impl DestroyedFollowerRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        definition: Card,
        owner: i64,
        death_sequence: i64,
        cause: DeathCause,
        derived: bool,
        token: bool,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
        destroyed_turn: i64,
    ) -> Self {
        DestroyedFollowerRecord {
            definition,
            owner,
            death_sequence,
            cause,
            derived: derived_flag(derived, origin, source_origin),
            token: token_flag(token, definition, origin, source_origin),
            origin,
            source_origin,
            destroyed_turn,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DestroyedAmuletRecord {
    pub definition: Card,
    pub owner: i64,
    pub death_sequence: i64,
    pub cause: DeathCause,
    pub derived: bool,
    pub token: bool,
    pub origin: CardOrigin,
    pub source_origin: Option<CardOrigin>,
    pub destroyed_turn: i64,
    pub play_mode_id: Option<Str>,
    pub summon_countdown: Option<i64>,
}

impl DestroyedAmuletRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        definition: Card,
        owner: i64,
        death_sequence: i64,
        cause: DeathCause,
        derived: bool,
        token: bool,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
        destroyed_turn: i64,
        play_mode_id: Option<Str>,
        summon_countdown: Option<i64>,
    ) -> Self {
        DestroyedAmuletRecord {
            definition,
            owner,
            death_sequence,
            cause,
            derived: derived_flag(derived, origin, source_origin),
            token: token_flag(token, definition, origin, source_origin),
            origin,
            source_origin,
            destroyed_turn,
            play_mode_id,
            summon_countdown,
        }
    }
    pub fn effective_cost(&self) -> i64 {
        self.play_mode_id
            .as_deref()
            .and_then(|id| crate::forms::PlayedForm::resolve(self.definition, id))
            .map_or(self.definition.cost, |form| form.base_cost())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FollowerEntryRecord {
    pub definition: Card,
    pub owner: i64,
    pub entry_sequence: i64,
    pub entered_turn: i64,
    pub entry_cause: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeathBatch {
    pub records: Hist<DeathRecord>,
    pub batch_id: i64,
}
