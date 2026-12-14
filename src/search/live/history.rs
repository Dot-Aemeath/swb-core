//! The two observation formats read event order within each side. Carry
//! stable card IDs through the snapshot, never vocabulary rows or entity IDs.
use super::{bundle, card, hist_mut, Card, Env, LiveSide, PubCard, PublicTutorConstraint};
use crate::types::DeckFilter;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveHistory {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cards: Vec<LiveCardEvent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    entries: Vec<LiveEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    banished: Vec<LiveBanish>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tutors: Vec<LiveTutor>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct LiveCardEvent {
    card: i64,
    kind: u8,
    turn: u8,
}

crate::str_enum!(EntryCause {
    Play = "play",
    Effect = "effect_summon",
    Deck = "deck_summon",
    Hand = "summon_from_hand",
    HandCopy = "hand_copy_summon",
    HandSummon = "hand_summon",
    Graveyard = "summon_from_graveyard",
    GraveyardSummon = "graveyard_summon",
    Copy = "copy_summon",
    ExactCopy = "exact_copy_summon",
    Reanimate = "reanimate",
    Invocation = "invocation",
    Transform = "transform",
    Unknown = "live",
});

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct LiveEntry {
    turn: i64,
    cause: EntryCause,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct LiveBanish {
    card: i64,
    cause: u8,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct LiveTutor {
    source: Option<i64>,
    #[serde(default, skip_serializing_if = "is_initial")]
    deck_step: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    distinct_group: Option<usize>,
    filter: DeckFilter,
}

fn is_initial(n: &usize) -> bool {
    *n == 0
}

fn token_id(t: u16) -> Option<i64> {
    bundle().cards.get(t.checked_sub(2)? as usize).map(|c| c.card_id)
}

impl From<&PublicTutorConstraint> for LiveTutor {
    fn from(t: &PublicTutorConstraint) -> Self {
        let value = |x: u8| (x != 255).then_some(x as i64);
        Self {
            source: token_id(t.source_card),
            deck_step: t.deck_step,
            distinct_group: t.distinct_group,
            filter: DeckFilter {
                card_type: match t.card_type_mask {
                    1 => Some("随从".into()),
                    2 => Some("法术".into()),
                    4 => Some("护符".into()),
                    _ => None,
                },
                class_id: value(t.class_id),
                class_name: None,
                cost_min: value(t.cost_min),
                cost_max: value(t.cost_max),
                costs: (0..16).filter(|&i| t.costs_mask & (1 << i) != 0).collect(),
                card_id: token_id(t.exact_card),
                card_ids: t.card_id_tokens.iter().filter_map(|&x| token_id(x)).collect(),
                card_name: t.card_name.clone(),
                tribe_id: (t.tribe_id >= 0).then_some(t.tribe_id as i64),
                tribe_name: t.tribe_name.clone(),
                life_min: value(t.life_min),
                life_max: value(t.life_max),
                keyword: t.keyword.clone(),
                base_cost: t.base_cost,
            },
        }
    }
}

pub(super) fn view(env: &Env, pi: i64) -> Option<LiveHistory> {
    let e = &env.core;
    let owner = pi as u8;
    let h = LiveHistory {
        cards: e
            .public_log
            .iter()
            .filter(|x| x.owner == owner)
            .map(|x| LiveCardEvent { card: bundle().cards[x.card as usize - 1].card_id, kind: x.kind, turn: x.turn })
            .collect(),
        entries: e
            .state
            .follower_entries
            .iter()
            .filter(|x| x.owner == pi)
            .map(|x| LiveEntry {
                turn: x.entered_turn,
                cause: EntryCause::from_str_opt(x.entry_cause).unwrap_or(EntryCause::Unknown),
            })
            .collect(),
        banished: e
            .public_banished
            .iter()
            .filter(|x| x.owner == owner && x.flags & 1 != 0)
            .map(|x| LiveBanish { card: bundle().cards[x.card as usize - 2].card_id, cause: x.cause })
            .collect(),
        tutors: e.public_tutors.iter().filter(|x| x.owner == owner).map(LiveTutor::from).collect(),
    };
    (h != LiveHistory::default()).then_some(h)
}

pub(super) fn restore(
    env: &mut Env,
    pi: i64,
    side: &LiveSide,
    played: &[Card],
    entered: &[Card],
    turn: i64,
) -> Result<(), String> {
    let owner = pi as u8;
    let e = &mut env.core;
    if entered.iter().any(|c| !c.is_follower) {
        return Err("only followers can appear in the entry history".into());
    }
    if let Some(h) = &side.public_history {
        if h.entries.len() != entered.len()
            || h.cards.iter().filter(|x| x.kind == 1).map(|x| x.card).ne(side.played.iter().copied())
        {
            return Err("public history must match entered and played cards".into());
        }
        for x in &h.cards {
            if !(1..=5).contains(&x.kind) || i64::from(x.turn) > turn {
                return Err("invalid public history event".into());
            }
            hist_mut(&mut e.public_log).push(PubCard {
                owner,
                kind: x.kind,
                turn: x.turn,
                card: (card(x.card)?.index + 1) as u16,
            });
        }
        for (&c, x) in entered.iter().zip(&h.entries) {
            if !(0..=turn).contains(&x.turn) {
                return Err("invalid follower entry".into());
            }
            e.record_follower_entry(pi, c, x.cause.as_str());
            hist_mut(&mut e.state.follower_entries).last_mut().ok_or("missing follower entry")?.entered_turn = x.turn;
        }
        // For the viewer, hidden banishes may be interleaved with public
        // ones. Only board banishes go into the shared log.
        let mut ids = side.banished.iter();
        for x in &h.banished {
            if x.cause > 15 || !ids.any(|&id| id == x.card) {
                return Err("invalid public banish record".into());
            }
            e.record_encoded_banish(owner, card(x.card)?, x.cause, true);
        }
        if pi == 1 && h.banished.len() != side.banished.len() {
            return Err("public banishes must match opponent's visible list".into());
        }
        for t in &h.tutors {
            let token = t.source.map(card).transpose()?.map_or(0, |card| card.public_token());
            if t.deck_step > side.deck_changes.len() {
                return Err("invalid tutor deck step".into());
            }
            e.record_tutor_with_source(pi, &t.filter, token, t.distinct_group, t.deck_step);
        }
    } else {
        // Compatibility with screen-only and older partial snapshots.
        for c in played {
            hist_mut(&mut e.public_log).push(PubCard {
                owner,
                kind: 1,
                turn: turn.clamp(0, 255) as u8,
                card: (c.index + 1) as u16,
            });
        }
        for &c in entered {
            e.record_follower_entry(pi, c, "live");
        }
        if pi == 1 {
            for &id in &side.banished {
                e.record_public_banish(owner, card(id)?, "banish", true);
            }
        }
    }
    Ok(())
}
