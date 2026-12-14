//! Metamorphic check at a fixed seed. Siblings with a common exact
//! search key must admit the same commands and observable consequences.
//! A shared observation or public key alone is a lead, not proof: two
//! paths can leave different hidden information or consume different rolls.
use super::*;
use swb_core::search::hash::state_key;

#[derive(Debug, Default)]
struct Coverage {
    decisions: usize,
    choices: usize,
    children: usize,
    exact: usize,
    visible: usize,
    v3: usize,
    v4: usize,
    probes: usize,
    different: usize,
    private: usize,
    deck_order: usize,
    order_sensitive: usize,
    rng_only: usize,
    exact_but_visible_differs: usize,
    exact_but_obs_differs: usize,
    public_but_obs_differs: usize,
    after_key_differs: usize,
    after_obs_differs: usize,
    resampled: usize,
    resampled_key_differs: usize,
    deep_checks: usize,
    by_source: std::collections::BTreeMap<(Option<i64>, bool, bool, bool), usize>,
}

type SideView = (i64, i64, i64, i64, i64, i64, i64, usize, usize, usize, usize);
type BoardEntry = (i64, i64, i64, i64, bool, bool);

#[derive(Debug, PartialEq, Eq)]
struct ResultView {
    turn: i64,
    decision: i64,
    winner: Option<i64>,
    sides: [SideView; 2],
    board: [Vec<BoardEntry>; 2],
    legal: Vec<usize>,
}

fn result(e: &mut Env) -> ResultView {
    ResultView {
        turn: e.core.turn(),
        decision: e.decision_player(),
        winner: e.core.state.winner(),
        sides: std::array::from_fn(|s| {
            let p = e.core.p(s as i64);
            (
                p.health,
                p.max_health,
                p.mana,
                p.max_mana,
                p.shadows,
                p.evolution_points,
                p.super_evolution_points,
                p.deck.len(),
                p.hand.len(),
                p.graveyard.len(),
                p.banished.len(),
            )
        }),
        board: std::array::from_fn(|s| {
            e.core
                .p(s as i64)
                .board
                .iter()
                .map(|ent| {
                    let id = ent.definition().card_id;
                    match ent {
                        swb_core::state::BoardCard::Unit(u) => {
                            (id, u.attack, u.health, u.barrier_charges, u.evolved, u.super_evolved)
                        }
                        swb_core::state::BoardCard::Amulet(a) => {
                            (id, a.countdown.unwrap_or(-1), a.earth_sigil_count, a.clue_count, false, false)
                        }
                    }
                })
                .collect()
        }),
        legal: actions(e),
    }
}

struct Sibling {
    env: Env,
    action: usize,
    exact: u64,
    visible: u64,
    obs: Vec<u8>,
}

// Controlled replay inside the test only. Match the draw sequence of
// two equal bags, leaving every other field (including RNG) untouched.
fn order_explains(left: &Env, right: &Env, seat: i64, action: usize, expected: &ResultView, require_exact: bool) -> bool {
    let (x, y) = (&left.core.p(seat).deck, &right.core.p(seat).deck);
    if x.len() != y.len() || x == y {
        return false;
    }
    let mut pool = x.iter().collect::<Vec<_>>();
    for entry in y {
        let Some(i) = pool.iter().position(|d| *d == entry) else { return false };
        pool.swap_remove(i);
    }
    let mut replay = left.clone();
    replay.core.pm(seat).deck.clone_from(y);
    if require_exact && state_key(&replay) != state_key(right) {
        return false;
    }
    replay.step(action).is_ok() && result(&mut replay) == *expected
}

// Two ineffective modes can leave the same position but consume
// different numbers of random choices. Change only the random stream.
fn rng_explains(left: &Env, right: &Env, action: usize, expected: &ResultView) -> bool {
    if left.core.rng.digest() == right.core.rng.digest() {
        return false;
    }
    let mut replay = left.clone();
    replay.core.rng = right.core.rng.clone();
    state_key(&replay) == state_key(right) && replay.step(action).is_ok() && result(&mut replay) == *expected
}

// A cache collision can stay dormant through a choice and become
// observable much later. Keep private order/RNG differences separate
// from differences that survive the same public resampling.
fn compare_tail(mut a: Env, mut b: Env, depth: usize, seed: u64, at: &str, coverage: &mut Coverage) {
    let mut rng = Rng::new(seed);
    let mut path = Vec::new();
    for _ in 0..depth {
        let l = result(&mut a);
        let r = result(&mut b);
        coverage.deep_checks += 1;
        assert_eq!(l, r, "{at} after {path:?}");
        if a.core.terminated() || b.core.terminated() || a.truncated || b.truncated || l.legal.is_empty() {
            break;
        }
        let action = l.legal[rng.below(l.legal.len())];
        path.push(action);
        a.step(action).unwrap();
        b.step(action).unwrap();
    }
}

fn describe_diff(a: &[u8], b: &[u8]) -> Vec<(usize, u8, u8)> {
    a.iter().zip(b).enumerate().filter_map(|(i, (&x, &y))| (x != y).then_some((i, x, y))).take(12).collect()
}

fn inspect(e: &Env, legal: &[usize], seed: u64, depth: usize, coverage: &mut Coverage) {
    let seat = e.decision_player();
    let mut branches: Vec<Sibling> = Vec::new();
    let step = e.agent_steps;
    for &action in legal {
        let mut env = e.clone();
        env.step(action).unwrap_or_else(|err| panic!("seed {seed} step {step} action {action}: {err:?}"));
        coverage.children += 1;
        if env.core.terminated() || env.truncated || env.decision_player() != seat {
            continue;
        }
        let exact = state_key(&env);
        let visible = public_key(&env, seat);
        let obs = observation(&mut env, seat);
        for b in &mut branches {
            let full = exact == b.exact;
            let public = visible == b.visible;
            let v3 = obs[..OBS_V3_SIZE] == b.obs[..OBS_V3_SIZE];
            let v4 = obs[OBS_V3_SIZE..] == b.obs[OBS_V3_SIZE..];
            if !(full || public || v3 || v4) {
                continue;
            }
            coverage.exact += usize::from(full);
            coverage.visible += usize::from(public);
            coverage.v3 += usize::from(v3);
            coverage.v4 += usize::from(v4);
            if std::env::var("SWB_AUDIT_TRACE_STEP").is_ok_and(|s| s == step.to_string())
                && std::env::var("SWB_AUDIT_TRACE_PAIR").is_ok_and(|s| s == format!("{action}/{}", b.action))
            {
                for (label, probe) in [("before", e), ("a", &env), ("b", &b.env)] {
                    eprintln!("{label} {}", serde_json::to_string(&view(probe, seat, 1).unwrap()).unwrap());
                    eprintln!("reverse_{label} {}", serde_json::to_string(&view(probe, 1 - seat, 1).unwrap()).unwrap());
                    if let Some(next) = std::env::var("SWB_AUDIT_TRACE_NEXT").ok().and_then(|v| v.parse().ok()) {
                        if label != "before" {
                            let mut g = probe.clone();
                            g.step(next).unwrap();
                            eprintln!("after_{label} {}", serde_json::to_string(&view(&g, seat, 1).unwrap()).unwrap());
                            eprintln!(
                                "listeners_{label} {:?} {:?}",
                                g.core.state.listener_once_per_turn_used, g.core.state.listener_activation_counts
                            );
                        }
                    }
                }
            }
            if full && !public {
                coverage.exact_but_visible_differs += 1;
                if coverage.exact_but_visible_differs <= 8 {
                    eprintln!("exact vs public seed {seed} step {step} actions {action}/{} v3={v3} v4={v4}", b.action);
                }
            }
            if (full || public) && (!v3 || !v4) {
                coverage.exact_but_obs_differs += usize::from(full);
                coverage.public_but_obs_differs += usize::from(public);
                if (full && coverage.exact_but_obs_differs <= 12) || (public && coverage.public_but_obs_differs <= 12) {
                    eprintln!(
                        "current seed {seed} step {step} actions {action}/{} exact={full} public={public} offsets {:?}",
                        b.action,
                        describe_diff(&obs, &b.obs)
                    );
                }
            }
            let sample_seed = seed ^ (step as u64).rotate_left(32);
            if depth > 0 && public && !full {
                let x = determinize(&env, seat, deck::prior(), &mut Rng::new(sample_seed)).unwrap();
                let y = determinize(&b.env, seat, deck::prior(), &mut Rng::new(sample_seed)).unwrap();
                coverage.resampled += 1;
                if state_key(&x) != state_key(&y) {
                    coverage.resampled_key_differs += 1;
                    if coverage.resampled_key_differs <= 8 {
                        eprintln!("same belief seed {seed} step {step} actions {action}/{} v3={v3} v4={v4}", b.action);
                    }
                }
                if v3 && v4 {
                    let label = format!("same belief seed {seed} step {step} actions {action}/{}", b.action);
                    compare_tail(x, y, depth, sample_seed, &label, coverage);
                }
            }
            let left = result(&mut env);
            let right = result(&mut b.env);
            let mismatch = |op: Option<usize>, a: ResultView, c: ResultView, stats: &mut Coverage| {
                let at = format!(
                    "seed {seed} step {step} actions {action}/{} next {op:?} exact={full} public={public} v3={v3} v4={v4}",
                    b.action
                );
                assert!(!full, "{at}: {a:?} vs {c:?}");
                if public {
                    stats.private += 1;
                }
                let source = e.core.state.effect_stack().last().map(|f| f.source_card_id);
                let count = stats.by_source.entry((source, public, v3, v4)).or_default();
                *count += 1;
                let trace = std::env::var("SWB_AUDIT_TRACE_STEP").is_ok_and(|s| s == step.to_string());
                if trace {
                    for (label, probe) in [("before", e), ("a", &env), ("b", &b.env)] {
                        eprintln!("{label} {}", serde_json::to_string(&view(probe, seat, 1).unwrap()).unwrap());
                    }
                    if let Some(next) = op {
                        for (label, probe) in [("after_a", &env), ("after_b", &b.env)] {
                            let mut g = probe.clone();
                            g.step(next).unwrap();
                            eprintln!("{label} {}", serde_json::to_string(&view(&g, seat, 1).unwrap()).unwrap());
                        }
                    }
                }
                if *count <= 2 || (public && stats.private <= 20) || (!public && *count <= 64) {
                    let show = |g: &Env| g.core.p(seat).hand.iter().map(|h| h.card_id()).collect::<Vec<_>>();
                    eprintln!("{at} pending {source:?} hand {:?} -> {:?} vs {:?}", show(e), show(&env), show(&b.env));
                    if public {
                        eprintln!("  {a:?} vs {c:?}");
                    }
                }
                stats.different += 1;
            };
            if left != right {
                mismatch(None, left, right, coverage);
                continue;
            }
            for &next in &left.legal {
                let mut a = env.clone();
                let mut c = b.env.clone();
                for g in [&mut a, &mut c] {
                    g.step(next).unwrap_or_else(|err| {
                        panic!("seed {seed} step {step} actions {action}/{} next {next}: {err:?}", b.action)
                    });
                }
                coverage.probes += 1;
                let l = result(&mut a);
                let r = result(&mut c);
                if l != r {
                    if !full && order_explains(&env, &b.env, seat, next, &r, public) {
                        if public {
                            coverage.deck_order += 1;
                        } else {
                            // The result aligns but other public differences
                            // may still exist. Count this separately.
                            coverage.order_sensitive += 1;
                        }
                    } else if public && !full && rng_explains(&env, &b.env, next, &r) {
                        coverage.rng_only += 1;
                    }
                    mismatch(Some(next), l, r, coverage);
                    break;
                }
                if full && depth > 0 {
                    let changed_key = state_key(&a) != state_key(&c);
                    coverage.after_key_differs += usize::from(changed_key);
                    let actor = a.decision_player();
                    let changed_obs = if v3 && v4 && !a.core.terminated() && !a.truncated {
                        let x = observation(&mut a, actor);
                        let y = observation(&mut c, actor);
                        if x != y {
                            coverage.after_obs_differs += 1;
                            if coverage.after_obs_differs <= 8 {
                                eprintln!(
                                    "next observation seed {seed} step {step} actions {action}/{} +{next} offsets {:?}",
                                    b.action,
                                    describe_diff(&x, &y)
                                );
                            }
                        }
                        x != y
                    } else {
                        false
                    };
                    if changed_key || changed_obs || !public || !v3 || !v4 {
                        let label = format!("exact seed {seed} step {step} actions {action}/{} +{next}", b.action);
                        if changed_key && coverage.after_key_differs <= 8 {
                            eprintln!("next key {label}");
                        }
                        compare_tail(a, c, depth, sample_seed ^ next as u64, &label, coverage);
                    }
                }
            }
        }
        branches.push(Sibling { env, action, exact, visible, obs });
    }
}

#[test]
fn sibling_decisions() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let first = std::env::var("SWB_AUDIT_SEED").map_or(78421, |s| s.parse::<u64>().unwrap());
    let games = std::env::var("SWB_AUDIT_SIBLINGS").map_or(3, |s| s.parse::<u64>().unwrap());
    let depth = std::env::var("SWB_AUDIT_BRANCH_DEPTH").map_or(0, |s| s.parse::<usize>().unwrap());
    let only_choices = std::env::var_os("SWB_AUDIT_ONLY_CHOICES").is_some();
    let mut stats = Coverage::default();
    for seed in first..first + games {
        let mut rng = Rng::new(seed);
        let (c1, c2) = (1 + (seed % 7) as i64, 1 + ((seed / 7) % 7) as i64);
        let mut e = Env::new(constructed(c1, &mut rng), c1, constructed(c2, &mut rng), c2, seed);
        e.reset(seed).unwrap();
        while !e.truncated && !e.core.terminated() {
            let legal = actions(&mut e);
            let choice = e.core.state.pending_choice().is_some();
            if legal.len() > 1 && e.core.state.phase() != Phase::Mulligan && (!only_choices || choice) {
                stats.decisions += 1;
                stats.choices += usize::from(choice);
                inspect(&e, &legal, seed, depth, &mut stats);
            }
            let action = legal[rng.below(legal.len())];
            e.step(action).unwrap();
        }
    }
    eprintln!("{games} sibling games {stats:?}");
}
