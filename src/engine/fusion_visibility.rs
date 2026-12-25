//! Joint hand / material evidence. An opponent can see which card
//! fused, not the sacrificed slots (even for previously known cards).
use super::*;
use crate::eval::deck_filter_matches;
use HandLink::{Fused, Shown, Unpaired};

struct Possibilities<'a> {
    form: &'a FusionDefinition,
    result: i64,
    first: i64,
    count: usize,
    eligible_hidden: usize,
    prior_exits: Vec<HandLink>,
    rows: Vec<Vec<HandLink>>,
}

impl Possibilities<'_> {
    // One permutation describes the materials in public consumption order,
    // followed by the other face-down cards. Equal names are interchangeable.
    fn collect(&mut self, names: &mut [Option<i64>], i: usize, used_hidden: usize) {
        if self.rows.len() > super::copy_pairs::MAX_ROWS {
            return;
        }
        if i == self.count && used_hidden == 0 && !self.form.transform_results.is_empty() {
            let cards: Vec<_> = names[..i].iter().map(|id| rb().card(id.unwrap()).unwrap()).collect();
            if Engine::fusion_transform_result(self.form, &cards).map_or(self.form.card_id, |r| r.card_id) != self.result {
                return;
            }
        }
        if i == names.len() {
            let (mats, left) = names.split_at(self.count);
            let mut row: Vec<_> = left.iter().map(|id| id.map_or(Unpaired, Shown)).collect();
            row.extend_from_slice(&self.prior_exits);
            row.extend(mats.iter().enumerate().map(|(j, &id)| Fused(self.first + j as i64, id)));
            self.rows.push(row);
            return;
        }
        for j in i..names.len() {
            if names[i..j].contains(&names[j]) {
                continue;
            }
            if i < self.count
                && names[j].is_some_and(|id| !deck_filter_matches(&self.form.material_filter, rb().card(id).unwrap()))
            {
                continue;
            }
            let hidden = used_hidden + usize::from(i < self.count && names[j].is_none());
            if hidden > self.eligible_hidden {
                continue;
            }
            names.swap(i, j);
            self.collect(names, i + 1, hidden);
            names.swap(i, j);
        }
    }
}

impl Engine {
    // Revealing a subject is not a second reveal of the same public
    // grant. Its previous material records, if any, remain observable.
    fn reveal_fusion_subject(&mut self, pi: i64, index: usize) -> bool {
        let p = self.p(pi);
        let h = &p.hand[index];
        let new_subject = !h.public_known;
        let matching =
            |other: &HandCard| other.public_known && other.card_id() == h.card_id() && other.fused_material_ids.is_empty();
        let previous = if h.public_known { Some(index) } else { p.hand.iter().position(matching) };
        // An ordinary draw cannot be a previously shown token Core.
        // Copies, private movements and deck insertions can supply one.
        let from_deck = h.definition.is_collectible
            || p.deck_changes.iter().any(|op| match op {
                DeckChange::Insert { candidates, .. } => candidates.is_empty() || candidates.contains(&h.card_id()),
                DeckChange::Replace(ids) => ids.contains(&h.card_id()),
                DeckChange::Transform { card_id, .. } => *card_id == h.card_id(),
                _ => false,
            });
        let ambiguous = h.fused_material_ids.is_empty()
            && p.hand.iter().any(|other| {
                !other.public_known
                    && (from_deck || !p.hand_links.is_empty() || other.copy_source.is_some())
                    && (other.copy_source.as_deref().is_some_and(|s| s.anonymous_slot)
                        || other.could_be(pi, &self.public_tutors, &p.deck_changes, h.definition))
            });
        if let Some(i) = previous.filter(|_| ambiguous) {
            let old = &mut self.pm(pi).hand[i];
            old.public_known = false;
            old.copy_source = None;
            old.public_runtime = None;
            self.obscure_hand_exit(pi, index, true);
        } else {
            self.record_hand_reveal(pi, index, None);
        }
        let fc = &mut self.pm(pi).hand[index];
        if !fc.public_known {
            fc.public_runtime = None;
            fc.copy_source = None;
        }
        fc.public_known = true;
        new_subject || ambiguous
    }

    fn hide_fusion_materials(
        &mut self,
        pi: i64,
        subject: usize,
        def: &FusionDefinition,
        result: i64,
        selected: &[i64],
    ) -> Vec<Vec<HandLink>> {
        let p = self.p(pi);
        let eligible = |h: &HandCard| h.public_known && deck_filter_matches(&def.material_filter, h.definition);
        let known: Vec<_> =
            p.hand.iter().enumerate().filter(|(i, h)| *i != subject && eligible(h)).map(|(i, _)| i).collect();
        let linked = p.hand_links.iter().flatten().any(|c| matches!(c, Shown(_) | Fused(..)));
        if !linked && known.is_empty() {
            return vec![];
        }
        let can_draw = rb().cards.iter().any(|c| c.is_collectible && deck_filter_matches(&def.material_filter, c));
        let hidden = p.hand.iter().filter(|h| !h.public_known);
        let eligible_hidden = hidden
            .clone()
            .filter(|h| {
                h.copy_source.as_ref().map_or(can_draw, |s| {
                    s.candidate_owner.is_some()
                        || s.candidates.is_empty()
                        || s.candidates.iter().any(|&c| deck_filter_matches(&def.material_filter, c))
                })
            })
            .count();
        if !linked && known.len() == 1 && eligible_hidden == 0 {
            return vec![];
        }
        let count = selected.len();
        let hidden_count = hidden.count();
        let mut names = vec![];
        let mut keep = vec![];
        // If two of the same card were shown and one card was sacrificed,
        // at least one is still known. Only keep equivalent public copies.
        let mut groups = std::collections::BTreeMap::<i64, Vec<usize>>::new();
        for &i in &known {
            groups.entry(p.hand[i].card_id()).or_default().push(i);
        }
        for (id, group) in groups {
            let first = group[0];
            let a = &p.hand[first];
            let equivalent = p.hand[first..=*group.last().unwrap()]
                .iter()
                .filter(|h| h.public_known && h.entity_id != p.hand[subject].entity_id)
                .all(|h| {
                    h.card_id() == id
                        && h.public_origin() == a.public_origin()
                        && h.fused_material_ids.is_empty()
                        && super::copy_pairs::same_runtime(h, a)
                });
            let budget = if equivalent { group.len().min(count) } else { group.len() };
            names.extend(std::iter::repeat_n(Some(id), budget));
            keep.extend(
                group.iter().copied().filter(|&i| !selected.contains(&p.hand[i].entity_id)).take(group.len() - budget),
            );
        }
        // Reuse each previous allocation. Permutations of the same
        // surviving multiset and identical earlier exits are equivalent.
        let mut inputs = std::collections::BTreeSet::new();
        for k in 0..p.hand_links.len().max(1) {
            let (slots, tail) = HandLink::split(p.hand_links.get(k).map_or(&[], Vec::as_slice));
            let mut left = names.clone();
            left.extend(slots.iter().take(hidden_count).map(|c| if let Shown(id) = c { Some(*id) } else { None }));
            left.resize(names.len() + hidden_count, None);
            left.sort_unstable();
            inputs.insert((left, tail.to_vec()));
        }
        let mut candidates = Possibilities {
            form: def,
            result,
            first: p.next_fusion_sequence,
            count,
            eligible_hidden,
            prior_exits: vec![],
            rows: vec![],
        };
        for (mut left, tail) in inputs {
            candidates.prior_exits = tail;
            if left.len() >= count {
                candidates.collect(&mut left, 0, 0);
            }
            if candidates.rows.len() > super::copy_pairs::MAX_ROWS {
                break;
            }
        }
        let p = self.pm(pi);
        for (i, h) in p.hand.iter_mut().enumerate() {
            if !h.public_known || known.contains(&i) && !keep.contains(&i) {
                h.public_known = false;
                h.copy_source = None;
                h.public_runtime = None;
            }
        }
        if candidates.rows.len() > super::copy_pairs::MAX_ROWS {
            return vec![];
        }
        candidates.rows
    }
}

/// Save only publicly justified relations across the hand mutation.
pub(super) struct FusionView {
    links: Vec<Vec<HandLink>>,
    uncertain_order: bool,
}
impl FusionView {
    pub(super) fn finish(self, p: &mut PlayerState, subject: usize) {
        p.hand[subject].public_known = true;
        if !self.links.is_empty() {
            super::copy_pairs::store_links(p, self.links);
        }
        if p.hand.len() > 1 && self.uncertain_order {
            p.hand_span = Some([0, p.hand.len()]);
        }
    }
}

impl Engine {
    pub(super) fn prepare_fusion_view(
        &mut self,
        pi: i64,
        fidx: usize,
        def: &FusionDefinition,
        result: i64,
        selected: &[i64],
    ) -> FusionView {
        let previous_span = self.pm(pi).hand_span.take();
        let new_subject = self.reveal_fusion_subject(pi, fidx);
        let links = self.hide_fusion_materials(pi, fidx, def, result, selected);
        let hidden = self.p(pi).hand.iter().filter(|c| !c.public_known && selected.contains(&c.entity_id)).count();
        if hidden > 0 {
            self.retire_hidden_materials(pi, def, hidden);
        }
        FusionView { links, uncertain_order: previous_span.is_some() || new_subject || hidden > 0 }
    }

    fn retire_hidden_materials(&mut self, pi: i64, def: &FusionDefinition, hidden_count: usize) {
        let p = self.pm(pi);
        if !p.hand_links.is_empty() {
            p.hand_links = Default::default();
        }
        if !p.unplaced_copy_discounts.is_empty() {
            p.unplaced_copy_discounts = Default::default();
        }
        // Only the subject and material count are shown. A hidden
        // sacrifice must not tell the observer which copy survived.
        // Keep a forced token material when no collectible can qualify.
        if self.p(pi).hand.iter().any(|h| !h.public_known && (h.copy_source.is_some() || h.public_runtime.is_some())) {
            let can_draw = rb().cards.iter().any(|c| c.is_collectible && deck_filter_matches(&def.material_filter, c));
            let possible = self
                .p(pi)
                .hand
                .iter()
                .filter(|h| {
                    !h.public_known
                        && h.copy_source.as_ref().map_or(can_draw, |s| {
                            s.candidate_owner.is_some()
                                || s.candidates.is_empty()
                                || s.candidates.iter().any(|&c| deck_filter_matches(&def.material_filter, c))
                        })
                })
                .count();
            // When every hidden slot was from the same public batch and
            // the whole batch was consumed, there is no ambiguity about
            // the source. Its individual identities are still private.
            let mut hidden = self.p(pi).hand.iter().filter(|h| !h.public_known);
            let whole_group = hidden.clone().count() == hidden_count
                && hidden.next().and_then(|h| h.copy_source.as_ref()).is_some_and(|first| {
                    matches!(first.selection, CopySelection::Group(_))
                        && hidden.all(|h| h.copy_source.as_ref().is_some_and(|s| s.selection == first.selection))
                });
            if possible > 1 && !whole_group {
                for h in &mut self.pm(pi).hand {
                    if !h.public_known {
                        h.copy_source = None;
                        h.public_runtime = None;
                    }
                }
            }
        }
        for _ in 0..hidden_count {
            self.retire_tutor_matches(pi as u8, |t| {
                rb().cards
                    .iter()
                    .any(|c| t.matches_public_card(c, None, None, false) && deck_filter_matches(&def.material_filter, c))
            });
        }
    }
}
