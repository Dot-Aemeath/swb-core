//! Training-only features. No public observation calls this writer.
use super::*;
/// Privileged training-only `oracle_v4` (256 B).
/// `include_top_deck` defaults to `false` to prevent future draw-order leakage
/// into the Critic.
pub fn encode_oracle_v4(e: &Engine, perspective: i64, include_top_deck: bool, out: &mut [u8]) -> Result<(), EngineError> {
    crate::obs::validate_output(perspective, out.len(), ORACLE_V4_SIZE, "oracle_v4")?;
    out[..ORACLE_V4_SIZE].fill(0);
    let st = &e.state;
    let me = &st.players[perspective as usize];
    let op_pi = 1 - perspective;
    let op = &st.players[op_pi as usize];

    encode_hand_slots_v4(
        e,
        op_pi,
        None,
        None,
        None,
        &mut out[OV4_OPP_HAND_OFF..OV4_OPP_HAND_OFF + OV4_OPP_HAND_SLOTS * OV4_OPP_HAND_STRIDE],
    )?;

    let deck_buf = &mut out[OV4_OPP_DECK_OFF..OV4_OPP_DECK_OFF + OV4_OPP_DECK_SLOTS * OV4_OPP_DECK_STRIDE];
    encode_sorted_deck_bag_v4(&op.deck, deck_buf)?;

    let next_pp = (op.max_mana + 1).min(10);
    let mut playable_next = 0i64;
    let mut storm_atk = 0i64;
    let mut ward_cnt = 0i64;
    let mut total_atk = 0i64;
    let mut followers = 0i64;
    let mut spells = 0i64;
    let mut amulets = 0i64;
    let mut min_cost = 255i64;
    let mut max_cost = 0i64;
    for c in &op.hand {
        let cc = c.current_cost();
        min_cost = min_cost.min(cc);
        max_cost = max_cost.max(cc);
        if c.definition.is_follower {
            followers += 1;
            total_atk += c.attack().unwrap_or(0).max(0);
        } else if c.definition.is_spell {
            spells += 1;
        } else if c.definition.is_amulet {
            amulets += 1;
        }
        if cc <= next_pp {
            playable_next += 1;
            if c.definition.is_follower && (c.definition.orig_rt & Rt::Storm.bit() != 0) {
                storm_atk += c.attack().unwrap_or(0).max(0);
            }
            if c.definition.is_follower && (c.definition.orig_rt & Rt::Ward.bit() != 0) {
                ward_cnt += 1;
            }
        }
    }
    let th = &mut out[OV4_THREAT_OFF..OV4_THREAT_OFF + OV4_THREAT_SIZE];
    th[0] = c8(playable_next);
    th[1] = c8(storm_atk);
    th[2] = c8(ward_cnt);
    th[3] = ((op.turns_started + 1) >= e.evolution_unlock_turn(op_pi)) as u8;
    th[4] = ((op.turns_started + 1) >= e.super_evolution_unlock_turn(op_pi)) as u8;
    th[5] = c8(total_atk);
    th[6] = c8(followers);
    th[7] = c8(spells);
    th[8] = c8(amulets);
    th[9] = if op.hand.is_empty() { 255 } else { c8(min_cost) };
    th[10] = c8(max_cost);
    th[11] = include_top_deck as u8;

    if include_top_deck {
        for (i, d) in me.deck.iter().rev().take(3).enumerate() {
            put_u16(out, OV4_TOP_DECK_OFF + i * 2, card_token_v4_rule(d.card)? as u32);
        }
        for (i, d) in op.deck.iter().rev().take(3).enumerate() {
            put_u16(out, OV4_TOP_DECK_OFF + 6 + i * 2, card_token_v4_rule(d.card)? as u32);
        }
    }
    Ok(())
}
