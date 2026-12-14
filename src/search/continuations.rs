//! Project winning lines onto decisions a player could actually make.
//! A different draw or a visible random outcome can justify a new branch.
//! A different deck order or RNG seed cannot.
use std::collections::BTreeMap;

use super::hash::public_key;
use super::plan::done;
use crate::env::Env;

/// One path per sampled world for each proposed first action. Where no
/// witness succeeds, the path ends at the first *public* divergence so
/// the normal policy can take over. The set of proposals is not exhaustive.
pub(super) fn winning_paths<'a>(
    worlds: &[Env],
    me: i64,
    proposals: impl IntoIterator<Item = &'a [u16]>,
) -> BTreeMap<u16, Vec<Vec<u16>>> {
    let mut by_first: BTreeMap<u16, Vec<&[u16]>> = BTreeMap::new();
    for seq in proposals {
        if let Some(&first) = seq.first() {
            let group = by_first.entry(first).or_default();
            if !group.contains(&seq) {
                group.push(seq);
            }
        }
    }
    let mut paths = BTreeMap::new();
    if by_first.is_empty() {
        return paths;
    }
    let roots: Vec<_> = worlds.iter().enumerate().collect();
    for (first, lines) in by_first {
        let mut result = vec![vec![]; worlds.len()];
        if choose(&roots, me, &lines, &mut result) > 0 {
            for seq in &mut result {
                seq.reverse();
            }
            paths.insert(first, result);
        }
    }
    paths
}

/// Try each proposed move on the entire information set, then group
/// continuations by the new public position. Maximize the number of wins
/// over the proposed tree, resolving ties in action order. Build in reverse
/// so appending a common prefix is constant time per member at each depth.
fn choose(roots: &[(usize, &Env)], me: i64, lines: &[&[u16]], result: &mut [Vec<u16>]) -> usize {
    let mut moves: BTreeMap<u16, Vec<&[u16]>> = BTreeMap::new();
    for line in lines {
        if let Some((&a, tail)) = line.split_first() {
            let next = moves.entry(a).or_default();
            if !tail.is_empty() {
                next.push(tail);
            }
        }
    }
    let mut best = 0;
    'candidate: for (action, tails) in moves {
        let mut branches: BTreeMap<u64, Vec<(usize, Env)>> = BTreeMap::new();
        let mut wins = 0;
        for (j, &(_, root)) in roots.iter().enumerate() {
            let mut next = root.clone();
            if done(&next, me) || next.step(action as usize).is_err() {
                continue 'candidate;
            }
            if next.core.state.winner() == Some(me) {
                wins += 1;
            } else if !tails.is_empty() && !done(&next, me) {
                branches.entry(public_key(&next, me)).or_default().push((j, next));
            }
        }
        let mut paths = vec![vec![]; roots.len()];
        for branch in branches.values() {
            let group: Vec<_> = branch.iter().map(|(i, e)| (*i, e)).collect();
            wins += choose(&group, me, &tails, &mut paths);
        }
        if wins > best {
            best = wins;
            for (&(slot, _), mut suffix) in roots.iter().zip(paths) {
                suffix.push(action);
                result[slot] = suffix;
            }
            if wins == roots.len() {
                break;
            }
        }
    }
    best
}
