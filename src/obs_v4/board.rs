//! Board objects, emblems and faith counters in viewer order.
use super::*;
impl View<'_> {
    pub(super) fn board(&self, out: &mut [u8]) -> RuleResult {
        let out: &mut [u8; OBS_V4_SIZE] = (&mut out[..OBS_V4_SIZE]).try_into().unwrap();
        let Self { st, me, op, perspective, unknown, .. } = *self;
        // --------------------------------------------------------- 5. board (10 x 16 B)
        for (side, p) in [me, op].iter().enumerate() {
            for (i, ent) in p.board.iter().take(5).enumerate() {
                let slot = side * 5 + i;
                let b = V4_BOARD_OFF + slot * V4_BOARD_STRIDE;
                put_u16(out, b, card_token_v4_rule(ent.definition())? as u32);
                match ent {
                    BoardCard::Unit(u) => {
                        out[b + 2] = c8(u.attack);
                        out[V4_ATTACK_DEFICIT_OFF + slot] = c8(u.attack_deficit());
                        out[V4_ATTACK_BANS_OFF + slot] = crate::obs::attack_bans(u, st.active_player(), p.max_mana);
                        out[V4_USED_OPTIONS_OFF + slot] = crate::obs::used_options(&u.random_choice_history);
                        out[V4_FUSION_PROGRESS_OFF + V4_HAND_SLOTS + slot] =
                            crate::obs::fusion::progress(st, perspective, u.definition.card_id, &u.fused_material_ids);
                        out[b + 3] = c8(u.health);
                        out[b + 4] = c8(u.max_health);
                        let rt = u.effective_rt();
                        put_u16(out, b + 5, rt as u32);
                        out[b + 7] = (u.can_attack as u8)
                            | ((u.rush_only as u8) << 1)
                            | ((u.evolved as u8) << 2)
                            | ((u.super_evolved as u8) << 3)
                            | (((u.barrier_charges > 0) as u8) << 4)
                            | ((u.ambush_active as u8) << 5)
                            | ((u.summoned_this_turn as u8) << 6)
                            | ((u.can_attack_leader_with_mana(p.max_mana) as u8) << 7);
                        let mut no_target = false;
                        let mut force_target = false;
                        for m in &u.targeting_restrictions {
                            match m.restriction {
                                TargetingRestriction::CannotBeTargetedByEnemyEffects => no_target = true,
                                TargetingRestriction::ForcesEnemyAbilityTarget => force_target = true,
                            }
                        }
                        let cannot_attack = u.attack_restrictions.iter().any(|m| {
                            m.restriction == AttackRestriction::CannotAttack
                                || (m.restriction == AttackRestriction::CannotAttackUnlessOverflow && p.max_mana < 7)
                        });
                        let turn_end_leave = u.turn_end_destroy_timings != 0 || u.turn_end_banish_timings != 0;
                        out[b + 8] = (u.printed_abilities_removed as u8)
                            | (((!u.granted_last_words.is_empty()) as u8) << 1)
                            | ((u.effect_destroy_immunity as u8) << 2)
                            | ((u.last_words_removed as u8) << 3)
                            | ((cannot_attack as u8) << 4)
                            | ((no_target as u8) << 5)
                            | ((force_target as u8) << 6)
                            | ((turn_end_leave as u8) << 7);
                        out[b + 9] = c8(u.attacks_remaining);
                        out[b + 10] = 0;
                        out[b + 11] = 0;
                        out[b + 12] =
                            (u.fused_material_ids.len().min(15) as u8) | ((u.barrier_charges.clamp(0, 15) as u8) << 4);
                        let damaged = u.health < u.max_health;
                        let sevo_turn = u.super_evolved_turn == Some(st.turn());
                        let has_te = !u.granted_turn_end_abilities.is_empty();
                        out[b + 13] = crate::obs::attack_limits(u)
                            | ((damaged as u8) << 5)
                            | ((sevo_turn as u8) << 6)
                            | ((has_te as u8) << 7);
                        let transformed =
                            u.origin == CardOrigin::Transformed || (side == 0 && u.origin == CardOrigin::PrivateTransform);
                        out[b + 14] = if transformed { 4 } else { 1 };
                    }
                    BoardCard::Amulet(a) => {
                        out[b + 2] = c8(a.clue_count);
                        out[b + 3] = (a.activated_turn == Some(st.turn())) as u8;
                        out[b + 10] = a.countdown.map_or(0, |cd| c8(cd + 1));
                        out[b + 11] = c8(a.earth_sigil_count);
                        out[b + 12] = a.fused_material_ids.len().min(15) as u8;
                        out[b + 13] = a.definition.flags.activation_cost;
                        let is_cryst = a.play_mode_id.as_deref().is_some_and(|m| m.starts_with("crystallize"));
                        out[b + 14] = if is_cryst {
                            3
                        } else if a.origin == CardOrigin::Transformed
                            || (side == 0 && a.origin == CardOrigin::PrivateTransform)
                        {
                            5
                        } else {
                            2
                        };
                    }
                }
                out[b + 15] = unknown.board_unknown[slot];
                if ent.definition().flags.has_board_listener_progress {
                    out[V4_BOARD_PROGRESS_OFF + slot] = crate::obs::listener_progress(
                        st,
                        ent.entity_id(),
                        ent.definition().card_id,
                        crate::types::ListenerZone::Board,
                    );
                }
            }
        }

        // --------------------------------------------------------- 6. emblems (10 x 8 B)
        for (side, p) in [me, op].iter().enumerate() {
            for (i, em) in p.emblems.iter().take(5).enumerate() {
                let slot = side * 5 + i;
                let b = V4_EMBLEM_OFF + slot * V4_EMBLEM_STRIDE;
                put_u16(
                    out,
                    b,
                    cached_source_token_v4_rule(em.definition.source_card_id, em.definition.source_card_index)? as u32,
                );
                out[b + 2] = em.countdown.map_or(0, |c| c8(c + 1));
                let total_acts: i64 = em.activation_counts.iter().map(|(_, v)| *v).sum();
                out[b + 3] = c8(total_acts);
                let mut min_rem: Option<i64> = None;
                let mut has_turn_start = false;
                let mut has_turn_end = false;
                for (ti, tr) in em.definition.triggers.iter().enumerate() {
                    if let Some(mx) = tr.max_activations {
                        let rem = (mx - em.activation_count(ti)).max(0);
                        min_rem = Some(min_rem.map_or(rem, |cur| cur.min(rem)));
                    }
                    match tr.trigger.as_str() {
                        "turn_start" => has_turn_start = true,
                        "turn_end" => has_turn_end = true,
                        _ => {}
                    }
                }
                out[b + 4] = min_rem.map_or(255, |r| r.clamp(0, 254) as u8);
                let aux = em
                    .countdown_before
                    .unwrap_or_else(|| em.random_choice_history.iter().map(|(_, v)| v.len() as i64).sum());
                out[b + 5] = c8(aux);
                out[b + 6] = 0x01u8
                    | ((em.is_permanent() as u8) << 1)
                    | (((!em.once_per_turn_used.is_empty()) as u8) << 2)
                    | (((!em.definition.last_words.is_empty()) as u8) << 3)
                    | ((has_turn_start as u8) << 4)
                    | ((has_turn_end as u8) << 5);
                out[b + 7] = unknown.emblem_unknown[slot];
                out[V4_EMBLEM_PROGRESS_OFF + slot] = crate::obs::emblem_progress(st, em);
                out[V4_USED_OPTIONS_OFF + V4_BOARD_SLOTS + slot] = crate::obs::used_options(&em.random_choice_history);
            }
        }

        // --------------------------------------------------------- 7. faiths (8 x 6 B, 4-bit per-field unknown!)
        for (side, p) in [me, op].iter().enumerate() {
            for (i, f) in p.faiths.iter().take(4).enumerate() {
                let slot = side * 4 + i;
                let b = V4_FAITH_OFF + slot * V4_FAITH_STRIDE;
                put_u16(
                    out,
                    b,
                    cached_source_token_v4_rule(f.definition.source_card_id, f.definition.source_card_index)? as u32,
                );
                out[b + 2] = c8(f.value);
                out[b + 3] = c8(f.mode_selection_bonus);
                out[b + 4] = c8(f.granted_abilities.len() as i64);
                let unk_nibble = (unknown.faith_unknown[slot] & 0x0F) << 4;
                out[b + 5] = 0x01u8
                    | (((!f.granted_abilities.is_empty()) as u8) << 1)
                    | (((f.mode_selection_bonus > 0) as u8) << 2)
                    | unk_nibble;
            }
            // Even if faith slot is empty in simulator state, preserve explicit UNK_FAITH_PRESENCE overlay!
            for i in p.faiths.len()..4 {
                let slot = side * 4 + i;
                let unk = unknown.faith_unknown[slot] & 0x0F;
                if unk != 0 {
                    let b = V4_FAITH_OFF + slot * V4_FAITH_STRIDE;
                    out[b + 5] = unk << 4;
                }
            }
        }

        Ok(())
    }
}
