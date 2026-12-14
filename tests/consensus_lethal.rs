#![cfg(feature = "search")]

//! Different winning first actions in incompatible samples do not prove a win.
use serde_json::json;
use std::collections::HashMap;
use swb_core::bundle::{bundle, load_bundle};
use swb_core::env::{Env, PLAY_OFFSET};
use swb_core::search::arena::TurnMemory;
use swb_core::search::determinize::{determinize, Belief};
use swb_core::search::eval::{Heuristic, Weights};
use swb_core::search::hash::{public_key, state_key};
use swb_core::search::live::build;
use swb_core::search::plan::{find_lethal, Stats};
use swb_core::search::rng::Rng;
use swb_core::search::teacher::{analyze, LineCache, TeacherCfg};
use swb_core::state::DeckEntry;

fn position() -> (Env, Belief) {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    // The first spell has to hit Ward at random. The second must draw
    // Foxfire Mirage. Paying for one line precludes the other.
    let spec = serde_json::from_value(json!({
        "turn": 15, "first": 0,
        "me": {"class_id": 2, "hp": 20, "pp": 2, "max_pp": 2, "turns_started": 8,
               "hand": [10222310, 10031310], "deck": [10002120, 10843310],
               "board": [{"kind": "unit", "card": 10001110, "atk": 1, "hp": 1}]},
        "opp": {"class_id": 2, "hp": 1, "turns_started": 7, "deck_count": 5,
                "board": [{"kind": "unit", "card": 10001130, "atk": 4, "hp": 4},
                          {"kind": "unit", "card": 10002120, "atk": 6, "hp": 7}]}
    }))
    .unwrap();
    let belief = Belief::Pool(HashMap::from([(2, vec![bundle().card(10001110).unwrap(); 5])]));
    (build(&spec).unwrap(), belief)
}

fn can_win_after(world: &Env, action: usize) -> bool {
    let mut e = world.clone();
    e.step(action).unwrap();
    e.core.state.winner() == Some(0) || find_lethal(&e, 0, 500, None, &mut Stats::default()).is_some()
}

#[test]
fn conflicting_random_removal_and_draw_do_not_certify_a_lethal_line() {
    let (mut root, belief) = position();
    let cfg = TeacherCfg { worlds: 2, reply: false, ..TeacherCfg::default() };
    let ev = Heuristic { w: Weights::default() };
    let seed = 9;
    let mut rng = Rng::new(seed);
    let wins = [0, 1].map(|_| {
        let w = determinize(&root, 0, &belief, &mut Rng::new(rng.next_u64())).unwrap();
        (can_win_after(&w, PLAY_OFFSET), can_win_after(&w, PLAY_OFFSET + 1))
    });
    assert_eq!(wins, [(true, false), (false, true)]);
    let a = analyze(&mut root, &cfg, &belief, &ev, seed);
    assert_eq!(a.lethal_worlds, 2);
    assert!(!a.all_lethal, "seed {seed} chose {:?} from incompatible wins", a.line);
}

#[test]
fn deterministic_shared_win_remains_proven() {
    let (mut root, belief) = position();
    root.core.pm(1).board.clear();
    let cfg = TeacherCfg { worlds: 4, reply: false, ..TeacherCfg::default() };
    let ev = Heuristic { w: Weights::default() };
    let a = analyze(&mut root, &cfg, &belief, &ev, 21);
    assert_eq!(a.lethal_worlds, 4);
    assert!(a.all_lethal);
    for step in a.line {
        root.step(step as usize).unwrap();
    }
    assert_eq!(root.core.state.winner(), Some(0));
}

#[test]
fn replay_can_certify_a_common_alternative_when_first_found_lines_differ() {
    let (mut root, belief) = position();
    root.core.pm(0).deck = vec![DeckEntry::plain(bundle().card(10843310).unwrap()); 2].into();
    let cfg = TeacherCfg { worlds: 2, reply: false, ..TeacherCfg::default() };
    let ev = Heuristic { w: Weights::default() };
    let mut rng = Rng::new(9);
    let mut worlds = [0, 1].map(|_| determinize(&root, 0, &belief, &mut Rng::new(rng.next_u64())).unwrap());
    let firsts = worlds.each_ref().map(|w| find_lethal(w, 0, 500, None, &mut Stats::default()).unwrap()[0]);
    assert_eq!(firsts, [PLAY_OFFSET as u16, (PLAY_OFFSET + 1) as u16]);
    let a = analyze(&mut root, &cfg, &belief, &ev, 9);
    assert!(a.all_lethal);
    assert_eq!(a.action as usize, PLAY_OFFSET + 1);
    for w in &mut worlds {
        for &step in &a.line {
            w.step(step as usize).unwrap();
        }
        assert_eq!(w.core.state.winner(), Some(0));
    }
}

#[test]
fn shared_first_draw_does_not_certify_incompatible_tails() {
    let (mut root, belief) = position();
    let p = root.core.pm(0);
    p.board.clear();
    p.hand.remove(0);
    p.deck[0] = DeckEntry::plain(bundle().card(10021110).unwrap());
    root.core.pm(1).board.remove(0);
    let cfg = TeacherCfg { worlds: 2, reply: false, ..TeacherCfg::default() };
    let ev = Heuristic { w: Weights::default() };
    let a = analyze(&mut root, &cfg, &belief, &ev, 9);
    assert_eq!(a.lethal_worlds, 2);
    assert!(!a.all_lethal);
}

#[test]
fn evolution_cannot_select_a_mode_using_hidden_rng_or_an_unseen_draw() {
    let (_, belief) = position();
    // Both cards are Royal or Neutral. The mode is selected BEFORE the
    // random damage or draw, and the activated evolution reveals neither.
    let mut root = build(
        &serde_json::from_value(json!({
            "turn":15,"first":0,
            "me":{"class_id":2,"pp":2,"max_pp":8,"evo":1,"turns_started":8,
                  "hand":[10623310],"deck":[10002120,10721310],
                  "board":[{"kind":"unit","card":10001110,"atk":1,"hp":1}]},
            "opp":{"class_id":2,"hp":1,"turns_started":7,"deck_count":5,
                   "board":[{"kind":"unit","card":10001130,"atk":4,"hp":3},
                            {"kind":"unit","card":10002120,"atk":6,"hp":7}]}
        }))
        .unwrap(),
    )
    .unwrap();
    let seed = 9;
    let mut rng = Rng::new(seed);
    let worlds = [0, 1].map(|_| determinize(&root, 0, &belief, &mut Rng::new(rng.next_u64())).unwrap());
    let lines = worlds.each_ref().map(|w| find_lethal(w, 0, 500, None, &mut Stats::default()).unwrap());
    let actions = [swb_core::env::EVOLVE_OFFSET, PLAY_OFFSET];
    let states = worlds.map(|mut w| {
        for a in actions {
            w.step(a).unwrap();
        }
        w
    });
    assert_eq!(public_key(&states[0], 0), public_key(&states[1], 0));
    assert_ne!(state_key(&states[0]), state_key(&states[1]));
    assert_eq!(lines[0][..2], [40, 1]);
    assert_eq!(lines[1][..2], [40, 1]);
    assert_ne!(lines[0][2], lines[1][2]);
    for line in &lines {
        assert_eq!(states.iter().filter(|w| can_win_after(w, line[2] as usize)).count(), 1);
    }
    for reply in [false, true] {
        for lethal_budget in [0, 500] {
            let cfg = TeacherCfg { worlds: 2, reply, lethal_budget, ..TeacherCfg::default() };
            let ev = Heuristic { w: Weights::default() };
            let a = analyze(&mut root, &cfg, &belief, &ev, seed);
            assert!(!a.all_lethal);
            let q = a.q.iter().find(|(act, _)| *act == 40).unwrap().1;
            assert!(
                q <= 0.75,
                "conflicting modes produced Q={q} with {lethal_budget} nodes, reply={reply}, lines={lines:?}"
            );
        }
    }
}

#[test]
fn replanning_remembers_only_the_preceding_branch_of_this_game() {
    let (root, _) = position();
    let mut memory = TurnMemory::default();
    let before = (state_key(&root), public_key(&root, 0));
    assert!(memory.visit(&root).is_empty());
    assert!(memory.visit(&root).is_empty());
    assert_eq!((state_key(&root), public_key(&root, 0)), before);
    let mut branch = root.clone();
    branch.step(PLAY_OFFSET + 1).unwrap();
    let visited = memory.visit(&branch);
    assert_eq!(visited.len(), 1);
    assert!(visited.contains(&before.1));
    assert_eq!(memory.visit(&branch), visited);
    let mut sibling = root.clone();
    sibling.step(PLAY_OFFSET).unwrap();
    assert!(memory.visit(&sibling).is_empty());
    let (mut other, _) = position();
    assert!(memory.visit(&other).is_empty());
    other.step(PLAY_OFFSET + 1).unwrap();
    assert_eq!(memory.visit(&other), visited);
    // This live position has only two deck cards. A rejected reset
    // must not discard its cache history or put it back into mulligan.
    let old = state_key(&other);
    assert!(other.reset(7).is_err());
    assert_eq!(state_key(&other), old);
    assert_eq!(memory.visit(&other), visited);
}

#[test]
fn a_cached_attack_compares_public_consequences_and_ignores_the_game_rng() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let unit = json!({"kind":"unit", "card":10001110, "atk":1, "hp":1, "can_attack":true});
    let spec = serde_json::from_value(json!({
        "turn":15, "first":0,
        "me":{"class_id":2, "hp":20, "turns_started":8, "board":[unit,unit,unit]},
        "opp":{"class_id":2, "hp":3, "turns_started":7, "deck_count":5}
    }))
    .unwrap();
    let mut env = build(&spec).unwrap();
    let mut cache = LineCache::default();
    cache.store(&env, &[10, 16, 22], 10);
    env.step(10).unwrap();
    let mut private = env.clone();
    private.core.rng.genrand_uint32();
    assert_eq!(public_key(&env, 0), public_key(&private, 0));
    assert_ne!(state_key(&env), state_key(&private));
    assert_eq!(cache.clone().take(&mut env), Some(16));
    assert_eq!(cache.clone().take(&mut private), Some(16));
    // A visible divergence invalidates the prediction even if the next
    // action is still legal and no cards or random numbers were consumed.
    env.core.pm(1).health += 1;
    assert!(env.action_mask().unwrap()[16]);
    assert_eq!(cache.take(&mut env), None);
}

#[test]
fn a_draw_or_random_choice_ends_the_deterministic_cache_prefix() {
    let (mut env, _) = position();
    for action in [PLAY_OFFSET, PLAY_OFFSET + 1] {
        let mut cache = LineCache::default();
        cache.store(&env, &[action as u16, 0], action as u16);
        let mut fork = env.clone();
        fork.step(action).unwrap();
        assert!(fork.action_mask().unwrap()[0]);
        assert_eq!(cache.take(&mut fork), None);
    }
    assert!(env.action_mask().unwrap()[0]);
}
