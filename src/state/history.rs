//! Append-only history and publicly visible constraints on draws and banishes.
use super::*;

/// Copy-on-write list for append-mostly match history: cloning a state shares
/// it; the first mutation after a clone copies it once.
pub type Hist<T> = std::sync::Arc<Vec<T>>;

/// One publicly visible card event for observations and replay checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PubCard {
    pub owner: u8,
    /// 1 played, 2 discarded, 3 token added to hand, 4 returned to hand,
    /// 5 banished from the board.
    pub kind: u8,
    pub turn: u8,
    /// Dense bundle index + 1.
    pub card: u16,
}

/// Public set-level record of a filtered deck draw (`DrawFiltered`) whose
/// predicate is still supported after public reveals and hand exits.
/// Purely derived from public events; never references hidden hand slots.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize)]
pub struct PublicTutorConstraint {
    pub owner: u8,
    /// Public deck events preceding the search, independent of hand slots.
    pub deck_step: usize,
    /// Draws from one effect that requires distinct card names. Scoped to
    /// the owner and independent of the actual drawn definitions or slots.
    pub distinct_group: Option<usize>,
    /// Source card token in v4 vocab (`bundle_index + 2`, or 0 if unknown).
    pub source_card: u16,
    /// Bit 0 follower, bit 1 spell, bit 2 amulet, bit 3 any/unconstrained.
    pub card_type_mask: u8,
    /// Class filter (`0..=7`), or `255` = none.
    pub class_id: u8,
    /// Minimum cost constraint (`255` = none).
    pub cost_min: u8,
    /// Maximum cost constraint (`255` = none).
    pub cost_max: u8,
    /// Exact cost set bitmask for `costs` list (bits 0..=15 for costs 0..=15; 0 = none).
    pub costs_mask: u16,
    /// Minimum life constraint (`255` = none).
    pub life_min: u8,
    /// Maximum life constraint (`255` = none).
    pub life_max: u8,
    /// Bit 0 active, bit 1 tribe filter, bit 2 keyword filter, bit 3 exact card_id,
    /// bit 4 card_ids/card_name filter, bit 5 base_cost_only, bit 6 costs_list, bit 7 life filter.
    pub flags: u8,
    /// Exact card token in v4 vocab (`bundle_index + 2`) if filtered by `card_id`, else 0.
    pub exact_card: u16,
    /// Exact candidate card tokens from `card_ids` (if non-empty).
    pub card_id_tokens: Vec<u16>,
    /// Exact card name filter if set.
    pub card_name: Option<Str>,
    /// Tribe ID filter if set, else -1.
    pub tribe_id: i16,
    /// Tribe name filter if set.
    pub tribe_name: Option<Str>,
    /// Keyword filter if set.
    pub keyword: Option<Str>,
    /// Whether deck cost filter applies strictly to printed base cost.
    pub base_cost: bool,
}

impl PublicTutorConstraint {
    /// A hypothetical deck entry has a concrete cost and life at draw
    /// time. No hand cost modifier has been applied yet.
    pub fn matches_deck_entry(&self, entry: &DeckEntry) -> bool {
        if !self.matches_definition(entry.card) {
            return false;
        }
        if self.life_min != 255 || self.life_max != 255 {
            let Some(life) = entry.life() else { return false };
            if self.life_min != 255 && life < self.life_min as i64 || self.life_max != 255 && life > self.life_max as i64 {
                return false;
            }
        }
        let cost = if self.base_cost { entry.card.cost } else { entry.cost() };
        (self.costs_mask == 0 || (0..16).contains(&cost) && self.costs_mask & (1u16 << cost) != 0)
            && (self.cost_min == 255 || cost >= self.cost_min as i64)
            && (self.cost_max == 255 || cost <= self.cost_max as i64)
    }

    // Cost and life can change in the deck. Only rule out a hidden
    // identity using attributes that cannot have been modified there.
    pub(crate) fn matches_definition(&self, card: Card) -> bool {
        let type_ok = (self.card_type_mask & 0x08) != 0
            || (card.is_follower && (self.card_type_mask & 0x01) != 0)
            || (card.is_spell && (self.card_type_mask & 0x02) != 0)
            || (card.is_amulet && (self.card_type_mask & 0x04) != 0);
        if !type_ok {
            return false;
        }
        if self.class_id != 255 && card.class_id != self.class_id as i64 {
            return false;
        }
        let tok = card.public_token();
        if self.exact_card != 0 && tok != self.exact_card {
            return false;
        }
        if !self.card_id_tokens.is_empty() && !self.card_id_tokens.contains(&tok) {
            return false;
        }
        if let Some(name) = &self.card_name {
            if card.name != *name {
                return false;
            }
        }
        if self.tribe_id >= 0 && card.tribe_id != self.tribe_id as i64 {
            return false;
        }
        if let Some(tn) = &self.tribe_name {
            if card.tribe_name != *tn {
                return false;
            }
        }
        if let Some(kw) = &self.keyword {
            if !crate::bundle::ability_value_in(card, kw) {
                return false;
            }
        }
        true
    }

    pub fn matches_public_card(
        &self,
        card: Card,
        played_base_cost: Option<i64>,
        played_source_cost: Option<i64>,
        cost_changed: bool,
    ) -> bool {
        if !self.matches_definition(card) {
            return false;
        }
        if self.life_min != 255 || self.life_max != 255 {
            let Some(life) = card.life else { return false };
            if self.life_min != 255 && life < self.life_min as i64 {
                return false;
            }
            if self.life_max != 255 && life > self.life_max as i64 {
                return false;
            }
        }
        let cost_matches = |c: i64| -> bool {
            if self.costs_mask != 0 && (!(0..16).contains(&c) || (self.costs_mask & (1u16 << (c as u32))) == 0) {
                return false;
            }
            if self.cost_min != 255 && c < self.cost_min as i64 {
                return false;
            }
            if self.cost_max != 255 && c > self.cost_max as i64 {
                return false;
            }
            true
        };
        if self.base_cost {
            let bc = played_base_cost.unwrap_or(card.cost);
            if !cost_matches(bc) && !cost_matches(card.cost) {
                return false;
            }
        } else {
            // Deck filter ran before hand cost modifiers; accept either printed deck cost
            // or observed played/discarded cost when cost was modified.
            let printed_ok = cost_matches(card.cost);
            let paid_ok = played_source_cost.is_some_and(cost_matches);
            if cost_changed {
                if !printed_ok && !paid_ok {
                    return false;
                }
            } else if let Some(sc) = played_source_cost {
                if !cost_matches(sc) {
                    return false;
                }
            } else if !printed_ok {
                return false;
            }
        }
        true
    }
}

/// Public observation and replay record of a banished card with its cause.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PubBanish {
    pub owner: u8,
    /// Card token in v4 vocab (`bundle_index + 2`).
    pub card: u16,
    /// Encoded departure cause, see [`encode_banish_cause`].
    pub cause: u8,
    /// Bit 0 from_board, bits 1..3 card_type (1 follower, 2 spell, 3 amulet).
    pub flags: u8,
}

#[inline]
pub fn hist_mut<T: Clone>(h: &mut Hist<T>) -> &mut Vec<T> {
    std::sync::Arc::make_mut(h)
}

/// Complete 4-bit banish cause (`0..=15`).
pub fn encode_banish_cause(c: &str) -> u8 {
    match c {
        "banish" => 0,
        "clue_merge" => 1,
        "earth_sigil_merge" => 2,
        "return_to_hand" => 3,
        "return_to_deck" => 4,
        "effect_destroy" => 5,
        "combat" => 6,
        "zero_health" => 7,
        "countdown_expired" => 8,
        "earth_sigil_depleted" => 9,
        "transform" => 10,
        "hand_banish" => 11,
        _ => 15,
    }
}
