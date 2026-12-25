//! Wire types for a player-relative public position.
use super::*;
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct LiveLeaderDamage {
    pub mode: LeaderDamageMode,
    pub amount: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<LiveDamageSource>,
}

/// Public board coordinates in this snapshot. Engine IDs never cross views.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct LiveDamageSource {
    pub side: i64,
    pub slot: usize,
    pub card: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct LiveDeckInfo {
    #[serde(default)]
    pub spellboost: i64,
    #[serde(default)]
    pub cost_modifiers: Vec<LiveModifier<LiveCost>>,
    #[serde(default)]
    pub stat_modifiers: Vec<LiveModifier<LiveStats>>,
}

/// Listener progress belongs to an individual board card or emblem. Entity
/// IDs are local to a simulation and change when the snapshot is rebuilt.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct LiveListener {
    pub definition_index: usize,
    pub activations: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub used_this_turn: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveUnit {
    pub card: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_token: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub private_copy: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<CardOrigin>,
    pub atk: i64,
    pub hp: i64,
    #[serde(default)]
    pub max_hp: Option<i64>,
    /// None: inferred from `summoned_this_turn`, `attacked` and keywords.
    #[serde(default)]
    pub can_attack: Option<bool>,
    #[serde(default)]
    pub summoned_this_turn: bool,
    /// Already used its attack this turn.
    #[serde(default)]
    pub attacked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attacks_remaining: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attack_capacity: Vec<LiveModifier<i64>>,
    /// Preserve unclamped stats when a temporary debuff reduces attack to zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_stats: Option<LiveStats>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stat_modifiers: Vec<LiveModifier<LiveStats>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub temporary_keywords: Vec<LiveModifier<Rt>>,
    #[serde(default)]
    pub evolved: bool,
    #[serde(default)]
    pub super_evolved: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub super_evolved_this_turn: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub printed_abilities_removed: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub reanimated: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub effect_destroy_immunity: bool,
    /// Runtime keywords beyond the printed ones (granted by effects).
    #[serde(default)]
    pub kw: Vec<String>,
    /// Printed runtime keywords an effect removed.
    #[serde(default)]
    pub kw_removed: Vec<String>,
    /// Remaining charges. A positive count also establishes the keyword
    /// on a compact snapshot without a separate `kw` entry.
    #[serde(default)]
    pub barrier: Option<i64>,
    /// Can attack the enemy leader now (None: inferred; false with
    /// `can_attack` = followers only).
    #[serde(default)]
    pub leader_attack: Option<bool>,
    /// Ambush still active, including grants. Absent means infer it from
    /// the keyword and attack history.
    #[serde(default)]
    pub ambush: Option<bool>,
    /// Active attack restrictions: `"cannot_attack"`, `"cannot_attack_leader"`,
    /// `"cannot_attack_units"`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attack_restrictions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub temporary_restrictions: Vec<LiveModifier<AttackRestriction>>,
    /// True if this follower's Last Words were stripped (e.g. resummoned 10951120).
    #[serde(default, skip_serializing_if = "is_false")]
    pub last_words_removed: bool,
    /// Emblem IDs whose `grant_last_words` operations are attached to this unit
    /// (e.g. `rezeal_goddess_of_nacreheim`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_last_words_emblems: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_last_words: Vec<LiveGrant>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turn_end_destroy: Vec<TurnEndDestroyTiming>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turn_end_banish: Vec<TurnEndDestroyTiming>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_turn_end: Vec<LiveGrant>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_attack: Vec<LiveGrant>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub ignores_ward: bool,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub extra_tribes: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub random_choice_history: LiveChoices,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub listeners: Vec<LiveListener>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveAmulet {
    pub card: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_token: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub private_copy: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<CardOrigin>,
    #[serde(default)]
    pub countdown: Option<i64>,
    #[serde(default)]
    pub activated: bool,
    /// Earth Sigil stack count (`earth_sigil_count`).
    #[serde(default, alias = "earth_sigil_count", skip_serializing_if = "is_zero")]
    pub stack: i64,
    /// Clue counter (`clue_count`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub clue_count: i64,
    /// Play mode ID (e.g. crystallize mode) when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_mode_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub listeners: Vec<LiveListener>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum LiveBoard {
    Unit(Box<LiveUnit>),
    Amulet(LiveAmulet),
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveHand {
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_token: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stat_modifiers: Vec<LiveModifier<LiveStats>>,
    /// Only the holder sees that the card is a copy. The original source
    /// and the opponent's candidate cards are never part of a snapshot.
    #[serde(default, skip_serializing_if = "is_false")]
    pub private_copy: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<CardOrigin>,
    /// Displayed cost.
    #[serde(default)]
    pub cost: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cost_modifiers: Vec<LiveModifier<LiveCost>>,
    #[serde(default)]
    pub spellboost: i64,
    /// Union-burst gauge on top of turns started.
    #[serde(default)]
    pub ub_bonus: i64,
    /// Fusion already used with this card this turn.
    #[serde(default)]
    pub fusion_used: bool,
    /// Whether this hand card's identity is publicly known to both players.
    #[serde(default)]
    pub public_known: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub atk: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hp: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kw: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kw_removed: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub last_words_removed: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub effect_destroy_immunity: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_last_words: Vec<LiveGrant>,
}

/// Destruction is a public board event. Discard and overflow also enter the
/// graveyard, so the graveyard alone cannot reconstruct this history.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct LiveDestroyed {
    pub card: i64,
    /// Same public origin as the departed board object. Its private
    /// ancestry, if any, is available only to the original holder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<CardOrigin>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_token: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub private_copy: bool,
    pub turn: i64,
    pub cause: DeathCause,
    #[serde(default, skip_serializing_if = "is_false")]
    pub derived: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub token: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_mode_id: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveKnownHand {
    pub slot: usize,
    pub card: i64,
}

/// Confirmed fusion has a public subject and amount. A material that was
/// hidden from the viewer has no card ID. The form at consumption matters
/// for subsequent stages of Artifact fusion.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Hash)]
pub struct LiveMaterial {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<i64>,
    pub into_card: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub public_known: bool,
    /// Per-owner consumption order, shared when the subject was copied.
    /// A zero sequence denotes a legacy record without an explicit link.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sequence: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub other_owner: bool,
    /// Only present if a face-down copy was the sole eligible sacrifice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_candidates: Option<Vec<i64>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidate_exits: Vec<Vec<usize>>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_viewer: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_opponent: bool,
    /// First public consumption sequence in a without-replacement batch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_group: Option<i64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct LiveFusion {
    pub zone: ListenerZone,
    pub slot: usize,
    #[serde(default, skip_serializing_if = "is_false")]
    pub used_this_turn: bool,
    pub materials: Vec<LiveMaterial>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct LiveBurn {
    pub slot: usize,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hand_full: bool,
}

// Burns have their own representation and never carry a public identity.
crate::str_enum!(LiveGraveCause {
    Combat = "combat",
    ZeroHealth = "zero_health",
    EffectDestroy = "effect_destroy",
    CountdownExpired = "countdown_expired",
    EarthSigilDepleted = "earth_sigil_depleted",
    ClueDepleted = "clue_depleted",
    SpellResolved = "spell_resolved",
    Discard = "discard",
});

/// Additional visible facts about one non-burned card. Slot numbers include
/// burned cards, even when those identities are omitted from the ID list.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct LiveGraveInfo {
    pub slot: usize,
    pub cause: LiveGraveCause,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<CardOrigin>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub private_copy: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_token: bool,
}

fn twenty() -> i64 {
    20
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveEmblem {
    pub id: String,
    #[serde(default)]
    pub countdown: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub countdown_before: Option<i64>,
    #[serde(default)]
    pub activation_counts: Vec<(i64, i64)>,
    #[serde(default)]
    pub once_per_turn_used: Vec<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub random_choice_history: LiveChoices,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub listeners: Vec<LiveListener>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveFaith {
    pub id: String,
    #[serde(default)]
    pub value: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_abilities: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub mode_selection_bonus: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveSide {
    pub class_id: i64,
    #[serde(default = "twenty")]
    pub hp: i64,
    #[serde(default)]
    pub max_hp: Option<i64>,
    #[serde(default)]
    pub pp: i64,
    #[serde(default)]
    pub max_pp: i64,
    #[serde(default)]
    pub evo: i64,
    #[serde(default)]
    pub super_evo: i64,
    #[serde(default)]
    pub turns_started: i64,
    #[serde(default)]
    pub evolved_this_turn: bool,
    #[serde(default)]
    pub super_evolved_this_turn: bool,
    #[serde(default)]
    pub cards_played_this_turn: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cards_used_this_turn: Vec<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attackers_this_turn: Vec<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub amulets_activated_this_turn: Vec<i64>,
    #[serde(default)]
    pub shadows: i64,
    #[serde(default)]
    pub extra_pp_available: Option<bool>,
    #[serde(default)]
    pub extra_pp_uses: Option<i64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub extra_pp_active: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub extra_pp_pending: bool,
    /// Viewer: the full hand. Opponent: publicly known cards in hand.
    #[serde(default)]
    pub hand: Vec<i64>,
    /// Optional per-card details, parallel to `hand` (viewer).
    #[serde(default)]
    pub hand_info: Vec<LiveHand>,
    /// Cards in this side's hand whose identity is publicly known to both players,
    /// along with their current hand slot index.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub known_hand: Vec<LiveKnownHand>,
    /// Canonical, rather than exact, positions within this half-open
    /// interval for the opponent. The holder retains the actual order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand_span: Option<[usize; 2]>,
    /// Only changes whose recipients both players know, keyed by public slot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub known_runtime: Vec<LiveKnownRuntime>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_costs: Vec<LiveHiddenCost>,
    /// Opponent only. Priors implied by visible effects and this viewer's
    /// own card lists, never the outcome of a private random draw.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copy_constraints: Vec<LiveCopyConstraint>,
    /// Alternative orders of still paired face-down cards, excluding
    /// publicly known slots and any subsequent unpaired draws.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hand_links: Vec<Vec<HandLink>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unplaced_copy_discounts: Vec<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fusions: Vec<LiveFusion>,
    /// Sacrifices whose subjects are no longer visible in hand or on board.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spent_materials: Vec<LiveMaterial>,
    /// Opponent: number of unknown cards in hand.
    #[serde(default)]
    pub hand_hidden: usize,
    /// Viewer: remaining deck (multiset). Opponent: ignored.
    #[serde(default)]
    pub deck: Vec<i64>,
    /// Parallel to the viewer's sorted multiset, with no draw order or modifier IDs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deck_info: Vec<Option<LiveDeckInfo>>,
    /// Announced operations only. No hidden identities or order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deck_changes: Vec<DeckChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_deck_outcome: Option<EmptyDeckOutcome>,
    /// Opponent: deck size.
    #[serde(default)]
    pub deck_count: usize,
    /// Public count at setup, never inferred from the remaining cards.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_deck_size: Option<usize>,
    /// Viewer: the initial deck list.
    #[serde(default)]
    pub deck_list: Vec<i64>,
    /// Public evidence of deck contents for either player. A fusion
    /// subject may be visible without being played, and a played card
    /// may already be a known derivative.
    #[serde(default)]
    pub revealed: Vec<i64>,
    #[serde(default)]
    pub graveyard: Vec<i64>,
    /// Absolute positions in the complete graveyard. An opponent's burned
    /// cards have positions and causes but no IDs in `graveyard`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graveyard_burns: Vec<LiveBurn>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graveyard_info: Vec<LiveGraveInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub destroyed: Vec<LiveDestroyed>,
    #[serde(default)]
    pub played: Vec<i64>,
    /// Base costs in played form, parallel to `played` when supplied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub played_card_base_costs: Vec<i64>,
    /// Public, per-side observation history. Older snapshots may have
    /// only the card lists and no event kinds or turn numbers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_history: Option<LiveHistory>,
    /// Followers that entered this side's board this game, in order, including
    /// summons. Nothing else in the snapshot records entry history, so effects
    /// that count "followers entered this game" rebuild from zero without it.
    #[serde(default)]
    pub entered: Vec<i64>,
    #[serde(default)]
    pub emblems: Vec<LiveEmblem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faiths: Vec<LiveFaith>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub leader_barrier_charges: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub leader_damaged_this_turn: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leader_damage_modifiers: Vec<LiveModifier<LiveLeaderDamage>>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub followers_evolved_this_match: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooperation: Option<i64>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub follower_leader_attacks_last_turn: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub follower_leader_attacks_this_turn: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub banished: Vec<i64>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub banished_hidden: i64,
    #[serde(default)]
    pub board: Vec<LiveBoard>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveSpec {
    #[serde(default)]
    pub seed: u64,
    /// Global turn counter; default `me.turns_started + opp.turns_started`.
    #[serde(default)]
    pub turn: Option<i64>,
    /// 0 = the viewer went first, 1 = the opponent did.
    #[serde(default)]
    pub first: i64,
    pub me: LiveSide,
    pub opp: LiveSide,
}

impl From<LiveUnit> for LiveBoard {
    fn from(u: LiveUnit) -> Self {
        LiveBoard::Unit(Box::new(u))
    }
}
impl From<LiveAmulet> for LiveBoard {
    fn from(a: LiveAmulet) -> Self {
        LiveBoard::Amulet(a)
    }
}
