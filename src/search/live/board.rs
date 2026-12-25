//! Board reconstruction and the facts visible on each public object.
use super::*;
pub(in crate::search) fn make_unit(env: &mut Env, u: &LiveUnit) -> Result<BoardCard, String> {
    let c = card(u.card)?;
    if !c.is_follower {
        return Err(format!("card {} is not a follower", u.card));
    }
    let eid = env.core.state.allocate_entity_id();
    let oid = env.core.new_oid();
    let origin = if u.reanimated { CardOrigin::Reanimated } else { u.origin.unwrap_or(CardOrigin::Deck) };
    let mut unit = Unit::try_summon(c, eid, origin, copy_source(u.private_copy, u.from_token))?.with_oid(oid);
    Engine::apply_initial_keyword_overrides(&mut unit);
    Engine::apply_initial_passives(&mut unit);
    if u.printed_abilities_removed {
        unit.remove_all_abilities();
    }
    unit.effect_destroy_immunity = u.effect_destroy_immunity;
    let max_hp = u.max_hp.unwrap_or(u.hp).max(u.hp).max(1);
    unit.attack = u.atk.max(0);
    unit.base_attack = u.atk.max(0);
    unit.health = u.hp;
    unit.max_health = max_hp;
    unit.base_health = max_hp;
    if let Some(base) = &u.base_stats {
        unit.base_attack = base.atk;
        unit.base_health = base.hp;
        unit.stat_modifiers = u.stat_modifiers.iter().map(|m| m.restore_stats(env)).collect();
        unit.recompute_attack();
        unit.recompute_max();
    }
    for m in &u.attack_capacity {
        if m.value < 1 {
            return Err("attacks per turn must be positive".into());
        }
        unit.grant_attacks_per_turn(m.value, m.lifetime);
    }
    unit.evolved = u.evolved || u.super_evolved;
    unit.super_evolved = u.super_evolved;
    unit.super_evolved_turn = (unit.super_evolved && u.super_evolved_this_turn).then_some(env.core.turn());
    for k in &u.kw {
        let rt = Rt::from_name_normalized(k).ok_or_else(|| format!("unknown keyword {k}"))?;
        if u.temporary_keywords.iter().any(|m| m.value == rt) {
            continue;
        }
        unit.removed_keywords &= !rt.bit();
        unit.permanent_keywords |= rt.bit();
    }
    for m in &u.temporary_keywords {
        unit.add_keyword(m.value, m.lifetime);
    }
    // A status icon can be the only evidence of a grant. The expiry
    // pass synchronizes statuses from keywords. Do not promote an
    // existing temporary grant or add another barrier charge here.
    for (rt, active) in [(Rt::Barrier, u.barrier.unwrap_or(0) > 0), (Rt::Ambush, u.ambush == Some(true))] {
        if active && !unit.has_rt(rt) {
            unit.removed_keywords &= !rt.bit();
            unit.permanent_keywords |= rt.bit();
        }
    }
    for k in &u.kw_removed {
        let rt = Rt::from_name_normalized(k).ok_or_else(|| format!("unknown keyword {k}"))?;
        unit.permanent_keywords &= !rt.bit();
        unit.removed_keywords |= rt.bit();
    }
    unit.barrier_charges = if unit.has_rt(Rt::Barrier) { u.barrier.unwrap_or(1).max(0) } else { 0 };
    unit.ambush_active = unit.has_rt(Rt::Ambush) && u.ambush.unwrap_or(!u.attacked);
    unit.summoned_this_turn = u.summoned_this_turn;
    let storm = unit.has_rt(Rt::Storm);
    let rush = unit.has_rt(Rt::Rush);
    // A follower that entered this turn without Storm attacks followers only
    // (Rush, or evolved the turn it was played).
    let (can, rush_only) = match u.can_attack {
        _ if u.attacked => (false, false),
        Some(v) => (v, v && u.summoned_this_turn && !storm),
        None if !u.summoned_this_turn || storm => (true, false),
        None if rush || u.evolved || u.super_evolved => (true, true),
        None => (false, false),
    };
    unit.can_attack = can;
    unit.rush_only = match u.leader_attack {
        // Attacks can be granted after exhaustion. The displayed leader
        // button is then off for both Storm and Rush, for different reasons.
        _ if u.attacked || u.attacks_remaining == Some(0) => u.summoned_this_turn && !storm && (rush || unit.evolved),
        Some(false) if !u.attack_restrictions.is_empty() => rush_only,
        Some(v) => can && !v,
        None => rush_only,
    };
    unit.attacks_remaining = u.attacks_remaining.unwrap_or_else(|| if u.attacked { 0 } else { unit.attacks_per_turn() });
    unit.last_words_removed = u.last_words_removed;
    unit.turn_end_destroy_timings = restore_timings(&u.turn_end_destroy);
    unit.turn_end_banish_timings = restore_timings(&u.turn_end_banish);
    unit.random_choice_history = restore_choices(&u.random_choice_history);
    unit.granted_last_words = u.granted_last_words.iter().map(LiveGrant::last_words).collect::<Result<_, _>>()?;
    for grant in &u.granted_turn_end {
        let op = grant.resolve(EffectKind::GrantTurnEndAbility)?;
        let timing = op.turn_end_ability_timing.ok_or("missing turn-end timing")?;
        unit.granted_turn_end_abilities.push(GrantedTurnEndAbility { timing, operations: op.granted_operations.clone() });
    }
    for grant in &u.granted_attack {
        let op = grant.resolve(EffectKind::GrantAttackAbility)?;
        unit.granted_attack_abilities.push(op.granted_operations.clone());
    }
    if u.ignores_ward {
        unit.ignores_ward = true;
    }
    unit.extra_tribes |= u.extra_tribes;
    unit.reanimated = u.reanimated;
    for r in &u.attack_restrictions {
        let restriction = match r.as_str() {
            "cannot_attack" => AttackRestriction::CannotAttack,
            "cannot_attack_leader" => AttackRestriction::CannotAttackLeader,
            "cannot_attack_units" => AttackRestriction::CannotAttackUnits,
            "cannot_attack_unless_overflow" => AttackRestriction::CannotAttackUnlessOverflow,
            _ => return Err(format!("unknown attack restriction {r}")),
        };
        if !u.temporary_restrictions.iter().any(|m| m.value == restriction)
            && !unit
                .attack_restrictions
                .iter()
                .any(|m| m.restriction == restriction && m.lifetime == ModifierLifetime::PERMANENT)
        {
            unit.add_attack_restriction(restriction, ModifierLifetime::PERMANENT);
        }
    }
    for m in &u.temporary_restrictions {
        unit.add_attack_restriction(m.value, m.lifetime);
    }
    for eid in &u.granted_last_words_emblems {
        let def = *bundle().emblem_def(eid).ok_or_else(|| format!("unknown granted_last_words emblem {eid}"))?;
        for trig in &def.triggers {
            for op in trig.operations.iter() {
                if op.kind == EffectKind::GrantLastWords && !op.granted_operations.is_empty() {
                    unit.granted_last_words.push(op.granted_operations.clone());
                }
            }
        }
    }
    restore_listeners(&mut env.core.state, eid, u.card, ListenerZone::Board, &u.listeners)?;
    Ok(BoardCard::Unit(unit))
}

pub(super) fn make_amulet(env: &mut Env, a: &LiveAmulet, turn: i64) -> Result<BoardCard, String> {
    let c = card(a.card)?;
    // The public zone and card type identify a crystallized follower even
    // when the capture did not include a mode ID. The current countdown
    // cannot identify the mode: it may already have ticked or been extended.
    let mut modes = bundle().modes_for(a.card).iter().filter(|m| m.is_crystallize());
    let mode = if let Some(id) = &a.play_mode_id {
        Some(
            modes
                .find(|m| m.mode_id.as_str() == id)
                .ok_or_else(|| format!("unknown crystallize mode {id} for card {}", a.card))?,
        )
    } else if c.is_follower {
        let only = modes.next().ok_or_else(|| format!("card {} has no crystallize mode", a.card))?;
        if modes.next().is_some() {
            return Err(format!("ambiguous crystallize mode for card {}", a.card));
        }
        Some(only)
    } else {
        None
    };
    let eid = env.core.state.allocate_entity_id();
    let oid = env.core.new_oid();
    let mut am = Amulet::new(c, eid, a.origin.unwrap_or(CardOrigin::Deck)).with_oid(oid);
    am.source_origin = copy_source(a.private_copy, a.from_token);
    am.countdown = a.countdown.or_else(|| match mode {
        Some(m) => m.countdown,
        None => bundle().countdown_for(c.card_id),
    });
    // A settled, visible stacking amulet has at least its own counter.
    // Some snapshots export only the separate Earth Sigil field (zero for
    // a Clue). Replaying entry here would also emit events and merge cards.
    am.earth_sigil_count = a.stack.max(i64::from(c.has_ability(crate::kw::AbilityKeyword::EarthSigil)));
    am.clue_count = a.clue_count.max(i64::from(c.has_ability(crate::kw::AbilityKeyword::Clue)));
    am.play_mode_id = mode.map(|m| m.mode_id.clone());
    am.entered_turn = turn - 1;
    am.activated_turn = a.activated.then_some(turn);
    restore_listeners(&mut env.core.state, eid, a.card, ListenerZone::Board, &a.listeners)?;
    Ok(BoardCard::Amulet(am))
}

pub(super) fn view_board(b: &BoardCard, st: &GameState, viewer: i64, own: bool) -> LiveBoard {
    let turn = st.turn();
    let listeners = view_listeners(st, b.entity_id(), b.definition().card_id);
    match b {
        BoardCard::Unit(u) => {
            let initial_rt = if u.printed_abilities_removed { 0 } else { u.definition.intrinsic_rt() };
            let mut restrictions: Vec<String> =
                u.attack_restrictions.iter().map(|m| m.restriction.as_str().to_string()).collect();
            restrictions.sort();
            restrictions.dedup();
            let mut glw_emblems = Vec::new();
            if !u.granted_last_words.is_empty() {
                let b = bundle();
                for glw in &u.granted_last_words {
                    for (eid, edef) in &b.emblem_defs {
                        let matched = edef.triggers.iter().any(|t| {
                            t.operations
                                .iter()
                                .any(|op| op.kind == EffectKind::GrantLastWords && op.granted_operations == *glw)
                        });
                        if matched {
                            glw_emblems.push(eid.to_string());
                            break;
                        }
                    }
                }
            }
            // A mixed list must keep the order of the grants. The original
            // emblem-only format is retained for existing client observers.
            let mut granted_last_words = vec![];
            if glw_emblems.len() != u.granted_last_words.len() {
                glw_emblems.clear();
                granted_last_words = u.granted_last_words.iter().filter_map(|ops| LiveGrant::find(ops, None)).collect();
            }
            LiveUnit {
                card: u.definition.card_id,
                origin: visible_board_origin(u.definition, u.origin, u.source_origin, own),
                private_copy: own && has_copy_source(u.origin, u.source_origin),
                from_token: own && u.source_origin == Some(CardOrigin::Token),
                atk: u.attack,
                hp: u.health,
                max_hp: Some(u.max_health),
                can_attack: Some(u.can_attack && u.attacks_remaining > 0),
                summoned_this_turn: u.summoned_this_turn,
                attacked: u.attacks_remaining <= 0,
                attacks_remaining: Some(u.attacks_remaining),
                attack_capacity: u
                    .attack_capacity_modifiers
                    .iter()
                    .map(|m| LiveModifier::view(m.attacks_per_turn, m.lifetime, viewer))
                    .collect(),
                base_stats: (!u.stat_modifiers.is_empty()).then_some(LiveStats { atk: u.base_attack, hp: u.base_health }),
                stat_modifiers: u.stat_modifiers.iter().map(|m| LiveModifier::stats(m, viewer)).collect(),
                temporary_keywords: u
                    .visible_temporary_keywords()
                    .map(|m| LiveModifier::view(m.keyword, m.lifetime, viewer))
                    .collect(),
                evolved: u.evolved,
                super_evolved: u.super_evolved,
                super_evolved_this_turn: u.super_evolved_turn == Some(turn),
                printed_abilities_removed: u.printed_abilities_removed,
                reanimated: u.reanimated && u.origin == CardOrigin::Reanimated,
                effect_destroy_immunity: u.effect_destroy_immunity,
                kw: rt_names_sorted(u.effective_rt() & !initial_rt).into_iter().map(String::from).collect(),
                kw_removed: rt_names_sorted(initial_rt & !u.effective_rt()).into_iter().map(String::from).collect(),
                barrier: Some(u.barrier_charges),
                leader_attack: Some(u.can_attack_leader() && u.attacks_remaining > 0),
                ambush: Some(u.ambush_active),
                attack_restrictions: restrictions,
                temporary_restrictions: u
                    .attack_restrictions
                    .iter()
                    .filter(|m| {
                        !u.attack_restrictions
                            .iter()
                            .any(|p| p.restriction == m.restriction && p.lifetime == ModifierLifetime::PERMANENT)
                    })
                    .map(|m| LiveModifier::view(m.restriction, m.lifetime, viewer))
                    .collect(),
                last_words_removed: u.last_words_removed,
                granted_last_words_emblems: glw_emblems,
                granted_last_words,
                turn_end_destroy: view_timings(u.turn_end_destroy_timings),
                turn_end_banish: view_timings(u.turn_end_banish_timings),
                granted_turn_end: u
                    .granted_turn_end_abilities
                    .iter()
                    .filter_map(|g| LiveGrant::find(&g.operations, Some(g.timing)))
                    .collect(),
                granted_attack: u
                    .granted_attack_abilities
                    .iter()
                    .filter_map(|ops| LiveGrant::find_kind(ops, EffectKind::GrantAttackAbility, None))
                    .collect(),
                ignores_ward: u.ignores_ward,
                extra_tribes: u.extra_tribes,
                random_choice_history: view_choices(&u.random_choice_history),
                listeners,
            }
            .into()
        }
        BoardCard::Amulet(a) => LiveAmulet {
            card: a.definition.card_id,
            origin: visible_board_origin(a.definition, a.origin, a.source_origin, own),
            private_copy: own && has_copy_source(a.origin, a.source_origin),
            from_token: own && a.source_origin == Some(CardOrigin::Token),
            countdown: a.countdown,
            activated: a.activated_turn == Some(turn),
            stack: a.earth_sigil_count,
            clue_count: a.clue_count,
            play_mode_id: a.play_mode_id.as_ref().map(|s| s.to_string()),
            listeners,
        }
        .into(),
    }
}

/// Preserve public token, transform and effect-summon markers. A played
/// private copy must not identify which concealed zone it came from.
pub(super) fn visible_board_origin(
    def: Card,
    origin: CardOrigin,
    source: Option<CardOrigin>,
    own: bool,
) -> Option<CardOrigin> {
    let origin = origin.for_viewer(def, source, own);
    match origin {
        CardOrigin::Generated if origin.visible_to(source, own) => Some(origin),
        CardOrigin::PrivateTransform | CardOrigin::PrivateGrant if own => Some(origin),
        CardOrigin::Token | CardOrigin::Transformed | CardOrigin::SummonedCopy | CardOrigin::Reanimated => Some(origin),
        _ => None,
    }
}
