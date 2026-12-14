#![cfg(feature = "environment")]

//! A departure is visible immediately. Its triggered abilities have their own places
//! in the queue, even when several cards go away during one action.
use swb_core::bundle::{bundle, load_bundle};
use swb_core::env::{Env, END_TURN};
use swb_core::state::{Amulet, BoardCard, CardOrigin, Command};

fn position(pi: i64, class: i64) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut deck = vec![bundle().card(10001110).unwrap(); 40];
    if class == 6 {
        deck[0] = bundle().card(10664120).unwrap();
    }
    let mut e = Env::new(deck.clone(), class, deck, class, 19);
    e.core.cfg.enable_mulligan = false;
    e.core.cfg.starting_player = Some(pi);
    e.reset(19).unwrap();
    let p = e.core.pm(pi);
    p.turns_started = 7;
    p.health = 10;
    p.evolution_points = 1;
    e
}

fn place(e: &mut Env, pi: i64, card: i64, mode: Option<&'static str>) {
    let id = e.core.state.allocate_entity_id();
    let mut a = Amulet::new(bundle().card(card).unwrap(), id, CardOrigin::Deck).with_oid(e.core.new_oid());
    a.play_mode_id = mode.map(Into::into);
    a.countdown = match card {
        10952110 => Some(2),
        10663110 => Some(1),
        10662210 => Some(4),
        _ => None,
    };
    if card == 90001210 {
        a.clue_count = 1;
    }
    e.core.pm(pi).board.push(BoardCard::Amulet(a));
}

fn unit(e: &mut Env, pi: i64, card: i64) -> i64 {
    let id = e.core.summon_follower_to_board(pi, bundle().card(card).unwrap(), "effect_summon", CardOrigin::Deck).unwrap();
    e.core.stabilize().unwrap();
    id
}

fn board(e: &Env, pi: i64) -> Vec<i64> {
    e.core.p(pi).board.iter().map(|u| u.definition().card_id).collect()
}

fn colonel(pi: i64, full: bool) {
    let mut e = position(pi, 5);
    place(&mut e, pi, 10952110, Some("crystallize_2"));
    unit(&mut e, pi, 11054110);
    unit(&mut e, pi, 90051130);
    place(&mut e, pi, 90001210, None);
    if full {
        unit(&mut e, pi, 11054110);
    }
    unit(&mut e, 1 - pi, 10804110);
    let d = bundle().emblem_def("istyndet_vs_mitilykket").unwrap();
    e.core.add_emblem_to_player(pi, d, bundle().card(d.source_card_id).unwrap()).unwrap();
    e.core.stabilize().unwrap();
    e.core.record_events = true;
    e.step(END_TURN).unwrap();
    let mut expected = vec![11054110, 90001210];
    if full {
        expected.push(11054110);
    }
    expected.extend([10952110, 90051110]);
    assert_eq!(board(&e, pi), expected, "player {pi}, full={full}");
    let events: Vec<_> = e
        .core
        .recorded_events
        .iter()
        .filter(|r| matches!(r.kind, "card_banished" | "follower_summoned" | "amulet_destroyed"))
        .map(|r| (r.kind, r.card_id.unwrap()))
        .collect();
    assert_eq!(
        events,
        [
            ("amulet_destroyed", 10952110),
            ("card_banished", 90051130),
            ("follower_summoned", 10952110),
            ("follower_summoned", 90051110)
        ]
    );
    assert_eq!(e.core.p(pi).board.last().unwrap().as_unit().unwrap().health, 5);
}

#[test]
fn the_ghost_leaves_before_the_colonel_arrives_but_nocturne_reacts_later() {
    // f18c381 step 63: RemoveCard x2, RemoveCard, PutToken (Colonel), PutToken (Skeleton).
    for pi in [0, 1] {
        colonel(pi, false);
    }
}

#[test]
fn an_earlier_last_word_has_priority_over_a_second_skeleton_on_a_full_board() {
    for pi in [0, 1] {
        colonel(pi, true);
    }
}

#[test]
fn resume_each_branch_once_before_releasing_the_first_and_second_reactions() {
    use swb_core::types::Trigger;
    for pi in [0, 1] {
        let mut e = position(pi, 6);
        for _ in 0..2 {
            place(&mut e, pi, 10663110, Some("crystallize_1"));
        }
        let id = unit(&mut e, pi, 10964120);
        let other = unit(&mut e, 1 - pi, 10002120);
        let hp = e.core.find_unit(other).unwrap().health;
        let hand = e.core.p(pi).hand.len();
        e.core.begin_last_words_deferral().unwrap();
        for a in &mut e.core.pm(pi).board[..2] {
            a.as_amulet_mut().unwrap().pending_destroy = true;
        }
        e.core.stabilize().unwrap();
        assert_eq!(e.core.resolution().deferred_departures.len(), 2);
        // Insert the same synthetic two-way choice used by the nested death
        // tests between the first Last Words summon and its reactions.
        let grant = bundle().operations_for(999956, Trigger::LastWords).clone();
        assert!(e.core.grant_next_deferred_last_words(grant));
        assert!(!e.core.end_last_words_deferral().unwrap());
        assert_eq!(board(&e, pi), [10964120, 10663110]);
        assert_eq!(e.core.p(pi).faiths[0].value, 0);
        assert_eq!(e.core.find_unit(other).unwrap().health, hp);
        for option in ["heal", "draw"] {
            let mut branch = e.clone();
            branch
                .core
                .apply(&Command::Choose { player_index: pi, option_id: format!("choose_one:{option}").into() })
                .unwrap();
            assert_eq!(branch.core.find_unit(other).unwrap().health, hp - 3);
            assert_eq!(board(&branch, pi), [10964120, 10663110, 10663110]);
            assert_eq!(branch.core.p(pi).health, 12 + i64::from(option == "heal"));
            assert_eq!(branch.core.p(pi).hand.len(), hand + usize::from(option == "draw"));
            assert_eq!(branch.core.p(pi).faiths[0].value, 2);
            assert!(branch.core.state.listener_activation_counts.contains(&((id, 10964120, 0), 2)));
            assert!(branch.core.resolution().deferred_departures.is_empty() && branch.core.suspended_record().is_none());
            assert!(branch.core.state.pending_choice().is_none() && branch.core.state.event_queue().is_empty());
        }
    }
}

#[test]
fn the_set_of_eligible_listeners_is_captured_at_removal() {
    for pi in [0, 1] {
        let mut e = position(pi, 6);
        place(&mut e, pi, 10663110, Some("crystallize_1"));
        let old = unit(&mut e, pi, 10964120);
        let other = unit(&mut e, 1 - pi, 10002120);
        let hp = e.core.find_unit(other).unwrap().health;
        e.core.begin_last_words_deferral().unwrap();
        e.core.pm(pi).board[0].as_amulet_mut().unwrap().pending_destroy = true;
        e.core.stabilize().unwrap();
        e.core.banish_board_entity(old, pi, None).unwrap();
        unit(&mut e, pi, 10964120);
        assert!(e.core.end_last_words_deferral().unwrap());
        assert_eq!(board(&e, pi), [10964120, 10663110]);
        assert_eq!(e.core.find_unit(other).unwrap().health, hp);
        assert_eq!(e.core.p(pi).faiths[0].value, 1);
        assert!(e.core.resolution().deferred_departures.is_empty());
    }
}

#[test]
fn an_earlier_follower_last_word_also_reserves_the_slot_before_nocturne_reacts() {
    // Two recorded action sequences include this follower variant.
    for pi in [0, 1] {
        let mut e = position(pi, 5);
        for card in [11054110, 10951120, 90051130, 11054110, 10001110] {
            unit(&mut e, pi, card);
        }
        let d = bundle().emblem_def("istyndet_vs_mitilykket").unwrap();
        e.core.add_emblem_to_player(pi, d, bundle().card(d.source_card_id).unwrap()).unwrap();
        e.core.stabilize().unwrap();
        e.step(END_TURN).unwrap();
        assert_eq!(board(&e, pi), [11054110, 11054110, 10001110, 10951120, 90051110]);
        assert!(e.core.p(pi).board[3].as_unit().unwrap().last_words_removed);
        assert!(e.core.resolution().deferred_departures.is_empty());
    }
}

#[test]
fn omerio_reacts_after_each_amulets_own_last_words() {
    // 224922-010460 step 54, also 224320-985138 step 41 (different amulets).
    for pi in [0, 1] {
        let mut e = position(pi, 6);
        for _ in 0..2 {
            place(&mut e, pi, 10663110, Some("crystallize_1"));
        }
        place(&mut e, pi, 10662210, None);
        let unit_id = unit(&mut e, pi, 10964120);
        unit(&mut e, 1 - pi, 10002120);
        let cmd = Command::Evolve { player_index: pi, unit_id };
        assert!(e.core.legal_commands().unwrap().contains(&cmd));
        e.core.record_events = true;
        e.core.apply(&cmd).unwrap();
        assert_eq!(board(&e, pi), [10964120, 10663110, 10663110, 90061110]);
        let events: Vec<_> = e
            .core
            .recorded_events
            .iter()
            .filter(|r| matches!(r.kind, "damage_applied" | "follower_summoned" | "leader_healed" | "card_drawn"))
            .map(|r| r.kind)
            .collect();
        assert_eq!(
            events,
            [
                "follower_summoned",
                "damage_applied",
                "follower_summoned",
                "leader_healed",
                "card_drawn",
                "card_drawn",
                "damage_applied",
                "leader_healed",
                "follower_summoned"
            ]
        );
        assert_eq!(e.core.p(pi).faiths[0].value, 3);
        assert_eq!(e.core.p(1 - pi).faiths[0].value, 0);
        assert_eq!(e.core.p(pi).health, 14);
    }
}
