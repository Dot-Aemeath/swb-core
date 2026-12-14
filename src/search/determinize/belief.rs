//! Class priors, deck posteriors and explicit information bounds.
use super::*;
use crate::deck::DeckPool;

pub const DECK_SIZE: f64 = crate::deck::CONSTRUCTED_DECK_SIZE as f64;

#[derive(Clone)]
pub struct ArchEntry {
    pub counts: HashMap<i64, u32>,
    pub cards: Vec<(Card, u32)>,
    pub log_prior: f64,
    /// Archetype mean copies, used to top up when the entry runs short.
    pub filler: Vec<(Card, f64)>,
}

#[derive(Clone)]
pub struct ArchPosterior {
    pub entries: Vec<ArchEntry>,
    pub alpha: f64,
    pub vocab: usize,
    pub class_pool: Vec<(Card, f64)>,
    // Optional format support, distinct from cards actually represented
    // in the reference lists. Applies only to hypothetical originals.
    allowed: Option<DeckPool>,
}

impl ArchPosterior {
    pub fn new(entries: Vec<ArchEntry>, alpha: f64) -> Self {
        let mut pool: HashMap<i64, (Card, f64)> = HashMap::new();
        for e in &entries {
            for (c, n) in &e.cards {
                pool.entry(c.card_id).or_insert((*c, 0.0)).1 += *n as f64;
            }
        }
        let mut class_pool: Vec<(Card, f64)> = pool.into_values().collect();
        class_pool.sort_by_key(|(c, _)| c.card_id);
        ArchPosterior { vocab: class_pool.len(), entries, alpha, class_pool, allowed: None }
    }

    /// The class may have legal tutor targets that are absent from every
    /// reference deck. Use this domain to repair missing public evidence.
    pub fn with_allowed_cards(self, class_id: i64, allowed: Vec<Card>) -> Result<Self, String> {
        let pool = DeckPool::from_cards(class_id, allowed).map_err(|err| format!("arch allowed_ids: {err}"))?;
        self.with_pool(pool)
    }

    pub fn with_pool(mut self, pool: DeckPool) -> Result<Self, String> {
        let class_id = pool.class_id();
        for e in &self.entries {
            for c in e.cards.iter().map(|x| x.0).chain(e.filler.iter().map(|x| x.0)) {
                if !pool.contains(c) {
                    return Err(format!("arch card {} outside allowed_ids for class {class_id}", c.card_id));
                }
            }
        }
        self.allowed = Some(pool);
        Ok(self)
    }

    pub fn posterior(&self, revealed: &HashMap<i64, u32>) -> Vec<f64> {
        if self.entries.is_empty() || !self.alpha.is_finite() || self.alpha < 0.0 {
            return vec![];
        }
        let denom = (DECK_SIZE + self.alpha * self.vocab as f64).ln();
        let denom = if denom.is_finite() { denom } else { self.alpha.ln() + (self.vocab as f64).ln() };
        // HashMap randomizes iteration, but summation order affects f64
        // weights and can change a fixed-seed draw near a threshold.
        let mut counts: Vec<_> = revealed.iter().map(|(&id, &k)| (id, k)).collect();
        counts.sort_unstable();
        // At alpha=0 take the limit from above. Each absent observation
        // contributes one factor of alpha. Divide out the minimum exponent
        // shared by all lists, even when none explains the entire evidence.
        let mut min_missing = u64::MAX;
        let logs: Vec<(u64, f64)> = self
            .entries
            .iter()
            .map(|e| {
                if !e.log_prior.is_finite() {
                    return (u64::MAX, f64::NEG_INFINITY);
                }
                let mut ll = e.log_prior;
                let mut missing = 0;
                for (card, k) in &counts {
                    let n = *e.counts.get(card).unwrap_or(&0) as f64;
                    if n + self.alpha == 0. {
                        missing += u64::from(*k);
                    } else {
                        ll += *k as f64 * ((n + self.alpha).ln() - denom);
                    }
                }
                min_missing = min_missing.min(missing);
                (missing, ll)
            })
            .collect();
        let m = logs.iter().filter(|x| x.0 == min_missing).map(|x| x.1).fold(f64::NEG_INFINITY, f64::max);
        if !m.is_finite() {
            return vec![];
        }
        let w: Vec<f64> = logs.iter().map(|&(miss, x)| if miss == min_missing { (x - m).exp() } else { 0. }).collect();
        let z: f64 = w.iter().sum();
        w.into_iter().map(|x| x / z).collect()
    }

    pub fn sample_remaining(&self, revealed: &HashMap<i64, u32>, count: usize, rng: &mut Rng) -> Vec<Card> {
        let mut out = self.sample_candidates(revealed, count, rng);
        out.truncate(count);
        out
    }

    pub(super) fn sample_candidates(&self, revealed: &HashMap<i64, u32>, count: usize, rng: &mut Rng) -> Vec<Card> {
        let w = self.posterior(revealed);
        if w.is_empty() {
            return vec![];
        }
        let e = &self.entries[rng.weighted(&w)];
        constructed::entry_cards(e, revealed, count, &self.class_pool, rng)
    }
}

pub enum Belief {
    /// True hidden state, true RNG (information upper bound).
    Cheat,
    /// True remaining multiset of the opponent, order and hand split resampled.
    Oracle,
    /// Class-only: uniform over the class + neutral pool (3 copies each).
    Pool(HashMap<i64, Vec<Card>>),
    /// Library posterior given the opponent's revealed cards.
    Arch(HashMap<i64, ArchPosterior>),
}

pub type SharedBelief = Arc<Belief>;

impl Belief {
    pub fn is_public(&self) -> bool {
        matches!(self, Self::Arch(_) | Self::Pool(_))
    }
}

pub(super) enum PublicBelief<'a> {
    Pool(&'a HashMap<i64, Vec<Card>>),
    Arch(&'a HashMap<i64, ArchPosterior>),
}

impl PublicBelief<'_> {
    pub(super) fn allowed_cards(&self, class_id: i64) -> Option<&[Card]> {
        match self {
            Self::Arch(by_class) => by_class.get(&class_id)?.allowed.as_ref().map(DeckPool::cards),
            _ => None,
        }
    }

    pub(super) fn fallback_pool(&self, class_id: i64) -> std::borrow::Cow<'static, [Card]> {
        match self.allowed_cards(class_id) {
            Some(cards) => {
                std::borrow::Cow::Owned(cards.iter().flat_map(|&c| [c; crate::env::MAX_COPIES_PER_NAME]).collect())
            }
            None => std::borrow::Cow::Borrowed(class_pool(class_id)),
        }
    }
}
/// Immutable class priors in bundle order. No sampled hand, live deck or
/// request-specific revealed information may enter this cache.
pub(super) fn class_pool(class_id: i64) -> &'static [Card] {
    use std::sync::OnceLock;
    const CLASSES: usize = crate::engine::CLASS_NAMES.len();
    static POOLS: [OnceLock<Vec<Card>>; CLASSES] = [const { OnceLock::new() }; CLASSES];
    let slot = usize::try_from(class_id).ok().filter(|&i| i < CLASSES).unwrap_or(0);
    POOLS[slot].get_or_init(|| {
        bundle()
            .cards
            .iter()
            .filter(|c| c.is_collectible && (c.class_id == 0 || c.class_id == slot as i64))
            .flat_map(|c| [c; crate::env::MAX_COPIES_PER_NAME])
            .collect()
    })
}
