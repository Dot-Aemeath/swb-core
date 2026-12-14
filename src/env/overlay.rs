//! Field availability provided by a live observer, independent of encoding.
use super::ACTION_SIZE;

pub const V4_HAND_SLOTS: usize = 9;
pub const V4_BOARD_SLOTS: usize = 10;
pub const V4_EMBLEM_SLOTS: usize = 10;
pub const V4_FAITH_SLOTS: usize = 8;
pub const V4_ACTIONS_SLOTS: usize = ACTION_SIZE; // 112

/// Explicit Sim-to-Real uncertainty mask overlay. All-zero represents complete
/// simulator knowledge; live-client bridges set only the fields whose client
/// telemetry is incomplete or unverified.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObsV4Unknown {
    /// Format identifier (`0` = Rotation, `1` = Unlimited, `2` = TakeTwo / 2Pick).
    pub format_id: u8,
    pub global_unknown: u8,
    pub hand_unknown: [u8; V4_HAND_SLOTS],
    pub board_unknown: [u8; V4_BOARD_SLOTS],
    pub action_unknown: [u8; V4_ACTIONS_SLOTS],
    pub emblem_unknown: [u8; V4_EMBLEM_SLOTS],
    pub faith_unknown: [u8; V4_FAITH_SLOTS],
}

impl Default for ObsV4Unknown {
    fn default() -> Self {
        ObsV4Unknown {
            format_id: 0,
            global_unknown: 0,
            hand_unknown: [0; V4_HAND_SLOTS],
            board_unknown: [0; V4_BOARD_SLOTS],
            action_unknown: [0; V4_ACTIONS_SLOTS],
            emblem_unknown: [0; V4_EMBLEM_SLOTS],
            faith_unknown: [0; V4_FAITH_SLOTS],
        }
    }
}
