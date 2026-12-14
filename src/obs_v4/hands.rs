//! Own hand slots, sorted known opposing cards and public draw constraints.
use super::*;
pub(super) fn encode_hand_slots_v4(
    e: &Engine,
    pi: i64,
    own_pending: Option<&ChoiceRequest>,
    unknown: Option<&[u8; V4_HAND_SLOTS]>,
    enhance_mask: Option<u16>,
    out: &mut [u8],
) -> RuleResult {
    let p = e.p(pi);
    let hand = &p.hand;
    let turns_started = p.turns_started;
    let current_turn = e.turn();
    let is_decision_owner = own_pending.is_none_or(|r| r.player_index == pi);
    for (i, c) in hand.iter().take(V4_HAND_SLOTS).enumerate() {
        let b = i * V4_HAND_STRIDE;
        put_u16(out, b, card_token_v4_rule(c.definition)? as u32);
        out[b + 2] = c8(c.current_cost());
        out[b + 3] = c8(c.attack().unwrap_or(0));
        out[b + 4] = c8(c.life().unwrap_or(0));
        let modified = !c.cost_modifiers.is_empty() || !c.stat_modifiers.is_empty();
        let fusion_used = c.fusion_used_turn == Some(current_turn);
        let derived = c.origin.is_derived() || c.definition.is_token();
        out[b + 5] = (c.definition.is_follower as u8)
            | ((c.definition.is_spell as u8) << 1)
            | ((c.definition.is_amulet as u8) << 2)
            | ((c.cannot_be_played() as u8) << 3)
            | ((modified as u8) << 4)
            | ((fusion_used as u8) << 5)
            | ((c.public_known as u8) << 6)
            | ((derived as u8) << 7);
        out[b + 6] = c8(c.spellboost_count);
        out[b + 7] = c8(c.union_burst_gauge(turns_started));
        let enhance_active = match enhance_mask {
            Some(mask) => (mask & (1u16 << i)) != 0,
            None => e.selected_enhance_mode(pi, i).is_some(),
        };
        let selected = is_decision_owner
            && own_pending.is_some_and(|req| req.selected_options.iter().any(|o| o.entity_id == Some(c.entity_id)));
        out[b + 8] = (c.fused_material_ids.len().min(15) as u8)
            | ((enhance_active as u8) << 4)
            | ((c.effect_destroy_immunity as u8) << 5)
            | ((c.last_words_removed as u8) << 6)
            | ((selected as u8) << 7);
        out[b + 9] = unknown.map_or(0, |u| u[i]);
    }
    Ok(())
}

impl View<'_> {
    pub(super) fn hands(&self, out: &mut [u8]) -> RuleResult {
        let Self { e, st, op, perspective, unknown, summary, enhance_mask, .. } = *self;
        // --------------------------------------------------------- 2. hand (9 x 10 B)
        out[V4_FUSION_PROGRESS_OFF..V4_FUSION_PROGRESS_OFF + V4_HAND_SLOTS]
            .copy_from_slice(&crate::obs::fusion::hand(st, perspective));
        encode_hand_slots_v4(
            e,
            perspective,
            summary.request,
            Some(&unknown.hand_unknown),
            enhance_mask,
            &mut out[V4_HAND_OFF..V4_HAND_OFF + V4_HAND_SLOTS * V4_HAND_STRIDE],
        )?;

        // --------------------------------------------------------- 3. opp_known_hand (9 x 2 B, sorted multiset!)
        let mut opp_known: [u16; V4_OPP_KNOWN_HAND_SLOTS] = [0; V4_OPP_KNOWN_HAND_SLOTS];
        let mut kn = 0usize;
        for c in &op.hand {
            if c.public_known && kn < V4_OPP_KNOWN_HAND_SLOTS {
                opp_known[kn] = card_token_v4_rule(c.definition)?;
                kn += 1;
            }
        }
        opp_known[..kn].sort_unstable();
        for (i, &tok) in opp_known[..kn].iter().enumerate() {
            put_u16(out, V4_OPP_KNOWN_HAND_OFF + i * V4_OPP_KNOWN_HAND_STRIDE, tok as u32);
        }

        // --------------------------------------------------------- 4. opp_tutor_constraints (6 x 12 B, set-level, NO hand-empty gate!)
        let op_seat = (1 - perspective) as u8;
        let mut ti = 0usize;
        for tc in e.public_tutors.iter().rev() {
            if tc.owner != op_seat {
                continue;
            }
            if ti >= V4_OPP_TUTOR_SLOTS {
                break;
            }
            let b = V4_OPP_TUTOR_OFF + ti * V4_OPP_TUTOR_STRIDE;
            put_u16(out, b, tc.source_card as u32);
            put_u16(out, b + 2, tc.exact_card as u32);
            out[b + 4] = tc.card_type_mask;
            out[b + 5] = tc.class_id;
            out[b + 6] = tc.cost_min;
            out[b + 7] = tc.cost_max;
            out[b + 8] = tc.life_min;
            out[b + 9] = tc.life_max;
            out[b + 10] = if tc.tribe_id < 0 { 255 } else { tc.tribe_id.clamp(0, 254) as u8 };
            out[b + 11] = tc.flags;
            ti += 1;
        }

        Ok(())
    }
}
