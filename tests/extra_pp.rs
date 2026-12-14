#![cfg(feature = "search")]

//! A reservation is reversible until the bonus point is actually paid.
use serde_json::json;
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, ACTION_SIZE, END_TURN, MODE_PLAY_OFFSET, PLAY_OFFSET, USE_EXTRA_PP};
use swb_core::search::hash::{public_key, state_key};
use swb_core::search::live::{build, view};

fn position(pp: i64, hand: &[i64], draw_at_end: bool) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let board = if draw_at_end { vec![json!({"kind":"unit","card":10704120,"atk":1,"hp":3})] } else { vec![] };
    build(
        &serde_json::from_value(json!({
            "first":1,"turn":12,
            "me":{"class_id":4,"turns_started":6,"pp":pp,"max_pp":6,"hp":20,"board":board,
                  "hand":hand,"deck":[],"extra_pp_available":true},
            "opp":{"class_id":7,"turns_started":6,"hp":20,"deck_count":5}
        }))
        .unwrap(),
    )
    .unwrap()
}

fn available(e: &Env, pp: i64) {
    let p = e.core.p(0);
    assert_eq!(p.mana, pp);
    assert!(p.extra_pp_available && !p.extra_pp_pending);
    assert_eq!(p.extra_pp_uses, 0);
    assert_eq!(p.extra_pp_active_turn, None);
    assert_eq!(e.core.effective_mana_cap(0), p.max_mana);
}

#[test]
fn refund_restores_the_cap_and_the_ability_to_reserve() {
    let mut e = position(3, &[10001110], false);
    e.step(USE_EXTRA_PP).unwrap();
    assert_eq!(e.core.effective_mana_cap(0), 7);
    e.core.refund_pending_extra_pp(0).unwrap();
    available(&e, 3);
    assert!(e.core.can_use_extra_pp(0));
}

#[test]
fn automatic_cancellation_precedes_even_a_fatal_end_draw() {
    let mut e = position(0, &[], true);
    assert!(e.core.p(0).deck.is_empty());
    e.step(USE_EXTRA_PP).unwrap();
    e.step(END_TURN).unwrap();
    assert_eq!(e.core.state.winner(), Some(1));
    assert_eq!(e.core.turn(), 12);
    available(&e, 0);
}

#[test]
fn explicit_cancellation_restores_all_three_mode_boundaries() {
    assert_eq!((USE_EXTRA_PP, ACTION_SIZE), (111, 112));
    for (pp, card, normal, bonus) in [
        (3, 10001110, PLAY_OFFSET, MODE_PLAY_OFFSET),
        (5, 10663110, MODE_PLAY_OFFSET, PLAY_OFFSET),
        (4, 10672110, MODE_PLAY_OFFSET, PLAY_OFFSET),
    ] {
        let mut e = position(pp, &[card], false);
        e.core.record_events = true;
        let original = e.action_mask().unwrap();
        assert!(original[normal] && !original[bonus] && original[USE_EXTRA_PP]);
        let keys = |e: &Env| (state_key(e), public_key(e, 0), public_key(e, 1));
        let before = keys(&e);
        let steps = e.agent_steps;
        e.step(USE_EXTRA_PP).unwrap();
        let reserved = e.action_mask().unwrap();
        assert!(!reserved[normal] && reserved[bonus] && !reserved[USE_EXTRA_PP]);
        assert!(e.step(USE_EXTRA_PP).is_err());
        assert!(e.can_cancel_extra_pp() && !e.core.can_cancel_extra_pp(1));
        assert_ne!(keys(&e), before);
        let mut paid = e.clone();
        paid.step(bonus).unwrap();
        assert!(!paid.can_cancel_extra_pp());
        assert_eq!(paid.core.p(0).extra_pp_uses, 1);
        assert_eq!(paid.core.effective_mana_cap(0), 7);
        assert!(paid.cancel_extra_pp().is_err());
        assert_eq!(paid.agent_steps, steps + 2);
        let mut restored = build(&view(&e, 0, 29).unwrap()).unwrap();
        for g in [&mut e, &mut restored] {
            g.cancel_extra_pp().unwrap();
            available(g, pp);
            assert_eq!(g.action_mask().unwrap(), original);
            assert!(!g.can_cancel_extra_pp());
        }
        assert_eq!(keys(&e), before);
        assert_eq!(e.agent_steps, steps + 2);
        assert_eq!(
            e.core.recorded_events.iter().map(|r| r.kind).collect::<Vec<_>>(),
            ["extra_pp_activated", "extra_pp_refunded"]
        );
        e.step(USE_EXTRA_PP).unwrap();
        e.cancel_extra_pp().unwrap();
        e.step(normal).unwrap();
        let p = e.core.p(0);
        match card {
            10001110 => {
                let u = p.board[0].as_unit().unwrap();
                assert_eq!((u.attack, u.health, p.mana), (2, 2, 1));
                let u = paid.core.p(0).board[0].as_unit().unwrap();
                assert_eq!((u.attack, u.health, paid.core.p(0).mana), (5, 5, 0));
            }
            10663110 => assert_eq!((p.board[0].is_unit(), p.mana), (false, 4)),
            _ => assert_eq!((p.board.len(), p.board[0].as_unit().unwrap().evolved, p.mana), (2, false, 1)),
        }
    }
}

#[test]
fn partial_payment_can_be_followed_by_cancellation_without_undoing_the_play() {
    for base in 2..=6 {
        let mut e = position(base, &[10001120], false);
        e.step(USE_EXTRA_PP).unwrap();
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.p(0).mana, base - 1);
        e.cancel_extra_pp().unwrap();
        available(&e, base - 2);
        assert_eq!(e.core.p(0).board.len(), 1);
        assert!(e.core.p(0).hand.is_empty());
    }
}

#[test]
fn cancellation_cannot_interrupt_a_choice_or_bypass_truncation() {
    let mut e = position(6, &[10804110], false);
    e.core.pm(0).max_mana = 10;
    e.core.pm(0).mana = 9;
    assert!(e.cancel_extra_pp().is_err());
    e.step(USE_EXTRA_PP).unwrap();
    e.step(PLAY_OFFSET).unwrap();
    assert!(e.core.state.pending_choice().is_some());
    assert!(e.core.p(0).extra_pp_pending);
    assert!(e.cancel_extra_pp().is_err());
    let choice = e.action_mask().unwrap().iter().position(|&m| m).unwrap();
    e.step(choice).unwrap();
    assert!(e.can_cancel_extra_pp());
    let mut stopped = e.clone();
    stopped.truncated = true;
    assert!(stopped.cancel_extra_pp().is_err());
    e.max_agent_steps = Some(e.agent_steps + 1);
    e.cancel_extra_pp().unwrap();
    assert!(e.truncated);
    assert!(!e.action_mask().unwrap().iter().any(|&m| m));
}

fn before_dimension(paid_now: bool) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut e = build(
        &serde_json::from_value(json!({
            "first":1,"turn":14,
            "me":{"class_id":3,"turns_started":7,"pp":if paid_now {1}else{2},"max_pp":7,"hp":20,
                  "hand":[10001120,10134310],"hand_info":[{},{"cost":0,"spellboost":18}],
                  "deck":[10734120,10734120,10734120,11034120,11034120],
                  "extra_pp_available":paid_now,"extra_pp_uses":if paid_now{1}else{2}},
            "opp":{"class_id":4,"turns_started":7,"hp":20,"deck_count":7}
        }))
        .unwrap(),
    )
    .unwrap();
    if paid_now {
        e.step(USE_EXTRA_PP).unwrap();
    }
    e.step(PLAY_OFFSET).unwrap();
    let p = e.core.p(0);
    assert_eq!((p.mana, p.extra_pp_uses, p.hand[0].current_cost()), (0, 2, 0));
    e
}

fn flags(e: &mut Env, seat: i64) -> (u8, u8) {
    let mut v3 = [0; 1024];
    let mut v4 = [0; 1792];
    swb_core::obs::encode_v3(&e.core, seat, &mut v3).unwrap();
    swb_core::obs_v4::encode_v4(e, seat, &mut v4).unwrap();
    (v3[895] & 7, v4[1662])
}

#[test]
fn payment_turn_is_public_and_changes_the_next_refill() {
    let mut earlier = before_dimension(false);
    let mut now = before_dimension(true);
    assert_eq!(earlier.action_mask().unwrap(), now.action_mask().unwrap());
    let before: [_; 2] = std::array::from_fn(|i| (flags(&mut earlier, i as i64), flags(&mut now, i as i64)));
    earlier.step(PLAY_OFFSET).unwrap();
    now.step(PLAY_OFFSET).unwrap();
    // Under the current refill rule a paid point still raises the cap.
    assert_eq!((earlier.core.p(0).mana, now.core.p(0).mana), (7, 8));
    assert!(!earlier.action_mask().unwrap()[1..=5].iter().any(|x| *x));
    assert!(now.action_mask().unwrap()[1..=5].iter().all(|x| *x));
    assert_eq!(before, [((0, 0), (1, 1)), ((0, 0), (4, 4))]);
    now.step(END_TURN).unwrap();
    assert_eq!(flags(&mut now, 0), (0, 0));
    assert_eq!(flags(&mut now, 1), (0, 0));
}

#[test]
fn pending_is_public_but_does_not_imply_payment() {
    let mut e = position(0, &[], false);
    e.step(USE_EXTRA_PP).unwrap();
    assert_eq!(flags(&mut e, 0), (0, 0));
    assert_eq!(flags(&mut e, 1), (2, 2));
    e.cancel_extra_pp().unwrap();
    assert_eq!(flags(&mut e, 1), (0, 0));
}

#[test]
fn direct_extra_pp_rejections_preserve_the_position() {
    use swb_core::engine::EngineError;
    let mut e = position(3, &[10001110], false);
    let key = state_key(&e);
    assert!(matches!(e.core.cancel_extra_pp(0), Err(EngineError::Illegal(_))));
    assert!(matches!(e.core.refund_pending_extra_pp(-1), Err(EngineError::Illegal(_))));
    assert_eq!(state_key(&e), key);

    e.step(USE_EXTRA_PP).unwrap();
    e.core.pm(0).mana = 0;
    let key = state_key(&e);
    assert!(matches!(e.core.refund_pending_extra_pp(0), Err(EngineError::Internal(_))));
    assert_eq!(state_key(&e), key);
    assert!(e.core.p(0).extra_pp_pending);
}
