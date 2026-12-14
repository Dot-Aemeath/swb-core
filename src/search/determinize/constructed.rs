//! Respect the same name limit as validate_constructed_deck when
//! sampling unknown originals. Public tokens and copies have their own
//! provenance and never spend these slots.
use super::{bundle, deck, ArchEntry, Card, HashMap, PublicBelief, Rng};
use crate::deck::{supported, NameCapacity as Capacity, CONSTRUCTED_DECK_SIZE, MAX_COPIES_PER_NAME};
use crate::state::PlayerState;

fn slot(c: Card) -> usize {
    c.name_index as usize
}

/// Project the sampled zones back onto the *opening* list. A replacement
/// leaves some original identities completely unobserved. An ambiguous
/// exit can lose the slot of a copy but it cannot increase the opening
/// count. Give remaining deck cards precedence over such unlabelled slots.
pub(super) fn initial(
    p: &PlayerState,
    belief: &PublicBelief<'_>,
    hand: usize,
    count: usize,
    pool: &[Card],
    deal: &deck::Deal,
    rng: &Rng,
) -> Vec<Card> {
    let mut list = p.revealed_cards.to_vec();
    // Older snapshots may count an ambiguous derivative as an original.
    // A public history is a multiset. Never let its serialization order
    // determine which names survive a capacity or copy limit.
    if list.len() > CONSTRUCTED_DECK_SIZE || !p.deck_changes.is_empty() {
        list.sort_unstable_by_key(|c| c.card_id);
    }
    if deal.initial.is_empty() {
        list.extend_from_slice(&pool[hand..count]);
        list.extend_from_slice(&pool[..hand]);
    } else {
        list.extend(deal.initial[hand..].iter().chain(&deal.initial[..hand]).flatten().copied());
    }
    if p.initial_deck_size == Some(CONSTRUCTED_DECK_SIZE)
        && (list.len() != CONSTRUCTED_DECK_SIZE || !p.deck_changes.is_empty())
    {
        // Preserve deliberately narrow experimental pools. Their support
        // can consist of just one name, independently of the deck size.
        let narrow = matches!(belief,PublicBelief::Pool(m) if m.get(&p.class_id).is_some_and(|cards| {
            !cards.is_empty() && cards.iter().map(|c| c.name_index).collect::<std::collections::HashSet<_>>().len()
                * MAX_COPIES_PER_NAME < CONSTRUCTED_DECK_SIZE
        }));
        let mut cap = Capacity::new();
        let mut take = |c: Card| {
            if !narrow && (!supported(c, p.class_id) || !cap.available(c)) {
                return false;
            }
            cap.charge(c);
            true
        };
        list.retain(|&c| take(c));
        list.truncate(CONSTRUCTED_DECK_SIZE);
        let extra = if p.deck_changes.is_empty() { &pool[count..] } else { &deal.unused[..] };
        if list.len() < CONSTRUCTED_DECK_SIZE {
            list.extend(extra.iter().copied().filter(|&c| take(c)).take(CONSTRUCTED_DECK_SIZE - list.len()));
        }
        if list.len() < CONSTRUCTED_DECK_SIZE {
            // Completing an erased deck must not change the simulated draw
            // order or consume random numbers used by subsequent worlds.
            let mut fill = belief.fallback_pool(p.class_id).into_owned();
            rng.clone().shuffle(&mut fill);
            list.extend(fill.into_iter().filter(|&c| take(c)).take(CONSTRUCTED_DECK_SIZE - list.len()));
        }
    }
    list.sort_unstable_by_key(|c| c.card_id);
    list
}

/// The user may supply fewer than three slots per name, or three
/// slots for *each print*. Subsample the prints before shuffling:
/// accepting the first few after shuffling would overweight that name.
pub(super) fn pool(cards: &[Card], seen: &[Card], count: usize, rng: &mut Rng) -> Vec<Card> {
    let mut cap = Capacity::after(seen);
    let mut left = vec![0usize; bundle().cards.len()];
    let mut support = 0;
    for &c in cards {
        let i = slot(c);
        if left[i] == 0 {
            support += cap.remaining(c);
        }
        left[i] += 1;
    }
    if support < count {
        // A narrow experimental pool may not support a constructed deck.
        // Preserve its original sampling order and random stream, without
        // spending any draws on a name-limited pool we cannot use.
        let mut out = cards.to_vec();
        rng.shuffle(&mut out);
        while out.len() < count {
            out.push(cards[rng.below(cards.len())]);
        }
        return out;
    }
    let mut out = Vec::with_capacity(cards.len().max(count));
    for &c in cards {
        let i = slot(c);
        let k = cap.remaining(c);
        if k > 0 && (left[i] <= k || rng.below(left[i]) < k) {
            out.push(c);
            cap.charge(c);
        }
        left[i] -= 1;
    }
    while out.len() < count {
        let available: Vec<_> = cards.iter().copied().filter(|&c| cap.available(c)).collect();
        let c = available[rng.below(available.len())];
        out.push(c);
        cap.charge(c);
    }
    rng.shuffle(&mut out);
    out
}

pub(super) fn entry_cards(
    e: &ArchEntry,
    revealed: &HashMap<i64, u32>,
    count: usize,
    class_pool: &[(Card, f64)],
    rng: &mut Rng,
) -> Vec<Card> {
    let mut cap = Capacity::new();
    let mut unmatched = HashMap::<u32, u32>::new();
    for (&id, &n) in revealed {
        let Some(c) = bundle().card(id) else { continue };
        cap.charge_many(c, n.min(u8::MAX as u32) as u8);
        // Prefer subtracting a matching print. An observation in excess of
        // that print still consumes one copy from the other print(s).
        let excess = n.saturating_sub(*e.counts.get(&id).unwrap_or(&0));
        if excess > 0 {
            let x = unmatched.entry(c.name_index).or_default();
            *x = x.saturating_add(excess);
        }
    }
    let mut out = Vec::with_capacity(count + 8);
    for &(c, n) in &e.cards {
        let mut k = n.saturating_sub(*revealed.get(&c.card_id).unwrap_or(&0));
        if let Some(excess) = unmatched.get_mut(&c.name_index) {
            let used = (*excess).min(k);
            k -= used;
            *excess -= used;
        }
        for _ in 0..k.min(cap.remaining(c) as u32) {
            out.push(c);
            cap.charge(c);
        }
    }
    for filler in [&e.filler[..], class_pool] {
        while out.len() < count {
            let available: Vec<_> =
                filler.iter().copied().filter(|&(c, w)| w.is_finite() && w > 0. && cap.available(c)).collect();
            if available.is_empty() {
                break;
            }
            let weights: Vec<_> = available.iter().map(|&(_, weight)| weight).collect();
            let c = available[rng.weighted(&weights)].0;
            out.push(c);
            cap.charge(c);
        }
        if out.len() >= count {
            break;
        }
    }
    rng.shuffle(&mut out);
    out
}
