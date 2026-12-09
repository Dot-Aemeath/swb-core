//! Constructed deck validation (40 cards, leader class 1..=7, collectible,
//! class match, <=3 per card name across reprints) and atomic Pool::reconfigure_slots.

use serde_json::Value;
use swb_core::batch::{Pool, Slot};
use swb_core::bundle::{bundle, load_bundle};
use swb_core::env::{validate_constructed_deck, Env};
use swb_core::search::arena::{new_env, GameSpec};

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/data");
const REPRINT_A: i64 = 10131320; // 暴风破 (pack 1, Runecraft)
const REPRINT_B: i64 = 10831310; // 暴风破 (pack 8, Runecraft)
const TOKEN_CARD: i64 = 90071210; // 未来核心 (uncollectible token)

fn load() {
    load_bundle(&format!("{DATA}/bundle.json")).unwrap();
}

fn valid_rune_deck() -> Vec<i64> {
    let mut ids: Vec<i64> = bundle()
        .cards
        .iter()
        .filter(|c| c.is_collectible && (c.class_id == 3 || c.class_id == 0) && c.card_id != REPRINT_A && c.card_id != REPRINT_B)
        .map(|c| c.card_id)
        .take(40)
        .collect();
    assert_eq!(ids.len(), 40);
    ids.truncate(40);
    ids
}

#[test]
fn fixtures_pass_constructed_validation() {
    load();
    let fx: Value = serde_json::from_str(&std::fs::read_to_string(format!("{DATA}/decks/fixtures.json")).unwrap()).unwrap();
    for d in fx.as_array().unwrap() {
        let class_id = d["class_id"].as_i64().unwrap();
        let ids: Vec<i64> = d["card_ids"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect();
        validate_constructed_deck(&ids, class_id).unwrap_or_else(|e| panic!("fixture {} failed: {e}", d["name"]));
    }
}

#[test]
fn constructed_deck_rejects_invalid_inputs_and_same_name_reprints() {
    load();
    let base = valid_rune_deck();
    assert!(validate_constructed_deck(&base, 3).is_ok());

    // Wrong leader class
    assert!(validate_constructed_deck(&base, 0).is_err());
    assert!(validate_constructed_deck(&base, 8).is_err());

    // Wrong deck length
    assert!(validate_constructed_deck(&base[..39], 3).is_err());
    let mut too_long = base.clone();
    too_long.push(base[0]);
    assert!(validate_constructed_deck(&too_long, 3).is_err());

    // Unknown card id
    let mut unknown = base.clone();
    unknown[0] = 99999999;
    assert!(validate_constructed_deck(&unknown, 3).is_err());

    // Uncollectible / token card
    let mut with_token = base.clone();
    with_token[0] = TOKEN_CARD;
    assert!(validate_constructed_deck(&with_token, 3).is_err());

    // Wrong class card (Forestcraft card in Runecraft deck)
    let forest_card = bundle().cards.iter().find(|c| c.is_collectible && c.class_id == 1).unwrap().card_id;
    let mut wrong_class = base.clone();
    wrong_class[0] = forest_card;
    assert!(validate_constructed_deck(&wrong_class, 3).is_err());

    // 4 copies of same card_id
    let mut four_same_id = base.clone();
    four_same_id[0] = REPRINT_A;
    four_same_id[1] = REPRINT_A;
    four_same_id[2] = REPRINT_A;
    four_same_id[3] = REPRINT_A;
    assert!(validate_constructed_deck(&four_same_id, 3).is_err());

    // 3 copies across two reprinted card_ids sharing the same name (暴风破): allowed
    let mut three_reprint = base.clone();
    three_reprint[0] = REPRINT_A;
    three_reprint[1] = REPRINT_A;
    three_reprint[2] = REPRINT_B;
    assert!(validate_constructed_deck(&three_reprint, 3).is_ok());

    // 4 copies across two reprinted card_ids sharing the same name (暴风破): rejected
    let mut four_reprint = three_reprint.clone();
    four_reprint[3] = REPRINT_B;
    let err = validate_constructed_deck(&four_reprint, 3).unwrap_err();
    assert!(err.contains("暴风破"), "expected card name in error, got: {err}");

    // arena::new_env validates first and decks
    let bad_first = GameSpec { deck_a: base.clone(), class_a: 3, deck_b: base.clone(), class_b: 3, seed: 1, first: 2 };
    assert!(new_env(&bad_first).is_err());
    let ok_spec = GameSpec { deck_a: base.clone(), class_a: 3, deck_b: base, class_b: 3, seed: 1, first: 0 };
    assert!(new_env(&ok_spec).is_ok());
}

#[test]
fn reconfigure_slots_is_atomic_on_error() {
    load();
    let d1 = valid_rune_deck();
    let mut d2 = valid_rune_deck();
    d2[0] = REPRINT_A;
    let c1 = validate_constructed_deck(&d1, 3).unwrap();
    let slots = vec![
        Slot::new(Env::new(c1.clone(), 3, c1.clone(), 3, 100), 100),
        Slot::new(Env::new(c1.clone(), 3, c1.clone(), 3, 200), 200),
    ];
    let pool = Pool::new(slots, 1);

    // Slot 0 valid, slot 1 invalid -> neither slot should be mutated.
    let mut bad = d2.clone();
    bad[0] = TOKEN_CARD;
    let err = pool.reconfigure_slots(
        &[0, 1],
        &[(d2.clone(), 3, d2.clone(), 3), (bad, 3, d2.clone(), 3)],
        &[999, 888],
    );
    assert!(err.is_err());
    assert_eq!(pool.with_slot(0, |s| s.seed), Some(100));
    assert_eq!(pool.with_slot(1, |s| s.seed), Some(200));

    // Duplicate slot index -> rejected atomically.
    let dup = pool.reconfigure_slots(
        &[0, 0],
        &[(d2.clone(), 3, d2.clone(), 3), (d2.clone(), 3, d2.clone(), 3)],
        &[777, 666],
    );
    assert!(dup.is_err());
    assert_eq!(pool.with_slot(0, |s| s.seed), Some(100));

    // Out-of-range index after valid slot -> rejected atomically.
    let oor = pool.reconfigure_slots(
        &[0, 5],
        &[(d2.clone(), 3, d2.clone(), 3), (d2.clone(), 3, d2.clone(), 3)],
        &[777, 666],
    );
    assert!(oor.is_err());
    assert_eq!(pool.with_slot(0, |s| s.seed), Some(100));

    // Valid batch -> commits both slots.
    pool.reconfigure_slots(
        &[0, 1],
        &[(d2.clone(), 3, d2.clone(), 3), (d1.clone(), 3, d2, 3)],
        &[301, 302],
    )
    .unwrap();
    assert_eq!(pool.with_slot(0, |s| s.seed), Some(301));
    assert_eq!(pool.with_slot(1, |s| s.seed), Some(302));
}
