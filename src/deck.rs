//! Constructed deck legality. Draft edits and whole-deck validation share
//! a single count per name, even across reprints. Format selection can
//! narrow the card pool before a candidate is considered.
use crate::bundle::{bundle, Bundle, Card};
mod pool;
pub use pool::DeckPool;

#[derive(Clone)]
pub(crate) struct NameCapacity(Vec<u8>);

impl NameCapacity {
    pub(crate) fn new() -> Self {
        Self(vec![MAX_COPIES_PER_NAME as u8; bundle().cards.len()])
    }
    #[cfg(feature = "search")]
    pub(crate) fn after(seen: &[Card]) -> Self {
        let mut cap = Self::new();
        for &c in seen {
            cap.charge(c);
        }
        cap
    }
    pub(crate) fn remaining(&self, c: Card) -> usize {
        self.0[c.name_index as usize] as usize
    }
    pub(crate) fn available(&self, c: Card) -> bool {
        self.remaining(c) > 0
    }
    pub(crate) fn charge_many(&mut self, c: Card, n: u8) {
        let slot = &mut self.0[c.name_index as usize];
        *slot = slot.saturating_sub(n);
    }
    pub(crate) fn charge(&mut self, c: Card) {
        self.charge_many(c, 1);
    }
    fn restore(&mut self, c: Card) {
        let slot = &mut self.0[c.name_index as usize];
        debug_assert!((*slot as usize) < MAX_COPIES_PER_NAME);
        *slot += 1;
    }
}

pub const CONSTRUCTED_DECK_SIZE: usize = 40;
pub const MAX_COPIES_PER_NAME: usize = 3;

pub fn deck_from_ids(ids: &[i64]) -> Result<Vec<Card>, String> {
    ids.iter().map(|&i| bundle().card(i).ok_or_else(|| format!("unknown card id {i}"))).collect()
}

#[derive(Clone)]
pub struct DeckDraft {
    rules: &'static Bundle,
    class_id: i64,
    cards: Vec<Card>,
    capacity: NameCapacity,
    pool: Option<DeckPool>,
}

pub(crate) fn supported(c: Card, class_id: i64) -> bool {
    c.is_collectible && (c.class_id == 0 || c.class_id == class_id)
}

fn class_check(class_id: i64) -> Result<(), String> {
    if !(1..=7).contains(&class_id) {
        return Err(format!("invalid leader class_id {class_id}: expected 1..=7"));
    }
    Ok(())
}

fn length_check(size: usize) -> Result<(), String> {
    if size != CONSTRUCTED_DECK_SIZE {
        return Err(format!("deck has {size} cards, expected {CONSTRUCTED_DECK_SIZE}"));
    }
    Ok(())
}

impl DeckDraft {
    pub fn new(class_id: i64) -> Result<Self, String> {
        class_check(class_id)?;
        Ok(Self::empty(class_id, None))
    }
    fn empty(class_id: i64, pool: Option<DeckPool>) -> Self {
        Self {
            class_id,
            rules: bundle(),
            cards: Vec::with_capacity(CONSTRUCTED_DECK_SIZE),
            capacity: NameCapacity::new(),
            pool,
        }
    }

    pub fn from_ids(ids: &[i64], class_id: i64) -> Result<Self, String> {
        let mut draft = Self::new(class_id)?;
        for &id in ids {
            draft.push(id)?;
        }
        Ok(draft)
    }

    pub fn class_id(&self) -> i64 {
        self.class_id
    }
    pub fn cards(&self) -> &[Card] {
        &self.cards
    }

    fn candidate(&self, id: i64, old: Option<Card>) -> Result<Card, String> {
        let card = self.rules.card(id).ok_or_else(|| format!("unknown card id {id}"))?;
        if !card.is_collectible {
            return Err(format!("card {id} ({}) is not collectible", card.name));
        }
        if card.class_id != 0 && card.class_id != self.class_id {
            return Err(format!(
                "card {id} ({}) belongs to class {}, expected neutral (0) or class {}",
                card.name, card.class_id, self.class_id
            ));
        }
        if self.pool.as_ref().is_some_and(|pool| !pool.contains(card)) {
            return Err(format!("card {id} is outside the selected card pool"));
        }
        if !self.has_room(card, old) {
            return Err(format!("card {:?} exceeds {MAX_COPIES_PER_NAME} copies", card.name.as_str()));
        }
        Ok(card)
    }

    fn has_room(&self, card: Card, old: Option<Card>) -> bool {
        self.capacity.available(card) || old.is_some_and(|c| c.name_index == card.name_index)
    }

    fn candidates(&self, old: Option<Card>) -> impl Iterator<Item = Card> + '_ {
        let open = old.is_some() || self.cards.len() < CONSTRUCTED_DECK_SIZE;
        let class_id = self.class_id;
        let full = (open && self.pool.is_none())
            .then_some(self.rules)
            .into_iter()
            .flat_map(|rules| rules.cards.iter())
            .filter(move |&c| supported(c, class_id));
        let restricted = self.pool.iter().filter(move |_| open).flat_map(|pool| pool.cards().iter().copied());
        full.chain(restricted).filter(move |&c| self.has_room(c, old))
    }

    /// All legal ways to add one card. A full deck has no additions.
    pub fn additions(&self) -> impl Iterator<Item = Card> + '_ {
        self.candidates(None)
    }

    /// A replacement can retain the same name or the original printing.
    /// The iterator borrows the draft and allocates no trial decks.
    pub fn replacements(&self, index: usize) -> Result<impl Iterator<Item = Card> + '_, String> {
        let old = *self.cards.get(index).ok_or_else(|| format!("invalid deck slot {index}"))?;
        Ok(self.candidates(Some(old)))
    }

    pub fn push(&mut self, id: i64) -> Result<(), String> {
        if self.cards.len() >= CONSTRUCTED_DECK_SIZE {
            return Err(format!("deck is full ({CONSTRUCTED_DECK_SIZE} cards)"));
        }
        let card = self.candidate(id, None)?;
        self.capacity.charge(card);
        self.cards.push(card);
        Ok(())
    }

    /// Test a candidate against a complete deck without copying 39 other
    /// cards. An illegal replacement leaves both the deck and counts intact.
    pub fn replace(&mut self, index: usize, id: i64) -> Result<Card, String> {
        let old = *self.cards.get(index).ok_or_else(|| format!("invalid deck slot {index}"))?;
        let next = self.candidate(id, Some(old))?;
        self.capacity.restore(old);
        self.capacity.charge(next);
        self.cards[index] = next;
        Ok(old)
    }

    pub fn remove(&mut self, index: usize) -> Option<Card> {
        let old = *self.cards.get(index)?;
        self.capacity.restore(old);
        Some(self.cards.remove(index))
    }

    pub fn finish(self) -> Result<Vec<Card>, String> {
        length_check(self.cards.len())?;
        Ok(self.cards)
    }
}

/// Validate a complete constructed deck. Partial decks are supported by
/// the separate scenario entry point, `deck_from_ids`.
pub fn validate_constructed_deck(ids: &[i64], class_id: i64) -> Result<Vec<Card>, String> {
    class_check(class_id)?;
    length_check(ids.len())?;
    DeckDraft::from_ids(ids, class_id)?.finish()
}
