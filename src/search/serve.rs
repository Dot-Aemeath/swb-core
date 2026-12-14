//! Batched value and policy evaluation, independent of the host language.
use super::eval::{EvalPosition, Evaluator, Heuristic, Weights};
use super::rollout::RolloutPolicy;
use crate::engine::Engine;
use crate::env::{Env, ACTION_SIZE};
use std::sync::Arc;

pub(crate) trait PredictionServer: RolloutPolicy + Send {
    fn has_policy(&self) -> bool;
    fn failed(&self) -> bool;
    fn submit(&self, obs: Vec<u8>, masks: Vec<u8>, n: usize) -> Option<(Vec<f32>, Vec<f32>)>;
    fn encoding_failed(&self, reason: String);
    fn position_masks(&self, items: &[EvalPosition<'_>]) -> Option<Vec<u8>> {
        if !self.needs_masks() {
            return Some(vec![]);
        }
        let mut masks = Vec::with_capacity(items.len() * ACTION_SIZE);
        for p in items {
            let mask = Env::decision_mask(p.engine, p.page).map_err(|e| self.encoding_failed(e.to_string())).ok()?;
            masks.extend(mask.map(u8::from));
        }
        Some(masks)
    }
}
/// Network evaluator: completed leaves are `alpha * net + (1 - alpha) * heuristic`;
/// when `neural_beam` is true, intermediate beam levels also use the network value head
/// instead of the heuristic.
pub(crate) struct NetEval {
    pub server: Arc<dyn PredictionServer>,
    pub heur: Heuristic,
    pub alpha: f32,
    pub win: f32,
    pub neural_beam: bool,
}

impl NetEval {
    pub fn new(server: Arc<dyn PredictionServer>, alpha: f32, win: f32, w: Weights) -> NetEval {
        NetEval { server, heur: Heuristic { w }, alpha: alpha.clamp(0.0, 1.0), win, neural_beam: false }
    }
    pub fn with_neural_beam(mut self, enabled: bool) -> NetEval {
        self.neural_beam = enabled;
        self
    }
}

fn first_pages<'a>(items: &[(&'a Engine, i64)]) -> Vec<EvalPosition<'a>> {
    items.iter().map(|&(engine, perspective)| EvalPosition::first_page(engine, perspective)).collect()
}

impl Evaluator for NetEval {
    fn cancelled(&self) -> bool {
        self.server.failed()
    }
    fn eval_batch(&self, items: &[(&Engine, i64)], out: &mut [f32]) {
        if self.neural_beam {
            self.eval_leaves(items, out);
        } else {
            self.heur.eval_batch(items, out);
        }
    }
    fn eval_leaves(&self, items: &[(&Engine, i64)], out: &mut [f32]) {
        self.eval_positions(&first_pages(items), out, true);
    }
    fn eval_positions(&self, items: &[EvalPosition<'_>], out: &mut [f32], leaves: bool) {
        if !leaves && !self.neural_beam {
            return self.heur.eval_positions(items, out, false);
        }
        let n = items.len();
        if n == 0 {
            return;
        }
        let osz = self.server.layout().width();
        let mut buf = vec![0u8; n * osz];
        let mut flips = Vec::with_capacity(n);
        for (p, dst) in items.iter().zip(buf.chunks_exact_mut(osz)) {
            match p.encode_value(dst) {
                Ok(flip) => flips.push(flip),
                Err(e) => {
                    self.server.encoding_failed(e.to_string());
                    out.fill(f32::NAN);
                    return;
                }
            }
        }
        let mut heur = vec![0f32; n];
        if self.alpha < 1.0 {
            self.heur.eval_positions(items, &mut heur, leaves);
        }
        let Some(masks) = self.server.position_masks(items) else {
            out.fill(f32::NAN);
            return;
        };
        let Some((vals, _)) = self.server.submit(buf, masks, n) else { return };
        for j in 0..n {
            let v = if flips[j] { -vals[j] } else { vals[j] };
            out[j] = self.alpha * v + (1.0 - self.alpha) * heur[j];
        }
    }
    fn win_value(&self) -> f32 {
        self.win
    }
    fn policy(&self, e: &Engine, view: i64) -> Option<Vec<f32>> {
        self.policy_position(EvalPosition::first_page(e, view))
    }
    fn policy_batch(&self, items: &[(&Engine, i64)]) -> Option<Vec<f32>> {
        self.policy_positions(&first_pages(items))
    }
    fn policy_position(&self, p: EvalPosition<'_>) -> Option<Vec<f32>> {
        self.policy_positions(&[p])
    }
    fn policy_positions(&self, items: &[EvalPosition<'_>]) -> Option<Vec<f32>> {
        if !self.server.has_policy() {
            return None;
        }
        let n = items.len();
        if n == 0 {
            return Some(vec![]);
        }
        let osz = self.server.layout().width();
        let mut buf = vec![0u8; n * osz];
        for (p, dst) in items.iter().zip(buf.chunks_exact_mut(osz)) {
            if let Err(e) = p.encode_policy(dst) {
                self.server.encoding_failed(e.to_string());
                return None;
            }
        }
        let (_, lg) = self.server.submit(buf, self.server.position_masks(items)?, n)?;
        Some(lg)
    }
}
