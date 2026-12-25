//! Project a match into a public view with the viewer in seat zero.
use super::*;
use crate::engine::EngineError;
fn expand(m: &std::collections::HashMap<i64, u32>) -> Vec<i64> {
    let mut v: Vec<i64> = m.iter().flat_map(|(c, n)| std::iter::repeat_n(*c, *n as usize)).collect();
    v.sort();
    v
}

fn view_fusions(env: &Env, pi: i64, viewer: i64, hand: &[HandCard]) -> Result<Vec<LiveFusion>, EngineError> {
    let p = env.core.p(pi);
    let mut out = vec![];
    let mut add = |zone, slot, used_this_turn, ids: &[i64]| -> Result<(), EngineError> {
        if !ids.is_empty() {
            let materials = env
                .core
                .fusion_material_records(pi, ids)?
                .iter()
                .map(|m| fusions::material(m, env.core.p(m.owner), pi, viewer))
                .collect();
            out.push(LiveFusion { zone, slot, used_this_turn, materials });
        }
        Ok(())
    };
    for (slot, h) in hand.iter().enumerate() {
        if pi == viewer || h.public_known {
            add(ListenerZone::Hand, slot, h.fusion_used_turn == Some(env.core.turn()), &h.fused_material_ids)?;
        }
    }
    for (slot, b) in p.board.iter().enumerate() {
        add(ListenerZone::Board, slot, false, b.fused_material_ids())?;
    }
    Ok(out)
}

fn view_destroyed(st: &GameState, pi: i64, own: bool) -> Vec<LiveDestroyed> {
    let followers = st.destroyed_followers.iter().filter(|r| r.owner == pi).map(|r| {
        (
            r.death_sequence,
            LiveDestroyed {
                card: r.definition.card_id,
                turn: r.destroyed_turn,
                cause: r.cause,
                origin: visible_board_origin(r.definition, r.origin, r.source_origin, own),
                from_token: own && r.source_origin.unwrap_or(r.origin) == CardOrigin::Token,
                derived: r.origin.derived_for(r.definition, r.source_origin, r.derived, own),
                private_copy: own && r.origin.concealed_copy(r.source_origin),
                token: r.token && (own || r.definition.is_token()),
                play_mode_id: None,
            },
        )
    });
    let amulets = st.destroyed_amulets.iter().filter(|r| r.owner == pi).map(|r| {
        (
            r.death_sequence,
            LiveDestroyed {
                card: r.definition.card_id,
                turn: r.destroyed_turn,
                cause: r.cause,
                origin: visible_board_origin(r.definition, r.origin, r.source_origin, own),
                from_token: own && r.source_origin.unwrap_or(r.origin) == CardOrigin::Token,
                derived: r.origin.derived_for(r.definition, r.source_origin, r.derived, own),
                private_copy: own && r.origin.concealed_copy(r.source_origin),
                token: r.token && (own || r.definition.is_token()),
                play_mode_id: r.play_mode_id.as_ref().map(ToString::to_string),
            },
        )
    });
    let mut ordered: Vec<_> = followers.chain(amulets).collect();
    ordered.sort_unstable_by_key(|r| r.0);
    ordered.into_iter().map(|(_, record)| record).collect()
}

/// What `viewer` sees of `env` (the true engine state), as a `LiveSpec`.
///
/// Opponent hand visibility uses `HandCard.public_known` consistently for both
/// `hand`/`hand_hidden` and `known_hand` (separate from `determinize`'s legacy
/// `hidden_hand_indices`, so search behavior is unchanged).
pub fn view(env: &Env, viewer: i64, seed: u64) -> Result<LiveSpec, EngineError> {
    if !matches!(viewer, 0 | 1) {
        return Err(EngineError::Illegal("viewer must be 0 or 1".into()));
    }
    let side = |pi: i64| -> Result<LiveSide, EngineError> {
        let p = env.core.p(pi);
        let me = pi == viewer;
        let hand = p.visible_hand(me);
        let hidden_count = p.hand.iter().filter(|c| !c.public_known).count();
        let banished: Vec<_> = if me {
            p.banished.iter().map(|c| c.card_id).collect()
        } else {
            env.core
                .public_banished
                .iter()
                .filter(|r| r.owner as i64 == pi && r.flags & 1 != 0)
                .map(|r| {
                    (r.card as usize)
                        .checked_sub(2)
                        .and_then(|index| bundle().cards.get(index))
                        .map(|c| c.card_id)
                        .ok_or_else(|| EngineError::Internal("Invalid banished card token".into()))
                })
                .collect::<Result<_, _>>()?
        };
        let mut deck = vec![];
        let mut deck_info = vec![];
        if me {
            if p.deck.iter().any(|d| d.mods.is_some()) {
                let mut entries: Vec<_> = p
                    .deck
                    .iter()
                    .map(|d| {
                        let info = d.mods.as_ref().map(|m| LiveDeckInfo {
                            spellboost: m.spellboost_count,
                            cost_modifiers: m.cost_modifiers.iter().map(|m| LiveModifier::cost(m, viewer)).collect(),
                            stat_modifiers: m.stat_modifiers.iter().map(|m| LiveModifier::stats(m, viewer)).collect(),
                        });
                        (d.card.card_id, info)
                    })
                    .collect();
                entries.sort_unstable();
                (deck, deck_info) = entries.into_iter().unzip();
            } else {
                deck = p.deck.iter().map(|d| d.card.card_id).collect();
                deck.sort_unstable();
            }
        }
        Ok(LiveSide {
            class_id: p.class_id,
            hp: p.health,
            max_hp: Some(p.max_health),
            pp: p.mana,
            max_pp: p.max_mana,
            evo: p.evolution_points,
            super_evo: p.super_evolution_points,
            turns_started: p.turns_started,
            evolved_this_turn: p.evolved_this_turn,
            super_evolved_this_turn: p.super_evolved_this_turn,
            cards_played_this_turn: p.cards_played_this_turn,
            cards_used_this_turn: p.cards_used_this_turn.iter().map(|c| c.card_id).collect(),
            attackers_this_turn: p.attackers_this_turn.iter().map(|c| c.card_id).collect(),
            amulets_activated_this_turn: p.amulets_activated_this_turn.iter().map(|c| c.card_id).collect(),
            shadows: p.shadows,
            extra_pp_available: Some(p.extra_pp_available),
            extra_pp_uses: Some(p.extra_pp_uses),
            extra_pp_active: p.extra_pp_active_turn == Some(env.core.state.turn()),
            extra_pp_pending: p.extra_pp_pending,
            hand: hand.iter().filter(|c| me || c.public_known).map(|c| c.definition.card_id).collect(),
            hand_info: if me {
                p.hand
                    .iter()
                    .map(|c| LiveHand {
                        private_copy: has_copy_source(c.origin, c.source_origin),
                        from_token: c.source_origin == Some(CardOrigin::Token),
                        stat_modifiers: c.stat_modifiers.iter().map(|m| LiveModifier::stats(m, viewer)).collect(),
                        origin: (c.origin != CardOrigin::Deck).then_some(c.origin),
                        cost: Some(c.current_cost()),
                        cost_modifiers: c.cost_modifiers.iter().map(|m| LiveModifier::cost(m, viewer)).collect(),
                        atk: c.attack().filter(|&v| Some(v) != c.definition.attack),
                        hp: c.life().filter(|&v| Some(v) != c.definition.life),
                        kw: rt_names_sorted(c.effective_rt() & !c.definition.intrinsic_rt())
                            .into_iter()
                            .map(String::from)
                            .collect(),
                        kw_removed: rt_names_sorted(c.definition.intrinsic_rt() & !c.effective_rt())
                            .into_iter()
                            .map(String::from)
                            .collect(),
                        last_words_removed: c.last_words_removed,
                        effect_destroy_immunity: c.effect_destroy_immunity,
                        granted_last_words: c
                            .granted_last_words
                            .iter()
                            .filter_map(|ops| LiveGrant::find(ops, None))
                            .collect(),
                        spellboost: c.spellboost_count,
                        ub_bonus: c.evolutions_while_in_hand + c.union_burst_gauge_bonus,
                        fusion_used: c.fusion_used_turn == Some(env.core.state.turn()),
                        public_known: c.public_known,
                    })
                    .collect()
            } else {
                vec![]
            },
            hand_span: p.public_hand_span(),
            known_hand: hand
                .iter()
                .enumerate()
                .filter(|(_, c)| c.public_known)
                .map(|(slot, c)| LiveKnownHand { slot, card: c.definition.card_id })
                .collect(),
            known_runtime: hand.iter().enumerate().filter_map(|(slot, c)| known::view(c, slot, viewer)).collect(),
            hidden_costs: hidden_costs(&hand, viewer),
            copy_constraints: constraints(&hand, viewer, me),
            hand_links: p.hand_links.to_vec(),
            unplaced_copy_discounts: p.unplaced_copy_discounts.to_vec(),
            hand_hidden: if me { 0 } else { hidden_count },
            fusions: view_fusions(env, pi, viewer, &hand)?,
            spent_materials: fusions::spent(env, pi, viewer),
            deck,
            deck_info,
            initial_deck_size: p.initial_deck_size,
            deck_changes: p.deck_changes.to_vec(),
            empty_deck_outcome: (p.empty_deck_outcome != EmptyDeckOutcome::Defeat).then_some(p.empty_deck_outcome),
            deck_count: p.deck.len(),
            deck_list: if me { env.core.deck_lists[pi as usize].iter().map(|c| c.card_id).collect() } else { vec![] },
            revealed: expand(&revealed(env, pi)),
            graveyard: p.graveyard.iter().filter(|g| me || g.identity_public()).map(|g| g.definition.card_id).collect(),
            graveyard_burns: p
                .graveyard
                .iter()
                .enumerate()
                .filter(|(_, g)| !g.identity_public())
                .map(|(slot, g)| LiveBurn { slot, hand_full: g.entry_cause == "hand_full" })
                .collect(),
            graveyard_info: p
                .graveyard
                .iter()
                .enumerate()
                .filter_map(|(slot, g)| {
                    let cause = LiveGraveCause::from_str_opt(g.entry_cause)?;
                    let origin = g.origin.for_viewer(g.definition, g.source_origin, me);
                    Some(LiveGraveInfo {
                        slot,
                        cause,
                        origin: (origin != CardOrigin::Deck).then_some(origin),
                        private_copy: me && has_copy_source(g.origin, g.source_origin),
                        from_token: me && g.source_origin == Some(CardOrigin::Token),
                    })
                })
                .collect(),
            destroyed: view_destroyed(&env.core.state, pi, me),
            played: p.plays.cards().map(|c| c.card_id).collect(),
            played_card_base_costs: p.plays.base_costs().collect(),
            public_history: history::view(env, pi),
            entered: env
                .core
                .state
                .follower_entries
                .iter()
                .filter(|r| r.owner == pi)
                .map(|r| r.definition.card_id)
                .collect(),
            emblems: p
                .emblems
                .iter()
                .map(|crest| LiveEmblem {
                    id: crest.emblem_id.to_string(),
                    countdown: crest.countdown,
                    countdown_before: crest.countdown_before,
                    activation_counts: crest.activation_counts.clone(),
                    once_per_turn_used: crest.once_per_turn_used.clone(),
                    random_choice_history: view_choices(&crest.random_choice_history),
                    listeners: view_listeners(&env.core.state, crest.entity_id, crest.source_card_id()),
                })
                .collect(),
            faiths: p
                .faiths
                .iter()
                .map(|f| LiveFaith {
                    id: f.faith_id().to_string(),
                    value: f.value,
                    granted_abilities: f.granted_abilities.iter().map(|a| a.ability_id.to_string()).collect(),
                    mode_selection_bonus: f.mode_selection_bonus,
                })
                .collect(),
            leader_barrier_charges: p.leader_barrier_charges,
            leader_damaged_this_turn: p.leader_damaged_this_turn,
            leader_damage_modifiers: p
                .leader_damage_modifiers
                .iter()
                .filter_map(|m| {
                    let source = if m.lifetime.duration() == ModifierDuration::WhileSourceInPlay {
                        let (seat, slot) = env.core.leader_damage_source_slot(m)?;
                        Some(LiveDamageSource { side: seat ^ viewer, slot, card: m.source_card_id? })
                    } else {
                        None
                    };
                    let value = LiveLeaderDamage { mode: m.mode, amount: m.amount, source };
                    Some(LiveModifier::view(value, m.lifetime, viewer))
                })
                .collect(),
            followers_evolved_this_match: p.followers_evolved_this_match,
            cooperation: (p.cooperation > 0).then_some(p.cooperation),
            follower_leader_attacks_last_turn: p.follower_leader_attacks_last_turn,
            follower_leader_attacks_this_turn: p.follower_leader_attacks_this_turn,
            banished_hidden: p.banished.len().saturating_sub(banished.len()) as i64,
            banished,
            board: p.board.iter().map(|b| view_board(b, &env.core.state, viewer, me)).collect(),
        })
    };
    Ok(LiveSpec {
        seed,
        turn: Some(env.core.state.turn()),
        first: if env.core.state.first_player() == viewer { 0 } else { 1 },
        me: side(viewer)?,
        opp: side(1 - viewer)?,
    })
}
