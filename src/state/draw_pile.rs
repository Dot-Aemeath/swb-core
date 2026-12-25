//! A search fork shares both remaining cards and the canonical multiset.
//! All mutation paths, including slice indexing, invalidate the derived
//! view before giving out a mutable reference. Draw order is private.
use super::DeckEntry;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, OnceLock};

#[derive(Default)]
struct Cards {
    entries: Vec<DeckEntry>,
    sorted: OnceLock<Vec<u16>>,
}

impl Clone for Cards {
    fn clone(&self) -> Self {
        Self { entries: self.entries.clone(), sorted: OnceLock::new() }
    }
}

/// A draw pile with copy-on-write entries and a lazy order-independent view.
#[derive(Clone, Default)]
pub struct DrawPile(Arc<Cards>);

impl DrawPile {
    /// Include all entries, including cards added beyond the constructed
    /// deck limit. Encoders may truncate after ordering, never before it.
    /// Valid bundles fit in 16 bits. Keep a sentinel for oversized
    /// synthetic indices so the checked V4 encoder can reject them.
    pub fn sorted_indices(&self) -> &[u16] {
        self.0.sorted.get_or_init(|| {
            let mut indices: Vec<_> = self.iter().map(|e| e.card.index.min(u16::MAX as u32) as u16).collect();
            indices.sort_unstable();
            indices
        })
    }

    /// Pop the top card while incrementally updating the cached sorted view
    /// instead of discarding and re-sorting the entire deck on every draw.
    pub fn pop_card(&mut self) -> Option<DeckEntry> {
        let cards = Arc::make_mut(&mut self.0);
        let entry = cards.entries.pop()?;
        if let Some(sorted) = cards.sorted.get_mut() {
            let key = entry.card.index.min(u16::MAX as u32) as u16;
            if let Ok(pos) = sorted.binary_search(&key) {
                sorted.remove(pos);
            } else {
                cards.sorted.take();
            }
        }
        Some(entry)
    }
}

impl PartialEq for DrawPile {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.entries == other.0.entries
    }
}

impl std::fmt::Debug for DrawPile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.entries.fmt(f)
    }
}

impl From<Vec<DeckEntry>> for DrawPile {
    fn from(entries: Vec<DeckEntry>) -> Self {
        Self(Arc::new(Cards { entries, sorted: OnceLock::new() }))
    }
}
impl FromIterator<DeckEntry> for DrawPile {
    fn from_iter<I: IntoIterator<Item = DeckEntry>>(iter: I) -> Self {
        Self::from(iter.into_iter().collect::<Vec<_>>())
    }
}

impl Deref for DrawPile {
    type Target = Vec<DeckEntry>;
    fn deref(&self) -> &Self::Target {
        &self.0.entries
    }
}
impl DerefMut for DrawPile {
    fn deref_mut(&mut self) -> &mut Self::Target {
        let cards = Arc::make_mut(&mut self.0);
        cards.sorted.take();
        &mut cards.entries
    }
}
impl<'a> IntoIterator for &'a DrawPile {
    type Item = &'a DeckEntry;
    type IntoIter = std::slice::Iter<'a, DeckEntry>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl<'a> IntoIterator for &'a mut DrawPile {
    type Item = &'a mut DeckEntry;
    type IntoIter = std::slice::IterMut<'a, DeckEntry>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forks_share_until_first_edit_and_never_share_a_stale_multiset() {
        let b = crate::bundle::load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
        let mut root: DrawPile = [2, 3, 1, 2].map(|i| DeckEntry::plain(&b.cards[i])).into_iter().collect();
        let mut fork = root.clone();
        assert_eq!(root.sorted_indices(), &[1, 2, 2, 3]);
        assert!(std::ptr::eq(root.sorted_indices(), fork.sorted_indices()));
        fork[3] = DeckEntry::plain(&b.cards[0]);
        assert_eq!(fork.sorted_indices(), &[0, 1, 2, 3]);
        assert_eq!(root.sorted_indices(), &[1, 2, 2, 3]);
        root.remove(0);
        root.reverse();
        assert_eq!(root.sorted_indices(), &[1, 2, 3]);
        for e in &mut fork {
            e.card = &b.cards[3];
        }
        assert_eq!(fork.sorted_indices(), &[3; 4]);
        assert_eq!(root.sorted_indices(), &[1, 2, 3]);
        fork.clear();
        assert!(fork.sorted_indices().is_empty());
    }
}
