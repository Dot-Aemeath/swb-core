//! A supplied set of legal printings. No implicit season or automatic
//! update: saved decks remain reproducible with their original card pool.
use super::*;
use std::sync::Arc;

#[derive(Clone)]
pub struct DeckPool(Arc<Printings>);
struct Printings {
    class_id: i64,
    cards: Vec<Card>,
    allowed: Vec<bool>,
}

impl DeckPool {
    /// Explicit allowlist. Reject unknown, non-collectible and off-class
    /// IDs instead of silently narrowing a caller's supplied support.
    pub fn from_ids(class_id: i64, ids: &[i64]) -> Result<Self, String> {
        Self::from_cards(class_id, deck_from_ids(ids)?)
    }

    /// Derive the collectible class and neutral cards for these sets.
    pub fn from_sets(class_id: i64, sets: &[i64]) -> Result<Self, String> {
        for &set in sets {
            if !bundle().cards.iter().any(|c| c.card_set_id == set) {
                return Err(format!("unknown card set {set}"));
            }
        }
        let cards = bundle().cards.iter().filter(|&c| supported(c, class_id) && sets.contains(&c.card_set_id)).collect();
        Self::from_cards(class_id, cards)
    }

    pub(crate) fn from_cards(class_id: i64, mut cards: Vec<Card>) -> Result<Self, String> {
        class_check(class_id)?;
        let mut allowed = vec![false; bundle().cards.len()];
        let mut names = std::collections::HashSet::new();
        for &c in &cards {
            if !supported(c, class_id) {
                return Err(format!("card {} is not collectible for class {class_id}", c.card_id));
            }
            allowed[c.index as usize] = true;
            names.insert(c.name_index);
        }
        if names.len() * MAX_COPIES_PER_NAME < CONSTRUCTED_DECK_SIZE {
            return Err(format!("too few distinct names to construct a deck for class {class_id}"));
        }
        cards.sort_unstable_by_key(|c| c.card_id);
        cards.dedup_by_key(|c| c.card_id);
        Ok(Self(Arc::new(Printings { class_id, cards, allowed })))
    }

    pub fn class_id(&self) -> i64 {
        self.0.class_id
    }
    pub fn cards(&self) -> &[Card] {
        &self.0.cards
    }
    pub fn contains(&self, card: Card) -> bool {
        self.0.allowed[card.index as usize]
    }

    /// Incremental edits and whole-deck validation share the same rules.
    pub fn draft(&self) -> DeckDraft {
        DeckDraft::empty(self.class_id(), Some(self.clone()))
    }

    pub fn validate(&self, ids: &[i64]) -> Result<Vec<Card>, String> {
        length_check(ids.len())?;
        let mut draft = self.draft();
        for &id in ids {
            draft.push(id)?;
        }
        draft.finish()
    }
}
