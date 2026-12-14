//! Deck entries, per-copy changes and public movement.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct DeckMods {
    pub cost_modifiers: Vec<CostModifier>,
    pub stat_modifiers: Vec<StatModifier>,
    pub spellboost_count: i64,
}

/// Operations announced by card text, independent of the deck's contents.
/// Never store the result of a hidden random pick or the order after a shuffle.
#[derive(Clone, Debug, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeckChange {
    Replace(Vec<i64>),
    Cost {
        filter: DeckFilter,
        mode: CostChangeMode,
        amount: i64,
    },
    Buff {
        filter: DeckFilter,
        attack: i64,
        health: i64,
    },
    Transform {
        filter: DeckFilter,
        card_id: i64,
    },
    Unique {
        removed: usize,
    },
    Banish {
        filter: DeckFilter,
        removed: usize,
    },
    /// A public search ran out of candidates. No card was removed by
    /// this observation, and earlier draws are outside its scope.
    Exhausted {
        filter: DeckFilter,
        /// Direct summons reveal the excluded names. A private draw
        /// must never store an actual hidden ID here.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        except_names: Vec<i64>,
    },
    /// One ID for a literal insertion, multiple IDs for a public pool of
    /// possible sources, no IDs for an unidentified private return.
    /// With linked hand exits, the list is the union of known names.
    /// A row with Returned(step, None) also permits an unknown card.
    Insert {
        before: usize,
        candidates: Vec<i64>,
    },
    /// A card drawn from this public deck prefix has since been revealed.
    Shown {
        through: usize,
        card_id: i64,
    },
}

impl DeckChange {
    /// A matching reveal can be accounted for by a public insertion.
    /// Match at most once per insertion, within the same replacement
    /// segment. This uses the announced candidates, never the chosen id.
    pub(crate) fn insertion(ops: &[Self], through: usize, id: i64, spent: &[usize]) -> Option<usize> {
        for (i, op) in ops.iter().enumerate().take(through).rev() {
            match op {
                Self::Replace(_) => break,
                Self::Transform { card_id, .. } if *card_id == id => break,
                Self::Insert { candidates, .. } if candidates.contains(&id) && !spent.contains(&i) => return Some(i),
                _ => {}
            }
        }
        None
    }

    pub(crate) fn spent_insertions(ops: &[Self]) -> Vec<usize> {
        let mut spent = vec![];
        for op in ops {
            if let Self::Shown { through, card_id } = op {
                if let Some(i) = Self::insertion(ops, *through, *card_id, &spent) {
                    spent.push(i);
                }
            }
        }
        spent
    }
}

/// A deck entry: a bare `CardDefinition` (`mods == None`) or a `DeckCard`.
#[derive(Clone, Debug, PartialEq)]
pub struct DeckEntry {
    pub card: Card,
    pub mods: Option<Box<DeckMods>>,
}

impl DeckEntry {
    /// Canonical order for a deck owner's multiset. Equivalent changes with
    /// different private allocation ids are indistinguishable.
    pub(crate) fn public_cmp(&self, other: &Self, viewer: i64) -> std::cmp::Ordering {
        self.card.index.cmp(&other.card.index).then_with(|| {
            // IDs can have been allocated in private deck order. Only
            // semantic changes and viewer-relative expiry are observable.
            let cost = |m: &CostModifier| {
                (m.mode.as_str(), m.amount, m.lifetime.duration().as_str(), m.lifetime.relative_to(viewer).player())
            };
            let stats = |m: &StatModifier| {
                (m.attack_delta, m.health_delta, m.lifetime.duration().as_str(), m.lifetime.relative_to(viewer).player())
            };
            match (&self.mods, &other.mods) {
                (Some(x), Some(y)) => x
                    .spellboost_count
                    .cmp(&y.spellboost_count)
                    .then_with(|| x.cost_modifiers.iter().map(cost).cmp(y.cost_modifiers.iter().map(cost)))
                    .then_with(|| x.stat_modifiers.iter().map(stats).cmp(y.stat_modifiers.iter().map(stats))),
                _ => self.mods.is_some().cmp(&other.mods.is_some()),
            }
        })
    }
    pub fn plain(card: Card) -> Self {
        DeckEntry { card, mods: None }
    }
    /// Preserve hand-card modifiers and Spellboost count when returned to deck (V24).
    pub fn from_hand_card(hc: &HandCard) -> Self {
        if hc.cost_modifiers.is_empty() && hc.stat_modifiers.is_empty() && hc.spellboost_count == 0 {
            Self::plain(hc.definition)
        } else {
            DeckEntry {
                card: hc.definition,
                mods: Some(Box::new(DeckMods {
                    cost_modifiers: hc.cost_modifiers.clone(),
                    stat_modifiers: hc.stat_modifiers.clone(),
                    spellboost_count: hc.spellboost_count,
                })),
            }
        }
    }
    pub fn is_deck_card(&self) -> bool {
        self.mods.is_some()
    }
    /// `.cost` (DeckCard.current_cost or definition cost).
    pub fn cost(&self) -> i64 {
        match &self.mods {
            None => self.card.cost,
            Some(m) => {
                let sb = if m.spellboost_count > 0 { m.spellboost_count * self.card.passive.sb_reduction } else { 0 };
                (apply_cost_modifiers(self.card.cost, &m.cost_modifiers) - sb).max(0)
            }
        }
    }
    pub fn attack(&self) -> Option<i64> {
        let a = self.card.attack?;
        Some(match &self.mods {
            None => a,
            Some(m) => (a + m.stat_modifiers.iter().map(|x| x.attack_delta).sum::<i64>()).max(0),
        })
    }
    pub fn life(&self) -> Option<i64> {
        let l = self.card.life?;
        Some(match &self.mods {
            None => l,
            Some(m) => (l + m.stat_modifiers.iter().map(|x| x.health_delta).sum::<i64>()).max(1),
        })
    }
}
