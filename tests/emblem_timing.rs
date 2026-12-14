#![cfg(feature = "search")]

//! A recurring turn-start effect keeps its acquisition order on the final tick.
use swb_core::bundle::{bundle, load_bundle};
use swb_core::env::{
    validate_constructed_deck, Env, CHOICE_OFFSET, END_TURN, EVOLVE_OFFSET, MAX_SPECIAL_MODES, MODE_PLAY_OFFSET,
    PLAY_OFFSET,
};
use swb_core::state::{Amulet, BoardCard, CardOrigin};

const ONION: &str = "rejected_artes_bergent";
const FAIRY: &str = "wings_queen_titania";
const MOUSE: &str = "untamed_testimony";
const WHEEL: &str = "slaus_negative_wheel";
const RABBIT: &str = "lapinette_calamity_of_desolation";
const HEAL: &str = "fruitless_testimony";
const ZOE: &str = "zoe_dazzling_hope";

fn stone(e: &mut Env, pi: i64, countdown: i64) {
    let id = e.core.state.allocate_entity_id();
    let mut a = Amulet::new(bundle().card(10062210).unwrap(), id, CardOrigin::Deck).with_oid(e.core.new_oid());
    a.countdown = Some(countdown);
    e.core.pm(pi).board.push(BoardCard::Amulet(a));
}

fn filler(e: &mut Env, pi: i64, count: usize) {
    for _ in 0..count {
        e.core.summon_follower_to_board(pi, bundle().card(10001110).unwrap(), "effect_summon", CardOrigin::Deck).unwrap();
    }
    e.core.stabilize().unwrap();
}

#[test]
fn the_turn_start_summon_precedes_the_statue_but_the_entry_ability_follows_it() {
    // Local history 230151-247145, step 60. The statue is at one.
    // PutToken (rabbit), SetCountdown, RemoveCard (statue), SkillEvolve,
    // PutToken (falcon), draw. Check the last and penultimate crest ticks.
    for pi in [0, 1] {
        for ticks in [1, 2] {
            let mut e = game(pi, 6);
            stone(&mut e, pi, 1);
            filler(&mut e, pi, 1);
            crest(&mut e, pi, RABBIT, Some(ticks));
            e.core.record_events = true;
            e.step(END_TURN).unwrap();
            let events: Vec<_> = e
                .core
                .recorded_events
                .iter()
                .filter(|r| matches!(r.kind, "follower_summoned" | "amulet_destroyed" | "follower_evolved" | "card_drawn"))
                .map(|r| r.kind)
                .collect();
            assert_eq!(
                events,
                ["follower_summoned", "amulet_destroyed", "follower_evolved", "follower_summoned", "card_drawn"]
            );
            let p = e.core.p(pi);
            assert_eq!(p.board.iter().map(|u| u.definition().card_id).collect::<Vec<_>>(), [10001110, 90061140, 90061110]);
            assert_eq!(p.emblems.len(), (ticks - 1) as usize);
            assert!(p.board[1].as_unit().unwrap().evolved);
        }
    }
}

#[test]
fn an_expiring_statue_cannot_free_a_slot_for_an_earlier_summon() {
    for pi in [0, 1] {
        for ticks in [1, 2] {
            let mut e = game(pi, 6);
            stone(&mut e, pi, 1);
            filler(&mut e, pi, 4);
            crest(&mut e, pi, RABBIT, Some(ticks));
            e.step(END_TURN).unwrap();
            let p = e.core.p(pi);
            assert_eq!(p.board.len(), 5);
            assert_eq!(p.board[4].definition().card_id, 90061110);
            assert_eq!(p.emblems.len(), (ticks - 1) as usize);
        }
    }
}

#[test]
fn crest_last_words_can_use_a_slot_freed_by_countdown() {
    // 29bddea, step 77: RemoveCrest, SetCountdown, PutToken, SkillEvolve.
    for pi in [0, 1] {
        let mut e = game(pi, 6);
        stone(&mut e, pi, 1);
        filler(&mut e, pi, 4);
        crest(&mut e, pi, ZOE, Some(1));
        e.step(END_TURN).unwrap();
        let p = e.core.p(pi);
        assert_eq!(p.board.len(), 5);
        assert_eq!(p.board[4].definition().card_id, 10864120);
        assert!(p.board[4].as_unit().unwrap().evolved);
        assert!(p.emblems.is_empty());
    }
}

#[test]
fn a_choice_at_each_start_boundary_resumes_without_skipping_or_replaying_a_tick() {
    use swb_core::types::{EffectKind, Op, OpRef, Ops, TargetKind};
    for pi in [0, 1] {
        for timing in ["turn_start", "amulet_destroyed", "follower_summoned"] {
            let mut e = game(pi, 6);
            stone(&mut e, pi, 1);
            stone(&mut e, pi, 3);
            filler(&mut e, 1 - pi, 1);
            crest(&mut e, pi, RABBIT, Some(1));
            crest(&mut e, pi, ZOE, Some(1));
            // Inject a target choice at each point in the same setup.
            let mut def = (*bundle().emblem_def(FAIRY).unwrap()).clone();
            let mut op = Op::new(EffectKind::DamageUnit, TargetKind::EnemyUnit);
            op.amount = 1;
            def.triggers[0].operations = Ops::from(vec![OpRef::new(op)]);
            def.triggers[0].trigger = timing.into();
            def.triggers[0].once_per_turn = true;
            let src = bundle().card(def.source_card_id).unwrap();
            e.core.add_emblem_to_player(pi, Box::leak(Box::new(def)), src).unwrap();
            e.step(END_TURN).unwrap();
            let req = e.core.state.pending_choice().expect(timing);
            assert_eq!(req.player_index, pi);
            assert_eq!(e.core.suspended_action(), Some("turn_start"));
            assert_eq!(e.core.p(pi).hand.len(), 0);
            let mut e = e.clone();
            e.step(CHOICE_OFFSET).unwrap();
            let p = e.core.p(pi);
            assert_eq!(
                p.board.iter().map(|u| u.definition().card_id).collect::<Vec<_>>(),
                [10062210, 90061140, 10864120, 90061110],
                "{timing}"
            );
            assert_eq!(p.board[0].as_amulet().unwrap().countdown, Some(2));
            assert_eq!(p.hand.len(), 1);
            assert_eq!(p.emblems.len(), 1);
            assert_eq!(e.core.p(1 - pi).board[0].as_unit().unwrap().health, 1);
            assert!(e.core.resolution().deferred_start_summons.is_none());
            assert!(e.core.suspended_action().is_none());
            assert!(e.core.state.effect_stack().is_empty());
            assert!(e.core.state.event_queue().is_empty());
            assert!(e.core.resolution().deferred_death_batches.is_empty());
            assert!(e.core.suspended_event_count() == 0);
        }
    }
}

#[test]
fn an_entry_evolution_is_too_late_to_open_this_turns_sandalphon_window() {
    // Keep the existing eligibility check before recurring crest effects.
    for pi in [0, 1] {
        for previous in [5, 6] {
            let mut e = game(pi, 6);
            let p = e.core.pm(pi);
            p.followers_evolved_this_match = previous;
            p.deck[0].card = bundle().card(10404110).unwrap();
            crest(&mut e, pi, RABBIT, Some(2));
            e.step(END_TURN).unwrap();
            let p = e.core.p(pi);
            assert_eq!(p.followers_evolved_this_match, previous + 1);
            assert_eq!(p.hand.iter().any(|c| c.card_id() == 10404110), previous == 6);
            assert_eq!(p.deck.iter().any(|c| c.card.card_id == 10404110), previous == 5);
            e.step(END_TURN).unwrap();
            e.step(END_TURN).unwrap();
            let p = e.core.p(pi);
            // An earlier invocation may have been banished by this rabbit.
            assert!(p.deck.iter().all(|c| c.card.card_id != 10404110));
            if previous == 5 {
                assert!(p.hand.iter().any(|c| c.card_id() == 10404110));
            }
        }
    }
}

#[test]
fn sandalphon_requires_both_the_threshold_and_the_card_in_the_deck() {
    // 205942-2 and 210500-7: the opening of the next turn shows an
    // invocation, crest, return and draw. Test the deck hypothesis apart
    // from the public replay, whose hidden opponent library is unknown.
    for pi in [0, 1] {
        for copies in 0..=3 {
            for evolutions in [5, 6, 7] {
                let mut e = game(pi, 7);
                let p = e.core.pm(pi);
                p.followers_evolved_this_match = evolutions;
                p.cooperation = 16;
                let before = p.deck.len();
                for entry in &mut p.deck[..copies] {
                    entry.card = bundle().card(10404110).unwrap();
                }
                e.core.record_events = true;
                e.step(END_TURN).unwrap();
                let p = e.core.p(pi);
                let invoked = usize::from(evolutions >= 6 && copies != 0);
                assert_eq!(p.cooperation, 16 + invoked as i64);
                assert_eq!(p.deck.len(), before - 1 - invoked);
                assert_eq!(p.hand.len(), 1 + invoked);
                assert_eq!(p.hand.iter().filter(|h| h.card_id() == 10404110).count(), invoked);
                assert_eq!(p.emblems.iter().filter(|x| x.source_card_id() == 10404110).count(), invoked);
                assert!(p.board.is_empty());
                let order: Vec<_> = e
                    .core
                    .recorded_events
                    .iter()
                    .filter(|r| matches!(r.kind, "follower_summoned" | "card_returned_to_hand" | "card_drawn"))
                    .map(|e| e.kind)
                    .collect();
                if invoked == 1 {
                    assert_eq!(order, ["follower_summoned", "card_returned_to_hand", "card_drawn"]);
                } else {
                    assert_eq!(order, ["card_drawn"]);
                }
            }
        }
    }
}

#[test]
fn constructed_statue_and_lapinette_compete_for_the_fifth_slot() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut ids = vec![];
    for cid in [
        10062210, 10001110, 11064110, 10502110, 10503310, 10504110, 10562110, 10562120, 10563110, 10564120, 10601120,
        10603110, 10604110,
    ] {
        ids.extend([cid; 3]);
    }
    ids.push(10663110);
    let deck = validate_constructed_deck(&ids, 6).unwrap();
    for (seed, pi, turn) in [(7, 1, 5), (86, 0, 5), (90, 1, 6), (103, 0, 6)] {
        let mut e = Env::new(deck.clone(), 6, deck.clone(), 6, seed);
        e.reset(seed).unwrap();
        e.step(CHOICE_OFFSET).unwrap();
        e.step(CHOICE_OFFSET).unwrap();
        while e.core.turn() < turn {
            e.step(END_TURN).unwrap();
        }
        for id in [10062210, 10001110, 10001110, 11064110] {
            assert_eq!(e.decision_player(), pi);
            let i = e.core.p(pi).hand.iter().position(|c| c.card_id() == id).unwrap();
            let action = if id == 10001110 { MODE_PLAY_OFFSET + i * MAX_SPECIAL_MODES } else { PLAY_OFFSET + i };
            e.step(action).unwrap();
            if id == 11064110 {
                e.step(EVOLVE_OFFSET + 3).unwrap();
                let p = e.core.p(pi);
                assert_eq!(p.board.len(), 5);
                assert_eq!(p.board[0].as_amulet().unwrap().countdown, Some(1));
                assert_eq!(p.emblems[0].countdown, Some(1));
            }
            e.step(END_TURN).unwrap();
            e.step(END_TURN).unwrap();
        }
        let p = e.core.p(pi);
        assert_eq!(
            p.board.iter().map(|b| b.definition().card_id).collect::<Vec<_>>(),
            [10001110, 10001110, 11064110, 90061140, 90061110],
            "seed {seed}"
        );
        assert!(p.emblems.is_empty());
        assert!(e.core.resolution().deferred_start_summons.is_none());
        assert!(e.core.state.event_queue().is_empty());
        assert!(e.core.state.effect_stack().is_empty());
    }
}

#[test]
fn two_haven_crests_from_constructed_openings_follow_the_same_order() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut ids = vec![];
    for cid in [
        11063310, 11064110, 10502110, 10503310, 10504110, 10562110, 10562120, 10563110, 10564120, 10601120, 10603110,
        10604110, 10662120,
    ] {
        ids.extend([cid; 3]);
    }
    ids.push(10663110);
    let deck = validate_constructed_deck(&ids, 6).unwrap();
    // All cards besides the two plays cost at least 5. The turn-start
    // rabbit must therefore banish the newly added 1-cost Clue.
    for (seed, pi, turn) in [(1, 0, 17), (7, 1, 17), (16, 0, 18), (15, 1, 18)] {
        let mut e = Env::new(deck.clone(), 6, deck.clone(), 6, seed);
        e.reset(seed).unwrap();
        e.step(CHOICE_OFFSET).unwrap();
        e.step(CHOICE_OFFSET).unwrap();
        while e.core.turn() < turn {
            e.step(END_TURN).unwrap();
        }
        assert_eq!(e.decision_player(), pi);
        for (id, action) in [(11063310, CHOICE_OFFSET), (11064110, EVOLVE_OFFSET)] {
            let i = e.core.p(pi).hand.iter().position(|c| c.card_id() == id).unwrap();
            e.step(PLAY_OFFSET + i).unwrap();
            e.step(action).unwrap();
        }
        let p = e.core.p(pi);
        assert_eq!(
            p.emblems.iter().map(|c| (&*c.emblem_id, c.countdown)).collect::<Vec<_>>(),
            [(HEAL, Some(2)), (RABBIT, Some(1))]
        );
        let removed = p.banished.len();
        e.step(END_TURN).unwrap();
        e.step(END_TURN).unwrap();
        let p = e.core.p(pi);
        assert_eq!(p.emblems.len(), 1);
        assert_eq!(p.emblems[0].countdown, Some(1));
        assert_eq!(p.board.len(), 3);
        assert!(p.board.iter().all(|u| u.as_unit().unwrap().evolved));
        assert!(p.hand.iter().all(|c| c.card_id() != 90001210), "seed {seed}");
        assert_eq!(p.banished.len(), removed + 1);
        assert_eq!(p.banished[removed].card_id, 90001210);
    }
}

#[test]
fn laralem_enters_and_evolves_before_the_owner_can_act() {
    use swb_core::search::live::{build, view};
    use swb_core::state::Command;
    let name = "laralem_anathema_of_gluttony";
    for pi in [0, 1] {
        for occupied in [0, 3, 4, 5] {
            let mut game = game(pi, 3);
            filler(&mut game, pi, occupied);
            crest(&mut game, pi, name, Some(1));
            let mut restored = build(&view(&game, 1 - pi, 3).unwrap()).unwrap();
            for (e, owner) in [(&mut game, pi), (&mut restored, 1)] {
                e.core.record_events = true;
                assert_eq!(e.core.p(owner).emblems.len(), 1);
                e.step(END_TURN).unwrap();
                let p = e.core.p(owner);
                let added = usize::from(occupied < 5);
                assert_eq!(p.board.len(), occupied + added);
                assert_eq!(p.followers_evolved_this_match, added as i64);
                assert!(p.emblems.is_empty());
                let ids: Vec<_> = p
                    .board
                    .iter()
                    .skip(occupied)
                    .map(|card| {
                        let u = card.as_unit().unwrap();
                        assert_eq!(u.definition.card_id, 10734110);
                        assert!(u.evolved && !u.summoned_this_turn && u.can_attack_leader());
                        u.entity_id
                    })
                    .collect();
                let actions = e.core.legal_commands().unwrap();
                for attacker_id in ids {
                    assert!(actions.contains(&Command::Attack { player_index: owner, attacker_id, target_id: None }));
                }
            }
        }
    }
}

#[test]
fn second_yube_cannot_stack_or_refresh_the_existing_crest() {
    // 205549 step 51 and 224320 step 48 both record CantAddCrest
    // on the second evolution, even with room for another crest.
    for pi in [0, 1] {
        let mut e = game(pi, 4);
        let id = "yube_crestpetal";
        crest(&mut e, pi, id, None);
        let first = &mut e.core.pm(pi).emblems[0];
        first.once_per_turn_used.push(1);
        let eid = first.entity_id;
        let def = bundle().emblem_def(id).unwrap();
        e.core.add_emblem_to_player(pi, def, bundle().card(10544120).unwrap()).unwrap();
        let p = e.core.p(pi);
        assert_eq!(p.emblems.len(), 1);
        assert_eq!(p.emblems[0].entity_id, eid);
        assert_eq!(p.emblems[0].once_per_turn_used, [1]);
    }
}

fn game(pi: i64, class: i64) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let deck = vec![bundle().card(10001110).unwrap(); 40];
    let mut e = Env::new(deck.clone(), if pi == 0 { class } else { 7 }, deck, if pi == 1 { class } else { 7 }, 19);
    e.core.cfg.enable_mulligan = false;
    e.core.cfg.starting_player = Some(1 - pi);
    e.reset(19).unwrap();
    let p = e.core.pm(pi);
    p.hand.clear();
    e
}

fn crest(e: &mut Env, pi: i64, name: &str, count: Option<i64>) {
    let d = bundle().emblem_def(name).unwrap();
    e.core.add_emblem_to_player(pi, d, bundle().card(d.source_card_id).unwrap()).unwrap();
    let x = e.core.pm(pi).emblems.last_mut().unwrap();
    assert_eq!(&*x.emblem_id, name);
    x.countdown = count;
}

// Slaus grants the negative wheel to its opponent. It can coexist with
// an earlier Rune or Forest crest, including on its third and final turn.
#[test]
fn slaus_keeps_the_last_roll_at_its_own_position_in_the_queue() {
    for pi in [0, 1] {
        for first in [true, false] {
            for (earlier, variant, class) in [(ONION, 1, 3), (FAIRY, 0, 1)] {
                let mut e = game(pi, class);
                if first {
                    crest(&mut e, pi, earlier, None);
                }
                crest(&mut e, pi, WHEEL, Some(1));
                let history = (0..3).filter(|&x| x != variant).collect();
                e.core.pm(pi).emblems.last_mut().unwrap().random_choice_history.push((WHEEL.into(), history));
                if !first {
                    crest(&mut e, pi, earlier, None);
                }
                e.step(END_TURN).unwrap();
                let p = e.core.p(pi);
                assert_eq!(p.emblems.len(), 1);
                assert_eq!(&*p.emblems[0].emblem_id, earlier);
                if earlier == ONION {
                    assert_eq!(p.board.len(), usize::from(!first), "Slaus should affect an earlier Onion's 1/1");
                    assert_eq!(p.followers_destroyed_this_turn, i64::from(first));
                } else {
                    let fairy = p.hand.iter().find(|c| c.card_id() == 90011110).unwrap();
                    assert_eq!(fairy.current_cost(), 1 + i64::from(first));
                }
            }
        }
    }
}

#[test]
fn the_last_free_board_slot_always_goes_to_the_earlier_summon() {
    // Mixed-class synthetic control. Changing a countdown from 2 to 1
    // must not change the winner of a same-timing ordering tie.
    for pi in [0, 1] {
        for first in [true, false] {
            for ticks in [2, 1] {
                let mut e = game(pi, 1);
                filler(&mut e, pi, 4);
                if first {
                    crest(&mut e, pi, ONION, None);
                }
                crest(&mut e, pi, MOUSE, Some(ticks));
                if !first {
                    crest(&mut e, pi, ONION, None);
                }
                e.step(END_TURN).unwrap();
                let p = e.core.p(pi);
                assert_eq!(p.board.len(), 5);
                assert_eq!(p.board[4].definition().card_id, if first { 90032110 } else { 11012110 });
                assert_eq!(p.emblems.len(), ticks as usize);
            }
        }
    }
}

#[test]
fn the_rabbits_entry_ability_sees_the_completed_crest_batch() {
    for pi in [0, 1] {
        for earlier in [true, false] {
            let mut e = game(pi, 6);
            if earlier {
                crest(&mut e, pi, HEAL, Some(2));
            }
            crest(&mut e, pi, RABBIT, Some(1));
            if !earlier {
                crest(&mut e, pi, HEAL, Some(2));
            }
            e.core.pm(pi).health = 12;
            e.step(END_TURN).unwrap();
            let p = e.core.p(pi);
            assert_eq!(p.health, 13);
            assert_eq!(p.emblems.len(), 1);
            assert_eq!(p.emblems[0].countdown, Some(1));
            assert_eq!(p.board.len(), 1);
            assert!(p.board[0].as_unit().unwrap().evolved);
            assert!(!p.hand.iter().any(|c| c.card_id() == 90001210));
            assert!(p.banished.iter().any(|c| c.card_id == 90001210));
            assert_eq!(p.hand.len(), 1);
        }
    }
}

#[test]
fn one_final_tick_runs_each_part_once_and_retires_both_crests() {
    for pi in [0, 1] {
        let mut e = game(pi, 6);
        crest(&mut e, pi, HEAL, Some(1));
        crest(&mut e, pi, RABBIT, Some(1));
        e.core.pm(pi).health = 12;
        for n in 1..=2 {
            if n == 2 {
                e.step(END_TURN).unwrap();
            }
            e.step(END_TURN).unwrap();
            let p = e.core.p(pi);
            assert_eq!(p.health, 13);
            assert_eq!(p.hand.len(), n);
            assert_eq!(p.banished.len(), 1);
            assert_eq!(p.banished[0].card_id, 90001210);
            assert_eq!(p.board.len(), 1);
            assert_eq!(p.board[0].definition().card_id, 90061140);
            assert!(p.emblems.is_empty());
            assert!(
                e.core.resolution().emblem_expiration_batches.is_empty() && e.core.resolution().emblem_batches.is_empty()
            );
        }
    }
}
