//! DFS witnesses and cross-world support for a same-turn win.
use super::*;
use crate::kw::Rt;
use crate::state::BoardCard;

/// Move ordering for the lethal search: face attacks, evolutions, plays,
/// then follower attacks (ward clearing) and finally turn-end resolution.
fn lethal_priority(env: &Env, me: i64, a: u16) -> u8 {
    let a = a as usize;
    if a == END_TURN {
        return 255;
    }
    if (ATTACK_OFFSET..EVOLVE_OFFSET).contains(&a) {
        let rel = a - ATTACK_OFFSET;
        let target = rel % TARGETS_PER_ATTACKER;
        if target == 0 {
            return 0;
        }
        // Save attacks that can go face once Ward is cleared. Only legal
        // attacks enter this ordering; combat still resolves in the engine.
        let attacker = &env.core.p(me).board[rel / TARGETS_PER_ATTACKER];
        let defender = &env.core.p(1 - me).board[target - 1];
        if attacker.as_unit().is_some_and(|u| !u.can_attack_leader()) && defender.as_unit().is_some_and(|u| u.has_guard()) {
            return 3;
        }
        return 4;
    }
    if (SUPER_EVOLVE_OFFSET..USE_EXTRA_PP).contains(&a) || (EVOLVE_OFFSET..CHOICE_OFFSET).contains(&a) {
        return 1;
    }
    if (PLAY_OFFSET..ATTACK_OFFSET).contains(&a) || (MODE_PLAY_OFFSET..SUPER_EVOLVE_OFFSET).contains(&a) {
        return 2;
    }
    5
}

/// A defender can pay its own last point of life or draw its final
/// card during the attacker's turn. Include printed reactions even if
/// the caller supplied an offensive burst list for the attacker only.
fn defender_can_lose_to_reactions(env: &Env, defender: i64) -> bool {
    use crate::types::{EffectKind, Ops, TargetKind, Trigger};
    use std::sync::OnceLock;

    fn risky(ops: &Ops) -> bool {
        ops.iter().any(|op| {
            matches!(op.kind, EffectKind::Draw | EffectKind::RedrawHand)
                || (matches!(op.kind, EffectKind::DamageLeader | EffectKind::DamageUnit)
                    && matches!(
                        op.target,
                        TargetKind::OwnLeader
                            | TargetKind::AllLeaders
                            | TargetKind::OwnUnitOrLeader
                            | TargetKind::AnyUnitOrLeader
                            | TargetKind::RandomAnyUnitOrLeader
                    ))
                || op.branches().any(risky)
        })
    }

    static CARDS: OnceLock<HashSet<i64>> = OnceLock::new();
    let watch = CARDS.get_or_init(|| {
        let rules = crate::bundle::bundle();
        rules
            .cards
            .iter()
            .map(|c| c.card_id)
            .filter(|&cid| {
                [Trigger::LastWords, Trigger::Clash, Trigger::Banished, Trigger::CountdownExpired]
                    .into_iter()
                    .any(|t| risky(rules.operations_for(cid, t)))
                    || rules.listeners_for(cid).iter().any(|l| risky(&l.operations))
            })
            .collect()
    });
    env.core.p(defender).board.iter().any(|b| {
        watch.contains(&b.definition().card_id) || b.as_unit().is_some_and(|u| u.granted_last_words.iter().any(risky))
    })
}

/// Estimate combat damage for pruning. Dynamic effects (e.g. damage per
/// Earth Sigil) and non-damage victories have no fixed per-card bound.
/// `burst` holds card ids whose rules could add face damage; negative ids
/// mark cards that restore PP or reduce costs (then hand costs are ignored).
pub fn lethal_bound(env: &Env, me: i64, burst: &HashSet<i64>) -> i64 {
    let e = &env.core;
    // A spell awaiting a choice has already left the hand. Its remaining
    // damage cannot be estimated from the hand and board.
    if e.state.pending_choice().is_some() {
        return i64::MAX;
    }
    let p = e.p(me);
    let opp = e.p(1 - me);
    if boundary_has_effects(env, me)
        || defender_can_lose_to_reactions(env, 1 - me)
        || p.empty_deck_outcome == crate::types::EmptyDeckOutcome::Victory
        || opp.leader_damage_modifiers.iter().any(|m| m.amount > 0)
        || p.emblems.iter().chain(&opp.emblems).any(|c| burst.contains(&c.source_card_id()))
        || p.faiths.iter().any(|f| burst.contains(&f.source_card_id()) || !f.granted_abilities.is_empty())
        || opp.board.iter().filter_map(BoardCard::as_unit).any(|u| !u.granted_turn_end_abilities.is_empty())
    {
        return i64::MAX;
    }
    let mana_card = p.hand.iter().any(|c| burst.contains(&-c.definition.card_id))
        || p.board.iter().any(|b| burst.contains(&-b.definition().card_id))
        || p.emblems.iter().any(|c| burst.contains(&-c.source_card_id()));
    let mana = if mana_card { i64::MAX / 4 } else { p.mana + p.extra_pp_available as i64 };
    let mut dmg = 0;
    let mut max_attacks = 1;
    for b in &p.board {
        match b {
            BoardCard::Unit(u) => {
                if u.can_attack && u.attacks_remaining > 0 {
                    // Each attack can either hit face or destroy a targeted
                    // defender for the super-evolution bonus. A newly
                    // summoned attacker may only have the second option.
                    let face = if u.rush_only { 0 } else { u.attack.max(0) };
                    dmg += face.max(i64::from(u.super_evolved)) * u.attacks_remaining;
                    max_attacks = max_attacks.max(u.attacks_remaining);
                }
                if burst.contains(&u.definition.card_id) || !u.granted_last_words.is_empty() {
                    return i64::MAX;
                }
            }
            BoardCard::Amulet(a) => {
                if burst.contains(&a.definition.card_id) {
                    return i64::MAX;
                }
            }
        }
    }
    for c in &p.hand {
        // Even without a PP effect a free spell, attack or Last Words
        // can spellboost a currently unaffordable card into range.
        if c.current_cost() > mana && c.spellboost_cost_reduction() <= 0 {
            use crate::types::{ListenerZone, Trigger};
            let rules = crate::bundle::bundle();
            // Discarding, fusing, or triggering an ability in hand does
            // not require paying the normal play cost of this card.
            if !rules.modes_for(c.card_id()).iter().any(|m| m.cost <= mana)
                && rules.fusion_for(c.card_id()).is_none()
                && !rules.has_rule(c.card_id(), Trigger::Discarded)
                && !rules.listeners_for(c.card_id()).iter().any(|l| l.zone == ListenerZone::Hand)
            {
                continue;
            }
        }
        if c.definition.is_follower && (c.effective_rt() | c.definition.orig_rt) & Rt::Storm.bit() != 0 {
            let attacks = crate::bundle::bundle().attacks_per_turn(c.card_id());
            dmg += c.attack().unwrap_or(0) * attacks;
            max_attacks = max_attacks.max(attacks);
        }
        if burst.contains(&c.definition.card_id) || !c.granted_last_words.is_empty() {
            return i64::MAX;
        }
    }
    let evo = p.evolution_points > 0 && p.turns_started >= e.evolution_unlock_turn(me);
    let sevo = p.super_evolution_points > 0 && p.turns_started >= e.super_evolution_unlock_turn(me);
    if (evo || sevo) && !p.evolved_this_turn && !p.super_evolved_this_turn {
        dmg += max_attacks * if sevo { 4 } else { 3 };
    }
    dmg
}

pub fn find_lethal(
    root: &Env,
    me: i64,
    budget: usize,
    burst: Option<&HashSet<i64>>,
    stats: &mut Stats,
) -> Option<Vec<u16>> {
    if done(root, me) || budget == 0 {
        return None;
    }
    if let Some(b) = burst {
        if lethal_bound(root, me, b) < root.core.p(1 - me).health {
            stats.lethal_skipped += 1;
            return None;
        }
    }
    let mut seen: HashSet<u64> = HashSet::new();
    let mut left = budget;
    let mut path = vec![];
    let mut env = root.clone();
    let mut order = HandoffOrder::Direct;
    let mut found = dfs(&mut env, me, &mut seen, &mut left, &mut path, &mut order);
    if matches!(found, Ok(false)) && left > 0 && order == HandoffOrder::Deferred {
        // Replay prefixes under the same budget instead of keeping a clone
        // of the entire game at every deferred END_TURN.
        seen.clear();
        found = dfs(&mut env, me, &mut seen, &mut left, &mut path, &mut HandoffOrder::All);
    }
    stats.lethal_nodes += (budget - left) as u64;
    match found {
        Ok(won) => won.then_some(path),
        Err(e) => {
            stats.record(e);
            None
        }
    }
}

/// Activating an amulet shares a slot with evolving a follower.
pub(in crate::search) fn paid_evolution(env: &Env, me: i64, action: u16) -> bool {
    let a = action as usize;
    (SUPER_EVOLVE_OFFSET..USE_EXTRA_PP).contains(&a)
        || ((EVOLVE_OFFSET..CHOICE_OFFSET).contains(&a)
            && env.core.p(me).board.get(a - EVOLVE_OFFSET).is_some_and(|b| b.as_unit().is_some()))
}

/// Count wins by replaying each distinct witness across the same worlds.
/// DFS tries paid evolutions before plays. If it proposes an evolution,
/// also replay the suffix from the root: its first action may be just as
/// good without spending the point. Never transfer a win without replay.
pub(in crate::search) fn lethal_support<'a>(
    worlds: &[Env],
    me: i64,
    lines: &'a [Option<Vec<u16>>],
) -> Vec<(&'a [u16], usize)> {
    let mut witnesses = Vec::new();
    let mut checked = HashSet::new();
    for line in lines.iter().filter_map(Option::as_deref) {
        let shorter = (line.len() > 1 && paid_evolution(&worlds[0], me, line[0])).then(|| &line[1..]);
        for proposal in shorter.into_iter().chain(std::iter::once(line)) {
            if !checked.insert(proposal) {
                continue;
            }
            let mut count = 0;
            for (root, known) in worlds.iter().zip(lines) {
                if known.as_deref() == Some(proposal) {
                    count += 1;
                    continue;
                }
                let mut e = root.clone();
                for &action in proposal {
                    if done(&e, me) || e.step(action as usize).is_err() {
                        break;
                    }
                }
                count += (e.core.state.winner() == Some(me)) as usize;
            }
            if count > 0 {
                witnesses.push((proposal, count));
            }
        }
        if witnesses.iter().any(|&(_, n)| n == worlds.len()) {
            break;
        }
    }
    witnesses
}

/// A quiet handoff gives the opponent the next decision. Skip these leaves
/// inside long play permutations. Count forced draws including the normal
/// draw, and allow the engine to resolve any other countdown effects.
fn boundary_has_effects(env: &Env, me: i64) -> bool {
    use crate::types::{EffectKind, EventScope, EventType, ListenerZone, TargetKind, Trigger, TurnScope};
    let rules = crate::bundle::bundle();
    let opponent = env.core.p(1 - me);
    let mut draws = 1usize;
    let mut countdown = false;
    for a in opponent.board.iter().filter_map(BoardCard::as_amulet).filter(|a| a.countdown.is_some_and(|x| x <= 1)) {
        countdown = true;
        for trigger in [Trigger::LastWords, Trigger::CountdownExpired] {
            for op in rules.operations_for(a.definition.card_id, trigger).iter() {
                if op.kind != EffectKind::Draw || op.target != TargetKind::OwnLeader || op.amount <= 0 {
                    return true;
                }
                draws = draws.saturating_add(op.amount as usize);
            }
        }
    }
    let faith_reacts = countdown
        && opponent
            .faiths
            .iter()
            .any(|f| f.granted_abilities.iter().any(|a| a.trigger == crate::types::FaithTrigger::AmuletDestroyed));
    if draws > opponent.deck.len() || faith_reacts {
        return true;
    }
    for pi in [me, 1 - me] {
        let p = env.core.p(pi);
        let ending = pi == me;
        let timing = if ending { Trigger::TurnEnd } else { Trigger::TurnStart };
        let listens = |card: crate::bundle::Card, zone: ListenerZone| {
            card.has_listeners
                && rules.listeners_for(card.card_id).iter().any(|d| {
                    if d.zone != zone {
                        return false;
                    }
                    let owner_event = match d.event {
                        EventType::TurnEnded => ending,
                        EventType::TurnStarted | EventType::CardDrawn => !ending,
                        EventType::AmuletDestroyed | EventType::EntityLeftPlay => return countdown,
                        _ => return false,
                    };
                    (d.event_scope == EventScope::AnyEvent || (d.event_scope == EventScope::OwnerEvent) == owner_event)
                        && (d.turn_scope == TurnScope::AnyTurn || (d.turn_scope == TurnScope::OwnerTurn) == owner_event)
                })
        };
        if p.board.iter().any(|b| {
            let card = b.definition();
            listens(card, ListenerZone::Board)
                || rules
                    .operations_for(card.card_id, timing)
                    .iter()
                    .any(|op| !matches!(op.kind, EffectKind::AddCard | EffectKind::BuffHandCard | EffectKind::ChangeCost))
                || b.as_unit().is_some_and(|u| {
                    u.turn_end_destroy_timings != 0
                        || u.turn_end_banish_timings != 0
                        || !u.granted_turn_end_abilities.is_empty()
                        || u.stat_modifiers.iter().any(|m| m.health_delta > 0 && m.lifetime.player().is_some())
                })
        }) || p.emblems.iter().any(|e| {
            (!ending && e.countdown == Some(1))
                || e.definition
                    .triggers
                    .iter()
                    .any(|t| matches!(t.trigger.as_str(), "turn_end" | "turn_start" | "card_drawn"))
        }) || p.hand.iter().any(|h| listens(h.definition, ListenerZone::Hand))
            || ((countdown || p.board.len() < env.core.cfg.max_board)
                && rules.invocation_defs.iter().any(|(&cid, d)| {
                    d.trigger == timing
                        && p.deck.iter().any(|e| e.card.card_id == cid)
                        && env.core.invocation_conditions_met(pi, cid)
                }))
        {
            return true;
        }
    }
    false
}

#[derive(PartialEq, Eq)]
enum HandoffOrder {
    Direct,
    Deferred,
    All,
}

/// Order hints only. Indirect wins (e.g. damage via Last Words) can still
/// be found in the second pass. Always confirm the win by stepping the game.
fn direct_handoff(env: &Env, me: i64) -> bool {
    use crate::types::{EffectKind, EventType, Ops, Trigger};
    fn damage(ops: &Ops) -> bool {
        use crate::types::TargetKind::*;
        ops.iter().any(|op| match op.kind {
            EffectKind::DamageLeader => true,
            EffectKind::DamageUnit => matches!(
                op.target,
                AllEnemyUnitsAndLeader
                    | EnemyUnitOrLeader
                    | AnyUnitOrLeader
                    | RandomEnemyUnitOrLeader
                    | RandomAnyUnitOrLeader
            ),
            EffectKind::DistributeDamage => op.include_leader,
            EffectKind::Conditional => damage(&op.then_operations) || damage(&op.else_operations),
            EffectKind::RandomChoice => op.random_choice_options.iter().any(|o| damage(&o.operations)),
            _ => false,
        })
    }
    let rules = crate::bundle::bundle();
    if env.core.p(1 - me).deck.is_empty() {
        return true;
    }
    for pi in [me, 1 - me] {
        let p = env.core.p(pi);
        let timing = if pi == me { Trigger::TurnEnd } else { Trigger::TurnStart };
        if p.board.iter().any(|b| {
            let card = b.definition();
            damage(rules.operations_for(card.card_id, timing))
                || (card.has_listeners
                    && rules.listeners_for(card.card_id).iter().any(|d| {
                        matches!(d.event, EventType::TurnEnded | EventType::TurnStarted | EventType::CardDrawn)
                            && damage(&d.operations)
                    }))
                || b.as_unit().is_some_and(|u| !u.granted_turn_end_abilities.is_empty())
        }) || p.emblems.iter().any(|e| {
            e.definition
                .triggers
                .iter()
                .any(|t| matches!(t.trigger.as_str(), "turn_end" | "turn_start" | "card_drawn") && damage(&t.operations))
        }) {
            return true;
        }
    }
    false
}

/// Try an obvious finishing attack before spending the attack on a
/// nonlethal hit. This only reorders moves already legal in this state.
fn finishing_move(env: &Env, me: i64, actions: &[u16]) -> Option<u16> {
    let hp = env.core.p(1 - me).health;
    let mut total = 0;
    let mut evolve = None;
    for &a in actions.iter().take_while(|&&a| lethal_priority(env, me, a) == 0) {
        let slot = (a as usize - ATTACK_OFFSET) / TARGETS_PER_ATTACKER;
        let u = env.core.p(me).board[slot].as_unit()?;
        if u.attack >= hp {
            return Some(a);
        }
        total += u.attack * u.attacks_remaining;
        for (offset, gain) in [(EVOLVE_OFFSET, 2), (SUPER_EVOLVE_OFFSET, 3)] {
            let action = (offset + slot) as u16;
            if evolve.is_none() && u.attack + gain - u.attack_deficit() >= hp && actions.contains(&action) {
                evolve = Some(action);
            }
        }
    }
    evolve.filter(|_| total < hp)
}

fn dfs(
    env: &mut Env,
    me: i64,
    seen: &mut HashSet<u64>,
    left: &mut usize,
    path: &mut Vec<u16>,
    order: &mut HandoffOrder,
) -> Result<bool, SearchFailure> {
    let mut acts = actions(env)?;
    // END_TURN can win before control passes. The same decision-player
    // check as the beam search stops expansion at the opponent's first choice.
    acts.sort_by_key(|&a| lethal_priority(env, me, a));
    if let Some(i) = finishing_move(env, me, &acts).and_then(|a| acts.iter().position(|&x| x == a)) {
        acts[..=i].rotate_right(1);
    } else if *left > 1
        && acts.last() == Some(&(END_TURN as u16))
        && (path.is_empty() || *order == HandoffOrder::All)
        && boundary_has_effects(env, me)
    {
        acts.rotate_right(1);
    }
    for a in acts {
        if *left == 0 {
            return Ok(false);
        }
        if a as usize == END_TURN && !path.is_empty() {
            if !boundary_has_effects(env, me) {
                continue;
            }
            if *order != HandoffOrder::All && !direct_handoff(env, me) {
                *order = HandoffOrder::Deferred;
                continue;
            }
        }
        *left -= 1;
        let (mut child, _) = env.fork_step(a as usize).map_err(|_| SearchFailure::step(env.core.turn(), a))?;
        if child.core.terminated() {
            if child.core.state.winner() == Some(me) {
                path.push(a);
                return Ok(true);
            }
            continue;
        }
        if done(&child, me) || !seen.insert(state_key(&child)) {
            continue;
        }
        path.push(a);
        if dfs(&mut child, me, seen, left, path, order)? {
            return Ok(true);
        }
        path.pop();
    }
    Ok(false)
}
