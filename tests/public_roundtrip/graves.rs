//! Validate both seats after every action, including steps that pause
//! for targeting. The constructed pool has no graveyard withdrawal.
use super::*;

#[derive(Debug, Default)]
pub(super) struct Coverage {
    entries: usize,
    burns: usize,
    discards: usize,
    spells: usize,
    accelerated: usize,
    waiting: usize,
    terminal_spell_credits: i64,
    gain: i64,
    spent: i64,
    paid: usize,
}

#[derive(Default)]
struct Seat {
    entries: usize,
    balance: i64,
    resolving: Vec<i64>,
}

pub(super) struct Ledger([Seat; 2]);

impl Ledger {
    pub(super) fn new(env: &Env) -> Self {
        Self(std::array::from_fn(|s| {
            let p = env.core.p(s as i64);
            Seat { entries: p.graveyard.len(), balance: p.shadows, ..Seat::default() }
        }))
    }

    pub(super) fn after(&mut self, env: &Env, stats: &mut Coverage, at: &str) {
        let mut entries = [Vec::new(), Vec::new()];
        for r in &env.core.recorded_events {
            let s = r.seat as usize;
            let seat = &mut self.0[s];
            let cause = match r.kind {
                "card_played" => {
                    let id = r.card_id.unwrap();
                    let accelerated = bundle()
                        .modes_for(id)
                        .iter()
                        .any(|m| m.is_accelerate() && r.mode.as_deref() == Some(m.mode_id.as_ref()));
                    if bundle().card(id).unwrap().is_spell || accelerated {
                        seat.resolving.push(id);
                        stats.accelerated += usize::from(accelerated);
                    }
                    continue;
                }
                "shadows_gained" => {
                    let n = r.amount.unwrap();
                    assert!(n > 0 && r.card_id.is_none(), "{at}: gain");
                    seat.balance += n;
                    stats.gain += n;
                    continue;
                }
                "necromancy_activated" => {
                    let n = r.amount.unwrap();
                    assert!(n >= 0 && r.card_id.is_none(), "{at}: spend");
                    seat.balance -= n;
                    stats.spent += n;
                    stats.paid += 1;
                    continue;
                }
                "card_burned" => {
                    assert!(!r.card_public && matches!(r.cause.as_deref(), Some("overdraw" | "hand_full")), "{at}: burn");
                    stats.burns += 1;
                    r.cause.as_deref().unwrap()
                }
                "card_discarded" => {
                    stats.discards += 1;
                    "discard"
                }
                "spell_resolved" => {
                    assert_eq!(seat.resolving.pop(), r.card_id, "{at}: seat {s} resolved without play");
                    stats.spells += 1;
                    "spell_resolved"
                }
                "follower_destroyed" | "amulet_destroyed" => r.cause.as_deref().unwrap(),
                _ => continue,
            };
            entries[s].push((r.card_id.unwrap(), cause));
            seat.balance += 1;
            stats.entries += 1;
        }
        for (s, mut added) in entries.into_iter().enumerate() {
            let seat = &mut self.0[s];
            let p = env.core.p(s as i64);
            let mut actual = Vec::new();
            for (index, g) in p.graveyard.iter().enumerate().skip(seat.entries) {
                assert_eq!(g.owner, s as i64, "{at}: owner");
                assert_eq!(g.entered_sequence, index as i64 + 1, "{at}: entry sequence");
                assert_eq!(g.identity_public(), !matches!(g.entry_cause, "overdraw" | "hand_full"), "{at}: privacy");
                if g.definition.is_token() || g.origin == CardOrigin::Token || g.source_origin == Some(CardOrigin::Token) {
                    assert!(g.token, "{at}: token {}", g.definition.card_id);
                }
                if g.origin.is_derived() || g.source_origin.is_some_and(CardOrigin::is_derived) {
                    assert!(g.derived, "{at}: derived {}", g.definition.card_id);
                }
                actual.push((g.definition.card_id, g.entry_cause));
            }
            // Batch removal and publication can differ in order.
            added.sort_unstable();
            actual.sort_unstable();
            assert_eq!(actual, added, "{at}: seat {s} graveyard changes");
            seat.entries += added.len();
            assert_eq!(p.graveyard.len(), seat.entries, "{at}: size");
            assert_eq!(p.next_graveyard_sequence, seat.entries as i64 + 1, "{at}: sequence");
            if env.core.terminated() && !seat.resolving.is_empty() {
                // The game can end halfway through a spell. Only a completed
                // spell gets a final point, without a post-game trigger.
                let credit = p.shadows - seat.balance;
                assert!(
                    (0..=seat.resolving.len() as i64).contains(&credit),
                    "{at}: seat {s} terminal spell credit {credit}"
                );
                stats.terminal_spell_credits += credit;
            } else {
                assert_eq!(p.shadows, seat.balance, "{at}: seat {s} shadow balance");
                let frames =
                    env.core.state.effect_stack().iter().filter(|f| f.controller == s as i64 && f.move_source_to_graveyard);
                assert!(
                    frames.map(|f| f.source_card_id).eq(seat.resolving.iter().copied()),
                    "{at}: seat {s} unresolved spells"
                );
                stats.waiting += seat.resolving.len();
            }
            assert!(p.shadows >= 0, "{at}: negative shadows");
        }
    }
}
