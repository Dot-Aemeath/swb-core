#![cfg(feature = "search")]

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

#[test]
fn every_custom_mulligan_button_is_executable_and_invalid_exchanges_are_atomic() {
    use swb_core::engine::EngineError;
    use swb_core::env::CHOICE_OFFSET;
    use swb_core::search::hash::state_key;
    load();
    let cards: Vec<_> = valid_rune_deck().into_iter().map(|id| bundle().card(id).unwrap()).collect();
    for n in [4usize, 5, 6, 7, 8, 40] {
        for seat in [0, 1] {
            let mut env = Env::new(cards[..n].to_vec(), 3, cards[..n].to_vec(), 3, 19);
            env.core.cfg.starting_player = Some(seat);
            env.reset(19).unwrap();
            let mask = env.action_mask().unwrap();
            let before = state_key(&env);
            let original = &env.core.p(seat).hand;
            for bits in 0usize..16 {
                let a = CHOICE_OFFSET + bits;
                let valid = bits.count_ones() as usize <= n - 4;
                assert_eq!(mask[a], valid, "n={n}, seat={seat}, bits={bits}");
                let mut branch = env.clone();
                if valid {
                    branch.step(a).unwrap();
                    assert_eq!(branch.decision_player(), 1 - seat);
                    let p = branch.core.p(seat);
                    assert_eq!((p.hand.len(), p.deck.len()), (4, n - 4));
                    for (i, h) in p.hand.iter().enumerate() {
                        assert_eq!(h.card_id() == original[i].card_id(), bits & (1 << i) == 0);
                    }
                } else {
                    assert!(matches!(branch.step(a), Err(EngineError::Illegal(_))));
                    assert_eq!(state_key(&branch), before);
                    let err = branch.core.resolve_mulligan_choice(seat, &format!("mulligan:{bits}"));
                    assert!(matches!(err, Err(EngineError::Illegal(_))));
                    assert_eq!(state_key(&branch), before);
                }
            }
        }
    }
}

#[test]
fn custom_reset_rejects_insufficient_deck_or_invalid_class_before_dealing() {
    use swb_core::engine::EngineError;
    load();
    let cards = vec![bundle().card(10001110).unwrap(); 8];
    for (n, class) in [(0, 3), (3, 3), (8, -1), (8, 8)] {
        let mut env = Env::new(cards[..n].to_vec(), class, cards.clone(), 2, 1);
        let before = env.core.rng.digest();
        assert!(matches!(env.reset(33), Err(EngineError::Illegal(_))));
        assert_eq!(env.core.rng.digest(), before);
    }
}

#[test]
fn direct_mulligan_api_rejects_wrong_owner_fake_tokens_and_expired_answers_before_mutation() {
    use swb_core::{engine::EngineError, fingerprint::replay_fingerprint, state::Command};
    load();
    let cards: Vec<_> = valid_rune_deck().into_iter().map(|id| bundle().card(id).unwrap()).collect();
    for first in [0, 1] {
        let mut e = Env::new(cards.clone(), 3, cards.clone(), 3, 41);
        e.core.cfg.starting_player = Some(first);
        e.reset(41).unwrap();
        let invalid = |env: &mut Env, who, answer: &str| {
            let before = (replay_fingerprint(env), env.core.state_version(), env.core.rng.digest());
            let err = env.core.resolve_mulligan_choice(who, answer);
            assert!(matches!(err, Err(EngineError::Illegal(_))), "{who} {answer}: {err:?}");
            assert_eq!(before, (replay_fingerprint(env), env.core.state_version(), env.core.rng.digest()));
            env.core.validate_boundary().unwrap();
        };
        for owner in [first, 1 - first] {
            invalid(&mut e, 1 - owner, "mulligan:1");
            invalid(&mut e, owner, "bogus:1");
            invalid(&mut e, owner, "mulligan:01");
            invalid(&mut e, owner, "mulligan:16");
            let mut policy = e.clone();
            policy.core.apply(&Command::Choose { player_index: owner, option_id: "mulligan:1".into() }).unwrap();
            e.core.resolve_mulligan_choice(owner, "mulligan:1").unwrap();
            assert_eq!(replay_fingerprint(&e), replay_fingerprint(&policy));
            assert_eq!(e.core.state_version(), policy.core.state_version());
            invalid(&mut e, owner, "mulligan:1");
        }
        invalid(&mut e, first, "mulligan:0");
    }
}

fn valid_rune_deck() -> Vec<i64> {
    let mut ids: Vec<i64> = bundle()
        .cards
        .iter()
        .filter(|c| {
            c.is_collectible && (c.class_id == 3 || c.class_id == 0) && c.card_id != REPRINT_A && c.card_id != REPRINT_B
        })
        .map(|c| c.card_id)
        .take(40)
        .collect();
    assert_eq!(ids.len(), 40);
    ids.truncate(40);
    ids
}

#[test]
fn incremental_replacements_match_complete_validation_and_reject_atomically() {
    use swb_core::deck::DeckDraft;
    load();
    let mut ids = valid_rune_deck();
    ids[..3].copy_from_slice(&[REPRINT_A, REPRINT_A, REPRINT_B]);
    let mut draft = DeckDraft::from_ids(&ids, 3).unwrap();
    assert!(draft.replace(3, REPRINT_A).is_err());
    assert!(draft.replace(0, TOKEN_CARD).is_err());
    assert!(draft.replace(40, REPRINT_A).is_err());
    assert_eq!(draft.cards(), validate_constructed_deck(&ids, 3).unwrap());
    assert_eq!(draft.replace(0, REPRINT_B).unwrap().card_id, REPRINT_A);
    ids[0] = REPRINT_B;
    assert!(draft.replace(3, REPRINT_A).is_err());
    assert!(draft.push(REPRINT_A).is_err());
    assert!(draft.remove(40).is_none());
    assert_eq!(draft.remove(0).unwrap().card_id, REPRINT_B);
    ids.remove(0);
    assert!(draft.clone().finish().is_err());
    draft.push(REPRINT_A).unwrap();
    ids.push(REPRINT_A);
    assert_eq!(draft.finish().unwrap(), validate_constructed_deck(&ids, 3).unwrap());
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
    let err = pool.reconfigure_slots(&[0, 1], &[(d2.clone(), 3, d2.clone(), 3), (bad, 3, d2.clone(), 3)], &[999, 888]);
    assert!(err.is_err());
    assert_eq!(pool.with_slot(0, |s| s.seed).unwrap(), Some(100));
    assert_eq!(pool.with_slot(1, |s| s.seed).unwrap(), Some(200));

    // Duplicate slot index -> rejected atomically.
    let dup =
        pool.reconfigure_slots(&[0, 0], &[(d2.clone(), 3, d2.clone(), 3), (d2.clone(), 3, d2.clone(), 3)], &[777, 666]);
    assert!(dup.is_err());
    assert_eq!(pool.with_slot(0, |s| s.seed).unwrap(), Some(100));

    // Out-of-range index after valid slot -> rejected atomically.
    let oor =
        pool.reconfigure_slots(&[0, 5], &[(d2.clone(), 3, d2.clone(), 3), (d2.clone(), 3, d2.clone(), 3)], &[777, 666]);
    assert!(oor.is_err());
    assert_eq!(pool.with_slot(0, |s| s.seed).unwrap(), Some(100));

    // Valid batch -> commits both slots.
    pool.reconfigure_slots(&[0, 1], &[(d2.clone(), 3, d2.clone(), 3), (d1.clone(), 3, d2, 3)], &[301, 302]).unwrap();
    assert_eq!(pool.with_slot(0, |s| s.seed).unwrap(), Some(301));
    assert_eq!(pool.with_slot(1, |s| s.seed).unwrap(), Some(302));
}
