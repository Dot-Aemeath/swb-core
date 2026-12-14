//! Publicly inferable source states for an exact face-down copy.
//! One row per physical candidate, with no source ids or private ancestry.
use super::*;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CopyRuntime {
    pub mods: DeckMods,
    pub gauge_bonus: i64,
    pub uncertain_cost: bool,
    pub added: RtMask,
    pub removed: RtMask,
    pub last_words_removed: bool,
    pub effect_destroy_immunity: bool,
    pub granted_last_words: Vec<Ops>,
    pub fusion_used_turn: Option<i64>,
    /// (different owner than the source, consumption sequence). Reference
    /// the same sacrifice even if the original card subsequently leaves.
    pub material_refs: Vec<(bool, i64)>,
    /// A public boost can transform one possible source but not another.
    pub replacement: Option<Card>,
}

impl CopyRuntime {
    pub(crate) fn from_hand(h: &HandCard, turn: i64) -> Self {
        let mut state = Self {
            mods: DeckMods {
                cost_modifiers: h.cost_modifiers.clone(),
                stat_modifiers: h.stat_modifiers.clone(),
                spellboost_count: h.spellboost_count,
            },
            gauge_bonus: h.evolutions_while_in_hand + h.union_burst_gauge_bonus,
            uncertain_cost: false,
            added: h.permanent_keywords,
            removed: h.removed_keywords,
            last_words_removed: h.last_words_removed,
            effect_destroy_immunity: h.effect_destroy_immunity,
            granted_last_words: h.granted_last_words.clone(),
            fusion_used_turn: h.fusion_used_turn.filter(|&t| t == turn),
            material_refs: Vec::new(),
            replacement: None,
        };
        state.clear_ids();
        state
    }

    /// Modifiers on the actual copy have new ids. Their allocation order
    /// carries no information about which candidate was copied.
    pub(crate) fn clear_ids(&mut self) {
        for m in &mut self.mods.cost_modifiers {
            m.modifier_id = 0;
        }
        for m in &mut self.mods.stat_modifiers {
            m.modifier_id = 0;
        }
    }

    pub(crate) fn compact(mut states: Vec<Self>) -> Vec<Self> {
        if states.iter().all(|r| *r == Self::default()) {
            states.clear();
        }
        states
    }
}

impl CopyRuntime {
    /// Apply a candidate's inherited state before the recipient's own
    /// modifiers. Used when constructing a specific hypothetical hand.
    pub fn apply_to(self, h: &mut HandCard) {
        // These effects predate grants on the copy itself (including
        // a set cost followed by the recipient's discount).
        h.cost_modifiers.splice(..0, self.mods.cost_modifiers);
        h.stat_modifiers.splice(..0, self.mods.stat_modifiers);
        h.spellboost_count += self.mods.spellboost_count;
        h.union_burst_gauge_bonus += self.gauge_bonus;
        h.permanent_keywords |= self.added;
        h.removed_keywords |= self.removed;
        h.last_words_removed |= self.last_words_removed;
        h.effect_destroy_immunity |= self.effect_destroy_immunity;
        h.granted_last_words.splice(..0, self.granted_last_words);
        h.fusion_used_turn = self.fusion_used_turn;
    }
}

impl CopySource {
    /// Find distinct physical candidates for prior public exits. A
    /// discarded name can fit several prices. Prefer the seeded order and
    /// allow a later paid play to displace an earlier ambiguous assignment.
    pub(crate) fn reserve_exits(order: &mut Vec<usize>, exits: &[Vec<usize>]) -> bool {
        if exits.is_empty() {
            return true;
        }
        if exits.len() > order.len() || exits.len() > crate::state::MAX_HAND {
            return false;
        }
        fn place(
            k: usize,
            exits: &[Vec<usize>],
            order: &[usize],
            assigned: &mut [Option<usize>],
            seen: &mut [bool],
        ) -> bool {
            for &pos in order {
                if seen[pos] || !exits[k].contains(&pos) {
                    continue;
                }
                seen[pos] = true;
                if assigned[pos].is_none_or(|prev| place(prev, exits, order, assigned, seen)) {
                    assigned[pos] = Some(k);
                    return true;
                }
            }
            false
        }
        let mut assigned = vec![None; order.len()];
        for k in 0..exits.len() {
            if !place(k, exits, order, &mut assigned, &mut vec![false; order.len()]) {
                return false;
            }
        }
        order.retain(|&i| assigned[i].is_none());
        true
    }

    pub(crate) fn valid_exits(width: usize, exits: &[Vec<usize>]) -> bool {
        exits.is_empty()
            || exits.iter().all(|v| !v.is_empty() && v.iter().all(|&i| i < width) && v.windows(2).all(|p| p[0] < p[1]))
                && Self::reserve_exits(&mut (0..width).collect(), exits)
    }

    /// A material retains the possible resulting names, not the hand
    /// modifiers or references of the card that was sacrificed.
    pub(crate) fn as_material(mut source: Arc<Self>) -> Arc<Self> {
        if source.exact_enemy_copy || !source.candidate_runtime.is_empty() {
            let s = Arc::make_mut(&mut source);
            for (c, r) in s.candidates.iter_mut().zip(&s.candidate_runtime) {
                *c = r.replacement.unwrap_or(*c);
            }
            s.candidate_runtime.clear();
            s.folded_discount = None;
            s.exact_enemy_copy = false;
        }
        source
    }

    pub(crate) fn exit_candidates(&self, revealed: Card, paid: Option<i64>, h: &HandCard) -> Vec<usize> {
        let mut named = Vec::new();
        let mut priced = Vec::new();
        for (i, &card) in self.candidates.iter().enumerate() {
            let state = self.candidate_runtime.get(i);
            if state.and_then(|r| r.replacement).unwrap_or(card) != revealed {
                continue;
            }
            named.push(i);
            if let (Some(r), Some(paid)) = (state, paid) {
                let mods: Vec<_> = r.mods.cost_modifiers.iter().chain(h.public_cost_modifiers()).cloned().collect();
                let cost =
                    apply_cost_modifiers(revealed.cost, &mods) - r.mods.spellboost_count * revealed.passive.sb_reduction;
                if r.uncertain_cost || cost.max(0) == paid {
                    priced.push(i);
                }
            }
        }
        if !priced.is_empty() {
            let mut exits = self.candidate_exits.clone();
            exits.push(priced.clone());
            if Self::valid_exits(self.candidates.len(), &exits) {
                return priced;
            }
        }
        named
    }

    pub(crate) fn expire_candidates(&mut self, durations: &[ModifierDuration], pi: i64) {
        for r in &mut self.candidate_runtime {
            r.mods.cost_modifiers.retain(|m| !m.lifetime.expires_in(durations, pi));
            r.mods.stat_modifiers.retain(|m| !m.lifetime.expires_in(durations, pi));
        }
        if self.candidate_runtime.iter().all(|r| *r == CopyRuntime::default()) {
            self.candidate_runtime.clear();
        }
    }
}
