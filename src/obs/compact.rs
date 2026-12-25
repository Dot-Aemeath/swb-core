//! The 896-byte prefix is common to the compact public observations.
//! Write the later bit-packed progress values only after base flags.
use super::*;

pub fn encode(e: &Engine, perspective: i64, out: &mut [u8]) -> Result<(), EngineError> {
    encode_with_page(e, perspective, 0, out)
}

pub fn encode_with_page(e: &Engine, perspective: i64, graveyard_page: usize, out: &mut [u8]) -> Result<(), EngineError> {
    validate_output(perspective, out.len(), OBS_SIZE, "obs")?;
    let view = View::new(e, perspective);
    view.base(graveyard_page, out);
    Ok(())
}

struct View<'a> {
    e: &'a Engine,
    st: &'a GameState,
    me: &'a PlayerState,
    op: &'a PlayerState,
    perspective: i64,
    summary: choice::Summary<'a>,
}

impl<'a> View<'a> {
    fn new(e: &'a Engine, perspective: i64) -> Self {
        let st = &e.state;
        let summary = choice::Summary::new(st, perspective);
        Self { e, st, me: e.p(perspective), op: e.p(1 - perspective), perspective, summary }
    }

    fn base(&self, graveyard_page: usize, out: &mut [u8]) {
        let out: &mut [u8; OBS_SIZE] = (&mut out[..OBS_SIZE]).try_into().unwrap();
        out.fill(0);

        self.resources(out);
        self.cards(out);
        self.choices(graveyard_page, out);
        self.leaders(out);
        self.history(out);
        self.progress(out);
    }
    fn resources(&self, out: &mut [u8; OBS_SIZE]) {
        let Self { st, me, op, perspective, summary, .. } = *self;
        let g = &mut out[..32];
        g[0] = c8(st.turn());
        g[1] = match st.phase() {
            Phase::Mulligan => 0,
            Phase::Main => 1,
            Phase::AwaitingChoice => 2,
            Phase::Finished => 3,
        };
        g[2] = (st.active_player() == perspective) as u8;
        g[3] = (st.first_player() == perspective) as u8;
        g[4] = c8(me.health);
        g[5] = c8(op.health);
        g[6] = c8(me.mana);
        g[7] = c8(me.max_mana);
        g[8] = c8(op.max_mana);
        g[9] = c8(me.evolution_points);
        g[10] = c8(me.super_evolution_points);
        g[11] = c8(op.evolution_points);
        g[12] = c8(op.super_evolution_points);
        g[13] = c8(me.deck.len() as i64);
        g[14] = c8(op.deck.len() as i64);
        g[15] = c8(me.hand.len() as i64);
        g[16] = c8(op.hand.len() as i64);
        g[17] = c8(me.shadows);
        g[18] = c8(op.shadows);
        g[19] = c8(me.cooperation);
        g[20] = c8(me.cards_played_this_turn);
        g[21] = c8(me.turns_started);
        g[22] = c8(op.turns_started);
        g[23] =
            (me.evolved_this_turn as u8) | ((me.super_evolved_this_turn as u8) << 1) | ((op.evolved_this_turn as u8) << 2);
        g[24] = (me.extra_pp_available as u8) | ((me.extra_pp_pending as u8) << 1) | ((op.extra_pp_available as u8) << 2);
        let [increases, reductions] = public_hand_cost_changes(op);
        g[23] |= increases.min(31) << 3;
        g[24] |= reductions.min(31) << 3;
        g[25] = c8(me.earth_sigils());
        g[26] = c8(op.earth_sigils());
        if let Some(r) = summary.request {
            g[27] = 1 + r.choice_kind as u8;
            g[28] = c8(r.target_count);
            g[29] = c8(r.selected_options.len() as i64);
            g[30] = c8(r.options.len() as i64);
        }
        g[31] = c8(me.follower_attacks_this_turn);
        out[EXTRA_PP_OFF] = extra_pp_flags(me, op, st.turn());
    }
    fn cards(&self, out: &mut [u8; OBS_SIZE]) {
        let Self { st, me, op, perspective, .. } = *self;
        let fusion = fusion::hand(st, perspective);
        for (i, c) in me.hand.iter().take(9).enumerate() {
            let b = HAND_OFF + i * 8;

            encode_hand_slot(c, out, b, me.turns_started);

            out[b + 5] |= fusion[i] << 5;
            out[HAND_RUNTIME_OFF + i] = hand_runtime(c);
        }
        for (side, p) in [me, op].iter().enumerate() {
            for (i, ent) in p.board.iter().take(5).enumerate() {
                let b = BOARD_OFF + (side * 5 + i) * 12;
                put_u16(out, b, ent.definition().index + 1);
                match ent {
                    BoardCard::Unit(u) => {
                        out[b + 2] = c8(u.attack);
                        out[V2_OFF + V2G_EMBLEM_PROGRESS + i] |= (u.attack_deficit().min(3) as u8) << (4 + 2 * side);
                        out[b + 3] = c8(u.health);
                        out[b + 4] = c8(u.max_health);
                        let rt = u.effective_rt();
                        put_u16(out, b + 5, rt as u32);
                        out[b + 6] |= attack_bans(u, st.active_player(), p.max_mana) << 1;
                        let mark = if u.random_choice_history.is_empty() {
                            fusion::progress(st, perspective, u.definition.card_id, &u.fused_material_ids)
                        } else {
                            used_options(&u.random_choice_history)
                        };
                        out[b + 6] |= mark << 5;
                        out[b + 7] = (u.can_attack as u8)
                            | ((u.rush_only as u8) << 1)
                            | ((u.evolved as u8) << 2)
                            | ((u.super_evolved as u8) << 3)
                            | (((u.barrier_charges > 0) as u8) << 4)
                            | ((u.ambush_active as u8) << 5)
                            | ((u.summoned_this_turn as u8) << 6)
                            | ((u.can_attack_leader_with_mana(p.max_mana) as u8) << 7);
                        out[b + 8] = c8(u.attacks_remaining);
                        out[b + 11] = c8(u.barrier_charges.saturating_sub(1));
                        out[b + 9] = (u.printed_abilities_removed as u8)
                            | (((!u.granted_last_words.is_empty()) as u8) << 1)
                            | (attack_limits(u) << 2);
                    }
                    BoardCard::Amulet(a) => {
                        out[b + 2] = c8(a.clue_count);
                        out[b + 3] = (a.activated_turn == Some(st.turn())) as u8;
                        out[b + 10] = 1 + c8(a.countdown.unwrap_or(-1) + 1);
                        out[b + 11] = c8(a.earth_sigil_count);
                    }
                }
                if ent.definition().flags.has_board_listener_progress {
                    out[b + 9] |=
                        listener_progress(st, ent.entity_id(), ent.definition().card_id, crate::types::ListenerZone::Board)
                            << 6;
                }
            }
        }
    }

    fn choices(&self, page: usize, out: &mut [u8; OBS_SIZE]) {
        let st = self.st;
        if let Some(r) = self.summary.request {
            for (i, button) in choice::buttons(st, r, page).enumerate() {
                let b = CHOICE_OFF + i * 4;
                out[b] = button.kind;
                out[b + 1] = button.slot;
                let token = button.card.map_or(0, |c| c.definition().index + 1);
                put_u16(out, b + 2, token);
            }
            for (i, (slot, card)) in (r.options.len()..16).zip(choice::bound_board_choices(st, r)) {
                let b = CHOICE_OFF + i * 4;
                out[b] = 1;
                out[b + 1] = slot;
                put_u16(out, b + 2, card.definition().index + 1);
            }
        }
    }

    fn leaders(&self, out: &mut [u8; OBS_SIZE]) {
        let Self { me, op, .. } = *self;
        let l = &mut out[LEADER_OFF..LEADER_OFF + 8];
        for (side, p) in [me, op].into_iter().enumerate() {
            l[side] = p.emblems.len().min(7) as u8;
            // Each constructed class has at most one faith, and each faith
            // has a single kind of upgrade. V4 records both fields per slot.
            let grants = p.faiths.iter().fold(0u8, |n, f| {
                n.saturating_add(c8(f.mode_selection_bonus)).saturating_add(f.granted_abilities.len().min(31) as u8)
            });
            l[2 + side] = (p.faiths.len().min(7) as u8) | (grants.min(31) << 3);
        }
        l[4] = c8(me.faiths.iter().map(|f| f.value).sum());
        l[5] = c8(op.faiths.iter().map(|f| f.value).sum());
        l[6] = c8(me.leader_barrier_charges);
        l[7] = c8(op.leader_barrier_charges);
    }
    fn history(&self, out: &mut [u8; OBS_SIZE]) {
        let Self { e, st, me, op, perspective, .. } = *self;
        let pi = perspective as u8;
        out[V1_OFF] = OBS_VERSION;
        out[V1_OFF + 1] = c8(me.graveyard.len() as i64);
        out[V1_OFF + 2] = c8(op.graveyard.len() as i64);
        let mut log_totals = [0i64; 2];
        let mut log_written = [0usize; 2];
        let mut iter = e.public_log.iter().rev();
        for x in iter.by_ref() {
            let side = usize::from(x.owner != pi);
            log_totals[side] += 1;
            let i = log_written[side];
            if i < LOG_SLOTS {
                let b = LOG_OFF + (side * LOG_SLOTS + i) * LOG_W;
                put_u16(out, b, x.card as u32);
                out[b + 2] = x.kind;
                out[b + 3] = x.turn;
                log_written[side] = i + 1;
                if log_written[0] >= LOG_SLOTS && log_written[1] >= LOG_SLOTS {
                    break;
                }
            }
        }
        for x in iter {
            log_totals[usize::from(x.owner != pi)] += 1;
        }
        for (side, progress) in entries::both(st, perspective).iter().enumerate() {
            // Preserve every event ID, kind and turn, including the oldest
            // records. Only the unused upper four bits are shared.
            let at = LOG_OFF + ((side + 1) * LOG_SLOTS - 6) * LOG_W + 2;
            for (i, nibble) in progress.nibbles().into_iter().enumerate() {
                out[at + i * LOG_W] |= nibble << 4;
            }
        }
        out[V1_OFF + 3] = c8(log_totals[0]);
        out[V1_OFF + 4] = c8(log_totals[1]);
        out[V1_OFF + 5] = c8(me.banished.len() as i64);
        out[V1_OFF + 6] = c8(op.banished.len() as i64);
        for side in 0..2 {
            let damage = e.leader_damage_summary(perspective ^ side);
            let bits = (damage.additive.clamp(-4, 3) as u8 & 7) | (((!damage.replacements.is_empty()) as u8) << 3);
            out[LEADER_DAMAGE_OFF] |= bits << (side * 4);
        }
        for (side, p) in [me, op].iter().enumerate() {
            for (i, g) in p.graveyard.iter().rev().take(GY_SLOTS).enumerate() {
                let b = GY_OFF + (side * GY_SLOTS + i) * GY_W;
                if side == 1 && !g.identity_public() {
                    out[b + 2] = g.cause_v3;
                    continue;
                }
                let d = g.definition;
                put_u16(out, b, d.index + 1);
                out[b + 2] = g.cause_v3
                    | (((g.token && (side == 0 || d.is_token())) as u8) << 3)
                    | ((g.origin.derived_for(d, g.source_origin, g.derived, side == 0) as u8) << 4)
                    | ((d.is_follower as u8) << 5)
                    | ((d.is_spell as u8) << 6)
                    | ((d.is_amulet as u8) << 7);
            }
        }
    }
    fn progress(&self, out: &mut [u8; OBS_SIZE]) {
        let Self { st, me, op, .. } = *self;
        let g = &mut out[V2_OFF..V2_OFF + 16];
        for (k, p) in [me, op].iter().enumerate() {
            g[V2G_CLASS + k] = c8(p.class_id);
            g[V2G_MAX_HEALTH + k] = c8(p.max_health);
            g[V2G_EVOLVED_MATCH + k] = c8(p.followers_evolved_this_match);
            g[V2G_EMPTY_DECK + k] = (p.empty_deck_outcome == crate::types::EmptyDeckOutcome::Victory) as u8;
        }
        g[V2G_ENEMY_COOPERATION] = c8(op.cooperation);
        g[V2G_OWN_DESTROYED_TURN] = c8(me.followers_destroyed_this_turn);
        g[V2G_OWN_AMULETS_ACTIVATED] = c8(me.amulets_activated_this_turn.len() as i64);
        for (side, p) in [me, op].iter().enumerate() {
            let played = played_cost_mask(p);
            out[LEADER_OFF + side] |= played << 3;
            out[V2_OFF + V2G_EMPTY_DECK + side] |= (played & 0x60) << 1;
            out[EXTRA_PP_OFF] |= (played >> 7) << (3 + side);
            for (i, em) in p.emblems.iter().take(EMBLEM_SLOTS).enumerate() {
                let b = EMBLEM_OFF + (side * EMBLEM_SLOTS + i) * 3;
                put_u16(out, b, source_card(em.source_card_id()));
                out[b + 2] = em.countdown.map_or(0, |c| c8(c + 1));
                let progress = if em.random_choice_history.is_empty() {
                    emblem_progress(st, em)
                } else {
                    let mask = used_options(&em.random_choice_history);
                    out[V2_OFF + V2G_EMPTY_DECK + side] |= (mask >> 2) << (i + 1);
                    mask & 3
                };
                out[V2_OFF + V2G_EMBLEM_PROGRESS + i] |= progress << (2 * side);
            }
            for (i, f) in p.faiths.iter().take(FAITH_SLOTS).enumerate() {
                let b = FAITH_OFF + (side * FAITH_SLOTS + i) * 3;
                put_u16(out, b, source_card(f.source_card_id()));
                out[b + 2] = c8(f.value);
            }
        }
    }
}

/// Public V3 observation, 1024 bytes.
///
/// ```text
///   [0, 896)     exact obs_v2 layout (so v2 models can consume obs_v3[:, :896] directly!)
///   [896, 976)   own remaining deck multiset (sorted 40 x u16 LE, zero deck-order leakage)
///   [976, 984)   pending choice source card + semantic flags + evo/sevo unlock flags
///   [984, 993)   own hand ext (9 x 1 B): bits 0..4 fused_count (0..15), bit 4 fusion_used_turn,
///                bit 5 public_known, bit 6 effect_destroy_immunity, bit 7 selected_in_pending_choice
///   [993, 995)   pending choice confirm_slot / cancel_slot (1..=16, 0 = none; decider only)
///                For these Fusion buttons the option's slot identifies
///                the receiving hand card. The button index stays compact.
///   [995, 1013)  opponent public_known hand slots (9 x u16 LE card index + 1, 0 = hidden/empty)
///   [1013, 1023) board ext (own 5 + enemy 5, 1 B each): bit 0 effect_destroy_immunity,
///                bit 1 last_words_removed, bit 2 turn_end_destroy_or_banish,
///                bit 3 cannot_be_targeted_by_enemy_effects, bit 4 forces_enemy_ability_target,
///                bit 5 super_evolved_this_turn, bit 6 granted_turn_end_abilities, bit 7 has_fused_materials
///   [1023]       global ext flags: bit 0 op_super_evolved_this_turn, bit 1 me_extra_pp_refreshed,
///                bit 2 op_extra_pp_refreshed, bit 3 me_leader_dmg_mod, bit 4 op_leader_dmg_mod,
///                bit 5 me_follower_leader_atk_turn, bit 6 op_follower_leader_atk_last_turn,
///                bit 7 me_follower_leader_atk_last_turn
/// ```
pub fn encode_v3(e: &Engine, perspective: i64, out: &mut [u8]) -> Result<(), EngineError> {
    encode_v3_with_page(e, perspective, 0, out)
}

pub fn encode_v3_with_page(e: &Engine, perspective: i64, graveyard_page: usize, out: &mut [u8]) -> Result<(), EngineError> {
    validate_output(perspective, out.len(), OBS_V3_SIZE, "obs_v3")?;
    let view = View::new(e, perspective);
    view.base(graveyard_page, &mut out[..OBS_SIZE]);
    out[OBS_SIZE..OBS_V3_SIZE].fill(0);
    let st = &e.state;
    let me = &st.players[perspective as usize];
    let op = &st.players[(1 - perspective) as usize];
    encode_sorted_deck_bag(&me.deck, &mut out[V3_DECK_OFF..V3_DECK_OFF + V3_DECK_SLOTS * 2]);
    let summary = view.summary;
    let own_pending = summary.request;
    if let (Some(req), Some(slot)) = (own_pending, summary.fusion_slot) {
        for (i, o) in req.options.iter().take(crate::env::MAX_CHOICE_OPTIONS).enumerate() {
            if o.entity_id.is_none() {
                out[CHOICE_OFF + i * 4 + 1] = slot as u8;
            }
        }
    }
    out[V3_CHOICE_EXT_OFF] = summary.confirm;
    out[V3_CHOICE_EXT_OFF + 1] = summary.cancel;
    put_u16(out, V3_CHOICE_META_OFF, summary.source.map_or(0, |c| c.index + 1));
    out[V3_CHOICE_META_OFF + 2] = summary.flags;
    out[V3_CHOICE_META_OFF + 3] = summary.depth;

    let me_evo_turn = e.evolution_unlock_turn(perspective);
    let me_sevo_turn = e.super_evolution_unlock_turn(perspective);
    let op_evo_turn = e.evolution_unlock_turn(1 - perspective);
    let op_sevo_turn = e.super_evolution_unlock_turn(1 - perspective);
    out[V3_CHOICE_META_OFF + 4] = ((me.turns_started >= me_evo_turn) as u8)
        | (((me.turns_started >= me_sevo_turn) as u8) << 1)
        | (((op.turns_started >= op_evo_turn) as u8) << 2)
        | (((op.turns_started >= op_sevo_turn) as u8) << 3);
    out[V3_CHOICE_META_OFF + 5] = c8((me_sevo_turn - me.turns_started).max(0));
    out[V3_CHOICE_META_OFF + 6] = c8((op_sevo_turn - op.turns_started).max(0));
    out[V3_CHOICE_META_OFF + 7] = c8(me.deck.len() as i64);

    for (i, c) in me.hand.iter().take(9).enumerate() {
        let selected = own_pending.is_some_and(|req| req.selected_options.iter().any(|o| o.entity_id == Some(c.entity_id)));
        out[V3_HAND_EXT_OFF + i] = (c.fused_material_ids.len().min(15) as u8)
            | (((c.fusion_used_turn == Some(st.turn())) as u8) << 4)
            | ((c.public_known as u8) << 5)
            | ((c.effect_destroy_immunity as u8) << 6)
            | ((selected as u8) << 7);
    }
    for (i, c) in op.visible_hand(false).iter().take(9).enumerate() {
        if c.public_known {
            put_u16(out, V3_OPP_KNOWN_HAND_OFF + i * 2, c.definition.index + 1);
        }
    }
    for (side, p) in [me, op].iter().enumerate() {
        for (i, ent) in p.board.iter().take(5).enumerate() {
            let at = V3_BOARD_EXT_OFF + side * 5 + i;
            out[at] = match ent {
                BoardCard::Unit(u) => {
                    let mut no_target = false;
                    let mut force_target = false;
                    for m in &u.targeting_restrictions {
                        match m.restriction {
                            TargetingRestriction::CannotBeTargetedByEnemyEffects => no_target = true,
                            TargetingRestriction::ForcesEnemyAbilityTarget => force_target = true,
                        }
                    }
                    (u.effect_destroy_immunity as u8)
                        | ((u.last_words_removed as u8) << 1)
                        | (((u.turn_end_destroy_timings != 0 || u.turn_end_banish_timings != 0) as u8) << 2)
                        | ((no_target as u8) << 3)
                        | ((force_target as u8) << 4)
                        | (((u.super_evolved_turn == Some(st.turn())) as u8) << 5)
                        | (((!u.granted_turn_end_abilities.is_empty()) as u8) << 6)
                        | (((!u.fused_material_ids.is_empty()) as u8) << 7)
                }
                BoardCard::Amulet(a) => ((!a.fused_material_ids.is_empty()) as u8) << 7,
            };
        }
    }
    out[V3_GLOBAL_EXT_OFF] = (op.super_evolved_this_turn as u8)
        | ((me.extra_pp_refresh_done as u8) << 1)
        | ((op.extra_pp_refresh_done as u8) << 2)
        | ((me.leader_damage_modifiers.iter().any(|m| e.leader_damage_modifier_active(m)) as u8) << 3)
        | ((op.leader_damage_modifiers.iter().any(|m| e.leader_damage_modifier_active(m)) as u8) << 4)
        | (((me.follower_leader_attacks_this_turn > 0) as u8) << 5)
        | (((op.follower_leader_attacks_last_turn > 0) as u8) << 6)
        | (((me.follower_leader_attacks_last_turn > 0) as u8) << 7);
    Ok(())
}
