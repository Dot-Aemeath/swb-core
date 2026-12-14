//! Constraints on hidden cards inferred from public tutor actions.
use super::*;

impl Engine {
    pub fn record_public_tutor(&mut self, pi: i64, df: &DeckFilter) {
        let source_card = self.state.effect_stack.last().map_or(0u16, |f| f.source_card.public_token());
        self.record_tutor_with_source(pi, df, source_card, None, self.p(pi).deck_step());
    }

    pub(crate) fn record_tutor_with_source(
        &mut self,
        pi: i64,
        df: &DeckFilter,
        source_card: u16,
        distinct_group: Option<usize>,
        deck_step: usize,
    ) {
        let card_type_mask = match df.card_type.as_deref() {
            Some("随从") => 0x01,
            Some("法术") => 0x02,
            Some("护符") => 0x04,
            _ => 0x08,
        };
        let class_id = if let Some(cid) = df.class_id {
            cid.clamp(0, 7) as u8
        } else if let Some(cname) = df.class_name.as_deref() {
            crate::engine::CLASS_NAMES.iter().position(|&n| n == cname).map_or(255u8, |i| i as u8)
        } else {
            255u8
        };
        let mut costs_mask: u16 = 0;
        for &c in &df.costs {
            if (0..16).contains(&c) {
                costs_mask |= 1u16 << (c as u32);
            }
        }
        let (cost_min, cost_max) = if !df.costs.is_empty() {
            let mn = df.costs.iter().copied().min().unwrap_or(0).clamp(0, 254) as u8;
            let mx = df.costs.iter().copied().max().unwrap_or(254).clamp(0, 254) as u8;
            (mn, mx)
        } else {
            (df.cost_min.map_or(255, |v| v.clamp(0, 254) as u8), df.cost_max.map_or(255, |v| v.clamp(0, 254) as u8))
        };
        let life_min = df.life_min.map_or(255, |v| v.clamp(0, 254) as u8);
        let life_max = df.life_max.map_or(255, |v| v.clamp(0, 254) as u8);
        let exact_card = df.card_id.and_then(|cid| rb().card(cid)).map_or(0u16, |card| card.public_token());
        let card_id_tokens: Vec<u16> =
            df.card_ids.iter().filter_map(|&cid| rb().card(cid).map(|card| card.public_token())).collect();
        let tribe_id = df.tribe_id.map_or(-1i16, |t| t.clamp(-1, i16::MAX as i64) as i16);
        let has_tribe = df.tribe_id.is_some() || df.tribe_name.is_some();
        let has_kw = df.keyword.is_some();
        let has_exact = df.card_id.is_some();
        let has_list_or_name = !df.card_ids.is_empty() || df.card_name.is_some();
        let has_life = df.life_min.is_some() || df.life_max.is_some();
        let flags = 0x01u8
            | ((has_tribe as u8) << 1)
            | ((has_kw as u8) << 2)
            | ((has_exact as u8) << 3)
            | ((has_list_or_name as u8) << 4)
            | ((df.base_cost as u8) << 5)
            | (((!df.costs.is_empty()) as u8) << 6)
            | ((has_life as u8) << 7);
        hist_mut(&mut self.public_tutors).push(PublicTutorConstraint {
            owner: pi.clamp(0, 1) as u8,
            deck_step,
            distinct_group,
            source_card,
            card_type_mask,
            class_id,
            cost_min,
            cost_max,
            costs_mask,
            life_min,
            life_max,
            flags,
            exact_card,
            card_id_tokens,
            card_name: df.card_name.clone(),
            tribe_id,
            tribe_name: df.tribe_name.clone(),
            keyword: df.keyword.clone(),
            base_cost: df.base_cost,
        });
    }

    pub fn discharge_public_tutor(
        &mut self,
        owner: u8,
        card: Card,
        played_base_cost: Option<i64>,
        played_source_cost: Option<i64>,
        cost_changed: bool,
    ) {
        self.retire_tutor_matches(owner, |t| {
            t.matches_public_card(card, played_base_cost, played_source_cost, cost_changed)
        });
    }

    pub(super) fn clear_tutor_evidence(&mut self, owner: i64) {
        if self.public_tutors.iter().any(|t| i64::from(t.owner) == owner) {
            hist_mut(&mut self.public_tutors).retain(|t| i64::from(t.owner) != owner);
        }
    }

    /// A single exit can have used any compatible draw. Of two nested
    /// predicates only the weaker one remains guaranteed. If the predicates
    /// are incomparable, retire one of each rather than guessing a slot.
    pub(super) fn retire_tutor_matches(&mut self, owner: u8, applies: impl Fn(&PublicTutorConstraint) -> bool) {
        if self.public_tutors.is_empty() {
            return;
        }
        let matches: Vec<_> =
            self.public_tutors.iter().enumerate().filter(|(_, t)| t.owner == owner && applies(t)).collect();
        if matches.is_empty() {
            return;
        }
        if matches.len() == 1 || matches.iter().all(|(_, t)| *t == matches[0].1) {
            let pos = matches[0].0;
            hist_mut(&mut self.public_tutors).remove(pos);
            return;
        }
        let subset = |a: &PublicTutorConstraint, b: &PublicTutorConstraint| {
            a == b
                || rb()
                    .cards
                    .iter()
                    .all(|c| !a.matches_public_card(c, None, None, false) || b.matches_public_card(c, None, None, false))
        };
        let remove: Vec<_> = matches
            .iter()
            .filter_map(|&(i, t)| {
                let redundant =
                    matches.iter().any(|&(j, other)| j != i && subset(other, t) && (j < i || !subset(t, other)));
                (!redundant).then_some(i)
            })
            .collect();
        for i in remove.into_iter().rev() {
            hist_mut(&mut self.public_tutors).remove(i);
        }
    }
}
