//! Reconstruct the size of each live zone using only the opt-in
//! replay. A hidden draw/return still changes a publicly visible count.
use super::*;

#[derive(Debug, Default)]
pub(super) struct Coverage {
    draws: usize,
    generated: usize,
    burned: usize,
    summons: usize,
    from_deck: usize,
    from_hand: usize,
    returns: usize,
    inserts: usize,
    replacements: usize,
    board_to_deck: usize,
    hand_to_deck: usize,
    materials: i64,
    private_banish: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sizes {
    hand: i64,
    deck: i64,
    board: i64,
}
#[derive(Debug, Clone, Copy)]
pub(super) struct Ledger([Sizes; 2]);

fn live(class: i64, hand: &[i64], deck: &[i64]) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut e = build(
        &serde_json::from_value(serde_json::json!({
            "turn":19,"first":0,
            "me":{"class_id":class,"pp":10,"max_pp":10,"super_evo":1,"turns_started":10,"hand":hand,"deck":deck},
            "opp":{"class_id":3,"deck_count":12,"turns_started":9}
        }))
        .unwrap(),
    )
    .unwrap();
    e.core.record_events = true;
    e
}

#[test]
fn redraw_counts_both_halves_without_revealing_private_identities() {
    use swb_core::env::PLAY_OFFSET;
    for (class, id, times) in [(6, 10564120, 2), (5, 10554120, 6), (3, 10932120, 3)] {
        let mut e = live(class, &[id, 10001110, 10001130, 10002110], &[10101110; 3]);
        let mut sizes = Ledger::new(&e);
        let mut n = Coverage::default();
        e.step(PLAY_OFFSET).unwrap();
        sizes.after(&e, &mut n, "redraw");
        assert_eq!((n.hand_to_deck, n.draws), (times, times), "{id}");
        assert_eq!(e.core.p(0).hand.len(), 3);
        assert_eq!(e.core.p(0).deck.len(), 3);
        assert!(e
            .core
            .recorded_events
            .iter()
            .filter(|r| r.kind == "card_returned_to_deck")
            .all(|r| r.card_id.is_some() && !r.card_public));
    }
}

#[test]
fn deck_summons_include_amulets_and_do_not_charge_twice_for_the_play() {
    use swb_core::env::{CHOICE_OFFSET, PLAY_OFFSET};
    let mut e = live(6, &[10164110, 10001110], &[10062210, 10161210, 10162210]);
    let mut sizes = Ledger::new(&e);
    let mut n = Coverage::default();
    e.step(PLAY_OFFSET).unwrap();
    sizes.after(&e, &mut n, "pending");
    assert_eq!(n.from_deck, 0);
    e.core.recorded_events.clear();
    e.step(CHOICE_OFFSET).unwrap();
    sizes.after(&e, &mut n, "chosen");
    assert_eq!(n.from_deck, 3);
    assert_eq!(e.core.p(0).board.len(), 4);
}

#[test]
fn replay_distinguishes_deck_replacement_fixed_inserts_and_private_random_inserts() {
    use swb_core::env::{PLAY_OFFSET, SUPER_EVOLVE_OFFSET};
    use swb_core::state::DeathCause;
    let mut e = live(7, &[10104120], &[10001110]);
    let mut sizes = Ledger::new(&e);
    let mut n = Coverage::default();
    e.step(PLAY_OFFSET).unwrap();
    sizes.after(&e, &mut n, "apocalypse deck");
    assert_eq!(n.replacements, 1);
    assert_eq!(e.core.p(0).deck.len(), 10);
    let mut e = live(3, &[10534110], &[10001110]);
    let mut sizes = Ledger::new(&e);
    e.step(PLAY_OFFSET).unwrap();
    e.step(SUPER_EVOLVE_OFFSET).unwrap();
    sizes.after(&e, &mut n, "fixed inserts");
    assert_eq!(n.inserts, 10);
    assert!(e
        .core
        .recorded_events
        .iter()
        .filter(|r| r.kind == "card_added_to_deck")
        .all(|r| r.card_id == Some(10534110) && r.card_public));
    let mut e = live(4, &[10901310], &[]);
    for cid in [10001110, 10101110] {
        e.core.record_destroyed_follower(
            0,
            bundle().card(cid).unwrap(),
            DeathCause::Combat,
            false,
            false,
            CardOrigin::Deck,
            None,
        );
    }
    let mut sizes = Ledger::new(&e);
    e.step(PLAY_OFFSET).unwrap();
    sizes.after(&e, &mut n, "private insert");
    assert_eq!(n.inserts, 11);
    let row = e.core.recorded_events.iter().find(|r| r.kind == "card_added_to_deck").unwrap();
    assert!(!row.card_public);
    assert_eq!(row.card_id, Some(e.core.p(0).hand[0].card_id()));
}

impl Ledger {
    pub(super) fn new(e: &Env) -> Self {
        Self(std::array::from_fn(|s| {
            let p = e.core.p(s as i64);
            Sizes { hand: p.hand.len() as i64, deck: p.deck.len() as i64, board: p.board.len() as i64 }
        }))
    }
    pub(super) fn after(&mut self, e: &Env, n: &mut Coverage, at: &str) {
        let before = *self;
        for event in &e.core.recorded_events {
            let p = &mut self.0[event.seat as usize];
            let cause = event.cause.as_deref();
            match event.kind {
                "card_drawn" => {
                    p.hand += 1;
                    p.deck -= 1;
                    n.draws += 1;
                    assert!(!event.card_public, "{at}: private draw");
                }
                "card_burned" => {
                    n.burned += 1;
                    if cause == Some("overdraw") {
                        p.deck -= 1;
                    }
                }
                "card_added_to_hand" => {
                    p.hand += 1;
                    n.generated += 1;
                }
                "card_discarded" | "card_played" => p.hand -= 1,
                "card_fused" => {
                    let k = event.amount.unwrap();
                    p.hand -= k;
                    n.materials += k;
                }
                "card_returned_to_hand" => {
                    p.board -= 1;
                    p.hand += 1;
                    n.returns += 1;
                }
                "card_returned_to_deck" => {
                    p.deck += 1;
                    match cause {
                        Some("board") => {
                            p.board -= 1;
                            n.board_to_deck += 1;
                            assert!(event.card_public);
                        }
                        Some("hand") => {
                            p.hand -= 1;
                            n.hand_to_deck += 1;
                            assert!(!event.card_public);
                        }
                        _ => panic!("{at}: missing return zone"),
                    }
                }
                "card_added_to_deck" => {
                    p.deck += 1;
                    n.inserts += 1;
                }
                "deck_replaced" => {
                    p.deck = event.amount.unwrap();
                    n.replacements += 1;
                }
                "follower_summoned" | "amulet_entered" => {
                    p.board += 1;
                    n.summons += 1;
                    match cause {
                        Some("invocation" | "deck_summon") => {
                            p.deck -= 1;
                            n.from_deck += 1;
                        }
                        Some("summon_from_hand") => {
                            p.hand -= 1;
                            n.from_hand += 1;
                        }
                        _ => {}
                    }
                }
                "follower_destroyed" | "amulet_destroyed" => p.board -= 1,
                "card_banished" if event.card_public => p.board -= 1,
                "card_banished" => {
                    n.private_banish += 1;
                    match cause {
                        Some("deck") => p.deck -= 1,
                        Some("hand") => p.hand -= 1,
                        Some("graveyard") => {}
                        _ => panic!("{at}: unaccounted banish {event:?}"),
                    }
                }
                _ => continue,
            }
        }
        let actual = Self::new(e);
        assert_eq!(
            self.0,
            actual.0,
            "{at}: from {before:?} with events {:?}",
            e.core
                .recorded_events
                .iter()
                .map(|x| (x.seat, x.kind, x.cause.as_deref(), x.card_id, x.amount))
                .collect::<Vec<_>>()
        );
    }
}
