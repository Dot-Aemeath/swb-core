//! Hand cards and publicly constrained uncertainty about their runtime properties.
use super::*;

/// One possible arrangement of the unknown cards after an exit whose
/// position was hidden. Pair numbers only express equality within a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandLink {
    Unpaired,
    Pair(u8),
    Shown(i64),
    /// Trailing destinations go with this arrangement of the hand.
    /// Indices refer to public deck operations, never hidden entity IDs.
    Returned(usize, Option<i64>),
    /// Public material sequence, and a possible previously shown card.
    Fused(i64, Option<i64>),
    Banished(Option<i64>),
}

impl HandLink {
    pub(crate) fn is_exit(&self) -> bool {
        matches!(self, Self::Returned(..) | Self::Banished(_) | Self::Fused(..))
    }

    pub(crate) fn split(row: &[Self]) -> (&[Self], &[Self]) {
        row.split_at(row.iter().position(Self::is_exit).unwrap_or(row.len()))
    }
}

/// Permanent effects inferred from a public grant. For a random grant
/// the opponent knows the alternatives but not the selected keyword.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PublicHandAbilities {
    pub added: RtMask,
    pub one_of: RtMask,
    pub last_words_removed: bool,
}

/// Bounds from private selections. Every publicly eligible card receives
/// the same opportunity, irrespective of the actual recipient.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct HandUncertainty {
    pub discount: u16,
    pub surcharge: u16,
    pub extra_boosts: u16,
}

/// Runtime that can be reconstructed from public events. A known card
/// name alone does not reveal a hand target, its buffs or its history.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PublicHandRuntime {
    pub modifier_ids: Vec<i64>,
    pub abilities: PublicHandAbilities,
    pub uncertainty: HandUncertainty,
    /// Public operations on the deck up to this draw. Only retained
    /// while the origin of this slot can still be tracked publicly.
    pub deck_step: Option<usize>,
    /// A filtered draw and a cost change bound to the same newly drawn
    /// card. This is the visible effect's source, never the draw result.
    pub tutor_source: Option<i64>,
    pub spellboost: i64,
    pub evolutions: i64,
    pub union_bonus: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HandCard {
    pub definition: Card,
    pub entity_id: i64,
    pub cost_modifiers: Vec<CostModifier>,
    pub stat_modifiers: Vec<StatModifier>,
    pub spellboost_count: i64,
    pub origin: CardOrigin,
    pub source_origin: Option<CardOrigin>,
    pub fused_material_ids: Vec<i64>,
    pub fusion_used_turn: Option<i64>,
    pub evolutions_while_in_hand: i64,
    pub union_burst_gauge_bonus: i64,
    pub permanent_keywords: RtMask,
    pub temporary_keywords: Vec<KeywordModifier>,
    pub removed_keywords: RtMask,
    /// Removed keywords lifted only by a timed grant (pack 9/10).
    pub restore_removed_keywords: RtMask,
    pub temporary_keyword_removals: Vec<KeywordRemovalModifier>,
    pub granted_last_words: Vec<Ops>,
    pub effect_destroy_immunity: bool,
    pub last_words_removed: bool,
    pub public_known: bool,
    pub public_runtime: Option<Arc<PublicHandRuntime>>,
    /// For a private card that did not come from the owner's own deck (copy,
    /// transform): what the owner's opponent knows about it (e.g. a copy of a
    /// random card from that opponent's hand or deck, or a text-named transform).
    /// `None` = nothing beyond the class pool.
    pub copy_source: Option<Arc<CopySource>>,
    /// Incremented by a transform. Together with `entity_id` it names one
    /// hand object, so an event that saw the old form cannot reach a
    /// replacement which happens to share its card ID.
    pub form: u64,
}

impl HandCard {
    /// Can this slot still be the given definition on shared evidence?
    /// A candidate set known only to the other player may guide that
    /// player's sampling, but must not change the recipient's visible tags.
    pub(crate) fn could_be(
        &self,
        owner: i64,
        tutors: &[PublicTutorConstraint],
        changes: &[DeckChange],
        card: Card,
    ) -> bool {
        if let Some(s) = self.copy_source.as_deref() {
            return s.candidate_owner.is_some()
                || s.candidates.is_empty()
                || s.candidates.iter().any(|c| c.card_id == card.card_id);
        }
        if let Some(step) = self.public_runtime.as_deref().and_then(|r| r.deck_step) {
            for op in changes.iter().take(step).rev() {
                match op {
                    DeckChange::Replace(ids) if !ids.contains(&card.card_id) => return false,
                    DeckChange::Replace(_) => break,
                    DeckChange::Insert { candidates, .. }
                        if candidates.is_empty() || candidates.contains(&card.card_id) =>
                    {
                        break
                    }
                    DeckChange::Transform { card_id, .. } if *card_id == card.card_id => break,
                    _ => {}
                }
            }
        }
        let source = self.public_runtime.as_deref().and_then(|r| r.tutor_source);
        let Some(source) = source.and_then(|cid| crate::bundle::bundle().card(cid)) else { return true };
        let token = source.public_token();
        let mut bound = tutors.iter().filter(|t| t.owner as i64 == owner && t.source_card == token).peekable();
        bound.peek().is_none() || bound.any(|t| t.matches_definition(card))
    }

    /// Returning a card from a public zone preserves its visible origin.
    /// Revealing a fusion subject or a face-down copy does not identify
    /// the original hand card, even if the resulting name is public.
    pub fn public_origin(&self) -> CardOrigin {
        if self.definition.is_token() {
            CardOrigin::Token
        } else if !self.origin.visible_to(self.source_origin, false) || !self.fused_material_ids.is_empty() {
            CardOrigin::Deck
        } else {
            self.origin
        }
    }

    pub fn public_cost_modifiers(&self) -> impl Iterator<Item = &CostModifier> {
        self.cost_modifiers
            .iter()
            .filter(|m| self.public_runtime.as_ref().is_some_and(|r| r.modifier_ids.contains(&m.modifier_id)))
    }

    pub fn public_stat_modifiers(&self) -> impl Iterator<Item = &StatModifier> {
        self.stat_modifiers
            .iter()
            .filter(|m| self.public_runtime.as_ref().is_some_and(|r| r.modifier_ids.contains(&m.modifier_id)))
    }

    pub fn public_runtime_mut(&mut self) -> &mut PublicHandRuntime {
        Arc::make_mut(self.public_runtime.get_or_insert_with(Default::default))
    }

    pub fn record_public_modifier(&mut self, id: i64) {
        if self.public_known || self.copy_source.is_some() {
            self.public_runtime_mut().modifier_ids.push(id);
        }
    }

    /// After a face-down transformation, playing the card reveals its new
    /// identity. It does not reveal which hand card was transformed.
    pub fn outgoing_origin(&self) -> CardOrigin {
        if self.origin == CardOrigin::Transformed && !self.public_known {
            CardOrigin::PrivateTransform
        } else {
            self.origin
        }
    }

    pub fn new(definition: Card, entity_id: i64) -> Self {
        HandCard {
            definition,
            entity_id,
            cost_modifiers: vec![],
            stat_modifiers: vec![],
            spellboost_count: 0,
            origin: CardOrigin::Deck,
            source_origin: None,
            fused_material_ids: vec![],
            fusion_used_turn: None,
            evolutions_while_in_hand: 0,
            union_burst_gauge_bonus: 0,
            permanent_keywords: 0,
            temporary_keywords: vec![],
            removed_keywords: 0,
            restore_removed_keywords: 0,
            temporary_keyword_removals: vec![],
            granted_last_words: vec![],
            effect_destroy_immunity: false,
            last_words_removed: false,
            public_known: false,
            public_runtime: None,
            copy_source: None,
            form: 0,
        }
    }
    #[inline]
    pub fn current_cost(&self) -> i64 {
        let base = if self.cost_modifiers.is_empty() {
            self.definition.cost
        } else {
            apply_cost_modifiers(self.definition.cost, &self.cost_modifiers)
        };
        let cost =
            if self.spellboost_count == 0 { base } else { base - self.spellboost_count * self.spellboost_cost_reduction() };
        cost.max(0)
    }
    pub fn cost(&self) -> i64 {
        self.current_cost()
    }
    /// These passives always follow the current definition. A transform
    /// cannot leave cached values from the old form behind.
    pub fn spellboost_cost_reduction(&self) -> i64 {
        self.definition.passive.sb_reduction
    }
    pub fn cannot_be_played(&self) -> bool {
        self.definition.passive.cannot_play
    }

    pub fn card_id(&self) -> i64 {
        self.definition.card_id
    }
    #[inline]
    pub fn attack(&self) -> Option<i64> {
        let a = self.definition.attack?;
        if self.stat_modifiers.is_empty() {
            return Some(a.max(0));
        }
        Some((a + self.stat_modifiers.iter().map(|m| m.attack_delta).sum::<i64>()).max(0))
    }
    #[inline]
    pub fn life(&self) -> Option<i64> {
        let l = self.definition.life?;
        if self.stat_modifiers.is_empty() {
            return Some(l.max(1));
        }
        Some((l + self.stat_modifiers.iter().map(|m| m.health_delta).sum::<i64>()).max(1))
    }
    pub fn union_burst_gauge(&self, turns_started: i64) -> i64 {
        turns_started + self.evolutions_while_in_hand + self.union_burst_gauge_bonus
    }
    fn temp_mask(&self) -> RtMask {
        self.temporary_keywords.iter().fold(0, |m, k| m | k.keyword.bit())
    }
    fn temp_removed_mask(&self) -> RtMask {
        self.temporary_keyword_removals.iter().fold(0, |m, k| m | k.keyword.bit())
    }
    /// Runtime-keyword part of `effective_keywords`.
    pub fn effective_rt(&self) -> RtMask {
        (self.definition.intrinsic_rt() | self.permanent_keywords | self.temp_mask())
            & !self.removed_keywords
            & !self.temp_removed_mask()
    }
    pub fn has_keyword(&self, keyword: &str) -> bool {
        let n = normalize_name(keyword);
        match Rt::from_str_opt(n) {
            Some(rt) => self.effective_rt() & rt.bit() != 0,
            None => self.definition.orig_kw.binary_search(&n).is_ok(),
        }
    }
    /// Sorted `effective_keywords`.
    pub fn effective_keywords(&self) -> Vec<&'static str> {
        let rt = self.effective_rt();
        let mut v: Vec<&'static str> =
            self.definition.orig_kw.iter().copied().filter(|k| Rt::from_str_opt(k).is_none()).collect();
        for k in Rt::ALL {
            if rt & k.bit() != 0 {
                v.push(k.as_str());
            }
        }
        v.sort();
        v
    }
    pub fn apply_spellboost(&mut self, amount: i64) {
        assert!(amount >= 0, "spellboost amount must be non-negative");
        self.spellboost_count += amount;
    }
    pub fn add_keyword(&mut self, canonical: Rt, lifetime: ModifierLifetime) {
        assert!(self.definition.is_follower, "Only follower cards can receive hand keywords");
        if lifetime == ModifierLifetime::PERMANENT {
            self.restore_removed_keywords &= !canonical.bit();
        } else if self.removed_keywords & canonical.bit() != 0 {
            self.restore_removed_keywords |= canonical.bit();
        }
        self.removed_keywords &= !canonical.bit();
        self.temporary_keyword_removals.retain(|m| m.keyword != canonical);
        if lifetime == ModifierLifetime::PERMANENT {
            self.permanent_keywords |= canonical.bit();
        } else {
            self.temporary_keywords.push(KeywordModifier { keyword: canonical, lifetime });
        }
    }
    pub fn remove_keyword(&mut self, canonical: Rt, lifetime: ModifierLifetime) {
        assert!(self.definition.is_follower, "Only follower cards can lose hand keywords");
        if lifetime == ModifierLifetime::PERMANENT {
            self.permanent_keywords &= !canonical.bit();
            self.temporary_keywords.retain(|m| m.keyword != canonical);
            self.removed_keywords |= canonical.bit();
        } else {
            self.temporary_keyword_removals.push(KeywordRemovalModifier {
                keyword: canonical,
                lifetime,
                restore_barrier_charge: false,
                restore_ambush: false,
            });
        }
    }
    pub fn expire_keywords(&mut self, duration: ModifierDuration, player_index: i64) {
        self.expire_keywords_in(&[duration], player_index);
    }
    pub(crate) fn expire_keywords_in(&mut self, durs: &[ModifierDuration], player_index: i64) {
        if !self.temporary_keywords.is_empty() {
            self.temporary_keywords.retain(|m| !m.lifetime.expires_in(durs, player_index));
        }
        if !self.temporary_keyword_removals.is_empty() {
            self.temporary_keyword_removals.retain(|m| !m.lifetime.expires_in(durs, player_index));
        }
        if self.restore_removed_keywords != 0 {
            let lapsed = self.restore_removed_keywords & !self.permanent_keywords & !self.temp_mask();
            self.removed_keywords |= lapsed;
            self.restore_removed_keywords &= !lapsed;
        }
    }
    pub fn expire_cost_modifiers(&mut self, duration: ModifierDuration, player_index: i64) {
        self.cost_modifiers.retain(|m| !(m.lifetime.expires_at(duration, player_index)));
    }
    pub fn add_stat_modifier(&mut self, m: StatModifier) {
        assert!(self.definition.is_follower, "Only follower cards can receive hand stat modifiers");
        self.stat_modifiers.push(m);
    }
    pub fn expire_stat_modifiers(&mut self, duration: ModifierDuration, player_index: i64) {
        self.stat_modifiers.retain(|m| !(m.lifetime.expires_at(duration, player_index)));
    }
}
