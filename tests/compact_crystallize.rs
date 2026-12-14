#![cfg(feature = "search")]

//! A public amulet slot identifies the played form of a crystallized follower.
use serde_json::json;
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, END_TURN, PLAY_OFFSET};
use swb_core::search::live::{build, view, LiveBoard, LiveSpec};
use swb_core::state::Command;

fn game(hand: &[i64]) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec: LiveSpec = serde_json::from_value(json!({
        "turn":15, "first":0,
        "me":{"class_id":6,"hp":17,"pp":8,"max_pp":8,"turns_started":8,"hand":hand,"deck":[10001110,10001110,10001110]},
        "opp":{"class_id":6,"hp":18,"turns_started":7,"deck_count":8}
    }))
    .unwrap();
    build(&spec).unwrap()
}

#[test]
fn the_amulet_does_not_have_the_crusaders_follower_aura() {
    use swb_core::search::plan::legal;
    for cid in [10663110, 10661110, 10962120, 10952110, 10662110] {
        let mut e = game(&[cid]);
        let m = swb_core::bundle::bundle().modes_for(cid).iter().find(|m| m.is_crystallize()).unwrap();
        e.core.pm(0).mana = m.cost;
        e.core.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: m.mode_id.clone() }).unwrap();
        e.step(END_TURN).unwrap();
        let mut snapshot = view(&e, 1, 8).unwrap();
        for banish in [10701310, 10443310, 10204110] {
            snapshot.me.hand = vec![banish];
            snapshot.me.hand_info.clear();
            snapshot.me.pp = 9;
            snapshot.me.max_pp = 9;
            let mut ready = build(&snapshot).unwrap();
            assert!(legal(&mut ready).contains(&(PLAY_OFFSET as u16)), "{banish} should target crystal {cid}");
            ready.step(PLAY_OFFSET).unwrap();
            if ready.core.state.pending_choice().is_some() {
                let a = legal(&mut ready)[0];
                ready.step(usize::from(a)).unwrap();
            }
            assert!(ready.core.state.pending_choice().is_none());
            assert!(ready.core.p(1).board.is_empty(), "{banish} failed to banish crystal {cid}");
            if banish == 10443310 {
                assert_eq!(ready.core.p(0).hand[0].card_id(), cid);
                assert!(ready.core.p(0).hand[0].definition.is_follower);
            }
        }
    }
}

#[test]
fn genuine_aura_protects_the_follower_and_the_ring() {
    for item in
        [json!({"kind":"unit","card":10663110,"atk":3,"hp":3}), json!({"kind":"amulet","card":90064210,"countdown":1})]
    {
        let mut e = game(&[10701310, 10443310]);
        let mut spec = view(&e, 0, 7).unwrap();
        spec.opp.board = vec![serde_json::from_value(item).unwrap()];
        e = build(&spec).unwrap();
        let actions = swb_core::search::plan::legal(&mut e);
        assert!(!actions.contains(&(PLAY_OFFSET as u16)));
        assert!(!actions.contains(&(PLAY_OFFSET as u16 + 1)));
    }
}

#[test]
fn a_crystal_can_expire_then_be_resummoned_after_two_snapshot_round_trips() {
    for cid in [10661110, 10962120, 10952110, 10662110, 10663110] {
        let mut env = game(&[cid, 10664110]);
        let m = swb_core::bundle::bundle().modes_for(cid).iter().find(|m| m.is_crystallize()).unwrap();
        env.core.pm(0).mana = m.cost;
        let cmd = Command::PlayCard { player_index: 0, hand_index: 0, mode_id: m.mode_id.clone() };
        assert!(env.core.legal_commands().unwrap().contains(&cmd));
        env.core.apply(&cmd).unwrap();
        let mut snap = view(&env, 0, 7).unwrap();
        let LiveBoard::Amulet(a) = &mut snap.me.board[0] else { panic!() };
        assert_eq!(a.play_mode_id.as_deref(), Some(m.mode_id.as_str()));
        a.play_mode_id = None;
        a.countdown = Some(1);
        let mut from_live = build(&snap).unwrap();
        from_live.step(END_TURN).unwrap();
        from_live.step(END_TURN).unwrap();
        assert_eq!(from_live.core.p(0).board[0].as_unit().unwrap().definition.card_id, cid);
        let mut copy = build(&view(&from_live, 0, 7).unwrap()).unwrap();
        assert!(copy.core.state.destroyed_followers.is_empty(), "crystal {cid} was restored as a destroyed follower");
        assert_eq!(copy.core.state.destroyed_amulets.len(), 1);
        let record = &copy.core.state.destroyed_amulets[0];
        assert_eq!((record.effective_cost(), record.summon_countdown), (m.cost, m.countdown));
        copy.step(PLAY_OFFSET).unwrap();
        let restored = copy.core.p(0).board.last().unwrap().as_amulet().unwrap();
        assert_eq!(restored.definition.card_id, cid);
        assert_eq!(restored.play_mode_id.as_ref(), Some(&m.mode_id));
        assert_eq!((restored.effective_base_cost(), restored.countdown), (m.cost, m.countdown));
    }
}

#[test]
fn both_seats_keep_the_crystal_cost_even_when_the_current_countdown_is_omitted_or_extended() {
    let e = game(&[]);
    let mut s = view(&e, 0, 0).unwrap();
    for supplied in [None, Some(1), Some(7)] {
        let a: LiveBoard = serde_json::from_value(json!({"kind":"amulet","card":10663110,"countdown":supplied})).unwrap();
        s.me.board = vec![a.clone()];
        s.opp.board = vec![a];
        let e = build(&s).unwrap();
        for pi in 0..2 {
            let crystal = e.core.p(pi).board[0].as_amulet().unwrap();
            assert_eq!(crystal.effective_base_cost(), 1);
            assert_eq!(crystal.countdown, supplied.or(Some(3)));
        }
    }
}

#[test]
fn explicit_modes_are_checked_against_the_card_and_ordinary_amulets_stay_ordinary() {
    let e = game(&[]);
    let mut s = view(&e, 0, 0).unwrap();
    for (card, mode) in [(10663110, "crystallize_2"), (10672110, "accelerate_3"), (10662210, "crystallize_1")] {
        s.opp.board = vec![serde_json::from_value(json!({"kind":"amulet","card":card,"play_mode_id":mode})).unwrap()];
        assert!(build(&s).is_err(), "{card}, {mode}");
    }
    s.opp.board = vec![serde_json::from_value(json!({"kind":"amulet","card":10662210})).unwrap()];
    let e = build(&s).unwrap();
    let am = e.core.p(1).board[0].as_amulet().unwrap();
    assert_eq!(am.play_mode_id, None);
    assert_eq!(am.countdown, Some(4));
}
