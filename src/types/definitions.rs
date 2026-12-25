//! Printed abilities, alternate forms, emblems, fusion and listeners.
use super::*;
str_enum!(PassiveKind {
    NonIntrinsicKeyword = "non_intrinsic_keyword",
    SpellboostCostReduction = "spellboost_cost_reduction",
    AttacksPerTurn = "attacks_per_turn",
    CannotBePlayed = "cannot_be_played",
    CannotAttack = "cannot_attack",
    IgnoresWard = "ignores_ward",
    ForcesEnemyAbilityTarget = "forces_enemy_ability_target",
    BanishOnLeave = "banish_on_leave",
    CannotBeDestroyedByEffects = "cannot_be_destroyed_by_effects",
    IncomingDamageReplacement = "incoming_damage_replacement",
});

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardPassive {
    pub card_id: i64,
    pub kind: PassiveKind,
    #[serde(default)]
    pub amount: i64,
    #[serde(default)]
    pub keyword: Option<Str>,
    #[serde(default)]
    pub threshold: Option<i64>,
}

str_enum!(PlayModeKind {
    Enhance = "enhance",
    Accelerate = "accelerate",
    Crystallize = "crystallize",
});

impl std::fmt::Display for PlayModeKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayModeDefinition {
    pub mode_id: Str,
    pub mode_type: PlayModeKind,
    pub cost: i64,
    #[serde(default)]
    pub resulting_card_type: Option<Str>,
    #[serde(default, deserialize_with = "de_ops")]
    pub operations: Ops,
    #[serde(default)]
    pub countdown: Option<i64>,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub replace_base_operations: bool,
}

impl PlayModeDefinition {
    pub fn is_enhance(&self) -> bool {
        self.mode_type == PlayModeKind::Enhance
    }
    pub fn is_accelerate(&self) -> bool {
        self.mode_type == PlayModeKind::Accelerate
    }
    pub fn is_crystallize(&self) -> bool {
        self.mode_type == PlayModeKind::Crystallize
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmblemTriggerRule {
    pub trigger: Str,
    /// Cycle the operation conditions without resetting the public counter.
    #[serde(default)]
    pub activation_period: Option<std::num::NonZeroU16>,
    #[serde(default, deserialize_with = "de_ops")]
    pub operations: Ops,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub turn_scope: Option<TurnScope>,
    #[serde(default)]
    pub event_scope: Option<EventScope>,
    #[serde(default)]
    pub once_per_turn: bool,
    #[serde(default)]
    pub max_activations: Option<i64>,
    #[serde(default)]
    pub event_filter: Option<EventCardFilter>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmblemDefinition {
    pub emblem_id: Str,
    pub source_card_id: i64,
    #[serde(default = "default_allow")]
    pub stacking: EmblemStacking,
    #[serde(default)]
    pub countdown: Option<i64>,
    #[serde(default)]
    pub triggers: Vec<EmblemTriggerRule>,
    #[serde(default, deserialize_with = "de_ops")]
    pub on_expire: Ops,
    #[serde(default, deserialize_with = "de_ops")]
    pub last_words: Ops,
    #[serde(default, deserialize_with = "de_ops")]
    pub on_gain: Ops,
    #[serde(default)]
    pub passives: Vec<EmblemPassive>,
    #[serde(skip)]
    #[cfg_attr(not(feature = "environment"), allow(dead_code))]
    pub(crate) source_card_index: Option<u32>,
}

impl EmblemDefinition {
    /// Some countdown crests repeat their normal turn-start text in
    /// on_expire to provide the last tick. That tick is not Last Words.
    pub(crate) fn expiry_repeats_turn_start(&self) -> bool {
        let [tr] = self.triggers.as_slice() else { return false };
        self.last_words.is_empty()
            && !self.on_expire.is_empty()
            && tr.trigger.as_str() == "turn_start"
            && tr.operations == self.on_expire
    }
}

fn default_allow() -> EmblemStacking {
    EmblemStacking::Allow
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaithTriggerRule {
    pub trigger: FaithTrigger,
    #[serde(default = "default_one")]
    pub amount: i64,
    #[serde(default)]
    pub event_filter: Option<EventCardFilter>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaithDefinition {
    pub faith_id: Str,
    pub source_card_id: i64,
    #[serde(default)]
    pub initial_value: i64,
    #[serde(default)]
    pub triggers: Vec<FaithTriggerRule>,
    #[serde(skip)]
    #[cfg_attr(not(feature = "environment"), allow(dead_code))]
    pub(crate) source_card_index: Option<u32>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FusionTransformResult {
    pub card_id: i64,
    #[serde(default)]
    pub min_total_materials: Option<i64>,
    #[serde(default)]
    pub max_total_materials: Option<i64>,
    #[serde(default)]
    pub min_total_material_cost: Option<i64>,
    #[serde(default)]
    pub max_total_material_cost: Option<i64>,
    #[serde(default)]
    pub min_distinct_material_cards: Option<i64>,
    #[serde(default)]
    pub material_filter: Option<DeckFilter>,
    #[serde(default = "default_all")]
    pub material_match: Str,
    #[serde(default = "default_true")]
    pub preserve_fused_materials: bool,
}

fn default_all() -> Str {
    "all".into()
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FusionDefinition {
    pub card_id: i64,
    pub material_filter: DeckFilter,
    #[serde(default = "default_one")]
    pub min_materials: i64,
    #[serde(default)]
    pub max_materials: Option<i64>,
    #[serde(default)]
    pub transform_results: Vec<FusionTransformResult>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InvocationDefinition {
    pub card_id: i64,
    pub trigger: Trigger,
    #[serde(default)]
    pub conditions: Vec<Condition>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivationDefinition {
    pub card_id: i64,
    #[serde(default)]
    pub cost: i64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnionBurstDefinition {
    pub card_id: i64,
    pub kind: UnionBurstKind,
    #[serde(deserialize_with = "de_ops")]
    pub operations: Ops,
    #[serde(default)]
    pub replace_base_operations: bool,
    #[serde(default)]
    pub replace_lower_bursts: bool,
}

impl UnionBurstDefinition {
    pub fn threshold(&self) -> i64 {
        match self.kind {
            UnionBurstKind::UnionBurst => 10,
            UnionBurstKind::SuperSkyboundArt => 15,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardListenerDefinition {
    pub card_id: i64,
    pub zone: ListenerZone,
    pub event: EventType,
    #[serde(default)]
    pub activation_period: Option<std::num::NonZeroU16>,
    #[serde(deserialize_with = "de_ops")]
    pub operations: Ops,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub event_filter: Option<EventCardFilter>,
    #[serde(default = "default_any_event")]
    pub event_scope: EventScope,
    #[serde(default = "default_any_turn")]
    pub turn_scope: TurnScope,
    #[serde(default = "default_any_rel")]
    pub source_relation: SourceRelation,
    #[serde(default)]
    pub once_per_turn: bool,
    #[serde(default)]
    pub max_activations: Option<i64>,
}

impl CardListenerDefinition {
    /// A repeating effect can consult its position in a cycle even if
    /// there is no upper limit or once-per-turn gate.
    pub fn tracks_progress(&self) -> bool {
        fn reads_progress(ops: &Ops) -> bool {
            ops.iter().any(|op| {
                op.conditions.iter().any(Condition::uses_activation_count)
                    || op.branches().any(reads_progress)
                    || op
                        .choose_one_options
                        .iter()
                        .chain(&op.random_choice_options)
                        .any(|o| o.conditions.iter().any(Condition::uses_activation_count))
            })
        }
        self.once_per_turn
            || self.max_activations.is_some()
            || self.conditions.iter().any(Condition::uses_activation_count)
            || reads_progress(&self.operations)
    }
}

fn default_any_event() -> EventScope {
    EventScope::AnyEvent
}
fn default_any_turn() -> TurnScope {
    TurnScope::AnyTurn
}
fn default_any_rel() -> SourceRelation {
    SourceRelation::Any
}
