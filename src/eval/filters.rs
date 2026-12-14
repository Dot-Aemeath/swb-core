//! Definition, zone and event predicates. Each caller chooses which
//! representation it can legitimately inspect.
use super::*;

/// `DeckFilter.keyword`: an ability keyword of the card definition.
fn deck_keyword_ok(f: &DeckFilter, card: Card) -> bool {
    f.keyword.as_ref().is_none_or(|k| ability_value_in(card, k))
}

pub fn deck_filter_matches(f: &DeckFilter, card: Card) -> bool {
    deck_keyword_ok(f, card)
        && f.card_type.as_ref().is_none_or(|t| **t == *card.card_type)
        && f.class_id.is_none_or(|c| c == card.class_id)
        && f.class_name.as_ref().is_none_or(|c| **c == *card.class_name)
        && f.cost_min.is_none_or(|c| card.cost >= c)
        && f.cost_max.is_none_or(|c| card.cost <= c)
        && (f.costs.is_empty() || f.costs.contains(&card.cost))
        && f.card_id.is_none_or(|c| c == card.card_id)
        && (f.card_ids.is_empty() || f.card_ids.contains(&card.card_id))
        && f.card_name.as_ref().is_none_or(|n| **n == *card.name)
        && f.tribe_id.is_none_or(|t| t == card.tribe_id)
        && f.tribe_name.as_ref().is_none_or(|t| **t == *card.tribe_name)
        && f.life_min.is_none_or(|m| card.life.is_some_and(|l| l >= m))
        && f.life_max.is_none_or(|m| card.life.is_some_and(|l| l <= m))
}

/// `DeckFilter.matches(entry)` for a deck entry (a `DeckCard` reports its
/// runtime `cost` / `life`).
pub fn deck_filter_matches_entry(f: &DeckFilter, e: &DeckEntry) -> bool {
    let card = e.card;
    // `cost_basis: "base"` matches costs on the printed cost.
    let cost = if f.base_cost { card.cost } else { e.cost() };
    let life = e.life();
    deck_keyword_ok(f, card)
        && f.card_type.as_ref().is_none_or(|t| **t == *card.card_type)
        && f.class_id.is_none_or(|c| c == card.class_id)
        && f.class_name.as_ref().is_none_or(|c| **c == *card.class_name)
        && f.cost_min.is_none_or(|c| cost >= c)
        && f.cost_max.is_none_or(|c| cost <= c)
        && (f.costs.is_empty() || f.costs.contains(&cost))
        && f.card_id.is_none_or(|c| c == card.card_id)
        && (f.card_ids.is_empty() || f.card_ids.contains(&card.card_id))
        && f.card_name.as_ref().is_none_or(|n| **n == *card.name)
        && f.tribe_id.is_none_or(|t| t == card.tribe_id)
        && f.tribe_name.as_ref().is_none_or(|t| **t == *card.tribe_name)
        && f.life_min.is_none_or(|m| life.is_some_and(|l| l >= m))
        && f.life_max.is_none_or(|m| life.is_some_and(|l| l <= m))
}

/// `HandFilter.matches(card)` where `cost` is `current_cost` for hand cards.
pub fn hand_filter_matches_def(f: &HandFilter, def: Card, cost: i64) -> bool {
    f.card_type.as_ref().is_none_or(|t| **t == *def.card_type)
        && f.class_id.is_none_or(|c| c == def.class_id)
        && f.class_name.as_ref().is_none_or(|c| **c == *def.class_name)
        && f.cost_min.is_none_or(|c| cost >= c)
        && f.cost_max.is_none_or(|c| cost <= c)
        && f.card_id.is_none_or(|c| c == def.card_id)
        && !f.exclude_card_ids.contains(&def.card_id)
        && f.card_name.as_ref().is_none_or(|n| **n == *def.name)
        && f.tribe_id.is_none_or(|t| t == def.tribe_id)
        && f.tribe_name.as_ref().is_none_or(|t| **t == *def.tribe_name)
        && f.keyword.as_ref().is_none_or(|k| ability_value_in(def, k))
}

pub fn hand_filter_matches_card(f: &HandFilter, def: Card) -> bool {
    hand_filter_matches_def(f, def, def.cost)
}

pub fn hand_filter_matches_hand(f: &HandFilter, card: &HandCard) -> bool {
    hand_filter_matches_def(f, card.definition, card.current_cost())
}

fn tribe_matches(card: Card, unit: Option<&Unit>, id: Option<i64>, name: Option<&Str>) -> bool {
    id.is_none_or(|t| unit.map_or_else(|| t == card.tribe_id, |u| u.has_tribe_id(t)))
        && name.is_none_or(|t| unit.map_or_else(|| **t == *card.tribe_name, |u| u.has_tribe_name(t)))
}

fn board_filter_def_with(f: &BoardFilter, card: Card, card_type: &str, cost: i64, unit: Option<&Unit>) -> bool {
    f.card_type.as_ref().is_none_or(|t| **t == *card_type)
        && f.class_id.is_none_or(|c| c == card.class_id)
        && f.class_name.as_ref().is_none_or(|c| **c == *card.class_name)
        && f.cost_min.is_none_or(|c| cost >= c)
        && f.cost_max.is_none_or(|c| cost <= c)
        && f.card_id.is_none_or(|c| c == card.card_id)
        && f.card_name.as_ref().is_none_or(|n| **n == *card.name)
        && tribe_matches(card, unit, f.tribe_id, f.tribe_name.as_ref())
        && f.exclude_tribe_name.as_ref().is_none_or(|t| !tribe_matches(card, unit, None, Some(t)))
}

pub fn board_filter_matches_card(f: &BoardFilter, card: Card) -> bool {
    board_filter_def_with(f, card, &card.card_type, card.cost, None)
        && f.keyword.as_ref().is_none_or(|k| ability_value_in(card, k))
}

pub fn board_filter_matches_entity(f: &BoardFilter, e: &BoardCard) -> bool {
    if !board_filter_def_with(f, e.definition(), e.effective_card_type(), e.effective_base_cost(), e.as_unit()) {
        return false;
    }
    let unit = e.as_unit();
    if let Some(k) = &f.keyword {
        match unit {
            Some(u) if u.has_keyword(k) => {}
            _ => return false,
        }
    }
    let evolved = unit.is_some_and(|u| u.evolved);
    if let Some(v) = f.evolved {
        if evolved != v {
            return false;
        }
    }
    let sevolved = unit.is_some_and(|u| u.super_evolved);
    if let Some(v) = f.super_evolved {
        if sevolved != v {
            return false;
        }
    }
    if let Some(v) = f.damaged {
        match unit {
            None => return false,
            Some(u) => {
                if (u.health < u.max_health) != v {
                    return false;
                }
            }
        }
    }
    if let Some(v) = f.attacked_this_turn {
        match unit {
            None => return false,
            Some(u) => {
                if (u.attacks_remaining < u.attacks_per_turn()) != v {
                    return false;
                }
            }
        }
    }
    true
}

/// `EventCardFilter.matches(definition, event_source, event_keywords, ...)`.
/// `source_cost`: `getattr(event_source, "current_cost", definition.cost)`;
/// `source_kw`: `has_keyword` of the event source if it has one.
pub struct EventSourceView<'a> {
    pub unit: Option<&'a Unit>,
    pub current_cost: Option<i64>,
    pub has_keyword: Option<&'a dyn Fn(&str) -> bool>,
    /// Card type of the event source when it differs from the printed one
    /// (a crystallized follower is an amulet on the board).
    pub card_type: Option<&'a str>,
}

pub fn event_filter_matches(
    f: &EventCardFilter,
    def: Option<Card>,
    source: &EventSourceView,
    event_keywords: Option<&[Str]>,
    enhanced: bool,
    cost_changed: bool,
) -> bool {
    let def = match def {
        None => return false,
        Some(d) => d,
    };
    let current_cost = source.current_cost.unwrap_or(def.cost);
    if !(f.card_type.as_ref().is_none_or(|t| **t == *source.card_type.unwrap_or(&def.card_type))
        && f.class_id.is_none_or(|c| c == def.class_id)
        && f.class_name.as_ref().is_none_or(|c| **c == *def.class_name)
        && tribe_matches(def, source.unit, f.tribe_id, f.tribe_name.as_ref())
        && f.cost_min.is_none_or(|c| def.cost >= c)
        && f.cost_max.is_none_or(|c| def.cost <= c)
        && (f.current_costs.is_empty() || f.current_costs.contains(&current_cost))
        && f.card_id.is_none_or(|c| c == def.card_id)
        && f.card_name.as_ref().is_none_or(|n| **n == *def.name)
        && f.enhanced.is_none_or(|e| e == enhanced)
        && f.cost_changed.is_none_or(|c| c == cost_changed))
    {
        return false;
    }
    let kw = match &f.keyword {
        None => return true,
        Some(k) => k,
    };
    let canonical = normalize_name(kw);
    if let Some(ks) = event_keywords {
        return ks.iter().any(|k| normalize_name(k) == canonical);
    }
    if let Some(h) = source.has_keyword {
        return h(canonical);
    }
    def.keywords.iter().any(|k| normalize_name(k) == canonical)
}
