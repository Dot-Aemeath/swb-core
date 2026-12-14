//! Restore observed hand slots, concealed cards, copy constraints and linked deck entries.
use super::*;
fn apply_hand_info(env: &mut Env, h: &mut HandCard, info: &LiveHand, turn: i64) -> Result<(), String> {
    if let Some(origin) = info.origin {
        h.origin = origin;
    }
    h.source_origin = copy_source(info.private_copy, info.from_token);
    h.spellboost_count = info.spellboost;
    h.union_burst_gauge_bonus = info.ub_bonus;
    h.fusion_used_turn = info.fusion_used.then_some(turn);
    h.public_known |= info.public_known;
    h.effect_destroy_immunity = info.effect_destroy_immunity;
    h.last_words_removed = info.last_words_removed;
    h.granted_last_words = info.granted_last_words.iter().map(LiveGrant::last_words).collect::<Result<_, _>>()?;
    h.cost_modifiers = info.cost_modifiers.iter().map(|m| m.restore_cost(env)).collect();
    if let Some(cost) = info.cost.filter(|_| info.cost_modifiers.is_empty()) {
        let delta = cost - h.current_cost();
        if delta != 0 {
            h.cost_modifiers.push(CostModifier {
                modifier_id: env.core.allocate_modifier_id(),
                mode: if delta > 0 { CostChangeMode::Add } else { CostChangeMode::Subtract },
                amount: delta.abs(),
                lifetime: ModifierLifetime::PERMANENT,
            });
        }
    }
    h.stat_modifiers = info.stat_modifiers.iter().map(|m| m.restore_stats(env)).collect();
    if let (Some(atk), Some(hp)) = (h.attack(), h.life()) {
        let attack_delta = info.atk.unwrap_or(atk) - atk;
        let health_delta = info.hp.unwrap_or(hp) - hp;
        if info.stat_modifiers.is_empty() && (attack_delta != 0 || health_delta != 0) {
            h.add_stat_modifier(StatModifier {
                modifier_id: env.core.allocate_modifier_id(),
                attack_delta,
                health_delta,
                lifetime: ModifierLifetime::PERMANENT,
            });
        }
        for k in &info.kw {
            let rt = Rt::from_name_normalized(k).ok_or_else(|| format!("unknown keyword {k}"))?;
            h.add_keyword(rt, ModifierLifetime::PERMANENT);
        }
        for k in &info.kw_removed {
            let rt = Rt::from_name_normalized(k).ok_or_else(|| format!("unknown keyword {k}"))?;
            h.remove_keyword(rt, ModifierLifetime::PERMANENT);
        }
    }
    Ok(())
}

pub(super) fn hand(
    env: &mut Env,
    s: &LiveSide,
    total: usize,
    viewer: bool,
    turn: i64,
    filler: Card,
) -> Result<Vec<HandCard>, String> {
    // Sparse public positions must never silently collapse to the front.
    // Preserve an index into the parallel details for each known card.
    let mut slots = [None; MAX_HAND];
    if !viewer
        && !s.known_hand.is_empty()
        && !s.hand.is_empty()
        && !s.known_hand.iter().map(|k| k.card).eq(s.hand.iter().copied())
    {
        return Err("opponent hand and known_hand disagree".into());
    }
    for (i, k) in s.known_hand.iter().enumerate() {
        if k.slot >= total || slots[k.slot].is_some() {
            return Err("known_hand requires unique slots inside the hand".into());
        }
        if viewer && s.hand[k.slot] != k.card {
            return Err("known_hand does not match the viewer's hand".into());
        }
        slots[k.slot] = Some((i, k.card));
    }
    if !viewer && s.known_hand.is_empty() {
        for (i, &cid) in s.hand.iter().enumerate() {
            slots[i] = Some((i, cid));
        }
    }
    let mut hand = Vec::with_capacity(total);
    for (slot, known) in slots.into_iter().take(total).enumerate() {
        let eid = env.core.state.allocate_entity_id();
        let (index, c, origin) = if viewer {
            (slot, card(s.hand[slot])?, CardOrigin::Deck)
        } else if let Some((idx, cid)) = known {
            let c = card(cid)?;
            (idx, c, origin_for_added_card(c))
        } else {
            hand.push(HandCard::new(filler, eid));
            continue;
        };
        let mut h = Engine::make_hand_card(c, eid, origin, None, &[]);
        h.public_known = known.is_some();
        if let Some(info) = s.hand_info.get(index) {
            apply_hand_info(env, &mut h, info, turn)?;
        }
        hand.push(h);
    }
    known::restore(env, &mut hand, &s.known_runtime, viewer)?;
    for (i, event) in s.deck_changes.iter().enumerate() {
        match event {
            DeckChange::Replace(ids)
            | DeckChange::Insert { candidates: ids, .. }
            | DeckChange::Exhausted { except_names: ids, .. } => {
                for &id in ids {
                    card(id)?;
                }
            }
            DeckChange::Transform { card_id, .. } => {
                card(*card_id)?;
            }
            DeckChange::Shown { card_id, through } => {
                card(*card_id)?;
                if *through == 0 || *through > i {
                    return Err("invalid deck reveal prefix".into());
                }
            }
            _ => {}
        }
    }
    if s.hidden_costs.iter().any(|r| r.deck_step.is_some_and(|i| i == 0 || i > s.deck_changes.len())) {
        return Err("invalid public draw step".into());
    }
    known::restore_hidden(env, &mut hand, &s.hidden_costs, viewer)?;
    copies::restore(env, &mut hand, &s.copy_constraints, viewer)?;
    if s.unplaced_copy_discounts.len() > hand.iter().filter(|h| !h.public_known).count()
        || s.unplaced_copy_discounts.iter().any(|&n| n <= 0)
    {
        return Err("invalid unplaced copy discounts".into());
    }
    if s.hand_span.is_some_and(|[lo, hi]| hi > hand.len() || hi.saturating_sub(lo) < 2 || hi - lo > crate::env::MAX_HAND) {
        return Err("invalid public hand span".into());
    }
    if !s.hand_links.is_empty() {
        let hidden = hand.iter().filter(|h| !h.public_known).count();
        for row in &s.hand_links {
            let (slots, exits) = HandLink::split(row);
            if slots.len() > hidden || slots.len() != HandLink::split(&s.hand_links[0]).0.len() {
                return Err("invalid hidden copy width".into());
            }
            let mut last = None;
            let mut last_material = 0;
            for exit in exits {
                match exit {
                    HandLink::Fused(seq, _) if *seq > last_material => last_material = *seq,
                    HandLink::Returned(step, id)
                        if last.is_none_or(|n| n < *step)
                            && matches!(s.deck_changes.get(*step),Some(DeckChange::Insert{candidates,..})
                            if id.is_none_or(|cid| candidates.contains(&cid))) =>
                    {
                        last = Some(*step)
                    }
                    HandLink::Banished(id) => {
                        if let Some(cid) = id {
                            card(*cid)?;
                        }
                    }
                    _ => return Err("invalid hidden hand exit".into()),
                }
            }
            for link in slots {
                match link {
                    HandLink::Pair(_) if row.iter().filter(|v| *v == link).count() != 2 => {
                        return Err("a copy pair needs two positions".into())
                    }
                    HandLink::Shown(id) => {
                        card(*id)?;
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(hand)
}
pub(super) fn deck(env: &mut Env, s: &LiveSide, viewer: bool, filler: Card) -> Result<Vec<DeckEntry>, String> {
    let deck: Vec<Card> = if viewer { ids(&s.deck)? } else { vec![filler; s.deck_count] };
    let mut deck: Vec<_> = deck.into_iter().map(DeckEntry::plain).collect();
    if viewer && !s.deck_info.is_empty() {
        if s.deck_info.len() != deck.len() {
            return Err("deck_info must match deck".into());
        }
        for (entry, info) in deck.iter_mut().zip(&s.deck_info) {
            if let Some(info) = info {
                entry.mods = Some(Box::new(DeckMods {
                    spellboost_count: info.spellboost,
                    cost_modifiers: info.cost_modifiers.iter().map(|m| m.restore_cost(env)).collect(),
                    stat_modifiers: info.stat_modifiers.iter().map(|m| m.restore_stats(env)).collect(),
                }));
            }
        }
    }
    Ok(deck)
}
