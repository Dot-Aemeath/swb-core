#![cfg(feature = "search")]

//! Pure Rust M1 policy tests. A deterministic evaluator has no access to
//! match objects, RNG, unrevealed hand identities or the actual deck order.
use rayon::ThreadPoolBuilder;
use serde_json::json;
use std::{collections::HashMap, sync::Mutex};
use swb_core::{
    bundle::load_bundle,
    env::{Env, ACTION_SIZE},
    obs::{encode, encode_v3},
    obs_v4::encode_v4,
    search::{determinize::Belief, live::build, rollout::*},
};

fn position() -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    build(
        &serde_json::from_value(json!({
            "turn":15,"first":0,
            "me":{"class_id":2,"hp":17,"pp":5,"max_pp":8,"turns_started":8,"evo":1,"super_evo":1,
                 "deck":[10001130,10001110,10002120],"hand":[10001110,10001130],
                 "board":[{"kind":"unit","card":90071110,"atk":1,"hp":1,"can_attack":false}]},
            "opp":{"class_id":2,"hp":17,"turns_started":7,"max_pp":7,"pp":7,"deck_count":12,"hand_hidden":2,
                  "board":[{"kind":"unit","card":10001130,"atk":4,"hp":4}]}
        }))
        .unwrap(),
    )
    .unwrap()
}

struct Probe {
    format: PolicyLayout,
    masks: bool,
    batches: Mutex<Vec<PolicyBatch>>,
}

impl Probe {
    fn new(format: PolicyLayout, masks: bool) -> Self {
        Self { format, masks, batches: Mutex::new(vec![]) }
    }
}

impl RolloutPolicy for Probe {
    fn layout(&self) -> PolicyLayout {
        self.format
    }
    fn needs_masks(&self) -> bool {
        self.masks
    }
    fn evaluate(&self, b: PolicyBatch) -> Result<Predictions, String> {
        assert_eq!(b.layout, self.format);
        assert_eq!(b.observations.len(), b.rows * b.layout.width());
        assert_eq!(b.masks.len(), if self.masks { b.rows * ACTION_SIZE } else { 0 });
        assert!(b.masks.as_chunks::<ACTION_SIZE>().0.iter().all(|row| row.contains(&1) && row.iter().all(|&x| x <= 1)));
        let mut logits = Vec::with_capacity(b.rows * ACTION_SIZE);
        let mut values = vec![];
        for row in b.observations.chunks_exact(b.layout.width()) {
            let key = row.iter().map(|&b| usize::from(b)).sum::<usize>();
            values.push((key % 31) as f32 / 32.0 - 0.5);
            logits.extend((0..ACTION_SIZE).map(|a| ((a * 29 + key) % 47) as f32 / 47.0));
        }
        self.batches.lock().unwrap().push(b);
        Ok(Predictions { logits, values })
    }
}

fn search(env: Env, policy: &dyn RolloutPolicy, threads: usize, steps: usize) -> Result<Vec<M1Result>, String> {
    let cfg = M1Cfg {
        worlds: 4,
        horizon: 3,
        max_steps: steps,
        lethal_budget: 15,
        stage1_worlds: 2,
        stage2_keep: 2,
        skip_prob: 1.0,
        top_k: 7,
        min_cand_prob: 0.0,
        ..Default::default()
    };
    let pool = ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
    let belief = Belief::Pool(HashMap::from([(2, vec![swb_core::bundle::bundle().card(10001110).unwrap(); 40])]));
    m1_search_batch(vec![(env, 70)], &belief, None, policy, &cfg, &pool)
}

#[test]
fn public_batch_rejects_full_information_before_handing_policy_any_row() {
    let pool = ThreadPoolBuilder::new().num_threads(1).build().unwrap();
    let probe = Probe::new(PolicyLayout::V4, true);
    for belief in [Belief::Cheat, Belief::Oracle] {
        let err = m1_search_batch(vec![(position(), 9)], &belief, None, &probe, &M1Cfg::default(), &pool).err().unwrap();
        assert!(err.contains("public belief"));
    }
    assert!(probe.batches.lock().unwrap().is_empty());
}

#[test]
fn first_policy_row_and_mask_match_each_public_layout() {
    for format in [PolicyLayout::Compact, PolicyLayout::V3, PolicyLayout::V4] {
        let mut e = position();
        let mask = e.action_mask().unwrap().map(u8::from);
        let mut obs = vec![0; format.width()];
        match format {
            PolicyLayout::Compact => encode(&e.core, 0, &mut obs).unwrap(),
            PolicyLayout::V3 => encode_v3(&e.core, 0, &mut obs).unwrap(),
            PolicyLayout::V4 => encode_v4(&mut e, 0, &mut obs).unwrap(),
        }
        let with_masks = Probe::new(format, true);
        let result = search(e.clone(), &with_masks, 1, 36).unwrap();
        assert!(!result[0].skipped && result[0].rollout_steps > 0);
        assert_eq!(mask[result[0].action as usize], 1);
        let all = with_masks.batches.lock().unwrap();
        assert!(all.len() > 1);
        assert_eq!(all[0].observations, obs);
        assert_eq!(all[0].masks, mask);
        let without_masks = Probe::new(format, false);
        assert_eq!(result, search(e, &without_masks, 4, 36).unwrap());
        let plain = without_masks.batches.lock().unwrap();
        assert_eq!(all.len(), plain.len());
        for (a, b) in all.iter().zip(&*plain) {
            assert_eq!(a.observations, b.observations);
        }
    }
}

#[test]
fn hidden_cards_and_thread_count_cannot_change_the_public_policy_stream() {
    let e = position();
    let mut alternative = e.clone();
    let card = swb_core::bundle::bundle().card(10002120).unwrap();
    for c in &mut alternative.core.pm(1).hand {
        c.definition = card;
    }
    for c in &mut alternative.core.pm(1).deck {
        c.card = card;
    }
    alternative.core.pm(0).deck.reverse();
    alternative.invalidate_decision();
    for limit in [0, 2, 36] {
        let a = Probe::new(PolicyLayout::V4, true);
        let b = Probe::new(PolicyLayout::V4, true);
        let control = search(e.clone(), &a, 1, limit).unwrap();
        let changed = search(alternative.clone(), &b, 4, limit).unwrap();
        assert_eq!(control, changed, "step limit {limit}");
        let left = a.batches.lock().unwrap();
        let right = b.batches.lock().unwrap();
        assert_eq!(left.len(), right.len());
        for (x, y) in left.iter().zip(&*right) {
            assert_eq!(x.masks, y.masks);
            assert_eq!(x.observations, y.observations);
        }
    }
}

#[test]
fn missing_rows_invalid_scores_or_failed_backend_never_produce_a_label() {
    struct Broken(usize);
    impl RolloutPolicy for Broken {
        fn layout(&self) -> PolicyLayout {
            PolicyLayout::V3
        }
        fn evaluate(&self, b: PolicyBatch) -> Result<Predictions, String> {
            let mut values = vec![0.0; b.rows];
            let mut logits = vec![0.0; b.rows * ACTION_SIZE];
            match self.0 {
                0 => {
                    values.pop();
                }
                1 => {
                    logits.pop();
                }
                2 => {
                    values[0] = f32::NAN;
                }
                3 => {
                    logits[0] = f32::INFINITY;
                }
                4 => return Err("offline evaluator failed".into()),
                // Root inference succeeds. Reject the later rollout.
                5 if b.rows > 1 => return Err("late failure".into()),
                _ => {}
            }
            Ok(Predictions { values, logits })
        }
    }
    for i in 0..=5 {
        let err = search(position(), &Broken(i), 2, 20).unwrap_err();
        if i == 5 {
            assert_eq!(err, "late failure");
        }
    }
    let mut wrong = position();
    wrong.core.end_turn().unwrap();
    assert_eq!(wrong.decision_player(), 1);
    let probe = Probe::new(PolicyLayout::Compact, true);
    assert!(search(wrong, &probe, 2, 20).unwrap_err().contains("seat 0"));
    assert!(probe.batches.lock().unwrap().is_empty());
}
