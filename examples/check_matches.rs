//! Deterministic offline checks over natural matches. On a failure, use
//! the reported seed with diff_trace to compare each visible channel.
#[path = "support/path.rs"]
mod path;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, Mask};
use swb_core::fingerprint::replay_fingerprint;
use swb_core::search::hash::{public_key, state_key};

#[derive(Default)]
struct Counts {
    decisions: u64,
    terminal: u64,
    truncated: u64,
    selected: u64,
    sibling_steps: u64,
    frame_depth: usize,
    paused_events: usize,
    events: u64,
    choices: BTreeMap<&'static str, u64>,
    windows: BTreeMap<&'static str, u64>,
    played: BTreeSet<i64>,
}

fn siblings(root: &mut Env, mask: &Mask, seed: u64, step: usize, stats: &mut Counts) {
    let before = replay_fingerprint(root);
    for (act, &legal) in mask.iter().enumerate() {
        if !legal {
            continue;
        }
        let ctx = || format!("seed={seed} step={step} sibling={act}");
        let (mut child, output) = root.fork_step(act).unwrap_or_else(|err| panic!("{} {err}", ctx()));
        child.core.validate_boundary().unwrap_or_else(|err| panic!("{} {err}", ctx()));
        let mut reference = root.clone();
        let fresh = reference.step(act).unwrap_or_else(|err| panic!("{} {err}", ctx()));
        assert_eq!(
            (output.reward, output.terminated, output.truncated),
            (fresh.reward, fresh.terminated, fresh.truncated),
            "{}",
            ctx()
        );
        assert_eq!(child.action_mask().unwrap(), reference.action_mask().unwrap(), "{}", ctx());
        assert!(replay_fingerprint(&child) == replay_fingerprint(&reference), "{} state", ctx());
        assert_eq!(state_key(&child), state_key(&reference), "{} key", ctx());
        for viewer in 0..=1 {
            assert_eq!(public_key(&child, viewer), public_key(&reference, viewer), "{} public", ctx());
        }
        stats.sibling_steps += 1;
    }
    assert!(before == replay_fingerprint(root), "seed={seed} step={step} mutated parent");
}

fn run(seed: u64, rotation: bool, sample: usize, stats: &mut Counts) {
    let (mut env, mut rng) = path::position(seed, rotation);
    for step in 0usize.. {
        let e = &env.core;
        e.validate_boundary().unwrap_or_else(|err| panic!("seed={seed} step={step} {err}"));
        assert_eq!(e.ensure_fixes, 0, "seed={seed} step={step} identity repaired");
        stats.frame_depth = stats.frame_depth.max(e.state.effect_stack().len());
        stats.paused_events = stats.paused_events.max(e.suspended_event_count());
        if let Some(label) = e.suspended_phase() {
            *stats.windows.entry(label).or_default() += 1;
        }
        if let Some(req) = e.state.pending_choice() {
            *stats.choices.entry(req.choice_kind.as_str()).or_default() += 1;
            stats.selected += u64::from(!req.selected_options.is_empty());
        }
        stats.events += e.recorded_events.len() as u64;
        let stop = env.truncated || e.terminated();
        let mask = env.action_mask().unwrap_or_else(|err| panic!("seed={seed} step={step} mask {err}"));
        assert_eq!(mask.iter().any(|&b| b), !stop, "seed={seed} step={step} legality");
        if stop {
            for p in &env.core.state.players {
                stats.played.extend(p.plays.cards().map(|c| c.card_id));
            }
            stats.terminal += u64::from(env.core.terminated());
            stats.truncated += u64::from(env.truncated);
            return;
        }
        if sample > 0 && (step + seed as usize % sample).is_multiple_of(sample) {
            siblings(&mut env, &mask, seed, step, stats);
        }
        let act = path::action(seed, step, &mask, stop, &mut rng) as usize;
        env.core.recorded_events.clear();
        env.step(act).unwrap_or_else(|err| panic!("seed={seed} step={step} action={act} {err}"));
        stats.decisions += 1;
    }
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    assert_eq!(args.len(), 6, "check_matches BUNDLE FIRST_SEED GAMES full|rotation SIBLING_INTERVAL (0 disables forks)");
    let bundle = load_bundle(&args[1]).unwrap();
    let first = args[2].parse::<u64>().unwrap();
    let games = args[3].parse::<u64>().unwrap();
    assert!(games > 0);
    let rotation = match args[4].as_str() {
        "full" => false,
        "rotation" => true,
        _ => panic!("choose full or rotation"),
    };
    let fork = args[5].parse::<usize>().unwrap();
    let mut stats = Counts::default();
    for seed in first..first.checked_add(games).unwrap() {
        run(seed, rotation, fork, &mut stats);
    }
    let missing: Vec<_> = bundle
        .cards
        .iter()
        .filter(|c| {
            c.is_collectible
                && (!rotation || matches!(c.card_set_id, 10000 | 10005..=10010))
                && !stats.played.contains(&c.card_id)
        })
        .map(|c| c.card_id)
        .collect();
    let played_collectible = bundle
        .cards
        .iter()
        .filter(|c| {
            c.is_collectible
                && (!rotation || matches!(c.card_set_id, 10000 | 10005..=10010))
                && stats.played.contains(&c.card_id)
        })
        .count();
    println!(
        "{}",
        json!({"first":first,"games":games,"format":args[4],"decisions":stats.decisions,
        "terminal":stats.terminal,"truncated":stats.truncated,"events":stats.events,"sibling_steps":stats.sibling_steps,
        "sibling_interval":fork,"max_depth":stats.frame_depth,"max_paused_events":stats.paused_events,
        "choices":stats.choices,"multi_pick":stats.selected,"resume":stats.windows,
        "played_collectible":played_collectible,"unplayed_collectible":missing})
    );
}
