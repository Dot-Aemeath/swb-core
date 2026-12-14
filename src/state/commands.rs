//! Legal command payloads and in-progress selections.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    EndTurn { player_index: i64 },
    PlayCard { player_index: i64, hand_index: i64, mode_id: Str },
    Attack { player_index: i64, attacker_id: i64, target_id: Option<i64> },
    Evolve { player_index: i64, unit_id: i64 },
    SuperEvolve { player_index: i64, unit_id: i64 },
    Choose { player_index: i64, option_id: Str },
    BeginFusion { player_index: i64, fusion_entity_id: i64 },
    ActivateAmulet { player_index: i64, amulet_id: i64 },
    UseExtraPP { player_index: i64 },
}

impl Command {
    pub fn player_index(&self) -> i64 {
        match self {
            Command::EndTurn { player_index }
            | Command::PlayCard { player_index, .. }
            | Command::Attack { player_index, .. }
            | Command::Evolve { player_index, .. }
            | Command::SuperEvolve { player_index, .. }
            | Command::Choose { player_index, .. }
            | Command::BeginFusion { player_index, .. }
            | Command::ActivateAmulet { player_index, .. }
            | Command::UseExtraPP { player_index } => *player_index,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceOption {
    pub option_id: Str,
    pub label: Str,
    pub entity_id: Option<i64>,
    pub leader_player_index: Option<i64>,
}

impl ChoiceOption {
    pub fn simple(option_id: impl Into<Str>, label: impl Into<Str>) -> Self {
        ChoiceOption { option_id: option_id.into(), label: label.into(), entity_id: None, leader_player_index: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceRequest {
    pub player_index: i64,
    pub prompt: Str,
    pub options: Vec<ChoiceOption>,
    pub continuation_id: ChoiceOrigin,
    pub choice_kind: ChoiceKind,
    pub request_id: i64,
    pub target_count: i64,
    pub allow_duplicate_targets: bool,
    pub selected_options: Vec<ChoiceOption>,
}

impl ChoiceRequest {
    pub(crate) fn matches_frame(&self, top: Option<&EffectFrame>) -> bool {
        let ChoiceOrigin::Effect { frame, card, operation } = self.continuation_id else {
            return false;
        };
        // Mode and confirmation prompts are emitted by an operation.
        // Target selection pauses just before the operation runs.
        let offset = i64::from(matches!(self.choice_kind, ChoiceKind::Mode | ChoiceKind::Confirm));
        top.is_some_and(|f| {
            f.fid == frame
                && f.source_card_id == card
                && f.controller == self.player_index
                && operation >= 0
                && (operation as usize) < f.operations.len()
                && operation.checked_add(offset) == Some(f.next_index)
        })
    }

    /// Fusion requests have no effect frame. The continuation identifies
    /// which card in hand will receive the selected materials.
    pub fn fusion_entity_id(&self) -> Option<i64> {
        if self.choice_kind != ChoiceKind::Fusion {
            return None;
        }
        match self.continuation_id {
            ChoiceOrigin::Fusion { card_in_hand } => Some(card_in_hand),
            _ => None,
        }
    }

    pub(crate) fn fusion_source_slot(&self, hand: &[HandCard]) -> Option<usize> {
        let id = self.fusion_entity_id()?;
        hand.iter().position(|c| c.entity_id == id)
    }

    /// Buttons are compacted after every pick. Keep a mode's original
    /// zero-based position so the next observation still identifies it.
    #[cfg(feature = "environment")]
    pub(crate) fn mode_slot(&self, st: &GameState, option: &ChoiceOption, index: usize) -> u8 {
        if self.choice_kind != ChoiceKind::Mode || self.selected_options.is_empty() {
            return index as u8;
        }
        let modes = st.effect_stack.last().and_then(|f| f.choices().modes.as_deref());
        let (Some(modes), Some(id)) = (modes, option.option_id.strip_prefix("choose_one:")) else { return index as u8 };
        modes.iter().position(|m| m.option_id.as_str() == id).unwrap_or(index) as u8
    }
}
