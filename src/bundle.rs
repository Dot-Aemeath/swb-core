//! Loads the rule bundle (`data/bundle.json`): card definitions plus structured rule trees.

use std::collections::HashMap as StdHashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// Multiply-shift hasher for small integer keys (card ids, triggers, emblem ids).
#[derive(Default, Clone, Copy)]
pub struct IdHasher(u64);

impl Hasher for IdHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ b as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.write_u64(i as u64)
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.write_u64(i as u64)
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    #[inline]
    fn write_i64(&mut self, i: i64) {
        self.write_u64(i as u64)
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64)
    }
    #[inline]
    fn write_isize(&mut self, i: isize) {
        self.write_u64(i as u64)
    }
}

pub type HashMap<K, V> = StdHashMap<K, V, BuildHasherDefault<IdHasher>>;
use std::sync::OnceLock;

use serde::Deserialize;

use crate::kw::{self, AbilityKeyword, Rt, RtMask};
use crate::types::*;

/// `CardDefinition` plus precomputed lookups.
#[derive(Debug)]
pub struct CardDef {
    pub card_id: i64,
    pub card_set_id: i64,
    pub class_id: i64,
    pub class_name: Str,
    pub name: Str,
    pub cost: i64,
    pub card_type: Str,
    pub attack: Option<i64>,
    pub life: Option<i64>,
    /// Raw printed keywords, sorted (as in the fingerprint).
    pub keywords: Vec<Str>,
    pub support_level: Str,
    pub is_collectible: bool,
    pub fanfare_effects: Vec<(Str, i64, i64)>,
    pub ability_keywords: Vec<Str>,
    pub tribe_id: i64,
    pub tribe_name: Str,
    // ---- derived
    /// `card.abilities` as a bitmask of `AbilityKeyword`.
    pub abilities: u64,
    /// `original_keywords` (normalized printed keywords), sorted, deduped.
    pub orig_kw: Vec<&'static str>,
    pub orig_rt: RtMask,
    pub is_follower: bool,
    pub is_amulet: bool,
    pub is_spell: bool,
    /// Dense index in `Bundle::cards`.
    pub index: u32,
    /// Index of the first printing with this name. Never a presentation ID.
    pub(crate) name_index: u32,
    pub has_listeners: bool,
    listener_event_words: [u64; LISTENER_EVENT_WORDS],
    board_listener_words: [u64; LISTENER_EVENT_WORDS],
    hand_listener_words: [u64; LISTENER_EVENT_WORDS],
    leader_listener_words: [u64; LISTENER_EVENT_WORDS],
    pub(crate) passive: passives::Passives,
    pub(crate) flags: RuleFlags,
}

const LISTENER_EVENT_WORDS: usize = EventType::ALL.len().div_ceil(64);

pub type Card = &'static CardDef;

/// References in the card text (e.g. granting Bane to a puppet) do not
/// make the referenced ability an intrinsic ability of the card.
pub fn ability_value_in(def: Card, keyword: &str) -> bool {
    let Some(k) = crate::kw::ability_from_name(keyword) else { return false };
    def.has_intrinsic_ability(k)
}

/// Dense identity used by public evidence. Two reserved codes distinguish
/// absence from an unrecognized card. Feature vocabularies may be smaller.
pub(crate) const PUBLIC_CARD_OFFSET: u32 = 2;
impl CardDef {
    #[inline]
    pub fn public_token(&self) -> u16 {
        (self.index + PUBLIC_CARD_OFFSET) as u16
    }
}

mod index;
mod passives;
mod validate;
pub(crate) use index::RuleFlags;

impl CardDef {
    #[inline]
    pub(crate) fn listens_to(&self, event: EventType) -> bool {
        let i = event as usize;
        (self.listener_event_words[i / 64] >> (i % 64)) & 1 != 0
    }
    #[inline]
    pub(crate) fn listens_in_zone(&self, zone: ListenerZone, event: EventType) -> bool {
        let i = event as usize;
        let words = match zone {
            ListenerZone::Board => &self.board_listener_words,
            ListenerZone::Hand => &self.hand_listener_words,
            ListenerZone::LeaderArea => &self.leader_listener_words,
        };
        (words[i / 64] >> (i % 64)) & 1 != 0
    }
    #[inline]
    pub fn has_ability(&self, k: AbilityKeyword) -> bool {
        self.abilities & k.bit() != 0
    }
    /// `normalize_keyword_name(kw) in original_keywords`
    pub fn orig_has(&self, normalized: &str) -> bool {
        if let Some(rt) = Rt::from_str_opt(normalized) {
            return self.orig_rt & rt.bit() != 0;
        }
        self.orig_kw.binary_search(&normalized).is_ok()
    }
    pub fn is_token(&self) -> bool {
        self.card_set_id == 90000
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCard {
    card_id: i64,
    card_set_id: i64,
    class_id: i64,
    class_name: Str,
    name: Str,
    cost: i64,
    card_type: Str,
    attack: Option<i64>,
    life: Option<i64>,
    keywords: Vec<Str>,
    support_level: Str,
    is_collectible: bool,
    fanfare_effects: Vec<(Str, i64, i64)>,
    ability_keywords: Vec<Str>,
    abilities: Vec<Str>,
    tribe_id: i64,
    tribe_name: Str,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    card_id: i64,
    trigger: Trigger,
    operations: Ops,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBundle {
    format: String,
    #[serde(default, rename = "upstream")]
    _upstream: Option<serde::de::IgnoredAny>,
    upstream_commit: String,
    rules_sha256: String,
    cards: Vec<RawCard>,
    rules: Vec<RawRule>,
    countdowns: Vec<(i64, i64)>,
    passives: Vec<(i64, Vec<CardPassive>)>,
    play_modes: Vec<(i64, Vec<PlayModeDefinition>)>,
    emblem_defs: Vec<(String, EmblemDefinition)>,
    fusion_defs: Vec<(i64, FusionDefinition)>,
    invocation_defs: Vec<(i64, InvocationDefinition)>,
    activation_defs: Vec<(i64, ActivationDefinition)>,
    faith_defs: Vec<(i64, FaithDefinition)>,
    union_burst_defs: Vec<(i64, Vec<UnionBurstDefinition>)>,
    listener_defs: Vec<(i64, Vec<CardListenerDefinition>)>,
    intrinsic_keyword_defs: Vec<(i64, Vec<String>)>,
    vanilla_card_ids: Vec<i64>,
}

pub struct Bundle {
    pub format: String,
    pub upstream_commit: String,
    pub rules_sha256: String,
    /// Digest of the exact file read into this process, including metadata.
    pub source_sha256: String,
    pub cards: Vec<CardDef>,
    pub card_index: HashMap<i64, u32>,
    /// `RuleBook._rules`, in insertion order per (card, trigger).
    pub rules: HashMap<(i64, Trigger), Ops>,
    pub countdowns: HashMap<i64, i64>,
    pub passives: HashMap<i64, Vec<CardPassive>>,
    pub play_modes: HashMap<i64, Vec<PlayModeDefinition>>,
    pub emblem_defs: HashMap<Str, &'static EmblemDefinition>,
    /// emblem ids sorted (for `_v2_emblem_index`) and in insertion order.
    pub emblem_order: Vec<Str>,
    pub fusion_defs: HashMap<i64, FusionDefinition>,
    pub invocation_defs: HashMap<i64, InvocationDefinition>,
    pub activation_defs: HashMap<i64, ActivationDefinition>,
    pub faith_defs: HashMap<i64, &'static FaithDefinition>,
    pub union_burst_defs: HashMap<i64, Vec<UnionBurstDefinition>>,
    pub listener_defs: HashMap<i64, Vec<&'static CardListenerDefinition>>,
    listener_events: [bool; EventType::ALL.len()],
    board_listener_events: [bool; EventType::ALL.len()],
    hand_listener_events: [bool; EventType::ALL.len()],
    leader_listener_events: [bool; EventType::ALL.len()],
    pub intrinsic_keyword_defs: HashMap<i64, Vec<Str>>,
    pub vanilla_card_ids: Vec<i64>,
    empty: Ops,
}

mod load;
pub use load::{bundle, inspect_bundle, is_loaded, load_bundle, BundleReport};

impl Bundle {
    pub fn card(&'static self, card_id: i64) -> Option<Card> {
        self.card_index.get(&card_id).map(|&i| &self.cards[i as usize])
    }
    pub fn operations_for(&self, card_id: i64, trigger: Trigger) -> &Ops {
        self.rules.get(&(card_id, trigger)).unwrap_or(&self.empty)
    }
    pub fn has_rule(&self, card_id: i64, trigger: Trigger) -> bool {
        self.rules.get(&(card_id, trigger)).is_some_and(|o| !o.is_empty())
    }
    pub fn countdown_for(&self, card_id: i64) -> Option<i64> {
        self.countdowns.get(&card_id).copied()
    }
    pub fn modes_for(&self, card_id: i64) -> &[PlayModeDefinition] {
        self.play_modes.get(&card_id).map_or(&[], |v| v.as_slice())
    }
    pub fn emblem_def(&self, id: &str) -> Option<&&'static EmblemDefinition> {
        self.emblem_defs.get(id)
    }
    pub fn fusion_for(&self, card_id: i64) -> Option<&FusionDefinition> {
        self.fusion_defs.get(&card_id)
    }
    pub fn invocation_for(&self, card_id: i64) -> Option<&InvocationDefinition> {
        self.invocation_defs.get(&card_id)
    }
    pub fn activation_for(&self, card_id: i64) -> Option<&ActivationDefinition> {
        self.activation_defs.get(&card_id)
    }
    pub fn faith_for(&self, card_id: i64) -> Option<&&'static FaithDefinition> {
        self.faith_defs.get(&card_id)
    }
    pub fn union_bursts_for(&self, card_id: i64) -> &[UnionBurstDefinition] {
        self.union_burst_defs.get(&card_id).map_or(&[], |v| v.as_slice())
    }
    #[inline]
    pub(crate) fn has_listener_event(&self, event: EventType) -> bool {
        self.listener_events[event as usize]
    }
    #[inline]
    pub(crate) fn has_zone_listener_event(&self, zone: ListenerZone, event: EventType) -> bool {
        match zone {
            ListenerZone::Board => self.board_listener_events[event as usize],
            ListenerZone::Hand => self.hand_listener_events[event as usize],
            ListenerZone::LeaderArea => self.leader_listener_events[event as usize],
        }
    }
    pub fn listeners_for(&self, card_id: i64) -> &[&'static CardListenerDefinition] {
        self.listener_defs.get(&card_id).map_or(&[], |v| v.as_slice())
    }
    pub fn intrinsic_keywords_for(&self, card_id: i64) -> &[Str] {
        self.intrinsic_keyword_defs.get(&card_id).map_or(&[], |v| v.as_slice())
    }
    pub(crate) fn passives_for(&self, card_id: i64) -> &[CardPassive] {
        self.passives.get(&card_id).map_or(&[], |v| v.as_slice())
    }
}
