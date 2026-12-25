//! Transform a card in the hand while preserving its identity.
use super::*;
use crate::dict;
use crate::eval::hand_filter_matches_card;
use crate::val::Val;

impl Engine {
    /// `_transform_hand_card`; returns the HAND_CARD_TRANSFORMED event.
    pub fn transform_hand_card(
        &mut self,
        pi: i64,
        hand_index: usize,
        replacement: Card,
        preserve_fused: bool,
    ) -> GameEvent {
        self.transform_hand_card_visible(pi, hand_index, replacement, preserve_fused, true)
    }

    /// A private selection can hit an earlier public addition or return.
    /// Forget the *same* set of positions regardless of the choice, while
    /// remembering their old names for a sample where they survive.
    pub(super) fn transform_chosen_hand_card(
        &mut self,
        pi: i64,
        hi: usize,
        replacement: Card,
        effect: &OpRef,
    ) -> GameEvent {
        // A hit on a private spell cannot selectively erase a known
        // follower or the interval that obscures its position.
        if effect.target == TargetKind::RandomOwnHand
            && !self.p(pi).hand.iter().any(|h| {
                h.public_known && effect.hand_filter.as_ref().is_none_or(|f| hand_filter_matches_card(f, h.definition))
            })
        {
            return self.transform_hand_card_visible(pi, hi, replacement, false, false);
        }
        self.pm(pi).retire_hand_span();
        let mut width = 0;
        let mut known = Vec::new();
        for (slot, h) in self.p(pi).hand.iter().enumerate() {
            if h.public_known {
                if effect.hand_filter.as_ref().is_some_and(|f| !hand_filter_matches_card(f, h.definition)) {
                    continue;
                }
                known.push((slot, width, h.card_id()));
            }
            width += 1;
        }
        // A random effect filtered on unknown hand contents need not have
        // found a target at all. A known eligible spell proves one exists.
        let visible = effect.target != TargetKind::RandomOwnHand || !known.is_empty();
        if width <= 1 || known.is_empty() {
            return self.transform_hand_card_visible(pi, hi, replacement, false, visible);
        }
        let hand = &mut self.pm(pi).hand;
        for &(slot, _, _) in &known {
            let h = &mut hand[slot];
            h.public_known = false;
            h.public_runtime = None;
        }
        let ev = self.transform_hand_card_visible(pi, hi, replacement, false, true);
        if let Some(src) = &mut self.pm(pi).hand[hi].copy_source {
            std::sync::Arc::make_mut(src).known_before = known.into_iter().map(|(_, rank, id)| (rank, id)).collect();
        }
        ev
    }

    pub(super) fn transform_hand_card_visible(
        &mut self,
        pi: i64,
        hand_index: usize,
        replacement: Card,
        preserve_fused: bool,
        visible: bool,
    ) -> GameEvent {
        let modifier_floor = self.next_modifier_id;
        let anonymous_slot = !self.p(pi).hand[hand_index].public_known;
        let anonymous_width = anonymous_slot.then(|| self.p(pi).hand.iter().filter(|h| !h.public_known).count());
        if visible && anonymous_slot {
            self.obscure_hand_exit(pi, hand_index, false);
        }
        let c = &mut self.state.players[pi as usize].hand[hand_index];
        let old = c.definition;
        let previous_origin = c.source_origin.unwrap_or(c.origin);
        let fused: Vec<i64> = if preserve_fused { c.fused_material_ids.clone() } else { vec![] };
        c.definition = replacement;
        c.form += 1;
        c.cost_modifiers.clear();
        c.stat_modifiers.clear();
        c.permanent_keywords = 0;
        c.temporary_keywords.clear();
        c.removed_keywords = 0;
        c.restore_removed_keywords = 0;
        c.temporary_keyword_removals.clear();
        c.granted_last_words.clear();
        c.effect_destroy_immunity = false;
        c.last_words_removed = false;
        c.spellboost_count = 0;
        c.origin = CardOrigin::Transformed;
        c.source_origin = Some(previous_origin);
        c.fused_material_ids = fused.clone();
        c.fusion_used_turn = None;
        c.evolutions_while_in_hand = 0;
        c.union_burst_gauge_bonus = 0;
        c.public_known = false;
        c.public_runtime = None;
        // The opponent reads the result off the transforming card's text; random
        // transforms (`execute_transform_hand_from_random_enemy_deck`) override this.
        c.copy_source = visible.then(|| {
            std::sync::Arc::new(CopySource {
                selection: CopySelection::Independent,
                candidates: vec![replacement],
                candidate_owner: None,
                candidate_runtime: vec![],
                candidate_exits: vec![],
                folded_discount: None,
                exact_enemy_copy: false,
                anonymous_slot,
                anonymous_width,
                known_before: Vec::new(),
                modifier_floor,
                public_boosts: 0,
                evolutions_base: 0,
            })
        });
        let mut ev = GameEvent::new(EventType::HandCardTransformed, pi);
        ev.source_id = Some(c.entity_id);
        ev.metadata = dict! {
            "from_card_id" => old.card_id,
            "to_card_id" => replacement.card_id,
            "fused_material_ids" => Val::ints(&fused),
        };
        ev
    }
}
