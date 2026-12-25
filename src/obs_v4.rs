//! V4 public observation (1792 bytes) and independent training oracle (256 bytes).
//! The layout and schema are stable. Public blocks share one viewer
//! context and never call the oracle. Only the acting player gets action
//! metadata. Opposing hand evidence is encoded as an unordered multiset.
use serde_json::json;

use crate::bundle::{bundle, Card};
use crate::engine::{Engine, EngineError};
use crate::env::{
    Env, ACTION_SIZE, ATTACK_OFFSET, CHOICE_OFFSET, END_TURN, EVOLVE_OFFSET, GRAVEYARD_CHOICE_OFFSET, GRAVEYARD_NEXT_PAGE,
    GRAVEYARD_PREV_PAGE, GRAVEYARD_SLOT_OFFSET, MODE_PLAY_OFFSET, PLAY_OFFSET, SUPER_EVOLVE_OFFSET, USE_EXTRA_PP,
};
use crate::error::RuleResult;
use crate::kw::Rt;
use crate::state::*;
use crate::types::EmptyDeckOutcome;
mod actions;
mod board;
mod choices;
mod globals;
mod hands;
mod history;
mod layout;
mod oracle;
mod schema;

pub use crate::digest::sha256_hex;
pub use crate::state::encode_banish_cause;
use hands::encode_hand_slots_v4;
pub use layout::*;
pub use oracle::encode_oracle_v4;
pub use schema::{obs_v4_schema_json, obs_v4_schema_sha256, obs_v4_vocab_json};

// ---------------------------------------------------------------- helpers & enum encoders

#[inline]
fn c8(x: i64) -> u8 {
    x.clamp(0, 255) as u8
}

#[inline]
fn put_u16(buf: &mut [u8], at: usize, v: u32) {
    let v = v.min(u16::MAX as u32) as u16;
    buf[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

#[inline]
fn put_u64(buf: &mut [u8], at: usize, v: u64) {
    buf[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

/// Checked v4 card token from raw bundle index (`index + 2`). Errors if token
/// exceeds `V4_VOCAB_MAX_TOKEN` (`4096`, i.e. 4097 total rows including PAD & UNK).
#[inline]
pub(super) fn card_token_v4_from_index_rule(card_id: i64, index: u32) -> RuleResult<u16> {
    #[cold]
    #[inline(never)]
    fn overflow_err(card_id: i64, index: u32) -> Box<EngineError> {
        EngineError::internal_box(format!("card {card_id} index {index} overflows obs_v4 vocab"))
    }
    #[cold]
    #[inline(never)]
    fn limit_err(card_id: i64, tok: u32) -> Box<EngineError> {
        EngineError::internal_box(format!(
            "card {card_id} token {tok} exceeds obs_v4 vocab limit {V4_VOCAB_MAX_TOKEN} (max rows {V4_VOCAB_MAX_ROWS})",
        ))
    }
    if index < (V4_VOCAB_MAX_ROWS as u32 - V4_VOCAB_CARD_OFFSET) {
        return Ok((index + V4_VOCAB_CARD_OFFSET) as u16);
    }
    let tok = index.checked_add(V4_VOCAB_CARD_OFFSET).ok_or_else(|| overflow_err(card_id, index))?;
    Err(limit_err(card_id, tok))
}

#[inline]
pub fn card_token_v4_from_index(card_id: i64, index: u32) -> Result<u16, EngineError> {
    card_token_v4_from_index_rule(card_id, index).map_err(|e| *e)
}

#[inline]
pub(super) fn card_token_v4_rule(card: Card) -> RuleResult<u16> {
    card_token_v4_from_index_rule(card.card_id, card.index)
}

/// Checked v4 card token (`bundle.index + 2`). Errors if token exceeds
/// `V4_VOCAB_MAX_TOKEN` (`4096`, i.e. 4097 total rows including PAD & UNK).
#[inline]
pub fn card_token_v4_checked(card: Card) -> Result<u16, EngineError> {
    card_token_v4_rule(card).map_err(|e| *e)
}

#[inline]
fn source_card_token_v4_rule(card_id: i64) -> RuleResult<u16> {
    if card_id <= 0 {
        return Ok(V4_VOCAB_PAD);
    }
    match bundle().card(card_id) {
        Some(c) => card_token_v4_rule(c),
        None => Ok(V4_VOCAB_UNK),
    }
}

#[inline]
fn cached_source_token_v4_rule(card_id: i64, index: Option<u32>) -> RuleResult<u16> {
    if let Some(idx) = index {
        card_token_v4_from_index_rule(card_id, idx)
    } else {
        source_card_token_v4_rule(card_id)
    }
}

/// Complete 4-bit graveyard entry cause (`0..=15`).
#[inline]
pub fn encode_gy_cause_v4(c: &str) -> u8 {
    match c.as_bytes().first().copied().unwrap_or(0) {
        b's' if c == "spell_resolved" => 1,
        b'c' if c == "combat" => 2,
        b'c' if c == "countdown_expired" => 5,
        b'c' if c == "clue_depleted" => 10,
        b'z' if c == "zero_health" => 3,
        b'e' if c == "effect_destroy" => 4,
        b'e' if c == "earth_sigil_depleted" => 6,
        b'd' if c == "discard" => 7,
        b'o' if c == "overdraw" => 8,
        b'h' if c == "hand_full" => 9,
        _ => 0,
    }
}

/// Complete 4-bit `DeathCause` encoding (`0..=15`).
#[inline]
pub fn encode_death_cause(c: DeathCause) -> u8 {
    match c {
        DeathCause::Combat => 1,
        DeathCause::ZeroHealth => 2,
        DeathCause::EffectDestroy => 3,
        DeathCause::CountdownExpired => 4,
        DeathCause::EarthSigilDepleted => 5,
        DeathCause::Banish => 6,
        DeathCause::ReturnToHand => 7,
        DeathCause::ReturnToDeck => 8,
        DeathCause::Transform => 9,
    }
}

/// Complete 4-bit `FollowerEntryRecord.entry_cause` encoding (`0..=15`).
#[inline]
pub fn encode_entry_cause(c: &str) -> u8 {
    match c.as_bytes().first().copied().unwrap_or(0) {
        b'p' if c == "play" => 1,
        b'e' if c == "effect_summon" => 2,
        b'e' if c == "exact_copy_summon" => 6,
        b'd' if c == "deck_summon" => 3,
        b's' if c == "summon_from_hand" => 4,
        b's' if c == "summon_from_graveyard" => 5,
        b'h' if c == "hand_copy_summon" || c == "hand_summon" => 4,
        b'g' if c == "graveyard_summon" => 5,
        b'c' if c == "copy_summon" => 6,
        b'r' if c == "reanimate" => 7,
        b'i' if c == "invocation" => 8,
        b't' if c == "transform" => 9,
        _ => 0,
    }
}

fn encode_choice_kind(k: ChoiceKind) -> u8 {
    match k {
        ChoiceKind::Board => 1,
        ChoiceKind::Hand => 2,
        ChoiceKind::Graveyard => 3,
        ChoiceKind::Mode => 4,
        ChoiceKind::Confirm => 5,
        ChoiceKind::Generic => 6,
        ChoiceKind::Fusion => 7,
    }
}

#[inline]
pub(crate) fn encode_sorted_deck_bag_v4(deck: &DrawPile, out: &mut [u8]) -> RuleResult {
    let sorted = deck.sorted_indices();
    // Validate the full multiset, including entries beyond the 40 slots.
    if sorted.last().is_some_and(|&index| u32::from(index) > V4_VOCAB_MAX_TOKEN as u32 - V4_VOCAB_CARD_OFFSET) {
        for item in deck {
            card_token_v4_rule(item.card)?;
        }
    }
    let off = V4_VOCAB_CARD_OFFSET as u16;
    for (dst, &index) in out.as_chunks_mut::<2>().0.iter_mut().take(V4_DECK_SLOTS).zip(sorted.iter()) {
        dst.copy_from_slice(&(index + off).to_le_bytes());
    }
    Ok(())
}

/// Primary encoder for `Env`: propagates any `EngineError` (never swallows errors)
/// and reuses `Env`'s cached `legal_commands` so the 112-slot `actions` metadata
/// block has zero extra legality overhead.
pub fn encode_v4(env: &mut Env, perspective: i64, out: &mut [u8]) -> Result<(), EngineError> {
    let unknown = ObsV4Unknown::default();
    encode_v4_with_unknown(env, perspective, &unknown, out)
}

pub fn encode_v4_with_unknown(
    env: &mut Env,
    perspective: i64,
    unknown: &ObsV4Unknown,
    out: &mut [u8],
) -> Result<(), EngineError> {
    if perspective == env.decision_player() && !env.truncated && !env.core.terminated() {
        env.legal_commands_cached()?;
    }
    encode_v4_prepared(env, perspective, unknown, out)
}

pub(crate) fn encode_v4_prepared(
    env: &Env,
    perspective: i64,
    unknown: &ObsV4Unknown,
    out: &mut [u8],
) -> Result<(), EngineError> {
    let enhance_mask = env.cached_enhance_mask(perspective);
    encode_v4_core(&env.core, perspective, env.graveyard_page, enhance_mask, unknown, out)?;
    actions::encode(&env.core, Some(env), perspective, unknown, out)?;
    Ok(())
}

/// Pure read-only encoder over an initialized engine. The caller owns the
/// page index. Only the Env variant can reflect the Env truncation flag.
pub fn encode_v4_from_engine(
    e: &Engine,
    perspective: i64,
    graveyard_page: usize,
    unknown: &ObsV4Unknown,
    out: &mut [u8],
) -> Result<(), EngineError> {
    encode_v4_core(e, perspective, graveyard_page, None, unknown, out)?;
    actions::encode(e, None, perspective, unknown, out)?;
    Ok(())
}

#[derive(Clone, Copy)]
struct View<'a> {
    e: &'a Engine,
    st: &'a GameState,
    me: &'a PlayerState,
    op: &'a PlayerState,
    perspective: i64,
    unknown: &'a ObsV4Unknown,
    summary: crate::obs::choice::Summary<'a>,
    graveyard_page: usize,
    enhance_mask: Option<u16>,
}

fn encode_v4_core(
    e: &Engine,
    perspective: i64,
    graveyard_page: usize,
    enhance_mask: Option<u16>,
    unknown: &ObsV4Unknown,
    out: &mut [u8],
) -> RuleResult {
    crate::obs::validate_output(perspective, out.len(), OBS_V4_SIZE, "obs_v4").map_err(Box::new)?;
    Env::validate_action_space(e)?;
    let out = &mut out[..OBS_V4_SIZE];
    out.fill(0);

    let st = &e.state;
    let me = &st.players[perspective as usize];
    let op = &st.players[(1 - perspective) as usize];
    let summary = crate::obs::choice::Summary::new(st, perspective);
    let view = View { e, st, me, op, perspective, unknown, summary, graveyard_page, enhance_mask };
    view.globals(out)?;
    view.hands(out)?;
    view.board(out)?;
    view.choices(out)?;
    view.history(out)?;
    encode_sorted_deck_bag_v4(&me.deck, &mut out[V4_DECK_OFF..V4_DECK_OFF + V4_DECK_SLOTS * V4_DECK_STRIDE])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn schema_json_covers_exact_sizes_and_fields() {
        let s1 = obs_v4_schema_json();
        let s2 = obs_v4_schema_json();
        assert_eq!(s1, s2);
        let sha = obs_v4_schema_sha256();
        assert_eq!(sha.len(), 64);

        let v: serde_json::Value = serde_json::from_str(&s1).unwrap();
        assert_eq!(v["obs_size"].as_u64().unwrap() as usize, OBS_V4_SIZE);
        assert_eq!(v["oracle_size"].as_u64().unwrap() as usize, ORACLE_V4_SIZE);
        assert_eq!(v["vocab"]["max_rows"].as_u64().unwrap() as usize, V4_VOCAB_MAX_ROWS);

        let mut expected_off = 0u64;
        for b in v["obs_blocks"].as_array().unwrap() {
            let off = b["offset"].as_u64().unwrap();
            let sz = b["size"].as_u64().unwrap();
            assert_eq!(off, expected_off, "contiguous block offset for {}", b["name"]);
            expected_off += sz;
        }
        assert_eq!(expected_off as usize, OBS_V4_SIZE);

        let mut or_off = 0u64;
        for b in v["oracle_blocks"].as_array().unwrap() {
            let off = b["offset"].as_u64().unwrap();
            let sz = b["size"].as_u64().unwrap();
            assert_eq!(off, or_off, "contiguous oracle block offset for {}", b["name"]);
            or_off += sz;
        }
        assert_eq!(or_off as usize, ORACLE_V4_SIZE);
    }
}
