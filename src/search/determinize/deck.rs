//! Apply publicly announced deck changes to a hypothetical deal. A slot is
//! constrained by operations between its insertion and its draw/removal.
//! No check below consults the actual deck entries or private modifiers.
use super::{bundle, Card, Requirement, Rng};
use crate::deck::NameCapacity as Capacity;
use crate::eval::{deck_filter_matches, deck_filter_matches_entry};
use crate::state::{CostModifier, DeckChange, DeckEntry, DeckMods, HandLink, ModifierLifetime, PlayerState, StatModifier};

/// A segment starts after each replacement. All cards of the same
/// segment share a candidate list sampled without replacement.
struct Slot {
    index: usize,
    from: usize,
    until: usize,
    removed: bool,
    insertion: Option<Card>,
}

impl Slot {
    fn new(index: usize, until: usize, removed: bool) -> Self {
        Self { index, from: 0, until, removed, insertion: None }
    }
}

/// Rewind additions and whole-deck replacements. Unobserved draws may
/// have consumed an insertion. Never overwrite a draw that preceded it.
fn origins(
    p: &PlayerState,
    slots: &mut [Slot],
    needs: &[(usize, Requirement<'_>)],
    allowed: Option<&[Card]>,
    hand_exits: &[HandLink],
    rng: &mut Rng,
) {
    let ops = &p.deck_changes;
    // For example, a Dragoncraft deck cannot supply a Swordcraft follower
    // to a tutor unless an effect changed its contents.
    let forced: Vec<_> = needs
        .iter()
        .filter_map(|&(i, r)| {
            let Requirement::Draw(t) = r else { return None };
            let matches =
                |c: Card| c.is_collectible && (c.class_id == 0 || c.class_id == p.class_id) && t.matches_definition(c);
            let possible = match allowed {
                Some(cards) => cards.iter().copied().any(matches),
                None => bundle().cards.iter().any(matches),
            };
            (!possible).then_some(i)
        })
        .collect();
    let mut known_names = vec![];
    let spent = DeckChange::spent_insertions(ops);
    for (i, change) in ops.iter().enumerate().rev() {
        match change {
            DeckChange::Replace(_) => {
                for s in slots.iter_mut().filter(|s| s.from == 0 && s.until > i) {
                    s.from = i + 1;
                }
            }
            DeckChange::Insert { before, candidates } => {
                if spent.contains(&i) {
                    continue;
                }
                // The same hypothetical exit also decided which hand
                // cards survived. Do not independently resample its name.
                let candidates = hand_exits
                    .iter()
                    .find_map(|e| match e {
                        HandLink::Returned(step, id) if *step == i => Some(id.as_slice()),
                        _ => None,
                    })
                    .unwrap_or(candidates);
                let available: Vec<_> =
                    slots.iter().enumerate().filter(|(_, s)| s.from == 0 && s.until > i).map(|(j, _)| j).collect();
                let missing = rng.below(before.saturating_add(1)) >= available.len();
                if candidates.is_empty() {
                    if missing {
                        continue;
                    }
                    // Unknown hand return: the identity comes from the prior.
                    slots[available[rng.below(available.len())]].from = i + 1;
                    continue;
                }
                let mut valid = vec![];
                for j in available {
                    let s = &slots[j];
                    let mut trial = Slot::new(s.index, s.until, s.removed);
                    trial.from = i + 1;
                    for &id in candidates {
                        let Some(c) = bundle().card(id) else { continue };
                        let Some(a) = apply(c, &trial, ops, &known_names) else { continue };
                        if needs.iter().any(|&(k, r)| k == s.index && !accepts(r, &a.entry)) {
                            continue;
                        }
                        valid.push((j, c, a.names));
                    }
                }
                if valid.iter().any(|(j, _, _)| forced.contains(&slots[*j].index)) {
                    valid.retain(|(j, _, _)| forced.contains(&slots[*j].index));
                } else if missing {
                    continue;
                }
                if !valid.is_empty() {
                    let (j, c, names) = valid.swap_remove(rng.below(valid.len()));
                    slots[j].from = i + 1;
                    slots[j].insertion = Some(c);
                    known_names.extend(names);
                }
            }
            _ => {}
        }
    }
}

struct Preview {
    entry: DeckEntry,
    /// Name at the point of each distinct-name purge. It may change
    /// again later because an effect can transform cards in the deck.
    names: Vec<(usize, u32)>,
}

fn apply(c: Card, s: &Slot, ops: &[DeckChange], names: &[(usize, u32)]) -> Option<Preview> {
    let mut entry = DeckEntry::plain(c);
    let mut passed = vec![];
    for (i, op) in ops.iter().enumerate().take(s.until).skip(s.from) {
        match op {
            DeckChange::Cost { filter, mode, amount } if deck_filter_matches(filter, entry.card) => {
                entry.mods.get_or_insert_with(Default::default).cost_modifiers.push(CostModifier {
                    modifier_id: 0,
                    mode: *mode,
                    amount: *amount,
                    lifetime: ModifierLifetime::PERMANENT,
                });
            }
            DeckChange::Buff { filter, attack, health } if deck_filter_matches(filter, entry.card) => {
                entry.mods.get_or_insert_with(Default::default).stat_modifiers.push(StatModifier {
                    modifier_id: 0,
                    attack_delta: *attack,
                    health_delta: *health,
                    lifetime: ModifierLifetime::PERMANENT,
                });
            }
            DeckChange::Transform { filter, card_id } if deck_filter_matches_entry(filter, &entry) => {
                entry = DeckEntry::plain(bundle().card(*card_id)?);
            }
            DeckChange::Banish { filter, .. } if deck_filter_matches_entry(filter, &entry) => return None,
            DeckChange::Exhausted { filter, except_names }
                if deck_filter_matches_entry(filter, &entry)
                    && !except_names
                        .iter()
                        .any(|&id| bundle().card(id).is_some_and(|c| c.name_index == entry.card.name_index)) =>
            {
                return None
            }
            DeckChange::Unique { .. } => {
                let key = (i, entry.card.name_index);
                if names.contains(&key) {
                    return None;
                }
                passed.push(key);
            }
            _ => {}
        }
    }
    if s.removed {
        match &ops[s.until] {
            DeckChange::Banish { filter, .. } if !deck_filter_matches_entry(filter, &entry) => return None,
            DeckChange::Unique { .. } if !names.contains(&(s.until, entry.card.name_index)) => return None,
            _ => {}
        }
    }
    Some(Preview { entry, names: passed })
}

fn positions(p: &PlayerState, hidden: &[usize], count: usize, banished: usize) -> Vec<Slot> {
    let mut slots: Vec<_> = hidden
        .iter()
        .enumerate()
        .filter_map(|(k, &i)| {
            let end = p.hand[i].public_runtime.as_deref()?.deck_step?;
            (end > 0 && end <= p.deck_changes.len()).then(|| Slot::new(k, end, false))
        })
        .collect();
    slots.extend((0..p.deck.len()).map(|i| Slot::new(hidden.len() + i, p.deck_changes.len(), false)));
    let mut i = count - banished;
    for (end, op) in p.deck_changes.iter().enumerate() {
        if let DeckChange::Unique { removed } | DeckChange::Banish { removed, .. } = op {
            for _ in 0..(*removed).min(count - i) {
                slots.push(Slot::new(i, end, true));
                i += 1;
            }
        }
    }
    slots
}

fn accepts(req: Requirement<'_>, entry: &DeckEntry) -> bool {
    match req {
        Requirement::Draw(t) => t.matches_deck_entry(entry),
        _ => req.accepts(entry.card),
    }
}

/// Current contents and the physical cards that paid for them are two
/// different multisets. Keep the latter before applying transformations.
#[derive(Default)]
pub(super) struct Deal {
    pub mods: Vec<Option<Box<DeckMods>>>,
    pub initial: Vec<Option<Card>>,
    pub unused: Vec<Card>,
}

/// Public constraints and column boundaries for a single deal.
pub(super) struct Evidence<'a> {
    pub hidden: &'a [usize],
    pub count: usize,
    pub banished: usize,
    pub needs: &'a [(usize, Requirement<'a>)],
    pub allowed: Option<&'a [Card]>,
    pub hand_exits: &'a [HandLink],
}

pub(super) fn sample(p: &PlayerState, evidence: Evidence<'_>, pool: &mut [Card], rng: &mut Rng) -> Deal {
    let Evidence { hidden, count, banished, needs, allowed, hand_exits } = evidence;
    let ops = &p.deck_changes;
    let mut slots = positions(p, hidden, count, banished);
    origins(p, &mut slots, needs, allowed, hand_exits, rng);
    // The original prior is in deck/hand order; do not borrow an existing
    // hand card, a fixed sacrifice or an unrelated overdraw to fill the deck.
    let mut reserved = vec![true; count];
    for s in &slots {
        reserved[s.index] = false;
    }
    let mut cap = Capacity::after(&p.revealed_cards);
    for (&c, &fixed) in pool.iter().zip(&reserved) {
        if fixed {
            cap.charge(c);
        }
    }
    let mut originals: Vec<_> =
        pool.iter().enumerate().filter(|&(k, _)| k >= count || !reserved[k]).map(|(_, c)| *c).collect();
    let mut replacements: Vec<Vec<Card>> = ops
        .iter()
        .map(|op| match op {
            DeckChange::Replace(ids) => {
                let mut cards: Vec<_> = ids.iter().filter_map(|&id| bundle().card(id)).collect();
                rng.shuffle(&mut cards);
                cards
            }
            _ => vec![],
        })
        .collect();
    // Match draws and surviving entries before extras removed as duplicates.
    // A later purge must have its own matching survivor at an earlier purge.
    slots.sort_by_key(|s| {
        let extra = s.removed && matches!(ops[s.until], DeckChange::Unique { .. });
        (extra, s.insertion.is_none(), !needs.iter().any(|&(i, _)| i == s.index), std::cmp::Reverse(s.until))
    });
    let mut mods = vec![None; hidden.len() + p.deck.len()];
    let mut initial: Vec<_> = pool[..count].iter().copied().map(Some).collect();
    let mut names = vec![];
    for op in ops.iter() {
        let DeckChange::Shown { through, card_id } = op else { continue };
        let Some(card) = bundle().card(*card_id) else { continue };
        // A later insertion or transformation can explain the reveal
        // independently. Only spend a specific original when forced.
        for (i, prev) in ops.iter().enumerate().take(*through).rev() {
            match prev {
                DeckChange::Replace(_) => {
                    if let Some(j) = replacements[i].iter().position(|c| c.card_id == *card_id) {
                        replacements[i].remove(j);
                    }
                    break;
                }
                DeckChange::Unique { .. } => names.push((i, card.name_index)),
                DeckChange::Transform { card_id: target, .. } if target == card_id => break,
                DeckChange::Insert { candidates, .. } if candidates.is_empty() || candidates.contains(card_id) => break,
                _ => {}
            }
        }
    }
    for s in slots {
        let replaced = s.from > 0 && matches!(ops[s.from - 1], DeckChange::Replace(_));
        let from_initial = !replaced && s.insertion.is_none();
        if !from_initial {
            initial[s.index] = None;
        }
        let candidates = if replaced { &mut replacements[s.from - 1] } else { &mut originals };
        let need = needs.iter().find(|&&(i, _)| i == s.index).map(|&(_, req)| req);
        let preview = |card| {
            let a = apply(card, &s, ops, &names)?;
            if let Some(req) = need {
                if !accepts(req, &a.entry) {
                    return None;
                }
                if let Some(group) = req.group() {
                    if needs
                        .iter()
                        .any(|&(i, r)| i != s.index && r.group() == Some(group) && pool[i].name == a.entry.card.name)
                    {
                        return None;
                    }
                }
            }
            Some(a)
        };
        let selected = if let Some(card) = s.insertion {
            preview(card).map(|a| (card, a))
        } else {
            candidates
                .iter()
                .enumerate()
                .find_map(|(i, &c)| preview(c).map(|a| (i, a)))
                .map(|(i, a)| (candidates.remove(i), a))
        };
        // A reference deck can omit every card matching a public predicate.
        // Extend only with a compatible class card, never with the hidden truth.
        let selected = selected.or_else(|| {
            if replaced || s.insertion.is_some() {
                return None;
            }
            let mut choices: Vec<_> = match allowed {
                Some(cards) => cards.iter().copied().filter(|&c| cap.available(c)).collect(),
                None => bundle()
                    .cards
                    .iter()
                    .filter(|c| c.is_collectible && (c.class_id == 0 || c.class_id == p.class_id) && cap.available(c))
                    .collect(),
            };
            rng.shuffle(&mut choices);
            choices.into_iter().find_map(|c| preview(c).map(|a| (c, a)))
        });
        let Some((card, a)) = selected else { continue };
        if from_initial {
            cap.charge(card);
            initial[s.index] = Some(card);
        }
        names.extend(a.names);
        pool[s.index] = a.entry.card;
        if !s.removed {
            mods[s.index] = a.entry.mods;
        }
    }
    Deal { mods, initial, unused: originals }
}
