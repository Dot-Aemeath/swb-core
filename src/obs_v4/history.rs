//! Public movements, graveyards, banishes, deaths and follower entries.
use super::*;

#[cold]
#[inline(never)]
fn history_vocab_err(tok: u32) -> Box<EngineError> {
    EngineError::internal_box(format!("history card token {tok} exceeds obs_v4 vocab limit {V4_VOCAB_MAX_TOKEN}"))
}

impl View<'_> {
    pub(super) fn history(&self, out: &mut [u8]) -> RuleResult {
        let out: &mut [u8; OBS_V4_SIZE] = (&mut out[..OBS_V4_SIZE]).try_into().unwrap();
        let Self { e, st, me, op, perspective, .. } = *self;
        // --------------------------------------------------------- 9. history (64 x 4 B) + history_masks (16 B)
        let pi = perspective as u8;
        let cur_turn_u8 = c8(st.turn());
        // Public histories can be replaced or edited in place. Count owners in the
        // same pass as the visible records, even after their output slots fill.
        let mut log_totals = [0i64; 2];
        let mut log_written = [0usize; 2];
        let mut valid_mask: u64 = 0;
        let mut cur_turn_mask: u64 = 0;
        let mut log_iter = e.public_log.iter().rev();
        for x in log_iter.by_ref() {
            let side = usize::from(x.owner != pi);
            log_totals[side] += 1;
            let i = log_written[side];
            if i < V4_HISTORY_PER_SIDE {
                let slot = side * V4_HISTORY_PER_SIDE + i;
                let b = V4_HISTORY_OFF + slot * V4_HISTORY_STRIDE;
                let tok = if x.card == 0 { 0u32 } else { (x.card as u32).saturating_add(1) };
                if tok as usize >= V4_VOCAB_MAX_ROWS {
                    return Err(history_vocab_err(tok));
                }
                put_u16(out, b, tok);
                out[b + 2] = x.kind;
                out[b + 3] = x.turn;
                valid_mask |= 1u64 << slot;
                if x.turn == cur_turn_u8 {
                    cur_turn_mask |= 1u64 << slot;
                }
                log_written[side] = i + 1;
                if log_written[0] >= V4_HISTORY_PER_SIDE && log_written[1] >= V4_HISTORY_PER_SIDE {
                    break;
                }
            }
        }
        for x in log_iter {
            log_totals[usize::from(x.owner != pi)] += 1;
        }
        put_u64(out, V4_HISTORY_MASKS_OFF, valid_mask);
        put_u64(out, V4_HISTORY_MASKS_OFF + 8, cur_turn_mask);
        out[V4_GLOBALS_OFF + 75] = c8(log_totals[0]);
        out[V4_GLOBALS_OFF + 76] = c8(log_totals[1]);

        // --------------------------------------------------------- 10. graveyard (64 x 3 B, complete 4-bit cause)
        for (side, p) in [me, op].iter().enumerate() {
            for (i, gr) in p.graveyard.iter().rev().take(V4_GY_PER_SIDE).enumerate() {
                let b = V4_GY_OFF + (side * V4_GY_PER_SIDE + i) * V4_GY_STRIDE;
                if side == 1 && !gr.identity_public() {
                    put_u16(out, b, V4_VOCAB_UNK as u32);
                    out[b + 2] = gr.cause_v4 & 0x0F;
                    continue;
                }
                let d = gr.definition;
                put_u16(out, b, card_token_v4_rule(d)? as u32);
                let ctype = if d.is_follower {
                    1u8
                } else if d.is_spell {
                    2u8
                } else if d.is_amulet {
                    3u8
                } else {
                    0u8
                };
                out[b + 2] = (gr.cause_v4 & 0x0F)
                    | (((gr.token && (side == 0 || d.is_token())) as u8) << 4)
                    | ((gr.origin.derived_for(gr.definition, gr.source_origin, gr.derived, side == 0) as u8) << 5)
                    | (ctype << 6);
            }
        }

        // --------------------------------------------------------- 11. banished (16 x 3 B, with banish_cause)
        let mut ban_written = [0usize; 2];
        for pb in e.public_banished.iter().rev() {
            let side = usize::from(pb.owner != pi);
            let i = ban_written[side];
            if i < V4_BANISHED_PER_SIDE {
                let b = V4_BANISHED_OFF + (side * V4_BANISHED_PER_SIDE + i) * V4_BANISHED_STRIDE;
                put_u16(out, b, pb.card as u32);
                let from_board = pb.flags & 0x01;
                let ctype = (pb.flags >> 1) & 0x03;
                out[b + 2] = (pb.cause & 0x0F) | (from_board << 4) | (ctype << 5);
                ban_written[side] = i + 1;
                if ban_written[0] >= V4_BANISHED_PER_SIDE && ban_written[1] >= V4_BANISHED_PER_SIDE {
                    break;
                }
            }
        }

        // --------------------------------------------------------- 12. destroyed_followers (16 x 3 B)
        let mut df_totals = [0i64; 2];
        let mut df_written = [0usize; 2];
        let cur_turn = st.turn();
        let mut df_iter = st.destroyed_followers.iter().rev();
        for r in df_iter.by_ref() {
            let side = usize::from(r.owner != perspective);
            df_totals[side] += 1;
            let i = df_written[side];
            if i < V4_DESTROYED_FOLLOWERS_PER_SIDE {
                let b = V4_DESTROYED_FOLLOWERS_OFF
                    + (side * V4_DESTROYED_FOLLOWERS_PER_SIDE + i) * V4_DESTROYED_FOLLOWERS_STRIDE;
                put_u16(out, b, card_token_v4_rule(r.definition)? as u32);
                out[b + 2] = (encode_death_cause(r.cause) & 0x0F)
                    | (((r.token && (side == 0 || r.definition.is_token())) as u8) << 4)
                    | ((r.origin.derived_for(r.definition, r.source_origin, r.derived, side == 0) as u8) << 5)
                    | (((r.destroyed_turn == cur_turn) as u8) << 6);
                df_written[side] = i + 1;
                if df_written[0] >= V4_DESTROYED_FOLLOWERS_PER_SIDE && df_written[1] >= V4_DESTROYED_FOLLOWERS_PER_SIDE {
                    break;
                }
            }
        }
        for r in df_iter {
            df_totals[usize::from(r.owner != perspective)] += 1;
        }

        // --------------------------------------------------------- 13. destroyed_amulets (16 x 4 B, with crystallize & countdown)
        let mut da_totals = [0i64; 2];
        let mut da_written = [0usize; 2];
        let mut da_iter = st.destroyed_amulets.iter().rev();
        for r in da_iter.by_ref() {
            let side = usize::from(r.owner != perspective);
            da_totals[side] += 1;
            let i = da_written[side];
            if i < V4_DESTROYED_AMULETS_PER_SIDE {
                let b = V4_DESTROYED_AMULETS_OFF + (side * V4_DESTROYED_AMULETS_PER_SIDE + i) * V4_DESTROYED_AMULETS_STRIDE;
                put_u16(out, b, card_token_v4_rule(r.definition)? as u32);
                let is_cryst = r.play_mode_id.as_deref().is_some_and(|m| m.starts_with("crystallize"));
                out[b + 2] = (encode_death_cause(r.cause) & 0x0F)
                    | ((is_cryst as u8) << 4)
                    | (((r.token && (side == 0 || r.definition.is_token())) as u8) << 5)
                    | ((r.origin.derived_for(r.definition, r.source_origin, r.derived, side == 0) as u8) << 6)
                    | (((r.destroyed_turn == cur_turn) as u8) << 7);
                out[b + 3] = r.summon_countdown.map_or(0, |cd| c8(cd + 1));
                da_written[side] = i + 1;
                if da_written[0] >= V4_DESTROYED_AMULETS_PER_SIDE && da_written[1] >= V4_DESTROYED_AMULETS_PER_SIDE {
                    break;
                }
            }
        }
        for r in da_iter {
            da_totals[usize::from(r.owner != perspective)] += 1;
        }

        // --------------------------------------------------------- 14. follower_entries (16 x 3 B)
        let mut fe_totals = [0i64; 2];
        let mut fe_written = [0usize; 2];
        let mut fe_iter = st.follower_entries.iter().rev();
        for r in fe_iter.by_ref() {
            let side = usize::from(r.owner != perspective);
            fe_totals[side] += 1;
            let i = fe_written[side];
            if i < V4_FOLLOWER_ENTRIES_PER_SIDE {
                let b = V4_FOLLOWER_ENTRIES_OFF + (side * V4_FOLLOWER_ENTRIES_PER_SIDE + i) * V4_FOLLOWER_ENTRIES_STRIDE;
                put_u16(out, b, card_token_v4_rule(r.definition)? as u32);
                out[b + 2] =
                    (r.cause_v4 & 0x0F) | (((r.entered_turn == cur_turn) as u8) << 4) | (((r.cause_v4 == 1) as u8) << 5);
                fe_written[side] = i + 1;
                if fe_written[0] >= V4_FOLLOWER_ENTRIES_PER_SIDE && fe_written[1] >= V4_FOLLOWER_ENTRIES_PER_SIDE {
                    break;
                }
            }
        }
        for r in fe_iter {
            fe_totals[usize::from(r.owner != perspective)] += 1;
        }

        out[V4_GLOBALS_OFF + 77] = c8(df_totals[0]);
        out[V4_GLOBALS_OFF + 78] = c8(df_totals[1]);
        out[V4_GLOBALS_OFF + 79] = c8(da_totals[0]);
        out[V4_GLOBALS_OFF + 80] = c8(da_totals[1]);
        out[V4_GLOBALS_OFF + 81] = c8(fe_totals[0]);
        out[V4_GLOBALS_OFF + 82] = c8(fe_totals[1]);

        Ok(())
    }
}
