//! A follower enters before its Fanfare. The two captured events are
//! delivered after the entire Fanfare, including nested choices.
use super::*;

impl Engine {
    pub(in crate::engine) fn fanfare_operations(&self, uid: i64) -> RuleResult<Ops> {
        let def = self.find_board_entity(Some(uid))?.definition();
        let explicit = def.operations(Trigger::Fanfare);
        if !explicit.is_empty() {
            return Ok(explicit.clone());
        }
        let mut ops = vec![];
        for (kind, amount, secondary) in &def.fanfare_effects {
            let mk = |k: EffectKind, t: TargetKind| {
                let mut o = Op::new(k, t);
                o.amount = *amount;
                o
            };
            let op = match &**kind {
                "draw" => Some(mk(EffectKind::Draw, TargetKind::OwnLeader)),
                "heal_leader" => Some(mk(EffectKind::HealLeader, TargetKind::OwnLeader)),
                "damage_enemy_leader" => Some(mk(EffectKind::DamageLeader, TargetKind::EnemyLeader)),
                "damage_own_leader" => Some(mk(EffectKind::DamageLeader, TargetKind::OwnLeader)),
                "restore_mana" => Some(mk(EffectKind::RestoreMana, TargetKind::OwnLeader)),
                "buff_self" => {
                    let mut o = mk(EffectKind::BuffUnit, TargetKind::SelfTarget);
                    o.secondary_amount = *secondary;
                    Some(o)
                }
                _ => None,
            };
            if let Some(o) = op {
                ops.push(OpRef::new(o));
            }
        }
        Ok(Ops::from(ops))
    }

    pub(super) fn play_follower(&mut self, play: Play) -> RuleResult {
        let cp = self.current_player();
        let card = play.plan.form.card;
        let hand = &play.hand;
        // Rally during this Fanfare excludes this follower and any copies
        // created by earlier operations in the same Fanfare.
        let rally = self.p(cp).cooperation;
        let Some(uid) = self.summon_follower_to_board(
            cp,
            card,
            "play",
            FollowerEntry {
                source_origin: play.source_origin,
                fused_material_ids: &hand.fused_material_ids,
                ..FollowerEntry::from(play.origin)
            },
        ) else {
            return Err(EngineError::invariant("Board is full"));
        };
        for m in &hand.stat_modifiers {
            self.find_unit_mut(uid)?.add_stat_modifier(m.clone());
        }
        self.apply_hand_card_runtime_to_unit(hand, uid)?;
        let snap = Val::Board(ObjRef::of_unit(self.find_unit(uid)?));
        let played = self.capture_play(play.plan, uid, snap.clone());
        let u = self.find_unit(uid)?;
        let origin = u.origin;
        let token = u.definition.is_token() || origin == CardOrigin::Token;
        let mut ev = GameEvent::new(EventType::FollowerSummoned, cp);
        ev.source_id = Some(uid);
        ev.metadata = dict! {
            "source" => snap.clone(),
            "card_id" => card.card_id,
            "origin" => origin.as_str(),
            "derived" => origin.is_derived(),
            "token" => token,
            "via" => "play",
            "mode_id" => Val::Str(play.plan.form.mode_id()),
        };
        let summoned = self.capture_event(ev);
        let base = if play.suppress_fanfare { empty_ops() } else { self.fanfare_operations(uid)? };
        play.burst.emit(self, card, uid, snap);
        let enhanced = play.plan.form.mode;
        let has_base =
            !base.is_empty() && !play.burst.replaces_base && !enhanced.is_some_and(|m| m.replace_base_operations);
        let mut ops = play.resolved_ops(base);
        if play.auto_evolve {
            let mut parts = ops.to_vec();
            parts.push(OpRef::new(Op::new(EffectKind::EvolveUnit, TargetKind::SelfTarget)));
            ops = Ops::from(parts);
        }
        if ops.is_empty() {
            self.state.event_queue.extend([played, summoned]);
            self.resolve_event_queue()?;
            return Ok(());
        }
        let has_burst = !play.burst.operations.is_empty();
        let label = if enhanced.is_some_and(|m| !m.operations.is_empty()) {
            if has_base || has_burst {
                "入场曲/强化"
            } else {
                "强化"
            }
        } else if has_burst {
            "入场曲/奥义"
        } else {
            "入场曲"
        };
        let frame = self.queue_effects(
            card,
            Some(uid),
            ops,
            cp,
            label,
            StartOpts {
                source_spellboost_count: hand.spellboost_count,
                source_cost: Some(play.plan.hand_cost),
                deferred_events: vec![played, summoned],
                ..Default::default()
            },
        )?;
        self.state.effect_stack[frame].rally_override = Some(rally);
        self.continue_effects()?;
        Ok(())
    }
}
