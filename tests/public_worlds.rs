#![cfg(feature = "search")]

//! Hidden identities and draw order must not select a different public world.
use std::collections::HashMap;
use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::engine::{Engine, GameConfig};
use swb_core::env::Env;
use swb_core::obs::{encode_v3, OBS_V3_SIZE};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE};
use swb_core::search::determinize::{determinize, revealed, ArchEntry, ArchPosterior, Belief};
use swb_core::search::hash::public_key;
use swb_core::search::live::{build, view};
use swb_core::search::rng::Rng;
use swb_core::state::{CardOrigin, Command, DeckEntry};
use swb_core::types::{Ops, Trigger};

const A: i64 = 10031110;
const B: i64 = 10032120;
const FOOL: i64 = 10534110;

fn card(cid: i64) -> Card {
    bundle().card(cid).unwrap()
}

fn game(cid: i64) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let first = vec![card(cid); 40];
    let second = vec![card(10002120); 40];
    let mut env = Env::new(first.clone(), 3, second.clone(), 1, 77);
    env.core = Engine::new(first, second, 3, 1, 77, cfg);
    env.core.reset(Some(77)).unwrap();
    env
}

fn observations(env: &mut Env, viewer: i64) -> (Vec<u8>, Vec<u8>) {
    let mut v3 = vec![0; OBS_V3_SIZE];
    let mut v4 = vec![0; OBS_V4_SIZE];
    encode_v3(&env.core, viewer, &mut v3).unwrap();
    encode_v4(env, viewer, &mut v4).unwrap();
    (v3, v4)
}

fn private_copy(cid: i64) -> Env {
    let mut e = game(cid);
    e.core.pm(0).mana = 3;
    let h = &mut e.core.pm(0).hand[0];
    h.origin = CardOrigin::Generated;
    h.source_origin = Some(CardOrigin::Deck);
    h.public_known = false;
    e
}

fn destroy_first(e: &mut Env) {
    let eid = e.core.p(0).board[0].entity_id();
    e.core.attempt_effect_destroy_unit(eid, 1, None, None).unwrap();
    e.core.stabilize().unwrap();
}

#[test]
fn copying_an_enemy_hand_card_does_not_reveal_the_card_before_a_private_transform() {
    let mut deck = game(10912120); // 温泉度假猴 copies the only opposing card.
    let mut token = deck.clone();
    for (env, cid, origin) in [(&mut deck, 10002120, CardOrigin::Deck), (&mut token, 90011110, CardOrigin::Token)] {
        let p = env.core.pm(1);
        p.hand.truncate(1);
        p.hand[0].definition = card(cid);
        p.hand[0].origin = origin;
        env.core.transform_hand_card(1, 0, card(10001110), false);
        env.core.pm(0).max_mana = 5;
        env.core.pm(0).mana = 5;
        env.core.play_card(0, "normal").unwrap();
        env.core.stabilize().unwrap();
        assert_eq!(env.core.p(0).hand.last().unwrap().card_id(), 10001110);
    }
    let hands = [view(&deck, 0, 0).unwrap().me.hand_info, view(&token, 0, 0).unwrap().me.hand_info];
    for env in [&mut deck, &mut token] {
        let slot = env.core.p(0).hand.len() - 1;
        env.core.play_card(slot as i64, "normal").unwrap();
        let eid = env.core.p(0).board[1].entity_id();
        env.core.attempt_effect_destroy_unit(eid, 1, None, None).unwrap();
        env.core.stabilize().unwrap();
    }
    assert!(observations(&mut deck, 0) == observations(&mut token, 0));
    assert_eq!(view(&deck, 0, 0).unwrap().me.destroyed, view(&token, 0, 0).unwrap().me.destroyed);
    assert_eq!(hands[0], hands[1]);
}

#[test]
fn a_reanimated_token_does_not_become_a_direct_grant_in_a_destroyed_record() {
    let mut e = game(A);
    e.core
        .summon_follower_to_board(
            0,
            card(90071130),
            "reanimate",
            swb_core::engine::FollowerEntry {
                source_origin: Some(CardOrigin::Token),
                ..swb_core::engine::FollowerEntry::from(CardOrigin::Reanimated)
            },
        )
        .unwrap();
    destroy_first(&mut e);
    let snapshot = view(&e, 1, 0).unwrap();
    let restored = build(&snapshot).unwrap();
    let prior = Belief::Pool(Default::default());
    for (env, viewer) in [(&e, 1), (&restored, 0)] {
        let world = determinize(env, viewer, &prior, &mut Rng::new(8)).unwrap();
        let d = &view(&world, 1 - viewer, 0).unwrap().me.destroyed[0];
        assert_eq!(d.origin, Some(CardOrigin::Reanimated));
        assert!(d.derived && d.token && !d.from_token);
    }
}

#[test]
fn resummoning_a_destroyed_token_after_sampling_keeps_the_public_token_origin() {
    let mut e = game(A);
    e.core.record_destroyed_amulet(
        0,
        card(90001210),
        swb_core::state::DeathCause::EffectDestroy,
        true,
        true,
        CardOrigin::Token,
        None,
        None,
        None,
    );
    let rebuilt = build(&view(&e, 1, 9).unwrap()).unwrap();
    let prior = Belief::Pool(Default::default());
    for (env, viewer) in [(&e, 1), (&rebuilt, 0)] {
        let mut world = determinize(env, viewer, &prior, &mut Rng::new(3)).unwrap();
        let owner = 1 - viewer;
        let ops = bundle().operations_for(10162130, Trigger::LastWords);
        world.core.start_effects(card(10162130), None, ops.clone(), owner, "test", Default::default()).unwrap();
        world.core.resolve_event_queue().unwrap();
        world.core.stabilize().unwrap();
        assert_eq!(world.core.p(owner).board[0].definition().card_id, 90001210);
        assert_eq!(world.core.p(owner).board[0].source_origin(), Some(CardOrigin::Token));
        assert!(view(&world, owner, 0).unwrap().me.destroyed[0].from_token);
    }
}

#[test]
fn copying_a_banished_enemy_cannot_import_its_hidden_token_ancestry() {
    let mut env = game(11064120);
    env.core.summon_follower_to_board(0, card(11064120), "play", CardOrigin::Deck).unwrap();
    let id = env
        .core
        .summon_follower_to_board(
            1,
            card(10532110),
            "play",
            swb_core::engine::FollowerEntry {
                source_origin: Some(CardOrigin::Token),
                ..swb_core::engine::FollowerEntry::from(CardOrigin::Transformed)
            },
        )
        .unwrap();
    let mut rebuilt = build(&view(&env, 0, 0).unwrap()).unwrap();
    for e in [&mut env, &mut rebuilt] {
        let target = e.core.p(1).board[0].entity_id();
        e.core.banish_board_entity(target, 1, None).unwrap();
        e.core.resolve_event_queue().unwrap();
        e.core.stabilize().unwrap();
        assert_eq!(e.core.p(0).board.len(), 2);
        assert_eq!(e.core.p(0).board[1].definition().card_id, 10532110);
    }
    assert!(env.core.try_find_board_entity(id).is_none());
    assert_eq!(view(&env, 0, 0).unwrap().me.board, view(&rebuilt, 0, 0).unwrap().me.board);
    for e in [&mut env, &mut rebuilt] {
        let copy = e.core.p(0).board[1].entity_id();
        e.core.attempt_effect_destroy_unit(copy, 1, None, None).unwrap();
        e.core.stabilize().unwrap();
        assert!(!view(e, 0, 0).unwrap().me.destroyed[0].token);
    }
}

#[test]
fn perspective_switch_cannot_recover_the_uncopied_enemy_hand() {
    let play = |other| {
        let mut e = game(10912120);
        let p = e.core.pm(1);
        p.hand.truncate(2);
        for (h, cid) in p.hand.iter_mut().zip([10001110, other]) {
            *h = Engine::make_hand_card(card(cid), h.entity_id, CardOrigin::Deck, None, &[]);
        }
        e.core.pm(0).mana = 5;
        e.core.rng.seed(1);
        e.core.play_card(0, "normal").unwrap();
        e.core.stabilize().unwrap();
        assert_eq!(e.core.p(0).hand.last().unwrap().card_id(), 10001110);
        e
    };
    let (x, y) = (play(A), play(B));
    assert_eq!(view(&x, 0, 1).unwrap(), view(&y, 0, 1).unwrap());
    let belief = Belief::Pool(HashMap::from([(1, vec![card(10001110); 40]), (3, vec![card(FOOL); 40])]));
    let (a, b) =
        (determinize(&x, 0, &belief, &mut Rng::new(13)).unwrap(), determinize(&y, 0, &belief, &mut Rng::new(13)).unwrap());
    assert_eq!(view(&a, 1, 1).unwrap(), view(&b, 1, 1).unwrap());
    for seed in 0..32 {
        let sample =
            |e: &Env| determinize(e, 1, &belief, &mut Rng::new(seed)).unwrap().core.p(0).hand.last().unwrap().card_id();
        assert_eq!(sample(&a), sample(&b), "nested sample {seed}");
        // The actual source owner is entitled to its original candidates.
        assert!([10001110, A].contains(&sample(&x)));
        assert!([10001110, B].contains(&sample(&y)));
    }
}

fn copy_leftmost(env: &mut Env) {
    let op = bundle().operations_for(10502110, Trigger::Evolve)[1].clone();
    env.core.start_effects(card(10502110), None, Ops::from(vec![op]), 0, "test", Default::default()).unwrap();
    env.core.resolve_event_queue().unwrap();
    env.core.stabilize().unwrap();
}

fn sample_hand(env: &Env, seed: u64) -> Vec<i64> {
    let belief = Belief::Pool(HashMap::from([(3, vec![card(A); 40])]));
    determinize(env, 1, &belief, &mut Rng::new(seed)).unwrap().core.p(0).hand.iter().map(|h| h.card_id()).collect()
}

fn loflad(ids: &[i64]) -> Env {
    let mut e = game(10514110);
    e.core.pm(1).deck = ids.iter().map(|&id| DeckEntry::plain(card(id))).collect();
    let ops = bundle().operations_for(10514110, Trigger::Evolve);
    e.core.start_effects(card(10514110), None, ops.clone(), 0, "test", Default::default()).unwrap();
    e.core.resolve_event_queue().unwrap();
    e.core.stabilize().unwrap();
    assert_eq!(e.core.p(0).hand.len(), ids.len().min(6));
    e
}

#[test]
fn random_deck_copies_sample_physical_cards_without_replacement() {
    for mut ids in [[A, B, FOOL, 10002120, 10001110, 10514110], [A, A, B, B, B, FOOL]] {
        let e = loflad(&ids);
        ids.reverse();
        let reversed = loflad(&ids);
        ids.sort();
        let mut orders = std::collections::HashSet::new();
        for seed in 0..32 {
            let mut drawn = sample_hand(&e, seed);
            assert_eq!(drawn, sample_hand(&reversed, seed), "hidden deck permutation");
            orders.insert(drawn.clone());
            drawn.sort();
            assert_eq!(drawn, ids, "seed {seed}");
        }
        assert!(orders.len() > 1, "must randomize the selection order");
    }
}

#[test]
fn loflad_super_evolution_discounts_every_sample_without_revealing_the_draw() {
    use swb_core::env::{EVOLVE_OFFSET, PLAY_OFFSET, SUPER_EVOLVE_OFFSET};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(serde_json::json!({
        "turn":17, "first":0,
        "me":{"class_id":1,"turns_started":9,"pp":9,"max_pp":9,"evo":1,"super_evo":1,"hand":[10514110],
              "deck":[10011130,10011130]},
        "opp":{"class_id":3,"deck_count":8}
    }))
    .unwrap();
    let prior = Belief::Pool(Default::default());
    for (action, discount) in [(EVOLVE_OFFSET, 0), (SUPER_EVOLVE_OFFSET, 1)] {
        let mut e = build(&spec).unwrap();
        e.core.pm(1).deck = [A, B, FOOL, A, B, FOOL, 10002120, 10001110].map(|i| DeckEntry::plain(card(i))).to_vec().into();
        e.step(PLAY_OFFSET).unwrap();
        e.step(action).unwrap();
        let check = |g: &Env, owner| {
            assert_eq!(g.core.p(owner).hand.len(), 6);
            for h in &g.core.p(owner).hand {
                assert!(!h.public_known);
                assert_eq!(h.current_cost(), (h.definition.cost - discount).max(0), "{} in action {action}", h.card_id());
            }
        };
        check(&e, 0);
        let public = view(&e, 1, 0).unwrap();
        assert!(public.opp.hand.is_empty() && public.opp.known_hand.is_empty());
        let rebuilt = build(&public).unwrap();
        for seed in 0..8 {
            check(&determinize(&e, 1, &prior, &mut Rng::new(seed)).unwrap(), 0);
            check(&determinize(&rebuilt, 0, &prior, &mut Rng::new(seed)).unwrap(), 1);
        }
    }
}

#[test]
fn playing_a_card_from_loflads_six_copies_preserves_the_other_five() {
    use swb_core::env::{PLAY_OFFSET, SUPER_EVOLVE_OFFSET};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(serde_json::json!({
        "turn":17,"first":0,
        "me":{"class_id":1,"turns_started":9,"pp":9,"max_pp":9,"super_evo":1,"hand":[10514110],"deck":[10011130]},
        "opp":{"class_id":3,"deck_count":6}
    }))
    .unwrap();
    for second in [A, 10002120] {
        let mut env = build(&spec).unwrap();
        let ids = [10002120, B, FOOL, second, 10001110, 10032310];
        env.core.pm(1).deck = ids.map(|id| DeckEntry::plain(card(id))).to_vec().into();
        env.step(PLAY_OFFSET).unwrap();
        env.step(SUPER_EVOLVE_OFFSET).unwrap();
        let candidate_slots =
            env.core.p(0).hand.iter().enumerate().filter_map(|(i, h)| (h.card_id() == 10002120).then_some(i));
        let mut expected = ids[1..].to_vec();
        expected.sort_unstable();
        let mut reference = None;
        for slot in candidate_slots {
            let mut e = env.clone();
            e.step(PLAY_OFFSET + slot).unwrap();
            let visible = view(&e, 1, 4).unwrap();
            assert_eq!(visible.opp.copy_constraints.len(), 5);
            assert!(!visible.opp.revealed.contains(&10002120), "a guaranteed copy is not a deck reveal");
            if let Some(prev) = &reference {
                assert_eq!(&visible, prev, "which copy was played is private");
            }
            let rebuilt = build(&visible).unwrap();
            reference = Some(visible);
            let pool = Belief::Pool(HashMap::from([(1, vec![card(10011130); 40])]));
            for (input, seat) in [(&e, 1), (&rebuilt, 0)] {
                for seed in 0..16 {
                    let world = determinize(input, seat, &pool, &mut Rng::new(seed)).unwrap();
                    let p = world.core.p(1 - seat);
                    let mut got = p.hand.iter().map(|h| h.card_id()).collect::<Vec<_>>();
                    got.sort_unstable();
                    assert_eq!(got, expected, "seat {seat}, seed {seed}");
                    for h in &p.hand {
                        assert_eq!(h.current_cost(), (h.definition.cost - 1).max(0));
                    }
                }
            }
        }
        assert!(reference.is_some());
    }
}

#[test]
fn discounts_on_face_down_draws_survive_sampling_without_fixing_their_names() {
    use swb_core::env::{CHOICE_OFFSET, PLAY_OFFSET};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let prior = Belief::Pool(HashMap::from([(3, vec![card(B); 40])]));
    for (cid, turns, choice, discount) in [(10504110, 8, 1, 8), (10853310, 8, 0, 1), (10853310, 3, 0, 0)] {
        let mut e = game(A);
        let p = e.core.pm(0);
        p.turns_started = turns;
        p.mana = turns;
        p.max_mana = turns;
        p.hand[0] = Engine::make_hand_card(card(cid), p.hand[0].entity_id, CardOrigin::Deck, None, &[]);
        e.step(PLAY_OFFSET).unwrap();
        e.step(CHOICE_OFFSET + choice).unwrap();
        let before = e.core.p(0);
        assert!(before.hand.len() >= 2);
        for h in before.hand.iter().rev().take(2) {
            assert_eq!(h.current_cost(), (h.definition.cost - discount).max(0), "actual {cid}");
        }
        let spec = view(&e, 1, 0).unwrap();
        assert!(spec.opp.hand.is_empty() && spec.opp.known_hand.is_empty());
        let restored = build(&spec).unwrap();
        for (input, who) in [(&e, 1), (&restored, 0)] {
            let mut world = determinize(input, who, &prior, &mut Rng::new(9)).unwrap();
            assert_eq!(view(&world, who, 0).unwrap().opp, spec.opp);
            for (i, h) in world.core.p(1 - who).hand.iter().rev().enumerate() {
                assert_eq!(h.card_id(), B);
                let expected = if i < 2 { (card(B).cost - discount).max(0) } else { card(B).cost };
                assert_eq!(h.current_cost(), expected, "{cid} at {turns} turns, from right {i}");
            }
            if cid == 10504110 {
                // With exactly two PP left, a ten-cost follower is playable
                // only if the public discount has survived the search.
                world
                    .core
                    .state
                    .set_scenario_order(world.core.state.first_player(), 1 - who, world.core.state.turn())
                    .unwrap();
                world.core.pm(1 - who).mana = 2;
                assert!(world.action_mask().unwrap()[PLAY_OFFSET]);
                assert!(world.action_mask().unwrap()[PLAY_OFFSET + 1]);
                world.step(PLAY_OFFSET).unwrap();
                assert_eq!(world.core.p(1 - who).mana, 0);
                assert_eq!(world.core.p(1 - who).hand[0].current_cost(), 2);
                let again = determinize(&world, who, &prior, &mut Rng::new(12)).unwrap();
                assert_eq!(again.core.p(1 - who).hand[0].current_cost(), 2);
            }
        }
    }
}

#[test]
fn goddess_clones_keep_the_sampled_identity_of_each_leftmost_card() {
    let mut e = loflad(&[A, B, FOOL, 10002120, 10001110, 10514110]);
    copy_leftmost(&mut e);
    for seed in 0..32 {
        let h = sample_hand(&e, seed);
        assert_eq!(h[..3], h[6..], "seed {seed}");
    }
}

#[test]
fn own_reload_keeps_public_copy_candidates_and_their_cost_evidence() {
    use swb_core::env::PLAY_OFFSET;
    let mut env = game(10001110);
    let p = env.core.pm(0);
    p.max_mana = 5;
    p.mana = 5;
    p.hand[0] = Engine::make_hand_card(card(10803110), p.hand[0].entity_id, CardOrigin::Deck, None, &[]);
    env.core.summon_follower_to_board(0, card(10002120), "effect_summon", CardOrigin::Deck).unwrap();
    destroy_first(&mut env);
    env.step(PLAY_OFFSET).unwrap();
    let freeze = bundle().operations_for(90044310, Trigger::Play)[0].choose_one_options[1].operations.clone();
    env.core.start_effects(card(90044310), None, freeze, 1, "test", Default::default()).unwrap();
    env.core.stabilize().unwrap();
    let mut other = build(&view(&env, 0, 4).unwrap()).unwrap();
    for e in [&mut env, &mut other] {
        e.step(PLAY_OFFSET).unwrap();
        let opp = view(e, 1, 9).unwrap().opp;
        let n = e.core.p(0).hand.len();
        assert_eq!(opp.hidden_costs.len(), n - 1, "all remaining draws still cost one more");
        assert_eq!(opp.copy_constraints.len(), 1);
        assert_eq!(opp.copy_constraints[0].candidates, [10002120]);
        assert_eq!(opp.copy_constraints[0].cost_modifiers.len(), 1);
        for h in &e.core.p(0).hand {
            assert_eq!(h.current_cost(), h.definition.cost + 1);
        }
    }
    assert_eq!(view(&env, 1, 7).unwrap().opp.hidden_costs, view(&other, 1, 7).unwrap().opp.hidden_costs);
    assert_eq!(view(&env, 1, 7).unwrap().opp.copy_constraints, view(&other, 1, 7).unwrap().opp.copy_constraints);
}

#[test]
fn a_private_source_pool_cannot_signal_its_contents_by_retiring_the_copy_tag() {
    use swb_core::env::PLAY_OFFSET;
    // The recipient saw precisely the same six copies. Only the seventh,
    // unchosen card in the opponent's deck differs.
    for (played, extra, public) in [(90021320, 10133310, true), (10002120, 10002120, false)] {
        let setup = |last| {
            let mut e = loflad(&[A, B, FOOL, 10001110, 10514110, 10032310]);
            e.core.pm(1).deck.push(DeckEntry::plain(card(last)));
            for h in &mut e.core.pm(0).hand {
                std::sync::Arc::make_mut(h.copy_source.as_mut().unwrap()).candidates.push(card(last));
            }
            e.core.append_hand_card(0, DeckEntry::plain(card(played)), CardOrigin::Deck, None);
            let p = e.core.pm(0);
            p.mana = 8;
            p.max_mana = 8;
            p.hand[6].public_known = public;
            e
        };
        let (mut a, mut b) = (setup(10001110), setup(extra));
        assert_eq!(view(&a, 0, 3).unwrap(), view(&b, 0, 3).unwrap());
        for g in [&mut a, &mut b] {
            g.step(PLAY_OFFSET + 6).unwrap();
        }
        assert_eq!(
            view(&a, 0, 3).unwrap().me.copy_constraints.len(),
            view(&b, 0, 3).unwrap().me.copy_constraints.len(),
            "played {played}"
        );
        assert_eq!(view(&a, 0, 3).unwrap(), view(&b, 0, 3).unwrap());
        assert_eq!(public_key(&a, 0), public_key(&b, 0));
    }
}

#[test]
fn an_own_copy_does_not_export_the_other_players_deck_candidates() {
    let mut e = loflad(&[A, B, FOOL, 10001110, 10002120, 10514110]);
    copy_leftmost(&mut e);
    let v = view(&e, 0, 5).unwrap();
    assert_eq!(v.me.copy_constraints.len(), 9);
    assert!(v.me.copy_constraints.iter().all(|r| r.candidates.is_empty()));
    assert_eq!(v.me.copy_constraints[6].same_as, Some(0));
    let rebuilt = build(&v).unwrap();
    assert_eq!(view(&rebuilt, 0, 5).unwrap().me, v.me);
    assert!(view(&rebuilt, 1, 5).unwrap().opp.copy_constraints.iter().all(|r| r.candidates.is_empty()));
    let mut other = e.clone();
    for h in &mut other.core.pm(0).hand {
        std::sync::Arc::make_mut(h.copy_source.as_mut().unwrap()).candidates = vec![card(B); 12];
    }
    assert_eq!(view(&other, 0, 5).unwrap(), v);
}

#[test]
fn public_reconstruction_preserves_the_deck_owners_copy_constraints() {
    let mut e = loflad(&[A, B, FOOL, 10002120, 10001110, 10514110]);
    copy_leftmost(&mut e);
    let v = view(&e, 1, 3).unwrap();
    assert_eq!(v.opp.hand_hidden, 9);
    assert!(v.opp.hand.is_empty() && v.opp.known_hand.is_empty());
    let decoded = serde_json::from_slice(&serde_json::to_vec(&v).unwrap()).unwrap();
    let rebuilt = build(&decoded).unwrap();
    assert_eq!(view(&rebuilt, 0, 3).unwrap().opp, v.opp);
    let belief = Belief::Pool(HashMap::from([(3, vec![card(A); 40])]));
    for seed in 0..32 {
        let world = determinize(&rebuilt, 0, &belief, &mut Rng::new(seed)).unwrap();
        let sampled = world.core.p(1).hand.iter().map(|h| h.card_id()).collect::<Vec<_>>();
        assert_eq!(sampled, sample_hand(&e, seed), "seed {seed}");
    }
}

#[test]
fn a_face_down_copy_carries_only_its_later_visible_cost_and_boosts_after_reload() {
    let mut e = loflad(&[A, B, 10001110]);
    // The test needs a shared candidate set that rules out a private
    // Homework transformation. A deck known to only one side does not.
    for h in &mut e.core.pm(0).hand {
        let source = std::sync::Arc::make_mut(h.copy_source.as_mut().unwrap());
        source.candidate_owner = None;
        source.exact_enemy_copy = false;
    }
    let mid = e.core.allocate_modifier_id();
    let other = e.core.allocate_modifier_id();
    let h = &mut e.core.pm(0).hand[0];
    for id in [mid, other] {
        h.cost_modifiers.push(swb_core::state::CostModifier {
            modifier_id: id,
            mode: swb_core::types::CostChangeMode::Add,
            amount: 1,
            lifetime: swb_core::state::ModifierLifetime::new(
                swb_core::types::ModifierDuration::UntilEndOfOpponentTurn,
                Some(1),
            )
            .unwrap(),
        });
    }
    h.record_public_modifier(mid);
    h.evolutions_while_in_hand += 2;
    boost_hand(&mut e, 3);
    copy_leftmost(&mut e);
    let belief = Belief::Pool(HashMap::from([(3, vec![card(A); 40])]));
    let restored = build(&view(&e, 1, 0).unwrap()).unwrap();
    for (env, who) in [(&e, 1), (&restored, 0)] {
        let mut env = env.clone();
        for seed in 0..8 {
            env = determinize(&env, who, &belief, &mut Rng::new(seed)).unwrap();
            let p = env.core.p(1 - who);
            assert_eq!(p.hand[0].card_id(), p.hand[3].card_id());
            for i in [0, 3] {
                let h = &p.hand[i];
                let count = if h.card_id() == B { 3 } else { 0 };
                assert_eq!((h.spellboost_count, h.evolutions_while_in_hand), (count, 2), "viewer {who}, seed {seed}");
                assert_eq!(h.cost_modifiers.len(), 1);
                assert_eq!(h.cost_modifiers[0].lifetime.player(), Some(who));
            }
        }
    }
}

#[test]
fn private_copy_evidence_does_not_report_the_anonymous_position_even_after_a_reload() {
    let mut e = game(A);
    let mut f = e.clone();
    e.core.transform_hand_card(0, 0, card(10001110), false);
    f.core.transform_hand_card(0, 3, card(10001110), false);
    assert_eq!(view(&e, 1, 0).unwrap(), view(&f, 1, 0).unwrap());
    let r = build(&view(&f, 1, 0).unwrap()).unwrap();
    let belief = Belief::Pool(HashMap::from([(3, vec![card(A); 40])]));
    for seed in 0..16 {
        let x = determinize(&r, 0, &belief, &mut Rng::new(seed)).unwrap();
        let ids: Vec<_> = x.core.p(1).hand.iter().map(|h| h.card_id()).collect();
        assert_eq!(ids, sample_hand(&e, seed), "seed {seed}");
    }
}

#[test]
fn goddess_copies_of_hidden_draws_do_not_spend_three_more_deck_cards() {
    let mut e = game(A);
    copy_leftmost(&mut e);
    let mut pool = vec![card(A); 20];
    pool.extend(vec![card(B); 20]);
    let belief = Belief::Pool(HashMap::from([(3, pool)]));
    for seed in 0..32 {
        let world = determinize(&e, 1, &belief, &mut Rng::new(seed)).unwrap();
        let p = world.core.p(0);
        let ids: Vec<_> = p.hand.iter().map(|h| h.card_id()).collect();
        assert_eq!(&ids[..3], &ids[ids.len() - 3..], "seed {seed}");
        assert_eq!(world.core.deck_lists[0].len(), 40, "seed {seed}");
        let originals = ids[..ids.len() - 3].iter().copied().chain(p.deck.iter().map(|d| d.card.card_id));
        assert_eq!(originals.filter(|&id| id == A).count(), 20);
    }
}

#[test]
fn goddess_cannot_locate_a_preceding_private_transform() {
    let mut a = game(A);
    let mut b = a.clone();
    for (e, i) in [(&mut a, 0), (&mut b, 3)] {
        e.core.transform_hand_card(0, i, card(10001110), false);
        copy_leftmost(e);
    }
    same_sample(&a, &b);
    for seed in 0..32 {
        let h = sample_hand(&a, seed);
        assert_eq!(&h[..3], &h[h.len() - 3..], "seed {seed}");
        assert_eq!(h[..h.len() - 3].iter().filter(|&&id| id == 10001110).count(), 1);
    }
}

#[test]
fn two_different_destroyed_names_must_stay_different_in_every_world() {
    let mut e = game(10572310);
    for cid in [A, A, B] {
        e.core.summon_follower_to_board(0, card(cid), "play", CardOrigin::Deck).unwrap();
        destroy_first(&mut e);
    }
    let op = bundle().operations_for(10572310, Trigger::Play)[1].clone();
    e.core.start_effects(card(10572310), None, Ops::from(vec![op]), 0, "test", Default::default()).unwrap();
    e.core.resolve_event_queue().unwrap();
    e.core.stabilize().unwrap();
    for seed in 0..32 {
        let mut h = sample_hand(&e, seed);
        let mut names = h.split_off(h.len() - 2);
        names.sort();
        assert_eq!(names, [A, B], "seed {seed}");
    }
}

#[test]
fn copies_of_deck_copies_preserve_owner_only_candidate_visibility() {
    let mut env = game(10514110);
    env.core.pm(0).hand.clear();
    let op = bundle().operations_for(10514110, Trigger::Evolve)[1].clone();
    env.core.start_effects(card(10514110), None, Ops::from(vec![op]), 0, "test", Default::default()).unwrap();
    env.core.resolve_event_queue().unwrap();
    env.core.stabilize().unwrap();
    assert_eq!(env.core.p(0).hand.len(), 6);
    copy_leftmost(&mut env);
    assert_eq!(env.core.p(0).hand.len(), 9);
    let belief = Belief::Pool(HashMap::from([(1, vec![card(10001110); 40]), (3, vec![card(A); 40])]));
    let sample = |e: &Env, who| determinize(e, who, &belief, &mut Rng::new(13)).unwrap();
    let a = sample(&env, 0);
    let b = sample(&env, 1);
    let nested = sample(&a, 1);
    for e in [&env, &a, &b] {
        assert!(e.core.p(0).hand.iter().all(|h| h.card_id() == 10002120));
    }
    assert!(nested.core.p(0).hand.iter().all(|h| h.card_id() == 10001110));
}

#[test]
fn public_copy_inherits_visible_modifiers_only_and_keeps_their_expiry() {
    let mut e = game(10001110);
    let mid = e.core.allocate_modifier_id();
    let other = e.core.allocate_modifier_id();
    let p = e.core.pm(0);
    p.hand.truncate(1);
    let h = &mut p.hand[0];
    h.public_known = true;
    for id in [mid, other] {
        h.cost_modifiers.push(swb_core::state::CostModifier {
            modifier_id: id,
            mode: swb_core::types::CostChangeMode::Add,
            amount: 1,
            lifetime: swb_core::state::ModifierLifetime::new(
                swb_core::types::ModifierDuration::UntilEndOfOpponentTurn,
                Some(1),
            )
            .unwrap(),
        });
    }
    h.record_public_modifier(mid);
    h.spellboost_count = 4;
    h.public_runtime_mut().spellboost = 2;
    copy_leftmost(&mut e);
    assert_eq!(e.core.p(0).hand.len(), 2);
    assert_eq!(e.core.p(0).hand[1].current_cost(), card(10001110).cost + 2);
    let belief = Belief::Pool(HashMap::from([(3, vec![card(A); 40])]));
    for (branch, owner) in
        [(e.clone(), 0), (build(&view(&e, 0, 1).unwrap()).unwrap(), 0), (build(&view(&e, 1, 1).unwrap()).unwrap(), 1)]
    {
        let sample = determinize(&branch, 1 - owner, &belief, &mut Rng::new(3)).unwrap();
        for h in &sample.core.p(owner).hand {
            assert_eq!(h.spellboost_count, 2);
            assert_eq!(h.current_cost(), card(10001110).cost + 1);
            assert_eq!(h.cost_modifiers.len(), 1);
            assert_eq!(h.cost_modifiers[0].lifetime.player(), Some(1 - owner));
        }
    }
}

#[test]
fn a_private_hand_transform_does_not_name_its_sacrifice_after_play_or_death() {
    let mut e = game(10001110);
    e.core.pm(0).mana = 3;
    let mut transformed = e.clone();
    transformed.core.pm(0).hand[0].origin = CardOrigin::Token;
    transformed.core.transform_hand_card(0, 0, card(10001110), false);
    let mut copy = build(&view(&transformed, 0, 0).unwrap()).unwrap();
    for env in [&mut e, &mut transformed, &mut copy] {
        env.core.play_card(0, "normal").unwrap();
    }
    assert_eq!(view(&e, 1, 0).unwrap().opp.board, view(&transformed, 1, 0).unwrap().opp.board);
    assert!(observations(&mut e, 1) == observations(&mut transformed, 1));
    let mut board = build(&view(&transformed, 0, 0).unwrap()).unwrap();
    for env in [&mut e, &mut transformed, &mut copy, &mut board] {
        destroy_first(env);
    }
    for env in [&transformed, &copy, &board] {
        assert!(view(env, 0, 0).unwrap().me.destroyed[0].token);
        assert_eq!(view(env, 1, 0).unwrap().opp.destroyed, view(&e, 1, 0).unwrap().opp.destroyed);
    }
    assert!(observations(&mut e, 1) == observations(&mut transformed, 1));
}

#[test]
fn an_effect_copy_is_public_even_when_the_original_was_a_hidden_hand_copy() {
    for cid in [10711110, 11024110] {
        let mut plain = game(cid);
        let mut hidden = private_copy(cid);
        let mut public = vec![];
        for e in [&mut plain, &mut hidden] {
            e.core.pm(0).mana = 10;
            e.core.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "normal".into() }).unwrap();
            assert_eq!(e.core.p(0).board.len(), 2);
            let spec = view(e, 1, 0).unwrap();
            public.push(spec.opp.board.clone());
            let owner = build(&view(e, 0, 0).unwrap()).unwrap();
            let enemy = build(&spec).unwrap();
            let sample = determinize(e, 1, &Belief::Pool(Default::default()), &mut Rng::new(92)).unwrap();
            for (mut state, seat) in [(e.clone(), 0), (owner, 0), (enemy, 1), (sample, 0)] {
                let uid = state.core.p(seat).board[1].entity_id();
                state.core.attempt_effect_destroy_unit(uid, 1 - seat, None, None).unwrap();
                state.core.stabilize().unwrap();
                let opp = view(&state, 1 - seat, 0).unwrap().opp;
                assert!(opp.destroyed[0].derived, "a witnessed copy of {cid} lost its public origin");
                assert!(!opp.destroyed[0].private_copy && !opp.destroyed[0].from_token);
                assert!(opp.graveyard_info[0].origin.is_some());
                assert_ne!(observations(&mut state, 1 - seat).0[402] & 16, 0);
                assert!(view(&build(&view(&state, seat, 0).unwrap()).unwrap(), 1, 0).unwrap().opp.destroyed[0].derived);
            }
        }
        assert_eq!(public[0], public[1], "a copy may not leak the source hand's origin");
        assert_eq!(public_key(&plain, 1), public_key(&hidden, 1));
    }
}

#[test]
fn resummoned_amulets_do_not_look_like_concealed_hand_copies() {
    let mut e = game(A);
    e.core.record_destroyed_amulet(
        0,
        card(10662210),
        swb_core::state::DeathCause::CountdownExpired,
        false,
        false,
        CardOrigin::Deck,
        None,
        None,
        None,
    );
    let ops = bundle().operations_for(10162130, Trigger::LastWords);
    e.core.start_effects(card(10162130), None, ops.clone(), 0, "test", Default::default()).unwrap();
    e.core.resolve_event_queue().unwrap();
    e.core.stabilize().unwrap();
    assert_eq!(e.core.p(0).board[0].definition().card_id, 10662210);
    let uid = e.core.p(0).board[0].entity_id();
    e.core.find_board_entity_mut(uid).unwrap().as_amulet_mut().unwrap().pending_destroy = true;
    e.core.stabilize().unwrap();
    assert!(view(&e, 1, 0).unwrap().opp.destroyed.last().unwrap().derived);
    assert!(!view(&e, 0, 0).unwrap().me.destroyed.last().unwrap().private_copy);
}

#[test]
fn owner_rebuild_keeps_a_private_copy_through_play_and_death() {
    let mut e = private_copy(10001110);
    let mut hand = build(&view(&e, 0, 0).unwrap()).unwrap();
    e.core.play_card(0, "normal").unwrap();
    hand.core.play_card(0, "normal").unwrap();
    assert_eq!(view(&e, 0, 0).unwrap().me.board, view(&hand, 0, 0).unwrap().me.board);
    let mut board = build(&view(&e, 0, 0).unwrap()).unwrap();
    for env in [&mut e, &mut hand, &mut board] {
        destroy_first(env);
        assert!(view(env, 0, 0).unwrap().me.destroyed[0].derived);
        assert!(!view(env, 1, 0).unwrap().opp.destroyed[0].derived);
        let again = build(&view(env, 0, 0).unwrap()).unwrap();
        assert!(!view(&again, 1, 0).unwrap().opp.destroyed[0].derived);
    }
}

#[test]
fn public_board_key_does_not_disclose_a_private_hand_copy() {
    for cid in [10001110, 10002210] {
        let mut real = game(cid);
        real.core.pm(0).mana = 3;
        let mut copy = private_copy(cid);
        for e in [&mut real, &mut copy] {
            e.core.play_card(0, "normal").unwrap();
        }
        assert_eq!(view(&real, 1, 0).unwrap().opp.board, view(&copy, 1, 0).unwrap().opp.board);
        assert_eq!(public_key(&real, 1), public_key(&copy, 1));
        assert_ne!(public_key(&real, 0), public_key(&copy, 0));
    }
}

#[test]
fn bouncing_a_card_preserves_visible_origins_without_identifying_private_copies() {
    let mut real = game(10001110);
    real.core.pm(0).mana = 3;
    let mut copy = private_copy(10001110);
    let mut added = real.clone();
    added.core.pm(0).hand[0].origin = CardOrigin::Generated;
    added.core.pm(0).hand[0].public_known = true;
    // Other face-down cards could have been played instead. A single
    // public grant as the whole hand proves the origin after a bounce.
    let mut forced = added.clone();
    forced.core.pm(0).hand.truncate(1);
    for e in [&mut real, &mut copy, &mut added, &mut forced] {
        e.core.play_card(0, "normal").unwrap();
        let eid = e.core.p(0).board[0].entity_id();
        e.core.execute_return_to_hand(Some(eid), 0).unwrap();
        e.core.stabilize().unwrap();
    }
    same_sample(&real, &copy);
    let prior = Belief::Pool(Default::default());
    for (e, expected) in
        [(&real, CardOrigin::Deck), (&copy, CardOrigin::Deck), (&added, CardOrigin::Deck), (&forced, CardOrigin::Generated)]
    {
        let spec = view(e, 1, 0).unwrap();
        let restored = build(&spec).unwrap();
        for (input, viewer) in [(e, 1), (&restored, 0)] {
            let world = determinize(input, viewer, &prior, &mut Rng::new(31)).unwrap();
            let returned = world.core.p(1 - viewer).hand.last().unwrap();
            assert!(returned.public_known);
            assert_eq!(returned.origin, expected);
            assert_eq!(returned.source_origin, None);
        }
    }
    assert_ne!(public_key(&real, 1), public_key(&added, 1)); // different number of revealed originals
    assert_eq!(view(&added, 0, 0).unwrap().me.hand_info.last().unwrap().origin, Some(CardOrigin::PrivateGrant));
}

#[test]
fn destroyed_copy_does_not_disclose_its_private_origin_to_opposing_observations() {
    let mut real = game(10001110);
    real.core.pm(0).mana = 3;
    let mut copy = private_copy(10001110);
    for e in [&mut real, &mut copy] {
        e.core.play_card(0, "normal").unwrap();
        destroy_first(e);
    }
    let (a3, a4) = observations(&mut real, 1);
    let (b3, b4) = observations(&mut copy, 1);
    let changed = |a: &[u8], b: &[u8]| {
        a.iter().zip(b).enumerate().filter_map(|(i, (x, y))| (x != y).then_some(i)).collect::<Vec<_>>()
    };
    assert_eq!((changed(&a3, &b3), changed(&a4, &b4)), (vec![], vec![]));
    assert!(observations(&mut real, 0) != observations(&mut copy, 0));
}

#[test]
fn super_evolve_fool_decks_over_forty_do_not_encode_the_next_draw() {
    let mut e = game(A);
    e.core.pm(0).turns_started = 8;
    e.core.pm(0).deck.truncate(31);
    let id = e.core.summon_follower_to_board(0, card(FOOL), "play", CardOrigin::Deck).unwrap();
    e.core.apply(&Command::SuperEvolve { player_index: 0, unit_id: id }).unwrap();
    assert_eq!(e.core.p(0).deck.len(), 41);
    e.core.pm(0).deck.sort_by_key(|d| d.card.index);
    let (first3, first4) = observations(&mut e, 0);
    e.core.pm(0).deck.swap(0, 40);
    let (second3, second4) = observations(&mut e, 0);
    assert!(first3 == second3, "v3 identifies the 41st card");
    assert!(first4 == second4, "v4 identifies the 41st card");
    let mut expected: Vec<_> = e.core.p(0).deck.iter().map(|d| d.card.index as u16 + 1).collect();
    expected.sort_unstable();
    let ids = |slice: &[u8]| slice.as_chunks::<2>().0.iter().copied().map(u16::from_le_bytes).collect::<Vec<_>>();
    assert_eq!(ids(&first3[896..976]), expected[..40]);
    let off = swb_core::obs_v4::V4_DECK_OFF;
    assert_eq!(ids(&first4[off..off + 80]), expected[..40].iter().map(|v| v + 1).collect::<Vec<_>>());
}

fn check_public_sampling(belief: &Belief) {
    let a = game(A);
    let b = game(B);
    assert_eq!(public_key(&a, 1), public_key(&b, 1));
    assert_eq!(view(&a, 1, 9).unwrap(), view(&b, 1, 9).unwrap());
    for seed in 0..8 {
        let w1 = determinize(&a, 1, belief, &mut Rng::new(seed)).unwrap();
        let w2 = determinize(&b, 1, belief, &mut Rng::new(seed)).unwrap();
        let ids = |e: &Env| {
            let p = e.core.p(0);
            p.hand.iter().map(|c| c.card_id()).chain(p.deck.iter().map(|d| d.card.card_id)).collect::<Vec<_>>()
        };
        assert_eq!(ids(&w1), ids(&w2), "sample changed with a secret list, seed {seed}");
        assert_eq!(view(&w1, 0, seed).unwrap().me.deck_list, view(&w2, 0, seed).unwrap().me.deck_list);
        assert_eq!(ids(&w1).len(), 40);
        assert!(w1.core.p(0).hand.iter().all(|h| h.definition.is_collectible && matches!(h.definition.class_id, 0 | 3)));
    }
}

#[test]
fn unsmoothed_public_evidence_preserves_relative_odds_even_for_unseen_cards() {
    let _ = game(A);
    let entry = |cid, n| ArchEntry {
        cards: vec![(card(cid), n)],
        counts: HashMap::from([(cid, n)]),
        log_prior: 0.,
        filler: vec![],
    };
    let prior = ArchPosterior::new(vec![entry(A, 1), entry(A, 3), entry(B, 2)], 0.);
    // A zero count is not evidence. The unseen tech card excludes all
    // lists equally; the seen A still gives the second list odds of 3:1.
    for seen in [HashMap::from([(A, 1), (B, 0)]), HashMap::from([(A, 1), (FOOL, 2)])] {
        let w = prior.posterior(&seen);
        assert!((w[0] - 0.25).abs() < 1e-12 && (w[1] - 0.75).abs() < 1e-12 && w[2] == 0., "{w:?}");
    }
}

#[test]
fn depleted_filler_skips_zero_weight_candidates_before_class_fallback() {
    let _ = game(A);
    let entry = ArchEntry {
        cards: vec![(card(A), 1)],
        counts: HashMap::from([(A, 1)]),
        log_prior: 0.,
        filler: vec![(card(B), 0.)],
    };
    let prior = ArchPosterior::new(vec![entry], 0.05);
    let ids = prior.sample_remaining(&HashMap::new(), 3, &mut Rng::new(27));
    assert_eq!(ids.iter().map(|c| c.card_id).collect::<Vec<_>>(), [A, A, A]);
}

#[test]
fn empty_library_has_no_direct_samples() {
    let prior = ArchPosterior::new(vec![], 0.05);
    assert!(prior.sample_remaining(&HashMap::new(), 1, &mut Rng::new(1)).is_empty());
}

#[test]
fn posterior_is_bitwise_repeatable_across_hash_table_layouts() {
    let _ = game(A);
    let ids: Vec<_> = bundle().cards.iter().filter(|c| c.is_collectible && c.class_id == 3).take(21).collect();
    let entry = |shift: usize| {
        let cards: Vec<_> = ids.iter().enumerate().map(|(i, &c)| (c, ((i + shift) % 3 + 1) as u32)).collect();
        let counts = cards.iter().map(|(c, n)| (c.card_id, *n)).collect();
        ArchEntry { counts, cards, log_prior: -0.3, filler: vec![] }
    };
    let prior = ArchPosterior::new(vec![entry(0), entry(1)], 0.05);
    let mut observations: Vec<_> = ids.iter().map(|c| (c.card_id, 1)).collect();
    let expected = prior.posterior(&observations.iter().copied().collect());
    for _ in 0..ids.len() {
        observations.rotate_left(1);
        assert_eq!(prior.posterior(&observations.iter().copied().collect()), expected);
    }
}

#[test]
fn missing_or_empty_pool_is_independent_of_the_true_deck() {
    check_public_sampling(&Belief::Pool(HashMap::new()));
    check_public_sampling(&Belief::Pool(HashMap::from([(3, vec![])])));
}

#[test]
fn missing_or_depleted_library_is_independent_of_the_true_deck() {
    check_public_sampling(&Belief::Arch(HashMap::new()));
    let entry = ArchEntry { counts: HashMap::new(), cards: vec![], log_prior: 0., filler: vec![] };
    let empty = ArchPosterior::new(vec![entry], 0.05);
    check_public_sampling(&Belief::Arch(HashMap::from([(3, empty)])));
}

#[test]
fn hidden_hand_metadata_is_private_in_both_seats() {
    let env = game(A);
    for viewer in [0, 1] {
        let mut other = env.clone();
        let p = other.core.pm(1 - viewer);
        let h = &mut p.hand[0];
        h.effect_destroy_immunity = true;
        h.last_words_removed = true;
        h.spellboost_count = 3;
        h.add_keyword(swb_core::kw::Rt::Storm, swb_core::state::ModifierLifetime::PERMANENT);
        let replacement = p.deck.pop().unwrap();
        p.deck.insert(0, DeckEntry::plain(replacement.card));
        assert_eq!(view(&env, viewer, 1).unwrap(), view(&other, viewer, 1).unwrap());
        assert_eq!(public_key(&env, viewer), public_key(&other, viewer));
        assert!(observations(&mut env.clone(), viewer) == observations(&mut other, viewer));
    }
}

fn burn(cid: i64) -> Env {
    let mut e = game(cid);
    e.core.record_events = true;
    while e.core.p(0).hand.len() < e.core.cfg.max_hand {
        e.core.draw(0).unwrap();
    }
    e.core.draw(0).unwrap();
    e.core.stabilize().unwrap();
    let burn = e.core.recorded_events.iter().find(|x| x.kind == "card_burned").unwrap();
    assert!(!burn.card_public);
    assert_eq!(burn.card_id, Some(cid));
    e
}

#[test]
fn graveyard_observations_survive_reload_even_with_burns_and_concealed_copies() {
    use swb_core::obs_v4::{V4_BANISHED_OFF, V4_GY_OFF};
    let mut game = private_copy(10001110);
    game.core.play_card(0, "normal").unwrap();
    destroy_first(&mut game);
    for (cid, cause, origin) in [
        (B, "overdraw", CardOrigin::Deck),
        (90071110, "discard", CardOrigin::Token),
        (10032310, "hand_full", CardOrigin::Generated),
        (10001110, "combat", CardOrigin::Reanimated),
    ] {
        game.core.send_to_graveyard(0, card(cid), cause, None, origin, None);
    }
    game.core.stabilize().unwrap();
    for viewer in [0, 1] {
        let spec = view(&game, viewer, 6).unwrap();
        let mut copy = build(&serde_json::from_value(serde_json::to_value(&spec).unwrap()).unwrap()).unwrap();
        let (expected3, expected4) = observations(&mut game, viewer);
        let (rebuilt3, rebuilt4) = observations(&mut copy, 0);
        assert_eq!(&expected3[304..496], &rebuilt3[304..496], "V3 viewer {viewer}");
        assert_eq!(&expected4[V4_GY_OFF..V4_BANISHED_OFF], &rebuilt4[V4_GY_OFF..V4_BANISHED_OFF], "V4 viewer {viewer}");
        let other = view(&copy, 1 - viewer, 6).unwrap().opp;
        assert_eq!(other.graveyard, vec![10001110, 90071110, 10001110]);
        assert_eq!(other.graveyard_burns, view(&game, 1, 6).unwrap().opp.graveyard_burns);
    }
}

#[test]
fn burned_card_is_visible_only_to_its_owner_in_observations() {
    let (mut a, mut b) = (burn(A), burn(10032310));
    let (a3, a4) = observations(&mut a, 1);
    let (b3, b4) = observations(&mut b, 1);
    assert!(a3 == b3, "v2/v3 discloses an opposing burned card");
    assert!(a4 == b4, "v4 discloses an opposing burned card");
    let mut same = a.clone();
    swb_core::state::hist_mut(&mut same.core.pm(0).graveyard)[0].definition = card(B);
    let (a3, a4) = observations(&mut a, 0);
    let (b3, b4) = observations(&mut same, 0);
    assert!(a3 != b3 && a4 != b4);
}

#[test]
fn burned_card_does_not_identify_the_opposing_deck() {
    let (a, b) = (burn(A), burn(B));
    assert!(revealed(&a, 0).is_empty());
    assert_eq!(public_key(&a, 1), public_key(&b, 1));
    assert_eq!(view(&a, 1, 7).unwrap(), view(&b, 1, 7).unwrap());
    assert_eq!(view(&a, 0, 7).unwrap().me.graveyard, vec![A]);
    let restored = build(&view(&a, 1, 7).unwrap()).unwrap();
    assert_eq!(restored.core.p(1).graveyard.len(), 1);
    assert!(view(&restored, 0, 7).unwrap().opp.graveyard.is_empty());
    let own = build(&view(&a, 0, 7).unwrap()).unwrap();
    assert!(view(&own, 1, 7).unwrap().opp.graveyard.is_empty());
}

#[test]
fn sampling_hidden_burns_keeps_the_graveyard_size_without_the_secret_identity() {
    let (a, b) = (burn(A), burn(B));
    let belief = Belief::Pool(HashMap::from([(3, vec![card(10032310); 40])]));
    for env in [&a, &b] {
        let mut sample = determinize(env, 1, &belief, &mut Rng::new(34)).unwrap();
        assert_eq!(sample.core.p(0).graveyard.len(), 1);
        assert_eq!(sample.core.p(0).graveyard[0].definition.card_id, 10032310);
        assert_eq!(public_key(env, 1), public_key(&sample, 1));
        assert!(observations(&mut env.clone(), 1) == observations(&mut sample, 1));
    }
}

#[test]
fn playing_eikas_face_down_copy_is_indistinguishable_from_playing_the_original() {
    let mut normal = game(10001110);
    let p = normal.core.pm(0);
    p.max_mana = 4;
    p.mana = 4;
    p.hand[0] = Engine::make_hand_card(card(10803110), p.hand[0].entity_id, CardOrigin::Deck, None, &[]);
    normal.core.summon_follower_to_board(0, card(10001110), "play", CardOrigin::Deck).unwrap();
    destroy_first(&mut normal);
    normal.core.play_card(0, "normal").unwrap();
    normal.core.stabilize().unwrap();
    let mut copy = normal.clone();
    let last = copy.core.p(0).hand.len() - 1;
    assert!(copy.core.p(0).hand[last].copy_source.is_some());
    normal.core.play_card(0, "normal").unwrap();
    copy.core.play_card(last as i64, "normal").unwrap();
    for env in [&mut copy, &mut normal] {
        env.core.stabilize().unwrap();
    }
    assert_eq!(view(&normal, 1, 0).unwrap(), view(&copy, 1, 0).unwrap());
    assert_eq!(public_key(&normal, 1), public_key(&copy, 1));
    same_sample(&normal, &copy);
    for env in [&mut copy, &mut normal] {
        let eid = env.core.p(0).board[1].entity_id();
        env.core.attempt_effect_destroy_unit(eid, 1, None, None).unwrap();
        env.core.stabilize().unwrap();
    }
    assert!(observations(&mut normal, 1) == observations(&mut copy, 1));
    same_sample(&normal, &copy);
}

fn same_sample(a: &Env, b: &Env) {
    assert_eq!(view(a, 1, 0).unwrap(), view(b, 1, 0).unwrap());
    assert_eq!(public_key(a, 1), public_key(b, 1));
    let belief = Belief::Pool(HashMap::from([(3, vec![card(B); 40])]));
    for seed in [7, 13, 88] {
        let x = determinize(a, 1, &belief, &mut Rng::new(seed)).unwrap();
        let y = determinize(b, 1, &belief, &mut Rng::new(seed)).unwrap();
        let (vx, vy) = (view(&x, 0, 0).unwrap(), view(&y, 0, 0).unwrap());
        assert_eq!(vx.me.hand, vy.me.hand, "seed {seed}");
        assert_eq!(vx.me.hand_info, vy.me.hand_info, "seed {seed}");
        assert_eq!(vx.me.board, vy.me.board, "seed {seed}");
        assert_eq!(vx.me.destroyed, vy.me.destroyed, "seed {seed}");
        assert_eq!(vx.me.graveyard_info, vy.me.graveyard_info, "seed {seed}");
        assert_eq!(vx.me.fusions, vy.me.fusions, "seed {seed}");
        assert!(observations(&mut x.clone(), 0) == observations(&mut y.clone(), 0), "opposing evaluation seed {seed}");
        assert_eq!(x.core.deck_lists[0], y.core.deck_lists[0]);
        assert_eq!(x.core.rng.clone().randint(0, 1000000), y.core.rng.clone().randint(0, 1000000));
    }
}

#[test]
fn consuming_one_of_two_identical_public_tokens_keeps_one_known_copy() {
    use swb_core::env::PLAY_OFFSET;
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for (source, token) in [(10111310, 90011110), (10833110, 90031310), (11072110, 90001210)] {
        for hidden in [false, true] {
            let mut e = build(
                &serde_json::from_value(serde_json::json!({
                    "turn":17,"first":0,
                    "me":{"class_id":card(source).class_id,"pp":9,"max_pp":9,"turns_started":9,"hand":[source],
                        "deck":[token,token]},
                    "opp":{"class_id":6,"turns_started":8,"deck_count":12}
                }))
                .unwrap(),
            )
            .unwrap();
            if hidden {
                e.core.draw(0).unwrap();
                e.core.stabilize().unwrap();
                assert_eq!(e.core.p(0).hand[1].origin, CardOrigin::Deck);
            }
            e.step(PLAY_OFFSET).unwrap();
            assert_eq!(view(&e, 1, 0).unwrap().opp.hand, [token, token]);
            let mut control = None;
            for slot in 0..e.core.p(0).hand.len() {
                let mut branch = e.clone();
                branch.step(PLAY_OFFSET + slot).unwrap();
                let side = view(&branch, 1, 0).unwrap().opp;
                assert_eq!(side.hand, [token], "source {source}, slot {slot}, hidden {hidden}");
                assert_eq!(side.hand_hidden, usize::from(hidden));
                if let Some(a) = &control {
                    same_sample(&branch, a);
                } else {
                    control = Some(branch.clone());
                }
                if token == 90011110 && hidden {
                    let mut other = control.clone().unwrap();
                    for env in [&mut branch, &mut other] {
                        destroy_first(env);
                    }
                    assert_eq!(view(&branch, 1, 0).unwrap().opp.destroyed[0].origin, Some(CardOrigin::Token));
                    assert!(observations(&mut branch, 1) == observations(&mut other, 1));
                    same_sample(&branch, &other);
                    let expected = if slot == 0 { None } else { Some(CardOrigin::Token) };
                    assert_eq!(view(&branch, 0, 0).unwrap().me.destroyed[0].origin, expected);
                    let restored = build(&view(&branch, 0, 0).unwrap()).unwrap();
                    assert_eq!(view(&restored, 1, 0).unwrap().opp.destroyed, view(&branch, 1, 0).unwrap().opp.destroyed);
                }
            }
        }
    }
}

#[test]
fn playing_either_hidden_copy_cannot_locate_the_known_card_between_them() {
    use swb_core::env::{END_TURN, PLAY_OFFSET};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut a = build(
        &serde_json::from_value(serde_json::json!({
            "turn":15,"first":0,
            "me":{"class_id":7,"pp":8,"max_pp":8,"turns_started":8,"hand":[10002120,10071120],"deck":[10002120,10002120]},
            "opp":{"class_id":3,"turns_started":7,"deck_count":12}
        }))
        .unwrap(),
    )
    .unwrap();
    for act in [PLAY_OFFSET + 1, END_TURN, END_TURN] {
        a.step(act).unwrap();
    }
    assert_eq!(view(&a, 0, 0).unwrap().me.hand, [10002120, 90071120, 10002120]);
    let mut b = a.clone();
    for (env, j) in [(&mut a, 0), (&mut b, 2)] {
        env.step(PLAY_OFFSET + j).unwrap();
        env.step(END_TURN).unwrap();
    }
    assert!(observations(&mut a, 1) == observations(&mut b, 1));
    same_sample(&a, &b);
    let public = view(&a, 1, 0).unwrap();
    assert_eq!(public.opp.hand, [90071120]);
    assert_eq!(public.opp.hand_span, Some([0, 2]));
    let mut invalid = public.clone();
    invalid.opp.hand_span = Some([0, 3]);
    assert!(build(&invalid).is_err());
    // The later draw must not become the old Puppet.
    for e in [&mut a, &mut b] {
        e.step(END_TURN).unwrap();
        assert_eq!(e.core.p(0).hand.len(), 3);
    }
    same_sample(&a, &b);
    let belief = Belief::Pool(HashMap::from([(7, vec![card(10002120); 40])]));
    for (env, who) in [(a.clone(), 1), (build(&view(&b, 1, 0).unwrap()).unwrap(), 0)] {
        let mut slots = [false; 2];
        for seed in 0..32 {
            let world = determinize(&env, who, &belief, &mut Rng::new(seed)).unwrap();
            let h = &world.core.p(1 - who).hand;
            assert_eq!(h.len(), 3);
            assert_eq!(h.iter().filter(|c| c.card_id() == 90071120).count(), 1);
            slots[h.iter().position(|c| c.card_id() == 90071120).unwrap()] = true;
        }
        assert_eq!(slots, [true, true]);
    }
}

#[test]
fn a_public_reveal_of_the_same_name_cannot_identify_a_returned_copy() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut a = build(
        &serde_json::from_value(serde_json::json!({
            "turn":15,"first":0,
            "me":{"class_id":7,"pp":8,"max_pp":8,"turns_started":8,"hand":[10002120,10002120],
                  "hand_info":[{"public_known":true},{}],"deck":[10001110,10001110]},
            "opp":{"class_id":3,"turns_started":7,"deck_count":12}
        }))
        .unwrap(),
    )
    .unwrap();
    let mut b = a.clone();
    a.step(1).unwrap();
    b.step(2).unwrap();
    assert!(observations(&mut a, 1) == observations(&mut b, 1));
    same_sample(&a, &b);
}

#[test]
fn copying_the_remaining_puppet_uses_the_same_private_return_as_the_deck() {
    for choice in 0..2 {
        let mut e = two_return_choices(10101110, choice, false, 110);
        // One survivor and one draw, which can be the returned card.
        assert_eq!(e.core.p(0).hand.len(), 2);
        copy_leftmost(&mut e);
        let prior = Belief::Pool(HashMap::from([(7, vec![card(10001110); 40])]));
        for (env, viewer) in [(&e, 1), (&build(&view(&e, 1, 8).unwrap()).unwrap(), 0)] {
            let mut outcomes = std::collections::HashSet::new();
            for seed in 0..32 {
                let w = determinize(env, viewer, &prior, &mut Rng::new(seed)).unwrap();
                let p = w.core.p(1 - viewer);
                assert_eq!(p.hand.len(), 4);
                let left = p.hand[0].card_id();
                assert_eq!(left, p.hand[2].card_id());
                assert_eq!(p.hand[1].card_id(), p.hand[3].card_id());
                let mut tokens: Vec<_> = p
                    .deck
                    .iter()
                    .map(|d| d.card.card_id)
                    .chain(p.hand[..2].iter().map(|h| h.card_id()))
                    .filter(|id| [90071110, 90071120].contains(id))
                    .collect();
                tokens.sort_unstable();
                assert_eq!(tokens, [90071110, 90071120]);
                outcomes.insert(left);
            }
            assert_eq!(outcomes.len(), 2);
        }
    }
}

#[test]
fn a_later_private_copy_cannot_dissolve_a_three_way_return() {
    // Reduced from seed 122186106 step 88. The opponent cannot identify
    // the private return. They know exactly which three cards it split.
    use swb_core::env::{CHOICE_OFFSET, END_TURN, EVOLVE_OFFSET, PLAY_OFFSET};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut root = build(
        &serde_json::from_value(serde_json::json!({
            "turn":15,"first":0,
            "me":{"class_id":1,"pp":8,"max_pp":8,"evo":1,"turns_started":8,
                  "hand":[10711120,10213310,10412110,90001210],
                  "hand_info":[{},{"public_known":true},{"public_known":true},{"public_known":true}],
                  "board":[{"kind":"unit","card":10912120,"atk":3,"hp":3}],
                  "deck":vec![10001110;9]},
            "opp":{"class_id":3,"turns_started":7,"hand":[10002120],"deck_count":9}
        }))
        .unwrap(),
    )
    .unwrap();
    root.step(PLAY_OFFSET).unwrap();
    let prior = Belief::Pool(HashMap::from([(1, vec![card(10001110); 40])]));
    let mut public = None;
    for choice in 0..3 {
        let mut env = root.clone();
        env.step(CHOICE_OFFSET + choice).unwrap();
        for _ in 0..2 {
            env.step(PLAY_OFFSET + 2).unwrap();
        }
        env.step(EVOLVE_OFFSET).unwrap();
        env.step(END_TURN).unwrap();
        let spec = view(&env, 1, 77).unwrap();
        assert_eq!(spec.opp.hand_links.len(), 3);
        assert_eq!(spec.opp.copy_constraints.len(), 1);
        if let Some(prev) = &public {
            assert_eq!(&spec, prev);
        } else {
            public = Some(spec.clone());
        }
        for (e, viewer) in [(&env, 1), (&build(&spec).unwrap(), 0)] {
            let mut seen = std::collections::HashSet::new();
            for seed in 0..48 {
                let w = determinize(e, viewer, &prior, &mut Rng::new(seed)).unwrap();
                let again = determinize(&w, viewer, &prior, &mut Rng::new(seed)).unwrap();
                for candidate in [&w, &again] {
                    let p = candidate.core.p(1 - viewer);
                    assert_eq!(p.hand[2].card_id(), 10002120);
                    let names = [10213310, 10412110, 90001210];
                    let returned: Vec<_> = p.deck.iter().map(|d| d.card.card_id).filter(|c| names.contains(c)).collect();
                    assert_eq!(returned.len(), 1, "{seed}: {returned:?}");
                    seen.insert(returned[0]);
                    let survivors: Vec<_> = names.into_iter().filter(|&c| c != returned[0]).collect();
                    assert_eq!(p.hand[..2].iter().map(|h| h.card_id()).collect::<Vec<_>>(), survivors);
                }
            }
            assert_eq!(seen.len(), 3);
        }
    }
}

fn two_return_choices(source: i64, slot: usize, extra: bool, seed: u64) -> Env {
    use swb_core::env::{CHOICE_OFFSET, END_TURN, PLAY_OFFSET};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut hand = vec![10172120, 10071120, source];
    if extra {
        hand.push(10001110);
    }
    let mut e = build(
        &serde_json::from_value(serde_json::json!({
            "turn":15,"first":0,"seed":seed,
            "me":{"class_id":7,"pp":10,"max_pp":10,"turns_started":8,"hand":hand,"deck":vec![10001110;9]},
            "opp":{"class_id":3,"turns_started":7,"deck_count":12}
        }))
        .unwrap(),
    )
    .unwrap();
    for _ in 0..3 {
        e.step(PLAY_OFFSET).unwrap();
    }
    if e.core.state.pending_choice().is_some() {
        e.step(CHOICE_OFFSET + slot).unwrap();
    }
    e.step(END_TURN).unwrap();
    e
}

#[test]
fn a_private_return_cannot_identify_a_public_addition_or_reveal_the_remaining_slot() {
    for extra in [false, true] {
        let mut a = two_return_choices(10101110, 0, extra, 110);
        let mut b = two_return_choices(10101110, 1, extra, 110);
        assert_ne!(view(&a, 0, 0).unwrap().me.hand, view(&b, 0, 0).unwrap().me.hand);
        assert_eq!(view(&a, 1, 0).unwrap().opp.deck_changes, view(&b, 1, 0).unwrap().opp.deck_changes);
        assert!(observations(&mut a, 1) == observations(&mut b, 1));
        same_sample(&a, &b);
        if extra {
            same_sample(&a, &two_return_choices(10101110, 2, true, 110));
        }
    }
}

#[test]
fn a_returned_puppet_and_the_one_in_hand_must_be_different_physical_cards() {
    for added in [false, true] {
        let a = two_return_choices(10101110, 0, added, 110);
        let b = two_return_choices(10101110, 1, added, 110);
        let belief = Belief::Pool(HashMap::from([(7, vec![card(10001110); 40])]));
        for (env, who) in
            [(a.clone(), 1), (build(&view(&b, 0, 8).unwrap()).unwrap(), 1), (build(&view(&a, 1, 9).unwrap()).unwrap(), 0)]
        {
            let mut seen = std::collections::HashSet::new();
            for seed in 0..64 {
                let sample = determinize(&env, who, &belief, &mut Rng::new(seed)).unwrap();
                let again = determinize(&sample, who, &belief, &mut Rng::new(seed)).unwrap();
                for e in [&sample, &again] {
                    let side = e.core.p(1 - who);
                    let mut tokens: Vec<_> = side
                        .hand
                        .iter()
                        .map(|c| c.card_id())
                        .chain(side.deck.iter().map(|c| c.card.card_id))
                        .filter(|id| [90071110, 90071120].contains(id))
                        .collect();
                    tokens.sort_unstable();
                    assert_eq!(tokens, [90071110, 90071120], "extra={added}, seed={seed}");
                    seen.insert(
                        side.hand
                            .iter()
                            .take(1 + usize::from(added))
                            .map(|h| h.card_id())
                            .filter(|id| *id >= 90000000 && *id < 100000000)
                            .collect::<Vec<_>>(),
                    );
                }
            }
            assert_eq!(seen.len(), if added { 3 } else { 2 });
        }
    }
}

#[test]
fn rabbit_evolves_even_if_the_hand_has_no_card_to_banish() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut e = build(
        &serde_json::from_value(serde_json::json!({
            "turn":15,"first":0,
            "me":{"class_id":6,"pp":8,"max_pp":8,"turns_started":8,"hand":[90061140],"deck":[10001110,10001110]},
            "opp":{"class_id":4,"turns_started":7,"deck_count":12}
        }))
        .unwrap(),
    )
    .unwrap();
    e.core.record_events = true;
    e.step(swb_core::env::PLAY_OFFSET).unwrap();
    assert!(e.core.p(0).board[0].as_unit().unwrap().evolved);
    assert!(e.core.p(0).banished.is_empty());
    assert!(e.core.p(0).hand.is_empty());
    assert!(!e.core.recorded_events.iter().any(|r| r.kind == "card_banished"));
}

#[test]
fn ties_for_lowest_cost_are_private_in_both_hand_and_banish() {
    use swb_core::env::{END_TURN, PLAY_OFFSET};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut equal = None;
    let mut seen = std::collections::HashSet::new();
    let belief = Belief::Pool(HashMap::from([(7, vec![card(10001110); 40])]));
    for seed in 0..12 {
        let mut e=build(&serde_json::from_value(serde_json::json!({
            "turn":15,"first":0,"seed":seed,
            "me":{"class_id":7,"pp":8,"max_pp":8,"turns_started":8,"hand":[10171320,90061140],"deck":[10001110,10001110]},
            "opp":{"class_id":6,"turns_started":7,"deck_count":12}
        })).unwrap()).unwrap();
        e.step(PLAY_OFFSET).unwrap();
        e.core.record_events = true;
        e.step(PLAY_OFFSET).unwrap();
        let banished = &e.core.p(0).banished;
        assert_eq!(banished.len(), 1);
        let log = &e.core.recorded_events;
        let removed = log.iter().filter(|r| r.kind == "card_banished").collect::<Vec<_>>();
        assert_eq!(removed.len(), 1, "the Rabbit banished one hand card");
        assert_eq!(
            (removed[0].card_id, removed[0].seat, removed[0].cause.as_deref()),
            (Some(banished[0].card_id), 0, Some("hand"))
        );
        assert!(!removed[0].card_public);
        assert!(removed[0].seq < log.iter().find(|r| r.kind == "follower_evolved").unwrap().seq);
        assert!(e.core.public_banished.is_empty());
        assert!(!e.core.public_log.iter().any(|rec| rec.kind == 5));
        assert!(view(&e, 1, 1).unwrap().opp.banished.is_empty());
        assert_eq!(view(&e, 1, 1).unwrap().opp.banished_hidden, 1);
        e.step(END_TURN).unwrap();
        seen.insert(e.core.p(0).hand[0].card_id());
        assert_eq!(e.core.p(0).banished.len(), 1);
        if let Some(a) = &equal {
            same_sample(&e, a);
        } else {
            equal = Some(e.clone());
        }
        for (env, viewer) in [(e.clone(), 1), (build(&view(&e, 1, 0).unwrap()).unwrap(), 0)] {
            let w = determinize(&env, viewer, &belief, &mut Rng::new(seed)).unwrap();
            let side = w.core.p(1 - viewer);
            let mut ids = [side.hand[0].card_id(), side.banished[0].card_id];
            ids.sort_unstable();
            assert_eq!(ids, [90071210, 90071220]);
        }
    }
    assert_eq!(seen.len(), 2);
}

#[test]
fn repeated_random_returns_never_announce_which_two_of_three_were_selected() {
    use swb_core::env::{END_TURN, PLAY_OFFSET};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut seen = std::collections::HashSet::new();
    let mut same = None;
    let prior = Belief::Pool(HashMap::from([(7, vec![card(10001110); 40])]));
    for seed in 0..24 {
        let mut e = build(
            &serde_json::from_value(serde_json::json!({
                "turn":19,"first":0,"seed":seed,
                "me":{"class_id":7,"pp":10,"max_pp":10,"turns_started":10,"hand":[10171320,10071120],
                      "board":[{"kind":"amulet","card":10563210}],"deck":vec![10001110;10]},
                "opp":{"class_id":6,"turns_started":9,"deck_count":12}
            }))
            .unwrap(),
        )
        .unwrap();
        for a in [PLAY_OFFSET, PLAY_OFFSET, swb_core::env::EVOLVE_OFFSET, END_TURN] {
            e.step(a).unwrap();
        }
        seen.insert(e.core.p(0).hand[0].card_id());
        if let Some(a) = &same {
            same_sample(&e, a);
        } else {
            same = Some(e.clone());
        }
        let env = build(&view(&e, 1, 0).unwrap()).unwrap();
        let w = determinize(&env, 0, &prior, &mut Rng::new(seed)).unwrap();
        let p = w.core.p(1);
        let mut ids: Vec<_> = p
            .hand
            .iter()
            .map(|h| h.card_id())
            .chain(p.deck.iter().map(|d| d.card.card_id))
            .filter(|id| [90071120, 90071210, 90071220].contains(id))
            .collect();
        ids.sort_unstable();
        assert_eq!(ids, [90071120, 90071210, 90071220], "seed {seed}");
    }
    assert_eq!(seen.len(), 3);
}

#[test]
fn playing_a_confirmed_artifact_keeps_the_adjacent_copy_pairs_after_reload() {
    use swb_core::env::PLAY_OFFSET;
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut e = build(
        &serde_json::from_value(serde_json::json!({
            "turn":17,"first":0,
            "me":{"class_id":7,"pp":9,"max_pp":9,"turns_started":9,
                "hand":[10002120,10001110,10502110,90071210,90071220],
                "hand_info":[{},{},{},{"public_known":true},{"public_known":true}],
                "deck":[10001110,10001110]},
            "opp":{"class_id":3,"turns_started":8,"deck_count":10}
        }))
        .unwrap(),
    )
    .unwrap();
    let f = e.core.p(0).hand[3].entity_id;
    let m = e.core.p(0).hand[4].entity_id;
    e.core.begin_fusion(f).unwrap();
    for opt in [format!("hand:{m}"), "fusion:confirm".to_string()] {
        let req = e.core.state.pending_choice().cloned().unwrap();
        e.core.resolve_fusion_choice(&opt, req).unwrap();
    }
    e.core.stabilize().unwrap();
    assert_eq!(e.core.p(0).hand[3].card_id(), 90072110);
    copy_leftmost(&mut e);
    let mut other = build(&view(&e, 0, 0).unwrap()).unwrap();
    for env in [&mut e, &mut other] {
        env.step(PLAY_OFFSET + 3).unwrap();
    }
    assert_eq!(e.core.p(0).hand_links, other.core.p(0).hand_links);
    same_sample(&e, &other);
    for seed in 0..32 {
        let h = sample_hand(&e, seed);
        assert_eq!(h[..3], h[3..]);
        assert!(!h.contains(&90072110));
    }
}

#[test]
fn a_conditional_transform_cannot_reveal_a_private_hit_by_erasing_a_known_follower() {
    use swb_core::env::PLAY_OFFSET;
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut reference = None;
    for hidden in [10001110, 10131310] {
        let mut e = build(
            &serde_json::from_value(serde_json::json!({
                "turn":17,"first":0,
                "me":{"class_id":3,"pp":9,"max_pp":9,"turns_started":9,
                    "hand":[10334120,hidden,10002120],"hand_span":[1,3],
                    "hand_info":[{},{},{"public_known":true}],"deck":[10001110,10001110]},
                "opp":{"class_id":1,"turns_started":8,"deck_count":10}
            }))
            .unwrap(),
        )
        .unwrap();
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.p(0).hand[0].card_id(), if hidden == 10131310 { 90034310 } else { hidden });
        assert_eq!(view(&e, 1, 0).unwrap().opp.hand, [10002120]);
        if let Some(a) = &reference {
            same_sample(&e, a);
        } else {
            reference = Some(e);
        }
    }
}

#[test]
fn spending_a_card_available_by_draw_and_public_grant_hides_its_origin() {
    use swb_core::env::PLAY_OFFSET;
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for (source, grant) in [(10101120, 10001210), (10931310, 10031320)] {
        let mut e = build(
            &serde_json::from_value(serde_json::json!({
                "turn":17,"first":0,
                "me":{"class_id":3,"pp":9,"max_pp":9,"turns_started":9,
                    "hand":[source,grant],"deck":[10001110,10001110]},
                "opp":{"class_id":1,"turns_started":8,"deck_count":10}
            }))
            .unwrap(),
        )
        .unwrap();
        e.step(PLAY_OFFSET).unwrap();
        if source == 10101120 {
            destroy_first(&mut e);
        }
        assert_eq!(e.core.p(0).hand[0].origin, CardOrigin::Deck);
        assert_eq!(e.core.p(0).hand[1].origin, CardOrigin::Generated);
        let mut added = e.clone();
        e.step(PLAY_OFFSET).unwrap();
        added.step(PLAY_OFFSET + 1).unwrap();
        assert!(observations(&mut e, 1) == observations(&mut added, 1));
        same_sample(&e, &added);
        if source == 10101120 {
            for env in [&mut e, &mut added] {
                let id = env.core.p(0).board[0].entity_id();
                env.core.destroy_amulet(id, Some(0)).unwrap();
                env.core.stabilize().unwrap();
            }
            assert!(observations(&mut e, 1) == observations(&mut added, 1));
            same_sample(&e, &added);
        }
        assert!(view(&e, 0, 0).unwrap().me.graveyard_info.last().unwrap().origin.is_none());
        assert!(view(&added, 0, 0).unwrap().me.graveyard_info.last().unwrap().origin.is_some());
        let restored = build(&view(&added, 0, 0).unwrap()).unwrap();
        assert_eq!(view(&restored, 1, 0).unwrap().opp, view(&added, 1, 0).unwrap().opp);
    }
}

#[test]
fn separately_allocated_public_discounts_on_identical_spells_do_not_hide_the_survivor() {
    use swb_core::env::{EVOLVE_OFFSET, PLAY_OFFSET};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut e = build(
        &serde_json::from_value(serde_json::json!({
            "turn":17,"first":0,
            "me":{"class_id":3,"pp":9,"max_pp":9,"turns_started":9,"evo":1,
                "hand":[10833110],"deck":[10001110,10001110]},
            "opp":{"class_id":1,"turns_started":8,"deck_count":10}
        }))
        .unwrap(),
    )
    .unwrap();
    for act in [PLAY_OFFSET, EVOLVE_OFFSET] {
        e.step(act).unwrap();
    }
    assert!(e.core.p(0).hand.iter().all(|c| c.current_cost() == 0));
    let mut other = e.clone();
    e.step(PLAY_OFFSET).unwrap();
    other.step(PLAY_OFFSET + 1).unwrap();
    same_sample(&e, &other);
    let spec = view(&e, 1, 0).unwrap();
    assert_eq!(spec.opp.hand, [90031310]);
    for (env, viewer) in [(e, 1), (build(&spec).unwrap(), 0)] {
        let w = determinize(&env, viewer, &Belief::Pool(HashMap::new()), &mut Rng::new(9)).unwrap();
        assert_eq!(w.core.p(1 - viewer).hand[0].current_cost(), 0);
    }
}

#[test]
fn a_cost_filtered_hand_transform_does_not_reveal_an_earlier_private_selection() {
    use swb_core::env::{END_TURN, PLAY_OFFSET};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for (spell, targets) in [(10333310, [10011110, 10011120]), (10243310, [10111120, 10111140])] {
        let mut before = None;
        let mut after = None;
        for choice in 0..2 {
            let mut e=build(&serde_json::from_value(serde_json::json!({
                "turn":17,"first":0,
                "me":{"class_id":1,"pp":9,"max_pp":9,"turns_started":9,
                    "hand":[spell,targets[0],targets[1],10114120,10211120,10012110],
                    "hand_info":[{},{"public_known":true},{"public_known":true},{},{"public_known":true},{"public_known":true}],
                    "deck":[10001110,10001110]},
                "opp":{"class_id":3,"turns_started":8,"deck_count":10}
            })).unwrap()).unwrap();
            e.step(PLAY_OFFSET).unwrap();
            let eid = e.core.p(0).hand[choice].entity_id;
            let opt = e
                .core
                .state
                .pending_choice()
                .unwrap()
                .options
                .iter()
                .find(|o| o.entity_id == Some(eid))
                .unwrap()
                .option_id
                .clone();
            e.core.choose(0, &opt).unwrap();
            e.core.stabilize().unwrap();
            for _ in 0..2 {
                e.step(END_TURN).unwrap();
            }
            if let Some(a) = &before {
                same_sample(&e, a);
            } else {
                before = Some(e.clone());
            }
            let mut rebuilt = build(&view(&e, 0, 0).unwrap()).unwrap();
            for env in [&mut e, &mut rebuilt] {
                env.step(PLAY_OFFSET + 2).unwrap();
                let changed = if spell == 10333310 { 1 - choice } else { choice };
                assert_eq!(env.core.p(0).hand[changed].card_id(), 90014310);
                assert_eq!(env.core.p(0).hand[1 - changed].card_id(), targets[1 - changed]);
                let hand = &env.core.p(0).hand;
                assert!(hand[2].public_known && hand[2].card_id() == 10211120);
                assert_eq!(hand[3].card_id(), 90014310);
                assert!(hand[3].public_known, "definite transform remains deducible");
                if let Some(a) = &after {
                    same_sample(env, a);
                } else {
                    after = Some(env.clone());
                }
            }
        }
    }
}

#[test]
fn a_known_homework_cannot_disclose_the_private_recipient_of_a_boost() {
    use swb_core::env::PLAY_OFFSET;
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for n in [0, 1, 2, 3] {
        let mut original = build(
            &serde_json::from_value(serde_json::json!({
                "turn":17,"first":0,
                "me":{"class_id":3,"pp":9,"max_pp":9,"turns_started":9,
                    "hand":[10131310,10133310,10131110],
                    "hand_info":[{},{"public_known":true},{"public_known":true}],"deck":[10001110,10001110]},
                "opp":{"class_id":1,"turns_started":8,"deck_count":10}
            }))
            .unwrap(),
        )
        .unwrap();
        boost_hand(&mut original, n);
        let mut other = original.clone();
        for (e, index) in [(&mut original, 0), (&mut other, 1)] {
            e.step(PLAY_OFFSET).unwrap();
            let eid = e.core.p(0).hand[index].entity_id;
            let opt = e
                .core
                .state
                .pending_choice()
                .unwrap()
                .options
                .iter()
                .find(|o| o.entity_id == Some(eid))
                .unwrap()
                .option_id
                .clone();
            e.core.choose(0, &opt).unwrap();
            e.core.stabilize().unwrap();
            if n < 3 {
                assert!(e.core.p(0).hand[0].public_known);
                *e = build(&view(e, 0, 0).unwrap()).unwrap();
                boost_hand(e, 1);
            }
            assert_eq!(e.core.p(0).hand[0].public_known, n < 2);
            assert!(e.core.p(0).hand[1].public_known);
        }
        assert_eq!(original.core.p(0).hand[0].card_id(), if n >= 2 { 90033310 } else { 10133310 });
        assert_eq!(other.core.p(0).hand[0].card_id(), 10133310);
        assert!(observations(&mut original, 1) == observations(&mut other, 1));
        same_sample(&original, &other);
    }
}

#[test]
fn a_private_random_spell_transform_does_not_single_out_the_survivor() {
    use swb_core::env::PLAY_OFFSET;
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut same = None;
    let mut seen = std::collections::HashSet::new();
    for seed in 0..20 {
        let mut e=build(&serde_json::from_value(serde_json::json!({
            "turn":17,"first":0,"seed":seed,
            "me":{"class_id":3,"pp":9,"max_pp":9,"turns_started":9,
                "hand":[10334120,90014320,90014310,10001110],"hand_info":[{},{"public_known":true},{"public_known":true},{"public_known":true}],
                "deck":[10001110,10001110]},
            "opp":{"class_id":1,"turns_started":8,"deck_count":10}
        })).unwrap()).unwrap();
        e.step(PLAY_OFFSET).unwrap();
        let hand = &e.core.p(0).hand;
        let j = hand.iter().position(|c| c.card_id() == 90034310).unwrap();
        seen.insert(j);
        assert_eq!(hand[j].cost(), 0);
        let spec = view(&e, 1, 0).unwrap();
        assert_eq!(spec.opp.known_hand.len(), 1);
        assert_eq!(spec.opp.known_hand[0].card, 10001110);
        if let Some(a) = &same {
            same_sample(&e, a);
        } else {
            same = Some(e);
        }
    }
    assert_eq!(seen.len(), 2);
}

fn two_public_puppets(engage: bool, slot: usize, hidden: bool) -> Env {
    use swb_core::env::{CHOICE_OFFSET, END_TURN, EVOLVE_OFFSET, PLAY_OFFSET};
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut hand = vec![10172120, 10071120];
    if !engage {
        hand.push(10272110);
    }
    if hidden {
        hand.push(90071120);
    }
    let board = if engage { serde_json::json!([{"kind":"amulet","card":10602210}]) } else { serde_json::json!([]) };
    let mut e = build(
        &serde_json::from_value(serde_json::json!({
            "turn":15,"first":0,
            "me":{"class_id":7,"pp":8,"max_pp":8,"turns_started":8,"hand":hand,"board":board,"deck":[10001110,10001110]},
            "opp":{"class_id":3,"turns_started":7,"deck_count":12}
        }))
        .unwrap(),
    )
    .unwrap();
    for _ in 0..2 {
        e.step(PLAY_OFFSET).unwrap();
    }
    assert_eq!(view(&e, 1, 0).unwrap().opp.known_hand.len(), 2);
    e.step(if engage { EVOLVE_OFFSET } else { PLAY_OFFSET }).unwrap();
    e.step(CHOICE_OFFSET + slot).unwrap();
    e.step(END_TURN).unwrap();
    e
}

#[test]
fn a_private_transform_of_a_known_puppet_cannot_expose_its_target() {
    for engage in [false, true] {
        for extra in [false, true] {
            let mut a = two_public_puppets(engage, 0, extra);
            let mut b = two_public_puppets(engage, 1, extra);
            assert_ne!(view(&a, 0, 0).unwrap().me.hand, view(&b, 0, 0).unwrap().me.hand);
            assert!(observations(&mut a, 1) == observations(&mut b, 1), "engage={engage}, extra={extra}");
            same_sample(&a, &b);
            if extra {
                same_sample(&a, &two_public_puppets(engage, 2, true));
            }
        }
    }
}

#[test]
fn one_surviving_puppet_in_every_sample_even_after_rotation() {
    for engage in [false, true] {
        let a = two_public_puppets(engage, 0, false);
        let b = two_public_puppets(engage, 1, false);
        let belief = Belief::Pool(HashMap::from([(7, vec![card(10001110); 40])]));
        for (env, who) in
            [(a.clone(), 1), (build(&view(&b, 0, 8).unwrap()).unwrap(), 1), (build(&view(&a, 1, 9).unwrap()).unwrap(), 0)]
        {
            let mut seen = [false; 2];
            for seed in 0..64 {
                let sample = determinize(&env, who, &belief, &mut Rng::new(seed)).unwrap();
                let again = determinize(&sample, who, &belief, &mut Rng::new(seed)).unwrap();
                for e in [&sample, &again] {
                    let h = &e.core.p(1 - who).hand;
                    assert_eq!(h.len(), 2);
                    let left = h[0].card_id() == 90071110;
                    let right = h[1].card_id() == 90071120;
                    assert_ne!(left, right, "{:?}", view(e, 1 - who, 0).unwrap().me.hand);
                    seen[left as usize] = true;
                    if !engage {
                        assert_eq!(h[left as usize].card_id(), 90072130);
                    }
                }
            }
            assert_eq!(seen, [true, true]);
        }
    }
}

#[test]
fn a_private_transform_does_not_name_the_target_hand_slot_when_sampling() {
    let mut a = game(A);
    let mut b = a.clone();
    a.core.transform_hand_card(0, 0, card(10001110), false);
    b.core.transform_hand_card(0, 1, card(10001110), false);
    same_sample(&a, &b);
}

#[test]
fn visible_discount_on_a_public_addition_survives_sampling() {
    let mut e = game(10922310); // 燃尽之缘 returns as a new 1-cost card.
    e.core.pm(0).mana = 3;
    e.core.summon_follower_to_board(1, card(10001110), "play", CardOrigin::Deck).unwrap();
    e.core.play_card(0, "normal").unwrap();
    if let Some(req) = e.core.state.pending_choice() {
        let id = req.options[0].option_id.clone();
        e.core.choose(0, &id).unwrap();
    }
    e.core.stabilize().unwrap();
    let belief = Belief::Pool(HashMap::from([(3, vec![card(A); 40])]));
    let restored = |seat| {
        let spec = view(&e, seat, 7).unwrap();
        build(&serde_json::from_str(&serde_json::to_string(&spec).unwrap()).unwrap()).unwrap()
    };
    for (mut branch, owner) in [(e.clone(), 0), (restored(0), 0), (restored(1), 1)] {
        for pass in 0..3 {
            let h = branch.core.p(owner).hand.last().unwrap();
            assert!(h.public_known);
            assert_eq!((h.card_id(), h.current_cost()), (10922310, 1), "owner {owner}, sample {pass}");
            branch = determinize(&branch, 1 - owner, &belief, &mut Rng::new(7)).unwrap();
        }
    }
}

#[test]
fn public_cost_evidence_changes_the_public_key_but_private_costs_do_not() {
    let mut e = game(10001110);
    e.core.pm(0).hand[1].public_known = true;
    let base = public_key(&e, 1);
    let mid = e.core.allocate_modifier_id();
    let h = &mut e.core.pm(0).hand[1];
    h.cost_modifiers.push(swb_core::state::CostModifier {
        modifier_id: mid,
        mode: swb_core::types::CostChangeMode::Add,
        amount: 2,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    assert_eq!(base, public_key(&e, 1));
    e.core.pm(0).hand[1].record_public_modifier(mid);
    assert_ne!(base, public_key(&e, 1));
    let restored = build(&view(&e, 1, 0).unwrap()).unwrap();
    assert_eq!(restored.core.p(1).hand[1].current_cost(), card(10001110).cost + 2);
}

#[test]
fn a_private_hand_target_cannot_change_the_public_cost_of_a_revealed_follower() {
    // 虚假的术式 can select either of two followers. Neither hand target
    // appears in the opposing action or event projection.
    for public in [true, false] {
        let mut x = game(10001110);
        let p = x.core.pm(0);
        p.mana = 4;
        p.hand[0] = Engine::make_hand_card(card(10333310), p.hand[0].entity_id, CardOrigin::Deck, None, &[]);
        p.hand[1].public_known = public;
        if !public {
            x.core.pm(0).hand[1].origin = CardOrigin::Generated;
            x.core.mark_private_copy(0, 1, vec![card(10001110)]);
        }
        let mut y = x.clone();
        for (e, i) in [(&mut x, 0), (&mut y, 1)] {
            e.core.play_card(0, "normal").unwrap();
            let id = e.core.p(0).hand[i].entity_id;
            let choice = e
                .core
                .state
                .pending_choice()
                .unwrap()
                .options
                .iter()
                .find(|o| o.entity_id == Some(id))
                .unwrap()
                .option_id
                .clone();
            e.core.choose(0, &choice).unwrap();
            e.core.stabilize().unwrap();
        }
        assert_eq!(x.core.p(0).hand[0].cost(), y.core.p(0).hand[0].cost() + 1);
        same_sample(&x, &y);
    }
}

#[test]
fn a_private_spellboost_threshold_must_not_reveal_homework_or_clear_other_evidence() {
    use swb_core::types::DeckFilter;
    for with_copy in [false, true] {
        let mut a = game(A);
        let p = a.core.pm(0);
        p.mana = 10;
        p.max_mana = 10;
        p.hand[0] = Engine::make_hand_card(card(10731310), p.hand[0].entity_id, CardOrigin::Deck, None, &[]);
        p.hand[0].public_known = true;
        a.core.record_public_tutor(0, &DeckFilter { card_type: Some("法术".into()), ..Default::default() });
        let mut b = a.clone();
        for (env, count) in [(&mut a, 3), (&mut b, 4)] {
            let h = &mut env.core.pm(0).hand[1];
            *h = Engine::make_hand_card(card(10133310), h.entity_id, CardOrigin::Deck, None, &[]);
            h.spellboost_count = count;
            if with_copy {
                h.origin = CardOrigin::Generated;
                env.core.mark_private_copy(0, 1, vec![card(10133310), card(B)]);
            }
            env.core.play_card(0, "normal").unwrap();
            env.core.stabilize().unwrap();
        }
        assert_eq!(a.core.p(0).hand[0].card_id(), 10133310);
        assert_eq!(b.core.p(0).hand[0].card_id(), 90033310);
        let x = view(&a, 1, 0).unwrap();
        let y = view(&b, 1, 0).unwrap();
        assert_eq!(a.core.public_tutors.len(), 1);
        assert_eq!(b.core.public_tutors.len(), 1);
        assert_eq!(x.opp.copy_constraints, y.opp.copy_constraints);
        assert!(observations(&mut a, 1) == observations(&mut b, 1));
        same_sample(&a, &b);
    }
}

#[test]
fn a_private_conditional_transform_does_not_disclose_whether_there_was_a_spell() {
    let mut x = game(10001110);
    let p = x.core.pm(0);
    p.mana = 9;
    p.hand[0] = Engine::make_hand_card(card(10334120), p.hand[0].entity_id, CardOrigin::Deck, None, &[]);
    let mut y = x.clone();
    y.core.pm(0).hand[1] =
        Engine::make_hand_card(card(10131310), y.core.p(0).hand[1].entity_id, CardOrigin::Deck, None, &[]);
    for e in [&mut x, &mut y] {
        e.core.play_card(0, "normal").unwrap();
        e.core.stabilize().unwrap();
    }
    assert_eq!(y.core.p(0).hand[0].card_id(), 90034310);
    assert_eq!(x.core.p(0).hand[0].card_id(), 10001110);
    same_sample(&x, &y);
}

fn boost_hand(e: &mut Env, count: i64) {
    e.core.spellboost_hand(0, count).unwrap();
    e.core.stabilize().unwrap();
}

#[test]
fn public_boosts_on_a_private_copy_depend_on_the_sample_not_the_hidden_card() {
    let mut x = private_copy(A);
    let mut y = x.clone();
    let eid = y.core.p(0).hand[0].entity_id;
    y.core.pm(0).hand[0] = Engine::make_hand_card(card(B), eid, CardOrigin::Generated, Some(CardOrigin::Deck), &[]);
    for e in [&mut x, &mut y] {
        e.core.mark_private_copy(0, 0, vec![card(A), card(B)]);
        boost_hand(e, 2);
    }
    same_sample(&x, &y);
    assert_eq!(x.core.p(0).hand[0].spellboost_count, 0);
    assert_eq!(y.core.p(0).hand[0].spellboost_count, 2);
    let belief = Belief::Pool(HashMap::from([(3, vec![card(A); 40])]));
    for (env, who) in
        [(x.clone(), 1), (build(&view(&x, 1, 2).unwrap()).unwrap(), 0), (build(&view(&x, 0, 2).unwrap()).unwrap(), 1)]
    {
        let mut seen = [false; 2];
        for seed in 0..32 {
            let w = determinize(&env, who, &belief, &mut Rng::new(seed)).unwrap();
            let h = &w.core.p(1 - who).hand[0];
            let eligible = h.card_id() == B;
            seen[eligible as usize] = true;
            assert_eq!(h.spellboost_count, if eligible { 2 } else { 0 });
        }
        assert_eq!(seen, [true; 2]);
    }
}

#[test]
fn boost_stats_follow_the_sampled_copy_without_disclosing_its_real_name() {
    let make = |cid| {
        let mut e = private_copy(A);
        let h = &mut e.core.pm(0).hand[0];
        *h = Engine::make_hand_card(card(cid), h.entity_id, CardOrigin::Generated, Some(CardOrigin::Deck), &[]);
        e.core.mark_private_copy(0, 0, vec![card(A), card(10131110), card(10434110)]);
        boost_hand(&mut e, 3);
        e
    };
    let a = make(A);
    let b = make(10131110);
    let c = make(10434110);
    same_sample(&a, &b);
    same_sample(&a, &c);
    let pool = Belief::Pool(HashMap::from([(3, vec![card(A); 40])]));
    for (env, viewer) in
        [(a.clone(), 1), (build(&view(&b, 1, 0).unwrap()).unwrap(), 0), (build(&view(&c, 0, 0).unwrap()).unwrap(), 1)]
    {
        let mut seen = std::collections::HashSet::new();
        for seed in 0..48 {
            let first = determinize(&env, viewer, &pool, &mut Rng::new(seed)).unwrap();
            let again = determinize(&first, viewer, &pool, &mut Rng::new(seed)).unwrap();
            for e in [&first, &again] {
                let h = &e.core.p(1 - viewer).hand[0];
                seen.insert(h.card_id());
                let n = if h.card_id() == A { 0 } else { 3 };
                assert_eq!(h.spellboost_count, n);
                assert_eq!(h.attack(), Some(h.definition.attack.unwrap() + n), "{}", h.card_id());
                assert_eq!(h.life(), Some(h.definition.life.unwrap() + n));
                assert_eq!(h.public_stat_modifiers().count(), 0);
            }
        }
        assert_eq!(seen.len(), 3);
    }
}

#[test]
fn repeated_resampling_deducts_pre_copy_counts_only_once() {
    let mut e = private_copy(B);
    let h = &mut e.core.pm(0).hand[0];
    h.spellboost_count = 6;
    h.evolutions_while_in_hand = 2;
    e.core.mark_private_copy(0, 0, vec![card(B)]);
    boost_hand(&mut e, 3);
    e.core.pm(0).hand[0].evolutions_while_in_hand += 1;
    let belief = Belief::Pool(HashMap::from([(3, vec![card(A); 40])]));
    for _ in 0..3 {
        e = determinize(&e, 1, &belief, &mut Rng::new(7)).unwrap();
        let h = &e.core.p(0).hand[0];
        assert_eq!((h.spellboost_count, h.evolutions_while_in_hand), (3, 1));
    }
}

#[test]
fn redrawing_a_private_copy_does_not_keep_the_actual_token_marker() {
    // The same two candidates are known to player 1. Only player 0 knows
    // which card the fanfare copied. Both actual outcomes are reachable.
    let mut root = game(10912120);
    root.core.pm(0).max_mana = 5;
    root.core.pm(0).mana = 5;
    let p = root.core.pm(1);
    p.hand.truncate(2);
    p.hand[0] = Engine::make_hand_card(card(10001110), p.hand[0].entity_id, CardOrigin::Deck, None, &[]);
    p.hand[1] = Engine::make_hand_card(card(90011110), p.hand[1].entity_id, CardOrigin::Token, None, &[]);
    p.hand[1].public_known = true;
    let mut worlds = HashMap::new();
    for seed in 0..16 {
        let mut e = root.clone();
        e.core.rng.seed(seed);
        e.core.play_card(0, "normal").unwrap();
        e.core.stabilize().unwrap();
        worlds.insert(e.core.p(0).hand.last().unwrap().card_id(), e);
    }
    let (a, b) = (&worlds[&10001110], &worlds[&90011110]);
    assert_eq!(view(a, 1, 0).unwrap(), view(b, 1, 0).unwrap());
    assert_eq!(public_key(a, 1), public_key(b, 1));
    let belief = Belief::Pool(HashMap::from([(3, vec![card(A); 40])]));
    for seed in 0..8 {
        let mut wa = determinize(a, 1, &belief, &mut Rng::new(seed)).unwrap();
        let mut wb = determinize(b, 1, &belief, &mut Rng::new(seed)).unwrap();
        assert_eq!(
            view(&wa, 0, 0).unwrap().me.hand_info.last(),
            view(&wb, 0, 0).unwrap().me.hand_info.last(),
            "seed {seed}"
        );
        for w in [&mut wa, &mut wb] {
            let hi = w.core.p(0).hand.len() - 1;
            w.core.play_card(hi as i64, "normal").unwrap();
            w.core.stabilize().unwrap();
        }
        assert_eq!(public_key(&wa, 1), public_key(&wb, 1));
        assert!(observations(&mut wa, 1) == observations(&mut wb, 1));
    }
}

#[test]
fn even_a_face_down_graveyard_card_has_a_private_banish_record() {
    for seat in [0, 1] {
        let mut e = game(A);
        e.core.send_to_graveyard(seat, card(A), "overdraw", None, CardOrigin::Deck, None);
        e.core.send_to_graveyard(seat, card(B), "overdraw", None, CardOrigin::Deck, None);
        e.core.stabilize().unwrap();
        e.core.record_events = true;
        let op = bundle().operations_for(999103, Trigger::Fanfare).clone();
        e.core.start_effects(card(10002120), None, op, seat, "test", Default::default()).unwrap();
        e.core.stabilize().unwrap();
        assert!(e.core.p(seat).graveyard.is_empty());
        let lost = e.core.p(seat).banished.iter().map(|c| c.card_id).collect::<Vec<_>>();
        assert_eq!(lost.len(), 2);
        let log = e.core.recorded_events.iter().filter(|r| r.kind == "card_banished").collect::<Vec<_>>();
        assert_eq!(log.iter().map(|r| r.card_id.unwrap()).collect::<Vec<_>>(), lost);
        assert!(log
            .iter()
            .all(|r| !r.card_public && r.seat == seat && r.cause.as_deref() == Some("banish_from_graveyard")));
        assert!(e.core.public_banished.is_empty());
        assert_eq!(view(&e, 1 - seat, 1).unwrap().opp.banished_hidden, 2);
    }
}

#[test]
fn private_deck_banish_and_transform_are_not_reveals() {
    use swb_core::types::{EffectKind, Op, OpRef, Ops, TargetKind};
    let mut a = game(A);
    let mut b = game(B);
    for e in [&mut a, &mut b] {
        let op = Op::new(EffectKind::BanishDeckDuplicates, TargetKind::OwnLeader);
        e.core.record_events = true;
        e.core.start_effects(card(10002120), None, Ops::from(vec![OpRef::new(op)]), 0, "test", Default::default()).unwrap();
        assert!(!e.core.p(0).banished.is_empty());
        let removed = e.core.recorded_events.iter().filter(|r| r.kind == "card_banished").collect::<Vec<_>>();
        assert_eq!(removed.len(), e.core.p(0).banished.len());
        assert!(removed.iter().all(|r| !r.card_public && r.cause.as_deref() == Some("deck")));
        e.core.transform_hand_card(0, 0, card(10032310), false);
        assert!(revealed(e, 0).is_empty());
        assert!(view(e, 1, 7).unwrap().opp.banished.is_empty());
        assert_eq!(view(e, 0, 7).unwrap().me.banished.len(), e.core.p(0).banished.len());
    }
    assert_eq!(view(&a, 1, 7).unwrap(), view(&b, 1, 7).unwrap());
    let belief = Belief::Pool(HashMap::from([(3, vec![card(10032310); 40])]));
    let w1 = determinize(&a, 1, &belief, &mut Rng::new(41)).unwrap();
    let w2 = determinize(&b, 1, &belief, &mut Rng::new(41)).unwrap();
    assert_eq!(view(&w1, 0, 7).unwrap().me.banished, view(&w2, 0, 7).unwrap().me.banished);
    assert_eq!(view(&w1, 0, 7).unwrap().me.banished.len(), a.core.p(0).banished.len());
    assert_eq!(view(&w1, 1, 7).unwrap(), view(&a, 1, 7).unwrap());
}

#[test]
fn public_history_roundtrip_preserves_old_turns_banish_causes_and_predicates() {
    use swb_core::state::DeathCause;
    use swb_core::types::DeckFilter;
    let mut e = game(10001110);
    let p = e.core.pm(0);
    p.max_mana = 7;
    p.mana = 7;
    p.hand[1] = Engine::make_hand_card(card(10002210), p.hand[1].entity_id, CardOrigin::Deck, None, &[]);
    let play = Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "normal".into() };
    e.core.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "enhance_4".into() }).unwrap();
    let id = e.core.p(0).board[0].entity_id();
    swb_core::state::hist_mut(&mut e.core.pm(0).banished).push(card(B)); // A hidden hand banish is absent from both public logs.
    e.core.banish_board_entity(id, 0, Some(DeathCause::ReturnToHand)).unwrap();
    e.core.resolve_event_queue().unwrap();
    e.core.apply(&play).unwrap(); // Adventurer's Guild, filtered draw.
    let filter = DeckFilter {
        card_type: Some("随从".into()),
        class_id: Some(0),
        costs: vec![2, 3],
        card_id: Some(10001110),
        card_ids: vec![10001110, 10001120],
        card_name: Some(card(10001110).name.clone()),
        life_min: Some(1),
        life_max: Some(3),
        base_cost: true,
        ..Default::default()
    };
    e.core.record_public_tutor(0, &filter);
    assert_eq!(e.core.public_tutors.len(), 2);
    for who in [0, 1] {
        if who == 1 {
            e.core.apply(&Command::EndTurn { player_index: 0 }).unwrap();
        }
        let spec = view(&e, who, 4).unwrap();
        let data = serde_json::to_vec(&spec).unwrap();
        let mut copy = build(&serde_json::from_slice(&data).unwrap()).unwrap();
        assert_eq!(view(&copy, 0, 4).unwrap(), spec);
        assert_eq!(copy.core.public_banished.len(), 1);
        assert_eq!(copy.core.public_banished[0].cause, 3);
        assert_eq!(copy.core.public_tutors.len(), 2);
        let mut actual = e.clone();
        assert!(observations(&mut actual, who) == observations(&mut copy, 0), "seat {who}");
        for env in [&mut actual, &mut copy] {
            let owner = env.core.public_tutors[0].owner;
            for n in [1, 0] {
                env.core.discharge_public_tutor(owner, card(10001110), Some(2), Some(1), true);
                assert_eq!(env.core.public_tutors.len(), n);
            }
        }
    }
}

#[test]
fn exposing_a_fuser_is_public_evidence_even_without_playing_it() {
    let mut e = game(10933110);
    let fuser = e.core.p(0).hand[0].entity_id;
    let mat = e.core.p(0).hand[1].entity_id;
    e.core.begin_fusion(fuser).unwrap();
    for id in [format!("hand:{mat}"), "fusion:confirm".to_string()] {
        e.core.resolve_fusion_choice(&id, e.core.state.pending_choice().cloned().unwrap()).unwrap();
    }
    let original = view(&e, 1, 0).unwrap().opp.revealed;
    assert_eq!(original, vec![10933110]);
    let own = build(&view(&e, 0, 0).unwrap()).unwrap();
    assert_eq!(view(&own, 1, 0).unwrap().opp.revealed, original);
    let mut blank = e.clone();
    blank.core.pm(0).revealed_cards = Default::default();
    assert_ne!(public_key(&blank, 1), public_key(&e, 1));
}

#[test]
fn playing_a_known_derivative_cannot_create_new_deck_evidence_on_rotation() {
    let mut e = game(A);
    let p = e.core.pm(0);
    p.mana = 10;
    p.hand[0].origin = CardOrigin::Generated;
    p.hand[0].public_known = true;
    e.core.play_card(0, "normal").unwrap();
    assert!(view(&e, 1, 0).unwrap().opp.revealed.is_empty());
    let own = build(&view(&e, 0, 0).unwrap()).unwrap();
    assert!(view(&own, 1, 0).unwrap().opp.revealed.is_empty());
}

#[test]
fn visible_cards_stay_revealed_across_resampling_and_reload() {
    let mut e = game(A);
    e.core.pm(0).mana = 10;
    e.core.play_card(0, "normal").unwrap();
    let id = e.core.p(0).board[0].entity_id();
    e.core.banish_board_entity(id, 0, None).unwrap();
    let v = view(&e, 1, 4).unwrap();
    assert_eq!(v.opp.banished, vec![A]);
    assert_eq!(v.opp.revealed, vec![A]);
    let belief = Belief::Pool(HashMap::from([(3, vec![card(B); 40])]));
    let sample = determinize(&e, 1, &belief, &mut Rng::new(55)).unwrap();
    assert_eq!(view(&sample, 1, 4).unwrap().opp.revealed, vec![A]);
    let copy = view(&build(&v).unwrap(), 0, 4).unwrap();
    assert_eq!(copy.opp.banished, vec![A]);
    assert_eq!(copy.opp.revealed, vec![A]);
}

#[test]
fn seeded_public_sample_is_independent_of_actual_draw_order_and_private_deck_copies() {
    use swb_core::types::{EffectKind, Op, OpRef, Ops, TargetKind};
    let mut a = game(A);
    a.core.pm(0).deck = vec![DeckEntry::plain(card(A)), DeckEntry::plain(card(B))].into();
    let mut b = a.clone();
    b.core.pm(0).deck.reverse();
    for e in [&mut a, &mut b] {
        let mut op = Op::new(EffectKind::CopyRandomEnemyDeckToHand, TargetKind::OwnLeader);
        op.amount = 1;
        e.core.start_effects(card(10002120), None, Ops::from(vec![OpRef::new(op)]), 1, "copy", Default::default()).unwrap();
    }
    assert_eq!(view(&a, 0, 43).unwrap(), view(&b, 0, 43).unwrap());
    let belief = Belief::Pool(HashMap::from([(1, vec![card(10002120); 40])]));
    for seed in 0..12 {
        let w1 = determinize(&a, 0, &belief, &mut Rng::new(seed)).unwrap();
        let w2 = determinize(&b, 0, &belief, &mut Rng::new(seed)).unwrap();
        assert_eq!(w1.core.p(0).deck, w2.core.p(0).deck);
        assert_eq!(w1.core.p(1).hand.last().unwrap().card_id(), w2.core.p(1).hand.last().unwrap().card_id());
    }
}

#[test]
fn unseen_deck_and_hand_modifiers_do_not_transfer_to_the_sampled_cards() {
    let plain = game(A);
    let belief = Belief::Pool(HashMap::from([(3, vec![card(B); 40])]));
    for zone in ["hand", "deck"] {
        let mut altered = plain.clone();
        let p = altered.core.pm(0);
        if zone == "hand" {
            p.hand[0].spellboost_count = 6;
            p.hand[0].effect_destroy_immunity = true;
            p.hand[0].add_keyword(swb_core::kw::Rt::Storm, swb_core::state::ModifierLifetime::PERMANENT);
        } else {
            p.deck[0].mods.get_or_insert_with(Default::default).spellboost_count = 5;
        }
        assert_eq!(view(&plain, 1, 0).unwrap(), view(&altered, 1, 0).unwrap());
        let a = determinize(&plain, 1, &belief, &mut Rng::new(77)).unwrap();
        let b = determinize(&altered, 1, &belief, &mut Rng::new(77)).unwrap();
        let cost = |e: &Env| (e.core.p(0).hand[0].cost(), e.core.p(0).deck[0].cost());
        assert_eq!(cost(&a), cost(&b), "{zone}");
        assert_eq!(view(&a, 0, 0).unwrap(), view(&b, 0, 0).unwrap());
    }
}

#[test]
fn private_deck_modifier_allocation_order_does_not_control_the_sampled_draw() {
    use swb_core::state::CostModifier;
    let mut a = game(B);
    a.core.pm(0).deck.truncate(2);
    for (i, d) in a.core.pm(0).deck.iter_mut().enumerate() {
        d.mods.get_or_insert_with(Default::default).cost_modifiers.push(CostModifier {
            modifier_id: i as i64 + 1,
            mode: swb_core::types::CostChangeMode::Subtract,
            amount: i as i64 + 1,
            lifetime: swb_core::state::ModifierLifetime::PERMANENT,
        });
    }
    let mut b = a.clone();
    b.core.pm(0).deck.reverse();
    for (i, d) in b.core.pm(0).deck.iter_mut().enumerate() {
        d.mods.as_mut().unwrap().cost_modifiers[0].modifier_id = i as i64 + 1;
    }
    assert_eq!(view(&a, 0, 0).unwrap(), view(&b, 0, 0).unwrap());
    assert_eq!(public_key(&a, 0), public_key(&b, 0));
    let next = |env| {
        let w = determinize(env, 0, &Belief::Pool(Default::default()), &mut Rng::new(27)).unwrap();
        w.core.p(0).deck.last().unwrap().cost()
    };
    assert_eq!(next(&a), next(&b));
}

#[test]
fn deck_order_with_different_versions_of_one_card_is_not_public() {
    let mut a = game(B);
    a.core.pm(0).deck[0].mods.get_or_insert_with(Default::default).spellboost_count = 3;
    let mut b = a.clone();
    b.core.pm(0).deck.reverse();
    for viewer in [0, 1] {
        assert_eq!(view(&a, viewer, 13).unwrap(), view(&b, viewer, 13).unwrap());
        assert_eq!(public_key(&a, viewer), public_key(&b, viewer));
    }
    let spec = view(&a, 0, 13).unwrap();
    assert!(view(&a, 1, 13).unwrap().opp.deck_info.is_empty());
    let copy = build(&spec).unwrap();
    let costs: Vec<_> = copy.core.p(0).deck.iter().map(DeckEntry::cost).collect();
    assert_eq!(costs.iter().filter(|&&v| v == 7).count(), 1);
    assert_eq!(costs.iter().filter(|&&v| v == 10).count(), costs.len() - 1);
}
