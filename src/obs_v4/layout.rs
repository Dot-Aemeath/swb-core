//! Fixed offsets, vocabulary, unknown markers and public layout checks.
pub use crate::env::overlay::*;
pub const OBS_V4_VERSION: u8 = 4;
pub const OBS_V4_SIZE: usize = 1792;
pub const ORACLE_V4_SIZE: usize = 256;

pub const V4_VOCAB_PAD: u16 = 0;
pub const V4_VOCAB_UNK: u16 = 1;
pub const V4_VOCAB_CARD_OFFSET: u32 = crate::bundle::PUBLIC_CARD_OFFSET;
pub const V4_VOCAB_MAX_ROWS: usize = 4097; // tokens 0..=4096 (PAD + UNK + up to 4095 cards)
pub const V4_VOCAB_MAX_TOKEN: u16 = 4096;

const _: () = assert!(
    V4_VOCAB_PAD == 0
        && V4_VOCAB_UNK == 1
        && V4_VOCAB_CARD_OFFSET == 2
        && V4_VOCAB_MAX_TOKEN as usize + 1 == V4_VOCAB_MAX_ROWS
);

// ---------------------------------------------------------------- public layout (1792 B)

pub const V4_GLOBALS_OFF: usize = 0;
pub const V4_GLOBALS_SIZE: usize = 92;

pub const V4_HAND_OFF: usize = V4_GLOBALS_OFF + V4_GLOBALS_SIZE; // 92
pub const V4_HAND_STRIDE: usize = 10;

pub const V4_OPP_KNOWN_HAND_OFF: usize = V4_HAND_OFF + V4_HAND_SLOTS * V4_HAND_STRIDE; // 182
pub const V4_OPP_KNOWN_HAND_SLOTS: usize = 9;
pub const V4_OPP_KNOWN_HAND_STRIDE: usize = 2;

pub const V4_OPP_TUTOR_OFF: usize = V4_OPP_KNOWN_HAND_OFF + V4_OPP_KNOWN_HAND_SLOTS * V4_OPP_KNOWN_HAND_STRIDE; // 200
pub const V4_OPP_TUTOR_SLOTS: usize = 6;
pub const V4_OPP_TUTOR_STRIDE: usize = 12;

pub const V4_BOARD_OFF: usize = V4_OPP_TUTOR_OFF + V4_OPP_TUTOR_SLOTS * V4_OPP_TUTOR_STRIDE; // 272
pub const V4_BOARD_STRIDE: usize = 16;

pub const V4_EMBLEM_OFF: usize = V4_BOARD_OFF + V4_BOARD_SLOTS * V4_BOARD_STRIDE; // 432
pub const V4_EMBLEM_STRIDE: usize = 8;

pub const V4_FAITH_OFF: usize = V4_EMBLEM_OFF + V4_EMBLEM_SLOTS * V4_EMBLEM_STRIDE; // 512
pub const V4_FAITH_STRIDE: usize = 6;

pub const V4_CHOICE_OFF: usize = V4_FAITH_OFF + V4_FAITH_SLOTS * V4_FAITH_STRIDE; // 560
pub const V4_CHOICE_SLOTS: usize = 16;
pub const V4_CHOICE_STRIDE: usize = 6;

pub const V4_ACTIONS_OFF: usize = V4_CHOICE_OFF + V4_CHOICE_SLOTS * V4_CHOICE_STRIDE; // 656
pub const V4_ACTIONS_STRIDE: usize = 2;

pub const V4_HISTORY_OFF: usize = V4_ACTIONS_OFF + V4_ACTIONS_SLOTS * V4_ACTIONS_STRIDE; // 880
pub const V4_HISTORY_PER_SIDE: usize = 32;
pub const V4_HISTORY_ACTOR_DEFAULT_READ_PER_SIDE: usize = 12;
pub const V4_HISTORY_SLOTS: usize = 2 * V4_HISTORY_PER_SIDE; // 64
pub const V4_HISTORY_STRIDE: usize = 4;

pub const V4_HISTORY_MASKS_OFF: usize = V4_HISTORY_OFF + V4_HISTORY_SLOTS * V4_HISTORY_STRIDE; // 1136
pub const V4_HISTORY_MASKS_SIZE: usize = 16; // valid_mask u64 LE + current_turn_mask u64 LE

pub const V4_GY_OFF: usize = V4_HISTORY_MASKS_OFF + V4_HISTORY_MASKS_SIZE; // 1152
pub const V4_GY_PER_SIDE: usize = 32;
pub const V4_GY_SLOTS: usize = 2 * V4_GY_PER_SIDE; // 64
pub const V4_GY_STRIDE: usize = 3;

pub const V4_BANISHED_OFF: usize = V4_GY_OFF + V4_GY_SLOTS * V4_GY_STRIDE; // 1344
pub const V4_BANISHED_PER_SIDE: usize = 8;
pub const V4_BANISHED_SLOTS: usize = 2 * V4_BANISHED_PER_SIDE; // 16
pub const V4_BANISHED_STRIDE: usize = 3;

pub const V4_DESTROYED_FOLLOWERS_OFF: usize = V4_BANISHED_OFF + V4_BANISHED_SLOTS * V4_BANISHED_STRIDE; // 1392
pub const V4_DESTROYED_FOLLOWERS_PER_SIDE: usize = 8;
pub const V4_DESTROYED_FOLLOWERS_SLOTS: usize = 2 * V4_DESTROYED_FOLLOWERS_PER_SIDE; // 16
pub const V4_DESTROYED_FOLLOWERS_STRIDE: usize = 3;

pub const V4_DESTROYED_AMULETS_OFF: usize =
    V4_DESTROYED_FOLLOWERS_OFF + V4_DESTROYED_FOLLOWERS_SLOTS * V4_DESTROYED_FOLLOWERS_STRIDE; // 1440
pub const V4_DESTROYED_AMULETS_PER_SIDE: usize = 8;
pub const V4_DESTROYED_AMULETS_SLOTS: usize = 2 * V4_DESTROYED_AMULETS_PER_SIDE; // 16
pub const V4_DESTROYED_AMULETS_STRIDE: usize = 4;

pub const V4_FOLLOWER_ENTRIES_OFF: usize =
    V4_DESTROYED_AMULETS_OFF + V4_DESTROYED_AMULETS_SLOTS * V4_DESTROYED_AMULETS_STRIDE; // 1504
pub const V4_FOLLOWER_ENTRIES_PER_SIDE: usize = 8;
pub const V4_FOLLOWER_ENTRIES_SLOTS: usize = 2 * V4_FOLLOWER_ENTRIES_PER_SIDE; // 16
pub const V4_FOLLOWER_ENTRIES_STRIDE: usize = 3;

pub const V4_DECK_OFF: usize = V4_FOLLOWER_ENTRIES_OFF + V4_FOLLOWER_ENTRIES_SLOTS * V4_FOLLOWER_ENTRIES_STRIDE; // 1552
pub const V4_DECK_SLOTS: usize = 40;
pub const V4_DECK_STRIDE: usize = 2;

pub const V4_BOARD_PROGRESS_OFF: usize = V4_DECK_OFF + V4_DECK_SLOTS * V4_DECK_STRIDE; // 1632
pub const V4_EMBLEM_PROGRESS_OFF: usize = V4_BOARD_PROGRESS_OFF + V4_BOARD_SLOTS; // 1642
pub const V4_ATTACK_DEFICIT_OFF: usize = V4_EMBLEM_PROGRESS_OFF + V4_EMBLEM_SLOTS; // 1652
pub const V4_EXTRA_PP_OFF: usize = V4_ATTACK_DEFICIT_OFF + V4_BOARD_SLOTS; // 1662
pub const V4_LEADER_DAMAGE_BONUS_OFF: usize = V4_EXTRA_PP_OFF + 1; // 1663
pub const V4_ATTACK_BANS_OFF: usize = V4_LEADER_DAMAGE_BONUS_OFF + 2; // 1665
pub const V4_OPP_COST_CHANGES_OFF: usize = V4_ATTACK_BANS_OFF + V4_BOARD_SLOTS; // 1675
pub const V4_FUSION_PROGRESS_OFF: usize = V4_OPP_COST_CHANGES_OFF + 2; // 1677
pub const V4_USED_OPTIONS_OFF: usize = V4_FUSION_PROGRESS_OFF + V4_HAND_SLOTS + V4_BOARD_SLOTS; // 1696
pub const V4_PLAYED_COSTS_OFF: usize = V4_USED_OPTIONS_OFF + V4_BOARD_SLOTS + V4_EMBLEM_SLOTS; // 1716
pub const V4_ENTRY_PROGRESS_OFF: usize = V4_PLAYED_COSTS_OFF + 2; // 1718
pub const V4_RESERVED_OFF: usize = V4_ENTRY_PROGRESS_OFF + 8; // 1726
pub const V4_RESERVED_SIZE: usize = OBS_V4_SIZE - V4_RESERVED_OFF; // 66

const _: () = assert!(
    V4_GLOBALS_OFF == 0
        && V4_HAND_OFF == 92
        && V4_OPP_KNOWN_HAND_OFF == 182
        && V4_OPP_TUTOR_OFF == 200
        && V4_BOARD_OFF == 272
        && V4_EMBLEM_OFF == 432
        && V4_FAITH_OFF == 512
        && V4_CHOICE_OFF == 560
        && V4_ACTIONS_OFF == 656
        && V4_HISTORY_OFF == 880
        && V4_HISTORY_MASKS_OFF == 1136
        && V4_GY_OFF == 1152
        && V4_BANISHED_OFF == 1344
        && V4_DESTROYED_FOLLOWERS_OFF == 1392
        && V4_DESTROYED_AMULETS_OFF == 1440
        && V4_FOLLOWER_ENTRIES_OFF == 1504
        && V4_DECK_OFF == 1552
        && V4_BOARD_PROGRESS_OFF == 1632
        && V4_EMBLEM_PROGRESS_OFF == 1642
        && V4_ATTACK_DEFICIT_OFF == 1652
        && V4_EXTRA_PP_OFF == 1662
        && V4_LEADER_DAMAGE_BONUS_OFF == 1663
        && V4_ATTACK_BANS_OFF == 1665
        && V4_OPP_COST_CHANGES_OFF == 1675
        && V4_FUSION_PROGRESS_OFF == 1677
        && V4_USED_OPTIONS_OFF == 1696
        && V4_PLAYED_COSTS_OFF == 1716
        && V4_ENTRY_PROGRESS_OFF == 1718
        && V4_RESERVED_OFF == 1726
        && V4_RESERVED_OFF + V4_RESERVED_SIZE == OBS_V4_SIZE
        && V4_RESERVED_SIZE == 66
);

// ---------------------------------------------------------------- oracle layout (256 B)

pub const OV4_OPP_HAND_OFF: usize = 0;
pub const OV4_OPP_HAND_SLOTS: usize = 9;
pub const OV4_OPP_HAND_STRIDE: usize = 10;

pub const OV4_OPP_DECK_OFF: usize = OV4_OPP_HAND_OFF + OV4_OPP_HAND_SLOTS * OV4_OPP_HAND_STRIDE; // 90
pub const OV4_OPP_DECK_SLOTS: usize = 40;
pub const OV4_OPP_DECK_STRIDE: usize = 2;

pub const OV4_THREAT_OFF: usize = OV4_OPP_DECK_OFF + OV4_OPP_DECK_SLOTS * OV4_OPP_DECK_STRIDE; // 170
pub const OV4_THREAT_SIZE: usize = 16;

pub const OV4_TOP_DECK_OFF: usize = OV4_THREAT_OFF + OV4_THREAT_SIZE; // 186
pub const OV4_TOP_DECK_SLOTS: usize = 6;
pub const OV4_TOP_DECK_STRIDE: usize = 2;

pub const OV4_RESERVED_OFF: usize = OV4_TOP_DECK_OFF + OV4_TOP_DECK_SLOTS * OV4_TOP_DECK_STRIDE; // 198
pub const OV4_RESERVED_SIZE: usize = ORACLE_V4_SIZE - OV4_RESERVED_OFF; // 58

const _: () = assert!(
    OV4_OPP_HAND_OFF == 0
        && OV4_OPP_DECK_OFF == 90
        && OV4_THREAT_OFF == 170
        && OV4_TOP_DECK_OFF == 186
        && OV4_RESERVED_OFF == 198
        && OV4_RESERVED_OFF + OV4_RESERVED_SIZE == ORACLE_V4_SIZE
        && OV4_RESERVED_SIZE == 58
);

// ---------------------------------------------------------------- bitflag & enum constants

pub const ACT_FLAG_ENHANCE: u8 = 1 << 0;
pub const ACT_FLAG_ACCELERATE: u8 = 1 << 1;
pub const ACT_FLAG_CRYSTALLIZE: u8 = 1 << 2;
pub const ACT_FLAG_FUSION: u8 = 1 << 3;
pub const ACT_FLAG_ACTIVATE: u8 = 1 << 4;
pub const ACT_FLAG_USES_EXTRA_PP: u8 = 1 << 5;
pub const ACT_FLAG_UNVERIFIED: u8 = 1 << 6;
pub const ACT_FLAG_COST_UNKNOWN: u8 = 1 << 7;

pub const UNK_GLOBAL_HISTORY: u8 = 1 << 0;
pub const UNK_GLOBAL_GRAVEYARD: u8 = 1 << 1;
pub const UNK_GLOBAL_OPP_HAND: u8 = 1 << 2;
pub const UNK_GLOBAL_DECK: u8 = 1 << 3;

pub const UNK_HAND_COST: u8 = 1 << 0;
pub const UNK_HAND_STATS: u8 = 1 << 1;
pub const UNK_HAND_SPELLBOOST: u8 = 1 << 2;
pub const UNK_HAND_FUSION: u8 = 1 << 3;

pub const UNK_BOARD_WARD: u8 = 1 << 0;
pub const UNK_BOARD_ATTACK_STATE: u8 = 1 << 1;
pub const UNK_BOARD_PROTECTION: u8 = 1 << 2;
pub const UNK_BOARD_KEYWORDS: u8 = 1 << 3;

pub const UNK_ACTION_UNVERIFIED: u8 = 1 << 0;
pub const UNK_ACTION_COST: u8 = 1 << 1;

pub const UNK_EMBLEM_COUNTDOWN: u8 = 1 << 0;
pub const UNK_EMBLEM_ACTIVATIONS: u8 = 1 << 1;
pub const UNK_EMBLEM_REMAINING: u8 = 1 << 2;
pub const UNK_EMBLEM_AUX: u8 = 1 << 3;

/// Per-field faith uncertainty bits (encoded into `faith[slot][5]` bits 4..8,
/// preserving all 4 independent uncertainty flags instead of collapsing to 1 bool).
pub const UNK_FAITH_VALUE: u8 = 1 << 0;
pub const UNK_FAITH_MODE_BONUS: u8 = 1 << 1;
pub const UNK_FAITH_GRANTED: u8 = 1 << 2;
pub const UNK_FAITH_PRESENCE: u8 = 1 << 3;
