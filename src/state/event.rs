//! Event payload captured before triggered effects are enqueued.
use super::*;

/// Identity captured when an event was emitted. Transformations can keep
/// the same entity and printed card while replacing its board incarnation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListenerSource {
    pub owner: i64,
    pub zone: ListenerZone,
    pub entity: i64,
    pub card: Card,
    pub oid: u64,
}

impl ListenerSource {
    pub fn board(owner: i64, b: &BoardCard) -> Self {
        Self { owner, zone: ListenerZone::Board, entity: b.entity_id(), card: b.definition(), oid: b.oid() }
    }
    pub fn hand(owner: i64, h: &HandCard) -> Self {
        Self { owner, zone: ListenerZone::Hand, entity: h.entity_id, card: h.definition, oid: h.form }
    }
    pub fn leader(owner: i64, entity: i64, card: Card) -> Self {
        Self { owner, zone: ListenerZone::LeaderArea, entity, card, oid: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListenerActivation {
    pub source: ListenerSource,
    pub index: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GameEvent {
    pub etype: EventType,
    pub player_index: i64,
    pub source_id: Option<i64>,
    pub target_id: Option<i64>,
    pub amount: i64,
    pub metadata: super::value::Dict,
    pub listener_sources: Option<Vec<ListenerSource>>,
    /// Hand cards below this entity id were already held at `emit()` time.
    pub hand_limit: i64,
    /// Exact copies already in hand at this public event. Existence only,
    /// independent of the privately selected definition and its listeners.
    pub copy_slots: Vec<(i64, i64, u64)>,
    pub emblem_sources: Option<Vec<(i64, i64)>>,
    /// Snapshot at `emit()` time: `(owner, faith_entity_id, granted_ability_sequences)`.
    pub faith_sources: Option<Vec<(i64, i64, Vec<i64>)>>,
}

impl GameEvent {
    pub fn new(etype: EventType, player_index: i64) -> Self {
        GameEvent {
            etype,
            player_index,
            source_id: None,
            target_id: None,
            amount: 0,
            metadata: super::value::Dict::new(),
            listener_sources: None,
            hand_limit: 0,
            copy_slots: vec![],
            emblem_sources: None,
            faith_sources: None,
        }
    }
}
