//! Priors for opposing face-down copies. Slot links come from the publicly
//! specified order, groups from a single without-replacement effect. Neither
//! game entity IDs nor the private outcome are serialized.
use super::*;
use std::sync::Arc;

impl LiveCopyRuntime {
    fn restore(&self, source: i64, env: &mut Env) -> Result<CopyRuntime, String> {
        if self.spellboost < 0 || self.kw.iter().any(|k| self.kw_removed.contains(k)) {
            return Err("invalid copied card modifiers".into());
        }
        let replacement = self.replacement.map(card).transpose()?;
        if replacement.is_some_and(|target| {
            !bundle().listeners_for(source).iter().any(|l| {
                l.event == crate::types::EventType::Spellboosted
                    && l.operations.iter().any(|op| op.kind == EffectKind::Transform && op.card_id == Some(target.card_id))
            })
        }) {
            return Err("invalid transformation of copied card".into());
        }
        let mut r = CopyRuntime {
            mods: DeckMods {
                cost_modifiers: self.cost_modifiers.iter().map(|m| m.restore_cost(env)).collect(),
                stat_modifiers: self.stat_modifiers.iter().map(|m| m.restore_stats(env)).collect(),
                spellboost_count: self.spellboost,
            },
            gauge_bonus: self.ub_bonus,
            uncertain_cost: self.uncertain_cost,
            added: self.kw.iter().fold(0, |a, k| a | k.bit()),
            removed: self.kw_removed.iter().fold(0, |a, k| a | k.bit()),
            last_words_removed: self.last_words_removed,
            effect_destroy_immunity: self.effect_destroy_immunity,
            granted_last_words: self.granted_last_words.iter().map(LiveGrant::last_words).collect::<Result<_, _>>()?,
            material_refs: self.material_refs.clone(),
            fusion_used_turn: self.fusion_used_turn,
            replacement,
        };
        r.clear_ids();
        Ok(r)
    }
}

/// Candidate material sequences refer to the same public records that
/// populate fusions and spent_materials. Validate only after both sides load.
pub(super) fn validate_material_refs(env: &Env) -> Result<(), String> {
    for h in &env.core.p(1).hand {
        let Some(s) = &h.copy_source else { continue };
        for r in &s.candidate_runtime {
            for (i, &(other, seq)) in r.material_refs.iter().enumerate() {
                if seq < 1
                    || r.material_refs[..i].contains(&(other, seq))
                    || !env.core.p(i64::from(other)).fusion_materials.iter().any(|m| m.consumed_sequence == seq)
                {
                    return Err("invalid copied material sequence".into());
                }
            }
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Hash)]
pub struct LiveCopyConstraint {
    /// Omitted for a transformation with an unknown target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<usize>,
    /// One entry per possible physical source, including duplicates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidate_runtime: Vec<LiveCopyRuntime>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidate_exits: Vec<Vec<usize>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folded_discount: Option<i64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub exact_enemy_copy: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_viewer: bool,
    /// The recipient can track an enemy-deck copy, but not its candidate pool.
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_opponent: bool,
    /// Only the recipient may know the slot of a private transformation.
    #[serde(default, skip_serializing_if = "is_false")]
    pub anonymous_slot: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anonymous_width: Option<usize>,
    /// Previously known cards indexed within the original hidden range.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub known_before: Vec<(usize, i64)>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub transformed: bool,
    /// First remaining slot from this invocation, or an earlier copied slot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_as: Option<usize>,
    /// Public opportunities. No indication that the face-down card actually received them.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub spellboost: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub evolutions: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub union_bonus: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cost_modifiers: Vec<LiveModifier<LiveCost>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stat_modifiers: Vec<LiveModifier<LiveStats>>,
}

pub(in crate::search) fn constraints(hand: &[HandCard], viewer: i64, own: bool) -> Vec<LiveCopyConstraint> {
    let mut result = Vec::new();
    for (slot, h) in hand.iter().enumerate() {
        let Some(s) = h.copy_source.as_deref().filter(|_| !h.public_known) else { continue };
        let (group, same_as) = match s.selection {
            CopySelection::Group(_) => (
                hand.iter().position(|other| {
                    !other.public_known && other.copy_source.as_deref().is_some_and(|x| x.selection == s.selection)
                }),
                None,
            ),
            CopySelection::Slot(eid) => {
                (None, hand[..slot].iter().position(|other| other.entity_id == eid && !other.public_known))
            }
            CopySelection::Independent => (None, None),
        };
        let from_viewer = s.candidate_owner == Some(viewer);
        let candidates = if s.candidate_owner.is_none() || from_viewer {
            s.candidates.iter().map(|c| c.card_id).collect()
        } else {
            vec![]
        };
        result.push(LiveCopyConstraint {
            slot: (own || !s.anonymous_slot).then_some(slot),
            from_opponent: own && s.candidate_owner == Some(1 - viewer),
            anonymous_slot: own && s.anonymous_slot,
            anonymous_width: s.anonymous_width,
            known_before: s.known_before.clone(),
            candidates,
            from_viewer,
            group,
            same_as,
            candidate_runtime: if from_viewer && !own {
                s.candidate_runtime.iter().map(|r| LiveCopyRuntime::view(r, viewer)).collect()
            } else {
                vec![]
            },
            candidate_exits: if from_viewer && !own { s.candidate_exits.clone() } else { vec![] },
            folded_discount: s.folded_discount,
            exact_enemy_copy: s.exact_enemy_copy,
            transformed: !s.exact_enemy_copy && matches!(h.origin, CardOrigin::Transformed | CardOrigin::PrivateTransform),
            spellboost: s.public_boosts,
            evolutions: (h.evolutions_while_in_hand - s.evolutions_base).max(0),
            union_bonus: h.public_runtime.as_ref().map_or(0, |r| r.union_bonus),
            cost_modifiers: h.public_cost_modifiers().map(|m| LiveModifier::cost(m, viewer)).collect(),
            stat_modifiers: h.public_stat_modifiers().map(|m| LiveModifier::stats(m, viewer)).collect(),
        });
    }
    // Even the order of records must not expose an anonymous target.
    result.sort_by_key(|r| r.slot.unwrap_or(usize::MAX));
    result
}

pub(super) fn restore(
    env: &mut Env,
    hand: &mut [HandCard],
    records: &[LiveCopyConstraint],
    own: bool,
) -> Result<(), String> {
    if records.is_empty() {
        return Ok(());
    }
    if records.len() > hand.len() || records.iter().filter(|r| r.slot.is_none()).count() > 1 {
        return Err("too many copy constraints".into());
    }
    for r in records {
        if (own && r.slot.is_none())
            || (!own && (r.from_opponent || r.anonymous_slot))
            || (r.from_opponent && (r.from_viewer || !r.candidates.is_empty()))
            || (r.anonymous_slot && !r.transformed)
        {
            return Err("invalid copy visibility".into());
        }
        if r.exact_enemy_copy && (r.transformed || r.slot.is_none() || !(r.from_viewer || r.from_opponent))
            || !r.candidate_runtime.is_empty() && (own || !r.from_viewer || r.candidates.len() != r.candidate_runtime.len())
        {
            return Err("invalid copied card candidate states".into());
        }
        if r.folded_discount.is_some_and(|n| n <= 0 || !r.exact_enemy_copy || r.same_as.is_some() || r.group.is_some()) {
            return Err("invalid folded copy discount".into());
        }
        if !r.candidate_exits.is_empty()
            && (own
                || r.group.is_none()
                || !r.from_viewer
                || !r.exact_enemy_copy
                || !CopySource::valid_exits(r.candidates.len(), &r.candidate_exits))
        {
            return Err("invalid copy group exits".into());
        }
        if r.anonymous_width.is_some_and(|w| w == 0 || (r.slot.is_some() && !r.anonymous_slot)) {
            return Err("invalid private transformation width".into());
        }
        if !r.known_before.is_empty() {
            let width = r.anonymous_width.ok_or("missing private transformation width")?;
            if !r.transformed
                || width > hand.iter().filter(|h| !h.public_known).count()
                || r.known_before.windows(2).any(|p| p[0].0 >= p[1].0)
                || r.known_before.iter().any(|&(k, id)| k >= width || card(id).is_err())
            {
                return Err("invalid prior hand identities".into());
            }
        }
        let i = r
            .slot
            .or_else(|| {
                hand.iter().enumerate().position(|(i, h)| {
                    !h.public_known && h.public_runtime.is_none() && !records.iter().any(|other| other.slot == Some(i))
                })
            })
            .ok_or("no unassigned position for anonymous transform")?;
        if i >= hand.len()
            || hand[i].public_known
            || hand[i].copy_source.is_some()
            || hand[i].public_runtime.is_some()
            || r.spellboost < 0
            || r.evolutions < 0
            || (r.slot.is_none() && !r.transformed)
        {
            return Err(format!("invalid copy constraint at slot {i}"));
        }
        let selection = match (r.group, r.same_as) {
            (None, None) => CopySelection::Independent,
            (None, Some(j)) if j < i && !hand[j].public_known && r.slot.is_some() => CopySelection::Slot(hand[j].entity_id),
            (Some(j), None) if j <= i && r.slot.is_some() => {
                let anchor = records.iter().find(|x| x.slot == Some(j)).ok_or("missing copy group anchor")?;
                if anchor.group != Some(j)
                    || anchor.candidates != r.candidates
                    || anchor.from_viewer != r.from_viewer
                    || anchor.from_opponent != r.from_opponent
                    || anchor.candidate_exits != r.candidate_exits
                    || (!r.candidates.is_empty()
                        && records.iter().filter(|x| x.group == Some(j)).count() + r.candidate_exits.len()
                            > r.candidates.len())
                {
                    return Err(format!("invalid copy group at slot {i}"));
                }
                CopySelection::Group(hand[j].entity_id)
            }
            _ => return Err(format!("invalid copy link at slot {i}")),
        };
        let h = &mut hand[i];
        let boosts = if h.definition.has_ability(crate::kw::AbilityKeyword::Spellboost) { r.spellboost } else { 0 };
        if own {
            // hand_info already supplied the real stats and the combined
            // burst gauge. Split out the visible increments without applying
            // them to the card twice.
            if boosts > h.spellboost_count || r.evolutions > h.union_burst_gauge_bonus.saturating_sub(r.union_bonus) {
                return Err(format!("copy increments exceed hand info at slot {i}"));
            }
            h.evolutions_while_in_hand = r.evolutions;
            h.union_burst_gauge_bonus -= r.evolutions;
        } else {
            h.origin = if r.transformed { CardOrigin::Transformed } else { CardOrigin::Generated };
            h.source_origin = Some(CardOrigin::Unknown);
            h.spellboost_count = boosts;
            h.evolutions_while_in_hand = r.evolutions;
            h.union_burst_gauge_bonus = r.union_bonus;
            h.cost_modifiers = r.cost_modifiers.iter().map(|m| m.restore_cost(env)).collect();
            h.stat_modifiers = r.stat_modifiers.iter().map(|m| m.restore_stats(env)).collect();
        }
        h.copy_source = Some(Arc::new(CopySource {
            selection,
            candidates: ids(&r.candidates)?,
            candidate_runtime: r
                .candidate_runtime
                .iter()
                .zip(&r.candidates)
                .map(|(state, &id)| state.restore(id, env))
                .collect::<Result<_, _>>()?,
            candidate_exits: r.candidate_exits.clone(),
            folded_discount: r.folded_discount,
            exact_enemy_copy: r.exact_enemy_copy || (!r.transformed && (r.from_viewer || r.from_opponent)),
            candidate_owner: if r.from_opponent { Some(1) } else { r.from_viewer.then_some(0) },
            anonymous_slot: r.slot.is_none() || r.anonymous_slot,
            modifier_floor: env.core.next_modifier_id,
            anonymous_width: r.anonymous_width,
            known_before: r.known_before.clone(),
            public_boosts: r.spellboost,
            evolutions_base: 0,
        }));
        let modifier_ids = known::match_modifiers(h, &r.cost_modifiers, &r.stat_modifiers, i)?;
        if !modifier_ids.is_empty() || r.union_bonus != 0 {
            *h.public_runtime_mut() = PublicHandRuntime { modifier_ids, union_bonus: r.union_bonus, ..Default::default() };
        }
    }
    Ok(())
}
