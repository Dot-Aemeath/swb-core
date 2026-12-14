#![cfg(feature = "search")]

//! Public effects on a private deck must also hold in a sampled world.
//! None of these checks use the actual hidden order to choose a sample.
use std::collections::HashMap;
use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::env::{validate_constructed_deck, Env, PLAY_OFFSET};
use swb_core::search::determinize::{determinize, revealed, ArchEntry, ArchPosterior, Belief};
use swb_core::search::hash::public_key;
use swb_core::search::live::{build, view};
use swb_core::search::rng::Rng;
use swb_core::state::{CardOrigin, Command, DeathCause, DeckEntry};
use swb_core::types::{Ops, Trigger};

const MAMMOTH: i64 = 10002120;
const ABYSS: i64 = 10104120;
const PHOENIX: i64 = 10244120;
const TABLET: i64 = 10303210;
const GUILD: i64 = 10002210;
const APOCALYPSE: [i64; 10] =
    [90004110, 90004110, 90004110, 90004120, 90004120, 90004120, 90004130, 90004130, 90004130, 90004310];
fn card(cid: i64) -> Card {
    bundle().card(cid).unwrap()
}

/// An independent, legal prior with a single complete list. No additional
/// identity should be needed even if there are now more than 40 cards.
fn one_list(pi: i64, cls: i64, first: &[i64]) -> (Env, Belief, Vec<i64>) {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut ids = first.to_vec();
    let mut names = first.iter().map(|&id| card(id).name.as_str()).collect::<std::collections::HashSet<_>>();
    ids.extend(
        bundle()
            .cards
            .iter()
            .filter(|c| c.class_id == cls && c.is_collectible && names.insert(c.name.as_str()))
            .take(40 - first.len())
            .map(|c| c.card_id),
    );
    let list = validate_constructed_deck(&ids, cls).unwrap();
    let mut e = position(pi, cls, &ids[..1], &ids[1..]);
    e.core.deck_lists[pi as usize] = list.into();
    let mut counts = HashMap::new();
    for &id in &ids {
        *counts.entry(id).or_insert(0) += 1;
    }
    let mut cards: Vec<_> = counts.iter().map(|(&id, &n)| (card(id), n)).collect();
    cards.sort_by_key(|(c, _)| c.card_id);
    let entry = ArchEntry { cards, counts, log_prior: 0., filler: vec![] };
    let prior = Belief::Arch(HashMap::from([(cls, ArchPosterior::new(vec![entry], 0.05))]));
    ids.sort_unstable();
    (e, prior, ids)
}

fn initial(w: &Env, owner: i64) -> Vec<i64> {
    w.core.deck_lists[owner as usize].iter().map(|c| c.card_id).collect()
}

fn rotation(c: Card) -> bool {
    c.is_collectible && matches!(c.card_set_id, 10000 | 10005..=10010)
}

/// A valid reference that omits the publicly required type. The actual
/// identity drawn by Guild must never be consulted to fill the gap.
fn rotation_spells() -> (Belief, Vec<i64>) {
    let eligible: Vec<_> = bundle().cards.iter().filter(|&c| rotation(c) && matches!(c.class_id, 0 | 3)).collect();
    let mut ids = vec![GUILD];
    ids.extend(eligible.iter().filter(|c| !c.is_follower && c.card_id != GUILD).flat_map(|c| [c.card_id; 3]).take(39));
    validate_constructed_deck(&ids, 3).unwrap();
    let mut counts = HashMap::new();
    for &cid in &ids {
        *counts.entry(cid).or_default() += 1;
    }
    let mut cards: Vec<_> = counts.iter().map(|(&cid, &count)| (card(cid), count)).collect();
    cards.sort_by_key(|(c, _)| c.card_id);
    let entry = ArchEntry { counts, cards, log_prior: 0., filler: vec![] };
    let prior = ArchPosterior::new(vec![entry], 0.05).with_allowed_cards(3, eligible).unwrap();
    (Belief::Arch(HashMap::from([(3, prior)])), ids)
}

#[test]
fn evidence_fallback_for_a_missing_follower_stays_in_format() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let (belief, mut ids) = rotation_spells();
    ids[1] = MAMMOTH;
    let mut outside = 0;
    let mut candidates = std::collections::HashSet::new();
    for owner in [0, 1] {
        let mut e = position(owner, 3, &ids[..1], &ids[1..]);
        e.core.deck_lists[owner as usize] = validate_constructed_deck(&ids, 3).unwrap().into();
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.p(owner).hand[0].card_id(), MAMMOTH);
        for seed in 0..128 {
            let w = determinize(&e, 1 - owner, &belief, &mut Rng::new(seed)).unwrap();
            let drawn = w.core.p(owner).hand[0].definition;
            assert!(drawn.is_follower);
            candidates.insert(drawn.card_id);
            outside += usize::from(!rotation(drawn));
            validate_constructed_deck(&initial(&w, owner), 3).unwrap();
        }
    }
    assert!(candidates.len() > 1);
    assert_eq!(outside, 0, "out of 256 sampled Guild draws");
}

#[test]
fn losing_the_slot_of_a_discounted_copy_does_not_create_an_extra_original() {
    for (pi, boost) in [(0, false), (1, false), (0, true), (1, true)] {
        let (mut e, prior, expected) = one_list(pi, 1, &[10802310, 10001120]);
        let end = e.core.p(pi).deck.len() - 1;
        e.core.pm(pi).deck.swap(0, end);
        e.core.draw(pi).unwrap();
        e.core.stabilize().unwrap();
        e.core.pm(1 - pi).hand.clear();
        e.core.append_hand_card(1 - pi, DeckEntry::plain(card(10001130)), CardOrigin::Deck, None);
        e.step(PLAY_OFFSET).unwrap();
        let cards = |e: &Env| e.core.p(pi).hand.iter().map(|h| h.card_id()).collect::<Vec<_>>();
        assert_eq!(&cards(&e)[..2], [10001120, 10001130]);
        if boost {
            e.core.spellboost_hand(pi, 1).unwrap();
            e.core.stabilize().unwrap();
        }
        // A normal-price play from an undisclosed slot. Its position
        // relative to the copy is not public.
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.p(pi).hand[0].current_cost(), 3);
        assert_eq!(view(&e, 1 - pi, 9).unwrap().opp.unplaced_copy_discounts, [1]);
        let rebuilt = build(&view(&e, pi, 9).unwrap()).unwrap();
        for (mut g, owner) in [(e, pi), (rebuilt, 0)] {
            g.step(PLAY_OFFSET).unwrap();
            assert!(view(&g, 1 - owner, 9).unwrap().opp.unplaced_copy_discounts.is_empty());
            assert_eq!(revealed(&g, owner), HashMap::from([(10802310, 1), (10001120, 1)]));
            for seed in 0..8 {
                both(&g, owner, &prior, seed, |w, o| assert_eq!(initial(w, o), expected));
            }
        }
    }
}

#[test]
fn an_oversubscribed_legacy_history_is_order_independent() {
    for pi in [0, 1] {
        let (mut g, prior, ids) = one_list(pi, 1, &[10001110]);
        let extra = card(10001120);
        let p = g.core.pm(pi);
        p.deck.clear();
        p.hand.clear();
        p.revealed_cards = ids.iter().map(|&i| card(i)).chain([extra]).collect::<Vec<_>>().into();
        let first = std::cell::OnceCell::new();
        for seed in 0..8 {
            both(&g, pi, &prior, seed, |w, owner| {
                let deck = initial(w, owner);
                validate_constructed_deck(&deck, 1).unwrap();
                assert_eq!(&deck, first.get_or_init(|| deck.clone()));
            });
        }
    }
}

#[test]
fn revealing_one_card_of_three_pairs_does_not_break_the_other_pairs() {
    for pi in [0, 1] {
        let first = 10001120;
        let (mut e, prior, expected) = one_list(pi, 3, &[first]);
        for _ in 0..2 {
            e.core.draw(pi).unwrap();
            e.core.stabilize().unwrap();
        }
        let op = bundle().operations_for(10502110, Trigger::Evolve)[1].clone();
        e.core.start_effects(card(10502110), None, Ops::from(vec![op]), pi, "test", Default::default()).unwrap();
        e.core.resolve_event_queue().unwrap();
        e.core.stabilize().unwrap();
        assert_eq!(e.core.p(pi).hand.len(), 6);
        let mut control = None;
        for i in [0, 3] {
            let mut branch = e.clone();
            branch.step(PLAY_OFFSET + i).unwrap();
            let obs = view(&branch, 1 - pi, 9).unwrap();
            assert_eq!(&obs, control.get_or_insert_with(|| obs.clone()));
            for played in 1..=2 {
                if played == 2 {
                    let j = branch.core.p(pi).hand.iter().position(|h| h.card_id() == first).unwrap();
                    branch.step(PLAY_OFFSET + j).unwrap();
                }
                assert_eq!(revealed(&branch, pi).get(&first), Some(&1));
                for seed in 0..16 {
                    both(&branch, pi, &prior, seed, |w, owner| {
                        let p = w.core.p(owner);
                        let mut ids = p.hand.iter().map(|h| h.card_id()).collect::<Vec<_>>();
                        assert_eq!(
                            ids.iter().filter(|&&id| id == first).count(),
                            2 - played,
                            "seat {pi}, seed {seed}, {ids:?}"
                        );
                        ids.retain(|&id| id != first);
                        assert_eq!(ids[..2], ids[2..], "seat {pi}, seed {seed}");
                        assert_ne!(ids[0], ids[1]);
                        let mut originals = ids[..2]
                            .iter()
                            .copied()
                            .chain([first])
                            .chain(p.deck.iter().map(|d| d.card.card_id))
                            .collect::<Vec<_>>();
                        originals.sort_unstable();
                        assert_eq!(originals, expected);
                        assert_eq!(initial(w, owner), expected);
                    });
                }
            }
        }
    }
}

#[test]
fn known_return_is_the_only_possible_other_class_tutor_hit() {
    for pi in [0, 1] {
        let (mut e, prior, expected) = one_list(pi, 4, &[10443310, 10001120]);
        let top = e.core.p(pi).deck.len() - 1;
        e.core.pm(pi).deck.swap(0, top);
        e.core.draw(pi).unwrap();
        e.core.summon_follower_to_board(1 - pi, card(90021120), "effect", CardOrigin::Token).unwrap();
        e.core.stabilize().unwrap();
        e.step(PLAY_OFFSET).unwrap();
        if e.core.state.pending_choice().is_some() {
            e.step(swb_core::env::CHOICE_OFFSET).unwrap();
        }
        let knight = &e.core.p(pi).hand[1];
        assert!(knight.public_known && knight.card_id() == 90021120);
        // A cross-class spell, e.g. from 10602210. Hold its acquisition
        // fixed, and execute both the hand return and the filtered draw.
        e.core.append_hand_card(pi, DeckEntry::plain(card(10021310)), CardOrigin::Generated, None);
        e.core.pm(pi).hand[2].public_known = true;
        e.core.pm(pi).mana = 10;
        e.step(PLAY_OFFSET + 2).unwrap();
        e.step(swb_core::env::CHOICE_OFFSET + 1).unwrap();
        for played in [false, true] {
            if played {
                e.step(PLAY_OFFSET).unwrap();
            }
            assert_eq!(e.core.p(pi).hand.last().unwrap().card_id(), 90021120);
            assert_eq!(e.core.public_tutors.len(), 1);
            for belief in [&prior, &Belief::Pool(HashMap::new())] {
                for seed in 0..16 {
                    both(&e, pi, belief, seed, |w, owner| {
                        let p = w.core.p(owner);
                        assert_eq!(p.hand.last().unwrap().card_id(), 90021120, "seat {pi}, seed {seed}");
                        assert!(!p.deck.iter().any(|d| d.card.class_id == 2));
                        let list = initial(w, owner);
                        validate_constructed_deck(&list, 4).unwrap();
                        if matches!(belief, Belief::Arch(_)) {
                            assert_eq!(list, expected);
                        }
                    });
                }
            }
        }
    }
}

#[test]
fn opening_list_survives_replacement_or_transformation() {
    for pi in [0, 1] {
        for first in [&[ABYSS][..], &[10741310; 3]] {
            let (mut e, prior, expected) = one_list(pi, 4, first);
            e.step(PLAY_OFFSET).unwrap();
            for seed in 0..8 {
                both(&e, pi, &prior, seed, |w, owner| {
                    assert_eq!(initial(w, owner), expected, "seat {pi}, {first:?}, seed {seed}");
                    let deck = &w.core.p(owner).deck;
                    if first[0] == ABYSS {
                        assert_eq!(deck.len(), 10);
                    } else {
                        assert!(!deck.iter().any(|d| d.card.card_id == 10741310));
                    }
                });
            }
        }
    }
}

#[test]
fn insertion_and_replay_do_not_buy_more_copies_in_the_starting_list() {
    let fool = 10534110;
    for pi in [0, 1] {
        let (mut e, prior, expected) = one_list(pi, 3, &[fool]);
        e.core.pm(pi).turns_started = 8;
        e.step(PLAY_OFFSET).unwrap();
        let id = e.core.p(pi).board[0].entity_id();
        e.core.apply(&Command::SuperEvolve { player_index: pi, unit_id: id }).unwrap();
        for played in 0..=2 {
            if played > 0 {
                let p = e.core.pm(pi);
                let top = p.deck.len() - 1;
                let i = p.deck.iter().position(|d| d.card.card_id == fool).unwrap();
                p.deck.swap(top, i);
                e.core.draw(pi).unwrap();
                e.core.stabilize().unwrap();
                e.step(PLAY_OFFSET).unwrap();
            }
            assert_eq!(revealed(&e, pi).get(&fool), Some(&1));
            for seed in 0..16 {
                both(&e, pi, &prior, seed, |w, owner| {
                    let p = w.core.p(owner);
                    assert_eq!(p.deck.len(), 49 - played);
                    assert_eq!(
                        p.deck.iter().filter(|d| d.card.card_id == fool).count(),
                        10 - played,
                        "seat {pi}, seed {seed}"
                    );
                    assert_eq!(initial(w, owner), expected, "seat {pi}, seed {seed}");
                });
            }
        }
    }
}

#[test]
fn full_hand_additions_are_not_draws_and_never_identify_the_burn() {
    for pi in [0, 1] {
        let (mut e, prior, expected) = one_list(pi, 3, &[10031110]);
        for _ in 0..9 {
            e.core.draw(pi).unwrap();
            e.core.stabilize().unwrap();
        }
        for id in [90021350, 90021350] {
            e.core.send_to_graveyard(pi, card(id), "hand_full", None, CardOrigin::Token, None);
        }
        e.core.stabilize().unwrap();
        let mut other = e.clone();
        swb_core::state::hist_mut(&mut other.core.pm(pi).graveyard)[1].definition = card(10032310);
        assert_eq!(view(&e, 1 - pi, 0).unwrap(), view(&other, 1 - pi, 0).unwrap());
        for seed in 0..8 {
            both(&e, pi, &prior, seed, |w, owner| {
                assert_eq!(initial(w, owner), expected);
                let p = w.core.p(owner);
                let mut ids = p
                    .hand
                    .iter()
                    .map(|h| h.card_id())
                    .chain(p.deck.iter().map(|d| d.card.card_id))
                    .chain(p.graveyard.iter().filter(|g| g.entry_cause == "overdraw").map(|g| g.definition.card_id))
                    .collect::<Vec<_>>();
                ids.sort_unstable();
                assert_eq!(ids, expected);
            });
        }
    }
}

fn assert_unique(e: &Env, seat: i64) {
    let p = e.core.p(seat);
    let unique: std::collections::HashSet<_> = p.deck.iter().map(|d| d.card.name.as_str()).collect();
    assert_eq!(unique.len(), p.deck.len(), "duplicate despite public singleton proof");
}

#[test]
fn cutthroats_crest_proves_the_deck_after_its_own_filtered_draw_is_unique() {
    for owner in [0, 1] {
        let mut e = position(owner, 7, &[10974110], &[10071130, 10071130, 10001110, GUILD, 10171320]);
        e.core.pm(owner).turns_started = 9;
        e.core.state.set_scenario_order(e.core.state.first_player(), e.core.state.active_player(), 17).unwrap();
        e.step(PLAY_OFFSET).unwrap();
        e.step(swb_core::env::EVOLVE_OFFSET).unwrap();
        assert_eq!(e.core.p(owner).emblems.len(), 1);
        assert_eq!(e.core.p(owner).hand[0].card_id(), 10071130);
        assert_unique(&e, owner);
        let prior = Belief::Pool(HashMap::from([(
            7,
            vec![card(10071130), card(10071130), card(GUILD), card(GUILD), card(10171320)],
        )]));
        for extra in 0..=2 {
            if extra > 0 {
                e.core.draw(owner).unwrap();
                e.core.stabilize().unwrap();
            }
            for seed in 0..16 {
                both(&e, owner, &prior, seed, |w, pi| {
                    assert_unique(w, pi);
                    let p = w.core.p(pi);
                    let slots = p
                        .hand
                        .iter()
                        .filter(|h| h.public_runtime.as_deref().is_some_and(|r| r.deck_step.is_some()))
                        .map(|h| h.definition.name.as_str())
                        .chain(p.deck.iter().map(|d| d.card.name.as_str()))
                        .collect::<std::collections::HashSet<_>>();
                    assert_eq!(slots.len(), 4, "draws after the proof are accounted for");
                    assert!(p.hand.iter().any(|h| h.card_id() == 10071130));
                });
            }
        }
    }
}

fn no_duplicates_play(pi: i64, cid: i64, targets: usize, duplicate: bool) -> Env {
    let mut deck = vec![10001110, 10001120, 10071130, GUILD, 10171320, MAMMOTH, 10473310];
    if duplicate {
        deck[1] = deck[0];
    }
    let hand = if cid == 10972310 { vec![cid, 10001120] } else { vec![cid] };
    let mut e = position(pi, 7, &hand, &deck);
    e.core.pm(pi).health = 10;
    for _ in 0..targets {
        e.core.summon_follower_to_board(1 - pi, card(10001110), "summon", CardOrigin::Deck).unwrap();
    }
    e.core.stabilize().unwrap();
    e.step(PLAY_OFFSET).unwrap_or_else(|err| panic!("card {cid}: {err:?}"));
    if e.core.state.pending_choice().is_some() {
        e.step(swb_core::env::CHOICE_OFFSET).unwrap();
    }
    assert!(e.core.state.pending_choice().is_none());
    e
}

#[test]
fn each_visible_singleton_payoff_constrains_the_remaining_deck() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for pi in [0, 1] {
        let prior = Belief::Pool(HashMap::from([(
            7,
            vec![card(10071130), card(GUILD), card(GUILD), card(GUILD), card(MAMMOTH), card(MAMMOTH)],
        )]));
        for (cid, n) in [(10301310, 0), (10971110, 1), (10972110, 0), (10972310, 0), (10973110, 0), (10973310, 2)] {
            let e = no_duplicates_play(pi, cid, n, false);
            let p = e.core.p(pi);
            match cid {
                10301310 => assert_eq!(p.hand.len(), 3),
                10971110 | 10973310 => assert!(e.core.p(1 - pi).board.is_empty()),
                10972110 => assert_eq!(p.health, 14),
                10972310 => assert_eq!(p.hand.len(), 3),
                10973110 => assert!(p.board[0].as_unit().unwrap().has_keyword("疾驰")),
                _ => unreachable!(),
            }
            assert_unique(&e, pi);
            assert!(
                p.deck_changes.iter().any(|c| matches!(c, swb_core::state::DeckChange::Unique { removed: 0 })),
                "missing proof from visible card {cid}"
            );
            for seed in 0..8 {
                both(&e, pi, &prior, seed, assert_unique);
            }
        }
    }
}

#[test]
fn an_unobservable_condition_is_not_a_public_deck_oracle() {
    for pi in [0, 1] {
        let a = no_duplicates_play(pi, 10971110, 0, false);
        let b = no_duplicates_play(pi, 10971110, 0, true);
        assert!(a.core.p(pi).deck_changes.is_empty());
        assert_eq!(view(&a, 1 - pi, 1).unwrap().opp, view(&b, 1 - pi, 1).unwrap().opp);
        assert_eq!(public_key(&a, 1 - pi), public_key(&b, 1 - pi));
        for cid in [10301310, 10971110, 10972110, 10972310, 10973110, 10973310] {
            let e = no_duplicates_play(pi, cid, 2, true);
            assert!(e.core.p(pi).deck_changes.is_empty(), "false proof {cid}");
        }
    }
}

#[test]
fn a_later_insertion_can_create_a_new_pair() {
    for pi in [0, 1] {
        let mut e = position(pi, 7, &[10971110, 10711120, GUILD], &[GUILD, 10001120]);
        e.core.pm(pi).hand[2].public_known = true;
        e.core.summon_follower_to_board(1 - pi, card(10001110), "summon", CardOrigin::Deck).unwrap();
        e.core.stabilize().unwrap();
        for _ in 0..2 {
            e.step(PLAY_OFFSET).unwrap();
            if e.core.state.pending_choice().is_some() {
                e.step(swb_core::env::CHOICE_OFFSET).unwrap();
            }
        }
        assert_eq!(e.core.p(pi).deck_changes.len(), 2);
        let prior = Belief::Pool(HashMap::from([(7, vec![card(GUILD), card(10001120)])]));
        let check = |w: &Env, owner| {
            let mut deck: Vec<_> = w.core.p(owner).deck.iter().map(|d| d.card.card_id).collect();
            deck.sort_unstable();
            assert_eq!(deck, [10001120, GUILD, GUILD]);
        };
        check(&e, pi);
        for seed in 0..16 {
            both(&e, pi, &prior, seed, check);
        }
    }
}

#[test]
fn the_visible_next_draw_removes_its_name_from_the_proved_deck() {
    for pi in [0, 1] {
        let mut e = position(pi, 7, &[10972110], &[GUILD, 10001110, MAMMOTH, 10171320]);
        e.core.pm(pi).health = 8;
        e.step(PLAY_OFFSET).unwrap();
        e.core.draw(pi).unwrap();
        e.core.stabilize().unwrap();
        e.step(PLAY_OFFSET).unwrap();
        let prior = Belief::Pool(HashMap::from([(7, vec![card(10171320), card(10171320), card(10171320), card(GUILD)])]));
        for seed in 0..32 {
            both(&e, pi, &prior, seed, |w, owner| {
                assert_unique(w, owner);
                assert!(w.core.p(owner).deck.iter().all(|c| c.card.card_id != 10171320));
            });
        }
    }
}

#[test]
fn a_public_missed_search_excludes_followers_from_the_deck_and_later_draws() {
    for pi in [0, 1] {
        let mut e = position(pi, 7, &[GUILD], &[10171320, 10171320, 10473310]);
        e.step(PLAY_OFFSET).unwrap();
        assert!(e.core.public_tutors.is_empty());
        let prior = Belief::Pool(HashMap::from([(7, vec![card(10001110), card(MAMMOTH), card(10974110)])]));
        for next in 0..=1 {
            if next > 0 {
                e.core.draw(pi).unwrap();
                e.core.stabilize().unwrap();
            }
            for seed in 0..12 {
                both(&e, pi, &prior, seed, |w, owner| {
                    let p = w.core.p(owner);
                    assert_eq!(p.hand.len(), next);
                    assert!(p.deck.iter().all(|d| !d.card.is_follower), "sampled a follower after Guild missed");
                    assert!(p.hand.iter().all(|h| !h.definition.is_follower));
                    assert!(p.banished.is_empty());
                });
            }
        }
    }
}

#[test]
fn a_partial_search_applies_only_to_the_remainder_not_the_first_draw() {
    for pi in [0, 1] {
        for available in 0..=2 {
            let mut deck = vec![10001110, MAMMOTH];
            deck.extend(vec![GUILD; available]);
            let mut e = position(pi, 6, &[10661310], &deck);
            e.step(PLAY_OFFSET).unwrap();
            let prior = Belief::Pool(HashMap::from([(6, vec![card(GUILD); 5])]));
            for seed in 0..12 {
                both(&e, pi, &prior, seed, |w, owner| {
                    let p = w.core.p(owner);
                    assert_eq!(p.hand.len(), available);
                    assert!(p.hand.iter().all(|h| h.definition.is_amulet));
                    if available < 2 {
                        assert!(p.deck.iter().all(|d| !d.card.is_amulet), "all available amulets were drawn");
                    } else {
                        assert!(p.deck.iter().any(|d| d.card.is_amulet), "two hits say nothing about a third");
                    }
                });
            }
        }
    }
}

#[test]
fn a_later_draw_cannot_take_the_slot_of_the_last_amulet() {
    for pi in [0, 1] {
        let mut e = position(pi, 6, &[10661310], &[10001110, MAMMOTH, GUILD]);
        e.step(PLAY_OFFSET).unwrap();
        e.core.draw(pi).unwrap();
        e.core.stabilize().unwrap();
        let prior = Belief::Pool(HashMap::from([(6, vec![card(GUILD), card(MAMMOTH), card(10001110)])]));
        for seed in 0..64 {
            both(&e, pi, &prior, seed, |w, owner| {
                let p = w.core.p(owner);
                assert!(p.hand[0].definition.is_amulet, "seed {seed}: earlier search drew the only amulet");
                assert!(!p.hand[1].definition.is_amulet, "seed {seed}: later draw was after the miss");
                assert!(!p.deck[0].card.is_amulet);
            });
        }
    }
}

#[test]
fn a_missed_second_distinct_name_does_not_exclude_the_first_name() {
    for pi in [0, 1] {
        let mut e = position(pi, 7, &[], &[10171320, 10171320, 10171320]);
        let id = e.core.summon_follower_to_board(pi, card(10574120), "summon", CardOrigin::Deck).unwrap();
        e.core.pm(pi).turns_started = 10;
        e.core.apply(&Command::SuperEvolve { player_index: pi, unit_id: id }).unwrap();
        assert_eq!(e.core.p(pi).hand.len(), 1);
        let prior = Belief::Pool(HashMap::from([(7, vec![card(10171320); 3])]));
        for seed in 0..8 {
            both(&e, pi, &prior, seed, |w, owner| {
                assert!(w.core.p(owner).deck.iter().all(|d| d.card.card_id == 10171320));
            });
        }
    }
}

#[test]
fn a_search_that_never_triggered_tells_the_opponent_nothing() {
    for pi in [0, 1] {
        let mut e = position(pi, 4, &[10241310], &[10001110, 10001120]);
        e.core.pm(pi).max_mana = 6;
        e.core.pm(pi).mana = 6;
        e.step(PLAY_OFFSET).unwrap();
        assert!(e.core.p(pi).deck_changes.is_empty());
        assert!(e.core.public_tutors.is_empty());
    }
}

#[test]
fn a_short_deck_summon_excludes_only_other_matching_names() {
    const KNIGHT: i64 = 10361120;
    const OTHER: i64 = 10863110;
    for pi in [0, 1] {
        for filled in [0, 3, 4] {
            for eligible in [0, 2] {
                let mut deck = vec![MAMMOTH, 10473310];
                deck.extend(vec![KNIGHT; eligible]);
                let mut e = position(pi, 6, &[10264110], &deck);
                for _ in 0..filled {
                    e.core.summon_follower_to_board(pi, card(10001110), "summon", CardOrigin::Deck).unwrap();
                }
                e.core.stabilize().unwrap();
                e.step(PLAY_OFFSET).unwrap();
                let hits = usize::from(eligible > 0 && filled < 4);
                assert_eq!(e.core.p(pi).board.len(), filled + 1 + hits);
                let prior = Belief::Pool(HashMap::from([(6, vec![card(OTHER), card(OTHER), card(KNIGHT), card(KNIGHT)])]));
                let seen_other = std::cell::Cell::new(false);
                for seed in 0..16 {
                    both(&e, pi, &prior, seed, |w, owner| {
                        let p = w.core.p(owner);
                        let matching: Vec<_> =
                            p.deck.iter().filter(|d| d.card.is_follower && d.cost() <= 3).map(|d| d.card.card_id).collect();
                        if hits < (4 - filled).min(3) {
                            if hits == 0 {
                                assert!(matching.is_empty(), "no summon despite room");
                            } else {
                                assert!(!matching.is_empty());
                                assert!(
                                    matching.iter().all(|&c| c == KNIGHT),
                                    "a different eligible name would also have entered"
                                );
                            }
                        } else {
                            assert!(p.deck_changes.is_empty(), "filled all available slots");
                            if matching.contains(&OTHER) {
                                seen_other.set(true);
                            }
                        }
                    });
                }
                if hits == (4 - filled).min(3) {
                    assert!(seen_other.get(), "a full board cannot rule out another name");
                }
            }
        }
    }
}

#[test]
fn an_off_class_material_is_not_a_card_from_the_starting_list() {
    // Seed 31113582, step 85. Dragoncraft copied Forestcraft's Garden's
    // Guidance and used a face-down Forestcraft material. Neither needs
    // to have been in the constructed list.
    for pi in [0, 1] {
        for secret in [10414120, 10914120] {
            let (mut e, prior, _) = one_list(pi, 4, &[10001110]);
            // One original and one generated card were transformed.
            e.core.pm(pi).deck.truncate(38);
            let f = e.core.append_hand_card(
                pi,
                DeckEntry::plain(card(10213310)),
                CardOrigin::Transformed,
                Some(CardOrigin::Deck),
            );
            let m = e.core.append_hand_card(
                pi,
                DeckEntry::plain(card(secret)),
                CardOrigin::Transformed,
                Some(CardOrigin::Deck),
            );
            let p = e.core.pm(pi);
            p.hand[1].public_known = true;
            p.hand[2].public_known = false;
            e.core.begin_fusion(f).unwrap();
            for opt in [format!("hand:{m}"), "fusion:confirm".into()] {
                let req = e.core.state.pending_choice().cloned().unwrap();
                e.core.resolve_fusion_choice(&opt, req).unwrap();
            }
            assert!(view(&e, 1 - pi, 0).unwrap().opp.fusions[0].materials[0].card.is_none());
            let mut sampled = std::collections::HashSet::new();
            for seed in 0..16 {
                both(&e, pi, &prior, seed, |w, owner| {
                    let ids = initial(w, owner);
                    validate_constructed_deck(&ids, 4).unwrap();
                    let mat = &w.core.p(owner).fusion_materials[0];
                    assert_eq!(mat.definition.class_id, 1);
                    assert_ne!(mat.origin, CardOrigin::Deck);
                });
                let w = determinize(&e, 1 - pi, &prior, &mut Rng::new(seed)).unwrap();
                sampled.insert(w.core.p(pi).fusion_materials[0].definition.card_id);
            }
            assert!(sampled.len() > 1);
        }
    }
}

#[test]
fn an_origin_impossible_in_the_format_cannot_fill_a_hidden_material_slot() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let subject = 11074110;
    let mut allowed = vec![card(subject)];
    let mut names = std::collections::HashSet::from([card(subject).name.as_str()]);
    allowed.extend(
        bundle()
            .cards
            .iter()
            .filter(|c| c.class_id == 7 && rotation(c) && c.is_follower && names.insert(c.name.as_str()))
            .take(39),
    );
    assert_eq!(allowed.len(), 40);
    let entry = ArchEntry {
        cards: allowed.iter().map(|&c| (c, 1)).collect(),
        counts: allowed.iter().map(|c| (c.card_id, 1)).collect(),
        log_prior: 0.,
        filler: vec![],
    };
    let prior = Belief::Arch(HashMap::from([(
        7,
        ArchPosterior::new(vec![entry], 0.05).with_allowed_cards(7, allowed.clone()).unwrap(),
    )]));
    let spec = serde_json::from_value(serde_json::json!({
        "turn":9,"me":{"class_id":3,"deck":[10001110,10001120]},
        "opp":{"class_id":7,"initial_deck_size":40,"deck_count":38,"hand":[subject],
               "revealed":[subject],"fusions":[{"zone":"hand","slot":0,"materials":[{"into_card":subject}]}]}
    }))
    .unwrap();
    let e = build(&spec).unwrap();
    for seed in 0..32 {
        let w = determinize(&e, 0, &prior, &mut Rng::new(seed)).unwrap();
        let m = &w.core.p(1).fusion_materials[0];
        assert!(m.definition.is_amulet);
        assert_ne!(m.origin, CardOrigin::Deck);
        assert!(w.core.deck_lists[1].iter().all(|c| allowed.contains(c)));
        validate_constructed_deck(&initial(&w, 1), 7).unwrap();
    }
}

#[test]
fn missing_invocation_requires_a_satisfied_public_condition_and_an_open_slot() {
    const SANDAL: i64 = 10404110;
    const ZELLEL: i64 = 10904110;
    for pi in [0, 1] {
        for cid in [SANDAL, ZELLEL] {
            for (ready, fill, crest) in
                [(false, 0, false), (true, 5, false), (true, 4, true), (true, 4, false), (true, 0, false)]
            {
                if cid == ZELLEL && crest {
                    continue;
                }
                let mut e = position(pi, 6, &[], &[MAMMOTH, 10001110, 10001120]);
                e.core.pm(pi).turns_started = 7;
                e.core.state.set_scenario_order(e.core.state.first_player(), e.core.state.active_player(), 15).unwrap();
                for _ in 0..fill {
                    e.core.summon_follower_to_board(pi, card(10001110), "summon", CardOrigin::Deck).unwrap();
                }
                e.core.stabilize().unwrap();
                if crest {
                    let def = bundle().emblem_def("lapinette_calamity_of_desolation").unwrap();
                    e.core.add_emblem_to_player(pi, def, card(11064110)).unwrap();
                }
                if cid == SANDAL {
                    e.core.pm(pi).followers_evolved_this_match = if ready { 6 } else { 5 };
                    e.core.start_scenario_turn(pi).unwrap();
                } else {
                    if ready {
                        e.core.pm(pi).plays =
                            [10201110, 10001110, 10002110, 10001130, 10101310, 10404110, 10002120, 10504110]
                                .into_iter()
                                .map(card)
                                .zip(1..=8)
                                .collect();
                        for c in e.core.p(pi).plays.cards().collect::<Vec<_>>() {
                            swb_core::state::hist_mut(&mut e.core.public_log).push(swb_core::state::PubCard {
                                owner: pi as u8,
                                kind: 1,
                                turn: 13,
                                card: swb_core::obs_v4::card_token_v4_checked(c).unwrap() - 1,
                            });
                        }
                    }
                    e.core.end_turn().unwrap();
                }
                let proof = ready && fill < 5 && !crest;
                let prior = Belief::Pool(HashMap::from([(6, vec![card(cid); 4])]));
                for seed in 0..6 {
                    both(&e, pi, &prior, seed, |w, owner| {
                        let p = w.core.p(owner);
                        let possible =
                            p.deck.iter().any(|d| d.card.card_id == cid) || p.hand.iter().any(|h| h.card_id() == cid);
                        assert_eq!(possible, !proof, "{cid}, ready {ready}, fill {fill}, crest {crest}");
                    });
                }
            }
        }
    }
}

fn position(pi: i64, cls: i64, hand: &[i64], deck: &[i64]) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let cards = vec![card(10001110); 40];
    let mut e = Env::new(cards.clone(), cls, cards, cls, 263);
    e.core.cfg.enable_mulligan = false;
    e.core.cfg.starting_player = Some(pi);
    e.reset(263).unwrap();
    let p = e.core.pm(pi);
    p.max_mana = 10;
    p.mana = 10;
    p.hand.clear();
    p.deck = deck.iter().map(|&id| DeckEntry::plain(card(id))).collect();
    for &cid in hand {
        e.core.append_hand_card(pi, DeckEntry::plain(card(cid)), CardOrigin::Deck, None);
    }
    e
}

fn both(e: &Env, pi: i64, prior: &Belief, seed: u64, check: impl Fn(&Env, i64)) {
    let spec = view(e, 1 - pi, 9).unwrap();
    let other = build(&serde_json::from_str(&serde_json::to_string(&spec).unwrap()).unwrap()).unwrap();
    let mut hands = vec![];
    for (src, owner) in [(e, pi), (&other, 1)] {
        let w = determinize(src, 1 - owner, prior, &mut Rng::new(seed)).unwrap();
        assert_eq!(public_key(src, 1 - owner), public_key(&w, 1 - owner));
        check(&w, owner);
        let p = w.core.p(owner);
        hands.push((
            p.hand.iter().map(|h| (h.card_id(), h.current_cost())).collect::<Vec<_>>(),
            p.deck.iter().map(|d| (d.card.card_id, d.cost(), d.attack())).collect::<Vec<_>>(),
        ));
    }
    assert_eq!(hands[0], hands[1]);
}

#[test]
fn replace_deck_is_public_even_after_a_face_down_draw() {
    for pi in [0, 1] {
        let mut e = position(pi, 4, &[ABYSS, MAMMOTH], &[MAMMOTH; 6]);
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.p(pi).deck.len(), 10);
        let prior = Belief::Pool(HashMap::from([(4, vec![card(MAMMOTH); 3])]));
        for t in 0..=2 {
            if t > 0 {
                e.core.draw(pi).unwrap();
                e.core.stabilize().unwrap();
            }
            for seed in 0..12 {
                both(&e, pi, &prior, seed, |w, owner| {
                    let p = w.core.p(owner);
                    assert_eq!(p.hand[0].card_id(), MAMMOTH);
                    let mut ids = p
                        .deck
                        .iter()
                        .map(|d| d.card.card_id)
                        .chain(p.hand[1..].iter().map(|h| h.card_id()))
                        .collect::<Vec<_>>();
                    ids.sort_unstable();
                    assert_eq!(ids, APOCALYPSE, "draw {t}, seat {pi}");
                });
            }
        }
    }
}

#[test]
fn phoenix_halves_deck_and_future_draws_but_not_existing_hand() {
    for pi in [0, 1] {
        let mut e = position(pi, 4, &[PHOENIX, MAMMOTH], &[MAMMOTH; 2]);
        e.step(PLAY_OFFSET).unwrap();
        e.core.draw(pi).unwrap();
        e.core.stabilize().unwrap();
        let prior = Belief::Pool(HashMap::from([(4, vec![card(MAMMOTH); 3])]));
        let check = |w: &Env, owner| {
            let p = w.core.p(owner);
            assert_eq!(p.deck[0].cost(), 4);
            assert_eq!(p.hand.iter().map(|h| h.current_cost()).collect::<Vec<_>>(), [7, 4]);
        };
        check(&e, pi);
        both(&e, pi, &prior, 74, check);
    }
}

#[test]
fn tablet_leaves_only_distinct_names_in_the_sampled_deck() {
    for pi in [0, 1] {
        let mut e = position(pi, 4, &[TABLET], &[10001110, 10002120, 10001110, 10002120]);
        e.step(PLAY_OFFSET).unwrap();
        let prior = Belief::Pool(HashMap::from([(4, vec![card(10001110), card(10001110), card(MAMMOTH), card(MAMMOTH)])]));
        for seed in 0..32 {
            both(&e, pi, &prior, seed, |w, owner| {
                let p = w.core.p(owner);
                assert_eq!(p.deck.len(), 2);
                assert_ne!(p.deck[0].card.name, p.deck[1].card.name, "seed {seed}, seat {pi}");
            });
        }
    }
}

#[test]
fn ten_generated_copies_are_not_limited_to_three_or_charged_for_prior_reductions() {
    for pi in [0, 1] {
        let mut e = position(pi, 3, &[10334120], &[MAMMOTH; 3]);
        e.core.pm(pi).turns_started = 8;
        e.step(PLAY_OFFSET).unwrap();
        let id = e.core.summon_follower_to_board(pi, card(10534110), "play", CardOrigin::Deck).unwrap();
        e.core.apply(&Command::SuperEvolve { player_index: pi, unit_id: id }).unwrap();
        let check = |w: &Env, owner| {
            let p = w.core.p(owner);
            let mut got = p.deck.iter().map(|d| (d.card.card_id, d.cost())).collect::<Vec<_>>();
            got.sort_unstable();
            assert_eq!(got, [vec![(MAMMOTH, 4); 3], vec![(10534110, 1); 10]].concat());
        };
        check(&e, pi);
        let prior = Belief::Pool(HashMap::from([(3, vec![card(MAMMOTH); 3])]));
        for seed in 0..8 {
            both(&e, pi, &prior, seed, check);
        }
    }
}

#[test]
fn face_down_graveyard_insertion_keeps_candidates_without_disclosing_the_pick() {
    for pi in [0, 1] {
        let mut base = position(pi, 4, &[10901310], &[]);
        let candidates = [10001110, 10101110];
        for cid in candidates {
            base.core.record_destroyed_follower(pi, card(cid), DeathCause::Combat, false, false, CardOrigin::Deck, None);
        }
        let prior = Belief::Pool(HashMap::from([(4, vec![card(MAMMOTH)])]));
        let mut seen = std::collections::HashSet::new();
        let mut simulated = std::collections::HashSet::new();
        let mut same = None;
        for seed in 0..32 {
            let mut e = base.clone();
            e.core.rng.seed(seed);
            e.step(PLAY_OFFSET).unwrap();
            assert_eq!(e.core.p(pi).hand.len(), 1);
            seen.insert(e.core.p(pi).hand[0].card_id());
            let frame = view(&e, 1 - pi, 0).unwrap();
            assert_eq!(&frame, same.get_or_insert_with(|| frame.clone()));
            both(&e, pi, &prior, seed, |w, owner| {
                assert!(candidates.contains(&w.core.p(owner).hand[0].card_id()));
            });
            simulated.insert(determinize(&e, 1 - pi, &prior, &mut Rng::new(seed)).unwrap().core.p(pi).hand[0].card_id());
        }
        assert_eq!(seen, candidates.into_iter().collect());
        assert_eq!(simulated, seen);
    }
}

#[test]
fn anonymous_transform_cannot_move_into_a_later_draw() {
    for pi in [0, 1] {
        for halved in [false, true] {
            let mut e = position(pi, 4, &[PHOENIX, MAMMOTH, MAMMOTH], &[MAMMOTH]);
            if halved {
                e.step(PLAY_OFFSET).unwrap();
            }
            let before = e.core.p(pi).hand.len();
            let mut same = None;
            for target in 0..before {
                let mut branch = e.clone();
                branch.core.transform_hand_card(pi, target, card(90072130), false);
                branch.core.draw(pi).unwrap();
                branch.core.stabilize().unwrap();
                let obs = view(&branch, 1 - pi, 9).unwrap();
                assert_eq!(&obs, same.get_or_insert_with(|| obs.clone()));
                let prior = Belief::Pool(HashMap::from([(4, vec![card(MAMMOTH); 3])]));
                for seed in 0..16 {
                    both(&branch, pi, &prior, seed, |w, owner| {
                        let h = &w.core.p(owner).hand;
                        assert_eq!(h[before].card_id(), MAMMOTH, "seed {seed}, seat {pi}");
                        assert_eq!(h[before].current_cost(), if halved { 4 } else { 7 });
                        assert_eq!(h[..before].iter().filter(|h| h.card_id() == 90072130).count(), 1);
                    });
                }
            }
        }
    }
}

#[test]
fn public_use_consumes_the_one_judgment_in_the_replacement_deck() {
    for pi in [0, 1] {
        let mut e = position(pi, 4, &[ABYSS], &[MAMMOTH; 3]);
        e.step(PLAY_OFFSET).unwrap();
        let p = e.core.pm(pi);
        let last = p.deck.iter().position(|d| d.card.card_id == 90004310).unwrap();
        p.deck.swap(9, last);
        p.mana = 10;
        for _ in 0..2 {
            e.core.draw(pi).unwrap();
            e.core.stabilize().unwrap();
        }
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.p(1 - pi).max_health, 1);
        let prior = Belief::Pool(HashMap::from([(4, vec![card(MAMMOTH); 3])]));
        for seed in 0..12 {
            both(&e, pi, &prior, seed, |w, owner| {
                let p = w.core.p(owner);
                let mut ids =
                    p.deck.iter().map(|d| d.card.card_id).chain(p.hand.iter().map(|h| h.card_id())).collect::<Vec<_>>();
                ids.sort_unstable();
                assert_eq!(ids, &APOCALYPSE[..9], "seat {pi}, seed {seed}");
            });
        }
    }
}

#[test]
fn deck_cost_changes_apply_to_current_cost_filters_but_not_base_cost_filters() {
    for pi in [0, 1] {
        for odd in [true, false] {
            let second = if odd { 10543110 } else { 11044110 };
            let mut e = position(pi, 4, &[PHOENIX, second], &[MAMMOTH, 10001110, 10104120]);
            e.core.pm(pi).turns_started = 8;
            e.step(PLAY_OFFSET).unwrap();
            e.core.pm(pi).mana = 10;
            e.step(PLAY_OFFSET).unwrap();
            if odd {
                let id = e.core.p(pi).board.last().unwrap().entity_id();
                e.core.apply(&Command::SuperEvolve { player_index: pi, unit_id: id }).unwrap();
            }
            let check = |w: &Env, owner| {
                let p = w.core.p(owner);
                let mut ids = p.deck.iter().map(|d| (d.card.card_id, d.cost())).collect::<Vec<_>>();
                ids.sort_unstable();
                assert_eq!(ids, if odd { vec![(MAMMOTH, 4)] } else { vec![(MAMMOTH, 4), (10104120, 5)] });
                let mut gone = p.banished.iter().map(|d| d.card_id).collect::<Vec<_>>();
                gone.sort_unstable();
                assert_eq!(gone, if odd { vec![10001110, 10104120] } else { vec![10001110] });
            };
            check(&e, pi);
            let prior = Belief::Pool(HashMap::from([(4, vec![card(10001110), card(MAMMOTH), card(10104120)])]));
            for seed in 0..16 {
                both(&e, pi, &prior, seed, check);
            }
        }
    }
}

#[test]
fn a_known_one_cost_insertion_is_gone_after_removing_all_low_costs() {
    for pi in [0, 1] {
        let mut e = position(pi, 4, &[10843310, 11044110], &[MAMMOTH; 3]);
        e.core.pm(pi).max_mana = 5;
        e.core.pm(pi).mana = 5;
        e.step(PLAY_OFFSET).unwrap();
        if e.core.state.pending_choice().is_some() {
            e.step(swb_core::env::CHOICE_OFFSET).unwrap();
        }
        assert_eq!(e.core.p(pi).deck.len(), 4);
        e.core.pm(pi).max_mana = 10;
        e.core.pm(pi).mana = 10;
        e.step(PLAY_OFFSET).unwrap();
        let check = |w: &Env, owner| {
            let p = w.core.p(owner);
            assert_eq!(p.deck.len(), 3);
            assert!(p.deck.iter().all(|d| d.card.card_id == MAMMOTH));
            assert_eq!(p.banished.iter().map(|c| c.card_id).collect::<Vec<_>>(), [10843310]);
        };
        check(&e, pi);
        let prior = Belief::Pool(HashMap::from([(4, vec![card(MAMMOTH); 3])]));
        for seed in 0..32 {
            both(&e, pi, &prior, seed, check);
        }
    }
}

#[test]
fn transforming_the_deck_changes_all_other_copies_but_no_unrelated_cards() {
    let spell = 10741310;
    for pi in [0, 1] {
        let mut e = position(pi, 4, &[spell], &[MAMMOTH, spell, spell]);
        e.core.pm(pi).mana = 6;
        e.core.pm(pi).max_mana = 6;
        e.step(PLAY_OFFSET).unwrap();
        e.core.draw(pi).unwrap();
        e.core.stabilize().unwrap();
        let check = |w: &Env, owner| {
            let p = w.core.p(owner);
            let mut ids =
                p.deck.iter().map(|d| d.card.card_id).chain(p.hand.iter().map(|h| h.card_id())).collect::<Vec<_>>();
            ids.sort_unstable();
            assert_eq!(ids, [MAMMOTH, 10742310, 10742310]);
        };
        check(&e, pi);
        let prior = Belief::Pool(HashMap::from([(4, vec![card(MAMMOTH), card(spell), card(spell)])]));
        for seed in 0..12 {
            both(&e, pi, &prior, seed, check);
        }
    }
}

#[test]
fn thestaes_announced_buff_follows_the_next_draw_exactly_once() {
    for pi in [0, 1] {
        let mut e = position(pi, 1, &[MAMMOTH], &[MAMMOTH; 2]);
        let def = bundle().emblem_def("thestae_anathema_of_distortion").unwrap();
        e.core.add_emblem_to_player(pi, def, card(def.source_card_id)).unwrap();
        e.core.pm(pi).cards_played_this_turn = 3;
        for _ in 0..2 {
            e.step(swb_core::env::END_TURN).unwrap();
        }
        let prior = Belief::Pool(HashMap::from([(1, vec![card(MAMMOTH); 3])]));
        let check = |w: &Env, owner| {
            let p = w.core.p(owner);
            assert_eq!(p.hand[0].attack(), card(MAMMOTH).attack);
            assert_eq!(p.hand[1].attack(), card(MAMMOTH).attack.map(|a| a + 1));
            assert_eq!(p.deck[0].attack(), p.hand[1].attack());
            assert_eq!(p.deck[0].life(), p.hand[1].life());
        };
        check(&e, pi);
        both(&e, pi, &prior, 88, check);
        let again = determinize(&e, 1 - pi, &prior, &mut Rng::new(12)).unwrap();
        both(&again, pi, &prior, 88, check);
    }
}

#[test]
fn mjerrabaine_draws_use_the_declared_cross_class_pool() {
    for pi in [0, 1] {
        let mut e = position(pi, 4, &[10304110], &[MAMMOTH; 2]);
        e.core.pm(pi).turns_started = 6;
        e.step(PLAY_OFFSET).unwrap();
        let id = e.core.p(pi).board[0].entity_id();
        e.core.apply(&Command::Evolve { player_index: pi, unit_id: id }).unwrap();
        let mut expected = e.core.p(pi).deck.iter().map(|d| d.card.card_id).collect::<Vec<_>>();
        assert_eq!(expected.len(), 76);
        expected.sort_unstable();
        e.step(swb_core::env::END_TURN).unwrap();
        let check = |w: &Env, owner| {
            let p = w.core.p(owner);
            assert_eq!(p.deck.len(), 70);
            let mut ids = p
                .deck
                .iter()
                .map(|d| d.card.card_id)
                .chain(p.hand.iter().filter(|h| !h.public_known).map(|h| h.card_id()))
                .collect::<Vec<_>>();
            ids.sort_unstable();
            assert_eq!(ids, expected);
        };
        check(&e, pi);
        for seed in 0..8 {
            both(&e, pi, &Belief::Pool(HashMap::new()), seed, check);
        }
    }
}
