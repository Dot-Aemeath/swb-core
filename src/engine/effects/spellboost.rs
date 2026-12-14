//! Public hand evidence and spellboost recipients.
use super::*;

impl Engine {
    pub(super) fn prepare_hand_evidence(&mut self, fid: u64, op: &Op) -> RuleResult {
        if op.kind == EffectKind::SpellboostHand {
            self.retire_uncertain_boost_targets(
                self.fr(fid)?.controller,
                op.target == TargetKind::AllOwnHand && op.hand_filter.is_none(),
            );
        }
        if op.kind == EffectKind::Transform && matches!(op.target, TargetKind::AllOwnHand | TargetKind::RandomOwnHand) {
            // A filter on private cards need not match at all. Retire
            // possible targets even if the actual hand has no match.
            let controller = self.fr(fid)?.controller;
            self.retire_cost_thresholds(controller, op.hand_filter.as_ref());
            self.clear_tutor_evidence(controller);
            for h in &mut self.pm(controller).hand {
                if !h.public_known {
                    h.copy_source = None;
                    h.public_runtime = None;
                }
            }
        }
        Ok(())
    }

    /// Hidden inherited boosts can make a copy transform on any later
    /// spellboost. If its identity was ambiguous, relax this prior before
    /// checking the actual recipient or threshold, even on a missed boost.
    fn retire_uncertain_boost_targets(&mut self, pi: i64, public: bool) {
        // The bundle is process-wide. Resolve the possible transforming
        // definitions once, without consulting any real face-down card.
        static TRANSFORMS: std::sync::OnceLock<Vec<Card>> = std::sync::OnceLock::new();
        let transforms = TRANSFORMS.get_or_init(|| {
            rb().cards
                .iter()
                .filter(|c| {
                    c.listens_to(EventType::Spellboosted)
                        && rb().listeners_for(c.card_id).iter().any(|l| {
                            l.event == EventType::Spellboosted
                                && l.operations.iter().any(|op| op.kind == EffectKind::Transform)
                        })
                })
                .collect()
        });
        let p = &mut self.state.players[pi as usize];
        for h in &mut p.hand {
            // A public boost can be applied separately to every exact
            // candidate. Never test the hidden list to decide visibility.
            if public && h.copy_source.as_deref().is_some_and(|s| s.candidate_owner.is_some()) {
                continue;
            }
            if !h.public_known
                && (h.copy_source.is_some() || h.public_runtime.is_some())
                && transforms.iter().any(|&c| h.could_be(pi, &self.public_tutors, &p.deck_changes, c))
            {
                h.copy_source = None;
                h.public_runtime = None;
            }
        }
    }

    pub(in crate::engine) fn try_spellboost_hand(&mut self) -> RuleResult {
        if self.state.pending_choice().is_some() || self.terminated() {
            return Ok(());
        }
        let Some((source, amount)) = self.resolution.take_boost() else { return Ok(()) };
        let pi = source.player;
        self.retire_uncertain_boost_targets(pi, true);
        let n = self.p(pi).hand.len();
        for i in 0..n {
            self.spellboost_hand_card(pi, i, amount, source.card, source.entity, true)?;
        }
        Ok(())
    }

    pub(in crate::engine) fn spellboost_hand_card(
        &mut self,
        pi: i64,
        i: usize,
        mut amount: i64,
        scid: i64,
        seid: Option<i64>,
        public: bool,
    ) -> RuleResult {
        // The identity of a private copy cannot decide which public boost
        // opportunities the other player sees.
        if public && amount > 0 {
            let h = &self.p(pi).hand[i];
            if h.public_known && h.public_runtime.as_ref().is_some_and(|r| r.uncertainty.extra_boosts != 0) {
                self.retire_boost_thresholds(pi, Some(h.entity_id), amount);
            }
            super::copy_boosts::record_copy_boost(&mut self.pm(pi).hand[i], amount);
        }
        while amount > 0 {
            let c = &mut self.pm(pi).hand[i];
            // The recipient may have transformed on the preceding boost.
            if !c.definition.has_ability(crate::kw::AbilityKeyword::Spellboost) {
                break;
            }
            // A listener can transform this very card at a threshold. Resolve
            // each such boost before the next boost or a change of zone.
            let listens = c.definition.listens_to(EventType::Spellboosted);
            let step = if listens { 1 } else { amount };
            c.apply_spellboost(step);
            if public && c.public_known {
                c.public_runtime_mut().spellboost += step;
            }
            amount -= step;
            let (eid, cid, cnt) = (c.entity_id, c.card_id(), c.spellboost_count);
            let mut ev = GameEvent::new(EventType::Spellboosted, pi);
            ev.source_id = Some(eid);
            ev.amount = step;
            ev.metadata = crate::dict! {
                "card_id" => cid,
                "spellboost_count" => cnt,
                "source_card_id" => scid,
                "source_entity_id" => seid,
            };
            if listens && public {
                ev.metadata.set("public_boost", true);
            }
            self.emit(ev);
            if listens {
                self.resolve_event_queue()?;
            }
        }
        Ok(())
    }
}
