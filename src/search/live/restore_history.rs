//! Graveyard order, public overflow, and the destruction history use distinct indices.
use super::*;
pub(super) fn restore_destroyed(env: &mut Env, pi: i64, records: &[LiveDestroyed]) -> Result<(), String> {
    let st = &mut env.core.state;
    for r in records {
        let def = card(r.card)?;
        let origin = r.origin.unwrap_or(if r.private_copy { CardOrigin::Generated } else { CardOrigin::Unknown });
        let source = if origin == CardOrigin::Token {
            (pi == 0 && !r.from_token).then_some(CardOrigin::Unknown)
        } else {
            copy_source(r.private_copy, r.from_token || (r.token && !def.is_token()))
        };
        let seq = st.next_death_sequence;
        st.next_death_sequence += 1;
        if def.is_follower && r.play_mode_id.is_none() {
            hist_mut(&mut st.destroyed_followers)
                .push(DestroyedFollowerRecord::new(def, pi, seq, r.cause, r.derived, r.token, origin, source, r.turn));
            if r.turn == st.turn() {
                st.players[pi as usize].followers_destroyed_this_turn += 1;
            }
        } else {
            let countdown = if let Some(id) = &r.play_mode_id {
                let mode = bundle()
                    .modes_for(r.card)
                    .iter()
                    .find(|m| m.mode_id.as_str() == id && m.is_crystallize())
                    .ok_or_else(|| format!("unknown crystallize mode {id} for card {}", r.card))?;
                mode.countdown
            } else if def.is_amulet {
                bundle().countdown_for(r.card)
            } else {
                return Err(format!("card {} cannot be destroyed on board", r.card));
            };
            hist_mut(&mut st.destroyed_amulets).push(DestroyedAmuletRecord::new(
                def,
                pi,
                seq,
                r.cause,
                r.derived,
                r.token,
                origin,
                source,
                r.turn,
                r.play_mode_id.clone().map(Into::into),
                countdown,
            ));
        }
    }
    Ok(())
}

pub(super) fn graveyard(
    env: &mut Env,
    pi: i64,
    s: &LiveSide,
    viewer: bool,
    filler: Card,
) -> Result<Vec<GraveyardCard>, String> {
    let mut graveyard = vec![];
    let mut grave_cards = ids(&s.graveyard)?;
    let mut causes = vec!["live"; grave_cards.len()];
    let mut last_burn = None;
    for burn in &s.graveyard_burns {
        if last_burn.is_some_and(|i| i >= burn.slot) {
            return Err("graveyard burns must have distinct increasing slots".into());
        }
        last_burn = Some(burn.slot);
        if burn.slot > causes.len() || (viewer && burn.slot == causes.len()) {
            return Err("burn slot outside graveyard".into());
        }
        let cause = if burn.hand_full { "hand_full" } else { "overdraw" };
        if viewer {
            causes[burn.slot] = cause;
        } else {
            grave_cards.insert(burn.slot, filler);
            causes.insert(burn.slot, cause);
        }
    }
    let mut facts = vec![None; grave_cards.len()];
    for g in &s.graveyard_info {
        if causes.get(g.slot) != Some(&"live") {
            return Err("graveyard info must refer to a unique non-burned slot".into());
        }
        causes[g.slot] = g.cause.as_str();
        facts[g.slot] = Some(g);
    }
    for (k, (c, cause)) in grave_cards.into_iter().zip(causes).enumerate() {
        let eid = env.core.state.allocate_entity_id();
        let origin = match (cause, facts[k]) {
            ("hand_full", _) => origin_for_added_card(c),
            (_, Some(g)) => g.origin.unwrap_or(CardOrigin::Deck),
            _ => CardOrigin::Deck,
        };
        let source = facts[k].and_then(|g| copy_source(g.private_copy, g.from_token));
        graveyard.push(GraveyardCard::new(c, eid, pi, k as i64 + 1, cause, false, origin, false, source));
    }
    Ok(graveyard)
}
