//! Exact hand copies and the visible evidence of private copies.
use super::*;

impl Engine {
    /// Exact runtime copy of a `HandCard` with fresh entity & modifier ids.
    /// Explicitly destructures `HandCard` so newly added fields cannot be silently omitted.
    ///
    /// Inferred, not live-verified: "复制卡牌" (exact copy) keeps the source's runtime
    /// (cost/stat modifiers, spellboost count, keywords), unlike "同名卡牌" which
    /// creates a base card. `fusion_used_turn` is kept as is: a copy across players
    /// only happens on the copier's turn while the source can only have fused on an
    /// earlier turn, so it can never equal the current turn either way.
    /// `expires_for_player` stays an absolute seat (expires at that seat's turn end).
    pub(in crate::engine) fn clone_hand_card_runtime(
        &mut self,
        src: &HandCard,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
        public_known: bool,
    ) -> HandCard {
        self.copy_hand_runtime(src, origin, source_origin, public_known, false)
    }

    pub(super) fn copy_hand_runtime(
        &mut self,
        src: &HandCard,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
        public_known: bool,
        from_leftmost: bool,
    ) -> HandCard {
        let HandCard {
            definition,
            entity_id: _,
            cost_modifiers,
            stat_modifiers,
            spellboost_count,
            origin: _,
            source_origin: _,
            fused_material_ids,
            fusion_used_turn,
            evolutions_while_in_hand,
            union_burst_gauge_bonus,
            permanent_keywords,
            temporary_keywords,
            removed_keywords,
            restore_removed_keywords,
            temporary_keyword_removals,
            granted_last_words,
            effect_destroy_immunity,
            last_words_removed,
            public_known: _,
            public_runtime: _,
            copy_source: _,
            form: _,
        } = src;
        let eid = self.state.allocate_entity_id();
        // Exact copies receive fresh modifier IDs. On a publicly known
        // source copy only the evidence attached to public changes.
        let private_slot = from_leftmost && !src.public_known;
        // An anonymous transform may be in any unassigned slot. Inheriting
        // that tag here would tell the viewer which position was chosen.
        let tracked = src.copy_source.as_deref().filter(|s| private_slot && !s.anonymous_slot);
        let visible = src.public_runtime.as_deref().filter(|_| {
            (public_known && src.public_known) || tracked.is_some() || (private_slot && src.copy_source.is_none())
        });
        let mut ids = Vec::new();
        let mut remap = |old| {
            let id = self.allocate_modifier_id();
            if visible.is_some_and(|r| r.modifier_ids.contains(&old)) {
                ids.push(id);
            }
            id
        };
        let new_cost_mods = cost_modifiers
            .iter()
            .map(|m| {
                let mut m = m.clone();
                m.modifier_id = remap(m.modifier_id);
                m
            })
            .collect();
        let new_stat_mods = stat_modifiers
            .iter()
            .map(|m| {
                let mut m = m.clone();
                m.modifier_id = remap(m.modifier_id);
                m
            })
            .collect();
        HandCard {
            definition,
            entity_id: eid,
            cost_modifiers: new_cost_mods,
            stat_modifiers: new_stat_mods,
            spellboost_count: *spellboost_count,
            origin,
            source_origin,
            fused_material_ids: fused_material_ids.clone(),
            fusion_used_turn: *fusion_used_turn,
            evolutions_while_in_hand: *evolutions_while_in_hand,
            union_burst_gauge_bonus: *union_burst_gauge_bonus,
            permanent_keywords: *permanent_keywords,
            temporary_keywords: temporary_keywords.clone(),
            removed_keywords: *removed_keywords,
            restore_removed_keywords: *restore_removed_keywords,
            temporary_keyword_removals: temporary_keyword_removals.clone(),
            granted_last_words: granted_last_words.clone(),
            effect_destroy_immunity: *effect_destroy_immunity,
            last_words_removed: *last_words_removed,
            public_known,
            form: 0,
            public_runtime: visible.map(|r| {
                std::sync::Arc::new(PublicHandRuntime {
                    modifier_ids: ids,
                    spellboost: r.spellboost,
                    evolutions: r.evolutions,
                    union_bonus: r.union_bonus,
                    abilities: r.abilities,
                    uncertainty: r.uncertainty,
                    tutor_source: None,
                    deck_step: None,
                })
            }),
            copy_source: private_slot.then(|| {
                std::sync::Arc::new(CopySource {
                    selection: CopySelection::Slot(src.entity_id),
                    candidates: tracked.map_or_else(Vec::new, |s| s.candidates.clone()),
                    candidate_owner: tracked.and_then(|s| s.candidate_owner),
                    candidate_runtime: tracked.map_or_else(Vec::new, |s| s.candidate_runtime.clone()),
                    candidate_exits: vec![], // Slot draws are linked to their source draw.
                    folded_discount: None,
                    exact_enemy_copy: tracked.is_some_and(|s| s.exact_enemy_copy),
                    anonymous_slot: false,
                    anonymous_width: None,
                    known_before: Vec::new(),
                    modifier_floor: self.next_modifier_id,
                    public_boosts: tracked.map_or(0, |s| s.public_boosts),
                    evolutions_base: tracked.map_or(*evolutions_while_in_hand, |s| s.evolutions_base),
                })
            }),
        }
    }

    /// Marks hand card `hi` of `pi` as a private copy/transform whose identity the
    /// opponent knows to be one of `candidates`. Call after the source's runtime
    /// is on the slot and before the effect's own public modifiers.
    pub fn mark_private_copy(&mut self, pi: i64, hi: usize, candidates: Vec<Card>) {
        self.mark_private_copy_from(pi, hi, candidates, None);
    }

    pub(super) fn mark_private_copy_from(
        &mut self,
        pi: i64,
        hi: usize,
        candidates: Vec<Card>,
        candidate_owner: Option<i64>,
    ) {
        self.mark_copy_selection(pi, hi, candidates, candidate_owner, CopySelection::Independent);
    }

    pub(super) fn mark_copy_selection(
        &mut self,
        pi: i64,
        hi: usize,
        candidates: Vec<Card>,
        candidate_owner: Option<i64>,
        selection: CopySelection,
    ) {
        let modifier_floor = self.next_modifier_id;
        let hc = &mut self.pm(pi).hand[hi];
        hc.public_known = false;
        hc.public_runtime = None;
        // A base copy from public history can still have been added face
        // down. Revealing its name on play does not identify the copy.
        if matches!(hc.origin, CardOrigin::Generated | CardOrigin::Token) && hc.source_origin.is_none() {
            hc.source_origin = Some(CardOrigin::Unknown);
        }
        hc.copy_source = Some(std::sync::Arc::new(CopySource {
            selection,
            candidates,
            candidate_owner,
            candidate_runtime: vec![],
            candidate_exits: vec![],
            folded_discount: None,
            exact_enemy_copy: false,
            anonymous_slot: hc.copy_source.as_ref().is_some_and(|s| s.anonymous_slot),
            anonymous_width: hc.copy_source.as_ref().and_then(|s| s.anonymous_width),
            known_before: hc.copy_source.as_ref().map(|s| s.known_before.clone()).unwrap_or_default(),
            modifier_floor,
            public_boosts: 0,
            evolutions_base: hc.evolutions_while_in_hand,
        }));
    }

    /// The deck owner knows which physical copies remained in the deck,
    /// never their secret draw order or the result of the opponent's draw.
    pub(super) fn deck_copy_candidates(&self, owner: i64) -> (Vec<Card>, Vec<CopyRuntime>) {
        let mut entries: Vec<_> = self.p(owner).deck.iter().collect();
        entries.sort_unstable_by(|a, b| a.public_cmp(b, owner));
        let states = if entries.iter().any(|e| e.mods.is_some()) {
            CopyRuntime::compact(
                entries
                    .iter()
                    .map(|e| {
                        let mut r =
                            CopyRuntime { mods: e.mods.as_deref().cloned().unwrap_or_default(), ..Default::default() };
                        r.clear_ids();
                        r
                    })
                    .collect(),
            )
        } else {
            Vec::new()
        };
        (entries.into_iter().map(|e| e.card).collect(), states)
    }
}
