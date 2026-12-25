//! Cards, deaths and consumed materials recorded during a match.
use super::*;

fn derived_flag(derived: bool, origin: CardOrigin, source_origin: Option<CardOrigin>) -> bool {
    derived || origin.is_derived() || source_origin.is_some_and(|o| o.is_derived())
}
fn token_flag(token: bool, def: Card, origin: CardOrigin, source_origin: Option<CardOrigin>) -> bool {
    token || is_token(def, Some(origin)) || source_origin == Some(CardOrigin::Token)
}

fn gy_cause_v3_code(c: &str) -> u8 {
    match c.as_bytes().first().copied().unwrap_or(0) {
        b's' if c == "spell_resolved" => 1,
        b'c' if c == "combat" => 2,
        b'c' if c == "countdown_expired" => 5,
        b'z' if c == "zero_health" => 3,
        b'e' if c == "effect_destroy" => 4,
        b'e' if c == "earth_sigil_depleted" => 5,
        b'd' if c == "discard" => 6,
        b'o' if c == "overdraw" => 7,
        b'h' if c == "hand_full" => 7,
        _ => 0,
    }
}

fn gy_cause_v4_code(c: &str) -> u8 {
    match c.as_bytes().first().copied().unwrap_or(0) {
        b's' if c == "spell_resolved" => 1,
        b's' if c == "state_based" => 12,
        b'c' if c == "combat" => 2,
        b'c' if c == "countdown_expired" => 5,
        b'z' if c == "zero_health" => 3,
        b'e' if c == "effect_destroy" => 4,
        b'e' if c == "earth_sigil_depleted" => 6,
        b'd' if c == "discard" => 7,
        b'o' if c == "overdraw" => 8,
        b'h' if c == "hand_full" => 9,
        b'a' if c == "amulet_activate_destroy" => 10,
        b't' if c == "turn_end_destroy" => 11,
        b'm' if c == "mill" => 13,
        _ => 0,
    }
}

pub(crate) fn entry_cause_v4_code(c: &str) -> u8 {
    match c.as_bytes().first().copied().unwrap_or(0) {
        b'p' if c == "play" => 1,
        b'e' if c == "effect_summon" => 2,
        b'e' if c == "exact_copy_summon" => 6,
        b'd' if c == "deck_summon" => 3,
        b's' if c == "summon_from_hand" => 4,
        b's' if c == "summon_from_graveyard" => 5,
        b'h' if c == "hand_copy_summon" || c == "hand_summon" => 4,
        b'g' if c == "graveyard_summon" => 5,
        b'c' if c == "copy_summon" => 6,
        b'r' if c == "reanimate" => 7,
        b'i' if c == "invocation" => 8,
        b't' if c == "transform" => 9,
        _ => 0,
    }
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
    pub cause_v3: u8,
    pub cause_v4: u8,
    pub source_origin: Option<CardOrigin>,
}

impl GraveyardCard {
    /// Burns report their cause to the opponent, but not the card identity.
    #[inline]
    pub fn identity_public(&self) -> bool {
        self.cause_v3 != 7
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
            cause_v3: gy_cause_v3_code(entry_cause),
            cause_v4: gy_cause_v4_code(entry_cause),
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
    pub cause_v4: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeathBatch {
    pub records: Hist<DeathRecord>,
    pub batch_id: i64,
}
