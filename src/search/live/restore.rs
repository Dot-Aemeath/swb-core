//! Rebuild one player from visible facts. Preserve allocation order across zones.
use super::*;
pub(super) fn apply_side(env: &mut Env, pi: i64, s: &LiveSide, viewer: bool, turn: i64) -> Result<(), String> {
    // Some snapshots omit the list of known opposing cards and keep
    // their identities only in known_hand. Never count the same card twice.
    let known = if !viewer && s.hand.is_empty() { s.known_hand.len() } else { s.hand.len() };
    let total = if viewer { known } else { known.saturating_add(s.hand_hidden) };
    check_zone_sizes(total, s.board.len())?;
    if s.faiths.len() + s.emblems.len() > env.core.cfg.leader_area_limit {
        return Err("faiths and emblems exceed the shared leader area".into());
    }
    // Do not silently merge two counters with the same identity.
    for (i, e) in s.emblems.iter().enumerate() {
        if s.emblems[..i].iter().any(|other| other.id == e.id) {
            return Err(format!("duplicate emblem {}", e.id));
        }
    }
    for (i, f) in s.faiths.iter().enumerate() {
        if s.faiths[..i].iter().any(|other| other.id == f.id) {
            return Err(format!("duplicate faith {}", f.id));
        }
    }
    let filler = placeholder(s.class_id)?;
    let hand = restore_hand::hand(env, s, total, viewer, turn, filler)?;
    let deck = restore_hand::deck(env, s, viewer, filler)?;
    let mut board = vec![];
    for b in &s.board {
        board.push(match b {
            LiveBoard::Unit(u) => make_unit(env, u)?,
            LiveBoard::Amulet(a) => make_amulet(env, a, turn)?,
        });
    }
    let graveyard = restore_history::graveyard(env, pi, s, viewer, filler)?;
    let played = ids(&s.played)?;
    let played_costs = if s.played_card_base_costs.is_empty() {
        played.iter().map(|c| c.cost).collect()
    } else if s.played_card_base_costs.len() == played.len() {
        s.played_card_base_costs.clone()
    } else {
        return Err("played_card_base_costs must match played".into());
    };
    let entered = ids(&s.entered)?;
    let (emblems, faiths) = restore_leader::leader_area(env, pi, s)?;
    let mut banished = ids(&s.banished)?;
    if !viewer {
        banished.extend(std::iter::repeat_n(filler, s.banished_hidden.max(0) as usize));
    }
    let revealed_cards = if viewer && s.revealed.is_empty() && s.public_history.is_none() {
        // Older snapshots only provided the viewer's play list.
        played.iter().filter(|c| c.is_collectible).copied().collect()
    } else {
        ids(&s.revealed)?
    };
    let list: Vec<Card> = if viewer {
        if s.deck_list.is_empty() {
            ids(&s.deck)?
        } else {
            ids(&s.deck_list)?
        }
    } else {
        let mut v = revealed_cards.clone();
        v.extend(std::iter::repeat_n(filler, s.hand_hidden + s.deck_count));
        v
    };
    env.core.deck_lists[pi as usize] = list.into();
    env.core.player_classes[pi as usize] = s.class_id;
    history::restore(env, pi, s, &played, &entered, turn)?;
    restore_history::restore_destroyed(env, pi, &s.destroyed)?;
    let refreshed = pi != env.core.state.first_player() && s.turns_started >= env.core.cfg.extra_pp_refresh_turn;
    let p = env.core.pm(pi);
    p.class_id = s.class_id;
    p.hand = hand;
    p.board = board;
    p.deck = deck.into();
    p.initial_deck_size = s.initial_deck_size;
    p.hand_links = s.hand_links.clone().into();
    p.hand_span = s.hand_span;
    p.unplaced_copy_discounts = s.unplaced_copy_discounts.clone().into();
    p.deck_changes = s.deck_changes.clone().into();
    p.empty_deck_outcome = s
        .empty_deck_outcome
        .or_else(|| emblems.iter().flat_map(|e| e.definition.on_gain.iter()).find_map(|op| op.empty_deck_outcome))
        .unwrap_or(EmptyDeckOutcome::Defeat);
    p.graveyard = graveyard.into();
    p.plays = played.into_iter().zip(played_costs).collect();
    p.revealed_cards = revealed_cards.into();
    p.next_emblem_sequence = emblems.len() as i64 + 1;
    p.emblems = emblems;
    p.next_faith_sequence = faiths.len() as i64 + 1;
    p.faiths = faiths;
    p.banished = banished.into();
    p.leader_barrier_charges = s.leader_barrier_charges;
    p.leader_damaged_this_turn = s.leader_damaged_this_turn;
    p.followers_evolved_this_match = s.followers_evolved_this_match;
    if let Some(coop) = s.cooperation {
        p.cooperation = coop;
    }
    p.follower_leader_attacks_last_turn = s.follower_leader_attacks_last_turn;
    p.health = s.hp;
    p.max_health = s.max_hp.unwrap_or(20).max(s.hp);
    p.max_mana = s.max_pp;
    p.mana = s.pp;
    p.evolution_points = s.evo;
    p.super_evolution_points = s.super_evo;
    p.turns_started = s.turns_started;
    p.evolved_this_turn = s.evolved_this_turn;
    p.super_evolved_this_turn = s.super_evolved_this_turn;
    p.cards_played_this_turn = s.cards_played_this_turn;
    p.cards_used_this_turn = ids(&s.cards_used_this_turn)?;
    p.attackers_this_turn = ids(&s.attackers_this_turn)?;
    p.follower_attacks_this_turn = p.attackers_this_turn.len() as i64;
    p.follower_leader_attacks_this_turn = s.follower_leader_attacks_this_turn;
    p.amulets_activated_this_turn = ids(&s.amulets_activated_this_turn)?;
    p.shadows = s.shadows;
    if let Some(v) = s.extra_pp_available {
        p.extra_pp_available = v;
    }
    if let Some(v) = s.extra_pp_uses {
        p.extra_pp_uses = v;
    }
    p.extra_pp_pending = s.extra_pp_pending;
    p.extra_pp_refresh_done = refreshed;
    p.extra_pp_active_turn = (s.extra_pp_active || s.extra_pp_pending).then_some(turn);
    p.next_graveyard_sequence = p.graveyard.len() as i64 + 1;
    Ok(())
}
