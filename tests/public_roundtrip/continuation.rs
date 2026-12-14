//! Continue a synthetic sample past handoff. No private game draw or RNG is
//! copied to the reconstructed branch. Future draws come from the same prior.
use super::*;
use swb_core::search::live::describe;

fn semantic_action(e: &mut Env, a: usize) -> serde_json::Value {
    let mut d = describe(e, a);
    // Reconstructed entities have new internal numbers. A target is
    // identified by its public seat, zone and slot in both descriptions.
    if d["option"]["target"].is_object() {
        d["option"].as_object_mut().unwrap().remove("option_id");
    }
    d
}

#[test]
fn public_sample_to_terminal() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let first = std::env::var("SWB_AUDIT_SEED").map_or(881272, |s| s.parse::<u64>().unwrap());
    let games = std::env::var("SWB_AUDIT_FINISH").map_or(7, |s| s.parse::<u64>().unwrap());
    let trace = std::env::var_os("SWB_AUDIT_TRACE_GAME").is_some();
    let mut steps = 0;
    let mut turns = 0;
    let mut finished = 0;
    for seed in first..first + games {
        let mut rng = Rng::new(seed);
        let (c1, c2) = (1 + (seed % 7) as i64, 1 + ((seed / 7) % 7) as i64);
        let mut e = Env::new(constructed(c1, &mut rng), c1, constructed(c2, &mut rng), c2, seed);
        e.reset(seed).unwrap();
        let skip = Rng::new(!seed).below(68);
        let mut root = None;
        while !e.truncated && !e.core.terminated() {
            let legal = actions(&mut e);
            if legal.contains(&END_TURN) {
                root = Some(e.clone());
                if e.agent_steps >= skip as i64 {
                    break;
                }
            }
            e.step(legal[rng.below(legal.len())]).unwrap();
        }
        let mut root = root.expect("at least one main decision");
        let who = root.decision_player();
        let case = seed ^ (root.agent_steps as u64).rotate_left(32);
        let at = format!("seed {seed} step {} seat {who}", root.agent_steps);
        let restored = build(&view(&root, who, case).unwrap()).unwrap_or_else(|err| panic!("{at}: {err}"));
        let (mut a, mut b) = check_sample(&mut root, who, &restored, case, &at, true);
        let mut rng = Rng::new(!case);
        let mut path = vec![];
        loop {
            let tag = format!("{at} +{}", path.len());
            for (x, y) in [(who, 0), (1 - who, 1)] {
                compare_view(&a, x, &b, y, &tag);
                compare_encoding(&mut a, x, &mut b, y, &tag);
                if x == y {
                    assert_eq!(public_key(&a, x), public_key(&b, y), "{tag} public key seat {x}, {path:?}");
                }
            }
            invariants(&mut a, &tag);
            invariants(&mut b, &tag);
            assert_eq!(a.core.state.winner().map(|i| i ^ who), b.core.state.winner(), "{tag} winner");
            assert_eq!(a.core.terminated(), b.core.terminated(), "{tag} terminal status, {path:?}");
            if a.core.terminated() {
                finished += 1;
                break;
            }
            // The reconstruction starts a new local step counter.
            if a.truncated || b.truncated {
                break;
            }
            assert_eq!(a.decision_player() ^ who, b.decision_player(), "{tag}");
            let aa = actions(&mut a);
            assert_eq!(aa, actions(&mut b), "{tag} legal after {path:?}");
            assert!(!aa.is_empty(), "{tag} no moves");
            let act = aa[rng.below(aa.len())];
            let d = semantic_action(&mut a, act);
            assert_eq!(d, semantic_action(&mut b, act), "{tag} action {act}, {path:?}");
            if trace {
                eprintln!("{tag} actor {} act {act} {d}", a.decision_player());
            }
            path.push(act);
            let t = a.core.turn();
            let result_a = a.step(act).unwrap_or_else(|err| panic!("{tag} actual {path:?} {err:?}"));
            let result_b = b.step(act).unwrap_or_else(|err| panic!("{tag} reconstructed {path:?} {err:?}"));
            assert_eq!(result_a.reward, result_b.reward, "{tag} reward {path:?}");
            steps += 1;
            turns += a.core.turn() - t;
        }
    }
    eprintln!("{games} samples, {finished} finished, {turns} handoffs, {steps} actions");
    assert_eq!(finished, games, "step limit hit before terminal");
}
