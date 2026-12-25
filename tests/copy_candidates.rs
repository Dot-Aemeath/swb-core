#![cfg(feature = "search")]

//! An exact copy is one possible physical source, including its changes
//! at the time of copying. Only the source owner can use that evidence.
use serde_json::json;
use std::collections::{HashMap, HashSet};
use swb_core::bundle::{bundle, load_bundle};
use swb_core::env::{Env, END_TURN, PLAY_OFFSET};
use swb_core::kw::Rt;
use swb_core::search::determinize::{determinize, Belief};
use swb_core::search::hash::public_key;
use swb_core::search::live::{build, view};
use swb_core::search::rng::Rng;
use swb_core::state::{CostModifier, StatModifier};
use swb_core::types::{Ops, Trigger};

const KNIGHT: i64 = 10001110;
const MONKEY: i64 = 10912120;
const BOOST: i64 = 10131110;

fn base(source: i64, ids: &[i64]) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut env = build(
        &serde_json::from_value(json!({
            "first":0,"turn":15,
            "me":{"class_id":1,"pp":8,"max_pp":8,"turns_started":8,"hand":[source],
                "deck": [10001120,10001120]},
            "opp":{"class_id":3,"turns_started":7,"hand":ids,"deck_count":6}
        }))
        .unwrap(),
    )
    .unwrap();
    // Explicit names in a live opponent spec normally mean a reveal.
    // Here they seed only the actual private hand of the source owner.
    for h in &mut env.core.pm(1).hand {
        h.public_known = false;
        h.public_runtime = None;
    }
    env
}

fn sample(e: &Env, seat: i64, seed: u64) -> Env {
    determinize(e, seat, &Belief::Pool(HashMap::new()), &mut Rng::new(seed)).unwrap()
}

fn strengthen(e: &mut Env, i: usize, temporary: bool) {
    let cost_id = e.core.allocate_modifier_id();
    let stat_id = e.core.allocate_modifier_id();
    let h = &mut e.core.pm(1).hand[i];
    let duration = if temporary {
        swb_core::types::ModifierDuration::UntilEndOfTurn
    } else {
        swb_core::types::ModifierDuration::Permanent
    };
    let expires_for_player = temporary.then_some(0);
    h.cost_modifiers.push(CostModifier {
        modifier_id: cost_id,
        mode: swb_core::types::CostChangeMode::Subtract,
        amount: 1,
        lifetime: swb_core::state::ModifierLifetime::new(duration, expires_for_player).unwrap(),
    });
    if h.definition.is_follower {
        h.add_stat_modifier(StatModifier {
            modifier_id: stat_id,
            attack_delta: 2,
            health_delta: 1,
            lifetime: swb_core::state::ModifierLifetime::new(duration, expires_for_player).unwrap(),
        });
        h.add_keyword(Rt::Ward, swb_core::state::ModifierLifetime::PERMANENT);
    }
    h.evolutions_while_in_hand = 2;
    h.union_burst_gauge_bonus = 1;
}

fn signature(e: &Env, pi: i64, slot: usize) -> (i64, i64, i64, bool, i64) {
    let h = &e.core.p(pi).hand[slot];
    (
        h.current_cost(),
        h.attack().unwrap(),
        h.life().unwrap(),
        h.effective_rt() & Rt::Ward.bit() != 0,
        h.union_burst_gauge(0),
    )
}

fn rebuild(e: &Env, seat: i64) -> Env {
    build(&serde_json::from_str(&serde_json::to_string(&view(e, seat, 8).unwrap()).unwrap()).unwrap()).unwrap()
}

#[test]
fn a_known_buff_and_a_later_discount_stack_even_after_the_original_is_played() {
    let mut e = base(10802310, &[KNIGHT]);
    strengthen(&mut e, 0, false);
    e.step(PLAY_OFFSET).unwrap();
    assert_eq!(signature(&e, 0, 0), (0, 4, 3, true, 3));
    e.step(END_TURN).unwrap();
    e.step(PLAY_OFFSET).unwrap();
    for (env, seat) in [(&e, 1), (&rebuild(&e, 1), 0)] {
        let mut w = env.clone();
        for seed in 1..=4 {
            w = sample(&w, seat, seed);
            assert_eq!(signature(&w, 1 - seat, 0), (0, 4, 3, true, 3));
            assert_eq!(view(&w, seat, 1).unwrap(), view(env, seat, 1).unwrap());
        }
    }
}

fn leftmost(e: &mut Env) {
    let goddess = bundle().card(10502110).unwrap();
    let op = bundle().operations_for(goddess.card_id, Trigger::Evolve)[1].clone();
    e.core.start_effects(goddess, None, Ops::from(vec![op]), 0, "test", Default::default()).unwrap();
    e.core.resolve_event_queue().unwrap();
    e.core.stabilize().unwrap();
}

#[test]
fn two_equal_names_keep_distinct_stats_and_a_leftmost_copy_follows_the_sample() {
    let mut e = base(MONKEY, &[KNIGHT, KNIGHT]);
    strengthen(&mut e, 0, false);
    let mut actual = HashMap::new();
    for seed in 0..16 {
        let mut x = e.clone();
        x.core.rng.seed(seed);
        x.step(PLAY_OFFSET).unwrap();
        leftmost(&mut x);
        actual.insert(signature(&x, 0, 0), x);
    }
    let a = &actual[&(1, 4, 3, true, 3)];
    let b = &actual[&(2, 2, 2, false, 0)];
    assert_eq!(view(a, 1, 3).unwrap(), view(b, 1, 3).unwrap());
    assert_eq!(public_key(a, 1), public_key(b, 1));
    let mut outcomes = HashSet::new();
    let copy = rebuild(a, 1);
    for seed in 0..32 {
        let wa = sample(a, 1, seed);
        let wb = sample(b, 1, seed);
        let wc = sample(&copy, 0, seed);
        let expected = signature(&wa, 0, 0);
        for (w, pi) in [(&wa, 0), (&wb, 0), (&wc, 1)] {
            for slot in 0..2 {
                assert_eq!(signature(w, pi, slot), expected);
            }
        }
        outcomes.insert(expected);
    }
    assert_eq!(outcomes, actual.keys().copied().collect());
}

#[test]
fn a_temporary_candidate_change_expires_without_reverting_its_permanent_keyword() {
    let mut e = base(MONKEY, &[KNIGHT]);
    strengthen(&mut e, 0, true);
    e.step(PLAY_OFFSET).unwrap();
    for (env, seat) in [(&e, 1), (&rebuild(&e, 1), 0)] {
        let mut w = sample(env, seat, 7);
        assert_eq!(signature(&w, 1 - seat, 0), (1, 4, 3, true, 3));
        // The live builder always starts from the viewer's turn. Advance
        // through the end of the copier's turn on both relative seats.
        if w.core.state.active_player() == seat {
            w.step(END_TURN).unwrap();
        }
        assert_eq!(w.core.state.active_player(), 1 - seat);
        w.step(END_TURN).unwrap();
        assert_eq!(signature(&w, 1 - seat, 0), (2, 2, 2, true, 3));
        let next = sample(&w, seat, 71);
        assert_eq!(signature(&next, 1 - seat, 0), (2, 2, 2, true, 3));
    }
}

fn boost(e: &mut Env, seat: i64, count: i64) {
    e.core.spellboost_hand(seat, count).unwrap();
    e.core.stabilize().unwrap();
}

#[test]
fn inherited_spellboost_is_applied_once_before_later_opportunities() {
    let mut e = base(MONKEY, &[BOOST]);
    boost(&mut e, 1, 2);
    e.step(PLAY_OFFSET).unwrap();
    boost(&mut e, 0, 3);
    let h = &e.core.p(0).hand[0];
    assert_eq!(h.spellboost_count, 5);
    assert_eq!(h.attack(), h.definition.attack.map(|v| v + 5));
    for (env, seat) in [(&e, 1), (&rebuild(&e, 1), 0)] {
        let mut w = env.clone();
        for seed in 0..3 {
            w = sample(&w, seat, seed);
            let copy = &w.core.p(1 - seat).hand[0];
            assert_eq!(copy.spellboost_count, 5);
            assert_eq!(copy.attack(), h.attack());
            assert_eq!(copy.life(), h.life());
        }
    }
}

#[test]
fn a_private_boost_transform_advances_each_candidate_without_disclosing_the_hit() {
    let mut actual = HashMap::new();
    for seed in 0..16 {
        let mut e = base(MONKEY, &[10133310, KNIGHT]);
        e.core.pm(1).hand[0].spellboost_count = 4;
        strengthen(&mut e, 0, false);
        e.core.rng.seed(seed);
        e.step(PLAY_OFFSET).unwrap();
        boost(&mut e, 0, 3);
        boost(&mut e, 0, 2);
        let h = &e.core.p(0).hand[0];
        assert_eq!(h.spellboost_count, 0);
        assert_eq!(h.current_cost(), h.definition.cost);
        assert_eq!(h.union_burst_gauge(0), 0);
        let v = serde_json::to_value(view(&e, 0, 1).unwrap()).unwrap();
        let prior = &v["me"]["copy_constraints"][0];
        assert_eq!(prior["exact_enemy_copy"], true);
        assert!(prior.get("candidate_runtime").is_none());
        assert!(prior.get("candidates").is_none());
        assert_eq!(view(&e, 0, 1).unwrap(), view(&rebuild(&e, 0), 0, 1).unwrap());
        actual.insert(h.card_id(), e);
    }
    let (a, b) = (&actual[&90033310], &actual[&KNIGHT]);
    assert_eq!(view(a, 1, 1).unwrap(), view(b, 1, 1).unwrap());
    assert_eq!(public_key(a, 1), public_key(b, 1));
    let copy = rebuild(a, 1);
    let mut outcomes = HashSet::new();
    for seed in 0..32 {
        let w = sample(a, 1, seed);
        let id = w.core.p(0).hand[0].card_id();
        for (x, pi) in [(&w, 0), (&sample(b, 1, seed), 0), (&sample(&copy, 0, seed), 1)] {
            let h = &x.core.p(pi).hand[0];
            assert_eq!(h.card_id(), id);
            assert_eq!(h.spellboost_count, 0);
            assert_eq!(h.union_burst_gauge(0), 0);
            assert_eq!(h.current_cost(), h.definition.cost);
            assert!(h.stat_modifiers.is_empty());
        }
        outcomes.insert(id);
    }
    assert_eq!(outcomes, actual.keys().copied().collect());
}

#[test]
fn the_recipient_cannot_tell_whether_an_uncopied_spell_would_have_transformed() {
    let play = |count| {
        let mut e = base(MONKEY, &[KNIGHT, 10133310]);
        e.core.pm(1).hand[1].spellboost_count = count;
        e.core.rng.seed(1);
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.p(0).hand[0].card_id(), KNIGHT);
        boost(&mut e, 0, 2);
        e
    };
    let (x, y) = (play(4), play(0));
    assert_eq!(view(&x, 0, 1).unwrap(), view(&y, 0, 1).unwrap());
    assert_eq!(public_key(&x, 0), public_key(&y, 0));
    for seed in 0..8 {
        let (a, b) = (sample(&x, 0, seed), sample(&y, 0, seed));
        assert_eq!(view(&a, 1, 1).unwrap(), view(&b, 1, 1).unwrap());
        assert_eq!(view(&sample(&a, 1, seed), 0, 1).unwrap(), view(&sample(&b, 1, seed), 0, 1).unwrap());
    }
}

fn loflad(reverse: bool) -> Env {
    draw_group(reverse, 1)
}

fn draw_group(reverse: bool, plain: usize) -> Env {
    use swb_core::state::DeckEntry;
    let mut e = base(10514110, &[KNIGHT]);
    if reverse {
        e.core.allocate_modifier_id();
    }
    strengthen(&mut e, 0, false);
    let mut deck = vec![DeckEntry::from_hand_card(&e.core.p(1).hand[0])];
    deck.extend((0..plain).map(|_| DeckEntry::plain(bundle().card(KNIGHT).unwrap())));
    if reverse {
        deck.reverse();
    }
    e.core.pm(1).deck = deck.into();
    e.core.pm(0).hand.clear();
    let card = bundle().card(10514110).unwrap();
    let ops = bundle().operations_for(10514110, Trigger::Evolve);
    e.core.start_effects(card, None, ops.clone(), 0, "test", Default::default()).unwrap();
    e.core.resolve_event_queue().unwrap();
    e.core.stabilize().unwrap();
    e
}

#[test]
fn random_deck_copies_take_modifiers_without_replacement_or_private_order() {
    let (a, b) = (loflad(false), loflad(true));
    let pair = |e: &Env, pi| [signature(e, pi, 0), signature(e, pi, 1)];
    let mut expected = pair(&a, 0);
    expected.sort();
    assert_eq!(expected, [(1, 4, 3, false, 0), (2, 2, 2, false, 0)]);
    assert_eq!(view(&a, 1, 1).unwrap(), view(&b, 1, 1).unwrap());
    assert_eq!(public_key(&a, 1), public_key(&b, 1));
    let copy = rebuild(&a, 1);
    let mut outcomes = HashSet::new();
    for seed in 0..32 {
        let mut sampled = pair(&sample(&a, 1, seed), 0);
        assert_eq!(sampled, pair(&sample(&b, 1, seed), 0));
        assert_eq!(sampled, pair(&sample(&copy, 0, seed), 1));
        outcomes.insert(sampled);
        sampled.sort();
        assert_eq!(sampled, expected);
    }
    assert_eq!(outcomes.len(), 2);
}

#[test]
fn paying_for_one_of_two_modified_copies_leaves_the_other() {
    for slot in 0..2 {
        let mut e = loflad(false);
        let remaining = signature(&e, 0, 1 - slot);
        e.core.pm(0).mana = 2; // normal play, below Enhance 4
        e.step(PLAY_OFFSET + slot).unwrap();
        assert_eq!(signature(&e, 0, 0), remaining);
        assert!(e.core.p(0).revealed_cards.is_empty());
        for seed in 0..8 {
            assert_eq!(signature(&sample(&e, 1, seed), 0, 0), remaining);
            assert_eq!(signature(&sample(&rebuild(&e, 1), 0, seed), 1, 0), remaining);
        }
    }
}

fn discard(e: &mut Env, slot: usize) {
    let card = bundle().card(10372120).unwrap();
    let op = bundle().operations_for(card.card_id, Trigger::Fanfare)[0].clone();
    e.core.start_effects(card, None, Ops::from(vec![op]), 0, "test", Default::default()).unwrap();
    e.core.resolve_event_queue().unwrap();
    e.core.stabilize().unwrap();
    e.step(swb_core::env::CHOICE_OFFSET + slot).unwrap();
}

#[test]
fn discarding_one_name_does_not_reveal_which_price_survived() {
    let mut x = loflad(false);
    let mut y = x.clone();
    let expected = HashSet::from([signature(&x, 0, 0), signature(&x, 0, 1)]);
    discard(&mut x, 0);
    discard(&mut y, 1);
    assert_ne!(signature(&x, 0, 0), signature(&y, 0, 0));
    assert_eq!(view(&x, 1, 1).unwrap(), view(&y, 1, 1).unwrap());
    assert_eq!(public_key(&x, 1), public_key(&y, 1));
    let copy = rebuild(&x, 1);
    let mut outcomes = HashSet::new();
    for seed in 0..32 {
        let result = signature(&sample(&x, 1, seed), 0, 0);
        assert_eq!(result, signature(&sample(&y, 1, seed), 0, 0));
        assert_eq!(result, signature(&sample(&copy, 0, seed), 1, 0));
        outcomes.insert(result);
    }
    assert_eq!(outcomes, expected);
}

#[test]
fn a_later_known_price_cannot_reuse_the_same_card_for_a_discard() {
    let mut e = draw_group(false, 2);
    let slot = e.core.p(0).hand.iter().position(|h| h.current_cost() == 2).unwrap();
    discard(&mut e, slot);
    let remaining = e.core.p(0).hand.iter().position(|h| h.current_cost() == 1).unwrap();
    e.core.pm(0).mana = 2;
    e.step(PLAY_OFFSET + remaining).unwrap();
    assert_eq!(signature(&e, 0, 0), (2, 2, 2, false, 0));
    let mut bad = view(&e, 1, 5).unwrap();
    assert_eq!(bad.opp.copy_constraints[0].candidate_exits.len(), 2);
    bad.opp.copy_constraints[0].candidate_exits = vec![vec![2], vec![2]];
    assert!(build(&bad).is_err());
    bad.opp.copy_constraints[0].candidate_exits = vec![vec![2, 5]];
    assert!(build(&bad).is_err());
    assert!(view(&e, 0, 5).unwrap().me.copy_constraints[0].candidate_exits.is_empty());
    for (w, seat) in [(&e, 1), (&rebuild(&e, 1), 0)] {
        for seed in 0..32 {
            assert_eq!(signature(&sample(w, seat, seed), 1 - seat, 0), (2, 2, 2, false, 0));
        }
    }
}

#[test]
fn a_hidden_surcharge_does_not_identify_the_played_candidate() {
    let mut e = loflad(false);
    let card = bundle().card(10333310).unwrap();
    let op = bundle().operations_for(card.card_id, Trigger::Play)[0].clone();
    let cheap = e.core.p(0).hand.iter().position(|h| h.current_cost() == 1).unwrap();
    e.core.start_effects(card, None, Ops::from(vec![op]), 0, "test", Default::default()).unwrap();
    e.core.resolve_event_queue().unwrap();
    e.core.stabilize().unwrap();
    e.step(swb_core::env::CHOICE_OFFSET + cheap).unwrap();
    assert!(e.core.p(0).hand.iter().all(|h| h.current_cost() == 2));
    e.core.pm(0).mana = 2;
    e.step(PLAY_OFFSET + cheap).unwrap();
    for (w, seat) in [(&e, 1), (&rebuild(&e, 1), 0)] {
        let atks: HashSet<_> = (0..32).map(|seed| signature(&sample(w, seat, seed), 1 - seat, 0).1).collect();
        assert_eq!(atks, HashSet::from([2, 4]));
    }
}

#[test]
fn a_follower_only_surcharge_applies_to_each_possible_copy() {
    let mut actual = HashMap::new();
    let mut e = base(MONKEY, &[KNIGHT, 10133310]);
    strengthen(&mut e, 0, false);
    let card = bundle().card(90034310).unwrap();
    let op = bundle().operations_for(card.card_id, Trigger::Play)[0].clone();
    for seed in 0..16 {
        let mut x = e.clone();
        x.core.rng.seed(seed);
        x.step(PLAY_OFFSET).unwrap();
        x.core.start_effects(card, None, Ops::from(vec![op.clone()]), 0, "test", Default::default()).unwrap();
        x.core.resolve_event_queue().unwrap();
        x.core.stabilize().unwrap();
        actual.insert(x.core.p(0).hand[0].card_id(), x);
    }
    let (x, y) = (&actual[&KNIGHT], &actual[&10133310]);
    assert_eq!(view(x, 1, 1).unwrap(), view(y, 1, 1).unwrap());
    assert_eq!(signature(x, 0, 0).0, 2);
    assert_eq!(y.core.p(0).hand[0].current_cost(), bundle().card(10133310).unwrap().cost);
    for seed in 0..24 {
        for (w, seat) in [(x, 1), (y, 1), (&rebuild(x, 1), 0)] {
            let g = sample(w, seat, seed);
            let h = &g.core.p(1 - seat).hand[0];
            assert_eq!(h.current_cost(), actual[&h.card_id()].core.p(0).hand[0].current_cost());
        }
    }
}

#[test]
fn the_source_owners_follower_buff_is_a_known_opportunity_even_if_the_actual_copy_was_a_spell() {
    let mut actual = HashMap::new();
    let e = base(MONKEY, &[KNIGHT, 10133310]);
    let card = bundle().card(10474110).unwrap();
    let op = bundle()
        .operations_for(card.card_id, Trigger::Fanfare)
        .iter()
        .find(|op| op.target == swb_core::types::TargetKind::AllEnemyHand)
        .unwrap();
    for seed in 0..16 {
        let mut x = e.clone();
        x.core.rng.seed(seed);
        x.step(PLAY_OFFSET).unwrap();
        x.core.start_effects(card, None, Ops::from(vec![op.clone()]), 1, "test", Default::default()).unwrap();
        x.core.resolve_event_queue().unwrap();
        x.core.stabilize().unwrap();
        actual.insert(x.core.p(0).hand[0].card_id(), x);
    }
    let (x, y) = (&actual[&KNIGHT], &actual[&10133310]);
    assert_eq!(view(x, 1, 1).unwrap(), view(y, 1, 1).unwrap());
    assert_eq!(signature(x, 0, 0).1, 3);
    let mut saw_follower = false;
    for seed in 0..24 {
        for (w, seat) in [(x, 1), (y, 1), (&rebuild(y, 1), 0)] {
            let g = sample(w, seat, seed);
            let h = &g.core.p(1 - seat).hand[0];
            if h.card_id() == KNIGHT {
                saw_follower = true;
                assert_eq!(h.attack(), Some(3));
            } else {
                assert_eq!(h.card_id(), 10133310);
                assert!(h.stat_modifiers.is_empty());
            }
        }
    }
    assert!(saw_follower);
}
fn invaded(slot: usize) -> Env {
    use swb_core::state::DeckEntry;
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut e = build(
        &serde_json::from_value(json!({
            "turn":15,"first":0,
            "me":{"class_id":7,"pp":8,"max_pp":8,"turns_started":8,"hand":[KNIGHT,KNIGHT],
                "board":[{"kind":"amulet","card":10602210}],"deck":[KNIGHT,KNIGHT]},
            "opp":{"class_id":3,"turns_started":7,"hand":[BOOST],"deck_count":1}
        }))
        .unwrap(),
    )
    .unwrap();
    boost(&mut e, 1, 2);
    e.core.pm(1).deck = vec![DeckEntry::from_hand_card(&e.core.p(1).hand[0])].into();
    e.step(swb_core::env::EVOLVE_OFFSET).unwrap();
    e.step(swb_core::env::CHOICE_OFFSET + slot).unwrap();
    assert_eq!(e.core.p(0).hand[slot].card_id(), BOOST);
    assert_eq!(e.core.p(0).hand[slot].spellboost_count, 2);
    e
}

#[test]
fn a_deck_copy_with_a_private_hand_target_keeps_its_boosts_without_revealing_its_position() {
    let (mut a, mut b) = (invaded(0), invaded(1));
    for count in [2, 5] {
        if count == 5 {
            boost(&mut a, 0, 3);
            boost(&mut b, 0, 3);
        }
        assert_eq!(view(&a, 1, 1).unwrap(), view(&b, 1, 1).unwrap());
        assert_eq!(public_key(&a, 1), public_key(&b, 1));
        let copy = rebuild(&a, 1);
        let mut slots = HashSet::new();
        for seed in 0..32 {
            for (w, seat) in [(&a, 1), (&b, 1), (&copy, 0)] {
                let env = determinize(
                    w,
                    seat,
                    &Belief::Pool(HashMap::from([(7, vec![bundle().card(KNIGHT).unwrap(); 40])])),
                    &mut Rng::new(seed),
                )
                .unwrap();
                let hand = &env.core.p(1 - seat).hand;
                let slot = hand
                    .iter()
                    .position(|h| h.card_id() == BOOST)
                    .unwrap_or_else(|| panic!("lost copy at count={count}, seed={seed}, seat={seat}"));
                slots.insert(slot);
                let h = &hand[slot];
                assert_eq!(h.spellboost_count, count);
                assert_eq!(h.attack(), h.definition.attack.map(|v| v + count));
                assert_eq!(hand[1 - slot].card_id(), KNIGHT);
            }
        }
        assert_eq!(slots.len(), 2);
    }
}
fn check_possible(e: &Env, seat: i64, check: impl Fn(&swb_core::state::HandCard)) {
    check(&e.core.p(1 - seat).hand[0]);
    for (game, viewer) in [(e, seat), (&rebuild(e, seat), 0)] {
        let mut world = game.clone();
        for seed in 0..4 {
            world = sample(&world, viewer, seed);
            check(&world.core.p(1 - viewer).hand[0]);
        }
    }
}

#[test]
fn copied_hand_discount_uses_the_same_health_before_an_end_heal() {
    let mut e = base(MONKEY, &[10954120]);
    e.step(PLAY_OFFSET).unwrap();
    e.core
        .summon_follower_to_board(0, bundle().card(10153110).unwrap(), "test", swb_core::state::CardOrigin::Generated)
        .unwrap();
    e.core.pm(0).health = 11;
    e.step(END_TURN).unwrap();
    assert_eq!(e.core.p(0).health, 13);
    check_possible(&e, 1, |h| {
        assert_eq!(h.card_id(), 10954120);
        assert_eq!(h.current_cost(), 7);
    });
}

#[test]
fn the_copied_killing_blow_receives_the_owners_end_discount() {
    for (id, hp, combo, amount) in
        [(90014320, 20, 0, 1), (10954120, 12, 0, 1), (10954120, 13, 0, 0), (10913310, 19, 2, 1), (10913310, 19, 1, 0)]
    {
        let mut e = base(MONKEY, &[id]);
        e.core.pm(0).cards_played_this_turn = combo;
        e.core.pm(0).health = hp;
        e.step(PLAY_OFFSET).unwrap();
        e.step(END_TURN).unwrap();
        check_possible(&e, 1, |h| {
            assert_eq!(h.card_id(), id);
            assert_eq!(h.current_cost(), h.definition.cost - amount, "id={id}, hp={hp}, combo={combo}");
        });
    }
}

#[test]
fn a_copied_hand_listener_observes_the_next_card_but_not_the_earlier_play() {
    let mut e = base(MONKEY, &[10914120]);
    e.core.append_hand_card(
        0,
        swb_core::state::DeckEntry::plain(bundle().card(10001120).unwrap()),
        swb_core::state::CardOrigin::Generated,
        None,
    );
    e.core.pm(0).hand[1].public_known = true;
    e.step(PLAY_OFFSET).unwrap();
    assert_eq!(e.core.p(0).hand[1].current_cost(), 9);
    e.step(PLAY_OFFSET).unwrap();
    assert_eq!(view(&e, 1, 1).unwrap().opp.copy_constraints.len(), 1);
    check_possible(&e, 1, |h| assert_eq!(h.current_cost(), 8));
    e.step(END_TURN).unwrap();
    check_possible(&e, 1, |h| assert_eq!(h.current_cost(), 9));
}

#[test]
fn a_copied_opponent_super_evolution_listener_grants_storm_in_a_sample() {
    let mut e = base(MONKEY, &[10303110]);
    e.step(PLAY_OFFSET).unwrap();
    e.step(END_TURN).unwrap();
    let unit = e
        .core
        .summon_follower_to_board(1, bundle().card(KNIGHT).unwrap(), "test", swb_core::state::CardOrigin::Generated)
        .unwrap();
    e.core.pm(1).super_evolution_points = 1;
    e.core.apply(&swb_core::state::Command::SuperEvolve { player_index: 1, unit_id: unit }).unwrap();
    e.core.stabilize().unwrap();
    check_possible(&e, 1, |h| assert_ne!(h.effective_rt() & Rt::Storm.bit(), 0));
}

#[test]
fn the_copied_flowers_discount_applies_to_each_kind_of_evolution_once() {
    for paid in [false, true] {
        for sup in [false, true] {
            let mut e = base(MONKEY, &[10612310]);
            e.step(PLAY_OFFSET).unwrap();
            check_possible(&e, 1, |h| assert_eq!(h.current_cost(), 5));
            let unit = e
                .core
                .summon_follower_to_board(0, bundle().card(KNIGHT).unwrap(), "test", swb_core::state::CardOrigin::Generated)
                .unwrap();
            if paid {
                e.core.pm(0).super_evolution_points = 1;
                e.core.pm(0).evolution_points = 1;
                let offset = if sup { swb_core::env::SUPER_EVOLVE_OFFSET } else { swb_core::env::EVOLVE_OFFSET };
                e.step(offset + 1).unwrap();
            } else {
                assert!(e.core.apply_evolution_state(unit, 0, sup, "effect", false).unwrap());
                e.core.resolve_event_queue().unwrap();
                e.core.stabilize().unwrap();
            }
            check_possible(&e, 1, |h| assert_eq!(h.current_cost(), 4, "paid={paid} super={sup}"));
        }
    }
}

#[test]
fn a_set_cost_on_super_evolution_overrides_the_copies_earlier_discount() {
    let mut e = base(10802310, &[10212120]);
    strengthen(&mut e, 0, false);
    e.step(PLAY_OFFSET).unwrap();
    assert_eq!(e.core.p(0).hand[0].current_cost(), 0);
    let unit = e
        .core
        .summon_follower_to_board(0, bundle().card(KNIGHT).unwrap(), "test", swb_core::state::CardOrigin::Generated)
        .unwrap();
    e.core.pm(0).super_evolution_points = 1;
    e.core.apply(&swb_core::state::Command::SuperEvolve { player_index: 0, unit_id: unit }).unwrap();
    e.core.stabilize().unwrap();
    check_possible(&e, 1, |h| assert_eq!(h.current_cost(), 1));
}

#[test]
fn an_evidence_amulet_swaps_only_the_detective_candidate_and_does_not_reveal_it() {
    let mut actual = HashMap::new();
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let base = build(
        &serde_json::from_value(json!({
            "first":0,"turn":15,
            "me":{"class_id":2,"pp":8,"max_pp":8,"turns_started":8,"hand":[MONKEY],
                "board":[{"kind":"amulet","card":90001210}],"deck":[KNIGHT,KNIGHT]},
            "opp":{"class_id":2,"turns_started":7,"hand":[11024110,KNIGHT],"deck_count":8}
        }))
        .unwrap(),
    )
    .unwrap();
    for seed in 0..16 {
        let mut e = base.clone();
        e.core.rng.seed(seed);
        e.step(PLAY_OFFSET).unwrap();
        e.step(swb_core::env::EVOLVE_OFFSET).unwrap();
        actual.insert(e.core.p(0).hand[0].card_id(), e);
    }
    let (x, y) = (&actual[&KNIGHT], &actual[&11024110]);
    assert_eq!(view(x, 1, 4).unwrap(), view(y, 1, 4).unwrap());
    assert_eq!(public_key(x, 1), public_key(y, 1));
    assert_eq!((signature(y, 0, 0).1, signature(y, 0, 0).2), (7, 5));
    let mut saw = false;
    for seed in 0..32 {
        let a = sample(x, 1, seed);
        let id = a.core.p(0).hand[0].card_id();
        saw |= id == 11024110;
        let expected = signature(&actual[&id], 0, 0);
        assert_eq!(signature(&a, 0, 0), expected);
        assert_eq!(signature(&sample(y, 1, seed), 0, 0), expected);
        assert_eq!(signature(&sample(&rebuild(x, 1), 0, seed), 1, 0), expected);
    }
    assert!(saw);
}
/// Differential canary. Inject a public event, let the ordinary hand
/// listener run, then ask whether a forced candidate has the same state.
/// These synthetic event fixtures do not test the timing of emission.
#[test]
fn every_public_hand_listener_can_be_reconstructed_from_a_forced_copy() {
    use swb_core::state::GameEvent;
    use swb_core::types::{EventScope, EventType as E, ListenerZone};
    use swb_core::val::Val;
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut hits = HashSet::new();
    let face = |h: &swb_core::state::HandCard| {
        (h.card_id(), h.current_cost(), h.attack(), h.life(), h.effective_rt(), h.union_burst_gauge(0))
    };
    for card in bundle().cards.iter() {
        for rule in bundle().listeners_for(card.card_id) {
            if rule.zone != ListenerZone::Hand || matches!(rule.event, E::CardDrawn | E::CardFused | E::Spellboosted) {
                continue;
            }
            let mut hit = false;
            let mut e = base(MONKEY, &[card.card_id]);
            e.step(PLAY_OFFSET).unwrap();
            e.core.pm(0).cards_played_this_turn = 3;
            e.core.pm(0).health = 12;
            let before = face(&e.core.p(0).hand[0]);
            for source in [MONKEY, 10631110, 10002120, 90001210] {
                let player = i64::from(rule.event_scope == EventScope::OpponentEvent);
                let mut x = e.clone();
                let mut event = GameEvent::new(rule.event, player);
                event.source_id = Some(10005);
                event.metadata = swb_core::dict! {
                    "source"=>Val::Card(bundle().card(source).unwrap()),
                    "card_id"=>source,"cards_played_this_turn"=>3i64,
                };
                // Only exercise the listener stage. A bare summon or play
                // signal cannot create a valid battlefield history.
                let held = &x.core.p(0).hand[0];
                event.copy_slots.push((0, held.entity_id, held.form));
                x.core.dispatch_card_listeners(&event).unwrap();
                x.core.resolve_event_queue().unwrap();
                x.core.stabilize().unwrap();
                let got = face(&x.core.p(0).hand[0]);
                hit |= got != before;
                check_possible(&x, 1, |h| {
                    assert_eq!(face(h), got, "listener={} event={:?} source={source}", card.card_id, rule.event)
                });
            }
            assert!(hit, "no positive case for {} {:?}", card.card_id, rule.event);
            hits.insert(card.card_id);
        }
    }
    assert!(hits.len() >= 23, "only covered {} hand listeners", hits.len());
}
fn with_grant(other: i64, slot: usize) -> Env {
    let mut e = base(MONKEY, &[10001120, other]);
    e.core.rng.seed(1);
    e.core.append_hand_card(
        0,
        swb_core::state::DeckEntry::plain(bundle().card(10001120).unwrap()),
        swb_core::state::CardOrigin::Generated,
        None,
    );
    e.core.pm(0).hand[1].public_known = true;
    e.step(PLAY_OFFSET).unwrap();
    assert_eq!(e.core.p(0).hand[1].card_id(), 10001120);
    e.step(PLAY_OFFSET + slot).unwrap();
    e
}

#[test]
fn a_known_grant_and_an_unplaced_copy_leave_the_same_possible_names_in_either_order() {
    let (a, b) = (with_grant(10914120, 0), with_grant(10914120, 1));
    assert_eq!(view(&a, 1, 8).unwrap(), view(&b, 1, 8).unwrap());
    assert_eq!(public_key(&a, 1), public_key(&b, 1));
    assert_eq!(view(&a, 1, 8).unwrap().opp.copy_constraints.len(), 1);
    let mut seen = HashSet::new();
    for seed in 0..32 {
        let x = sample(&a, 1, seed);
        let hand = &x.core.p(0).hand;
        let name = hand[0].card_id();
        seen.insert(name);
        assert_eq!(name, sample(&b, 1, seed).core.p(0).hand[0].card_id());
        if name == 10914120 {
            assert_eq!(hand[0].current_cost(), 8);
        }
    }
    assert_eq!(seen, HashSet::from([10001120, 10914120]));
    let c = with_grant(10303110, 0);
    assert_eq!(view(&a, 0, 8).unwrap(), view(&c, 0, 8).unwrap());
    assert_eq!(public_key(&a, 0), public_key(&c, 0));
    assert_eq!(view(&sample(&a, 0, 21), 1, 5).unwrap(), view(&sample(&c, 0, 21), 1, 5).unwrap());
}
