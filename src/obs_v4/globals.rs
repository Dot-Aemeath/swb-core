//! Match state, resources, choice summary and public progress.
use super::*;
impl View<'_> {
    pub(super) fn globals(&self, out: &mut [u8]) -> RuleResult {
        let Self { e, st, me, op, perspective, unknown, summary, .. } = *self;
        // --------------------------------------------------------- 1. globals (92 B)
        let g = &mut out[V4_GLOBALS_OFF..V4_GLOBALS_OFF + V4_GLOBALS_SIZE];
        g[0] = OBS_V4_VERSION;
        g[1] = unknown.format_id;
        g[2] = c8(st.turn());
        g[3] = match st.phase() {
            Phase::Mulligan => 0,
            Phase::Main => 1,
            Phase::AwaitingChoice => 2,
            Phase::Finished => 3,
        };
        g[4] = (st.active_player() == perspective) as u8;
        g[5] = (st.first_player() == perspective) as u8;
        g[6] = c8(me.class_id);
        g[7] = c8(op.class_id);
        g[8] = c8(me.health);
        g[9] = c8(op.health);
        g[10] = c8(me.max_health);
        g[11] = c8(op.max_health);
        g[12] = c8(me.mana);
        g[13] = c8(me.max_mana);
        g[14] = c8(op.max_mana);
        g[15] = c8(me.evolution_points);
        g[16] = c8(me.super_evolution_points);
        g[17] = c8(op.evolution_points);
        g[18] = c8(op.super_evolution_points);
        g[19] = c8(me.deck.len() as i64);
        g[20] = c8(op.deck.len() as i64);
        g[21] = c8(me.hand.len() as i64);
        g[22] = c8(op.hand.len() as i64);
        g[23] = c8(me.shadows);
        g[24] = c8(op.shadows);
        g[25] = c8(me.cooperation);
        g[26] = c8(op.cooperation);
        g[27] = c8(me.cards_played_this_turn);
        g[28] = c8(me.turns_started);
        g[29] = c8(op.turns_started);
        g[30] = (me.evolved_this_turn as u8)
            | ((me.super_evolved_this_turn as u8) << 1)
            | ((op.evolved_this_turn as u8) << 2)
            | ((op.super_evolved_this_turn as u8) << 3)
            | ((me.extra_pp_available as u8) << 4)
            | ((me.extra_pp_pending as u8) << 5)
            | ((op.extra_pp_available as u8) << 6)
            | ((me.extra_pp_refresh_done as u8) << 7);
        let me_dmg = e.leader_damage_summary(perspective);
        let op_dmg = e.leader_damage_summary(1 - perspective);
        g[31] = (op.extra_pp_refresh_done as u8)
            | (((me.empty_deck_outcome == EmptyDeckOutcome::Victory) as u8) << 1)
            | (((op.empty_deck_outcome == EmptyDeckOutcome::Victory) as u8) << 2)
            | ((me_dmg.active as u8) << 3)
            | ((op_dmg.active as u8) << 4)
            | (((me.follower_leader_attacks_this_turn > 0) as u8) << 5)
            | (((op.follower_leader_attacks_last_turn > 0) as u8) << 6)
            | (((me.follower_leader_attacks_last_turn > 0) as u8) << 7);
        g[32] = c8(me.earth_sigils());
        g[33] = c8(op.earth_sigils());
        g[34] = c8(me.clues());
        g[35] = c8(op.clues());
        g[36] = c8(me.followers_evolved_this_match);
        g[37] = c8(op.followers_evolved_this_match);
        g[38] = c8(me.followers_destroyed_this_turn);
        g[39] = c8(me.amulets_activated_this_turn.len() as i64);
        g[40] = c8(me.follower_attacks_this_turn);
        g[41] = c8(me.graveyard.len() as i64);
        g[42] = c8(op.graveyard.len() as i64);
        g[43] = c8(me.banished.len() as i64);
        g[44] = c8(op.banished.len() as i64);
        g[45] = c8(me.plays.len() as i64);
        g[46] = c8(op.plays.len() as i64);
        g[47] = c8(me.leader_barrier_charges);
        g[48] = c8(op.leader_barrier_charges);
        g[49] = c8(me_dmg.additive.saturating_neg());
        g[50] = if me_dmg.replacements.is_empty() { 255 } else { 0 };
        g[51] = c8(op_dmg.additive.saturating_neg());
        g[52] = if op_dmg.replacements.is_empty() { 255 } else { 0 };

        let me_evo_turn = e.evolution_unlock_turn(perspective);
        let me_sevo_turn = e.super_evolution_unlock_turn(perspective);
        let op_evo_turn = e.evolution_unlock_turn(1 - perspective);
        let op_sevo_turn = e.super_evolution_unlock_turn(1 - perspective);
        g[53] = ((me.turns_started >= me_evo_turn) as u8)
            | (((me.turns_started >= me_sevo_turn) as u8) << 1)
            | (((op.turns_started >= op_evo_turn) as u8) << 2)
            | (((op.turns_started >= op_sevo_turn) as u8) << 3);
        g[54] = c8((me_evo_turn - me.turns_started).max(0));
        g[55] = c8((me_sevo_turn - me.turns_started).max(0));
        g[56] = c8((op_evo_turn - op.turns_started).max(0));
        g[57] = c8((op_sevo_turn - op.turns_started).max(0));

        g[58] = c8(me.emblems.len() as i64);
        g[59] = c8(op.emblems.len() as i64);
        g[60] = c8(me.faiths.len() as i64);
        g[61] = c8(op.faiths.len() as i64);
        g[62] = c8(me.faiths.iter().map(|f| f.value).sum());
        g[63] = c8(op.faiths.iter().map(|f| f.value).sum());

        // Pending choice metadata (bytes 64..74, strictly decider-only!)
        if let Some(req) = summary.request {
            g[64] = encode_choice_kind(req.choice_kind);
            g[65] = c8(req.target_count);
            g[66] = c8(req.selected_options.len() as i64);
            g[67] = c8(req.options.len() as i64);
        }
        if let Some(source) = summary.source {
            put_u16(g, 68, card_token_v4_rule(source)? as u32);
        }
        g[70] = summary.flags;
        g[71] = summary.depth;
        g[72] = summary.confirm;
        g[73] = summary.cancel;
        g[74] = unknown.global_unknown;
        // g[75..77] public_log totals and g[77..83] match record totals filled below.
        for (byte, card) in g[83..92].iter_mut().zip(&me.hand) {
            *byte = crate::obs::hand_runtime(card);
        }

        out[V4_EXTRA_PP_OFF] = crate::obs::extra_pp_flags(me, op, st.turn());
        out[V4_PLAYED_COSTS_OFF] = crate::obs::played_cost_mask(me);
        out[V4_PLAYED_COSTS_OFF + 1] = crate::obs::played_cost_mask(op);
        for (side, progress) in crate::obs::entries::both(st, perspective).iter().enumerate() {
            let off = V4_ENTRY_PROGRESS_OFF + 4 * side;
            put_u16(out, off, progress.artifacts as u32);
            out[off + 2] = progress.subjects;
            out[off + 3] = progress.drache;
        }
        out[V4_LEADER_DAMAGE_BONUS_OFF] = c8(me_dmg.additive);
        out[V4_LEADER_DAMAGE_BONUS_OFF + 1] = c8(op_dmg.additive);
        out[V4_OPP_COST_CHANGES_OFF..V4_OPP_COST_CHANGES_OFF + 2]
            .copy_from_slice(&crate::obs::public_hand_cost_changes(op));

        Ok(())
    }
}
