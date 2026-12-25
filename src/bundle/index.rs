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
    pub has_faith: bool,
    #[cfg_attr(not(feature = "environment"), allow(dead_code))]
    pub activation_cost: u8,
    /// Precomputed public entry progress tag: 0=none, 1..=11=Artifact bit 0..=10,
    /// 12=Test Subject (10931110), 13=Drache (10844110).
    #[cfg_attr(not(feature = "environment"), allow(dead_code))]
    pub entry_tag: u8,
    /// Precomputed lethal/search flags (avoiding runtime HashMap/AST walks).
    #[cfg_attr(not(feature = "search"), allow(dead_code))]
    pub defender_reaction_risk: bool,
    #[cfg_attr(not(feature = "search"), allow(dead_code))]
    pub has_hand_listener: bool,
    #[cfg_attr(not(feature = "search"), allow(dead_code))]
    pub has_hand_boundary_listener: bool,
    #[cfg_attr(not(feature = "search"), allow(dead_code))]
    pub has_board_boundary_listener: bool,
    #[cfg_attr(not(feature = "search"), allow(dead_code))]
    pub boundary_turn_end_op: bool,
    #[cfg_attr(not(feature = "search"), allow(dead_code))]
    pub boundary_turn_start_op: bool,
    #[cfg_attr(not(feature = "search"), allow(dead_code))]
    pub direct_handoff_end: bool,
    #[cfg_attr(not(feature = "search"), allow(dead_code))]
    pub direct_handoff_start: bool,
    #[cfg_attr(not(feature = "search"), allow(dead_code))]
    pub attacks_per_turn: u8,
    #[cfg_attr(not(feature = "environment"), allow(dead_code))]
    pub counts_fusion_names: bool,
    #[cfg_attr(not(feature = "environment"), allow(dead_code))]
    pub has_board_listener_progress: bool,
}

fn ops_defender_risky(ops: &Ops) -> bool {
    ops.iter().any(|op| {
        matches!(op.kind, EffectKind::Draw | EffectKind::RedrawHand)
            || (matches!(op.kind, EffectKind::DamageLeader | EffectKind::DamageUnit)
                && matches!(
                    op.target,
                    TargetKind::OwnLeader
                        | TargetKind::AllLeaders
                        | TargetKind::OwnUnitOrLeader
                        | TargetKind::AnyUnitOrLeader
                        | TargetKind::RandomAnyUnitOrLeader
                ))
            || op.branches().any(ops_defender_risky)
    })
}

fn ops_direct_damage(ops: &Ops) -> bool {
    use TargetKind::*;
    ops.iter().any(|op| match op.kind {
        EffectKind::DamageLeader => true,
        EffectKind::DamageUnit => matches!(
            op.target,
            AllEnemyUnitsAndLeader | EnemyUnitOrLeader | AnyUnitOrLeader | RandomEnemyUnitOrLeader | RandomAnyUnitOrLeader
        ),
        EffectKind::DistributeDamage => op.include_leader,
        EffectKind::Conditional => ops_direct_damage(&op.then_operations) || ops_direct_damage(&op.else_operations),
        EffectKind::RandomChoice => op.random_choice_options.iter().any(|o| ops_direct_damage(&o.operations)),
        _ => false,
    })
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
        let listeners = b.listeners_for(id);
        let entry_tag = match id {
            90071130 => 1,
            90071140 => 2,
            90071150 => 3,
            90071160 => 4,
            90072110 => 5,
            90072120 => 6,
            90073110 => 7,
            90073120 => 8,
            90073130 => 9,
            90074110 => 10,
            90074150 => 11,
            10931110 => 12,
            10844110 => 13,
            _ => 0,
        };
        let defender_reaction_risk = [Trigger::LastWords, Trigger::Clash, Trigger::Banished, Trigger::CountdownExpired]
            .into_iter()
            .any(|t| ops_defender_risky(b.operations_for(id, t)))
            || listeners.iter().any(|l| ops_defender_risky(&l.operations));
        let has_hand_listener = listeners.iter().any(|l| l.zone == ListenerZone::Hand);
        let is_boundary_event = |ev: EventType| {
            matches!(
                ev,
                EventType::TurnEnded
                    | EventType::TurnStarted
                    | EventType::CardDrawn
                    | EventType::AmuletDestroyed
                    | EventType::EntityLeftPlay
            )
        };
        let has_hand_boundary_listener =
            listeners.iter().any(|l| l.zone == ListenerZone::Hand && is_boundary_event(l.event));
        let has_board_boundary_listener =
            listeners.iter().any(|l| l.zone == ListenerZone::Board && is_boundary_event(l.event));
        let boundary_turn_end_op = b
            .operations_for(id, Trigger::TurnEnd)
            .iter()
            .any(|op| !matches!(op.kind, EffectKind::AddCard | EffectKind::BuffHandCard | EffectKind::ChangeCost));
        let boundary_turn_start_op = b
            .operations_for(id, Trigger::TurnStart)
            .iter()
            .any(|op| !matches!(op.kind, EffectKind::AddCard | EffectKind::BuffHandCard | EffectKind::ChangeCost));
        let direct_listener_dmg = listeners.iter().any(|d| {
            matches!(d.event, EventType::TurnEnded | EventType::TurnStarted | EventType::CardDrawn)
                && ops_direct_damage(&d.operations)
        });
        let direct_handoff_end = ops_direct_damage(b.operations_for(id, Trigger::TurnEnd)) || direct_listener_dmg;
        let direct_handoff_start = ops_direct_damage(b.operations_for(id, Trigger::TurnStart)) || direct_listener_dmg;
        let attacks_per_turn = b.attacks_per_turn(id).clamp(1, 255) as u8;
        let counts_fusion_names =
            [Trigger::Fanfare, Trigger::Play, Trigger::Evolve, Trigger::SuperEvolve].into_iter().any(|t| {
                b.operations_for(id, t)
                    .iter()
                    .any(|op| op.amount_expr.as_ref().is_some_and(|x| x.etype == ExprType::SourceFusionDistinctNameCount))
            });
        let has_board_listener_progress = listeners.iter().any(|l| l.zone == ListenerZone::Board && l.tracks_progress());
        Self {
            triggers,
            modes: !modes.is_empty(),
            has_enhance: modes.iter().any(|m| m.is_enhance()),
            fusion: b.fusion_for(id).is_some(),
            burst: !b.union_bursts_for(id).is_empty(),
            activation: activation.is_some(),
            invocation: b.invocation_for(id).is_some(),
            countdown: b.countdown_for(id).is_some(),
            has_faith: b.faith_for(id).is_some(),
            activation_cost: activation.map_or(0, |d| d.cost.clamp(0, 31) as u8),
            entry_tag,
            defender_reaction_risk,
            has_hand_listener,
            has_hand_boundary_listener,
            has_board_boundary_listener,
            boundary_turn_end_op,
            boundary_turn_start_op,
            direct_handoff_end,
            direct_handoff_start,
            attacks_per_turn,
            counts_fusion_names,
            has_board_listener_progress,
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
