//! Derived once after all rules are present. Cards only need to look up
//! optional tables they actually use. The tables remain authoritative.
use super::*;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RuleFlags {
    triggers: u32,
    pub(super) modes: bool,
    pub has_enhance: bool,
    pub fusion: bool,
    pub burst: bool,
    pub activation: bool,
    pub invocation: bool,
    pub countdown: bool,
    #[cfg_attr(not(feature = "environment"), allow(dead_code))]
    pub activation_cost: u8,
}

impl RuleFlags {
    pub(super) fn compile(b: &Bundle, id: i64) -> Self {
        const _: () = assert!(Trigger::ALL.len() <= u32::BITS as usize);
        let mut triggers = 0;
        for &trigger in Trigger::ALL {
            if b.has_rule(id, trigger) {
                triggers |= 1 << trigger as u32;
            }
        }
        let modes = b.modes_for(id);
        let activation = b.activation_for(id);
        Self {
            triggers,
            modes: !modes.is_empty(),
            has_enhance: modes.iter().any(|m| m.is_enhance()),
            fusion: b.fusion_for(id).is_some(),
            burst: !b.union_bursts_for(id).is_empty(),
            activation: activation.is_some(),
            invocation: b.invocation_for(id).is_some(),
            countdown: b.countdown_for(id).is_some(),
            activation_cost: activation.map_or(0, |d| d.cost.clamp(0, 31) as u8),
        }
    }

    #[inline]
    fn has(self, trigger: Trigger) -> bool {
        self.triggers & (1 << trigger as u32) != 0
    }
}

impl CardDef {
    #[inline]
    pub fn modes(&self) -> &'static [PlayModeDefinition] {
        if self.flags.modes {
            bundle().modes_for(self.card_id)
        } else {
            &[]
        }
    }

    #[inline]
    pub fn has_rule(&self, trigger: Trigger) -> bool {
        self.flags.has(trigger)
    }

    #[inline]
    pub fn operations(&self, trigger: Trigger) -> &'static Ops {
        static NONE: Ops = Ops::S(&[]);
        if self.has_rule(trigger) {
            bundle().operations_for(self.card_id, trigger)
        } else {
            &NONE
        }
    }

    pub(crate) fn has_amulet_text(&self) -> bool {
        self.flags.countdown
            || self.flags.activation
            || self.has_listeners
            || self.has_rule(Trigger::TurnStart)
            || self.has_rule(Trigger::TurnEnd)
            || self.has_rule(Trigger::LastWords)
    }
}
