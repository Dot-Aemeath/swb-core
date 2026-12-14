#![cfg(feature = "environment")]

//! Compare effects worded "summon an exact copy" in the English card data.
//! The cross-effect contract follows the engine's existing exact-copy rules.
use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::env::{Env, CHOICE_OFFSET, END_TURN, EVOLVE_OFFSET, PLAY_OFFSET, SUPER_EVOLVE_OFFSET};
use swb_core::kw::Rt;
use swb_core::state::{CardOrigin, CostModifier, DeckEntry, StatModifier};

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

#[test]
fn super_evolve_makes_an_evolved_copy_without_triggering_evolution_again() {
    for me in [0, 1] {
        let mut e = game(me, &[10333110]);
        e.core.pm(me).turns_started = 9;
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.p(me).board.len(), 1);
        e.step(SUPER_EVOLVE_OFFSET).unwrap();
        let p = e.core.p(me);
        assert_eq!(p.followers_evolved_this_match, 1);
        assert_eq!(p.board.len(), 2);
        let a = p.board[0].as_unit().unwrap();
        let b = p.board[1].as_unit().unwrap();
        assert_ne!(a.entity_id, b.entity_id);
        assert_eq!(
            (b.attack, b.health, b.max_health, b.evolved, b.super_evolved),
            (a.attack, a.health, a.max_health, true, true)
        );
        assert!(b.summoned_this_turn && b.can_attack && b.rush_only);
    }
}

#[test]
fn discounted_fanfare_copies_the_hand_buff_twice_with_independent_modifiers() {
    for me in [0, 1] {
        let mut e = game(me, &[10333110]);
        let cost_id = e.core.allocate_modifier_id();
        let id = e.core.allocate_modifier_id();
        let h = &mut e.core.pm(me).hand[0];
        h.cost_modifiers.push(CostModifier {
            modifier_id: cost_id,
            mode: swb_core::types::CostChangeMode::Add,
            amount: -1,
            lifetime: swb_core::state::ModifierLifetime::PERMANENT,
        });
        h.stat_modifiers.push(StatModifier {
            modifier_id: id,
            attack_delta: 1,
            health_delta: 2,
            lifetime: swb_core::state::ModifierLifetime::PERMANENT,
        });
        h.add_keyword(Rt::Bane, swb_core::state::ModifierLifetime::PERMANENT);
        e.step(PLAY_OFFSET).unwrap();
        let p = e.core.p(me);
        assert_eq!(p.board.len(), 3);
        let mut ids = vec![];
        for b in &p.board {
            let u = b.as_unit().unwrap();
            assert_eq!((u.attack, u.health, u.max_health), (4, 3, 3));
            assert!(u.has_rt(Rt::Bane));
            assert_eq!(u.stat_modifiers.len(), 1);
            ids.push(u.stat_modifiers[0].modifier_id);
        }
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 3);
    }
}

fn copy_after_banish(me: i64, cid: i64) {
    let mut e = game(me, &[cid]);
    e.core.pm(me).turns_started = 9;
    let target = follower(&mut e, 1 - me, 10001120);
    assert!(e.core.apply_evolution_state(target, 1 - me, false, "effect", false).unwrap());
    e.core.stabilize().unwrap();
    let mid = e.core.allocate_modifier_id();
    let u = e.core.find_unit_mut(target).unwrap();
    u.add_stat_modifier(StatModifier {
        modifier_id: mid,
        attack_delta: 2,
        health_delta: 1,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    u.health -= 1;
    u.source_origin = Some(CardOrigin::Token);
    u.add_keyword(
        Rt::Storm,
        swb_core::state::ModifierLifetime::new(swb_core::types::ModifierDuration::UntilEndOfTurn, Some(me)).unwrap(),
    );
    u.remove_keyword(Rt::Ward, swb_core::state::ModifierLifetime::PERMANENT);
    u.attacks_remaining = 0;
    u.can_attack = false;
    let stats = (u.attack, u.health, u.max_health);
    if cid == 10652310 {
        e.step(PLAY_OFFSET).unwrap();
    } else {
        follower(&mut e, me, cid);
        e.step(EVOLVE_OFFSET).unwrap();
    }
    if e.core.state.pending_choice().is_some() {
        e.step(CHOICE_OFFSET).unwrap();
    }
    assert!(e.core.try_find_board_entity(target).is_none());
    let b = &e.core.p(me).board;
    assert_eq!(b.len(), if cid == 10652310 { 1 } else { 2 });
    let cp = b.last().unwrap().as_unit().unwrap();
    assert_eq!(cp.definition.card_id, 10001120);
    assert_ne!(target, cp.entity_id);
    assert_eq!((cp.attack, cp.health, cp.max_health), stats, "copy effect {cid}");
    assert!(cp.evolved && !cp.super_evolved);
    assert_ne!(cp.stat_modifiers[0].modifier_id, mid);
    assert!(!cp.has_rt(Rt::Ward));
    assert!(cp.has_rt(Rt::Storm) && cp.can_attack && !cp.rush_only && cp.attacks_remaining == 1);
    assert_ne!(cp.source_origin, Some(CardOrigin::Token));
    let uid = cp.entity_id;
    e.step(END_TURN).unwrap();
    assert!(!e.core.find_unit(uid).unwrap().has_rt(Rt::Storm));
}

#[test]
fn event_source_copies_the_banished_object() {
    for me in [0, 1] {
        copy_after_banish(me, 11064120);
    }
}

#[test]
fn evolve_copies_a_banished_four_attack_target() {
    for me in [0, 1] {
        copy_after_banish(me, 10272120);
    }
}

#[test]
fn spell_copies_the_banished_object() {
    for me in [0, 1] {
        copy_after_banish(me, 10652310);
    }
}
