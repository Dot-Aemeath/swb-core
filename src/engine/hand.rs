//! Move card definitions and runtime modifiers across the hand boundary.
use super::*;
use crate::kw::Rt;

impl Engine {
    pub fn make_hand_card(
        def: Card,
        entity_id: i64,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
        fused: &[i64],
    ) -> HandCard {
        let mut c = HandCard::new(def, entity_id);
        c.origin = origin;
        c.source_origin = source_origin;
        c.fused_material_ids = fused.to_vec();
        c
    }

    /// `_append_hand_card`; returns the new hand card's entity id.
    pub fn append_hand_card(
        &mut self,
        pi: i64,
        entry: DeckEntry,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
    ) -> i64 {
        self.append_hand_card_fused(pi, entry, origin, source_origin, &[])
    }

    pub(in crate::engine) fn append_hand_card_fused(
        &mut self,
        pi: i64,
        entry: DeckEntry,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
        fused: &[i64],
    ) -> i64 {
        let card = self.hand_from_deck_entry(entry, origin, source_origin, fused);
        let eid = card.entity_id;
        self.pm(pi).hand.push(card);
        eid
    }

    pub(super) fn hand_from_deck_entry(
        &mut self,
        entry: DeckEntry,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
        fused: &[i64],
    ) -> HandCard {
        let eid = self.state.allocate_entity_id();
        let mut c = Self::make_hand_card(entry.card, eid, origin, source_origin, fused);
        if let Some(m) = entry.mods {
            c.cost_modifiers.extend(m.cost_modifiers);
            c.stat_modifiers.extend(m.stat_modifiers);
            c.spellboost_count += m.spellboost_count;
        }
        c
    }

    /// Copy `DeckMods` (cost/stat modifiers with fresh ids + spellboost count) onto a hand card.
    pub(in crate::engine) fn apply_deck_mods_to_hand(&mut self, pi: i64, hi: usize, mods: &DeckMods) {
        let cost_mods: Vec<CostModifier> = mods
            .cost_modifiers
            .iter()
            .map(|c| {
                let mut c = c.clone();
                c.modifier_id = self.allocate_modifier_id();
                c
            })
            .collect();
        let stat_mods: Vec<StatModifier> = mods
            .stat_modifiers
            .iter()
            .map(|s| {
                let mut s = s.clone();
                s.modifier_id = self.allocate_modifier_id();
                s
            })
            .collect();
        let hc = &mut self.pm(pi).hand[hi];
        hc.cost_modifiers.extend(cost_mods);
        hc.stat_modifiers.extend(stat_mods);
        hc.spellboost_count += mods.spellboost_count;
    }

    pub(in crate::engine) fn apply_hand_card_runtime_to_unit(&mut self, hc: &HandCard, uid: i64) -> RuleResult {
        let u = self.find_unit_mut(uid)?;
        for &rt in Rt::ALL {
            if hc.permanent_keywords & rt.bit() != 0 {
                u.add_keyword(rt, ModifierLifetime::PERMANENT);
            }
        }
        for m in &hc.temporary_keywords {
            u.add_keyword(m.keyword, m.lifetime);
        }
        for &rt in Rt::ALL {
            if hc.removed_keywords & rt.bit() != 0 {
                u.remove_keyword(rt, ModifierLifetime::PERMANENT);
            }
        }
        for m in &hc.temporary_keyword_removals {
            u.remove_keyword(m.keyword, m.lifetime);
        }
        u.restore_removed_keywords |= hc.restore_removed_keywords;
        u.granted_last_words = hc.granted_last_words.clone();
        u.effect_destroy_immunity = hc.effect_destroy_immunity;
        if hc.last_words_removed {
            u.last_words_removed = true;
        }
        Ok(())
    }
}
