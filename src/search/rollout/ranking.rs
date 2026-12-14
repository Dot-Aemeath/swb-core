//! Sequential halving compares first actions. Every continuation of a
//! retained action receives the same samples on the remaining worlds.
use super::*;

pub(super) enum Decision {
    Complete(M1Result),
    Search(Contest),
}

struct Candidate {
    spec: CandSpec,
    sum: f32,
    samples: usize,
    promoted: bool,
}
impl Candidate {
    fn mean(&self) -> f32 {
        assert!(self.samples > 0, "each prefix requires a scored world");
        self.sum / self.samples as f32
    }
}

pub(super) struct Contest {
    root: Root,
    candidates: Vec<Candidate>,
    prior: f32,
}
impl Contest {
    pub(super) fn new(root: Root, specs: Vec<CandSpec>, prior: f32) -> Self {
        let candidates = specs.into_iter().map(|spec| Candidate { spec, sum: 0.0, samples: 0, promoted: true }).collect();
        Self { root, candidates, prior }
    }
    pub(super) fn record(&mut self, index: usize, value: f32) {
        let c = &mut self.candidates[index];
        c.sum += value;
        c.samples += 1;
    }
    fn initial_worlds(&self, cfg: &M1Cfg) -> usize {
        let n = self.root.worlds.len();
        if cfg.stage1_worlds > 0
            && cfg.stage1_worlds < n
            && cfg.stage2_keep > 0
            && self.candidates.iter().map(|c| c.spec.root_action).collect::<HashSet<_>>().len() > cfg.stage2_keep
        {
            cfg.stage1_worlds
        } else {
            n
        }
    }

    fn promote(&mut self, cfg: &M1Cfg) -> bool {
        let mut ranked: Vec<_> =
            self.candidates.iter().map(|c| (c.spec.root_action, c.spec.score(c.mean(), self.prior))).collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let (top, score) = ranked[0];
        let second = ranked.get(1).map_or(-10.0, |r| r.1);
        if cfg.early_margin > 0.0 && score - second >= cfg.early_margin && self.root.paths.keys().all(|&a| a == top) {
            return false;
        }
        let mut seen = HashSet::new();
        let mut advancing = HashSet::new();
        for (action, value) in ranked {
            if !seen.insert(action) {
                continue;
            }
            let kept = advancing.len();
            if kept < cfg.stage2_keep
                || (kept == cfg.stage2_keep && score - value < cfg.close_margin)
                || self.root.paths.contains_key(&action)
            {
                advancing.insert(action);
            }
        }
        for c in &mut self.candidates {
            c.promoted = advancing.contains(&c.spec.root_action);
        }
        true
    }

    pub(super) fn append_stage(
        &mut self,
        second: bool,
        pi: usize,
        cfg: &M1Cfg,
        slots: &mut Vec<RolloutSlot>,
    ) -> Result<(), String> {
        let first = self.initial_worlds(cfg);
        let n = self.root.worlds.len();
        let range = if second {
            if first == n || !self.promote(cfg) {
                return Ok(());
            }
            first..n
        } else {
            0..first
        };
        let p = &mut self.root;
        for (ci, c) in self.candidates.iter().enumerate().filter(|(_, c)| c.promoted) {
            for wi in range.clone() {
                slots.push(stage::spawn_slot(pi, ci, wi, &c.spec, p)?);
            }
        }
        Ok(())
    }

    pub(super) fn finish(self, cfg: &M1Cfg, rollout_steps: u64, gpu_rows: u64) -> M1Result {
        // For a shared first action, keep its best-scoring continuation.
        let mut best_by_act_final: HashMap<u16, (f32, f32, f32)> = HashMap::new();
        let mut best_by_act_pruned: HashMap<u16, (f32, f32, f32)> = HashMap::new();
        for sample in &self.candidates {
            let c = &sample.spec;
            let q = sample.mean();
            let sc = c.score(q, self.prior);
            let map = if sample.promoted { &mut best_by_act_final } else { &mut best_by_act_pruned };
            map.entry(c.root_action)
                .and_modify(|cur| {
                    if sc > cur.1 {
                        *cur = (q, sc, c.log_pi);
                    }
                })
                .or_insert((q, sc, c.log_pi));
        }

        let mut finals: Vec<(u16, f32, f32, f32)> =
            best_by_act_final.iter().map(|(&a, &(q, sc, lp))| (a, q, sc, lp)).collect();
        let mut pruned: Vec<(u16, f32, f32, f32)> = best_by_act_pruned
            .into_iter()
            .filter(|(a, _)| !best_by_act_final.contains_key(a))
            .map(|(a, (q, sc, lp))| (a, q, sc, lp))
            .collect();

        for group in [&mut finals, &mut pruned] {
            group.sort_by(|x, y| y.2.partial_cmp(&x.2).unwrap_or(std::cmp::Ordering::Equal).then(x.0.cmp(&y.0)));
        }
        let best_a = finals[0].0;
        if !cfg.finalists_only {
            finals.extend(pruned);
        }
        M1Result {
            action: best_a,
            candidates: finals,
            lethal_worlds: self.root.support.iter().filter(|(a, _)| *a == best_a).map(|&(_, n)| n).max().unwrap_or(0),
            worlds: self.root.worlds.len(),
            skipped: false,
            rollout_steps,
            gpu_rows,
        }
    }
}
