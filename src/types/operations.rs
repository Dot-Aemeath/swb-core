//! Operation tags, target specifications and the format-1 operation record.
use super::*;
str_enum!(EffectKind {
    SelectTargets = "select_targets",
    Draw = "draw",
    DrawFiltered = "draw_filtered",
    HealLeader = "heal_leader",
    HealUnit = "heal_unit",
    HealUnitAndLeader = "heal_unit_and_leader",
    DamageLeader = "damage_leader",
    DamageUnit = "damage_unit",
    DistributeDamage = "distribute_damage",
    RestoreMana = "restore_mana",
    RestoreEvolutionPoints = "restore_evolution_points",
    RestoreSuperEvolutionPoints = "restore_super_evolution_points",
    ChangeMaxMana = "change_max_mana",
    BuffUnit = "buff_unit",
    BuffHandCard = "buff_hand_card",
    SwapStats = "swap_stats",
    BuffDeckCards = "buff_deck_cards",
    AddUnionBurstGauge = "add_union_burst_gauge",
    Summon = "summon",
    SummonCopy = "summon_copy",
    SummonSourceCard = "summon_source_card",
    SummonEventSourceCopy = "summon_event_source_copy",
    SummonDestroyedFollowers = "summon_destroyed_followers",
    CopyDestroyedFollowersToDeck = "copy_destroyed_followers_to_deck",
    SummonExactCopy = "summon_exact_copy",
    SummonHandCopy = "summon_hand_copy",
    SummonFromHand = "summon_from_hand",
    SummonFromDeck = "summon_from_deck",
    SummonDestroyedAmulets = "summon_destroyed_amulets",
    Destroy = "destroy",
    Banish = "banish",
    BanishSameName = "banish_same_name",
    DestroySameName = "destroy_same_name",
    BanishHand = "banish_hand",
    BanishDeckFiltered = "banish_deck_filtered",
    AddCard = "add_card",
    AddCardToDeck = "add_card_to_deck",
    CopyToHand = "copy_to_hand",
    CopyDestroyedFollowersToHand = "copy_destroyed_followers_to_hand",
    AddKeyword = "add_keyword",
    AddRandomKeywords = "add_random_keywords",
    GrantLastWords = "grant_last_words",
    GrantEffectDestroyImmunity = "grant_effect_destroy_immunity",
    RemoveKeyword = "remove_keyword",
    RemoveAllAbilities = "remove_all_abilities",
    RemoveLastWords = "remove_last_words",
    GrantAttacksPerTurn = "grant_attacks_per_turn",
    GrantTurnEndAbility = "grant_turn_end_ability",
    GrantAttackAbility = "grant_attack_ability",
    GrantIgnoresWard = "grant_ignores_ward",
    AddTribe = "add_tribe",
    GrantTurnEndDestroy = "grant_turn_end_destroy",
    GrantTurnEndBanish = "grant_turn_end_banish",
    AddLeaderBarrier = "add_leader_barrier",
    AddLeaderDamageModifier = "add_leader_damage_modifier",
    ChangeCost = "change_cost",
    ChangeDeckCost = "change_deck_cost",
    BanishDeckDuplicates = "banish_deck_duplicates",
    ReplaceDeck = "replace_deck",
    SetEmptyDeckOutcome = "set_empty_deck_outcome",
    SetLeaderMaxHealth = "set_leader_max_health",
    ChangeLeaderMaxHealth = "change_leader_max_health",
    Transform = "transform",
    TransformBoardFromRandomOwnDeck = "transform_board_from_random_own_deck",
    TransformDeckCards = "transform_deck_cards",
    TransformHandFromRandomEnemyDeck = "transform_hand_from_random_enemy_deck",
    CopyRandomEnemyDeckToHand = "copy_random_enemy_deck_to_hand",
    CopyLeftmostHandToHand = "copy_leftmost_hand_to_hand",
    GainEmblem = "gain_emblem",
    AddEmblem = "add_emblem",
    RemoveEmblem = "remove_emblem",
    RemoveAllEmblems = "remove_all_emblems",
    ReturnToHand = "return_to_hand",
    ReturnToDeck = "return_to_deck",
    RedrawHand = "redraw_hand",
    ReduceCountdown = "reduce_countdown",
    IncreaseCountdown = "increase_countdown",
    Discard = "discard",
    SetStats = "set_stats",
    EvolveUnit = "evolve_unit",
    SuperEvolveUnit = "super_evolve_unit",
    AddAttackRestriction = "add_attack_restriction",
    RemoveAttackRestriction = "remove_attack_restriction",
    AddTargetingRestriction = "add_targeting_restriction",
    RemoveTargetingRestriction = "remove_targeting_restriction",
    SpellboostHand = "spellboost_hand",
    AddCombo = "add_combo",
    AddShadows = "add_shadows",
    AddEarthSigils = "add_earth_sigils",
    ConsumeClues = "consume_clues",
    SpendMana = "spend_mana",
    EarthRite = "earth_rite",
    ConsumeFaith = "consume_faith",
    GrantFaithAbility = "grant_faith_ability",
    GrantFaithModeSelectionBonus = "grant_faith_mode_selection_bonus",
    Necromancy = "necromancy",
    Reanimate = "reanimate",
    ReturnFromGraveyardToHand = "return_from_graveyard_to_hand",
    SummonFromGraveyard = "summon_from_graveyard",
    BanishFromGraveyard = "banish_from_graveyard",
    Conditional = "conditional",
    ChooseOne = "choose_one",
    Optional = "optional",
    TargetExists = "target_exists",
    Repeat = "repeat",
    RandomChoice = "random_choice",
    RandomDistribute = "random_distribute",
    ReplaySourceFanfare = "replay_source_fanfare",
});

str_enum!(CandidateExtreme {
    Leftmost = "leftmost",
    HighestAttack = "highest_attack",
    LowestAttack = "lowest_attack",
    HighestHealth = "highest_health",
    LowestHealth = "lowest_health",
    LowestCost = "lowest_cost",
    HighestCost = "highest_cost",
});

str_enum!(EmptyDeckOutcome { Defeat = "defeat", Victory = "victory" });

str_enum!(TargetKind {
    SelfTarget = "self",
    EmblemSelf = "emblem_self",
    EventSource = "event_source",
    AttackTarget = "attack_target",
    OwnLeader = "own_leader",
    EnemyLeader = "enemy_leader",
    OwnUnit = "own_unit",
    EnemyUnit = "enemy_unit",
    OwnUnitOrLeader = "own_unit_or_leader",
    EnemyUnitOrLeader = "enemy_unit_or_leader",
    AnyUnitOrLeader = "any_unit_or_leader",
    OwnBoard = "own_board",
    EnemyBoard = "enemy_board",
    AnyUnit = "any_unit",
    OwnAmulet = "own_amulet",
    EnemyAmulet = "enemy_amulet",
    AnyAmulet = "any_amulet",
    AnyBoard = "any_board",
    RandomOwnUnit = "random_own_unit",
    RandomEnemyUnit = "random_enemy_unit",
    RandomAnyUnit = "random_any_unit",
    RandomEnemyUnitOrLeader = "random_enemy_unit_or_leader",
    RandomAnyUnitOrLeader = "random_any_unit_or_leader",
    RandomOwnBoard = "random_own_board",
    RandomEnemyBoard = "random_enemy_board",
    AllOwnUnits = "all_own_units",
    AllEnemyUnits = "all_enemy_units",
    AllEnemyUnitsAndLeader = "all_enemy_units_and_leader",
    AllUnits = "all_units",
    AllOwnBoard = "all_own_board",
    AllEnemyBoard = "all_enemy_board",
    AllBoard = "all_board",
    AllOwnAmulets = "all_own_amulets",
    AllEnemyAmulets = "all_enemy_amulets",
    AllOwnEmblems = "all_own_emblems",
    AllLeaders = "all_leaders",
    OwnHand = "own_hand",
    RandomOwnHand = "random_own_hand",
    RandomEnemyHand = "random_enemy_hand",
    AllOwnHand = "all_own_hand",
    AllEnemyHand = "all_enemy_hand",
    PreviousTarget = "previous_target",
    OwnGraveyardCard = "own_graveyard_card",
    RandomOwnGraveyardCard = "random_own_graveyard_card",
    AllOwnGraveyardCards = "all_own_graveyard_cards",
});

str_enum!(ModifierDuration {
    Permanent = "permanent",
    UntilEndOfTurn = "until_end_of_turn",
    UntilStartOfNextTurn = "until_start_of_next_turn",
    UntilEndOfControllerTurn = "until_end_of_controller_turn",
    UntilEndOfOpponentTurn = "until_end_of_opponent_turn",
    UntilStartOfControllerNextTurn = "until_start_of_controller_next_turn",
    WhileSourceInPlay = "while_source_in_play",
});

str_enum!(LeaderDamageMode { Additive = "additive", SetZeroIfPositive = "set_zero_if_positive" });

str_enum!(TurnEndDestroyTiming { OwnerTurn = "owner_turn", OpponentTurn = "opponent_turn", AnyTurn = "any_turn" });

str_enum!(CostChangeMode { Set = "set", Add = "add", Subtract = "subtract", HalveRoundUp = "halve_round_up" });

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ChooseOneOption {
    pub option_id: Str,
    pub label: Str,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default, deserialize_with = "de_ops")]
    pub operations: Ops,
}

impl Default for ChooseOneOption {
    fn default() -> Self {
        ChooseOneOption { option_id: "".into(), label: "".into(), conditions: vec![], operations: empty_ops() }
    }
}

fn default_unique() -> Str {
    "unique".into()
}
fn default_first() -> Str {
    "first".into()
}
fn default_perm() -> ModifierDuration {
    ModifierDuration::Permanent
}
fn default_additive() -> LeaderDamageMode {
    LeaderDamageMode::Additive
}

/// `EffectOperation`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Op {
    pub kind: EffectKind,
    pub target: TargetKind,
    #[serde(default)]
    pub amount: i64,
    #[serde(default)]
    pub secondary_amount: i64,
    #[serde(default)]
    pub card_id: Option<i64>,
    #[serde(default)]
    pub card_ids: Vec<i64>,
    #[serde(default = "default_true")]
    pub shuffle: bool,
    #[serde(default)]
    pub empty_deck_outcome: Option<EmptyDeckOutcome>,
    #[serde(default)]
    pub emblem_id: Option<Str>,
    #[serde(default)]
    pub keyword: Option<Str>,
    #[serde(default)]
    pub keywords: Vec<Str>,
    #[serde(default)]
    pub restriction: Option<Str>,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub amount_expr: Option<ValueExpression>,
    #[serde(default)]
    pub secondary_expr: Option<ValueExpression>,
    #[serde(default)]
    pub mode: Option<CostChangeMode>,
    #[serde(default = "default_perm")]
    pub duration: ModifierDuration,
    #[serde(default)]
    pub set_attack: bool,
    #[serde(default)]
    pub set_health: bool,
    #[serde(default)]
    pub target_key: Option<Str>,
    #[serde(default)]
    pub bind_successful_targets: bool,
    #[serde(default)]
    pub condition_target_key: Option<Str>,
    #[serde(default, deserialize_with = "de_ops")]
    pub earth_rite_operations: Ops,
    #[serde(default, deserialize_with = "de_ops")]
    pub necromancy_operations: Ops,
    #[serde(default)]
    pub faith_id: Option<Str>,
    #[serde(default)]
    pub faith_ability_id: Option<Str>,
    #[serde(default)]
    pub faith_trigger: Option<Str>,
    #[serde(default = "default_unique")]
    pub faith_stacking: Str,
    #[serde(default, deserialize_with = "de_ops")]
    pub faith_operations: Ops,
    #[serde(default)]
    pub graveyard_cost_max: Option<i64>,
    #[serde(default)]
    pub graveyard_cost_min: Option<i64>,
    #[serde(default)]
    pub graveyard_follower_only: bool,
    #[serde(default)]
    pub graveyard_card_type: Option<Str>,
    #[serde(default)]
    pub deck_filter: Option<DeckFilter>,
    #[serde(default)]
    pub deck_filter_cost_expr: Option<ValueExpression>,
    #[serde(default)]
    pub board_filter: Option<BoardFilter>,
    #[serde(default)]
    pub candidate_extreme: Option<CandidateExtreme>,
    #[serde(default, deserialize_with = "de_ops")]
    pub then_operations: Ops,
    #[serde(default, deserialize_with = "de_ops")]
    pub else_operations: Ops,
    #[serde(default)]
    pub choose_one_options: Vec<ChooseOneOption>,
    #[serde(default = "default_one")]
    pub choose_count: i64,
    #[serde(default)]
    pub optional_prompt: Option<Str>,
    #[serde(default, deserialize_with = "de_ops")]
    pub optional_operations: Ops,
    #[serde(default, deserialize_with = "de_ops")]
    pub repeat_operations: Ops,
    #[serde(default, deserialize_with = "de_ops")]
    pub granted_operations: Ops,
    #[serde(default)]
    pub random_choice_options: Vec<ChooseOneOption>,
    #[serde(default, deserialize_with = "de_ops_list")]
    pub random_distribution_operations: Vec<Ops>,
    #[serde(default = "default_first")]
    pub emblem_remove_mode: Str,
    #[serde(default)]
    pub requires_target: bool,
    #[serde(default)]
    pub requires_full_target_count: bool,
    #[serde(default = "default_one")]
    pub target_count: i64,
    #[serde(default)]
    pub target_count_expr: Option<ValueExpression>,
    #[serde(default)]
    pub allow_duplicate_targets: bool,
    #[serde(default)]
    pub exclude_source: bool,
    #[serde(default)]
    pub exclude_attack_target: bool,
    #[serde(default)]
    pub exclude_target_key: Option<Str>,
    #[serde(default)]
    pub hand_filter: Option<HandFilter>,
    #[serde(default)]
    pub history_filter: Option<HandFilter>,
    #[serde(default)]
    pub distinct_card_names: bool,
    #[serde(default)]
    pub highest_base_cost_only: bool,
    #[serde(default)]
    pub include_leader: bool,
    /// One instruction affecting two different scopes (e.g. followers
    /// and both leaders, or a pair chosen on opposite sides).
    #[serde(default)]
    pub simultaneous_with_next: bool,
    #[serde(default)]
    pub turn_end_destroy_timing: Option<TurnEndDestroyTiming>,
    #[serde(default)]
    pub turn_end_banish_timing: Option<TurnEndDestroyTiming>,
    #[serde(default = "default_additive")]
    pub leader_damage_mode: LeaderDamageMode,
    #[serde(default)]
    pub random_choice_history_key: Option<Str>,
    #[serde(default)]
    pub turn_end_ability_timing: Option<TurnEndDestroyTiming>,
    #[serde(default)]
    pub summon_mode_id: Option<Str>,
}

impl Op {
    /// A bare operation with every field at its dataclass default.
    pub fn new(kind: EffectKind, target: TargetKind) -> Op {
        Op {
            kind,
            target,
            amount: 0,
            secondary_amount: 0,
            card_id: None,
            card_ids: vec![],
            shuffle: true,
            empty_deck_outcome: None,
            emblem_id: None,
            keyword: None,
            keywords: vec![],
            restriction: None,
            conditions: vec![],
            amount_expr: None,
            secondary_expr: None,
            mode: None,
            duration: ModifierDuration::Permanent,
            set_attack: false,
            set_health: false,
            target_key: None,
            bind_successful_targets: false,
            condition_target_key: None,
            earth_rite_operations: empty_ops(),
            necromancy_operations: empty_ops(),
            faith_id: None,
            faith_ability_id: None,
            faith_trigger: None,
            faith_stacking: "unique".into(),
            faith_operations: empty_ops(),
            graveyard_cost_max: None,
            graveyard_cost_min: None,
            graveyard_follower_only: false,
            graveyard_card_type: None,
            deck_filter: None,
            deck_filter_cost_expr: None,
            board_filter: None,
            candidate_extreme: None,
            then_operations: empty_ops(),
            else_operations: empty_ops(),
            choose_one_options: vec![],
            choose_count: 1,
            optional_prompt: None,
            optional_operations: empty_ops(),
            repeat_operations: empty_ops(),
            granted_operations: empty_ops(),
            random_choice_options: vec![],
            random_distribution_operations: vec![],
            emblem_remove_mode: "first".into(),
            requires_target: false,
            requires_full_target_count: false,
            target_count: 1,
            target_count_expr: None,
            allow_duplicate_targets: false,
            exclude_source: false,
            exclude_attack_target: false,
            exclude_target_key: None,
            hand_filter: None,
            history_filter: None,
            distinct_card_names: false,
            highest_base_cost_only: false,
            include_leader: false,
            simultaneous_with_next: false,
            turn_end_destroy_timing: None,
            turn_end_banish_timing: None,
            leader_damage_mode: LeaderDamageMode::Additive,
            random_choice_history_key: None,
            turn_end_ability_timing: None,
            summon_mode_id: None,
        }
    }
}
