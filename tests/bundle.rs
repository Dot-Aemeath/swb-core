#![cfg(feature = "environment")]

//! The rule bundle under `data/` is the engine's own source of truth: these
//! tests check it loads, agrees with the catalog and fixture decks, and that
//! random legal play over the trainable pool runs to completion deterministically.

use std::collections::HashSet;

use serde_json::Value;
use swb_core::bundle::load_bundle;
use swb_core::env::{self, Env, ACTION_SIZE};
use swb_core::fingerprint::Fp;
use swb_core::mt::Mt19937;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/data");

fn json(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(format!("{DATA}/{name}")).unwrap()).unwrap()
}

fn ids(v: &Value) -> Vec<i64> {
    v.as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect()
}

fn bundle() -> &'static swb_core::bundle::Bundle {
    load_bundle(&format!("{DATA}/bundle.json")).unwrap()
}

#[test]
fn rule_identity_matches_the_canonical_payload() {
    let mut doc = json("bundle.json");
    let payload = doc.as_object_mut().unwrap();
    for key in ["format", "upstream", "upstream_commit", "rules_sha256"] {
        payload.remove(key);
    }
    let bytes = serde_json::to_vec(payload).unwrap();
    assert_eq!(swb_core::obs_v4::sha256_hex(&bytes), bundle().rules_sha256);
}

#[test]
fn cached_bundle_does_not_masquerade_as_another_file() {
    let b = bundle();
    let alias = load_bundle(&format!("{DATA}/./bundle.json")).unwrap();
    assert!(std::ptr::eq(b, alias));
    assert!(load_bundle(&format!("{DATA}/catalog.json")).is_err());
    assert!(std::ptr::eq(b, bundle()));
}

#[test]
fn load_bundle_and_catalog() {
    let b = bundle();
    assert_eq!(b.cards.len(), 1064);
    assert_eq!(b.rules.len(), 1382);
    let catalog = json("catalog.json");
    let collectible: HashSet<i64> = ids(&catalog["collectible"]).into_iter().collect();
    let in_bundle: HashSet<i64> = b.cards.iter().filter(|c| c.is_collectible).map(|c| c.card_id).collect();
    assert_eq!(collectible, in_bundle, "catalog.collectible must list every collectible bundle card");
    let excluded: HashSet<i64> =
        catalog["exclusions"].as_array().unwrap().iter().map(|e| e["card_id"].as_i64().unwrap()).collect();
    let trainable: HashSet<i64> = ids(&catalog["trainable"]).into_iter().collect();
    assert_eq!(trainable, &collectible - &excluded);
    for deck in json("decks/fixtures.json").as_array().unwrap() {
        let cards = ids(&deck["card_ids"]);
        assert_eq!(cards.len(), 40, "{}", deck["name"]);
        env::deck_from_ids(&cards).unwrap();
    }
}

/// Plays one game with seeded random legal actions; returns (steps, final fingerprint).
fn play(a: &(i64, Vec<i64>), b: &(i64, Vec<i64>), seed: u64) -> Result<(usize, String), String> {
    let mut e = Env::new(env::deck_from_ids(&a.1)?, a.0, env::deck_from_ids(&b.1)?, b.0, seed);
    e.reset(seed).map_err(|x| format!("reset: {x}"))?;
    let mut policy = Mt19937::new(seed * 31 + 7);
    let mut steps = 0;
    while !(e.core.terminated() || e.truncated) {
        let m = e.action_mask().map_err(|x| format!("mask at {steps}: {x}"))?;
        let legal: Vec<usize> = (0..ACTION_SIZE).filter(|&i| m[i]).collect();
        if legal.is_empty() {
            return Err(format!("no legal action at step {steps}"));
        }
        let act = legal[policy.choice_index(legal.len())];
        e.step(act).map_err(|x| format!("step {steps} action {act}: {x}"))?;
        steps += 1;
    }
    Ok((steps, Fp { e: &e.core }.fingerprint().to_string()))
}

#[test]
fn random_play_over_trainable_pool() {
    let b = bundle();
    env::install_quiet_panic_hook();
    let trainable: HashSet<i64> = ids(&json("catalog.json")["trainable"]).into_iter().collect();
    let mut by_class: Vec<Vec<i64>> = vec![vec![]; 8];
    for c in &b.cards {
        if trainable.contains(&c.card_id) && (0..8).contains(&c.class_id) {
            by_class[c.class_id as usize].push(c.card_id);
        }
    }
    let mut rng = Mt19937::new(20261205);
    let deck = |rng: &mut Mt19937| {
        let class_id = 1 + rng.choice_index(7) as i64;
        let mut pool = by_class[class_id as usize].clone();
        pool.extend(&by_class[0]);
        pool.sort();
        let mut cards: Vec<i64> = vec![];
        while cards.len() < 40 {
            let c = pool[rng.choice_index(pool.len())];
            if cards.iter().filter(|&&x| x == c).count() < 3 {
                cards.push(c);
            }
        }
        (class_id, cards)
    };
    let games = 2000;
    let mut failures = vec![];
    let mut total = 0;
    for seed in 1..=games {
        let (a, bb) = (deck(&mut rng), deck(&mut rng));
        match play(&a, &bb, seed) {
            Ok((steps, fp)) => {
                total += steps;
                if seed % 50 == 0 {
                    assert_eq!(play(&a, &bb, seed).unwrap(), (steps, fp), "seed {seed} is not deterministic");
                }
            }
            Err(err) => failures.push(format!("seed {seed}: {err}")),
        }
    }
    eprintln!("{games} games, {total} steps, {} failures", failures.len());
    assert!(failures.is_empty(), "{failures:#?}");
}
