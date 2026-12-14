//! Spells and Accelerate share the spellboost boundary and hand origin.
use super::*;

impl Engine {
    pub(super) fn play_spell(&mut self, play: Play) -> RuleResult {
        let cp = self.current_player();
        let card = play.plan.form.card;
        let hand = &play.hand;
        let eid = hand.entity_id;
        let materials = self.fusion_material_records(cp, &hand.fused_material_ids)?;
        let played = self.capture_play(play.plan, eid, Val::Card(card));
        // Verified on V22/V23. The hand receives the play boost before
        // spell text. Play listeners wait until all that text finishes.
        self.request_boost(cp, 1, card.card_id, Some(eid))?;

        let mut opts = StartOpts {
            move_source_to_graveyard: true,
            hand_source_entity_id: Some(eid),
            fusion_materials: Some(materials),
            deferred_events: vec![played],
            ..Default::default()
        };
        let (ops, label) = match play.plan.form.mode {
            Some(m) if m.is_accelerate() => (m.operations.clone(), "激奏"),
            _ => {
                opts.source_spellboost_count = hand.spellboost_count;
                opts.source_cost = Some(play.plan.hand_cost);
                play.burst.emit(self, card, eid, Val::Card(card));
                (play.resolved_ops(card.operations(Trigger::Play).clone()), play.entry_label(true))
            }
        };
        let fi = self.queue_effects(card, None, ops, cp, label, opts)?;
        let frame = &mut self.state.effect_stack[fi];
        frame.hand_source_origin = Some(play.origin);
        frame.hand_source_origin_parent = play.source_origin;
        self.continue_effects()?;
        Ok(())
    }
}
