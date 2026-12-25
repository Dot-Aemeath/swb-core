//! Compact `uint8` observation ("swb-core obs u8 v2") from the decision
//! player's perspective. Card identities are dense bundle indices + 1 (u16
//! LE, 0 = empty), so the network embeds them; every scalar is clamped to
//! 0..=255. Fixed length, no hidden information: the opponent's hand and both
//! decks contribute counts only.
//!
//! Byte layout
//!
//! ```text
//!   [0, 32)     globals. Bytes 23 and 24 retain their low three flags.
//!               Their upper five bits sum public additions and reductions
//!               on the opponent's hand respectively (saturating at 31).
//!               Never read private prices to estimate an effective cost.
//!   [32, 104)   own hand: 9 slots x 8. Byte 5 bits 5..7: fusion
//!               progress. Visible name count for name-based damage,
//!               eligible material mask in filter order for distinct-ID
//!               transforms, or 1 for a new name on a material option.
//!   [104, 224)  boards: own 5 slots then enemy 5 slots, x 12
//!               Unit bytes 5..6: runtime keywords in bits 0..8,
//!               attack bans against followers (9..10) and leaders
//!               (11..12): 0 none, 1 this turn, 2 through next turn,
//!               3 indefinite. Independent of readiness and Rush.
//!               Bits 13..15 hold visible fusion progress as in hand,
//!               or the set of used non-repeating random options
//!               (bit i = option i in card text order).
//!               Unit byte 9: lost printed text, granted Last Words,
//!               then permanent and temporary attack limits minus one
//!               (two bits each). Byte 8 still counts unused attacks.
//!               All board slots: byte 9 bits 6..7 hold trigger progress.
//!               Unit byte 10 stays 0. Byte 11 holds additional Barrier
//!               charges after the first (byte 7 bit 4).
//!   [224, 288)  pending choice options: 16 x 4
//!               (for modes, slot = index in the original choice).
//!               In a board choice, earlier bound picks follow the
//!               g[30] buttons as context only. Only buttons are legal.
//!   [288, 296)  leader area: own/enemy emblem + faith counts and sums.
//!               Bytes 288/289: number of emblems in bits 0..2. Bits
//!               3..7 mark played base costs 1..5 (own / opponent).
//!               Bytes 290 and 291 keep the number of faiths in bits
//!               0..2. Bits 3..7 count permanent grants, including extra
//!               mode selections (up to 31). One faith per current class.
//!   -- v1 --
//!   [296, 303)  header: version, graveyard / public-log / banished counts
//!   [303]       Leader damage, own low nibble, opponent high nibble.
//!               Bits 0..2 signed additive adjustment (-4..3), bit 3
//!               replaces positive damage with zero after adjustments.
//!   [304, 400)  own graveyard, newest first: 32 x 3 (card u16, flags)
//!   [400, 496)  enemy graveyard, same
//!   [496, 656)  own public card history, newest first: 40 x 4
//!               (card u16, kind, turn)
//!   [656, 816)  enemy public card history, same
//!               Kind uses the low nibble. In slots 34..39 (zero based),
//!               the high nibbles also carry public entry progress even
//!               if there is no log item. The first three nibbles encode
//!               Artifact names, then one Test Subject counter and two
//!               Drache counter nibbles. Least significant nibble first.
//!   -- v2 --
//!   [816, 832)  globals 2: class ids, max health, evolutions this match,
//!               enemy cooperation, own followers destroyed / amulets
//!               activated this turn, empty-deck outcomes (see `V2G_*`).
//!               825..827: own and enemy deck-out victory in bit 0.
//!               Bits 1..5: option 2 used by the corresponding emblem.
//!               Bits 6..7: played base costs 6 and 7 respectively.
//!               827..832: trigger progress by emblem slot, own bits 0..1,
//!               enemy bits 2..3. Progress = used this turn for a once-only
//!               trigger, count modulo period for cyclic effects, or uses
//!               so far for effects with a finite activation limit.
//!               Non-repeating rolls instead mark used options 0 and 1.
//!               Bits 4..5 and 6..7 hold own and enemy follower attack
//!               deficits by board slot (0, 1, 2 or 3+, respectively).
//!   [832, 862)  emblems: own 5 then enemy 5, x 3 (source card u16,
//!               countdown + 1 or 0 = none)
//!   [862, 886)  faiths: own 4 then enemy 4, x 3 (source card u16, value)
//!   [886, 895)  own hand runtime per slot: added Storm, Rush, Ward, Bane
//!               (bits 0-3), lost Last Words (bit 4), granted Last Words
//!               count (bits 5-7, capped at 7)
//!   [895, 896)  Extra PP: paid this turn (bit 0), opponent pending (bit 1),
//!               opponent paid this turn (bit 2). Own pending stays at 24:1.
//!               Bits 3 and 4: own / opposing played base cost 8.
//! ```
//!
//! Board slot, amulets (v2): byte 2 clue count, byte 3 = 1 when activated
//! this turn; bytes 10-11 countdown and earth sigils as in v0.
//! Emblem / faith card: dense index + 1 of the source card, 0xFFFF when the
//! source card is not in the bundle.
//!
//! Graveyard flags: bits 0-2 cause (1 spell resolved, 2 combat, 3 zero
//! health, 4 effect destroy, 5 countdown / earth sigil, 6 discard, 7 overdraw
//! or full hand, 0 other), bit 3 token, bit 4 derived, bit 5 follower, bit 6
//! spell, bit 7 amulet.
//! History kinds: 1 played, 2 discarded, 3 token added to hand, 4 returned to
//! hand, 5 banished from the board.

pub(crate) mod entries;
pub(crate) mod fusion;

use crate::engine::{Engine, EngineError};
use crate::kw::Rt;
use crate::state::*;

pub const OBS_VERSION: u8 = 2;
pub const OBS_SIZE: usize = 896;
pub const OBS_V3_VERSION: u8 = 3;
pub const OBS_V3_SIZE: usize = 1024;
pub const ORACLE_OBS_SIZE: usize = 256;
const V3_DECK_OFF: usize = OBS_SIZE; // [896, 976): 40 x u16 LE sorted own remaining deck
const V3_DECK_SLOTS: usize = 40;
const V3_CHOICE_META_OFF: usize = 976; // [976, 984): 8 bytes choice source + unlock flags
pub const V3_HAND_EXT_OFF: usize = 984; // [984, 993): 9 x 1B own hand fusion/public/immunity/selected
pub const V3_CHOICE_EXT_OFF: usize = 993; // [993, 995): 2B confirm_slot / cancel_slot (1..=16, 0=none)
pub const V3_OPP_KNOWN_HAND_OFF: usize = 995; // [995, 1013): 9 x u16 LE opponent public_known hand cards (0=hidden)
pub const V3_BOARD_EXT_OFF: usize = 1013; // [1013, 1023): 10 x 1B board unit/amulet ext flags
pub const V3_GLOBAL_EXT_OFF: usize = 1023; // [1023, 1024): 1B global public flags
const _: () = assert!(
    V3_DECK_OFF + V3_DECK_SLOTS * 2 == V3_CHOICE_META_OFF
        && V3_CHOICE_META_OFF + 8 == V3_HAND_EXT_OFF
        && V3_HAND_EXT_OFF + 9 == V3_CHOICE_EXT_OFF
        && V3_CHOICE_EXT_OFF + 2 == V3_OPP_KNOWN_HAND_OFF
        && V3_OPP_KNOWN_HAND_OFF + 18 == V3_BOARD_EXT_OFF
        && V3_BOARD_EXT_OFF + 10 == V3_GLOBAL_EXT_OFF
        && V3_GLOBAL_EXT_OFF + 1 == OBS_V3_SIZE
);
const HAND_OFF: usize = 32;
const BOARD_OFF: usize = 104;
const CHOICE_OFF: usize = 224;
const LEADER_OFF: usize = 288;
const V1_OFF: usize = 296;
pub const LEADER_DAMAGE_OFF: usize = V1_OFF + 7;
const GY_OFF: usize = 304;
const GY_SLOTS: usize = 32;
const GY_W: usize = 3;
const LOG_OFF: usize = GY_OFF + 2 * GY_SLOTS * GY_W;
const LOG_SLOTS: usize = 40;
const LOG_W: usize = 4;
const V2_OFF: usize = LOG_OFF + 2 * LOG_SLOTS * LOG_W;
const EMBLEM_OFF: usize = V2_OFF + 16;
const EMBLEM_SLOTS: usize = 5;
const FAITH_OFF: usize = EMBLEM_OFF + 2 * EMBLEM_SLOTS * 3;
const FAITH_SLOTS: usize = 4;
pub const HAND_RUNTIME_OFF: usize = FAITH_OFF + 2 * FAITH_SLOTS * 3;
pub const EXTRA_PP_OFF: usize = HAND_RUNTIME_OFF + 9;
const _: () = assert!(V2_OFF == 816 && EXTRA_PP_OFF + 1 == OBS_SIZE);

pub(crate) mod choice;
mod compact;
mod oracle;
mod signals;
pub use compact::{encode, encode_v3, encode_v3_with_page, encode_with_page};
pub use oracle::encode_oracle;
pub(crate) use signals::*;

// v2 globals, offsets from `V2_OFF`.
pub const V2G_CLASS: usize = 0; // own, enemy
pub const V2G_MAX_HEALTH: usize = 2; // own, enemy
pub const V2G_EVOLVED_MATCH: usize = 4; // own, enemy followers_evolved_this_match
pub const V2G_ENEMY_COOPERATION: usize = 6;
pub const V2G_OWN_DESTROYED_TURN: usize = 7;
pub const V2G_OWN_AMULETS_ACTIVATED: usize = 8;
pub const V2G_EMPTY_DECK: usize = 9; // own, enemy: bit 0 victory, bits 1..5 third emblem option
pub const V2G_EMBLEM_PROGRESS: usize = 11; // 5 bytes, low nibble for emblem uses, high for attack deficits

fn source_card(card_id: i64) -> u32 {
    crate::bundle::bundle().card(card_id).map_or(u16::MAX as u32, |c| c.index + 1)
}

pub(crate) fn validate_output(perspective: i64, size: usize, required: usize, name: &str) -> Result<(), EngineError> {
    if !matches!(perspective, 0 | 1) {
        return Err(EngineError::Illegal(format!("invalid observation player {perspective}")));
    }
    if size < required {
        return Err(EngineError::Illegal(format!("{name} buffer length {size} < required {required}")));
    }
    Ok(())
}

pub fn obs_version() -> u8 {
    OBS_VERSION
}

#[inline]
fn c8(x: i64) -> u8 {
    x.clamp(0, 255) as u8
}

#[inline(always)]
fn put_u16(buf: &mut [u8], at: usize, v: u32) {
    let v = v.min(u16::MAX as u32) as u16;
    buf[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

#[inline]
fn encode_hand_slot(c: &HandCard, out: &mut [u8], b: usize, turns_started: i64) {
    put_u16(out, b, c.definition.index + 1);
    out[b + 2] = c8(c.current_cost());
    out[b + 3] = c8(c.attack().unwrap_or(0));
    out[b + 4] = c8(c.life().unwrap_or(0));
    out[b + 5] = (c.definition.is_follower as u8)
        | ((c.definition.is_spell as u8) << 1)
        | ((c.definition.is_amulet as u8) << 2)
        | ((c.cannot_be_played() as u8) << 3)
        | (((c.cost_modifiers.len() + c.stat_modifiers.len() > 0) as u8) << 4);
    out[b + 6] = c8(c.spellboost_count);
    out[b + 7] = c8(c.union_burst_gauge(turns_started));
}

#[inline]
fn encode_sorted_deck_bag(deck: &DrawPile, out: &mut [u8]) {
    let sorted = deck.sorted_indices();
    for (dst, &index) in out.as_chunks_mut::<2>().0.iter_mut().take(V3_DECK_SLOTS).zip(sorted.iter()) {
        dst.copy_from_slice(&index.saturating_add(1).to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deck_cache_accounts_for_cards_beyond_the_observation_slots() {
        let b = crate::bundle::load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
        let mut deck = DrawPile::from(vec![DeckEntry::plain(&b.cards[2]); V3_DECK_SLOTS]);
        for tail in [None, Some(1), Some(0), Some(2), None] {
            deck.truncate(V3_DECK_SLOTS);
            if let Some(i) = tail {
                deck.push(DeckEntry::plain(&b.cards[i]));
            }
            let mut expected = deck.iter().map(|d| d.card.index + 1).collect::<Vec<_>>();
            expected.sort_unstable();
            let mut encoded = [0; V3_DECK_SLOTS * 2];
            let mut direct = encoded;
            for (i, &v) in expected.iter().take(V3_DECK_SLOTS).enumerate() {
                put_u16(&mut direct, 2 * i, v);
            }
            encode_sorted_deck_bag(&deck, &mut encoded);
            assert_eq!(direct, encoded, "tail {tail:?}");
            crate::obs_v4::encode_sorted_deck_bag_v4(&deck, &mut encoded).unwrap();
            assert_eq!(encoded[0] as usize, tail.unwrap_or(2) + 2);
        }
    }
}
