#![cfg(feature = "search")]

//! A filtered draw is public evidence about a set of cards. It does not
//! identify a slot or allow a search to recover any hidden definition.
use serde_json::json;
use std::collections::HashMap;
use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::env::{Env, EVOLVE_OFFSET, PLAY_OFFSET};
use swb_core::obs_v4::{card_token_v4_checked, encode_v4, OBS_V4_SIZE, V4_OPP_TUTOR_OFF};
use swb_core::search::determinize::{determinize, Belief};
use swb_core::search::hash::public_key;
use swb_core::search::live::{build, view};
use swb_core::search::rng::Rng;
use swb_core::types::DeckFilter;

const GUILD: i64 = 10002210;
const CUTTHROAT: i64 = 10974110;
const BANE: i64 = 10071130;
const ASSASSIN: i64 = 10171140;
const PUPPET: i64 = 90071110;

fn card(i: i64) -> Card {
    bundle().card(i).unwrap()
}

fn position(hand: &[i64], deck: &[i64]) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let s = serde_json::from_value(json!({
        "turn":19, "first":0,
        "me":{"class_id":7,"turns_started":10,"pp":10,"max_pp":10,"evo":2,"hand":hand,"deck":deck},
        "opp":{"class_id":1,"turns_started":9,"deck_count":20}
    }))
    .unwrap();
    build(&s).unwrap()
}

fn tutor_token(e: &mut Env) -> u16 {
    let mut obs = [0; OBS_V4_SIZE];
    encode_v4(e, 1, &mut obs).unwrap();
    u16::from_le_bytes([obs[V4_OPP_TUTOR_OFF], obs[V4_OPP_TUTOR_OFF + 1]])
}

fn bane() -> DeckFilter {
    DeckFilter { card_type: Some("随从".into()), class_id: Some(7), keyword: Some("必杀".into()), ..Default::default() }
}

fn sample(e: &Env, viewer: i64, cards: &[i64], seed: u64) -> Env {
    let pool = Belief::Pool(HashMap::from([(7, cards.iter().copied().map(card).collect())]));
    determinize(e, viewer, &pool, &mut Rng::new(seed)).unwrap()
}

#[test]
fn rose_enhance_discounts_only_the_tutored_royal_follower() {
    use swb_core::env::MODE_PLAY_OFFSET;
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "turn":9, "first":0,
        "me":{"class_id":2,"turns_started":5,"pp":5,"max_pp":5,"hand":[10223110,10001110],
              "deck":[10022110,10002210]},
        "opp":{"class_id":3,"turns_started":4,"deck_count":20}
    }))
    .unwrap();
    let mut e = build(&spec).unwrap();
    e.step(MODE_PLAY_OFFSET).unwrap();
    let actual = &e.core.p(0).hand;
    assert_eq!(actual.len(), 2);
    assert_eq!((actual[1].card_id(), actual[1].current_cost()), (10022110, 0));
    let prior = Belief::Pool(HashMap::from([(2, vec![card(10001110), card(10021110), card(10002210)])]));
    let restored = build(&view(&e, 1, 11).unwrap()).unwrap();
    for (env, viewer) in [(&e, 1), (&restored, 0)] {
        for seed in 0..32 {
            let w = determinize(env, viewer, &prior, &mut Rng::new(seed)).unwrap();
            let h = &w.core.p(1 - viewer).hand;
            let free = h.iter().filter(|h| h.current_cost() == 0).map(|h| h.card_id()).collect::<Vec<_>>();
            assert_eq!(free, vec![10021110], "seed {seed}, viewer {viewer}");
        }
    }
}

#[test]
fn playing_a_spell_does_not_erase_the_royal_followers_public_zero_cost() {
    use swb_core::env::MODE_PLAY_OFFSET;
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "turn":11, "first":0,
        "me":{"class_id":2,"turns_started":6,"pp":6,"max_pp":6,"hand":[10223110,90021320],
              "known_hand":[{"slot":1,"card":90021320}],"deck":[10022110,10002210]},
        "opp":{"class_id":3,"turns_started":5,"deck_count":20}
    }))
    .unwrap();
    let mut e = build(&spec).unwrap();
    e.step(MODE_PLAY_OFFSET).unwrap();
    e.step(PLAY_OFFSET).unwrap();
    assert_eq!(e.core.p(0).mana, 0);
    assert_eq!(e.core.p(0).hand[0].current_cost(), 0);
    assert!(e.action_mask().unwrap()[PLAY_OFFSET]);
    assert_eq!(e.core.public_tutors.len(), 1);
    let prior = Belief::Pool(HashMap::from([(2, vec![card(10021110), card(10002210)])]));
    let restored = build(&view(&e, 1, 11).unwrap()).unwrap();
    for (env, viewer) in [(&e, 1), (&restored, 0)] {
        let mut world = determinize(env, viewer, &prior, &mut Rng::new(7)).unwrap();
        let h = &world.core.p(1 - viewer).hand[0];
        assert_eq!((h.card_id(), h.current_cost()), (10021110, 0));
        world.core.state.set_scenario_order(world.core.state.first_player(), 1 - viewer, world.core.state.turn()).unwrap();
        assert!(world.action_mask().unwrap()[PLAY_OFFSET]);
    }
}

#[test]
fn multi_card_deck_summons_pick_one_physical_card_per_name() {
    use swb_core::types::{EffectKind, Ops, Trigger};
    for (source, trigger, available) in [
        (10164110, Trigger::Fanfare, vec![10062210, 10161210, 10162210]),
        (10264110, Trigger::Fanfare, vec![10061120, 10161140, 10162110]),
        (10754110, Trigger::Fanfare, vec![10051130, 10052110]),
        (10813310, Trigger::Play, vec![10111110, 10001110]),
    ] {
        for unique in 1..=available.len() {
            let deck: Vec<_> = available[..unique].iter().flat_map(|&cid| [cid, cid]).collect();
            let mut e = position(&[], &deck);
            let op = bundle()
                .operations_for(source, trigger)
                .iter()
                .find(|op| op.kind == EffectKind::SummonFromDeck)
                .unwrap()
                .clone();
            e.core.start_effects(card(source), None, Ops::from(vec![op]), 0, "test", Default::default()).unwrap();
            e.core.resolve_event_queue().unwrap();
            e.core.stabilize().unwrap();
            let p = e.core.p(0);
            assert_eq!(p.board.len(), unique, "{source} with {unique} distinct names");
            assert_eq!(p.deck.len(), unique);
            for &cid in &available[..unique] {
                assert_eq!(p.board.iter().filter(|b| b.definition().card_id == cid).count(), 1);
                assert_eq!(p.deck.iter().filter(|d| d.card.card_id == cid).count(), 1);
            }
        }
    }
}

#[test]
fn call_of_the_megalorca_in_overflow_draws_only_another_copy_or_nothing() {
    const CALL: i64 = 10241310;
    const ORCA: i64 = 90041130;
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for (pp, copies, expected) in [(7, 0, 0), (7, 1, 1), (10, 2, 1), (6, 1, 0)] {
        let mut deck = vec![10001110, 10002120, 10002210];
        deck.extend(std::iter::repeat_n(CALL, copies));
        let s = serde_json::from_value(json!({
            "turn":2*pp-1, "first":0,
            "me":{"class_id":4,"turns_started":pp,"pp":pp,"max_pp":pp,"hand":[CALL],"deck":deck},
            "opp":{"class_id":1,"turns_started":pp-1,"deck_count":20}
        }))
        .unwrap();
        let mut e = build(&s).unwrap();
        e.step(PLAY_OFFSET).unwrap();
        let p = e.core.p(0);
        assert_eq!(p.board[0].definition().card_id, ORCA);
        assert_eq!(
            p.hand.iter().map(|h| h.card_id()).collect::<Vec<_>>(),
            vec![CALL; expected],
            "{pp} max PP and {copies} copies"
        );
        assert_eq!(p.deck.len(), deck.len() - expected);
        assert_eq!(p.deck.iter().filter(|d| d.card.card_id == CALL).count(), copies - expected);
        assert_eq!(e.core.public_tutors.len(), expected);
        if expected == 1 {
            assert_eq!(e.core.public_tutors[0].exact_card, card_token_v4_checked(card(CALL)).unwrap());
            let rebuilt = build(&view(&e, 1, 0).unwrap()).unwrap();
            let world = determinize(&rebuilt, 0, &Belief::Pool(Default::default()), &mut Rng::new(111)).unwrap();
            assert_eq!(world.core.p(1).hand[0].card_id(), CALL);
        }
    }
}

#[test]
fn granting_bane_to_puppets_is_not_the_same_as_having_bane_in_the_deck() {
    let mut e = position(&[CUTTHROAT, ASSASSIN], &[ASSASSIN, 10174120, 10671120, BANE]);
    e.step(PLAY_OFFSET).unwrap();
    e.step(EVOLVE_OFFSET).unwrap();
    assert_eq!(e.core.p(0).hand[1].card_id(), BANE);
    assert_eq!(tutor_token(&mut e), card_token_v4_checked(card(CUTTHROAT)).unwrap());
    e.step(PLAY_OFFSET).unwrap();
    assert_eq!(tutor_token(&mut e), card_token_v4_checked(card(CUTTHROAT)).unwrap(), "Assassin was never a candidate");
    e.step(PLAY_OFFSET).unwrap();
    assert_eq!(tutor_token(&mut e), 0);
}

#[test]
fn a_generated_public_puppet_cannot_be_the_unknown_guild_draw() {
    let mut e = position(&[GUILD, PUPPET], &[BANE]);
    e.core.pm(0).hand[1].public_known = true;
    e.step(PLAY_OFFSET).unwrap();
    e.step(PLAY_OFFSET).unwrap();
    assert_eq!(tutor_token(&mut e), card_token_v4_checked(card(GUILD)).unwrap());
    e.step(PLAY_OFFSET).unwrap();
    assert_eq!(tutor_token(&mut e), 0);
}

#[test]
fn tutor_predicates_and_real_draws_agree_for_all_bane_and_fusion_candidates() {
    let mut e = position(&[], &[BANE]);
    for filter in [bane(), DeckFilter { keyword: Some("融合".into()), ..Default::default() }] {
        e.core.record_public_tutor(0, &filter);
        let predicate = e.core.public_tutors.last().unwrap().clone();
        for c in &bundle().cards {
            e.core.pm(0).deck = vec![swb_core::state::DeckEntry::plain(c)].into();
            let eligible = e.core.draw_filtered(0, Some(&filter), &[]).is_some();
            assert_eq!(predicate.matches_public_card(c, None, None, false), eligible, "{} {:?}", c.card_id, filter.keyword);
            e.core.pm(0).hand.clear();
        }
    }
}

#[test]
fn samples_match_public_filters_without_peeking_at_the_real_card() {
    let mut a = position(&[GUILD], &[BANE, GUILD]);
    let mut b = position(&[GUILD], &[ASSASSIN, GUILD]);
    for e in [&mut a, &mut b] {
        e.step(PLAY_OFFSET).unwrap();
    }
    assert_eq!(view(&a, 1, 0).unwrap(), view(&b, 1, 0).unwrap());
    let rebuilt = build(&view(&a, 1, 0).unwrap()).unwrap();
    for seed in 0..32 {
        for (e, viewer) in [(&a, 1), (&b, 1), (&rebuilt, 0)] {
            let w = sample(e, viewer, &[BANE, GUILD], seed);
            let p = w.core.p(1 - viewer);
            assert_eq!(p.hand[0].card_id(), BANE, "viewer {viewer}, seed {seed}");
            assert_eq!(p.deck[0].card.card_id, GUILD);
            assert_eq!(view(e, viewer, 3).unwrap(), view(&w, viewer, 3).unwrap());
        }
    }
}

#[test]
fn imari_super_evolution_proves_two_different_names_even_with_duplicate_spells() {
    use swb_core::env::SUPER_EVOLVE_OFFSET;
    const IMARI: i64 = 10574120;
    const A: i64 = 10171320;
    const B: i64 = 10272310;
    let mut e = position(&[], &[A, A, B]);
    e.core.pm(0).super_evolution_points = 1;
    e.core.summon_follower_to_board(0, card(IMARI), "play", swb_core::state::CardOrigin::Deck).unwrap();
    e.step(SUPER_EVOLVE_OFFSET).unwrap();
    let actual = &e.core.p(0).hand;
    assert_eq!(actual.len(), 2);
    assert_ne!(actual[0].definition.name, actual[1].definition.name);
    assert_eq!(e.core.public_tutors.len(), 2);
    let spec = view(&e, 1, 9).unwrap();
    let rebuilt = build(&serde_json::from_slice(&serde_json::to_vec(&spec).unwrap()).unwrap()).unwrap();
    assert_eq!(view(&rebuilt, 0, 9).unwrap().opp, spec.opp);
    for (env, seat) in [(&e, 1), (&rebuilt, 0)] {
        for prior in [&[A, A, B][..], &[A, A, A, A, A, B], &[A, A, A]] {
            for seed in 0..64 {
                let world = sample(env, seat, prior, seed);
                let p = world.core.p(1 - seat);
                assert!(p.hand.iter().all(|h| h.definition.is_spell && h.definition.cost == 1));
                assert_ne!(p.hand[0].definition.name, p.hand[1].definition.name, "viewer {seat}, seed {seed}, {prior:?}");
                if prior.contains(&B) {
                    assert!(p.hand.iter().any(|h| h.card_id() == B), "must use an existing candidate first");
                    assert_eq!(p.deck[0].card.card_id, A);
                }
            }
        }
    }
}

#[test]
fn a_failed_or_overdrawn_second_name_does_not_claim_two_cards_in_hand() {
    use swb_core::env::SUPER_EVOLVE_OFFSET;
    for (initial, deck, burned) in [(0, &[10171320, 10171320], 0), (8, &[10171320, 10272310], 1)] {
        let mut e = position(&vec![GUILD; initial], deck);
        e.core.pm(0).super_evolution_points = 1;
        e.core.summon_follower_to_board(0, card(10574120), "play", swb_core::state::CardOrigin::Deck).unwrap();
        e.step(SUPER_EVOLVE_OFFSET).unwrap();
        assert_eq!(e.core.p(0).hand.len(), initial + 1);
        assert_eq!(e.core.p(0).graveyard.len(), burned);
        assert_eq!(e.core.public_tutors.len(), 1);
        assert_eq!(e.core.public_tutors[0].distinct_group, None);
        let spec = view(&e, 1, 0).unwrap();
        assert_eq!(view(&build(&spec).unwrap(), 0, 0).unwrap().opp, spec.opp);
    }
}

#[test]
fn a_matching_card_beyond_the_first_sampled_slots_still_belongs_to_the_prior() {
    let mut e = position(&[GUILD], &[BANE, GUILD]);
    e.step(PLAY_OFFSET).unwrap();
    for seed in 0..16 {
        let world = sample(&e, 1, &[GUILD, GUILD, GUILD, GUILD, BANE], seed);
        assert_eq!(world.core.p(0).hand[0].card_id(), BANE, "seed {seed}");
    }
}

#[test]
fn two_tutors_need_two_distinct_physical_cards_and_can_overlap() {
    let mut e = position(&[GUILD], &[ASSASSIN, GUILD]);
    e.step(PLAY_OFFSET).unwrap();
    e.core.pm(0).deck.push(swb_core::state::DeckEntry::plain(card(BANE)));
    e.core.draw_filtered(0, Some(&bane()), &[]).unwrap();
    e.core.resolve_event_queue().unwrap();
    e.core.stabilize().unwrap();
    let mut with_one = e.clone();
    with_one.core.discharge_public_tutor(0, card(BANE), None, None, false);
    let before = public_key(&with_one, 1);
    assert_ne!(before, public_key(&e, 1), "public filters change future hidden worlds");
    // A revealed Bane follower could have fulfilled either of the two.
    // Only the less restrictive follower predicate remains certain.
    assert_eq!(with_one.core.public_tutors.len(), 1);
    assert!(with_one.core.public_tutors[0].keyword.is_none());
    for seed in 0..32 {
        let world = sample(&e, 1, &[GUILD, ASSASSIN, BANE], seed);
        let mut ids = world.core.p(0).hand.iter().map(|h| h.card_id()).collect::<Vec<_>>();
        ids.sort();
        assert_eq!(ids, vec![BANE, ASSASSIN], "seed {seed}");
        assert_eq!(world.core.p(0).deck[0].card.card_id, GUILD);
    }
}

#[test]
fn returning_the_whole_hand_to_the_deck_retires_the_search_constraint() {
    let mut e = position(&[10761120, 10554120], &[10001110, GUILD, GUILD, GUILD]);
    e.step(PLAY_OFFSET).unwrap();
    assert_eq!(e.core.public_tutors.len(), 2);
    e.step(0).unwrap();
    e.step(0).unwrap();
    e.step(PLAY_OFFSET).unwrap();
    assert!(e.core.public_tutors.is_empty());
}
