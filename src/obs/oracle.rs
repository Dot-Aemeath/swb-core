//! Privileged training features. No public writer calls this function.
use super::*;
/// Privileged training-only observation (256 B) for the Oracle Critic:
///   [0, 72)    opponent true hand (9 x 8 B, identical layout to own hand)
///   [72, 152)  opponent remaining deck multiset (sorted 40 x u16 LE)
///   [152, 164) top 3 cards of own deck (3 x u16 LE) + top 3 of opp deck (3 x u16 LE)
///   [164, 176) oracle threat scalars
///   [176, 256) reserved (0)
pub fn encode_oracle(e: &Engine, perspective: i64, out: &mut [u8]) -> Result<(), EngineError> {
    validate_output(perspective, out.len(), ORACLE_OBS_SIZE, "oracle")?;
    let out: &mut [u8; ORACLE_OBS_SIZE] = (&mut out[..ORACLE_OBS_SIZE]).try_into().unwrap();
    out.fill(0);
    let st = &e.state;
    let me = &st.players[perspective as usize];
    let op = &st.players[(1 - perspective) as usize];
    for (i, c) in op.hand.iter().take(MAX_HAND).enumerate() {
        encode_hand_slot(c, out, i * 8, op.turns_started);
    }
    encode_sorted_deck_bag(&op.deck, &mut out[72..152]);
    // Deck draws via `deck.pop()` (from the back of the Vec in turns.rs), so the
    // top 3 cards to be drawn next are `deck.iter().rev().take(3)`.
    for (i, d) in me.deck.iter().rev().take(3).enumerate() {
        put_u16(out, 152 + i * 2, d.card.index + 1);
    }
    for (i, d) in op.deck.iter().rev().take(3).enumerate() {
        put_u16(out, 158 + i * 2, d.card.index + 1);
    }
    let next_pp = (op.max_mana + 1).min(10);
    let mut playable_next = 0i64;
    let mut storm_atk = 0i64;
    let mut ward_cnt = 0i64;
    for c in &op.hand {
        if c.current_cost() <= next_pp {
            playable_next += 1;
            if c.definition.is_follower && (c.definition.orig_rt & Rt::Storm.bit() != 0) {
                storm_atk += c.attack().unwrap_or(0).max(0);
            }
            if c.definition.is_follower && (c.definition.orig_rt & Rt::Ward.bit() != 0) {
                ward_cnt += 1;
            }
        }
    }
    out[164] = c8(playable_next);
    out[165] = c8(storm_atk);
    out[166] = c8(ward_cnt);
    out[167] = ((op.turns_started + 1) >= e.evolution_unlock_turn(1 - perspective)) as u8;
    out[168] = ((op.turns_started + 1) >= e.super_evolution_unlock_turn(1 - perspective)) as u8;
    Ok(())
}
