//! Batch policy port for M1. Inputs contain only the acting player's
//! observation and, optionally, the corresponding legal action row.
//! The adapter receives ownership of buffers and may transfer them to a
//! device or a local evaluator without borrowing a game.
use super::*;
use crate::obs::{OBS_SIZE, OBS_V3_SIZE};
use crate::obs_v4::{encode_v4_prepared, OBS_V4_SIZE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyLayout {
    Compact,
    V3,
    V4,
}

impl PolicyLayout {
    pub const fn from_width(width: usize) -> Option<Self> {
        match width {
            OBS_SIZE => Some(Self::Compact),
            OBS_V3_SIZE => Some(Self::V3),
            OBS_V4_SIZE => Some(Self::V4),
            _ => None,
        }
    }

    pub const fn width(self) -> usize {
        match self {
            Self::Compact => OBS_SIZE,
            Self::V3 => OBS_V3_SIZE,
            Self::V4 => OBS_V4_SIZE,
        }
    }

    /// The caller has prepared the decision cache when using V4.
    pub(super) fn encode(self, env: &Env, dst: &mut [u8]) -> Result<(), String> {
        let who = env.decision_player();
        match self {
            Self::V4 => {
                let fallback;
                let unknown = if let Some(u) = &env.v4_unknown {
                    u
                } else {
                    fallback = Default::default();
                    &fallback
                };
                encode_v4_prepared(env, who, unknown, dst).map_err(|e| e.to_string())
            }
            Self::Compact | Self::V3 => EvalPosition::new(env, who).encode_policy(dst).map_err(|e| e.to_string()),
        }
    }
}

#[derive(Debug)]
pub struct PolicyBatch {
    pub layout: PolicyLayout,
    pub rows: usize,
    /// Row major, with layout.width() bytes per decision.
    pub observations: Vec<u8>,
    /// Row major with ACTION_SIZE bytes per decision, or empty on opt-out.
    pub masks: Vec<u8>,
}

#[derive(Debug)]
pub struct Predictions {
    /// One value per row, from the acting player's perspective. The
    /// original M1 scoring convention doubles this and clamps to [-1,1].
    pub values: Vec<f32>,
    /// One row of ACTION_SIZE raw logits per decision.
    pub logits: Vec<f32>,
}

/// Implementations only see encoded information. Calls are synchronous
/// per search. The caller owns the policy, including any batching queue.
pub trait RolloutPolicy: Sync {
    fn layout(&self) -> PolicyLayout;
    fn needs_masks(&self) -> bool {
        true
    }
    fn evaluate(&self, batch: PolicyBatch) -> Result<Predictions, String>;
}

pub(super) struct Policy<'a> {
    backend: &'a dyn RolloutPolicy,
    pub layout: PolicyLayout,
    pub masks: bool,
}

impl<'a> Policy<'a> {
    pub fn new(backend: &'a dyn RolloutPolicy) -> Self {
        Self { backend, layout: backend.layout(), masks: backend.needs_masks() }
    }

    pub fn predict<'b>(
        &self,
        observations: Vec<u8>,
        actions: impl ExactSizeIterator<Item = &'b [u16]>,
    ) -> Result<Predictions, String> {
        let rows = actions.len();
        if observations.len() != rows * self.layout.width() {
            return Err("inconsistent observation row count".into());
        }
        let mut masks = Vec::new();
        if self.masks {
            masks.resize(rows * ACTION_SIZE, 0);
            for (row, legal) in masks.as_chunks_mut::<ACTION_SIZE>().0.iter_mut().zip(actions) {
                for &a in legal {
                    row[a as usize] = 1;
                }
            }
        }
        let result = self.backend.evaluate(PolicyBatch { layout: self.layout, rows, observations, masks })?;
        if result.values.len() != rows || result.logits.len() != rows * ACTION_SIZE {
            return Err(format!(
                "M1 needs {rows} values and {} logits, received {} and {}",
                rows * ACTION_SIZE,
                result.values.len(),
                result.logits.len()
            ));
        }
        if !result.values.iter().chain(&result.logits).all(|x| x.is_finite()) {
            return Err("non-finite M1 value or logit".into());
        }
        Ok(result)
    }
}
