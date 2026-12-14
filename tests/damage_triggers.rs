#![cfg(feature = "environment")]

//! Resolve one damage instance at a time. Barrier, Bane, and surviving
//! damage have different trigger gates even during the same attack.
use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::env::{Env, ATTACK_OFFSET, END_TURN, PLAY_OFFSET, SUPER_EVOLVE_OFFSET};
use swb_core::state::{CardOrigin, DeckEntry};
use swb_core::types::{EffectKind, EventType, Trigger};

fn card(id: i64) -> Card {
    bundle().card(id).unwrap()
}

fn game(pi: i64, hand: &[i64]) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let deck = vec![card(10001110); 40];
    let class = hand.first().map_or(4, |&id| card(id).class_id.max(1));
    let mut e = Env::new(deck.clone(), if pi == 0 { class } else { 6 }, deck, if pi == 0 { 6 } else { class }, 23);
    e.core.cfg.enable_mulligan = false;
    e.core.cfg.starting_player = Some(pi);
    e.reset(23).unwrap();
    let p = e.core.pm(pi);
    p.hand.clear();
    p.mana = 10;
    p.max_mana = 10;
    for &id in hand {
        e.core.append_hand_card(pi, DeckEntry::plain(card(id)), CardOrigin::Deck, None);
    }
    e
}

fn follower(e: &mut Env, owner: i64, id: i64) -> i64 {
    let uid = e.core.summon_follower_to_board(owner, card(id), "effect_summon", CardOrigin::Deck).unwrap();
    e.core.resolve_event_queue().unwrap();
    e.core.stabilize().unwrap();
    uid
}

const HEIR: i64 = 10344110;
const GALMIEUX: i64 = 10344120;
const FANG: i64 = 90044320;
const DISCIPLE: i64 = 10341110;

fn check_hit(e: &Env, target: i64, source: i64, printed: i64, applied: i64) {
    let q = e.core.state.event_queue();
    let hit = q.iter().find(|x| x.etype == EventType::DamageApplied && x.target_id == Some(target)).unwrap();
    assert_eq!(hit.amount, applied);
    assert_eq!(hit.source_id, Some(source));
    assert_eq!(hit.metadata.int("damage_source_card_id"), Some(printed));
    let survived = q.iter().find(|x| x.etype == EventType::FollowerDamagedSurvived && x.source_id == Some(target)).unwrap();
    assert_eq!(survived.metadata.int("damage_source_entity_id"), Some(source));
    assert_eq!(survived.metadata.int("damage_source_card_id"), Some(printed));
    assert_eq!(survived.metadata.int("card_id"), Some(e.core.find_unit(target).unwrap().definition.card_id));
}

#[test]
fn nested_follower_and_spell_damage_identify_the_dealer_without_moving_the_listener() {
    for pi in [0, 1] {
        for printed in [HEIR, FANG, 10662210] {
            let mut e = game(pi, &[printed]);
            let target = follower(&mut e, 1 - pi, DISCIPLE);
            e.core.find_unit_mut(target).unwrap().set_stats(None, Some(8));
            let (sid, trigger, idx) = match printed {
                HEIR => (Some(follower(&mut e, pi, HEIR)), Trigger::Fanfare, 0),
                FANG => (None, Trigger::Play, 0),
                _ => (Some(e.core.state.allocate_entity_id()), Trigger::LastWords, 1),
            };
            let source = sid.unwrap_or(e.core.p(pi).hand[0].entity_id);
            let opts = swb_core::engine::StartOpts {
                hand_source_entity_id: sid.is_none().then_some(source),
                ..Default::default()
            };
            let top = e.core.queue_effects(card(printed), sid, Default::default(), pi, "test", opts).unwrap();
            let op = &bundle().operations_for(printed, trigger)[idx];
            let op = if printed == HEIR { &op.repeat_operations[0] } else { op };
            let parent = e.core.state.effect_stack()[top].clone();
            let ci = e.core.queue_effects_from_frame(&parent, Default::default(), "inline", None).unwrap();
            let fid = e.core.state.effect_stack()[ci].fid;
            e.core.execute_effect(op, fid, Some(target)).unwrap();
            check_hit(&e, target, source, printed, op.amount);
        }
    }
}

#[test]
fn an_inline_crest_hit_cannot_be_attributed_to_the_trigger_or_strip_its_ambush() {
    for pi in [0, 1] {
        let mut e = game(pi, &[]);
        let target = follower(&mut e, 1 - pi, DISCIPLE);
        e.core.find_unit_mut(target).unwrap().set_stats(None, Some(8));
        let trigger = follower(&mut e, pi, 10001110);
        e.core.find_unit_mut(trigger).unwrap().ambush_active = true;
        let crest = bundle().emblem_def("noeinhowell_interrogation").unwrap();
        e.core.add_emblem_to_player(pi, crest, card(11033310)).unwrap();
        let source = e.core.p(pi).emblems[0].entity_id;
        let i = e
            .core
            .queue_effects(card(11033310), Some(trigger), Default::default(), pi, "test", Default::default())
            .unwrap();
        let mut parent = e.core.state.effect_stack()[i].clone();
        parent.emblem_activation_owner = Some(pi);
        parent.emblem_activation_entity_id = Some(source);
        parent.emblem_activation_trigger_index = Some(0);
        parent.emblem_batch_id = Some(10);
        let ci = e.core.queue_effects_from_frame(&parent, Default::default(), "conditional", None).unwrap();
        assert_eq!(e.core.state.effect_stack()[ci].emblem_batch_id, None);
        let fid = e.core.state.effect_stack()[ci].fid;
        e.core.execute_effect(&crest.triggers[0].operations[0].then_operations[0], fid, Some(target)).unwrap();
        assert!(e.core.find_unit(trigger).unwrap().ambush_active);
        check_hit(&e, target, source, 11033310, 3);
    }
}

#[test]
fn damage_distribution_keeps_the_same_spell_for_prevention_and_leader_overflow() {
    for pi in [0, 1] {
        let mut e = game(pi, &[90024310]);
        let target = follower(&mut e, 1 - pi, 10001110);
        let u = e.core.find_unit_mut(target).unwrap();
        u.set_stats(None, Some(1));
        u.add_keyword(swb_core::kw::Rt::Barrier, swb_core::state::ModifierLifetime::PERMANENT);
        let source = e.core.p(pi).hand[0].entity_id;
        let opts = swb_core::engine::StartOpts { hand_source_entity_id: Some(source), ..Default::default() };
        let i = e.core.queue_effects(card(90024310), None, Default::default(), pi, "test", opts).unwrap();
        let fid = e.core.state.effect_stack()[i].fid;
        e.core.execute_distribute_damage(&bundle().operations_for(90024310, Trigger::Play)[0], fid).unwrap();
        for (kind, amount) in [(EventType::DamagePrevented, 1), (EventType::DamageApplied, 3)] {
            let event = e.core.state.event_queue().iter().find(|x| x.etype == kind).unwrap();
            assert_eq!(event.amount, amount);
            assert_eq!(event.source_id, Some(source));
            assert_eq!(event.metadata.int("damage_source_card_id"), Some(90024310));
        }
    }
}

// Inspect the allocated packet before mitigation. After stabilization both
// a 1-point hit and an excessive 7-point hit merely spend one barrier.
fn distribute(pi: i64, source: i64, health: &[i64], shield_leader: bool) -> (Vec<i64>, i64) {
    let mut e = game(pi, &[]);
    let mut targets = vec![];
    for &hp in health {
        let id = follower(&mut e, 1 - pi, 10001110);
        let u = e.core.find_unit_mut(id).unwrap();
        u.set_stats(None, Some(hp + 1));
        u.health -= 1;
        u.add_keyword(swb_core::kw::Rt::Barrier, swb_core::state::ModifierLifetime::PERMANENT);
        targets.push(id);
    }
    e.core.pm(1 - pi).leader_barrier_charges = i64::from(shield_leader);
    let op =
        bundle().operations_for(source, Trigger::Play).iter().find(|x| x.kind == EffectKind::DistributeDamage).unwrap();
    let fi = e.core.queue_effects(card(source), None, Default::default(), pi, "test", Default::default()).unwrap();
    let fid = e.core.state.effect_stack()[fi].fid;
    e.core.execute_distribute_damage(op, fid).unwrap();
    let mut blocked = vec![0; targets.len()];
    let mut face = 0;
    for ev in e.core.state.event_queue() {
        if ev.etype == EventType::DamagePrevented {
            match ev.target_id {
                Some(t) => blocked[targets.iter().position(|id| *id == t).unwrap()] += ev.amount,
                None => face += ev.amount,
            }
        }
    }
    for (id, amount) in targets.into_iter().zip(&blocked) {
        assert_eq!(e.core.find_unit(id).unwrap().barrier_charges, i64::from(*amount == 0));
    }
    assert_eq!(e.core.p(1 - pi).leader_barrier_charges, i64::from(shield_leader && face == 0));
    (blocked, face + 20 - e.core.p(1 - pi).health)
}

#[test]
fn distribution_caps_every_follower_at_its_remaining_defense_even_in_the_last_slot() {
    for pi in [0, 1] {
        assert_eq!(distribute(pi, 10511310, &[1], false), (vec![1], 0));
        assert_eq!(distribute(pi, 10511310, &[1, 1], true), (vec![1, 1], 0));
        assert_eq!(distribute(pi, 10511310, &[2, 2, 2], false), (vec![2, 1, 0], 0));
        assert_eq!(distribute(pi, 10511310, &[], true), (vec![], 0));
    }
}

#[test]
fn distribution_spends_assigned_damage_even_when_blocked_before_the_leader() {
    for pi in [0, 1] {
        for shield in [false, true] {
            assert_eq!(distribute(pi, 90024310, &[1, 1], shield), (vec![1, 1], 2));
            assert_eq!(distribute(pi, 90024310, &[2, 2], shield), (vec![2, 2], 0));
            assert_eq!(distribute(pi, 90024310, &[], shield), (vec![], 4));
        }
    }
}

#[test]
fn three_instances_hit_the_source_three_times_before_super_evolution_and_none_after() {
    for pi in [0, 1] {
        let mut e = game(pi, &[HEIR]);
        e.core.pm(pi).turns_started = 9;
        e.core.pm(pi).super_evolution_points = 1;
        let def = follower(&mut e, 1 - pi, 10643110);
        let uid = follower(&mut e, pi, DISCIPLE);
        let u = e.core.find_unit_mut(uid).unwrap();
        u.set_stats(None, Some(6));
        e.core.pm(pi).deck = vec![DeckEntry::plain(card(DISCIPLE)); 8].into();
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.p(1 - pi).health, 17);
        assert_eq!(e.core.find_unit(def).unwrap().health, 5); // First hit spent on the barrier.
        assert_eq!(e.core.p(pi).board.len(), 1);
        assert_eq!(e.core.p(pi).hand.len(), 2); // The third hit was lethal to Disciple.
        let source = e.core.p(pi).board[0].entity_id();
        assert_eq!(e.core.find_unit(source).unwrap().health, 1);
        e.step(SUPER_EVOLVE_OFFSET).unwrap();
        assert_eq!(e.core.p(1 - pi).health, 17);
        assert!(e.core.p(1 - pi).board.is_empty());
        assert_eq!(e.core.find_unit(source).unwrap().health, 10);
    }
}

#[test]
fn shielded_hits_do_not_advance_a_damage_listener_or_use_up_its_allowance() {
    for pi in [0, 1] {
        let mut e = game(pi, &[GALMIEUX, FANG, FANG, FANG]);
        e.core.pm(pi).mana = 5;
        let def = follower(&mut e, 1 - pi, HEIR);
        e.step(PLAY_OFFSET).unwrap();
        let src = e.core.p(pi).board[0].entity_id();
        e.core
            .find_unit_mut(src)
            .unwrap()
            .add_keyword(swb_core::kw::Rt::Barrier, swb_core::state::ModifierLifetime::PERMANENT);
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.find_unit(def).unwrap().health, 6);
        assert_eq!(e.core.p(pi).hand.len(), 2);
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.find_unit(def).unwrap().health, 2);
        assert_eq!(e.core.p(pi).hand.len(), 2); // Once for the emblem.
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.find_unit(def).unwrap().health, 1); // Once for Galmieux.
        assert_eq!(e.core.p(pi).hand.len(), 1);
        assert_eq!(e.core.p(pi).health, 20); // Opponent's follower never triggers.
        for _ in 0..2 {
            e.step(END_TURN).unwrap();
        }
        e.step(PLAY_OFFSET).unwrap();
        assert!(e.core.p(1 - pi).board.is_empty());
        assert_eq!(e.core.p(pi).hand.iter().filter(|c| c.card_id() == FANG).count(), 1);
    }
}

#[test]
fn bane_removes_a_barrier_follower_even_if_combat_damage_is_zero() {
    // Recorded battles include 16fe161/71 (a granted Bane) and
    // 212438-218354/37 (a printed Bane).
    for pi in [0, 1] {
        for (source, target, grant) in [
            (10931110, 10643110, true),
            (10974110, 10643110, false),
            (10644110, 10643110, false),
            (10663110, 10403120, false),
        ] {
            let mut e = game(pi, &[]);
            let id = follower(&mut e, pi, source);
            let dst = follower(&mut e, 1 - pi, target);
            let u = e.core.find_unit_mut(id).unwrap();
            u.summoned_this_turn = false;
            u.can_attack = true;
            if grant {
                u.add_keyword(swb_core::kw::Rt::Bane, swb_core::state::ModifierLifetime::PERMANENT);
            }
            assert_eq!(e.core.find_unit(dst).unwrap().barrier_charges, 1);
            e.step(ATTACK_OFFSET + 1).unwrap();
            assert!(e.core.p(1 - pi).board.is_empty(), "{source} vs {target}");
            if source == 10663110 {
                assert_eq!(e.core.find_unit(id).unwrap().health, 3);
            }
        }
    }
}

#[test]
fn bane_checks_survival_after_damage_and_destruction_immunity() {
    for pi in [0, 1] {
        for immune in [false, true] {
            let mut e = game(pi, &[]);
            let id = follower(&mut e, pi, DISCIPLE);
            e.core.pm(pi).deck = vec![DeckEntry::plain(card(DISCIPLE)); 3].into();
            let u = e.core.find_unit_mut(id).unwrap();
            u.summoned_this_turn = false;
            u.can_attack = true;
            u.effect_destroy_immunity = immune;
            follower(&mut e, 1 - pi, 10974110);
            e.step(ATTACK_OFFSET + 1).unwrap();
            assert_eq!(e.core.p(pi).board.len(), usize::from(immune));
            assert_eq!(e.core.p(pi).hand.len(), usize::from(immune));
        }
    }
}
