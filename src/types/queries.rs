//! Conditions, value expressions and filters shared by all rule owners.
use super::*;
str_enum!(CompareOperator {
    Less = "<",
    LessEqual = "<=",
    Equal = "==",
    NotEqual = "!=",
    GreaterEqual = ">=",
    Greater = ">",
});
str_enum!(ConditionType {
    Always = "always",
    All = "all",
    Any = "any",
    Not = "not",
    ControllerHealthAtMost = "controller_health_at_most",
    ControllerHealthAtLeast = "controller_health_at_least",
    ControllerHealthGreaterThanOpponent = "controller_health_greater_than_opponent",
    ControllerLeaderDamagedThisTurn = "controller_leader_damaged_this_turn",
    OpponentHealthAtMost = "opponent_health_at_most",
    OpponentHealthAtLeast = "opponent_health_at_least",
    ControllerBoardCountAtLeast = "controller_board_count_at_least",
    OpponentBoardCountAtLeast = "opponent_board_count_at_least",
    ControllerBoardHas = "controller_board_has",
    OpponentBoardHas = "opponent_board_has",
    ControllerHandCountAtLeast = "controller_hand_count_at_least",
    ControllerHandTopBaseCostSumGreaterThanOpponent = "controller_hand_top_base_cost_sum_greater_than_opponent",
    ControllerHandSameCurrentCostCountAtLeast = "controller_hand_same_current_cost_count_at_least",
    ControllerMaxManaAtLeast = "controller_max_mana_at_least",
    OpponentMaxManaAtLeast = "opponent_max_mana_at_least",
    ControllerDeckHasNoDuplicates = "controller_deck_has_no_duplicates",
    TargetAttackAtMost = "target_attack_at_most",
    TargetAttackAtLeast = "target_attack_at_least",
    TargetHealthAtMost = "target_health_at_most",
    TargetHealthAtLeast = "target_health_at_least",
    SourceEvolved = "source_evolved",
    SourceSuperEvolved = "source_super_evolved",
    SourceHealthAtMost = "source_health_at_most",
    SourceHealthAtLeast = "source_health_at_least",
    SourceHasKeyword = "source_has_keyword",
    SourceCardTypeIs = "source_card_type_is",
    TargetHasKeyword = "target_has_keyword",
    TargetIsOwn = "target_is_own",
    TargetCardTypeIs = "target_card_type_is",
    ControllerShadowsAtLeast = "controller_shadows_at_least",
    OpponentShadowsAtLeast = "opponent_shadows_at_least",
    ControllerCooperationAtLeast = "controller_cooperation_at_least",
    OpponentCooperationAtLeast = "opponent_cooperation_at_least",
    ControllerOverflow = "controller_overflow",
    OpponentOverflow = "opponent_overflow",
    ControllerComboAtLeast = "controller_combo_at_least",
    OpponentComboAtLeast = "opponent_combo_at_least",
    ControllerFollowerAttacksThisTurnAtMost = "controller_follower_attacks_this_turn_at_most",
    ControllerEarthSigilsAtLeast = "controller_earth_sigils_at_least",
    OpponentEarthSigilsAtLeast = "opponent_earth_sigils_at_least",
    ControllerEvolutionsThisMatchAtLeast = "controller_evolutions_this_match_at_least",
    OpponentEvolutionsThisMatchAtLeast = "opponent_evolutions_this_match_at_least",
    ControllerSuperEvolutionUnlocked = "controller_super_evolution_unlocked",
    OpponentSuperEvolutionUnlocked = "opponent_super_evolution_unlocked",
    SourceFusionCountAtLeast = "source_fusion_count_at_least",
    SourceSpellboostCountAtLeast = "source_spellboost_count_at_least",
    SourceCostEquals = "source_cost_equals",
    AttackTargetExists = "attack_target_exists",
    ControllerEnteredFollowerDistinctCountAtLeast = "controller_entered_follower_distinct_count_at_least",
    ControllerEnteredFollowerCountAtLeast = "controller_entered_follower_count_at_least",
    BoardHasOtherCardWithEventSourceBaseCost = "board_has_other_card_with_event_source_base_cost",
    ListenerActivationCountEquals = "listener_activation_count_equals",
    Compare = "compare",
    TargetHasLastWords = "target_has_last_words",
});

str_enum!(ExprType {
    Constant = "constant",
    Add = "add",
    Subtract = "subtract",
    Negate = "negate",
    Multiply = "multiply",
    Min = "min",
    Max = "max",
    ControllerBoardCount = "controller_board_count",
    OpponentBoardCount = "opponent_board_count",
    ControllerHandCount = "controller_hand_count",
    ControllerDeckCount = "controller_deck_count",
    ControllerHealth = "controller_health",
    OpponentHealth = "opponent_health",
    SourceEmblemCountdown = "source_emblem_countdown",
    ControllerEmblemCount = "controller_emblem_count",
    SourceFusionDistinctNameCount = "source_fusion_distinct_name_count",
    SourceSpellboostCount = "source_spellboost_count",
    SourceCost = "source_cost",
    BoundCardCost = "bound_card_cost",
    BoundCardAttack = "bound_card_attack",
    BoundTargetHealth = "bound_target_health",
    BoundTargetCount = "bound_target_count",
    SourceAttack = "source_attack",
    SourceHealth = "source_health",
    SourceMissingHealth = "source_missing_health",
    TargetAttack = "target_attack",
    TargetHealth = "target_health",
    ControllerShadows = "controller_shadows",
    OpponentShadows = "opponent_shadows",
    ControllerCooperation = "controller_cooperation",
    OpponentCooperation = "opponent_cooperation",
    ControllerOverflow = "controller_overflow",
    OpponentOverflow = "opponent_overflow",
    ControllerCombo = "controller_combo",
    OpponentCombo = "opponent_combo",
    ControllerEarthSigils = "controller_earth_sigils",
    OpponentEarthSigils = "opponent_earth_sigils",
    ControllerClues = "controller_clues",
    OpponentClues = "opponent_clues",
    ControllerAmuletsActivatedThisTurn = "controller_amulets_activated_this_turn",
    ControllerFollowerLeaderAttacksLastTurn = "controller_follower_leader_attacks_last_turn",
    ControllerPlayedDistinctBaseCostCount = "controller_played_distinct_base_cost_count",
    OpponentLeaderMissingHealth = "opponent_leader_missing_health",
    ControllerDestroyedFollowerBaseAttackSumThisTurn = "controller_destroyed_follower_base_attack_sum_this_turn",
    ControllerDestroyedFollowerBaseHealthSumThisTurn = "controller_destroyed_follower_base_health_sum_this_turn",
    ControllerEnteredFollowerDistinctCount = "controller_entered_follower_distinct_count",
    ControllerEnteredFollowerCount = "controller_entered_follower_count",
    DistributedValue = "distributed_value",
});

// ---------------------------------------------------------------- filters

#[derive(Clone, Debug, Default, Deserialize, serde::Serialize, PartialEq, Hash)]
#[serde(default)]
#[serde(deny_unknown_fields)]
pub struct DeckFilter {
    pub card_type: Option<Str>,
    pub class_id: Option<i64>,
    pub class_name: Option<Str>,
    pub cost_min: Option<i64>,
    pub cost_max: Option<i64>,
    pub costs: Vec<i64>,
    pub card_id: Option<i64>,
    pub card_ids: Vec<i64>,
    pub card_name: Option<Str>,
    pub tribe_id: Option<i64>,
    pub tribe_name: Option<Str>,
    pub life_min: Option<i64>,
    pub life_max: Option<i64>,
    pub keyword: Option<Str>,
    pub base_cost: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
#[serde(deny_unknown_fields)]
pub struct HandFilter {
    pub card_type: Option<Str>,
    pub class_id: Option<i64>,
    pub class_name: Option<Str>,
    pub cost_min: Option<i64>,
    pub cost_max: Option<i64>,
    pub card_id: Option<i64>,
    pub exclude_card_ids: Vec<i64>,
    pub card_name: Option<Str>,
    pub tribe_id: Option<i64>,
    pub tribe_name: Option<Str>,
    pub keyword: Option<Str>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
#[serde(deny_unknown_fields)]
pub struct BoardFilter {
    pub card_type: Option<Str>,
    pub class_id: Option<i64>,
    pub class_name: Option<Str>,
    pub cost_min: Option<i64>,
    pub cost_max: Option<i64>,
    pub card_id: Option<i64>,
    pub card_name: Option<Str>,
    pub tribe_id: Option<i64>,
    pub tribe_name: Option<Str>,
    pub exclude_tribe_name: Option<Str>,
    pub evolved: Option<bool>,
    pub super_evolved: Option<bool>,
    pub damaged: Option<bool>,
    pub attacked_this_turn: Option<bool>,
    pub keyword: Option<Str>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
#[serde(deny_unknown_fields)]
pub struct EventCardFilter {
    pub card_type: Option<Str>,
    pub class_id: Option<i64>,
    pub class_name: Option<Str>,
    pub tribe_id: Option<i64>,
    pub tribe_name: Option<Str>,
    pub cost_min: Option<i64>,
    pub cost_max: Option<i64>,
    pub current_costs: Vec<i64>,
    pub card_id: Option<i64>,
    pub card_name: Option<Str>,
    pub keyword: Option<Str>,
    pub enhanced: Option<bool>,
    pub cost_changed: Option<bool>,
    pub leave_cause: Option<Str>,
    #[serde(default)]
    pub health_decreased: Option<bool>,
}

// ---------------------------------------------------------------- conditions / expressions

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    #[serde(rename = "type")]
    pub ctype: ConditionType,
    #[serde(default)]
    pub value: i64,
    #[serde(default)]
    pub keyword: Option<Str>,
    #[serde(default)]
    pub card_type: Option<Str>,
    #[serde(default)]
    pub board_filter: Option<BoardFilter>,
    #[serde(default)]
    pub card_filter: Option<HandFilter>,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub left: Option<Box<ValueExpression>>,
    #[serde(default)]
    pub right: Option<Box<ValueExpression>>,
    #[serde(default)]
    pub operator: Option<CompareOperator>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(remote = "Self", deny_unknown_fields)]
pub struct ValueExpression {
    #[serde(rename = "type")]
    pub etype: ExprType,
    #[serde(default)]
    pub value: i64,
    #[serde(default)]
    pub values: Vec<ValueExpression>,
    #[serde(default)]
    pub card_filter: Option<HandFilter>,
    #[serde(default)]
    pub board_filter: Option<BoardFilter>,
    #[serde(default)]
    pub binding_key: Option<Str>,
}

impl<'de> Deserialize<'de> for ValueExpression {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let expr = Self::deserialize(input)?;
        if expr.etype == ExprType::Negate && expr.values.len() != 1 {
            return Err(serde::de::Error::custom("negate requires one operand"));
        }
        Ok(expr)
    }
}

impl Condition {
    pub(crate) fn uses_activation_count(&self) -> bool {
        self.ctype == ConditionType::ListenerActivationCountEquals
            || self.conditions.iter().any(Self::uses_activation_count)
    }
}
