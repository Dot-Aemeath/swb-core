//! Effect program counter, captured values and nested execution context.
use super::*;

#[derive(Clone, Debug, PartialEq)]
pub struct BoundTargetSnapshot {
    pub entity_id: i64,
    /// The original board object may leave play or be replaced before a copy resolves.
    pub board_object: Option<super::value::ObjRef>,
    pub controller: i64,
    pub zone: Str,
    pub card_id: i64,
    pub card_type: Str,
    pub card_name: Str,
    pub cost: i64,
    pub definition: Card,
    pub attack: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SourceStateSnapshot {
    pub entity_id: i64,
    pub controller: i64,
    pub card_id: i64,
    pub card_type: Str,
    pub attack: Option<i64>,
    pub health: Option<i64>,
    pub evolved: bool,
    pub super_evolved: bool,
    pub effective_keywords: Vec<Str>,
}

/// The source has left the hand when its discarded ability begins.
#[derive(Clone, Debug, PartialEq)]
pub struct DiscardTrigger {
    pub card: Card,
    pub entity_id: i64,
    pub cost: i64,
    pub spellboost: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EffectFrame {
    /// Stable handle (not part of upstream state / fingerprint).
    pub fid: u64,
    pub controller: i64,
    pub source_card_id: i64,
    pub source_name: Str,
    pub source_entity_id: Option<i64>,
    pub source_card: Card,
    pub operations: Ops,
    pub source_snapshot: Option<SourceStateSnapshot>,
    pub source_spellboost_count: i64,
    pub source_cost: i64,
    pub distributed_value: i64,
    pub fusion_materials: Vec<FusionMaterial>,
    pub label: Str,
    pub(crate) next_index: i64,
    pub pending_target_id: Option<i64>,
    pub pending_target_ids: Vec<i64>,
    pub move_source_to_graveyard: bool,
    pub all_target_ids: Vec<i64>,
    pub all_target_index: i64,
    pub defer_stabilize: bool,
    pub auto_resolve_choices: bool,
    pub hand_source_entity_id: Option<i64>,
    pub hand_source_origin: Option<CardOrigin>,
    pub hand_source_origin_parent: Option<CardOrigin>,
    /// dict[str, tuple[int, ...]] in insertion order.
    pub target_bindings: TargetBindings,
    pub(crate) choices: Option<Box<FrameChoices>>,
    pub emblem_batch_id: Option<i64>,
    pub emblem_activation_owner: Option<i64>,
    pub emblem_activation_entity_id: Option<i64>,
    pub emblem_activation_trigger_index: Option<i64>,
    pub listener_batch_id: Option<i64>,
    pub listener: Option<ListenerActivation>,
    pub listener_activation_count: i64,
    pub event_source_entity_id: Option<i64>,
    pub event_source_base_cost: Option<i64>,
    pub attack_target_entity_id: Option<i64>,
    /// `event_source_object`: the listener event's `source` object (live or
    /// departed board object), set on listener frames only.
    pub event_source_object: Option<super::value::ObjRef>,
    pub emblem_expiration_batch_id: Option<i64>,
    pub expiring_emblem_owner: Option<i64>,
    pub expiring_emblem_entity_id: Option<i64>,
    pub amulet_activation: bool,
    /// Set on the fanfare frame of a follower played from hand (inherited by
    /// its sub-frames): real-client verified (V07a/V07b) that Rally checks in a
    /// played follower's fanfare evaluate against the pre-play Rally count,
    /// excluding both the follower itself and copies summoned during its fanfare.
    pub rally_override: Option<i64>,
    /// Events captured at play time (with listener/emblem/faith source snapshots)
    /// that wait until this outer play/fanfare frame finishes before resolving.
    pub deferred_events: Vec<GameEvent>,
    /// True for inline sub-frames pushed via `queue_effects_from_frame`
    /// (`conditional`, `choose_one`, `earth_rite`, `optional`, etc.), which
    /// share the enclosing skill frame's resolution boundary.
    pub is_subframe: bool,
    /// `(entity_id, owner)` of Clue / Earth Sigil amulets that entered during
    /// this skill frame and wait until the frame finishes before absorbing
    /// existing allied Clue / Earth Sigil amulets.
    pub deferred_merges: Vec<(i64, i64)>,
    /// The discard is immediate, but its trigger waits for this ability
    /// to finish, including any inline choices and their continuations.
    pub deferred_discards: VecDeque<DiscardTrigger>,
}

impl EffectFrame {
    pub fn next_index(&self) -> i64 {
        self.next_index
    }

    pub(crate) fn hand_listener(&self) -> Option<ListenerActivation> {
        self.listener.filter(|a| a.source.zone == ListenerZone::Hand)
    }

    pub fn new(controller: i64, source_card: Card, source_entity_id: Option<i64>, operations: Ops) -> Self {
        EffectFrame {
            fid: 0,
            controller,
            source_card_id: source_card.card_id,
            source_name: source_card.name.clone(),
            source_entity_id,
            source_card,
            operations,
            source_snapshot: None,
            source_spellboost_count: 0,
            source_cost: 0,
            distributed_value: 0,
            fusion_materials: vec![],
            label: "效果".into(),
            next_index: 0,
            pending_target_id: None,
            pending_target_ids: vec![],
            move_source_to_graveyard: false,
            all_target_ids: vec![],
            all_target_index: 0,
            defer_stabilize: false,
            auto_resolve_choices: false,
            hand_source_entity_id: None,
            hand_source_origin: None,
            hand_source_origin_parent: None,
            target_bindings: TargetBindings::default(),
            choices: None,
            emblem_batch_id: None,
            emblem_activation_owner: None,
            emblem_activation_entity_id: None,
            emblem_activation_trigger_index: None,
            listener_batch_id: None,
            listener: None,
            listener_activation_count: 0,
            event_source_entity_id: None,
            event_source_base_cost: None,
            attack_target_entity_id: None,
            event_source_object: None,
            emblem_expiration_batch_id: None,
            expiring_emblem_owner: None,
            expiring_emblem_entity_id: None,
            amulet_activation: false,
            rally_override: None,
            deferred_events: vec![],
            is_subframe: false,
            deferred_merges: vec![],
            deferred_discards: VecDeque::new(),
        }
    }
    pub fn binding_snapshots(&self, key: &str) -> Option<&Vec<BoundTargetSnapshot>> {
        self.target_bindings.get(key).map(|b| &b.snapshots)
    }
    pub fn binding_ids(&self, key: &str) -> Option<Vec<i64>> {
        self.target_bindings.get(key).map(|b| b.ids().collect())
    }
}
