//! A public name does not imply public hand buffs. Export only tracked
//! evidence and remap its modifier IDs after rebuilding the visible state.
use super::*;

/// A rule can discount a face-down draw without identifying its name.
/// Copies and revealed cards have separate evidence records.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Hash)]
pub struct LiveHiddenCost {
    pub slot: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck_step: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tutor_source: Option<i64>,
    pub cost_modifiers: Vec<LiveModifier<LiveCost>>,
}

pub(in crate::search) fn hidden_costs(hand: &[HandCard], viewer: i64) -> Vec<LiveHiddenCost> {
    hand.iter()
        .enumerate()
        .filter_map(|(slot, h)| {
            if h.public_known || h.copy_source.is_some() || h.public_runtime.is_none() {
                return None;
            }
            let cost_modifiers: Vec<_> = h.public_cost_modifiers().map(|m| LiveModifier::cost(m, viewer)).collect();
            let tutor_source = h.public_runtime.as_deref().and_then(|r| r.tutor_source);
            let deck_step = h.public_runtime.as_deref().and_then(|r| r.deck_step);
            (!cost_modifiers.is_empty() || deck_step.is_some()).then_some(LiveHiddenCost {
                slot,
                tutor_source,
                deck_step,
                cost_modifiers,
            })
        })
        .collect()
}

pub(super) fn restore_hidden(
    env: &mut Env,
    hand: &mut [HandCard],
    records: &[LiveHiddenCost],
    viewer: bool,
) -> Result<(), String> {
    for r in records {
        let h = hand
            .get_mut(r.slot)
            .filter(|h| !h.public_known && h.copy_source.is_none() && h.public_runtime.is_none())
            .ok_or_else(|| format!("invalid hidden_costs at slot {}", r.slot))?;
        if r.cost_modifiers.is_empty() && r.deck_step.is_none() {
            return Err("hidden_costs needs a cost change or a draw step".into());
        }
        if !viewer {
            h.cost_modifiers = r.cost_modifiers.iter().map(|m| m.restore_cost(env)).collect();
        }
        h.public_runtime_mut().modifier_ids = match_costs(h, &r.cost_modifiers, r.slot)?;
        h.public_runtime_mut().tutor_source = r.tutor_source.map(card).transpose()?.map(|c| c.card_id);
        h.public_runtime_mut().deck_step = r.deck_step;
    }
    Ok(())
}

fn match_costs(h: &HandCard, modifiers: &[LiveModifier<LiveCost>], slot: usize) -> Result<Vec<i64>, String> {
    let mut costs = h.cost_modifiers.iter();
    modifiers
        .iter()
        .map(|value| {
            costs
                .find(|m| LiveModifier::cost(m, 0) == *value)
                .map(|m| m.modifier_id)
                .ok_or_else(|| format!("unmatched public cost modifier at slot {slot}"))
        })
        .collect()
}

/// Match the public subsequence of an already restored hand. Never apply
/// visible modifiers again or promote unrelated private changes.
pub(super) fn match_modifiers(
    h: &HandCard,
    costs: &[LiveModifier<LiveCost>],
    stats: &[LiveModifier<LiveStats>],
    slot: usize,
) -> Result<Vec<i64>, String> {
    let mut ids = match_costs(h, costs, slot)?;
    let mut actual = h.stat_modifiers.iter();
    for value in stats {
        let m = actual
            .find(|m| LiveModifier::stats(m, 0) == *value)
            .ok_or_else(|| format!("unmatched public stat modifier at slot {slot}"))?;
        ids.push(m.modifier_id);
    }
    Ok(ids)
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct LiveKnownRuntime {
    pub slot: usize,
    pub card: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertainty: Option<HandUncertainty>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<CardOrigin>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kw: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub one_of_kw: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub last_words_removed: bool,
}

pub(super) fn view(h: &HandCard, slot: usize, viewer: i64) -> Option<LiveKnownRuntime> {
    if !h.public_known {
        return None;
    }
    let origin = h.public_origin();
    let origin = (origin != origin_for_added_card(h.definition)).then_some(origin);
    let (spellboost, evolutions, union_bonus) =
        h.public_runtime.as_ref().map_or((0, 0, 0), |r| (r.spellboost, r.evolutions, r.union_bonus));
    let cost_modifiers: Vec<_> = h.public_cost_modifiers().map(|m| LiveModifier::cost(m, viewer)).collect();
    let stat_modifiers: Vec<_> = h.public_stat_modifiers().map(|m| LiveModifier::stats(m, viewer)).collect();
    let a = h.public_runtime.as_ref().map(|r| r.abilities).unwrap_or_default();
    let uncertainty = h.public_runtime.as_ref().map(|r| r.uncertainty).filter(|u| *u != Default::default());
    if uncertainty.is_none()
        && origin.is_none()
        && cost_modifiers.is_empty()
        && stat_modifiers.is_empty()
        && (spellboost, evolutions, union_bonus) == (0, 0, 0)
        && a == Default::default()
    {
        return None;
    }
    Some(LiveKnownRuntime {
        slot,
        card: h.card_id(),
        origin,
        spellboost,
        evolutions,
        union_bonus,
        uncertainty,
        cost_modifiers,
        stat_modifiers,
        kw: rt_names_sorted(a.added).into_iter().map(String::from).collect(),
        one_of_kw: rt_names_sorted(a.one_of).into_iter().map(String::from).collect(),
        last_words_removed: a.last_words_removed,
    })
}

fn keywords(names: &[String]) -> Result<u16, String> {
    let mut mask = 0;
    for name in names {
        let rt = Rt::from_name_normalized(name).ok_or_else(|| format!("unknown public keyword {name}"))?;
        if mask & rt.bit() != 0 {
            return Err(format!("duplicate public keyword {name}"));
        }
        mask |= rt.bit();
    }
    Ok(mask)
}

pub(super) fn restore(
    env: &mut Env,
    hand: &mut [HandCard],
    records: &[LiveKnownRuntime],
    viewer: bool,
) -> Result<(), String> {
    for r in records {
        let h = hand
            .get_mut(r.slot)
            .filter(|h| h.public_known && h.card_id() == r.card)
            .ok_or_else(|| format!("known_runtime needs a matching public card at slot {}", r.slot))?;
        let abilities = PublicHandAbilities {
            added: keywords(&r.kw)?,
            one_of: keywords(&r.one_of_kw)?,
            last_words_removed: r.last_words_removed,
        };
        if h.public_runtime.is_some()
            || abilities.one_of.count_ones() == 1
            || (!h.definition.is_follower && (!r.stat_modifiers.is_empty() || abilities != Default::default()))
        {
            return Err(format!("invalid known_runtime for slot {}", r.slot));
        }
        if viewer
            && (abilities.added & !h.effective_rt() != 0
                || (abilities.last_words_removed && !h.last_words_removed)
                || (abilities.one_of != 0 && abilities.one_of & h.effective_rt() == 0))
        {
            return Err(format!("known_runtime contradicts own abilities at slot {}", r.slot));
        }
        if !viewer {
            if let Some(origin) = r.origin {
                if matches!(origin, CardOrigin::PrivateTransform | CardOrigin::PrivateGrant) {
                    return Err(format!("private origin in known_runtime at slot {}", r.slot));
                }
                h.origin = origin;
            }
            h.cost_modifiers = r.cost_modifiers.iter().map(|m| m.restore_cost(env)).collect();
            h.stat_modifiers = r.stat_modifiers.iter().map(|m| m.restore_stats(env)).collect();
            h.spellboost_count = r.spellboost;
            h.evolutions_while_in_hand = r.evolutions;
            h.union_burst_gauge_bonus = r.union_bonus;
        }
        let modifier_ids = match_modifiers(h, &r.cost_modifiers, &r.stat_modifiers, r.slot)?;
        *h.public_runtime_mut() = PublicHandRuntime {
            abilities,
            uncertainty: r.uncertainty.unwrap_or_default(),
            modifier_ids,
            spellboost: r.spellboost,
            evolutions: r.evolutions,
            union_bonus: r.union_bonus,
            tutor_source: None,
            deck_step: None,
        };
    }
    Ok(())
}
