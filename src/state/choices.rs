//! The source of a decision is a value, not a string to parse on resume.
//! A command may name only the live frame that requested it.
use super::value::{Dict, Val};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceOrigin {
    Mulligan,
    Fusion {
        card_in_hand: i64,
    },
    Effect {
        frame: u64,
        card: i64,
        operation: i64,
    },
    /// A synthetic scenario without a live frame.
    Scenario(&'static str),
}

impl ChoiceOrigin {
    pub(crate) fn effect(f: &EffectFrame) -> Self {
        Self::Effect { frame: f.fid, card: f.source_card_id, operation: f.next_index }
    }
}

impl std::fmt::Display for ChoiceOrigin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Mulligan => f.write_str("match_mulligan"),
            Self::Fusion { card_in_hand } => write!(f, "fusion:{card_in_hand}"),
            Self::Effect { card, operation, .. } => write!(f, "{card}:{operation}"),
            Self::Scenario(s) => f.write_str(s),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FrameChoices {
    pub modes: Option<Arc<[ChooseOneOption]>>,
    pub optional: Option<Ops>,
    pub accepted: bool,
    pub declined: Option<bool>,
    pub snapshots: Option<Vec<BoundTargetSnapshot>>,
}

impl EffectFrame {
    pub(crate) fn choices(&self) -> &FrameChoices {
        static EMPTY: FrameChoices =
            FrameChoices { modes: None, optional: None, accepted: false, declined: None, snapshots: None };
        self.choices.as_deref().unwrap_or(&EMPTY)
    }

    pub(crate) fn choices_mut(&mut self) -> &mut FrameChoices {
        self.choices.get_or_insert_with(Default::default)
    }

    pub(crate) fn take_target_snapshots(&mut self) -> Option<Vec<BoundTargetSnapshot>> {
        self.choices.as_deref_mut()?.snapshots.take()
    }

    /// Keep the public replay comparison format independent of the typed
    /// execution state. Only the fingerprint writer calls this function.
    pub(crate) fn decision_snapshot(&self) -> Dict {
        let mut data = Dict::new();
        let Some(c) = &self.choices else { return data };
        if let Some(modes) = &c.modes {
            data.set("choose_one_options", Val::List(modes.iter().map(|m| Val::ChooseOpt(Box::new(m.clone()))).collect()));
        }
        if let Some(ops) = &c.optional {
            data.set("optional_operations", Val::Ops(ops.clone()));
        }
        if c.accepted {
            data.set("optional_accepted", true);
        }
        if let Some(declined) = c.declined {
            data.set("optional_declined", declined);
        }
        if let Some(snaps) = &c.snapshots {
            data.set(
                "pending_target_snapshots",
                Val::List(snaps.iter().map(|s| Val::Bound(Box::new(s.clone()))).collect()),
            );
        }
        data
    }
}
