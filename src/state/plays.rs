//! Public play history keeps the printed card paired with the base cost
//! of the actual form. PP discounts and alternative forms are distinct.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayedCard {
    pub definition: Card,
    pub base_cost: i64,
}

#[derive(Default, Clone, Debug)]
pub struct PlayHistory {
    entries: Hist<PlayedCard>,
    costs_one_to_eight: u8,
}

impl PlayHistory {
    pub fn record(&mut self, definition: Card, base_cost: i64) {
        hist_mut(&mut self.entries).push(PlayedCard { definition, base_cost });
        if (1..=8).contains(&base_cost) {
            self.costs_one_to_eight |= 1 << (base_cost - 1);
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, PlayedCard> {
        self.entries.iter()
    }
    pub fn cards(&self) -> impl ExactSizeIterator<Item = Card> + DoubleEndedIterator + '_ {
        self.iter().map(|p| p.definition)
    }
    pub fn base_costs(&self) -> impl ExactSizeIterator<Item = i64> + DoubleEndedIterator + '_ {
        self.iter().map(|p| p.base_cost)
    }

    /// Includes every play even when the model only sees recent history.
    pub fn cost_mask(&self) -> u8 {
        self.costs_one_to_eight
    }
}

impl FromIterator<(Card, i64)> for PlayHistory {
    fn from_iter<I: IntoIterator<Item = (Card, i64)>>(entries: I) -> Self {
        let mut history = Self::default();
        for (card, cost) in entries {
            history.record(card, cost);
        }
        history
    }
}
