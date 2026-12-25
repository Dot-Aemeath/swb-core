//! Preserve the public equality of copies of the leftmost cards after
//! someone plays a card without revealing its slot. Each row describes
//! one possible order of the remaining face-down cards.
use super::*;
use HandLink::{Banished, Pair, Returned, Shown, Unpaired};

pub(super) const MAX_ROWS: usize = 512;
const MAX_WIDTH: usize = 16;

/// Joint evidence which outgrows the bounds is dropped as a whole. Never
/// keep a subset of the possible arrangements.
pub(super) fn store_links(p: &mut PlayerState, rows: Vec<Vec<HandLink>>) {
    let fits = rows.len() <= MAX_ROWS && rows.iter().all(|r| r.len() <= MAX_WIDTH);
    p.hand_links = if fits { rows.into() } else { Default::default() };
}

// Modifier IDs are allocated separately even for two recipients of
// the same effect. Only the public values survive a live round trip.
pub(super) fn same_runtime(a: &HandCard, b: &HandCard) -> bool {
    let stats = |h: &HandCard| {
        h.public_runtime
            .as_ref()
            .map(|r| (r.abilities, r.spellboost, r.evolutions, r.union_bonus, r.uncertainty))
            .unwrap_or_default()
    };
    let cost = |m: &CostModifier| (m.mode, m.amount, m.lifetime);
    let buff = |m: &StatModifier| (m.attack_delta, m.health_delta, m.lifetime);
    stats(a) == stats(b)
        && a.public_cost_modifiers().map(cost).eq(b.public_cost_modifiers().map(cost))
        && a.public_stat_modifiers().map(buff).eq(b.public_stat_modifiers().map(buff))
}

fn pairs(hand: &[&HandCard]) -> Option<Vec<HandLink>> {
    let mut row = vec![Unpaired; hand.len()];
    for (i, h) in hand.iter().enumerate() {
        let Some(s) = h.copy_source.as_deref() else { continue };
        let CopySelection::Slot(id) = s.selection else { return None };
        let j = hand[..i].iter().position(|c| c.entity_id == id)?;
        // Mixed copies and anonymous transforms have their own tracking.
        if s.anonymous_slot || s.candidate_owner.is_some() || !s.candidates.is_empty() || row[j] != Unpaired {
            return None;
        }
        let n = u8::try_from(j).ok()?;
        row[j] = Pair(n);
        row[i] = Pair(n);
    }
    Some(row)
}

impl Engine {
    /// One public grant and one private copy can both explain a play of
    /// the grant's name. The sole remaining hidden card still comes from
    /// the original domain, even if the actual grant survived. Never
    /// branch on membership of the source owner's private list to decide
    /// whether the recipient sees a copy marker.
    pub(super) fn keep_grant_or_copy(&mut self, owner: i64, index: usize) -> bool {
        let p = self.p(owner);
        if p.hand.len() < 2 || p.public_hand_span().is_some() || !p.hand_links.is_empty() {
            return false;
        }
        let revealed = p.hand[index].definition;
        let mut unknown = p.hand.iter().enumerate().filter(|(_, c)| !c.public_known);
        let Some((slot, h)) = unknown.next() else { return false };
        if unknown.next().is_some() {
            return false;
        }
        let Some(src) = h.copy_source.as_ref().filter(|s| {
            s.exact_enemy_copy
                && !s.anonymous_slot
                && s.selection == CopySelection::Independent
                && s.folded_discount.is_none()
                && s.public_boosts == 0
                && s.evolutions_base == h.evolutions_while_in_hand
        }) else {
            return false;
        };
        let mut grants = p.hand.iter().enumerate().filter(|(_, c)| c.public_known && c.definition == revealed);
        let Some((known, grant)) = grants.next() else { return false };
        // The Monkey's rule encodes an additive change of zero.
        let plain = |c: &HandCard| {
            c.public_cost_modifiers()
                .all(|m| m.amount == 0 && matches!(m.mode, CostChangeMode::Add | CostChangeMode::Subtract))
                && c.public_stat_modifiers().next().is_none()
                && c.public_runtime.as_deref().is_none_or(|r| {
                    r.abilities == Default::default()
                        && r.spellboost == 0
                        && r.evolutions == 0
                        && r.union_bonus == 0
                        && r.uncertainty == Default::default()
                })
        };
        if grants.next().is_some()
            || grant.public_origin() != origin_for_added_card(revealed)
            || !grant.fused_material_ids.is_empty()
            || !plain(grant)
            || !plain(h)
        {
            return false;
        }
        let mut prior = src.clone();
        let s = std::sync::Arc::make_mut(&mut prior);
        // If the two names coincide but the source carried a buff,
        // playing it could leave a plain grant. Keep that alternative
        // only in the source owner's private evidence.
        if !s.candidate_runtime.is_empty() {
            let mut matches = s
                .candidates
                .iter()
                .zip(&s.candidate_runtime)
                .filter(|(c, r)| r.replacement.unwrap_or(**c) == revealed)
                .peekable();
            if matches.peek().is_some() && matches.all(|(_, r)| *r != CopyRuntime::default()) {
                s.candidates.push(revealed);
                s.candidate_runtime.push(Default::default());
            }
        }
        let p = self.pm(owner);
        let survivor = if slot == index { known } else { slot };
        let left = &mut p.hand[survivor];
        s.evolutions_base = left.evolutions_while_in_hand;
        left.public_known = false;
        left.public_runtime = None;
        left.copy_source = Some(prior);
        if known.abs_diff(slot) > 1 {
            p.hand_span = Some([known.min(slot), known.max(slot)]);
        }
        true
    }

    /// A play reveals a definition, not the hand index. If two possible
    /// exits straddle a known card, its identity survives but its new
    /// position is uncertain. Keep the other known positions untouched.
    pub(super) fn conceal_crossed_cards(&mut self, owner: i64, index: usize) -> bool {
        let p = self.p(owner);
        if !p.hand.iter().any(|h| h.public_known) {
            if p.hand_span.is_some() {
                self.pm(owner).hand_span = None;
            }
            return false;
        }
        let card = p.hand[index].definition;
        let mut possible = p.hand.iter().enumerate().filter(|(_, h)| {
            if h.public_known {
                h.card_id() == card.card_id
            } else {
                h.copy_source.as_deref().is_some_and(|s| s.anonymous_slot)
                    || h.could_be(owner, &self.public_tutors, &p.deck_changes, card)
            }
        });
        let Some((first, _)) = possible.next() else { return false };
        let last = possible.next_back().map_or(first, |(i, _)| i);
        let mut bounds = p.public_hand_span().map(|[lo, hi]| {
            if last < lo {
                [lo - 1, hi - 1]
            } else if first >= hi {
                [lo, hi]
            } else {
                [lo.min(first), (hi - 1).max(last)]
            }
        });
        let crossed = &p.hand[first..=last];
        let touches = first != last && crossed.iter().any(|h| h.public_known);
        if touches {
            let [lo, hi] = bounds.unwrap_or([first, last]);
            bounds = Some([lo.min(first), hi.max(last)]);
        }
        let mut hits = (first..=last).filter(|&i| p.hand[i].public_known && p.hand[i].card_id() == card.card_id);
        let hit = hits.next().filter(|_| touches);
        // Spending a Fairy from a known pair still guarantees one Fairy.
        // Keep the remaining names if they are interchangeable in the
        // public subsequence. Separate their identity from their buffs.
        let mut identical = true;
        let equivalent = hit.is_some_and(|start| {
            let a = &p.hand[start];
            let end = hits.next_back().unwrap_or(start);
            if end == start {
                return true;
            }
            p.hand[start..=end].iter().filter(|h| h.public_known).all(|h| {
                identical &= same_runtime(a, h);
                h.card_id() == card.card_id
                    && h.public_origin() == a.public_origin()
                    && h.fused_material_ids.is_empty()
                    && h.fusion_used_turn == a.fusion_used_turn
            })
        });
        // When paying for the play from an already counted card, the
        // other face-down cards can still be the very same pairs. A
        // confirmed transformed subject has no face-down copy tag in
        // its public snapshot, even if the engine retains its ancestry.
        let previous_pairs = if equivalent
            && p.hand_links.is_empty()
            && p.hand.iter().any(|h| {
                !h.public_known && h.copy_source.as_ref().is_some_and(|s| matches!(s.selection, CopySelection::Slot(_)))
            }) {
            pairs(&p.hand.iter().filter(|h| !h.public_known).collect::<Vec<_>>())
        } else {
            None
        };
        let p = self.pm(owner);
        if let Some(start) = hit {
            let spent = if p.hand[index].public_known { index } else { start };
            for (i, h) in p.hand.iter_mut().enumerate().take(last + 1).skip(first) {
                if h.public_known && h.card_id() == card.card_id && (!equivalent || i == spent) {
                    h.public_known = false;
                    h.public_runtime = None;
                    h.copy_source = None;
                } else if !identical && h.public_known && h.card_id() == card.card_id {
                    h.public_runtime = None;
                }
            }
            if !equivalent {
                p.hand_links = Default::default();
            }
            if let Some(row) = previous_pairs {
                p.hand_links = vec![row].into();
            }
        }
        // The caller removes exactly one card after recording the exit.
        p.hand_span = bounds.filter(|&[lo, hi]| {
            let slots = || p.hand.iter().enumerate().filter(|(i, _)| *i != index).skip(lo).take(hi - lo);
            hi > lo + 1 && slots().any(|(_, h)| h.public_known) && slots().any(|(_, h)| !h.public_known)
        });
        hit.is_some()
    }

    /// A later private return can condition a tutor. Carry the known
    /// identities into every possible interleaving instead of discarding
    /// them or using the actual order of the holder's cards.
    fn expand_hand_span(&mut self, owner: i64) {
        let p = self.p(owner);
        let Some([lo, hi]) = p.public_hand_span() else { return };
        let known: Vec<_> = p.hand[lo..hi].iter().filter(|h| h.public_known).map(|h| Shown(h.card_id())).collect();
        let first = p.hand[..lo].iter().filter(|h| !h.public_known).count();
        let hidden = p.hand.iter().filter(|h| !h.public_known).count();
        let mut rows = vec![];
        for r in 0..p.hand_links.len().max(1) {
            let (slots, exits) = HandLink::split(p.hand_links.get(r).map_or(&[], Vec::as_slice));
            let mut previous = slots.to_vec();
            previous.resize(hidden, Unpaired);
            for mask in 0usize..1 << (hi - lo) {
                if mask.count_ones() as usize != known.len() {
                    continue;
                }
                let mut row = previous[..first].to_vec();
                let mut rest = previous[first..].iter().copied();
                let mut names = known.iter().copied();
                for j in 0..hi - lo {
                    row.push(if mask & (1 << j) != 0 { names.next() } else { rest.next() }.unwrap());
                }
                row.extend(rest);
                row.extend_from_slice(exits);
                rows.push(row);
                if rows.len() > MAX_ROWS {
                    self.pm(owner).retire_hand_span();
                    return;
                }
            }
        }
        rows.sort_unstable();
        rows.dedup();
        let p = self.pm(owner);
        p.retire_hand_span();
        store_links(p, rows);
    }

    /// Private hand returns and banishes omit the target, including when
    /// it used to be a publicly generated card. Enumerate possible exits
    /// before reading the actual one. Keep the destination in the same
    /// row as the surviving names so sampling cannot duplicate a token.
    pub(super) fn private_hand_exit(&mut self, owner: i64, index: usize, to_deck: bool) -> Vec<i64> {
        self.expand_hand_span(owner);
        let p = self.p(owner);
        let any_known = p.hand.iter().any(|h| h.public_known);
        if p.hand.len() == 1 && any_known {
            return vec![p.hand[0].card_id()];
        }
        let tracked = p.hand_links.iter().flatten().any(|l| matches!(l, Shown(_)));
        if !any_known && !tracked {
            self.obscure_hand_exit(owner, index, false);
            return vec![];
        }
        let step = p.deck_changes.len();
        let mut candidates = vec![];
        let mut next = vec![];
        // If previous uncertainty has grown too wide, retain the union
        // of possible insertions, never a subset chosen by the true exit.
        for r in 0..p.hand_links.len().max(1) {
            let (slots, exits) = HandLink::split(p.hand_links.get(r).map_or(&[], Vec::as_slice));
            let mut hidden = slots.iter();
            let row: Vec<_> = p
                .hand
                .iter()
                .map(|h| if h.public_known { Shown(h.card_id()) } else { *hidden.next().unwrap_or(&Unpaired) })
                .collect();
            for (j, &cell) in row.iter().enumerate() {
                let name = if let Shown(id) = cell {
                    candidates.push(id);
                    Some(id)
                } else {
                    None
                };
                if next.len() > MAX_ROWS {
                    continue;
                }
                let mut left = row.clone();
                if let Pair(_) = left.remove(j) {
                    if let Some(peer) = left.iter_mut().find(|x| **x == cell) {
                        *peer = Unpaired;
                    }
                }
                left.extend_from_slice(exits);
                left.push(if to_deck { Returned(step, name) } else { Banished(name) });
                next.push(left);
            }
        }
        candidates.sort_unstable();
        candidates.dedup();
        if next.len() > MAX_ROWS {
            next.clear();
        }
        next.sort_unstable();
        next.dedup();
        for h in &mut self.pm(owner).hand {
            h.public_known = false;
        }
        self.obscure_hand_exit(owner, index, false);
        store_links(self.pm(owner), next);
        candidates
    }

    /// Return true when an earlier reveal can already pay for this card.
    /// Never use the exiting slot to choose one of the possible orders.
    pub(super) fn observe_linked_exit(&mut self, owner: i64, index: usize) -> bool {
        let p = self.p(owner);
        if p.hand_links.is_empty()
            && !p.hand.iter().any(|h| h.copy_source.as_ref().is_some_and(|s| matches!(s.selection, CopySelection::Slot(_))))
        {
            return false;
        }
        let id = p.hand[index].card_id();
        let hidden: Vec<_> = p.hand.iter().filter(|h| !h.public_known).collect();
        // Only combine a simple batch of pairs with ordinary later draws.
        // If other public filters distinguish the slots, retain those
        // constraints instead of misattributing a new reveal to this batch.
        if self.public_tutors.iter().any(|t| t.owner as i64 == owner)
            || hidden.iter().any(|h| h.public_runtime.as_ref().is_some_and(|r| r.deck_step.is_some()))
            || !p.hand_links.is_empty() && hidden.iter().any(|h| h.copy_source.is_some())
        {
            if !p.hand_links.is_empty() {
                self.pm(owner).hand_links = Default::default();
            }
            return false;
        }
        let mut rows = p.hand_links.to_vec();
        if rows.is_empty() {
            let Some(first) = pairs(&hidden) else { return false };
            rows.push(first);
        }
        // Prefer spending an already accounted-for duplicate when that
        // explanation is possible. A second observation of the same id
        // then does not force a second original into the posterior.
        let accounted = rows.iter().any(|row| row.contains(&Shown(id)));
        let mut next = vec![];
        for old in rows {
            let (slots, exits) = HandLink::split(&old);
            let mut row = slots.to_vec();
            if row.len() > hidden.len() {
                continue;
            }
            row.resize(hidden.len(), Unpaired);
            for (k, &cell) in row.iter().enumerate() {
                match cell {
                    Shown(other) if other != id => continue,
                    Shown(_) => {}
                    _ if accounted => continue,
                    _ => {}
                }
                let mut left = row.clone();
                if let Pair(_) = left.remove(k) {
                    if let Some(peer) = left.iter_mut().find(|x| **x == cell) {
                        *peer = Shown(id);
                    }
                }
                left.extend_from_slice(exits);
                next.push(left);
            }
        }
        next.sort_unstable();
        next.dedup();
        if next.iter().flatten().all(|&cell| cell == Unpaired) {
            next.clear();
        }
        store_links(self.pm(owner), next);
        accounted
    }
}
