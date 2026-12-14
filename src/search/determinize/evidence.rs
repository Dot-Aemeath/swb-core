//! Matching public tutor predicates and material constraints to draws.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Requirement<'a> {
    Material(Option<&'a DeckFilter>),
    Draw(&'a PublicTutorConstraint),
}

impl Requirement<'_> {
    pub(super) fn group(self) -> Option<(u8, usize)> {
        match self {
            Self::Draw(t) => t.distinct_group.map(|n| (t.owner, n)),
            Self::Material(_) => None,
        }
    }

    pub(super) fn accepts(self, c: Card) -> bool {
        match self {
            Self::Material(f) => f.is_none_or(|filter| deck_filter_matches(filter, c)),
            Self::Draw(t) => t.matches_public_card(c, None, None, false),
        }
    }

    fn fallback(self, class_id: i64) -> Vec<Card> {
        match self {
            Self::Material(Some(f)) => material_pool(f, class_id),
            Self::Material(None) => vec![],
            Self::Draw(_) => {
                let mut choices: Vec<_> = bundle().cards.iter().filter(|&c| self.accepts(c)).collect();
                if choices.iter().any(|c| c.is_collectible) {
                    choices.retain(|c| c.is_collectible);
                }
                if choices.iter().any(|c| matches!(c.class_id, 0) || c.class_id == class_id) {
                    choices.retain(|c| c.class_id == 0 || c.class_id == class_id);
                }
                choices
            }
        }
    }
}

/// Reserve distinct physical cards for public draws and confirmed fusions.
/// Assign both sets together, so a broad search cannot spend the only valid
/// sacrifice. No actual hidden hand, deck order or material is consulted.
pub(super) fn fit_evidence(
    pool: &mut [Card],
    needs: &[(usize, Requirement<'_>)],
    class_id: i64,
    seen: Option<&[Card]>,
    allowed: Option<&[Card]>,
    rng: &mut Rng,
) {
    fn place(
        need: usize,
        pool: &[Card],
        needs: &[(usize, Requirement<'_>)],
        slots: &mut [Option<usize>],
        seen: &mut [bool],
    ) -> bool {
        let group = needs[need].1.group();
        for (i, &c) in pool.iter().enumerate() {
            if seen[i] || !needs[need].1.accepts(c) {
                continue;
            }
            if group.is_some()
                && slots
                    .iter()
                    .enumerate()
                    .any(|(j, k)| k.is_some_and(|k| needs[k].1.group() == group && pool[j].name == c.name))
            {
                continue;
            }
            seen[i] = true;
            // Tentatively move the assignment before rerouting the old
            // one, so an existing member can use its released name.
            let old = slots[i].replace(need);
            if old.is_none_or(|prev| place(prev, pool, needs, slots, seen)) {
                return true;
            }
            slots[i] = old;
        }
        false
    }
    if needs.iter().enumerate().all(|(k, &(i, f))| {
        f.accepts(pool[i])
            && (f.group().is_none()
                || !needs[..k].iter().any(|&(j, prior)| prior.group() == f.group() && pool[i].name == pool[j].name))
    }) {
        return;
    }
    let original = pool.to_vec();
    let mut slots = vec![None; pool.len()];
    let mut reserved = vec![false; pool.len()];
    let mut missing = vec![];
    for (k, &(i, _)) in needs.iter().enumerate() {
        reserved[i] = true;
        if !place(k, &original, needs, &mut slots, &mut vec![false; pool.len()]) {
            missing.push(k);
        }
    }
    // An incomplete prior may omit a publicly necessary type or name.
    // Choose fallbacks only once all in-pool assignments are final.
    let mut filled: Vec<(usize, Card)> = vec![];
    let mut cap = seen.filter(|_| !missing.is_empty()).map(crate::deck::NameCapacity::after);
    if let Some(limit) = &mut cap {
        for (card, slot) in original.iter().zip(&slots) {
            if slot.is_some() {
                limit.charge(card);
            }
        }
    }
    for k in missing {
        let (i, filter) = needs[k];
        let mut choices = match allowed {
            Some(cards) => cards.iter().copied().filter(|&c| filter.accepts(c)).collect(),
            None => filter.fallback(class_id),
        };
        if let Some(group) = filter.group() {
            choices.retain(|c| {
                !slots
                    .iter()
                    .enumerate()
                    .any(|(j, slot)| slot.is_some_and(|t| needs[t].1.group() == Some(group) && original[j].name == c.name))
                    && !filled.iter().any(|&(t, other)| needs[t].1.group() == Some(group) && other.name == c.name)
            });
        }
        if let Some(limit) = &cap {
            if allowed.is_some() || choices.iter().any(|&c| limit.available(c)) {
                choices.retain(|&c| limit.available(c));
            }
        }
        if !choices.is_empty() {
            pool[i] = choices[rng.below(choices.len())];
            if let Some(limit) = &mut cap {
                limit.charge(pool[i]);
            }
            filled.push((k, pool[i]));
        } else {
            reserved[i] = false;
        }
    }
    let mut free = (0..pool.len()).filter(|&i| !reserved[i]);
    for (card, dest) in original.into_iter().zip(slots) {
        if let Some(k) = dest {
            pool[needs[k].0] = card;
        } else if let Some(i) = free.next() {
            pool[i] = card;
        }
    }
}
pub(super) fn material_needs(p: &PlayerState, materials: &[usize], offset: usize) -> Vec<(usize, Requirement<'static>)> {
    materials
        .iter()
        .enumerate()
        .map(|(k, &i)| {
            let cid = p.fusion_materials[i].fused_into_card_id;
            (offset + k, Requirement::Material(bundle().fusion_for(cid).map(|def| &def.material_filter)))
        })
        .collect()
}
