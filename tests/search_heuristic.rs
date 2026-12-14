#![cfg(feature = "search")]

//! Cross-check the fixed heuristic against the runtime abilities used by combat.
use serde_json::json;
use swb_core::bundle::load_bundle;
use swb_core::engine::DamageType;
use swb_core::env::{Env, ATTACK_OFFSET, END_TURN};
use swb_core::search::eval::{heuristic, self_destroys_at_turn_end, Weights};
use swb_core::search::plan::legal;
use swb_core::search::scenario;

fn board(card: i64, kw: &[&str], opp: serde_json::Value) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "turn": 15,
        "me": {"class_id":7,"board":[{"card":card,"atk":4,"hp":5,"kw":kw}]},
        "opp": {"class_id":2,"board":opp,"hp":4}
    }))
    .unwrap();
    scenario::build(&spec).unwrap()
}

fn delta(g: &Env, w: Weights) -> f32 {
    let base = Weights::default();
    let gain = heuristic(&g.core, 0, &base) - heuristic(&g.core, 0, &w);
    assert!((gain + heuristic(&g.core, 1, &base) - heuristic(&g.core, 1, &w)).abs() < 0.001);
    (gain * 1000.).round() / 1000.
}

#[test]
fn breaking_a_barrier_changes_the_score_even_for_a_printed_barrier() {
    let mut g = board(10161120, &[], json!([]));
    let uid = g.core.p(0).board[0].entity_id();
    let score = |g: &Env| delta(g, Weights { kw_barrier: 0.0, ..Default::default() });
    assert_eq!(score(&g), Weights::default().kw_barrier);
    let hit = g.core.apply_damage(None, Some(uid), 3, DamageType::Effect, 1, None).unwrap();
    assert!(hit.barrier_consumed);
    assert_eq!(g.core.find_unit(uid).unwrap().health, 5);
    assert_eq!(score(&g), 0.0);
}

#[test]
fn a_ward_that_cannot_be_attacked_does_not_stop_a_face_hit() {
    for (keywords, blocks) in [(vec!["守护"], true), (vec!["守护", "威慑"], false), (vec!["守护", "潜行"], false)]
    {
        let mut g = board(10001110, &[], json!([{"card":10001110,"atk":1,"hp":5,"kw":keywords}]));
        assert_eq!(legal(&mut g).contains(&(ATTACK_OFFSET as u16)), !blocks);
        assert_eq!(delta(&g, Weights { threat: 0., ..Default::default() }), if blocks { 0. } else { 25. }, "{keywords:?}");
        assert_eq!(delta(&g, Weights { kw_ward: 0., ..Default::default() }), if blocks { -1. } else { 0. }, "{keywords:?}");
    }
}

#[test]
fn permanent_attack_bans_and_bypassing_ward_match_legal_actions() {
    for (cid, ward, face) in [
        (10523110, false, false),
        (10464110, false, false),
        (11064120, false, false),
        (10851110, true, true),
        (10944110, true, true),
        (10001110, true, false),
        (10001110, false, true),
    ] {
        let enemy = if ward { json!([{"card":10001130,"atk":1,"hp":5}]) } else { json!([]) };
        let mut g = board(cid, &[], enemy);
        assert_eq!(legal(&mut g).contains(&(ATTACK_OFFSET as u16)), face, "card {cid}");
        assert_eq!(delta(&g, Weights { threat: 0., ..Default::default() }), if face { 25. } else { 0. }, "card {cid}");
    }
}

#[test]
fn one_ward_absorbs_a_hit_that_it_can_actually_block() {
    let mut g = board(10851110, &[], json!([{"card":10001130,"atk":1,"hp":5}]));
    let mut other = board(10001110, &[], json!([])).core.pm(0).board.pop().unwrap();
    if let swb_core::state::BoardCard::Unit(u) = &mut other {
        u.entity_id = g.core.state.allocate_entity_id();
        u.attack = 1;
        u.base_attack = 1;
    }
    g.core.pm(0).board.push(other);
    assert_eq!(delta(&g, Weights { threat: 0., ..Default::default() }), 25.);
}

#[test]
fn puppet_discount_follows_its_current_ability_and_immunity() {
    for cid in [90071110, 90071120, 90034130] {
        for state in ["normal", "silenced", "immune"] {
            let mut g = board(cid, &[], json!([]));
            let uid = g.core.p(0).board[0].entity_id();
            let u = g.core.find_unit_mut(uid).unwrap();
            match state {
                "silenced" => u.remove_all_abilities(),
                "immune" => u.effect_destroy_immunity = true,
                _ => {}
            }
            let loss = delta(&g, Weights { ephemeral: 0.25, ..Default::default() });
            for _ in 0..2 {
                g.step(END_TURN).unwrap();
            }
            let gone = g.core.p(0).board.is_empty();
            assert_eq!(gone, state == "normal", "{cid} {state}");
            assert_eq!(loss > 0., gone, "{cid} {state} loss {loss}");
        }
    }
}

#[test]
fn own_turn_banish_is_ephemeral_and_ignores_destroy_immunity() {
    let mut g = board(90051130, &[], json!([]));
    assert!(self_destroys_at_turn_end(90051130));
    assert!(!self_destroys_at_turn_end(10574110), "conditional on evolving");
    let uid = g.core.p(0).board[0].entity_id();
    g.core.find_unit_mut(uid).unwrap().effect_destroy_immunity = true;
    assert!(delta(&g, Weights { ephemeral: 0.25, ..Default::default() }) > 0.);
    g.step(END_TURN).unwrap();
    assert!(g.core.p(0).board.is_empty());
}

#[test]
fn empty_deck_victory_flips_the_sign_of_the_draw_threat() {
    use swb_core::types::EmptyDeckOutcome;
    for pi in [0, 1] {
        for outcome in [EmptyDeckOutcome::Victory, EmptyDeckOutcome::Defeat] {
            let mut g = board(10001110, &[], json!([]));
            g.core.pm(pi).deck.clear();
            g.core.pm(pi).empty_deck_outcome = outcome;
            let gain = delta(&g, Weights { deck_empty_penalty: 0., ..Default::default() });
            g.core.draw(pi).unwrap();
            let expected = if g.core.state.winner() == Some(0) { 30. } else { -30. };
            assert_eq!(gain, expected, "{pi} {outcome:?}");
        }
    }
}
