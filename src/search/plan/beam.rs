//! Level-synchronous search. Node order is stable across worker counts.
//! A broken mask, step, or score aborts the entire request.
use super::scoring::score_pairs;
use super::*;
use rayon::prelude::*;

// Keep frontier compaction and sorting independent of the size of Env.
struct Node {
    env: Box<Env>,
    first: u16,
    seq: Vec<u16>,
}

struct Search {
    me: i64,
    frontier: Vec<Node>,
    leaves: Vec<Node>,
    seen: HashSet<u64>,
    expanded: usize,
    open: bool,
}

/// Each queried frontier node owns only an offset into the one batch.
#[derive(Default)]
struct Priors {
    offsets: Vec<Vec<Option<usize>>>,
    logits: Vec<f32>,
}

impl Priors {
    fn get(&self, i: usize, slot: usize) -> Option<&[f32]> {
        let off = self.offsets.get(i)?[slot]?;
        Some(&self.logits[off..off + ACTION_SIZE])
    }

    fn collect(searches: &mut [Search], active: &[usize], k: usize, ev: &dyn Evaluator) -> Result<Self, SearchFailure> {
        if k == 0 {
            return Ok(Self::default());
        }
        let mut offsets: Vec<_> = searches.iter().map(|s| vec![None; s.frontier.len()]).collect();
        let mut slots = Vec::new();
        for &i in active {
            for (j, n) in searches[i].frontier.iter_mut().enumerate() {
                if actions(&mut n.env)?.len() > k {
                    offsets[i][j] = Some(slots.len() * ACTION_SIZE);
                    slots.push((i, j));
                }
            }
        }
        if slots.is_empty() {
            return Ok(Self::default());
        }
        let items: Vec<_> =
            slots.iter().map(|&(i, j)| EvalPosition::new(&searches[i].frontier[j].env, searches[i].me)).collect();
        let lg = ev.policy_positions(&items);
        let first = &searches[slots[0].0].frontier[slots[0].1].env;
        if ev.cancelled() {
            return Err(SearchFailure::at(first, SearchIssue::Cancelled));
        }
        let Some(logits) = lg else { return Ok(Self::default()) };
        validate_policy(first, &logits, slots.len())?;
        Ok(Self { offsets, logits })
    }
}

fn expand(
    i: usize,
    s: &mut Search,
    cfg: &PlanCfg,
    forbidden: &HashSet<u64>,
    priors: &Priors,
) -> Result<Vec<Node>, SearchFailure> {
    let mut children = vec![];
    for (ni, mut node) in std::mem::take(&mut s.frontier).into_iter().enumerate() {
        let mut acts = actions(&mut node.env)?;
        if let Some(lg) = priors.get(i, ni) {
            let has_end = acts.contains(&(END_TURN as u16));
            acts.sort_by(|&a, &b| lg[b as usize].partial_cmp(&lg[a as usize]).unwrap_or(std::cmp::Ordering::Equal));
            acts.truncate(cfg.step_prior_k);
            if has_end && !acts.contains(&(END_TURN as u16)) {
                acts.push(END_TURN as u16);
            }
        }
        if node.first == NO_ACTION {
            if let Some(keep) = &cfg.root_only {
                acts.retain(|a| keep.contains(a));
            }
        }
        let Some((&last, prefix)) = acts.split_last() else { continue };
        let mut accept = |child: Box<Env>, a: u16| {
            let first = if node.first == NO_ACTION { a } else { node.first };
            if !forbidden.is_empty() && forbidden.contains(&public_key(&child, s.me)) {
                return;
            }
            let complete = done(&child, s.me);
            if !complete && !s.seen.insert(state_key(&child) ^ (first as u64).wrapping_mul(0x9E37_79B9)) {
                return;
            }
            let mut seq = Vec::with_capacity(node.seq.len() + 1);
            seq.extend_from_slice(&node.seq);
            seq.push(a);
            let dst = if complete { &mut s.leaves } else { &mut children };
            dst.push(Node { env: child, first, seq });
        };
        // The frontier owns this parent. Only the last retained action may
        // consume it. Capture the turn before step, even on an error.
        // See docs/proofs/beam for the cache and ordering argument.
        let turn = node.env.core.turn();
        for &a in prefix {
            s.expanded += 1;
            let (child, _) = node.env.fork_step(a as usize).map_err(|_| SearchFailure::step(turn, a))?;
            accept(Box::new(child), a);
        }
        s.expanded += 1;
        node.env.step(last as usize).map_err(|_| SearchFailure::step(turn, last))?;
        accept(node.env, last);
    }
    if children.is_empty() || s.expanded >= cfg.node_cap {
        s.open = false;
    }
    Ok(children)
}

fn close(s: &mut Search) -> Result<(), SearchFailure> {
    for mut node in std::mem::take(&mut s.frontier) {
        if actions(&mut node.env)?.contains(&(END_TURN as u16)) {
            let turn = node.env.core.turn();
            node.env.step(END_TURN).map_err(|_| SearchFailure::step(turn, END_TURN as u16))?;
            if node.first == NO_ACTION {
                node.first = END_TURN as u16;
            }
            node.seq.push(END_TURN as u16);
        }
        if node.first != NO_ACTION {
            s.leaves.push(node);
        }
    }
    Ok(())
}

/// Compatibility wrapper. On failure no world is scored, and the cause
/// is recorded in `stats`. Prefer `try_plan_many` for new consumers.
pub fn plan_many(
    roots: &[(&Env, i64)],
    ev: &dyn Evaluator,
    cfg: &PlanCfg,
    pool: Option<&rayon::ThreadPool>,
    forbidden: &HashSet<u64>,
    stats: &mut Stats,
) -> Vec<Vec<Leaf>> {
    match try_plan_many(roots, ev, cfg, pool, forbidden, stats) {
        Ok(v) => v,
        Err(e) => {
            stats.record(e);
            roots.iter().map(|_| Vec::new()).collect()
        }
    }
}

/// Runs one beam search per root in lockstep: every level of every search is
/// expanded (on up to `threads` threads) and then scored in a single
/// `eval_batch` call, so a GPU evaluator sees large fixed-size batches.
pub fn try_plan_many(
    roots: &[(&Env, i64)],
    ev: &dyn Evaluator,
    cfg: &PlanCfg,
    pool: Option<&rayon::ThreadPool>,
    forbidden: &HashSet<u64>,
    stats: &mut Stats,
) -> Result<Vec<Vec<Leaf>>, SearchFailure> {
    plan_map(roots, ev, cfg, pool, forbidden, stats, |n, value| Leaf { env: *n.env, first: n.first, seq: n.seq, value })
}

// The teacher only reads the scores of opponent replies.
pub(in crate::search) fn reply_scores(
    roots: &[(&Env, i64)],
    ev: &dyn Evaluator,
    cfg: &PlanCfg,
    pool: Option<&rayon::ThreadPool>,
    forbidden: &HashSet<u64>,
    stats: &mut Stats,
) -> Result<Vec<Vec<f32>>, SearchFailure> {
    plan_map(roots, ev, cfg, pool, forbidden, stats, |_, value| value)
}

fn plan_map<T>(
    roots: &[(&Env, i64)],
    ev: &dyn Evaluator,
    cfg: &PlanCfg,
    pool: Option<&rayon::ThreadPool>,
    forbidden: &HashSet<u64>,
    stats: &mut Stats,
    finish: fn(Node, f32) -> T,
) -> Result<Vec<Vec<T>>, SearchFailure> {
    let mut searches: Vec<Search> = roots
        .iter()
        .map(|&(root, me)| Search {
            me,
            frontier: vec![Node { env: Box::new(root.clone()), first: NO_ACTION, seq: vec![] }],
            leaves: vec![],
            seen: HashSet::new(),
            expanded: 0,
            open: true,
        })
        .collect();
    let mut scores = vec![];
    let Some(&(root, _)) = roots.first() else {
        return Ok(vec![]);
    };
    win_value(root, ev)?;
    for _depth in 0..cfg.max_depth {
        if ev.cancelled() {
            return Err(SearchFailure::at(root, SearchIssue::Cancelled));
        }
        let active: Vec<usize> =
            (0..searches.len()).filter(|&i| searches[i].open && !searches[i].frontier.is_empty()).collect();
        if active.is_empty() {
            break;
        }
        let priors = Priors::collect(&mut searches, &active, cfg.step_prior_k, ev)?;
        let work = |(i, s): (usize, &mut Search)| (i, expand(i, s, cfg, forbidden, &priors));
        let mut results: Vec<_> = match pool {
            Some(pool) if active.len() > 1 => pool.install(|| {
                searches.par_iter_mut().enumerate().filter(|(_, s)| s.open && !s.frontier.is_empty()).map(work).collect()
            }),
            _ => active.iter().map(|&i| work((i, &mut searches[i]))).collect(),
        };
        results.sort_by_key(|(i, _)| *i);
        let children: Vec<_> = results.into_iter().map(|(i, r)| r.map(|ch| (i, ch))).collect::<Result<_, _>>()?;
        // One evaluation call for all children of all searches at this level.
        let envs: Vec<(&Env, i64)> =
            children.iter().flat_map(|(i, ch)| ch.iter().map(move |n| (n.env.as_ref(), roots[*i].1))).collect();
        score_pairs(&envs, ev, &mut scores, stats)?;
        let mut off = 0;
        for (i, ch) in children {
            let k = ch.len();
            let sc = &scores[off..off + k];
            off += k;
            searches[i].frontier = if searches[i].open { select(ch, sc, cfg.beam, cfg.per_root) } else { ch };
        }
    }
    let mut all_leaves: Vec<(usize, Node)> = vec![];
    for (i, s) in searches.iter_mut().enumerate() {
        close(s)?;
        stats.expanded += s.expanded as u64;
        stats.leaves += s.leaves.len() as u64;
        for n in std::mem::take(&mut s.leaves) {
            all_leaves.push((i, n));
        }
    }
    if cfg.leaf_top > 0 && !all_leaves.is_empty() {
        all_leaves = top_leaves(all_leaves, roots, ev, cfg, stats)?;
    }
    let envs: Vec<(&Env, i64)> = all_leaves.iter().map(|(i, n)| (n.env.as_ref(), roots[*i].1)).collect();
    score_pairs_with(&envs, ev, &mut scores, stats, true)?;
    let mut sizes = vec![0; searches.len()];
    for (i, _) in &all_leaves {
        sizes[*i] += 1;
    }
    let mut out: Vec<_> = sizes.into_iter().map(Vec::with_capacity).collect();
    for ((i, n), v) in all_leaves.into_iter().zip(scores) {
        out[i].push(finish(n, v));
    }
    Ok(out)
}

/// Best `cfg.leaf_top` leaves of each group by the beam evaluator, plus
/// every terminal leaf (order preserved).
fn top_leaves(
    leaves: Vec<(usize, Node)>,
    roots: &[(&Env, i64)],
    ev: &dyn Evaluator,
    cfg: &PlanCfg,
    stats: &mut Stats,
) -> Result<Vec<(usize, Node)>, SearchFailure> {
    let mut pre = vec![];
    {
        let envs: Vec<(&Env, i64)> = leaves.iter().map(|(i, n)| (n.env.as_ref(), roots[*i].1)).collect();
        score_pairs(&envs, ev, &mut pre, stats)?;
    }
    let win = ev.win_value();
    let mut keep = vec![false; leaves.len()];
    let mut groups: std::collections::HashMap<(usize, u16), Vec<usize>> = std::collections::HashMap::new();
    for (j, (i, n)) in leaves.iter().enumerate() {
        if terminal_value(&n.env.core, roots[*i].1, win).is_some() {
            keep[j] = true;
            continue;
        }
        let key = (*i, if cfg.leaf_by_first { n.first } else { 0 });
        groups.entry(key).or_default().push(j);
    }
    for g in groups.values_mut() {
        g.sort_by(|&a, &b| pre[b].partial_cmp(&pre[a]).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(&b)));
        for &j in g.iter().take(cfg.leaf_top) {
            keep[j] = true;
        }
    }
    Ok(leaves.into_iter().zip(keep).filter(|(_, k)| *k).map(|(l, _)| l).collect())
}

fn select(children: Vec<Node>, scores: &[f32], beam: usize, per_root: usize) -> Vec<Node> {
    let mut order: Vec<usize> = (0..children.len()).collect();
    order.sort_by(|&a, &b| scores[b].partial_cmp(&scores[a]).unwrap_or(std::cmp::Ordering::Equal));
    let mut keep = vec![false; children.len()];
    let mut per = [0usize; ACTION_SIZE];
    let mut roots = 0usize;
    let mut kept = 0usize;
    for &i in &order {
        let c = &mut per[children[i].first as usize];
        if *c == 0 && per_root > 0 {
            roots += 1;
        }
        if *c < per_root {
            *c += 1;
            keep[i] = true;
            kept += 1;
        }
    }
    for &i in &order {
        if kept >= beam.max(roots.saturating_mul(per_root)) {
            break;
        }
        if !keep[i] {
            keep[i] = true;
            kept += 1;
        }
    }
    children.into_iter().zip(keep).filter(|(_, k)| *k).map(|(n, _)| n).collect()
}
