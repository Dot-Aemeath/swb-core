#![cfg(feature = "search")]
//! Fault injection at the Rust evaluator boundary, with no model or client.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use swb_core::bundle::load_bundle;
use swb_core::engine::Engine;
use swb_core::env::{Env, ACTION_SIZE};
use swb_core::search::{
    arena::{new_env, play, GameSpec, Side},
    datagen::generate,
    determinize::Belief,
    eval::Evaluator,
    plan::{legal, plan_many, PlanCfg, SearchIssue, Stats, NO_ACTION},
    teacher::{analyze, make_pool, TeacherCfg},
};
use swb_core::state::Phase;

fn game() -> GameSpec {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let d: serde_json::Value = serde_json::from_str(include_str!("../data/decks/fixtures.json")).unwrap();
    let deck = |i: usize| serde_json::from_value(d[i]["card_ids"].clone()).unwrap();
    let class = |i: usize| d[i]["class_id"].as_i64().unwrap();
    GameSpec { deck_a: deck(0), class_a: class(0), deck_b: deck(1), class_b: class(1), seed: 12, first: 0 }
}

fn decision() -> Env {
    let mut env = new_env(&game()).unwrap();
    for _ in 0..20 {
        let acts = legal(&mut env);
        if env.core.state.phase() != Phase::Mulligan && acts.len() > 1 {
            return env;
        }
        env.step(acts[0] as usize).unwrap();
    }
    panic!("expected a nontrivial root")
}

fn side(ev: Arc<dyn Evaluator + Send + Sync>) -> Side {
    Side {
        cfg: TeacherCfg {
            worlds: 1,
            reply: false,
            lethal_budget: 0,
            plan: PlanCfg { max_depth: 1, ..Default::default() },
            ..Default::default()
        },
        belief: Arc::new(Belief::Pool(Default::default())),
        ev,
    }
}

#[derive(Default)]
struct Missing(AtomicUsize);
impl Evaluator for Missing {
    fn win_value(&self) -> f32 {
        1.
    }
    fn eval_batch(&self, rows: &[(&Engine, i64)], _: &mut [f32]) {
        self.0.fetch_add(rows.len(), Ordering::Relaxed);
    }
}

#[test]
fn unwritten_values_cannot_generate_zero_labels_or_winners() {
    let ev = Arc::new(Missing::default());
    let s = side(ev.clone());
    let b = generate(&[game()], &[&s], 1, 166);
    assert!(ev.0.load(Ordering::Relaxed) > 0);
    assert!(b.is_empty() && b.obs.is_empty() && b.q_mask.is_empty() && b.q.is_empty());
    assert_eq!(b.results.len(), 1);
    assert_eq!(b.results[0].0, -1);
    assert!(b.results[0].3.as_deref().unwrap().contains("MissingOrNonFiniteValue"));
    let r = play(&game(), [&s, &s]);
    assert_eq!(r.winner, None);
    assert_eq!(r.error, b.results[0].3);
}

#[test]
fn one_bad_leaf_after_good_batches_invalidates_the_whole_game() {
    struct Late(AtomicUsize);
    impl Evaluator for Late {
        fn win_value(&self) -> f32 {
            1.
        }
        fn eval_batch(&self, _: &[(&Engine, i64)], out: &mut [f32]) {
            out.fill(0.);
        }
        fn eval_leaves(&self, items: &[(&Engine, i64)], out: &mut [f32]) {
            self.eval_batch(items, out);
            if self.0.fetch_add(1, Ordering::Relaxed) == 5 {
                *out.last_mut().unwrap() = f32::INFINITY;
            }
        }
    }
    let ev = Arc::new(Late(AtomicUsize::new(0)));
    let s = side(ev.clone());
    let b = generate(&[game(), game()], &[&s], 1, 166);
    assert_eq!(b.results.len(), 2);
    assert!(b.results[0].3.as_deref().unwrap().contains("MissingOrNonFiniteValue"));
    assert!(b.results[1].3.is_none());
    assert!(!b.is_empty() && b.game.iter().all(|&g| g == 1));
    assert!(b.q_mask.contains(&1));
}

#[derive(Clone, Copy)]
enum Mock {
    Short,
    Long,
    Logit,
    BadWin,
    Huge,
    Stop,
    Healthy,
}
impl Mock {
    fn logits(&self, n: usize) -> Vec<f32> {
        let mut row = vec![0.; n * ACTION_SIZE];
        match self {
            Self::Short => {
                row.pop();
            }
            Self::Long => row.push(0.),
            Self::Logit => *row.last_mut().unwrap() = f32::NAN,
            _ => {}
        }
        row
    }
}
impl Evaluator for Mock {
    fn cancelled(&self) -> bool {
        matches!(self, Self::Stop)
    }
    fn win_value(&self) -> f32 {
        if matches!(self, Self::BadWin) {
            -1.
        } else {
            1.
        }
    }
    fn eval_batch(&self, _: &[(&Engine, i64)], out: &mut [f32]) {
        out.fill(if matches!(self, Self::Huge) { f32::MAX } else { 0.125 });
    }
    fn policy(&self, _: &Engine, _: i64) -> Option<Vec<f32>> {
        Some(self.logits(1))
    }
    fn policy_batch(&self, rows: &[(&Engine, i64)]) -> Option<Vec<f32>> {
        Some(self.logits(rows.len()))
    }
}

#[test]
fn both_policy_paths_and_aggregate_scores_are_checked_before_ranking() {
    use SearchIssue::*;
    let mut root = decision();
    let mut s = side(Arc::new(Mock::Healthy));
    s.cfg.worlds = 2;
    s.cfg.pool = make_pool(2);
    for (root_k, step_k) in [(1, 0), (0, 1)] {
        s.cfg.prior_k = root_k;
        s.cfg.plan.step_prior_k = step_k;
        for (ev, issue) in [
            (Mock::Short, InvalidPolicyLength),
            (Mock::Long, InvalidPolicyLength),
            (Mock::Logit, NonFiniteLogit),
            (Mock::BadWin, InvalidWinValue),
            (Mock::Stop, Cancelled),
            (Mock::Huge, NonFiniteScore),
        ] {
            let a = analyze(&mut root, &s.cfg, &s.belief, &ev, 42);
            assert_eq!(a.error().map(|e| e.issue), Some(issue));
            assert_eq!(a.stats.errors, 1);
            assert_eq!(a.action, NO_ACTION);
            assert!(!a.trivial && a.q.is_empty() && a.line.is_empty());
        }
        let ok = analyze(&mut root, &s.cfg, &s.belief, s.ev.as_ref(), 42);
        assert!(ok.error().is_none() && !ok.q.is_empty() && legal(&mut root).contains(&ok.action));
    }
}

#[test]
fn failed_batch_preserves_world_indices_without_partial_scores() {
    let e = decision();
    let roots = [(&e, e.decision_player()); 2];
    let mut stats = Stats::default();
    let cfg = PlanCfg { max_depth: 1, ..Default::default() };
    let groups = plan_many(&roots, &Missing::default(), &cfg, None, &Default::default(), &mut stats);
    assert_eq!(stats.first_error.unwrap().issue, SearchIssue::MissingOrNonFiniteValue);
    assert_eq!(groups.len(), 2);
    assert!(groups.iter().all(Vec::is_empty));
}

#[test]
fn teacher_index_must_be_representable_by_the_sample_schema() {
    let s = side(Arc::new(Mock::Healthy));
    for teachers in [vec![], vec![&s; 257]] {
        let b = generate(&[game(), game()], &teachers, 2, 7);
        assert!(b.is_empty());
        assert_eq!(b.results.len(), 2);
        assert!(b.results.iter().all(|r| r.3.as_deref() == Some("expected 1..=256 teachers")));
    }
}
