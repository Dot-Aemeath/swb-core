#![cfg(feature = "search")]

//! Only reconstruct positions that fit the public action layout and
//! the leader area used in regular matches.
use serde_json::json;
use swb_core::bundle::{bundle, load_bundle};
use swb_core::search::{
    live::{build, view, LiveEmblem, LiveFaith, LiveSpec},
    scenario,
};

fn position() -> LiveSpec {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let board = vec![json!({"kind":"unit","card":10001130,"atk":4,"hp":5,"can_attack":true}); 5];
    serde_json::from_value(json!({
        "turn":19,"first":0,
        "me":{"class_id":3,"pp":10,"max_pp":10,"turns_started":10,"hand":vec![10001130;9],"board":board},
        "opp":{"class_id":7,"turns_started":9,"deck_count":10,"board":board,
            "hand":[90071110],"hand_hidden":8,"known_hand":[{"slot":6,"card":90071110}]}
    }))
    .unwrap()
}

#[test]
fn a_sixth_attacker_would_alias_the_first_evolve_action() {
    let s = position();
    let mut e = build(&s).unwrap();
    assert_eq!(e.core.p(1).hand[6].card_id(), 90071110);
    assert_eq!(e.core.p(1).hand.len(), 9);
    let mask = e.action_mask().unwrap();
    for (i, ok) in mask.into_iter().enumerate() {
        if ok {
            e.clone().step(i).unwrap();
        }
    }
    for me in [true, false] {
        let mut bad = s.clone();
        let side = if me { &mut bad.me } else { &mut bad.opp };
        side.board.push(side.board[0].clone());
        assert!(build(&bad).is_err(), "me={me}: oversized board accepted");
    }
}

#[test]
fn count_known_cards_once_and_reject_a_tenth_hand_slot() {
    let mut s = position();
    s.opp.hand.clear(); // Known cards can also appear as a sparse list only.
    assert_eq!(build(&s).unwrap().core.p(1).hand.len(), 9);
    for me in [true, false] {
        let mut bad = s.clone();
        if me {
            bad.me.hand.push(10001130);
        } else {
            bad.opp.hand_hidden += 1;
        }
        assert!(build(&bad).is_err(), "me={me}: oversized hand accepted");
    }
}

#[test]
fn behavioural_probes_have_the_same_slot_bounds() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for side in ["me", "opp"] {
        for (n, m, allowed) in [(9, 5, true), (10, 5, false), (9, 6, false)] {
            let mut raw = json!({"turn":13,"me":{"class_id":7},"opp":{"class_id":4}});
            raw[side]["hand"] = json!(vec![10001130; n]);
            raw[side]["board"] = json!(vec![json!({"card":10001130,"atk":4,"hp":5,"can_attack":true}); m]);
            let spec = serde_json::from_value(raw).unwrap();
            assert_eq!(scenario::build(&spec).is_ok(), allowed, "{side}, {n}, {m}");
        }
    }
}

#[test]
fn emblems_and_faith_share_five_slots_but_not_across_players() {
    let mut s = position();
    let faith = LiveFaith { id: "eld_crystals".into(), ..Default::default() };
    let crest = LiveEmblem { id: "lhynkal_wandering_fool".into(), ..Default::default() };
    for side in [&mut s.me, &mut s.opp] {
        side.faiths.push(faith.clone());
        side.emblems.push(crest.clone());
    }
    assert!(build(&s).is_ok());
    for me in [true, false] {
        for duplicate in ["crest", "faith", "sixth"] {
            let mut bad = s.clone();
            let side = if me { &mut bad.me } else { &mut bad.opp };
            match duplicate {
                "crest" => side.emblems.push(crest.clone()),
                "faith" => side.faiths.push(faith.clone()),
                _ => {
                    let mut keys = bundle().emblem_defs.keys().map(|id| id.to_string()).collect::<Vec<_>>();
                    keys.sort();
                    side.emblems = keys.into_iter().take(5).map(|id| LiveEmblem { id, ..Default::default() }).collect();
                    let mut full = bad.clone();
                    let who = if me { &mut full.me } else { &mut full.opp };
                    who.emblems.pop();
                    let e = build(&full).unwrap();
                    let data = view(&e, 0, 5).unwrap();
                    let restored = if me { &data.me } else { &data.opp };
                    assert_eq!((restored.emblems.len(), restored.faiths.len()), (4, 1));
                }
            }
            assert!(build(&bad).is_err(), "me={me}: {duplicate} accepted");
        }
    }
}

#[test]
fn amulets_cannot_be_counted_as_follower_entries_in_partial_histories() {
    let mut s = position();
    s.opp.entered = vec![90071140, 90071210]; // Ancient Artifact and an Artifact amulet.
    assert!(build(&s).is_err());
}

#[test]
fn contradictory_public_slots_never_silently_reorder_a_hand() {
    use swb_core::search::live::LiveKnownHand;
    let s = position();
    let mut bad = s.clone();
    bad.opp.known_hand[0].slot = 9;
    assert!(build(&bad).is_err());
    let mut bad = s.clone();
    bad.opp.known_hand[0].card = 10001130;
    assert!(build(&bad).is_err());
    let mut bad = s.clone();
    bad.opp.hand.clear();
    bad.opp.hand_hidden = 7;
    bad.opp.known_hand.push(LiveKnownHand { slot: 6, card: 10001130 });
    assert!(build(&bad).is_err());
    bad.opp.known_hand[1].slot = 2;
    let e = build(&bad).unwrap();
    let known: Vec<_> =
        e.core.p(1).hand.iter().enumerate().filter(|(_, h)| h.public_known).map(|(i, h)| (i, h.card_id())).collect();
    assert_eq!(known, vec![(2, 10001130), (6, 90071110)]);
    let mut bad = s;
    bad.me.known_hand.push(LiveKnownHand { slot: 3, card: 90071110 });
    assert!(build(&bad).is_err());
    bad.me.known_hand[0].card = 10001130;
    assert!(build(&bad).unwrap().core.p(0).hand[3].public_known);
}

#[test]
fn an_invalid_turn_owner_clock_or_duration_cannot_enter_search() {
    let s = position();
    for first in [-1, 2] {
        let mut bad = s.clone();
        bad.first = first;
        assert!(build(&bad).is_err());
    }
    for turn in [-1, 0, i64::MAX] {
        let mut bad = s.clone();
        bad.turn = Some(turn);
        assert!(build(&bad).is_err());
    }
    let mut bad = s;
    bad.turn = None;
    bad.me.turns_started = i64::MAX;
    assert!(build(&bad).is_err());
    for (duration, seat, valid) in [
        ("until_end_of_turn", None, false),
        ("until_end_of_turn", Some(2), false),
        ("until_end_of_turn", Some(0), true),
        ("until_end_of_opponent_turn", Some(1), true),
        ("permanent", Some(0), false),
        ("permanent", None, true),
    ] {
        let raw = json!({"first":0,"turn":3,"me":{"class_id":3,"hand":[10001130],
            "hand_info":[{"cost_modifiers":[{"value":{"mode":"subtract","amount":2},
            "duration":duration,"expires_for_player":seat}]}]},
            "opp":{"class_id":7}});
        let spec = serde_json::from_value::<LiveSpec>(raw);
        assert_eq!(spec.is_ok(), valid, "duration={duration}, expiry={seat:?}");
        if let Ok(spec) = spec {
            let e = build(&spec).unwrap();
            assert_eq!(e.core.p(0).hand[0].current_cost(), 2);
            let projected = serde_json::to_value(view(&e, 0, 17).unwrap()).unwrap();
            let m = &projected["me"]["hand_info"][0]["cost_modifiers"][0];
            assert_eq!(m["duration"], duration);
            assert_eq!(m["expires_for_player"], json!(seat));
            assert!(m.get("lifetime").is_none());
        }
    }
}
