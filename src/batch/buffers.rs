//! Caller-owned, non-overlapping columns. No worker can outlive a batch.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObsFormat {
    V2 = 2,
    V3 = 3,
    V4 = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OracleFormat {
    None = 0,
    V3 = 3,
    V4 = 4,
}

/// Explicit wire formats. Strides follow the version, never the byte count.
#[derive(Clone, Copy)]
pub struct Layout<'a> {
    pub obs_format: ObsFormat,
    pub oracle_format: OracleFormat,
    pub v4_unknown: Option<&'a ObsV4Unknown>,
    pub format_id: u8,
    pub anti_loop: bool,
}

impl Layout<'_> {
    pub const V2: Self = Self {
        obs_format: ObsFormat::V2,
        oracle_format: OracleFormat::None,
        v4_unknown: None,
        format_id: 0,
        anti_loop: false,
    };
    pub const V3: Self = Self { obs_format: ObsFormat::V3, oracle_format: OracleFormat::V3, anti_loop: true, ..Self::V2 };
    pub const V4: Self = Self { obs_format: ObsFormat::V4, oracle_format: OracleFormat::V4, ..Self::V3 };

    fn widths(self) -> (usize, usize) {
        let obs = match self.obs_format {
            ObsFormat::V2 => OBS_SIZE,
            ObsFormat::V3 => OBS_V3_SIZE,
            ObsFormat::V4 => OBS_V4_SIZE,
        };
        let oracle = match self.oracle_format {
            OracleFormat::None => 0,
            OracleFormat::V3 => ORACLE_OBS_SIZE,
            OracleFormat::V4 => ORACLE_V4_SIZE,
        };
        (obs, oracle)
    }

    fn validate(self) -> Result<(), String> {
        match (self.obs_format, self.oracle_format) {
            (_, OracleFormat::None) | (ObsFormat::V3, OracleFormat::V3) | (ObsFormat::V4, OracleFormat::V4) => {}
            (of, orf) => return Err(format!("incompatible obs_format {of:?} and oracle_format {orf:?}")),
        }
        if self.obs_format != ObsFormat::V4 && self.v4_unknown.is_some() {
            return Err(format!("v4_unknown is only valid for ObsFormat::V4, got {:?}", self.obs_format));
        }
        Ok(())
    }
}

pub struct Bufs<'a> {
    pub layout: Layout<'a>,
    pub obs: &'a mut [u8],
    pub oracle: Option<&'a mut [u8]>,
    pub mask: &'a mut [u8],
    /// May be omitted for reset. Required when taking a step.
    pub players: Option<&'a mut [u8]>,
}

pub struct Step<'a> {
    pub actions: &'a [i64],
    pub reward: &'a mut [f32],
    pub done: &'a mut [u8],
}

fn check(name: &str, got: usize, rows: usize, stride: usize) -> Result<(), String> {
    let want = rows.checked_mul(stride).ok_or_else(|| format!("{name} length overflow"))?;
    if got != want {
        return Err(format!("{name} has length {got}, expected {want}"));
    }
    Ok(())
}

impl Bufs<'_> {
    pub fn validate(&self, rows: usize) -> Result<(), String> {
        self.layout.validate()?;
        let (ow, rw) = self.layout.widths();
        let name = match self.layout.obs_format {
            ObsFormat::V2 => "obs",
            ObsFormat::V3 => "obs_v3",
            ObsFormat::V4 => "obs_v4",
        };
        check(name, self.obs.len(), rows, ow)?;
        match &self.oracle {
            Some(buf) if rw != 0 => check(
                if self.layout.oracle_format == OracleFormat::V4 { "oracle_v4" } else { "oracle" },
                buf.len(),
                rows,
                rw,
            )?,
            None if rw == 0 => {}
            _ => return Err("oracle buffer does not match oracle_format".into()),
        }
        check("mask", self.mask.len(), rows, ACTION_SIZE)?;
        if let Some(dp) = &self.players {
            check("decision_player", dp.len(), rows, 1)?;
        }
        Ok(())
    }

    pub(super) fn split(self, n: usize) -> (Self, Self) {
        let layout = self.layout;
        let (ow, rw) = layout.widths();
        let (obs, more_obs) = self.obs.split_at_mut(n * ow);
        let (mask, more_mask) = self.mask.split_at_mut(n * ACTION_SIZE);
        let (oracle, more_oracle) = self.oracle.map(|v| v.split_at_mut(n * rw)).unzip();
        let (players, more_players) = self.players.map(|v| v.split_at_mut(n)).unzip();
        (
            Self { layout, obs, oracle, mask, players },
            Self { layout, obs: more_obs, oracle: more_oracle, mask: more_mask, players: more_players },
        )
    }

    pub(super) fn write(self, slots: &mut [Slot], mut updates: Option<Step<'_>>, stride: u64) {
        let (ow, rw) = self.layout.widths();
        let mut oracle = self.oracle.map(|v| v.chunks_exact_mut(rw));
        let mut players = self.players;
        for (i, ((s, obs), mask)) in
            slots.iter_mut().zip(self.obs.chunks_exact_mut(ow)).zip(self.mask.as_chunks_mut::<ACTION_SIZE>().0).enumerate()
        {
            let mut or = oracle.as_mut().and_then(Iterator::next);
            s.last_truncated = false;
            s.terminal_turn = None;
            // The lock belongs to the dispatcher, so unwind protection
            // has to be local to each row (also on Rayon workers).
            let result = crate::engine::guard(|| -> Result<u8, EngineError> {
                if let Some(step) = &mut updates {
                    if s.needs_reset {
                        return Err(EngineError::Internal("Batch row requires reset".into()));
                    }
                    s.advance(step.actions[i], &mut step.reward[i], &mut step.done[i], self.layout.anti_loop, stride)?;
                } else {
                    s.clear_turn_mem();
                    s.env.reset(s.seed)?;
                    s.error = 0;
                    s.needs_reset = false;
                }
                write_obs_mask(s, &self.layout, obs, or.as_deref_mut(), mask)?;
                Ok(s.env.decision_player() as u8)
            })
            .and_then(|r| r);
            let player = match result {
                Ok(dp) => dp,
                Err(_) => {
                    // Never publish partially encoded observations or
                    // associate a reward with an unusable successor.
                    s.needs_reset = true;
                    s.error = 3;
                    s.last_truncated = false;
                    s.terminal_turn = None;
                    s.clear_turn_mem();
                    obs.fill(0);
                    mask.fill(0);
                    if let Some(buf) = or {
                        buf.fill(0);
                    }
                    if let Some(step) = &mut updates {
                        step.reward[i] = 0.0;
                        step.done[i] = 1;
                    }
                    0
                }
            };
            if let Some(dp) = &mut players {
                dp[i] = player;
            }
        }
    }
}

impl Step<'_> {
    pub(super) fn validate(&self, rows: usize) -> Result<(), String> {
        check("actions", self.actions.len(), rows, 1)?;
        check("reward", self.reward.len(), rows, 1)?;
        check("done", self.done.len(), rows, 1)
    }
    pub(super) fn split(self, n: usize) -> (Self, Self) {
        let (actions, more_actions) = self.actions.split_at(n);
        let (reward, more_reward) = self.reward.split_at_mut(n);
        let (done, more_done) = self.done.split_at_mut(n);
        (Self { actions, reward, done }, Self { actions: more_actions, reward: more_reward, done: more_done })
    }
}
