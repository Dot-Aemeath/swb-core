//! PIMC teacher over determinized worlds, built on turn-macro planning.
//!
//! Per decision, for each of `worlds` determinizations (in parallel):
//! 1. budgeted lethal search (`find_lethal`),
//! 2. beam plan of the rest of the decider's turn -> leaves per first action;
//! 3. opponent reply: for the best leaf of each promising first action, the
//!    opponent plans their whole next turn in the same world (with their
//!    sampled hand and deck) and the result is scored for the decider.
//!
//! The first action with the best mean value across worlds is played; the
//! teacher re-plans at every decision, so information revealed mid-turn is
//! used immediately.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rayon::prelude::*;
use std::time::Instant;

use crate::env::*;
use crate::state::Phase;

use super::continuations::winning_paths;
use super::determinize::{determinize, Belief};
use super::eval::{terminal_value, EvalPosition, Evaluator};
use super::plan::{
    find_lethal, legal, lethal_support, score_pairs_with, try_legal, try_plan_many, validate_policy, win_value, Leaf,
    PlanCfg, SearchFailure, SearchIssue, Stats, NO_ACTION,
};
use super::rng::Rng;

#[derive(Clone, Debug)]
pub struct TeacherCfg {
    pub worlds: usize,
    pub plan: PlanCfg,
    pub reply: bool,
    pub reply_plan: PlanCfg,
    /// First actions (ranked by own-turn value) that get an opponent reply.
    pub reply_firsts: usize,
    /// Leaves per first action that get a reply (best own-turn values first).
    pub reply_per_first: usize,
    /// Upper bound on opponent-reply searches per world.
    pub reply_cap: usize,
    pub lethal_budget: usize,
    pub threads: usize,
    pub mulligan_keep_cost: i64,
    /// Cards whose rules could add face damage (lethal-search pruning);
    /// `None` disables pruning.
    pub burst: Option<Arc<HashSet<i64>>>,
    /// Resident worker pool (`threads` > 1); `None` runs on the caller.
    pub pool: Option<Arc<rayon::ThreadPool>>,
    /// Replay the chosen line while the game stays deterministic.
    pub reuse_lines: bool,
    /// Root policy prior: expand only the `prior_k` most likely first actions
    /// under `Evaluator::policy` (plus END_TURN); 0 expands everything.
    pub prior_k: usize,
    /// Weight of the opponent-reply value against the own-turn leaf value
    /// (1.0 = trust the opponent's best reply fully, the original).
    pub reply_weight: f32,
}

impl Default for TeacherCfg {
    fn default() -> Self {
        TeacherCfg {
            worlds: 6,
            plan: PlanCfg::default(),
            reply: true,
            reply_plan: PlanCfg {
                beam: 6,
                per_root: 1,
                max_depth: 30,
                node_cap: 4_000,
                root_only: None,
                leaf_top: 0,
                leaf_by_first: false,
                step_prior_k: 0,
            },
            reply_firsts: 6,
            reply_per_first: 3,
            reply_cap: 14,
            lethal_budget: 3_000,
            threads: 1,
            mulligan_keep_cost: 3,
            burst: None,
            pool: None,
            reuse_lines: true,
            prior_k: 0,
            reply_weight: 1.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Analysis {
    pub action: u16,
    /// Mean value per evaluated legal first action (decider's perspective).
    /// Empty if the planner found no score, e.g. at a zero-depth choice.
    pub q: Vec<(u16, f32)>,
    pub lethal_worlds: usize,
    pub worlds: usize,
    pub stats: Stats,
    pub micros: u64,
    pub trivial: bool,
    /// Own-turn action sequence for the chosen action (first element), from
    /// the world that valued it most; callers may replay its tail while the
    /// game stays deterministic.
    pub line: Vec<u16>,
    /// Every world has a proven lethal for the chosen line.
    pub all_lethal: bool,
}

impl Analysis {
    /// Invalid decisions carry no usable action, line or value.
    pub fn error(&self) -> Option<SearchFailure> {
        self.stats.first_error
    }
    fn abort(mut self, cause: SearchFailure) -> Self {
        if self.error().is_none() {
            self.stats.record(cause);
        }
        Self { action: NO_ACTION, stats: self.stats, ..Self::default() }
    }
}

/// Reuse a proven prefix only after the actual move reached its predicted
/// public state. The match RNG is private, including how far it advanced.
#[derive(Default, Clone)]
pub struct LineCache {
    expected: Option<(u64, u16)>,
    line: std::collections::VecDeque<(u64, u16)>,
    pub reused: u64,
}

impl LineCache {
    pub fn invalidate(&mut self) {
        self.expected = None;
        self.line.clear();
    }

    pub fn take(&mut self, env: &mut Env) -> Option<u16> {
        let (key, next) = self.line.pop_front()?;
        if self.expected != env.previous_decision
            || super::hash::public_key(env, env.decision_player()) != key
            || !legal(env).contains(&next)
        {
            self.invalidate();
            return None;
        }
        self.expected = Some((env.decision_id(), next));
        self.reused += 1;
        Some(next)
    }

    /// Predict the next public positions in a fresh class-only sample. This
    /// sample is just a guard, never a source of actions or values. Stop
    /// before a draw, change to the opponent's hand size or random outcome.
    pub fn store(&mut self, env: &Env, line: &[u16], action: u16) {
        self.invalidate();
        if line.len() < 2 || line[0] != action {
            return;
        }
        let me = env.decision_player();
        let mut rng = Rng::new(super::hash::public_key(env, me));
        // No valid public reconstruction means this line is not cacheable.
        let Ok(mut preview) = determinize(env, me, &Belief::Pool(HashMap::new()), &mut rng) else { return };
        let initial = |e: &Env| {
            (
                e.core.turn(),
                e.core.state.active_player(),
                e.decision_player(),
                e.core.rng.digest(),
                e.core.p(me).deck.len(),
                e.core.p(1 - me).hand.len(),
            )
        };
        let snapshot = initial(&preview);
        for pair in line.windows(2) {
            if preview.step(pair[0] as usize).is_err() || super::plan::done(&preview, me) || initial(&preview) != snapshot {
                break;
            }
            self.line.push_back((super::hash::public_key(&preview, me), pair[1]));
        }
        if !self.line.is_empty() {
            self.expected = Some((env.decision_id(), action));
        }
    }
}

/// The longest prefix of the chosen action's per-world lines on which at
/// least two thirds of the worlds agree. Following a single world's line
/// tailors later moves to that world's (sampled) opponent hand; the
/// consensus prefix only contains moves that are good across worlds.
fn consensus_line(results: &[WorldResult], action: u16) -> Vec<u16> {
    let lines: Vec<&Vec<u16>> = results.iter().filter_map(|r| r.lines.get(&action)).collect();
    let mut prefix = vec![action];
    if lines.is_empty() {
        return prefix;
    }
    let need = (2 * results.len()).div_ceil(3);
    loop {
        let k = prefix.len();
        let mut counts: HashMap<u16, usize> = HashMap::new();
        for l in &lines {
            if l.len() > k && l[..k] == prefix[..] {
                *counts.entry(l[k]).or_default() += 1;
            }
        }
        match counts.into_iter().max_by_key(|&(a, n)| (n, std::cmp::Reverse(a))) {
            Some((a, n)) if n >= need => prefix.push(a),
            _ => break,
        }
    }
    prefix
}

pub fn make_pool(threads: usize) -> Option<Arc<rayon::ThreadPool>> {
    if threads <= 1 {
        return None;
    }
    rayon::ThreadPoolBuilder::new().num_threads(threads).build().ok().map(Arc::new)
}

fn mulligan_action(env: &mut Env, keep_cost: i64, acts: &[u16]) -> u16 {
    let dp = env.decision_player();
    let hand = &env.core.p(dp).hand;
    let n = env.core.cfg.starting_hand.min(hand.len());
    let mut mask = 0usize;
    for (i, c) in hand.iter().take(n).enumerate() {
        if c.definition.cost > keep_cost {
            mask |= 1 << i;
        }
    }
    let a = (CHOICE_OFFSET + mask) as u16;
    if acts.contains(&a) {
        a
    } else {
        acts[0]
    }
}

struct WorldResult {
    q: HashMap<u16, f32>,
    lethal: bool,
    /// Best own-turn line per first action.
    lines: HashMap<u16, Vec<u16>>,
}

fn par_map<T: Sync, R: Send>(items: &[T], pool: Option<&rayon::ThreadPool>, f: impl Fn(&T) -> R + Sync + Send) -> Vec<R> {
    match pool {
        Some(pool) if items.len() > 1 => pool.install(|| items.par_iter().map(&f).collect()),
        _ => items.iter().map(&f).collect(),
    }
}

/// DFS and the beam may both find wins. Restrict the witnesses *before*
/// ranking leaves and searching replies, so a single first action cannot
/// combine mutually exclusive follow-ups with a perfect mean score.
fn reconcile_wins(
    worlds: &[Env],
    me: i64,
    wins: &[(&[u16], usize)],
    leaves: &mut [Vec<Leaf>],
    ev: &dyn Evaluator,
    stats: &mut Stats,
) -> Result<(), SearchFailure> {
    let mut proposals: Vec<&[u16]> = wins.iter().map(|&(seq, _)| seq).collect();
    for group in leaves.iter() {
        let mut found = HashSet::new();
        for l in group {
            if l.env.core.state.winner() == Some(me) && found.insert(l.first) {
                proposals.push(&l.seq);
            }
        }
    }
    let paths = winning_paths(worlds, me, proposals);
    let mut extra = Vec::new();
    for (a, routes) in paths {
        for (i, path) in routes.into_iter().enumerate() {
            let group = &mut leaves[i];
            group.retain(|l| l.first != a || l.seq.starts_with(&path));
            if group.iter().any(|l| l.first == a) {
                continue;
            }
            // Beam or policy pruning may have dropped the common prefix.
            // Score the result of actually following it in this world.
            let mut env = worlds[i].clone();
            if path.iter().all(|&step| env.step(step as usize).is_ok()) {
                extra.push((i, Leaf { env, first: a, seq: path, value: 0.0 }));
            }
        }
    }
    if !extra.is_empty() {
        let nodes: Vec<_> = extra.iter().map(|(_, l)| (&l.env, me)).collect();
        let mut values = vec![];
        score_pairs_with(&nodes, ev, &mut values, stats, true)?;
        for ((i, mut leaf), value) in extra.into_iter().zip(values) {
            leaf.value = value;
            leaves[i].push(leaf);
        }
    }
    Ok(())
}

/// All worlds advance together: one lockstep beam search over every world,
/// then one lockstep batch of opponent-reply searches over every candidate
/// leaf of every world. Each beam level is a single evaluator call.
fn worlds_values(
    root: &Env,
    cfg: &TeacherCfg,
    belief: &Belief,
    ev: &dyn Evaluator,
    seeds: &[u64],
    forbidden: &HashSet<u64>,
    stats: &mut Stats,
) -> Result<(Vec<WorldResult>, bool), SearchFailure> {
    let win = win_value(root, ev)?;
    let me = root.decision_player();
    let worlds = seeds
        .iter()
        .map(|&s| determinize(root, me, belief, &mut Rng::new(s)))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| SearchFailure::at(root, SearchIssue::InvalidWorld))?;
    let pool = cfg.pool.as_deref();
    let burst = cfg.burst.as_deref();
    let lethal: Vec<(Option<Vec<u16>>, Stats)> = par_map(&worlds, pool, |w| {
        let mut st = Stats::default();
        (find_lethal(w, me, cfg.lethal_budget, burst, &mut st), st)
    });
    for (_, st) in &lethal {
        stats.add(st);
    }
    if let Some(e) = stats.first_error {
        return Err(e);
    }
    let lethal: Vec<_> = lethal.into_iter().map(|(line, _)| line).collect();
    let support = lethal_support(&worlds, me, &lethal);
    if let Some(&(seq, _)) = support.iter().find(|(_, n)| *n == worlds.len()) {
        let out = worlds
            .iter()
            .map(|_| WorldResult {
                q: HashMap::from([(seq[0], win)]),
                lethal: true,
                lines: HashMap::from([(seq[0], seq.to_vec())]),
            })
            .collect();
        return Ok((out, true));
    }
    let roots: Vec<(&Env, i64)> = worlds.iter().map(|w| (w, me)).collect();
    let mut leaves = try_plan_many(&roots, ev, &cfg.plan, pool, forbidden, stats)?;
    if !forbidden.is_empty() && !leaves.is_empty() && leaves.iter().all(|l| l.is_empty()) {
        leaves = try_plan_many(&roots, ev, &cfg.plan, pool, &HashSet::new(), stats)?;
    }
    reconcile_wins(&worlds, me, &support, &mut leaves, ev, stats)?;
    struct Ranked {
        by_first: HashMap<u16, Vec<usize>>,
        ranked: Vec<(u16, f32)>,
    }
    let mut ranks = vec![];
    // Reply candidates: (world, first action, leaf index).
    let mut cands: Vec<(usize, u16, usize)> = vec![];
    for (w, ls) in leaves.iter().enumerate() {
        let mut by_first: HashMap<u16, Vec<usize>> = HashMap::new();
        for (i, l) in ls.iter().enumerate() {
            by_first.entry(l.first).or_default().push(i);
        }
        for v in by_first.values_mut() {
            v.sort_by(|&a, &b| ls[b].value.partial_cmp(&ls[a].value).unwrap_or(std::cmp::Ordering::Equal));
        }
        let mut ranked: Vec<(u16, f32)> = by_first.iter().map(|(&a, v)| (a, ls[v[0]].value)).collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
        if cfg.reply {
            let mut budget = cfg.reply_cap;
            // Round-robin over first actions so every promising one gets replies.
            'outer: for round in 0..cfg.reply_per_first {
                for &(a, _) in ranked.iter().take(cfg.reply_firsts) {
                    if budget == 0 {
                        break 'outer;
                    }
                    if let Some(&i) = by_first[&a].get(round) {
                        budget -= 1;
                        cands.push((w, a, i));
                    }
                }
            }
        }
        ranks.push(Ranked { by_first, ranked });
    }
    let opp = 1 - me;
    // Leaves that need an opponent search (non-terminal, opponent to act).
    let needs: Vec<usize> = (0..cands.len())
        .filter(|&k| {
            let (w, _, i) = cands[k];
            let e = &leaves[w][i].env;
            !e.core.terminated() && !e.truncated && e.decision_player() == opp
        })
        .collect();
    let reply_roots: Vec<(&Env, i64)> = needs.iter().map(|&k| (&leaves[cands[k].0][cands[k].2].env, opp)).collect();
    let replies = if reply_roots.is_empty() {
        vec![]
    } else {
        try_plan_many(&reply_roots, ev, &cfg.reply_plan, pool, &HashSet::new(), stats)?
    };
    let mut reply_of: HashMap<usize, f32> = HashMap::new();
    for (j, &k) in needs.iter().enumerate() {
        // The opponent maximizes its own value; zero-sum for the decider.
        if let Some(best) =
            replies[j].iter().map(|r| r.value).fold(None, |m: Option<f32>, x| Some(m.map_or(x, |m| m.max(x))))
        {
            reply_of.insert(k, -best);
        }
    }
    let mut out = vec![];
    for (w, r) in ranks.iter().enumerate() {
        let ls = &leaves[w];
        let mut lines: HashMap<u16, Vec<u16>> = r.by_first.iter().map(|(&a, v)| (a, ls[v[0]].seq.clone())).collect();
        let mut q: HashMap<u16, f32> = r.ranked.iter().cloned().collect();
        if cfg.reply {
            let mut drops = vec![];
            let mut replied: HashMap<u16, f32> = HashMap::new();
            for (k, &(cw, a, i)) in cands.iter().enumerate() {
                if cw != w {
                    continue;
                }
                let leaf = &ls[i];
                let rv = terminal_value(&leaf.env.core, me, win).unwrap_or_else(|| {
                    let r = *reply_of.get(&k).unwrap_or(&leaf.value);
                    cfg.reply_weight * r + (1.0 - cfg.reply_weight) * leaf.value
                });
                drops.push(leaf.value - rv);
                let e = replied.entry(a).or_insert(f32::NEG_INFINITY);
                if rv > *e {
                    *e = rv;
                    // Keep the line whose opponent-reply value is best.
                    lines.insert(a, leaf.seq.clone());
                }
            }
            let mean_drop = if drops.is_empty() { 0.0 } else { (drops.iter().sum::<f32>() / drops.len() as f32).max(0.0) };
            for &(a, v) in &r.ranked {
                q.insert(a, *replied.get(&a).unwrap_or(&(v - mean_drop)));
            }
        }
        if q.values().any(|v| !v.is_finite()) {
            return Err(SearchFailure::at(root, SearchIssue::NonFiniteScore));
        }
        out.push(WorldResult { q, lethal: lethal[w].is_some(), lines });
    }
    Ok((out, false))
}

pub fn analyze(env: &mut Env, cfg: &TeacherCfg, belief: &Belief, ev: &dyn Evaluator, seed: u64) -> Analysis {
    analyze_with(env, cfg, belief, ev, seed, &HashSet::new())
}

/// Top-`k` legal first actions under the evaluator's policy head, END_TURN
/// always kept. `None` when there is no prior or nothing to narrow.
fn prior_keep(env: &Env, k: usize, ev: &dyn Evaluator, acts: &[u16]) -> Result<Option<HashSet<u16>>, SearchFailure> {
    if k == 0 || acts.len() <= k {
        return Ok(None);
    }
    let lg = ev.policy_position(EvalPosition::new(env, env.decision_player()));
    if ev.cancelled() {
        return Err(SearchFailure::at(env, SearchIssue::Cancelled));
    }
    let Some(lg) = lg else { return Ok(None) };
    validate_policy(env, &lg, 1)?;
    let mut ranked = acts.to_vec();
    ranked.sort_by(|&a, &b| lg[b as usize].partial_cmp(&lg[a as usize]).unwrap_or(std::cmp::Ordering::Equal));
    let mut keep: HashSet<u16> = ranked.into_iter().take(k).collect();
    if acts.contains(&(END_TURN as u16)) {
        keep.insert(END_TURN as u16);
    }
    Ok(Some(keep))
}

/// `visited` holds public keys already passed through this turn.
pub fn analyze_with(
    env: &mut Env,
    cfg: &TeacherCfg,
    belief: &Belief,
    ev: &dyn Evaluator,
    seed: u64,
    visited: &HashSet<u64>,
) -> Analysis {
    let started = Instant::now();
    let mut out = Analysis { action: NO_ACTION, ..Analysis::default() };
    if env.truncated || env.core.terminated() {
        return out;
    }
    if ev.cancelled() {
        return out.abort(SearchFailure::at(env, SearchIssue::Cancelled));
    }
    let Ok(acts) = try_legal(env) else {
        return out.abort(SearchFailure::at(env, SearchIssue::Mask));
    };
    if acts.is_empty() {
        return out.abort(SearchFailure::at(env, SearchIssue::NoLegalAction));
    }
    if acts.len() == 1 {
        out.action = acts[0];
        out.trivial = true;
        return out;
    }
    if env.core.state.phase() == Phase::Mulligan {
        out.action = mulligan_action(env, cfg.mulligan_keep_cost, &acts);
        out.trivial = true;
        return out;
    }
    if !cfg.reply_weight.is_finite() {
        return out.abort(SearchFailure::at(env, SearchIssue::InvalidReplyWeight));
    }
    let win = match win_value(env, ev) {
        Ok(v) => v,
        Err(e) => return out.abort(e),
    };
    let narrowed;
    let cfg = match prior_keep(env, cfg.prior_k, ev, &acts) {
        Err(e) => return out.abort(e),
        Ok(Some(keep)) => {
            let mut c = cfg.clone();
            c.plan.root_only = Some(Arc::new(keep));
            narrowed = c;
            &narrowed
        }
        Ok(None) => cfg,
    };
    let worlds = if matches!(belief, Belief::Cheat) { 1 } else { cfg.worlds.max(1) };
    let mut seeder = Rng::new(seed);
    let seeds: Vec<u64> = (0..worlds).map(|_| seeder.next_u64()).collect();
    let root: &Env = env;
    let (results, all_lethal) = match worlds_values(root, cfg, belief, ev, &seeds, visited, &mut out.stats) {
        Ok(r) => r,
        Err(e) => return out.abort(e),
    };
    if ev.cancelled() {
        return out.abort(SearchFailure::at(root, SearchIssue::Cancelled));
    }
    // An action missing in one scored world counts as that world's worst
    // value. A world with no leaves has no floor and contributes no scores.
    let mut sum: HashMap<u16, (f32, usize)> = HashMap::new();
    for r in &results {
        out.lethal_worlds += r.lethal as usize;
        if r.q.is_empty() {
            continue;
        }
        let floor = if all_lethal { -win } else { r.q.values().cloned().fold(f32::INFINITY, f32::min) };
        for &a in &acts {
            let v = *r.q.get(&a).unwrap_or(&floor);
            let e = sum.entry(a).or_insert((0.0, 0));
            e.0 += v;
            e.1 += 1;
        }
    }
    out.all_lethal = all_lethal && !results.is_empty();
    // Keep a legal fallback below, but never present an unvisited action
    // as a teacher score.
    let seen_any: HashSet<u16> = results.iter().flat_map(|r| r.q.keys().cloned()).collect();
    let mut q: Vec<(u16, f32)> =
        acts.iter().filter(|a| seen_any.contains(a)).filter_map(|a| sum.get(a).map(|(s, n)| (*a, s / *n as f32))).collect();
    if q.iter().any(|(_, v)| !v.is_finite()) {
        return out.abort(SearchFailure::at(root, SearchIssue::NonFiniteScore));
    }
    q.sort_by_key(|(a, _)| *a);
    let best = q.iter().cloned().fold(None, |m: Option<(u16, f32)>, x| match m {
        Some(b) if b.1 >= x.1 => Some(b),
        _ => Some(x),
    });
    out.action = best.map_or(acts[0], |b| b.0);
    out.q = q;
    out.worlds = worlds;
    out.line = consensus_line(&results, out.action);
    out.micros = started.elapsed().as_micros() as u64;
    out
}
