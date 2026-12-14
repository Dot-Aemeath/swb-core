#![cfg(feature = "search")]

//! A public per-source trigger is part of the position. Two equally-priced,
//! equally legal plays can resolve differently even without any hidden cards.
use serde_json::{json, Value};
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, PLAY_OFFSET};
use swb_core::obs::{encode, encode_v3, OBS_SIZE, OBS_V3_SIZE};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE};
use swb_core::search::live::{build, view};
use swb_core::search::plan::legal;

fn scene(hand: i64, board: Value, emblems: Value) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    build(
        &serde_json::from_value(json!({
            "first":0,"turn":15,
            "me":{"pp":8,"max_pp":8,"turns_started":8,"class_id":2,
                  "hand":[hand],"deck":[10001110],"board":board,"emblems":emblems},
            "opp":{"turns_started":7,"class_id":6,"deck_count":8}
        }))
        .unwrap(),
    )
    .unwrap()
}

fn obs(env: &mut Env, pi: i64) -> (Vec<u8>, Vec<u8>) {
    let mut v2 = vec![0; OBS_SIZE];
    let mut v3 = vec![0; OBS_V3_SIZE];
    let mut v4 = vec![0; OBS_V4_SIZE];
    encode(&env.core, pi, &mut v2).unwrap();
    encode_v3(&env.core, pi, &mut v3).unwrap();
    encode_v4(env, pi, &mut v4).unwrap();
    assert_eq!(v2, v3[..OBS_SIZE]);
    (v3, v4)
}

fn diff(a: &[u8], b: &[u8]) -> Vec<usize> {
    (0..a.len()).filter(|&i| a[i] != b[i]).collect()
}

#[test]
fn the_bundle_fits_the_two_bit_permanent_and_emblem_fields() {
    use swb_core::bundle::bundle;
    use swb_core::kw::Rt;
    use swb_core::types::ListenerZone;
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    // Bits 12..15 of the model projection carry deficits and progress.
    assert!(Rt::ALL.iter().all(|x| x.bit() < (1 << 12)));
    let check = |id: i64, once: bool, max: Option<i64>, period: Option<std::num::NonZeroU16>| {
        assert_eq!(once as usize + max.is_some() as usize + period.is_some() as usize, 1, "{id} needs multiple flags");
        assert!(max.unwrap_or(1) <= 3 && period.map_or(1, |p| p.get()) <= 4, "progress overflow for {id}");
    };
    let mut total = 0;
    for (&id, defs) in &bundle().listener_defs {
        for zone in [ListenerZone::Board, ListenerZone::LeaderArea] {
            let mut n = 0;
            for d in defs.iter().filter(|d| d.zone == zone && d.tracks_progress()) {
                check(id, d.once_per_turn, d.max_activations, d.activation_period);
                n += 1;
            }
            assert!(n <= 1, "more than one tracked listener on {id}");
            total += n;
        }
    }
    for em in bundle().emblem_defs.values() {
        let id = em.source_card_id;
        let mut n =
            bundle().listeners_for(id).iter().filter(|d| d.zone == ListenerZone::LeaderArea && d.tracks_progress()).count();
        for tr in
            em.triggers.iter().filter(|t| t.once_per_turn || t.max_activations.is_some() || t.activation_period.is_some())
        {
            check(id, tr.once_per_turn, tr.max_activations, tr.activation_period);
            total += 1;
            n += 1;
        }
        assert!(n <= 1, "more than one tracked trigger on emblem {}", em.emblem_id);
    }
    assert!(total >= 19);
}

fn listener(count: i64, used: bool) -> Value {
    json!({"definition_index":0,"activations":count,"used_this_turn":used})
}

#[test]
fn a_spell_deals_two_or_zero_depending_on_which_copy_is_spent() {
    let mut a = scene(10031310, json!([{"kind":"unit","card":11021120,"atk":2,"hp":2}]), json!([]));
    let mut b =
        scene(10031310, json!([{"kind":"unit","card":11021120,"atk":2,"hp":2,"listeners":[listener(1,true)]}]), json!([]));
    assert_eq!(legal(&mut a), legal(&mut b));
    let both = [0, 1].map(|pi| (obs(&mut a, pi), obs(&mut b, pi)));
    for game in [&mut a, &mut b] {
        game.step(PLAY_OFFSET).unwrap();
    }
    assert_eq!((a.core.p(1).health, b.core.p(1).health), (18, 20));
    for (side, ((a3, a4), (b3, b4))) in both.into_iter().enumerate() {
        assert_eq!(diff(&a3, &b3), vec![113 + 60 * side]);
        assert_eq!(diff(&a4, &b4), vec![1632 + 5 * side]);
    }
}

#[test]
fn the_emblem_can_evolve_one_follower_per_turn() {
    let id = "yuel_societte_dancing_duo";
    let mut a = scene(10021110, json!([]), json!([{"id":id}]));
    let mut b = scene(10021110, json!([]), json!([{"id":id,"listeners":[listener(1,true)]}]));
    assert_eq!(legal(&mut a), legal(&mut b));
    let both = [0, 1].map(|pi| (obs(&mut a, pi), obs(&mut b, pi)));
    for game in [&mut a, &mut b] {
        game.step(PLAY_OFFSET).unwrap();
    }
    assert!(a.core.p(0).board[0].as_unit().unwrap().evolved);
    assert!(!b.core.p(0).board[0].as_unit().unwrap().evolved);
    for (side, ((a3, a4), (b3, b4))) in both.into_iter().enumerate() {
        assert_eq!(diff(&a3, &b3), vec![827]);
        assert_eq!(b3[827], 1 << (2 * side));
        assert_eq!(diff(&a4, &b4), vec![1642 + 5 * side]);
    }
}

#[test]
fn capped_and_periodic_effects_keep_their_own_phase_through_reload() {
    for n in [1, 2, 3, 4, 5, 90, 91] {
        let mut env = scene(
            10021110,
            json!([
                {"kind":"unit","card":10964120,"atk":3,"hp":5,"listeners":[listener(n,false)]},
                {"kind":"amulet","card":10703210,"listeners":[listener(n.min(3),false)]},
                {"kind":"unit","card":11021120,"atk":2,"hp":2,"listeners":[listener(n,false)]},
                {"kind":"unit","card":11021120,"atk":2,"hp":2,"listeners":[listener(n,true)]}
            ]),
            json!([
                {"id":"noeinhowell_interrogation","activation_counts":[[0,n.min(2)]]},
                {"id":"almaelys_affluent_strategist","activation_counts":[[0,n]],"countdown":2},
                {"id":"cutthroat_fluxblade_convict","once_per_turn_used":[0],"activation_counts":[[0,n]]}
            ]),
        );
        for p in [0, 1] {
            let mut copy = build(&view(&env, p, 13).unwrap()).unwrap();
            for (game, pi) in [(&mut env, p), (&mut copy, 0)] {
                let side = p as usize;
                let (v3, v4) = obs(game, pi);
                for (i, want) in [n % 3, n.min(3), 0, 1].into_iter().enumerate() {
                    let slot = side * 5 + i;
                    assert_eq!(v3[113 + 12 * slot] >> 6, want as u8, "board {i} at {n}");
                    assert_eq!(v4[1632 + slot], want as u8);
                }
                for (i, want) in [n.min(2), n % 2, 1].into_iter().enumerate() {
                    assert_eq!((v3[827 + i] >> (side * 2)) & 3, want as u8, "emblem {i} at {n}");
                    assert_eq!(v4[1642 + side * 5 + i], want as u8);
                }
            }
        }
    }
}
