#![cfg(feature = "search")]

//! Non-repeating random effects leave a public set of used options on
//! each permanent. The order of the rolls does not affect the next one.
use serde_json::{json, Value};
use swb_core::bundle::{bundle, load_bundle};
use swb_core::env::{Env, END_TURN};
use swb_core::obs::{encode, encode_v3, OBS_SIZE, OBS_V3_SIZE};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE};
use swb_core::search::live::{build, view, LiveEmblem};
use swb_core::search::plan::legal;

const WHEEL: i64 = 10574110;
const POS: &str = "slaus_positive_wheel";
const NEG: &str = "slaus_negative_wheel";

#[test]
fn recorded_effects_fit_the_current_layout() {
    use swb_core::types::ListenerZone;
    // The compact observation reuses per-source fields. Reassess the
    // layout if another random set, material form or listener is added.
    fn check(node: &Value, found: &mut Vec<String>) {
        match node {
            Value::Object(c) => {
                if let Some(key) = node["random_choice_history_key"].as_str() {
                    let options = node["random_choice_options"].as_array().unwrap();
                    assert!(options.len() <= 3, "{key} no longer fits");
                    found.push(key.into());
                }
                for v in c.values() {
                    check(v, found);
                }
            }
            Value::Array(values) => {
                for v in values {
                    check(v, found);
                }
            }
            _ => {}
        }
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json");
    load_bundle(path).unwrap();
    let defs: Value = serde_json::from_reader(std::io::BufReader::new(std::fs::File::open(path).unwrap())).unwrap();
    let mut found = Vec::new();
    check(&defs, &mut found);
    found.sort();
    assert_eq!(found, [NEG, NEG, POS]);
    assert!(bundle().fusion_for(WHEEL).is_none());
    let em = bundle().emblem_def(NEG).unwrap();
    assert!(em.triggers.iter().all(|t| !t.once_per_turn && t.max_activations.is_none() && t.activation_period.is_none()));
    assert!(!bundle()
        .listeners_for(em.source_card_id)
        .iter()
        .any(|d| d.zone == ListenerZone::LeaderArea && d.tracks_progress()));
}

fn rolls(key: &str, seq: &[i64]) -> Value {
    json!([[key, seq]])
}

fn setup(positive: &[i64], negative: &[i64]) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut opp = json!({"class_id":7,"turns_started":7,"hp":19,"deck_count":8});
    if !positive.is_empty() {
        opp["board"] = json!([{"kind":"unit","card":WHEEL,"atk":2,"hp":1,
            "random_choice_history":rolls(POS,positive)}]);
    }
    if !negative.is_empty() {
        opp["emblems"] = json!([{"id":NEG,"countdown":3-negative.len(),
            "random_choice_history":rolls(NEG,negative)}]);
    }
    build(
        &serde_json::from_value(json!({
            "first":0,"turn":15,"me":{"pp":8,"max_pp":8,"turns_started":8,"class_id":7,
                  "hand":[10001110],"deck":[10001110]},"opp":opp
        }))
        .unwrap(),
    )
    .unwrap()
}

fn bytes(e: &mut Env, seat: i64) -> (Vec<u8>, Vec<u8>) {
    let mut compact = vec![0; OBS_SIZE];
    let mut a = vec![0; OBS_V3_SIZE];
    let mut b = vec![0; OBS_V4_SIZE];
    encode(&e.core, seat, &mut compact).unwrap();
    encode_v3(&e.core, seat, &mut a).unwrap();
    encode_v4(e, seat, &mut b).unwrap();
    assert_eq!(compact, a[..OBS_SIZE]);
    (a, b)
}

fn pair(mut a: Env, mut b: Env, hp: (i64, i64), atk: Option<(i64, i64)>) {
    assert_eq!(legal(&mut a), legal(&mut b));
    let obs = [0, 1].map(|p| (bytes(&mut a, p), bytes(&mut b, p)));
    for e in [&mut a, &mut b] {
        e.step(END_TURN).unwrap();
    }
    assert_eq!((a.core.p(1).health, b.core.p(1).health), hp);
    if let Some(pair) = atk {
        let read = |e: &Env| e.core.p(1).board[0].as_unit().unwrap().attack;
        assert_eq!((read(&a), read(&b)), pair);
    }
    for ((a3, a4), (b3, b4)) in obs {
        assert!(a3 != b3, "same v3 input predicts different forced rolls");
        assert!(a4 != b4, "same v4 input predicts different forced rolls");
    }
}

#[test]
fn slaus_will_heal_or_buff_the_board() {
    // Rotation siblings 45126192, decision 58. Only one wheel survives.
    pair(setup(&[1, 0], &[]), setup(&[0, 2], &[]), (20, 19), Some((2, 4)));
}

#[test]
fn identical_countdowns_do_not_imply_the_same_last_roll() {
    pair(setup(&[], &[1, 0]), setup(&[], &[0, 2]), (16, 19), None);
}

#[test]
fn all_five_emblems_and_both_sides_preserve_independent_masks() {
    let mut e = setup(&[0, 1], &[2]);
    let mut spec = view(&e, 0, 1).unwrap();
    let first = spec.opp.emblems[0].clone();
    // A real leader can have just one copy of this crest. Exercise each
    // location in turn, with a different offset on the opposing side.
    let mut fillers =
        bundle().emblem_defs.keys().filter(|id| id.as_str() != NEG).map(|id| id.to_string()).collect::<Vec<_>>();
    fillers.sort();
    for slot in 0..5 {
        for (i, p) in [&mut spec.me, &mut spec.opp].into_iter().enumerate() {
            let mut crest = first.clone();
            let mask = slot + 1 + i;
            let used = (0..3).filter(|k| mask & (1 << k) != 0).collect::<Vec<_>>();
            crest.countdown = Some(3 - used.len() as i64);
            crest.random_choice_history = vec![(NEG.into(), used)];
            p.emblems = fillers.iter().take(4).map(|id| LiveEmblem { id: id.clone(), ..Default::default() }).collect();
            p.emblems.insert((slot + i) % 5, crest);
        }
        e = build(&spec).unwrap();
        for seat in [0, 1] {
            let (a, b) = bytes(&mut e, seat);
            for side in 0..2 {
                for j in 0..5 {
                    let owner = side ^ seat as usize;
                    let mask = if j == (slot + owner) % 5 { (slot + 1 + owner) as u8 } else { 0 };
                    let low = (a[827 + j] >> (2 * side)) & 3;
                    let high = (a[825 + side] >> (j + 1)) & 1;
                    assert_eq!(low | (high << 2), mask);
                    assert_eq!(b[1706 + 5 * side + j], mask);
                    assert_eq!(a[825 + side] & 1, 0, "ordinary deck-out");
                    assert_eq!(b[1642 + 5 * side + j], 0, "independent activation count");
                }
            }
            let j = 5 * (1 - seat) as usize;
            assert_eq!(a[110 + 12 * j] >> 5, 3);
            assert_eq!(b[1696 + j], 3);
            assert_eq!(b[1686 + j], 0, "independent fusion progress");
        }
    }
}

#[test]
fn option_order_does_not_matter_and_all_used_is_distinct() {
    let mut a = setup(&[0, 1], &[0, 2]);
    let mut b = setup(&[1, 0], &[2, 0]);
    let mut c = setup(&[1, 0, 2], &[2, 0]);
    for seat in [0, 1] {
        assert_eq!(bytes(&mut a, seat), bytes(&mut b, seat));
        let (x, y) = bytes(&mut c, seat);
        let j = 5 * (1 - seat) as usize;
        assert_eq!(x[110 + 12 * j] >> 5, 7);
        assert_eq!(y[1696 + j], 7);
    }
}
